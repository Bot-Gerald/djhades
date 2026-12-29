//! Echtzeit-Zone.
//!
//! Der Callback beschafft nichts. Jede Quelle, die ein `ClipStart` der globalen
//! Zeitlinie (Adresse 255) braucht, liegt schon fertig dekodiert in einer
//! [`ZeitlinienClipbank`], wenn die Epoche der Zeitlinie freigegeben wird. Hier wird
//! nur gelesen.
//!
//! Ein `ClipStart` klingt nur, wenn die Epoche, die in diesem Block an der Adresse
//! klingt, genau diese ist ([`ZeitlinienClips::beginne_block`]).

use std::fmt;

use crate::decode::GeteilterTrack;
use crate::projekt::planung::{EventIdentity, ObjectHandle};
use crate::ressourcen::RessourcenLeihe;
use crate::schnitt::{Kante, huellwert};

/// Ein voller Pool verwirft den neuen Start und zählt ihn, statt einen klingenden
/// abzuschneiden.
pub const CLIP_STIMMEN: usize = 32;

/// Höchstens so viele Fenster trägt eine Bank. Mehr wird nicht gebunden; die
/// übrigen Clips bleiben stumm und stehen in der Warnung des Steuerpfads.
pub const ZEITLINIEN_CLIP_FENSTER_MAX: usize = 64;

/// Byte-Grenze eines einzelnen Fensters (Stereo, `f32`): 64 MiB sind bei
/// 48 kHz knapp 5:50 min. Der Haushalt zählt jedes Fenster zusätzlich.
pub const ZEITLINIEN_CLIP_BYTES_MAX: u64 = 64 * 1024 * 1024;

/// Höchstens so viele Clipinstanzen (Hülle, Warp-Einstieg) trägt eine Bank.
pub const ZEITLINIEN_CLIP_INSTANZEN_MAX: usize = 256;

/// Die Ausblendung bei `ClipStop`, Transportreset und Banktausch: 2 ms
/// linear. Kurz genug, dass das Clipende hörbar am Platz bleibt, lang genug
/// gegen einen Knacks am harten Schnitt.
const AUSBLEND_MS: f32 = 2.0;

/// Der Brokerwert eines Fensters: der dekodierte Ausschnitt der
/// Originalquelle in ihrer eigenen Rate. Unveränderlich, nur im
/// budgetierten Worker gebaut.
#[derive(Debug)]
pub struct ZeitlinienPcm {
    pub(crate) track: GeteilterTrack,
    /// Der erste Quellframe des Ausschnitts (Rate der Quelle).
    pub(crate) von_frame: u64,
}

/// Ein gebundenes Fenster: Quellhandle des Kompilats, Lage in der Quelle und
/// der Puffer. Die Leihe hält die Abrechnung im Haushalt, bis die Bank auf
/// dem Steuerpfad fällt.
pub struct ClipFenster {
    source: ObjectHandle,
    von: u64,
    track: GeteilterTrack,
    eigen: bool,
    /// Der stabile Schlüssel: gleich genau dann, wenn zwei Fenster dieselbe Kennung,
    /// dieselbe Fassung, dieselbe Lage und Länge (und bei einem gedehnten dieselbe
    /// Dehnung) haben — also Frame für Frame denselben Inhalt ab demselben `von`.
    /// Unabhängig von den Handles.
    schluessel: u64,
    _leihe: Option<RessourcenLeihe<ZeitlinienPcm>>,
}

impl ClipFenster {
    /// Auf dem Steuerpfad: O(1), der Puffer ist im Worker schon geprüft.
    pub(crate) fn aus_leihe(
        source: ObjectHandle,
        leihe: RessourcenLeihe<ZeitlinienPcm>,
        schluessel: u64,
    ) -> Self {
        Self {
            source,
            von: leihe.von_frame,
            track: std::sync::Arc::clone(&leihe.track),
            eigen: false,
            schluessel,
            _leihe: Some(leihe),
        }
    }

    /// Ein eigenes Fenster einer Clipinstanz: in Geräterate, `von_frame` der Leihe ist 0.
    pub(crate) fn aus_leihe_eigen(
        source: ObjectHandle,
        leihe: RessourcenLeihe<ZeitlinienPcm>,
        schluessel: u64,
    ) -> Self {
        Self {
            eigen: true,
            ..Self::aus_leihe(source, leihe, schluessel)
        }
    }

    #[cfg(test)]
    pub(crate) fn fuer_test(source: ObjectHandle, von: u64, track: GeteilterTrack) -> Self {
        let schluessel = von ^ (track.frames() as u64).rotate_left(32);
        Self {
            source,
            von,
            track,
            eigen: false,
            schluessel,
            _leihe: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn fuer_test_eigen(source: ObjectHandle, von: u64, track: GeteilterTrack) -> Self {
        Self {
            eigen: true,
            ..Self::fuer_test(source, von, track)
        }
    }

    /// Nur für Tests: ein Fenster mit ausdrücklichem Schlüssel.
    #[cfg(test)]
    pub(crate) fn mit_schluessel(mut self, schluessel: u64) -> Self {
        self.schluessel = schluessel;
        self
    }

    #[inline]
    fn bis(&self) -> u64 {
        self.von.saturating_add(self.track.frames() as u64)
    }
}

/// Die Hülle einer Clipinstanz.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipHuelle {
    /// Die Stelle des `ClipStart` in der Hülle.
    pub(crate) ab: usize,
    pub(crate) laenge: usize,
    pub(crate) ein: Kante,
    pub(crate) aus: Kante,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ClipEinstieg {
    Quelle,
    Eigen {
        fenster: u16,
        pos: f64,
    },
    /// Braucht ein eigenes Fenster, hat aber keins: Mit dem schlichten Weg zu
    /// spielen wäre falsch (ungedehnt, ohne Versatz), also still.
    Stumm,
}

/// Eine Clipinstanz des Kompilats: Identität ohne Schleifendurchlauf, Hülle,
/// Einstieg. Auf dem Steuerpfad gebaut, im Callback nur gelesen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipInstanz {
    pub(crate) container: ObjectHandle,
    pub(crate) occurrence: u32,
    pub(crate) huelle: Option<ClipHuelle>,
    pub(crate) einstieg: ClipEinstieg,
    /// Der Pegel, mit dem der Bounce den Clip mischt: Clipgain mal Vorzeichen der
    /// Polarität (`projekt::pegel::wirksamer_pegel`).
    pub(crate) pegel: Option<f32>,
}

/// Alle gebundenen Fenster einer Aktivierung, gebunden an Adresse und Epoche.
pub struct ZeitlinienClipbank {
    adresse: u8,
    /// 0 nur bei einer Bank für einen nahtlosen Tausch: Deren Epoche steht erst nach dem Tausch fest.
    epoche: u32,
    /// Der Planauftrag, dessen Pakete diese Bank bedient.
    auftrag: Option<u64>,
    /// Kam über einen nahtlosen Tausch: [`ZeitlinienClips::setze_bank_nahtlos`] statt `setze_bank`.
    nahtlos: bool,
    fenster: Vec<ClipFenster>,
    instanzen: Vec<ClipInstanz>,
}

impl fmt::Debug for ZeitlinienClipbank {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ZeitlinienClipbank")
            .field("adresse", &self.adresse)
            .field("epoche", &self.epoche)
            .field("fenster", &self.fenster.len())
            .finish()
    }
}

impl ZeitlinienClipbank {
    /// Auf dem Steuerpfad. Epoche 0 heisst „nie freigegeben“ und wird
    /// abgewiesen, ebenso eine leere oder zu grosse Bank.
    pub(crate) fn neu(adresse: u8, epoche: u32, fenster: Vec<ClipFenster>) -> Result<Self, String> {
        if epoche == 0 {
            return Err("Eine Clipbank braucht eine freigegebene Epoche".into());
        }
        if fenster.is_empty() || fenster.len() > ZEITLINIEN_CLIP_FENSTER_MAX {
            return Err(format!(
                "Eine Clipbank trägt 1 bis {ZEITLINIEN_CLIP_FENSTER_MAX} Fenster"
            ));
        }
        Ok(Self {
            adresse,
            epoche,
            auftrag: None,
            nahtlos: false,
            fenster,
            instanzen: Vec::new(),
        })
    }

    /// Auf dem Steuerpfad: die Bank eines nahtlosen Tauschs für den Planauftrag `auftrag`. Ihre Epoche steht vor
    /// dem Tausch nicht fest — sie bedient genau die Pakete dieses Auftrags, gleich in welcher Epoche.
    pub(crate) fn fuer_tausch(
        adresse: u8,
        auftrag: u64,
        fenster: Vec<ClipFenster>,
    ) -> Result<Self, String> {
        if fenster.is_empty() || fenster.len() > ZEITLINIEN_CLIP_FENSTER_MAX {
            return Err(format!(
                "Eine Clipbank trägt 1 bis {ZEITLINIEN_CLIP_FENSTER_MAX} Fenster"
            ));
        }
        Ok(Self {
            adresse,
            epoche: 0,
            auftrag: Some(auftrag),
            nahtlos: true,
            fenster,
            instanzen: Vec::new(),
        })
    }

    /// Auf dem Steuerpfad: Ab hier bedient die Bank nur noch Pakete dieses Planauftrags. Die Epoche wird weiter
    /// verlangt, wo sie bekannt ist.
    pub(crate) fn mit_auftrag(mut self, auftrag: u64) -> Self {
        self.auftrag = Some(auftrag);
        self
    }

    /// Ob diese Bank einen Start aus einem Paket des Auftrags `auftrag` in der klingenden Epoche `blockepoche`
    /// bedient. Callback: drei Vergleiche.
    #[inline]
    fn bedient(&self, blockepoche: u32, auftrag: u64) -> bool {
        match self.auftrag {
            // Mit Auftrag: genau dessen Pakete; die Epoche zusätzlich, wo sie schon feststand.
            Some(a) => a == auftrag && (self.epoche == 0 || self.epoche == blockepoche),
            None => self.epoche != 0 && self.epoche == blockepoche,
        }
    }

    /// Das Fenster mit diesem Schlüssel. Callback: höchstens 64 Vergleiche, ohne Speicher.
    #[inline]
    fn finde_schluessel(&self, schluessel: u64) -> Option<u16> {
        let index = self
            .fenster
            .iter()
            .position(|f| f.schluessel == schluessel)?;
        u16::try_from(index).ok()
    }

    pub(crate) fn ist_nahtlos(&self) -> bool {
        self.nahtlos
    }

    /// Nur für Tests: Fenster und Instanzen zurück, um dieselben Teile anders zu binden.
    #[cfg(test)]
    pub(crate) fn in_teile(self) -> (Vec<ClipFenster>, Vec<ClipInstanz>) {
        (self.fenster, self.instanzen)
    }

    /// Auf dem Steuerpfad: die Clipinstanzen. Abgewiesen werden zu viele, doppelte
    /// Identitäten, ein eigener Einstieg, der auf kein eigenes Fenster zeigt, und ein
    /// nicht endlicher Pegel — der Callback prüft dann nur noch Grenzen.
    pub(crate) fn mit_instanzen(mut self, instanzen: Vec<ClipInstanz>) -> Result<Self, String> {
        if instanzen.len() > ZEITLINIEN_CLIP_INSTANZEN_MAX {
            return Err(format!(
                "Eine Clipbank trägt höchstens {ZEITLINIEN_CLIP_INSTANZEN_MAX} Clipinstanzen"
            ));
        }
        for (i, inst) in instanzen.iter().enumerate() {
            if instanzen[..i]
                .iter()
                .any(|v| v.container == inst.container && v.occurrence == inst.occurrence)
            {
                return Err("Eine Clipinstanz steht doppelt in der Bank".into());
            }
            if let ClipEinstieg::Eigen { fenster, pos } = inst.einstieg {
                let passt = self
                    .fenster
                    .get(usize::from(fenster))
                    .is_some_and(|f| f.eigen && pos.is_finite() && pos >= 0.0);
                if !passt {
                    return Err("Ein eigener Einstieg zeigt auf kein eigenes Fenster".into());
                }
            }
            if inst.pegel.is_some_and(|p| !p.is_finite()) {
                return Err("Eine Clipinstanz trägt einen nicht endlichen Pegel".into());
            }
        }
        self.instanzen = instanzen;
        Ok(self)
    }

    pub(crate) fn adresse(&self) -> u8 {
        self.adresse
    }

    /// Das erste Fenster der Originalquelle (kein eigenes), das den Startframe enthält.
    #[inline]
    fn suche(&self, source: ObjectHandle, frame: u64) -> Option<usize> {
        self.fenster
            .iter()
            .position(|f| !f.eigen && f.source == source && f.von <= frame && frame < f.bis())
    }

    /// Die Instanz eines `ClipStart` (ohne Schleifendurchlauf: Jede Runde
    /// derselben Instanz hat dieselbe Hülle und denselben Einstieg).
    #[inline]
    fn instanz(&self, container: ObjectHandle, occurrence: u32) -> Option<&ClipInstanz> {
        self.instanzen
            .iter()
            .find(|i| i.container == container && i.occurrence == occurrence)
    }
}

/// Die Identität einer Clipinstanz ohne die Planergeneration: `ClipStop`
/// muss seinen `ClipStart` auch dann finden, wenn der Planer dazwischen
/// eine neue Generation gezählt hat.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
struct Schluessel {
    container: u32,
    event: u32,
    occurrence: u32,
    loop_iteration: u32,
    sub_index: u16,
}

impl From<EventIdentity> for Schluessel {
    fn from(id: EventIdentity) -> Self {
        Self {
            container: id.container.0,
            event: id.event.0,
            occurrence: id.occurrence,
            loop_iteration: id.loop_iteration,
            sub_index: id.sub_index,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct ClipStimme {
    aktiv: bool,
    /// Liest aus der verdrängten Bank (`vorige`) und blendet aus.
    alt: bool,
    /// Liest aus `vorige`, blendet aber nicht aus. Sie klingt aus dem alten Fenster bis zu ihrem `ClipStop`, den
    /// der Nachfolger unter ihrer alten Identität schickt.
    gehalten: bool,
    fenster: u16,
    schluessel: Schluessel,
    /// Lesestelle im Puffer, in Frames der Quelle.
    pos: f64,
    /// Quellrate / Geräterate. Bei gleicher Rate genau 1,0: dann ist jede
    /// Lesestelle ganzzahlig und das Signal Sample für Sample die Quelle.
    schritt: f64,
    gain: f32,
    huelle: f32,
    abnahme: f32,
    /// Die Clipfades der Instanz.
    clip_huelle: Option<ClipHuelle>,
    /// Die Stelle in der Clipfade-Hülle, ein Frame je Ausgabeframe.
    n: usize,
}

/// Der Spieler der Zeitlinienclips im Mixer. Fest gross, beim Bau des Mixers
/// angelegt; der Callback ändert nur Zahlen und tauscht Kästen.
pub struct ZeitlinienClips {
    bank: Option<Box<ZeitlinienClipbank>>,
    vorige: Option<Box<ZeitlinienClipbank>>,
    stimmen: [ClipStimme; CLIP_STIMMEN],
    aktive: usize,
    blockepoche: u32,
    /// `vorige` ist der Vorgänger eines nahtlosen Tauschs: Starts aus Paketen seines Auftrags werden dort gelesen
    /// und in die neue Bank umgehängt.
    nahtlos_vorige: bool,
    /// Im Ring stehen vielleicht noch Pakete des Vorgängers: `vorige` bleibt, bis ein Paket des neuen Auftrags klingt.
    wartet_auf_auftrag: bool,
    geraeterate: f64,
    ausblend_abnahme: f32,
    /// Starts ohne passende Bank oder Epoche (nur gezählt).
    ungebunden: u64,
    /// Starts bei vollem Pool.
    verworfen: u64,
}

impl fmt::Debug for ZeitlinienClips {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ZeitlinienClips")
            .field("bank", &self.bank)
            .field("vorige", &self.vorige)
            .field("aktive", &self.aktive)
            .field("blockepoche", &self.blockepoche)
            .finish_non_exhaustive()
    }
}

impl ZeitlinienClips {
    pub fn neu(geraeterate: f32) -> Self {
        let rate = if geraeterate.is_finite() && geraeterate > 0.0 {
            geraeterate
        } else {
            48_000.0
        };
        let ausblend_frames = (rate * AUSBLEND_MS / 1000.0).max(1.0);
        Self {
            bank: None,
            vorige: None,
            stimmen: [ClipStimme::default(); CLIP_STIMMEN],
            aktive: 0,
            blockepoche: 0,
            nahtlos_vorige: false,
            wartet_auf_auftrag: false,
            geraeterate: f64::from(rate),
            ausblend_abnahme: 1.0 / ausblend_frames,
            ungebunden: 0,
            verworfen: 0,
        }
    }

    /// Einmal je Block: welche Epoche an der Adresse der Bank gerade klingt
    /// (0 = keine). Nur diese Epoche darf Clips starten.
    #[inline]
    pub fn beginne_block(&mut self, epoche: u32) {
        self.blockepoche = epoche;
    }

    /// Einmal je Block: der Auftrag des Pakets, das an der Adresse der Bank gerade gelesen wird (0 = keins). Klingt
    /// der Auftrag der Bank, sind die Pakete des Vorgängers durch — `vorige` darf gehen, sobald keine Stimme mehr
    /// aus ihr liest. Callback: zwei Vergleiche.
    #[inline]
    pub fn sieh_auftrag(&mut self, auftrag: u64) {
        if self.wartet_auf_auftrag
            && auftrag != 0
            && self
                .bank
                .as_deref()
                .is_some_and(|b| b.auftrag == Some(auftrag))
        {
            self.wartet_auf_auftrag = false;
        }
    }

    /// Die Adresse, an der die aktuelle Bank gilt.
    #[inline]
    pub fn adresse(&self) -> Option<u8> {
        self.bank.as_deref().map(ZeitlinienClipbank::adresse)
    }

    /// Tauscht die Bank. Stimmen der bisherigen blenden aus und lesen dabei aus
    /// `vorige`.
    ///
    /// Callback: kein Allokieren, kein Freigeben (nur `Box`-Bewegungen).
    pub fn setze_bank(
        &mut self,
        neu: Option<Box<ZeitlinienClipbank>>,
    ) -> Option<Box<ZeitlinienClipbank>> {
        let raus = if self.vorige.is_some() {
            for s in self.stimmen.iter_mut().filter(|s| s.aktiv && s.alt) {
                s.aktiv = false;
                self.aktive -= 1;
            }
            self.vorige.take()
        } else {
            None
        };
        let abnahme = self.ausblend_abnahme;
        for s in self.stimmen.iter_mut().filter(|s| s.aktiv) {
            s.alt = true;
            s.gehalten = false;
            if s.abnahme == 0.0 {
                s.abnahme = abnahme;
            }
        }
        self.nahtlos_vorige = false;
        self.wartet_auf_auftrag = false;
        self.vorige = std::mem::replace(&mut self.bank, neu);
        raus
    }

    /// Der nahtlose Tausch: Die neue Bank gilt sofort; jede klingende Stimme sucht ihr Fenster über den stabilen
    /// Schlüssel in der neuen Bank und liest dort an derselben Stelle weiter — Index tauschen, Lesestelle, Hülle und
    /// Ausblendung behalten. Wer kein Gegenstück findet, liest weiter aus der bisherigen Bank (`gehalten`, ohne
    /// Ausblendung) bis zu seinem `ClipStop`. Die bisherige Bank bleibt als `vorige`, solange Pakete des Vorgängers im
    /// Ring stehen könnten ([`Self::sieh_auftrag`]).
    pub fn setze_bank_nahtlos(
        &mut self,
        neu: Box<ZeitlinienClipbank>,
    ) -> Option<Box<ZeitlinienClipbank>> {
        for s in self.stimmen.iter_mut().filter(|s| s.aktiv) {
            let bisher = if s.alt {
                self.vorige.as_deref()
            } else {
                self.bank.as_deref()
            };
            let ziel = bisher
                .and_then(|b| b.fenster.get(usize::from(s.fenster)))
                .and_then(|f| neu.finde_schluessel(f.schluessel));
            match ziel {
                Some(index) => {
                    s.fenster = index;
                    s.alt = false;
                    s.gehalten = false;
                }
                // Liest schon aus `vorige`, und die geht jetzt hinaus.
                None if s.alt => {
                    s.aktiv = false;
                    self.aktive -= 1;
                }
                None => {
                    s.alt = true;
                    s.gehalten = s.abnahme == 0.0;
                }
            }
        }
        let raus = self.vorige.take();
        self.vorige = self.bank.replace(neu);
        self.nahtlos_vorige = self.vorige.is_some();
        self.wartet_auf_auftrag = self.vorige.is_some();
        raus
    }

    /// Die verdrängte Bank, sobald keine Stimme mehr aus ihr liest — für den Abfall des
    /// Callbacks. Sonst `None`. Nach einem nahtlosen Tausch erst, wenn die Pakete des
    /// Vorgängers durch sind.
    pub fn abfall(&mut self) -> Option<Box<ZeitlinienClipbank>> {
        self.vorige.as_ref()?;
        if self.wartet_auf_auftrag || self.stimmen.iter().any(|s| s.aktiv && s.alt) {
            return None;
        }
        self.nahtlos_vorige = false;
        self.vorige.take()
    }

    /// `ClipStart` eines Audioclips. Ohne Bank, mit fremder Epoche, ohne
    /// passendes Fenster oder bei vollem Pool klingt nichts — gezählt, nie
    /// erfunden.
    ///
    /// `auftrag` ist der Planauftrag des Pakets.
    pub fn starte(
        &mut self,
        identitaet: EventIdentity,
        source: ObjectHandle,
        source_frame: u64,
        gain: f32,
        auftrag: u64,
    ) {
        let Some(aktuell) = self.bank.as_deref() else {
            self.ungebunden += 1;
            return;
        };
        let aus_vorige = if aktuell.bedient(self.blockepoche, auftrag) {
            false
        } else if self.nahtlos_vorige
            && auftrag != 0
            && self
                .vorige
                .as_deref()
                .is_some_and(|v| v.auftrag == Some(auftrag))
        {
            true
        } else {
            self.ungebunden += 1;
            return;
        };
        let Some(bank) = (if aus_vorige {
            self.vorige.as_deref()
        } else {
            Some(aktuell)
        }) else {
            self.ungebunden += 1;
            return;
        };
        // Die Instanz sagt, woher gelesen wird und welche Hülle gilt.
        let instanz = bank.instanz(identitaet.container, identitaet.occurrence);
        let (index, pos) = match instanz.map_or(ClipEinstieg::Quelle, |i| i.einstieg) {
            ClipEinstieg::Quelle => {
                let Some(index) = bank.suche(source, source_frame) else {
                    self.ungebunden += 1;
                    return;
                };
                (index, (source_frame - bank.fenster[index].von) as f64)
            }
            ClipEinstieg::Eigen { fenster, pos } => (usize::from(fenster), pos),
            ClipEinstieg::Stumm => {
                self.ungebunden += 1;
                return;
            }
        };
        let Ok(fenster_index) = u16::try_from(index) else {
            self.ungebunden += 1;
            return;
        };
        let Some(fenster) = bank.fenster.get(index) else {
            self.ungebunden += 1;
            return;
        };
        let clip_huelle = instanz.and_then(|i| i.huelle);
        let gain = match instanz.and_then(|i| i.pegel) {
            Some(pegel) => pegel,
            None if gain.is_finite() => gain.max(0.0),
            None => 0.0,
        };
        let quellrate = f64::from(fenster.track.abtastrate());
        if quellrate <= 0.0 {
            self.ungebunden += 1;
            return;
        }
        // Ein Start des Vorgängers: dasselbe Fenster in der neuen Bank, sonst aus der vorigen gehalten.
        let (fenster_index, alt) = if aus_vorige {
            match aktuell.finde_schluessel(fenster.schluessel) {
                Some(neu) => (neu, false),
                None => (fenster_index, true),
            }
        } else {
            (fenster_index, false)
        };
        let schluessel = Schluessel::from(identitaet);
        // Derselbe Start zweimal (Plantausch mit gleicher Identität) belegt
        // denselben Platz statt eines zweiten.
        let platz = self
            .stimmen
            .iter()
            .position(|s| s.aktiv && !s.alt && s.schluessel == schluessel)
            .or_else(|| self.stimmen.iter().position(|s| !s.aktiv));
        let Some(platz) = platz else {
            self.verworfen += 1;
            return;
        };
        let stimme = &mut self.stimmen[platz];
        if !stimme.aktiv {
            self.aktive += 1;
        }
        *stimme = ClipStimme {
            aktiv: true,
            alt,
            gehalten: alt,
            fenster: fenster_index,
            schluessel,
            pos,
            schritt: quellrate / self.geraeterate,
            gain,
            huelle: 1.0,
            abnahme: 0.0,
            clip_huelle,
            n: clip_huelle.map_or(0, |h| h.ab),
        };
    }

    /// `ClipStop`: die Instanz mit derselben Identität blendet aus — auch eine
    /// gehaltene des nahtlosen Tauschs.
    pub fn beende(&mut self, identitaet: EventIdentity) {
        let schluessel = Schluessel::from(identitaet);
        let abnahme = self.ausblend_abnahme;
        for s in self
            .stimmen
            .iter_mut()
            .filter(|s| s.aktiv && (!s.alt || s.gehalten) && s.schluessel == schluessel)
        {
            if s.abnahme == 0.0 {
                s.abnahme = abnahme;
            }
        }
    }

    /// Transportreset (Stop, Seek, Loop, neue Epoche): alle blenden aus.
    pub fn reset(&mut self) {
        let abnahme = self.ausblend_abnahme;
        for s in self.stimmen.iter_mut().filter(|s| s.aktiv) {
            if s.abnahme == 0.0 {
                s.abnahme = abnahme;
            }
        }
    }

    #[inline]
    pub fn ruht(&self) -> bool {
        self.aktive == 0
    }

    /// Ein Stereoframe aller klingenden Clips.
    ///
    /// Callback: nur Rechnen und Lesen. `as usize` sättigt, `frame()` gibt
    /// ausserhalb Stille statt einer Panik.
    #[inline]
    pub fn naechstes(&mut self) -> (f32, f32) {
        if self.aktive == 0 {
            return (0.0, 0.0);
        }
        let (mut l, mut r) = (0.0f32, 0.0f32);
        for s in self.stimmen.iter_mut() {
            if !s.aktiv {
                continue;
            }
            let bank = if s.alt {
                self.vorige.as_deref()
            } else {
                self.bank.as_deref()
            };
            let Some(fenster) = bank.and_then(|b| b.fenster.get(usize::from(s.fenster))) else {
                s.aktiv = false;
                self.aktive -= 1;
                continue;
            };
            let frames = fenster.track.frames();
            let i = s.pos as usize;
            if i >= frames {
                s.aktiv = false;
                self.aktive -= 1;
                continue;
            }
            let (mut a, mut b) = fenster.track.frame(i);
            let bruch = (s.pos - i as f64) as f32;
            if bruch > 0.0 {
                let (c, d) = fenster.track.frame(i + 1);
                a += (c - a) * bruch;
                b += (d - b) * bruch;
            }
            let g = s.gain * s.huelle;
            let (mut wl, mut wr) = (a * g, b * g);
            // Die Clipfades: derselbe Faktor in derselben Reihenfolge wie der Bounce (`(Quelle · Clipgain)
            // · huellwert`, `schnitt/arrangement.rs`). Reine Mathematik: zwei Vergleiche, ein `sin` nur
            // innerhalb einer Kante.
            if let Some(h) = s.clip_huelle {
                let e = huellwert(s.n, h.laenge, h.ein, h.aus);
                wl *= e;
                wr *= e;
                s.n = s.n.saturating_add(1);
            }
            l += wl;
            r += wr;
            s.pos += s.schritt;
            // Hinter dem Ende der Hülle klingt nichts mehr: Die Stimme wird frei, ohne auf den `ClipStop` zu warten.
            if s.clip_huelle.is_some_and(|h| s.n >= h.laenge) {
                s.aktiv = false;
                self.aktive -= 1;
                continue;
            }
            if s.abnahme > 0.0 {
                s.huelle -= s.abnahme;
                if s.huelle <= 0.0 {
                    s.aktiv = false;
                    self.aktive -= 1;
                }
            }
        }
        (l, r)
    }

    #[cfg(test)]
    pub(crate) fn zaehler(&self) -> (usize, u64, u64) {
        (self.aktive, self.ungebunden, self.verworfen)
    }

    #[cfg(test)]
    pub(crate) fn hat_vorige(&self) -> bool {
        self.vorige.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::TrackPuffer;
    use std::sync::Arc;

    const QUELLE: ObjectHandle = ObjectHandle(7);

    fn rampe(frames: usize, rate: u32) -> GeteilterTrack {
        let mut pcm = Vec::with_capacity(frames * 2);
        for n in 0..frames {
            pcm.push(n as f32 / 1000.0);
            pcm.push(-(n as f32) / 1000.0);
        }
        Arc::new(TrackPuffer::fuer_test(
            pcm.into_boxed_slice(),
            2,
            rate,
            frames,
        ))
    }

    fn id(container: u32) -> EventIdentity {
        EventIdentity {
            container: ObjectHandle(container),
            event: ObjectHandle(container),
            occurrence: 0,
            loop_iteration: 0,
            sub_index: 0,
            reserved: 0,
        }
    }

    fn bank(epoche: u32, von: u64, track: GeteilterTrack) -> Box<ZeitlinienClipbank> {
        Box::new(
            ZeitlinienClipbank::neu(
                255,
                epoche,
                vec![ClipFenster::fuer_test(QUELLE, von, track)],
            )
            .unwrap(),
        )
    }

    #[test]
    fn ein_clip_klingt_sampelgenau_ab_seinem_quellframe() {
        let mut c = ZeitlinienClips::neu(48_000.0);
        // Das Fenster beginnt bei Quellframe 1000; der Clip ab Quellframe 1200.
        assert!(
            c.setze_bank(Some(bank(3, 1000, rampe(500, 48_000))))
                .is_none()
        );
        c.beginne_block(3);
        assert_eq!(c.naechstes(), (0.0, 0.0), "vor dem Start ist es still");
        c.starte(id(1), QUELLE, 1200, 0.5, 0);
        for n in 0..300 {
            let erwartet = (200 + n) as f32 / 1000.0 * 0.5;
            let (l, r) = c.naechstes();
            assert_eq!(l, erwartet, "Frame {n} links");
            assert_eq!(r, -erwartet, "Frame {n} rechts");
        }
        // Das Fenster endet bei 1500: danach Stille und ein freier Platz.
        assert_eq!(c.naechstes(), (0.0, 0.0));
        assert!(c.ruht());
    }

    #[test]
    fn eine_fremde_epoche_startet_nichts() {
        let mut c = ZeitlinienClips::neu(48_000.0);
        c.setze_bank(Some(bank(3, 0, rampe(100, 48_000))));
        c.beginne_block(4);
        c.starte(id(1), QUELLE, 10, 1.0, 0);
        assert!(c.ruht(), "Epoche 4 klingt, die Bank gehört zu 3");
        c.beginne_block(0);
        c.starte(id(1), QUELLE, 10, 1.0, 0);
        assert!(c.ruht(), "ohne klingende Epoche kein Start");
        c.beginne_block(3);
        c.starte(id(1), ObjectHandle(8), 10, 1.0, 0);
        assert!(c.ruht(), "ein fremder Handle findet kein Fenster");
        c.starte(id(1), QUELLE, 100, 1.0, 0);
        assert!(c.ruht(), "hinter dem Fenster gibt es nichts zu spielen");
        assert_eq!(c.zaehler().1, 4);
        c.starte(id(1), QUELLE, 10, 1.0, 0);
        assert!(!c.ruht(), "die eigene Epoche startet");
    }

    #[test]
    fn die_generation_wechselt_sauber_und_die_alte_bank_geht_erst_still_hinaus() {
        let mut c = ZeitlinienClips::neu(48_000.0);
        c.setze_bank(Some(bank(3, 0, rampe(10_000, 48_000))));
        c.beginne_block(3);
        c.starte(id(1), QUELLE, 0, 1.0, 0);
        for _ in 0..10 {
            c.naechstes();
        }
        // Neue Aktivierung: neue Bank mit Epoche 4, die alte Stimme blendet aus.
        let neu = bank(4, 0, rampe(10_000, 48_000));
        assert!(c.setze_bank(Some(neu)).is_none(), "noch keine vorige Bank");
        assert!(c.hat_vorige());
        assert!(
            c.abfall().is_none(),
            "solange eine Stimme aus der alten Bank liest, bleibt sie"
        );
        // Die Ausblendung dauert 2 ms = 96 Frames (plus Rundung).
        let mut letzter = f32::MAX;
        for _ in 0..100 {
            let (l, _) = c.naechstes();
            assert!(l.abs() <= letzter.abs() + 0.02, "die Hülle fällt");
            letzter = l;
        }
        assert!(c.ruht(), "nach 2 ms ist die alte Stimme aus");
        let alt = c.abfall().expect("die alte Bank geht in den Abfall");
        assert_eq!(alt.epoche, 3);
        // Ein Start der alten Epoche findet die neue Bank nicht.
        c.beginne_block(3);
        c.starte(id(2), QUELLE, 0, 1.0, 0);
        assert!(c.ruht());
        c.beginne_block(4);
        c.starte(id(2), QUELLE, 0, 1.0, 0);
        assert!(!c.ruht());
    }

    #[test]
    fn clipstop_blendet_genau_seine_instanz_aus() {
        let mut c = ZeitlinienClips::neu(48_000.0);
        c.setze_bank(Some(bank(1, 0, rampe(10_000, 48_000))));
        c.beginne_block(1);
        c.starte(id(1), QUELLE, 0, 1.0, 0);
        c.starte(id(2), QUELLE, 0, 1.0, 0);
        assert_eq!(c.zaehler().0, 2);
        c.beende(id(1));
        for _ in 0..200 {
            c.naechstes();
        }
        assert_eq!(c.zaehler().0, 1, "nur Instanz 1 ist aus");
        c.reset();
        for _ in 0..200 {
            c.naechstes();
        }
        assert!(c.ruht());
    }

    #[test]
    fn ein_voller_pool_verwirft_statt_abzuschneiden() {
        let mut c = ZeitlinienClips::neu(48_000.0);
        c.setze_bank(Some(bank(1, 0, rampe(1_000, 48_000))));
        c.beginne_block(1);
        for n in 0..(CLIP_STIMMEN as u32 + 3) {
            c.starte(id(n), QUELLE, 0, 1.0, 0);
        }
        let (aktive, _, verworfen) = c.zaehler();
        assert_eq!(aktive, CLIP_STIMMEN);
        assert_eq!(verworfen, 3);
    }

    #[test]
    fn eine_andere_quellrate_wird_gelesen_nicht_umgedeutet() {
        // 24 kHz Quelle an 48 kHz Gerät: halbe Schritte, linear dazwischen.
        let mut c = ZeitlinienClips::neu(48_000.0);
        c.setze_bank(Some(bank(1, 0, rampe(100, 24_000))));
        c.beginne_block(1);
        c.starte(id(1), QUELLE, 10, 1.0, 0);
        let (a, _) = c.naechstes();
        let (b, _) = c.naechstes();
        let (d, _) = c.naechstes();
        assert_eq!(a, 0.010);
        assert!((b - 0.0105).abs() < 1e-6, "{b}");
        assert!((d - 0.011).abs() < 1e-6, "{d}");
    }

    #[test]
    fn die_stimmen_halten_keinen_verweis_auf_den_puffer() {
        // Die Freigabe darf nie im Callback geschehen: Spielt eine Stimme,
        // hält nur die Bank den Puffer. Fällt die Bank auf dem Steuerpfad,
        // ist der Puffer frei — kein Rest in einer Stimme.
        let track = rampe(1_000, 48_000);
        let mut c = ZeitlinienClips::neu(48_000.0);
        c.setze_bank(Some(bank(1, 0, Arc::clone(&track))));
        c.beginne_block(1);
        c.starte(id(1), QUELLE, 0, 1.0, 0);
        c.naechstes();
        assert_eq!(Arc::strong_count(&track), 2, "Test und Bank, keine Stimme");
        c.setze_bank(None);
        for _ in 0..200 {
            c.naechstes();
        }
        let alt = c.abfall().expect("Bank im Abfall");
        drop(alt);
        assert_eq!(Arc::strong_count(&track), 1);
    }

    fn huelle(ab: usize, laenge: usize, ein: usize, aus: usize) -> ClipHuelle {
        use crate::schnitt::Kurve;
        ClipHuelle {
            ab,
            laenge,
            ein: Kante {
                art: Kurve::SKurve,
                n: ein,
            },
            aus: Kante {
                art: Kurve::EqualPower,
                n: aus,
            },
        }
    }

    fn mit_instanz(
        fenster: Vec<ClipFenster>,
        instanzen: Vec<ClipInstanz>,
    ) -> Box<ZeitlinienClipbank> {
        Box::new(
            ZeitlinienClipbank::neu(255, 3, fenster)
                .unwrap()
                .mit_instanzen(instanzen)
                .unwrap(),
        )
    }

    fn instanz(container: u32, huelle: Option<ClipHuelle>, einstieg: ClipEinstieg) -> ClipInstanz {
        ClipInstanz {
            container: ObjectHandle(container),
            occurrence: 0,
            huelle,
            einstieg,
            pegel: None,
        }
    }

    /// Jeder Frame ist `(Quelle · Clipgain) · huellwert(n, …)` in derselben Reihenfolge wie der Bounce, Bit für Bit:
    /// vor Frame 300 der Einblendung unter der Quelle, ab 300 genau die Quelle, ab `laenge − aus` die Ausblendung;
    /// danach ist die Stimme frei. Ein Kettenglied (`ab` = 120) beginnt mitten in der Hülle.
    #[test]
    fn die_clipfades_wirken_samplegenau_wie_im_bounce() {
        for ab in [0usize, 120] {
            let h = huelle(ab, 1_000, 300, 200);
            let mut c = ZeitlinienClips::neu(48_000.0);
            c.setze_bank(Some(mit_instanz(
                vec![ClipFenster::fuer_test(QUELLE, 0, rampe(2_000, 48_000))],
                vec![instanz(1, Some(h), ClipEinstieg::Quelle)],
            )));
            c.beginne_block(3);
            c.starte(id(1), QUELLE, 0, 0.5, 0);
            for k in 0..(1_000 - ab) {
                let n = ab + k;
                let e = huellwert(n, h.laenge, h.ein, h.aus);
                let roh = k as f32 / 1000.0 * 0.5;
                let (l, r) = c.naechstes();
                assert_eq!(l, roh * e, "Frame {k} (Hüllstelle {n}) links");
                assert_eq!(r, -(k as f32) / 1000.0 * 0.5 * e, "Frame {k} rechts");
                if ab == 0 && k > 0 {
                    match n {
                        299 => assert!(l < roh, "die letzte Stelle der Einblendung dämpft"),
                        300 | 799 => assert_eq!(l, roh, "zwischen den Kanten genau die Quelle"),
                        801 => assert!(
                            l < roh,
                            "die zweite Stelle der Ausblendung dämpft (800 ist sin(pi/2) = 1)"
                        ),
                        _ => {}
                    }
                }
            }
            assert!(c.ruht(), "hinter der Hülle ist die Stimme frei");
            assert_eq!(c.naechstes(), (0.0, 0.0));
        }
    }

    #[test]
    fn ohne_huelle_klingt_die_bank_wie_vorher() {
        let mut alt = ZeitlinienClips::neu(48_000.0);
        alt.setze_bank(Some(bank(3, 100, rampe(500, 48_000))));
        let mut neu = ZeitlinienClips::neu(48_000.0);
        neu.setze_bank(Some(mit_instanz(
            vec![ClipFenster::fuer_test(QUELLE, 100, rampe(500, 48_000))],
            vec![instanz(1, None, ClipEinstieg::Quelle)],
        )));
        for c in [&mut alt, &mut neu] {
            c.beginne_block(3);
            c.starte(id(1), QUELLE, 150, 0.7, 0);
        }
        for k in 0..460 {
            if k == 300 {
                alt.beende(id(1));
                neu.beende(id(1));
            }
            assert_eq!(alt.naechstes(), neu.naechstes(), "Frame {k}");
        }
    }

    /// `Stumm` bleibt still und wird gezählt.
    #[test]
    fn ein_gedehnter_einstieg_liest_sein_fenster_und_nie_den_quellframe() {
        let gedehnt = {
            let mut pcm = Vec::new();
            for n in 0..400 {
                pcm.push(0.5 + n as f32 / 10_000.0);
                pcm.push(-0.5);
            }
            Arc::new(TrackPuffer::fuer_test(
                pcm.into_boxed_slice(),
                2,
                48_000,
                400,
            ))
        };
        let mut c = ZeitlinienClips::neu(48_000.0);
        c.setze_bank(Some(mit_instanz(
            vec![
                ClipFenster::fuer_test(QUELLE, 0, rampe(1_000, 48_000)),
                ClipFenster::fuer_test_eigen(QUELLE, 5_000, gedehnt),
            ],
            vec![
                instanz(
                    1,
                    None,
                    ClipEinstieg::Eigen {
                        fenster: 1,
                        pos: 7.0,
                    },
                ),
                instanz(2, None, ClipEinstieg::Stumm),
            ],
        )));
        c.beginne_block(3);
        c.starte(id(1), QUELLE, 5, 1.0, 0);
        for k in 0..10 {
            let (l, _) = c.naechstes();
            assert_eq!(
                l,
                0.5 + (7 + k) as f32 / 10_000.0,
                "Frame {k} aus dem gedehnten Fenster"
            );
        }
        c.reset();
        for _ in 0..200 {
            c.naechstes();
        }
        assert!(c.ruht());
        c.starte(id(2), QUELLE, 5, 1.0, 0);
        assert!(c.ruht(), "Stumm klingt nicht ungedehnt");
        c.starte(id(3), QUELLE, 5_010, 1.0, 0);
        assert!(
            c.ruht(),
            "ein gedehntes Fenster wird nie über einen Quellframe gefunden"
        );
        assert_eq!(c.zaehler().1, 2);
        c.starte(id(3), QUELLE, 10, 1.0, 0);
        assert!(!c.ruht(), "ohne Instanz über den Quellframe");
    }

    #[test]
    fn eine_bank_weist_falsche_instanzen_auf_dem_steuerpfad_ab() {
        let fenster = || vec![ClipFenster::fuer_test(QUELLE, 0, rampe(10, 48_000))];
        let neu = |i: Vec<ClipInstanz>| {
            ZeitlinienClipbank::neu(255, 1, fenster())
                .unwrap()
                .mit_instanzen(i)
        };
        assert!(
            neu(vec![instanz(
                1,
                None,
                ClipEinstieg::Eigen {
                    fenster: 0,
                    pos: 0.0
                }
            )])
            .is_err(),
            "ein eigener Einstieg auf ein Fenster der Originalquelle"
        );
        assert!(
            neu(vec![instanz(
                1,
                None,
                ClipEinstieg::Eigen {
                    fenster: 4,
                    pos: 0.0
                }
            )])
            .is_err()
        );
        assert!(
            neu(vec![instanz(1, None, ClipEinstieg::Quelle); 2]).is_err(),
            "doppelt"
        );
        let viele = (0..=ZEITLINIEN_CLIP_INSTANZEN_MAX as u32)
            .map(|n| instanz(n, None, ClipEinstieg::Quelle))
            .collect();
        assert!(neu(viele).is_err(), "zu viele");
        assert!(neu(vec![instanz(1, None, ClipEinstieg::Stumm)]).is_ok());
        let mut nan = instanz(1, None, ClipEinstieg::Quelle);
        nan.pegel = Some(f32::NAN);
        assert!(neu(vec![nan]).is_err(), "ein nicht endlicher Pegel");
    }

    #[test]
    fn der_pegel_der_instanz_gilt_samt_vorzeichen() {
        for (pegel, ereignis, faktor) in [
            (Some(-0.5f32), 0.5f32, -0.5f32),
            (None, 0.5, 0.5),
            (None, -0.5, 0.0),
        ] {
            let quelle = rampe(500, 48_000);
            let mut inst = instanz(1, None, ClipEinstieg::Quelle);
            inst.pegel = pegel;
            let mut c = ZeitlinienClips::neu(48_000.0);
            c.setze_bank(Some(mit_instanz(
                vec![ClipFenster::fuer_test(QUELLE, 0, Arc::clone(&quelle))],
                vec![inst],
            )));
            c.beginne_block(3);
            c.starte(id(1), QUELLE, 0, ereignis, 0);
            for k in 0..400 {
                let (ql, qr) = quelle.frame(k);
                assert_eq!(
                    c.naechstes(),
                    (ql * faktor, qr * faktor),
                    "Frame {k}, Pegel {pegel:?}, ClipStart {ereignis}"
                );
            }
        }
    }

    /// Die Bank vor dem Tausch: ein Fenster der Quelle 7 ab Quellframe 1000, Schlüssel 11.
    fn bank_vorher() -> Box<ZeitlinienClipbank> {
        Box::new(
            ZeitlinienClipbank::neu(
                255,
                3,
                vec![ClipFenster::fuer_test(QUELLE, 1000, rampe(5_000, 48_000)).mit_schluessel(11)],
            )
            .unwrap()
            .mit_auftrag(1),
        )
    }

    /// Die Bank des nahtlosen Tauschs: Die Handles haben sich verschoben (Quelle 9 statt 7), vor dem alten Fenster
    /// steht ein neues (Schlüssel 99), und das alte ist ein anderer Puffer mit demselben Inhalt und Schlüssel —
    /// oder fehlt (`gegenstueck = false`: gekürzt, andere Fassung).
    fn bank_nachher(gegenstueck: bool) -> Box<ZeitlinienClipbank> {
        let mut fenster =
            vec![ClipFenster::fuer_test(ObjectHandle(9), 0, rampe(100, 48_000)).mit_schluessel(99)];
        if gegenstueck {
            fenster.push(
                ClipFenster::fuer_test(ObjectHandle(9), 1000, rampe(5_000, 48_000))
                    .mit_schluessel(11),
            );
        }
        Box::new(ZeitlinienClipbank::fuer_tausch(255, 2, fenster).unwrap())
    }

    /// Frame für Frame gleich einem Lauf ohne Tausch; die vorige Bank bleibt, bis ein Paket des neuen Auftrags klingt;
    /// der `ClipStop` unter der alten Identität beendet die Stimme. Kontrolle: Der Weg des Ersetzens (`setze_bank`)
    /// blendet in 2 ms aus.
    #[test]
    fn der_nahtlose_tausch_haengt_klingende_stimmen_ohne_ausblendung_um() {
        let mut soll = ZeitlinienClips::neu(48_000.0);
        let mut ist = ZeitlinienClips::neu(48_000.0);
        let mut ersetzt = ZeitlinienClips::neu(48_000.0);
        for c in [&mut soll, &mut ist, &mut ersetzt] {
            c.setze_bank(Some(bank_vorher()));
            c.beginne_block(3);
            c.starte(id(1), QUELLE, 1200, 0.5, 1);
        }
        let mut abweichend = 0usize;
        for k in 0..2_000 {
            if k == 100 {
                assert!(ist.setze_bank_nahtlos(bank_nachher(true)).is_none());
                ersetzt.setze_bank(Some(bank_nachher(true)));
            }
            let s = soll.naechstes();
            assert_eq!(
                ist.naechstes(),
                s,
                "Frame {k}: ohne Lücke und ohne Ausblendung"
            );
            abweichend += usize::from(ersetzt.naechstes() != s);
        }
        assert!(
            abweichend > 1_800,
            "die Kontrolle (Ersetzen) muss ausblenden ({abweichend} Frames anders)"
        );
        assert!(
            ist.abfall().is_none(),
            "Pakete des Vorgängers könnten noch im Ring stehen"
        );
        ist.sieh_auftrag(1);
        assert!(
            ist.abfall().is_none(),
            "der alte Auftrag beendet den Übergang nicht"
        );
        ist.sieh_auftrag(2);
        let alt = ist
            .abfall()
            .expect("nach dem ersten Paket des Nachfolgers geht die vorige Bank");
        assert_eq!(alt.auftrag, Some(1));
        // Der Stop des Nachfolgers kommt unter der alten Identität.
        ist.beende(id(1));
        soll.beende(id(1));
        for k in 0..200 {
            assert_eq!(ist.naechstes(), soll.naechstes(), "Ausblendung, Frame {k}");
        }
        assert!(ist.ruht());
    }

    #[test]
    fn ein_start_des_vorgaengers_im_uebergang_liest_die_vorige_bank_und_haengt_um() {
        let mut c = ZeitlinienClips::neu(48_000.0);
        c.setze_bank(Some(bank_vorher()));
        c.beginne_block(3);
        assert!(c.setze_bank_nahtlos(bank_nachher(true)).is_none());
        c.starte(id(1), QUELLE, 1200, 1.0, 1);
        assert_eq!(c.zaehler().0, 1, "der Start des Vorgängers klingt");
        c.sieh_auftrag(2);
        assert!(
            c.abfall().is_some(),
            "die Stimme liest schon aus der neuen Bank, die vorige darf gehen"
        );
        for k in 0..10 {
            assert_eq!(c.naechstes().0, (200 + k) as f32 / 1000.0, "Frame {k}");
        }
        c.starte(id(2), ObjectHandle(9), 1300, 1.0, 2);
        assert_eq!(
            c.zaehler().0,
            2,
            "der Nachfolger startet unter seinen Handles"
        );
        c.starte(id(3), QUELLE, 1200, 1.0, 7);
        c.starte(id(4), QUELLE, 1200, 1.0, 1);
        assert_eq!(
            c.zaehler(),
            (2, 2, 0),
            "fremder Auftrag und Vorgänger nach dem Übergang"
        );
    }

    #[test]
    fn ohne_gegenstueck_klingt_die_stimme_aus_der_vorigen_bis_zu_ihrem_stop() {
        let mut soll = ZeitlinienClips::neu(48_000.0);
        let mut ist = ZeitlinienClips::neu(48_000.0);
        for c in [&mut soll, &mut ist] {
            c.setze_bank(Some(bank_vorher()));
            c.beginne_block(3);
            c.starte(id(1), QUELLE, 1200, 0.5, 1);
        }
        assert!(ist.setze_bank_nahtlos(bank_nachher(false)).is_none());
        ist.sieh_auftrag(2);
        for k in 0..500 {
            assert_eq!(ist.naechstes(), soll.naechstes(), "Frame {k}");
        }
        assert!(
            ist.abfall().is_none(),
            "die gehaltene Stimme liest noch aus der vorigen Bank"
        );
        ist.beende(id(1));
        soll.beende(id(1));
        for k in 0..200 {
            assert_eq!(ist.naechstes(), soll.naechstes(), "Ausblendung, Frame {k}");
        }
        assert!(ist.ruht());
        assert_eq!(ist.abfall().map(|b| b.auftrag), Some(Some(1)));
    }
}
