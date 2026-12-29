//! Ein Audio-Clip als Stimme des Sequenzers.
//!
//! Echtzeit-Zone.
//!
//! Der Puffer ist derselbe Typ wie beim Deck — [`GeteilterTrack`]. Darum entsteht
//! hier kein zweites Lebenszyklus-Problem: Für verdrängte Track-Puffer gibt es den
//! Müllkanal zum Steuer-Thread schon, samt Parkplatz für den vollen Fall. Ein
//! eigener Sample-Typ hätte einen zweiten davon gebraucht.

use crate::decode::{GeteilterTrack, SamplerLeser, TrackPuffer};

/// Wie weit sich der Clip einer Stimme stimmen laesst: zwei Oktaven nach oben und
/// nach unten, in Halbtoenen.
///
/// Zusammen mit der Schrittnote (24 bis 60 um [`super::BASIS_NOTE`]) bleibt
/// der Tonfaktor damit zwischen 1/8 und 16 - innerhalb der Klammer 0,05 bis
/// 20, die [`Clip::anschlag`] ohnehin zieht.
pub const CLIP_TONHOEHE_MAX: f32 = 24.0;

/// Halbtoene in das Frequenzverhaeltnis der gleichstufigen Stimmung: `r =
/// 2^(n/12)`.
///
/// Gebrochene Werte sind Cent: 0,5 ist ein Viertelton. Genau 0 gibt genau 1,0 -
/// nicht das Ergebnis eines `powf`, sondern die Konstante.
#[inline]
pub fn clip_tonfaktor(halbtoene: f32) -> f64 {
    if !halbtoene.is_finite() || halbtoene == 0.0 {
        return 1.0;
    }
    let geklemmt = halbtoene.clamp(-CLIP_TONHOEHE_MAX, CLIP_TONHOEHE_MAX);
    (2.0_f64).powf(f64::from(geklemmt) / 12.0)
}

/// Kleiner, besitzfreier Abspielzustand fuer eine zusaetzliche Sample-Stimme.
///
/// Der eigentliche [`GeteilterTrack`] bleibt genau einmal im [`Clip`]. Eine
/// polyphone Stimme traegt nur diesen `Copy`-Cursor und kann denselben Inhalt
/// deshalb mit eigener Position, Tonhoehe und Huellrampe wiedergeben, ohne im
/// Callback einen `Arc` zu klonen oder fallen zu lassen.
#[derive(Debug, Clone, Copy)]
pub(super) struct ClipAbspieler {
    pos: f64,
    basis: f64,
    schritt: f64,
    gain: f32,
    laeuft: bool,
    ausklang: f32,
    ausklang_schritt: f32,
    /// Die Stimmung des Clips zum Zeitpunkt des Anschlags, als Faktor. Der Cursor
    /// traegt sie selbst, damit ein Gleiten auf eine neue Note
    /// ([`Self::setze_tonfaktor`]) gestimmt bleibt.
    stimmung: f64,
    leser: SamplerLeser,
}

impl ClipAbspieler {
    #[inline]
    pub(super) fn ruht(&self) -> bool {
        !self.laeuft
    }

    #[cfg(test)]
    #[inline]
    pub(super) fn position(&self) -> f64 {
        self.pos
    }

    #[cfg(test)]
    #[inline]
    pub(super) fn staerke(&self) -> f32 {
        self.gain
    }

    #[cfg(test)]
    pub(super) fn zustandsbits(&self) -> [u64; 14] {
        let r = self.leser.zustandsbits();
        [
            self.pos.to_bits(),
            self.basis.to_bits(),
            self.schritt.to_bits(),
            u64::from(self.gain.to_bits()),
            u64::from(self.laeuft),
            u64::from(self.ausklang.to_bits()),
            u64::from(self.ausklang_schritt.to_bits()),
            r[0],
            r[1],
            r[2],
            r[3],
            r[4],
            r[5],
            r[6],
        ]
    }

    /// Beginnt einen linearen, klickfreien Ausklang. Ein zweiter Aufruf
    /// verlaengert eine schon laufende Rampe nicht.
    #[inline]
    pub(super) fn loslassen(&mut self, pro_frame: f32) {
        if self.laeuft && self.ausklang_schritt <= 0.0 && pro_frame > 0.0 {
            self.ausklang_schritt = pro_frame;
        }
    }

    #[inline]
    pub(super) fn skaliere_tonhoehe(&mut self, faktor: f32) {
        if faktor.is_finite() && faktor > 0.0 {
            self.schritt =
                (self.schritt * f64::from(faktor)).clamp(self.basis * 0.05, self.basis * 20.0);
        }
    }

    #[inline]
    pub(super) fn setze_tonfaktor(&mut self, faktor: f64) {
        self.schritt = self.basis * (faktor * self.stimmung).clamp(0.05, 20.0);
    }
}

/// Ein Clip und sein laufender Schuss.
///
/// `Debug` von Hand, weil der Puffer Millionen Samples trägt: Die
/// abgeleitete Fassung schriebe sie alle aus, und der `Sequenzer` leitet
/// `Debug` ab.
pub struct Clip {
    puffer: Option<GeteilterTrack>,
    /// Leseposition in Frames der Datei. `f64`, weil sie zwischen zwei Frames liegen
    /// darf.
    pos: f64,
    /// Wie weit je Ausgabeframe gelesen wird: Ratenanpassung mal Tonhöhe.
    schritt: f64,
    /// Ratenverhältnis Datei zu Gerät. Einmal beim Laden gerechnet.
    basis: f64,
    gain: f32,
    laeuft: bool,
    /// Wo die Choke-Rampe gerade steht, 1,0 bis 0,0.
    ///
    /// Nur wirksam, solange [`Clip::choke_schritt`] grösser als null ist.
    choke_gain: f32,
    /// 0 heisst: kein Choke.
    choke_schritt: f32,
    /// Die Stimmung dieser Stimme fuer ihren Clip, als fertiger Faktor `2^(n/12)`.
    /// 1,0 heisst: unveraendert.
    ///
    /// Sie gehoert der Stimme, nicht dem Puffer: [`Clip::setze`] laesst sie stehen,
    /// genau wie Pegel und Kanalzug einen Clipwechsel ueberdauern.
    stimmung: f64,
    leser: SamplerLeser,
}

/// Von Hand, weil die abgeleitete Fassung die Stimmung auf 0,0 stellte -
/// und ein Faktor 0 ist kein "unveraendert", sondern ein stehender Lesekopf.
impl Default for Clip {
    fn default() -> Self {
        Self {
            puffer: None,
            pos: 0.0,
            schritt: 0.0,
            basis: 0.0,
            gain: 0.0,
            laeuft: false,
            choke_gain: 0.0,
            choke_schritt: 0.0,
            stimmung: 1.0,
            leser: SamplerLeser::default(),
        }
    }
}

impl core::fmt::Debug for Clip {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Clip")
            .field("belegt", &self.puffer.is_some())
            .field("frames", &self.puffer.as_ref().map_or(0, |p| p.frames()))
            .field("laeuft", &self.laeuft)
            .finish()
    }
}

impl Clip {
    /// Legt einen Clip auf oder nimmt ihn herunter.
    ///
    /// Gibt den vorherigen Puffer zurück. Der Aufrufer schickt ihn an
    /// den Steuer-Thread; hier fallen zu lassen wäre eine Freigabe im
    /// Callback.
    #[must_use = "der verdraengte Puffer darf im Callback nicht fallen gelassen werden"]
    #[inline]
    pub fn setze(
        &mut self,
        neu: Option<GeteilterTrack>,
        abtastrate: f64,
    ) -> Option<GeteilterTrack> {
        self.basis = match &neu {
            Some(p) if abtastrate > 0.0 => f64::from(p.abtastrate()) / abtastrate,
            _ => 1.0,
        };
        // Ein laufender Schuss endet mit seinem Puffer. Ihn weiterlaufen zu
        // lassen hiesse, aus dem neuen Clip an einer Stelle zu lesen, die
        // dort etwas ganz anderes bedeutet.
        self.laeuft = false;
        self.pos = 0.0;
        self.leser = SamplerLeser::default();
        // Und eine laufende Choke-Rampe endet mit ihm.
        self.choke_gain = 1.0;
        self.choke_schritt = 0.0;
        core::mem::replace(&mut self.puffer, neu)
    }

    /// Ob überhaupt ein Clip aufliegt.
    #[inline]
    pub fn belegt(&self) -> bool {
        self.puffer.is_some()
    }

    /// Ob der aufliegende Clip zwei Seiten hat. Ein Monoclip rechnet einmal und liegt auf beiden.
    #[inline]
    pub(super) fn ist_stereo(&self) -> bool {
        self.puffer.as_ref().is_some_and(|p| p.ist_stereo())
    }

    /// Die Aufnahme dieses Clips als Material für Kokytos; `None`: Der Clip klingt selbst.
    #[inline]
    pub fn gut(&self) -> Option<&super::geraete::kokytos_gut::Schnipselgut> {
        self.puffer.as_ref()?.schnipselgut().map(|g| &**g)
    }

    /// Stimmt den Clip dieser Stimme: `faktor` ist das fertige Frequenzverhaeltnis aus
    /// [`clip_tonfaktor`], 1,0 die Originallage.
    ///
    /// Wirkt ab dem naechsten Anschlag. Ein laufender Schuss behaelt seine
    /// Geschwindigkeit.
    #[inline]
    pub fn setze_stimmung(&mut self, faktor: f64) {
        if faktor.is_finite() && faktor > 0.0 {
            self.stimmung = faktor;
        }
    }

    /// Das eingestellte Frequenzverhaeltnis; 1,0 ist die Originallage.
    #[cfg(test)]
    #[inline]
    pub fn stimmung(&self) -> f64 {
        self.stimmung
    }

    /// Callback-fest: Der Cursor ist `Copy`; der geteilte Audiopuffer wird
    /// weder geklont noch verschoben. `None` bedeutet, dass kein Sample auf
    /// dieser Spur liegt.
    #[inline]
    pub(super) fn neuer_abspieler(&self, staerke: f32, tonfaktor: f64) -> Option<ClipAbspieler> {
        self.puffer.as_ref()?;
        Some(ClipAbspieler {
            pos: 0.0,
            basis: self.basis,
            schritt: self.basis * (tonfaktor * self.stimmung).clamp(0.05, 20.0),
            gain: staerke,
            laeuft: true,
            ausklang: 1.0,
            ausklang_schritt: 0.0,
            stimmung: self.stimmung,
            leser: SamplerLeser::default(),
        })
    }

    /// Wie viele Quellframes je Geraeteframe eine Note liest: Ratenanpassung mal Note mal Stimmung, geklemmt wie beim
    /// Anschlag.
    #[inline]
    fn schrittweite(&self, tonfaktor: f64) -> f64 {
        self.basis * (tonfaktor * self.stimmung).clamp(0.05, 20.0)
    }

    /// Wie viele Geraeteframes die Aufnahme bei diesem Tonfaktor klingt; 0 ohne Aufnahme. Callback-fest.
    #[inline]
    pub(super) fn klangdauer(&self, tonfaktor: f64) -> f64 {
        let schritt = self.schrittweite(tonfaktor);
        match &self.puffer {
            Some(puffer) if schritt > 0.0 => puffer.frames() as f64 / schritt,
            _ => 0.0,
        }
    }

    /// Stellt einen frischen Cursor dorthin, wo er `vor` Geraeteframes nach seinem Anschlag staende. Hinter dem Ende
    /// der Aufnahme endet er beim ersten Lesen wie jeder andere. Callback-fest: eine Multiplikation.
    #[inline]
    pub(super) fn stelle_ein(&self, abspieler: &mut ClipAbspieler, vor: u32, tonfaktor: f64) {
        abspieler.pos = f64::from(vor) * self.schrittweite(tonfaktor);
    }

    /// Der Besitzer des Puffers ist `self`, der veraenderliche Zustand liegt
    /// vollstaendig in `abspieler`. Dadurch koennen beliebig viele
    /// vorallokierte Stimmen denselben Inhalt unabhaengig lesen. Vor einem
    /// Pufferwechsel verwirft der Sequenzer alle zu dieser Spur gehoerenden
    /// Cursor; ein Cursor sieht daher nie versehentlich den Nachfolgepuffer.
    #[inline]
    pub(super) fn naechstes_fuer(&self, abspieler: &mut ClipAbspieler) -> f32 {
        if !abspieler.laeuft {
            return 0.0;
        }
        let Some(puffer) = self.puffer.as_ref() else {
            abspieler.laeuft = false;
            return 0.0;
        };
        let frames = puffer.frames();
        let i = abspieler.pos as usize;
        if i >= frames {
            abspieler.laeuft = false;
            return 0.0;
        }
        let roh = if let Some(mono) =
            puffer.sampler_mono(abspieler.pos, abspieler.schritt, &mut abspieler.leser)
        {
            mono
        } else {
            let bruch = (abspieler.pos - i as f64) as f32;
            let (a_l, a_r) = puffer.frame(i);
            let (b_l, b_r) = puffer.frame(i + 1);
            let a = (a_l + a_r) * 0.5;
            let b = (b_l + b_r) * 0.5;
            a + (b - a) * bruch
        };
        self.naechstes_fuer_mit_roh(abspieler, roh)
    }

    #[inline]
    pub(super) fn mono_fenster_fuer<'a>(
        &'a self,
        abspieler: &mut ClipAbspieler,
    ) -> Option<crate::audio::dsp::SamplerMonoFenster<'a>> {
        if !abspieler.laeuft {
            return None;
        }
        let puffer = self.puffer.as_ref()?;
        // Ein Stereo-Sample hat kein Monofenster: Es liest beide Seiten ([`Self::naechstes_seiten_fuer`]).
        if puffer.ist_stereo() || abspieler.pos as usize >= puffer.frames() {
            return None;
        }
        puffer.sampler_mono_fenster(abspieler.pos, abspieler.schritt, &mut abspieler.leser)
    }

    #[inline]
    pub(super) fn naechstes_fuer_mit_roh(&self, abspieler: &mut ClipAbspieler, roh: f32) -> f32 {
        abspieler.pos += abspieler.schritt;
        let wert = roh * abspieler.gain;
        if abspieler.ausklang_schritt <= 0.0 {
            return wert;
        }
        let gedaempft = wert * abspieler.ausklang;
        abspieler.ausklang -= abspieler.ausklang_schritt;
        if abspieler.ausklang <= 0.0 {
            abspieler.ausklang = 0.0;
            abspieler.ausklang_schritt = 0.0;
            abspieler.laeuft = false;
        }
        gedaempft
    }

    #[inline]
    pub(super) fn naechstes_stereo_fuer(&self, abspieler: &mut ClipAbspieler) -> (f32, f32) {
        self.je_seite(abspieler, |puffer, a| {
            puffer
                .sampler_frame(a.pos, a.schritt, &mut a.leser)
                .expect("Stereo-Samplervertrag vor Renderbeginn prüfen")
        })
    }

    /// Ohne `expect`: Live gibt es keinen Zusatz des Workers, und eine Panik wäre hier Stille.
    #[inline]
    pub(super) fn naechstes_seiten_fuer(&self, abspieler: &mut ClipAbspieler) -> (f32, f32) {
        self.je_seite(abspieler, |puffer, a| {
            puffer
                .sampler_stereo(a.pos, a.schritt, &mut a.leser)
                .unwrap_or((0.0, 0.0))
        })
    }

    /// Der gemeinsame Rumpf beider Stereoleser: Grenzen, Lesen, Weiterschalten, Pegel, Ausklang. `lies` holt den Frame
    /// einer vorbereiteten Quelle; rohes PCM liest linear.
    #[inline]
    fn je_seite(
        &self,
        abspieler: &mut ClipAbspieler,
        lies: impl FnOnce(&TrackPuffer, &mut ClipAbspieler) -> (f32, f32),
    ) -> (f32, f32) {
        if !abspieler.laeuft {
            return (0.0, 0.0);
        }
        let Some(puffer) = self.puffer.as_ref() else {
            abspieler.laeuft = false;
            return (0.0, 0.0);
        };
        let i = abspieler.pos as usize;
        if i >= puffer.frames() {
            abspieler.laeuft = false;
            return (0.0, 0.0);
        }
        let roh = if puffer.ist_sampler() {
            lies(puffer, abspieler)
        } else {
            let bruch = (abspieler.pos - i as f64) as f32;
            let (a_l, a_r) = puffer.frame(i);
            let (b_l, b_r) = puffer.frame(i + 1);
            (a_l + (b_l - a_l) * bruch, a_r + (b_r - a_r) * bruch)
        };
        abspieler.pos += abspieler.schritt;
        let mut gain = abspieler.gain;
        if abspieler.ausklang_schritt > 0.0 {
            gain *= abspieler.ausklang;
            abspieler.ausklang -= abspieler.ausklang_schritt;
            if abspieler.ausklang <= 0.0 {
                abspieler.ausklang = 0.0;
                abspieler.ausklang_schritt = 0.0;
                abspieler.laeuft = false;
            }
        }
        (roh.0 * gain, roh.1 * gain)
    }

    /// Startet einen Schuss von vorn.
    ///
    /// `tonfaktor` ist 1,0 für die unveränderte Tonhöhe. Er wirkt auf die
    /// Lesegeschwindigkeit — ein Sample klingt höher, indem es schneller gelesen
    /// wird, und wird dabei kürzer.
    #[inline]
    pub fn anschlag(&mut self, staerke: f32, tonfaktor: f64) {
        if self.puffer.is_none() {
            return;
        }
        self.pos = 0.0;
        // Mit der Vorgabe 1,0 ist das Produkt exakt der Tonfaktor.
        self.schritt = self.basis * (tonfaktor * self.stimmung).clamp(0.05, 20.0);
        self.gain = staerke;
        self.laeuft = true;
        // Ein neuer Schuss beginnt ungeschmälert. Ohne diese zwei Zeilen erbte er die
        // Rampe des abgeschnittenen — die geschlossene HiHat schnitte sich selbst ab,
        // sobald sie zweimal hintereinander in ihrer eigenen Gruppe schlägt.
        self.choke_gain = 1.0;
        self.choke_schritt = 0.0;
    }

    /// Schneidet den laufenden Schuss ab — als Rampe, nicht als Schalter.
    ///
    /// `pro_frame` ist der Anteil, den die Rampe je Frame abbaut; der Sequenzer rechnet
    /// ihn einmal beim Bauen aus der Abtastrate. Ein `laeuft = false` mitten im Sample
    /// wäre ein Klick.
    #[inline]
    pub fn choke(&mut self, pro_frame: f32) {
        if self.laeuft && self.choke_schritt <= 0.0 && pro_frame > 0.0 {
            self.choke_schritt = pro_frame;
        }
    }

    /// Nur nach Übergabe der letzten Ausgangsprobe an die Livebudget-Blende. Stoppt den
    /// Cursor, behält aber den PCM-Besitz unverändert.
    pub(super) fn silence_for_live_budget(&mut self) {
        self.laeuft = false;
        self.choke_gain = 0.0;
        self.choke_schritt = 0.0;
    }

    /// Ein Frame je Seite. Ein Monoclip rechnet einmal und liegt auf beiden.
    ///
    /// Vorbereitete Quellen lesen bandbegrenzt; rohe Referenzpuffer lesen linear.
    #[inline]
    pub fn naechstes_stereo(&mut self) -> (f32, f32) {
        if !self.laeuft {
            return (0.0, 0.0);
        }
        let Some(puffer) = self.puffer.as_ref() else {
            self.laeuft = false;
            return (0.0, 0.0);
        };
        let frames = puffer.frames();
        let i = self.pos as usize;
        if i >= frames {
            self.laeuft = false;
            return (0.0, 0.0);
        }
        let linear = |leser: &TrackPuffer| {
            let bruch = (self.pos - i as f64) as f32;
            let (a_l, a_r) = leser.frame(i);
            let (b_l, b_r) = leser.frame(i + 1);
            (a_l + (b_l - a_l) * bruch, a_r + (b_r - a_r) * bruch)
        };
        let (roh, roh_r) = if puffer.ist_stereo() {
            puffer
                .sampler_stereo(self.pos, self.schritt, &mut self.leser)
                .unwrap_or_else(|| linear(puffer))
        } else {
            let mono = puffer
                .sampler_mono(self.pos, self.schritt, &mut self.leser)
                .unwrap_or_else(|| linear(puffer).0);
            (mono, mono)
        };
        self.pos += self.schritt;
        let wert = (roh * self.gain, roh_r * self.gain);
        if self.choke_schritt <= 0.0 {
            // Der Normalfall, und er kostet einen Vergleich.
            return wert;
        }
        let gedaempft = (wert.0 * self.choke_gain, wert.1 * self.choke_gain);
        self.choke_gain -= self.choke_schritt;
        if self.choke_gain <= 0.0 {
            // Die Rampe ist unten — jetzt darf der Schuss enden, und nur
            // jetzt: Ein `laeuft = false` mitten im Sample ist der Klick,
            // gegen den diese Rampe gebaut ist.
            self.choke_gain = 0.0;
            self.choke_schritt = 0.0;
            self.laeuft = false;
        }
        gedaempft
    }

    /// Nur Tests: die Mitte beider Seiten.
    #[cfg(test)]
    pub fn naechstes(&mut self) -> f32 {
        let (l, r) = self.naechstes_stereo();
        if l.to_bits() == r.to_bits() {
            l
        } else {
            (l + r) * 0.5
        }
    }

    /// Ob gerade nichts klingt. Für die Ruhe-Erkennung des Sequenzers.
    ///
    /// Eine laufende Choke-Rampe zählt dazu: Solange sie unterwegs ist, bleibt
    /// `laeuft` wahr, und der Sequenzer rechnet weiter.
    #[inline]
    pub fn ruht(&self) -> bool {
        !self.laeuft
    }

    // Ein Clip braucht kein Denormal-Aufräumen: Er rechnet keine Filter, sondern liest
    // und interpoliert.
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::TrackPuffer;
    use std::sync::Arc;

    /// Ein Puffer mit ansteigender Rampe: Frame i hat den Wert i/len.
    fn rampe(frames: usize, rate: u32) -> GeteilterTrack {
        let pcm: Vec<f32> = (0..frames).map(|i| i as f32 / frames as f32).collect();
        Arc::new(TrackPuffer::fuer_test(
            pcm.into_boxed_slice(),
            1,
            rate,
            frames,
        ))
    }

    /// Der Einstieg liest dort weiter, wo der Lauf von vorn stünde: mit Note, Stimmung und fremder
    /// Abtastrate. Kontrolle: Von vorn klingt es an derselben Stelle anders.
    #[test]
    fn der_einstieg_trifft_die_stelle_der_datei() {
        const VOR: u32 = 12_000;
        let pcm: Vec<f32> = (0..48_000)
            .map(|n| (n as f32 * 0.013).sin() * 0.5)
            .collect();
        for (rate, ton, stimmung) in [(48_000, 1.0, 1.0), (44_100, 1.5, 0.75)] {
            let mut clip = Clip::default();
            let _ = clip.setze(
                Some(std::sync::Arc::new(TrackPuffer::fuer_test(
                    pcm.clone().into_boxed_slice(),
                    1,
                    rate,
                    pcm.len(),
                ))),
                48_000.0,
            );
            clip.setze_stimmung(stimmung);
            let mut lauf = clip.neuer_abspieler(1.0, ton).unwrap();
            for _ in 0..VOR {
                let _ = clip.naechstes_fuer(&mut lauf);
            }
            let mut ein = clip.neuer_abspieler(1.0, ton).unwrap();
            clip.stelle_ein(&mut ein, VOR, ton);
            let mut vorn = clip.neuer_abspieler(1.0, ton).unwrap();
            let mut anders = 0.0f32;
            for _ in 0..512 {
                let soll = clip.naechstes_fuer(&mut lauf);
                assert!((clip.naechstes_fuer(&mut ein) - soll).abs() < 1e-4);
                anders = anders.max((clip.naechstes_fuer(&mut vorn) - soll).abs());
            }
            assert!(anders > 0.05, "Kontrolle");
        }
    }

    #[test]
    fn ohne_clip_bleibt_es_still() {
        let mut c = Clip::default();
        c.anschlag(1.0, 1.0);
        assert!(!c.belegt());
        assert_eq!(c.naechstes(), 0.0);
    }

    #[test]
    fn der_schuss_laeuft_und_endet() {
        let mut c = Clip::default();
        assert!(c.setze(Some(rampe(100, 48_000)), 48_000.0).is_none());
        c.anschlag(1.0, 1.0);
        let mut gehoert = 0;
        for _ in 0..200 {
            if c.naechstes() != 0.0 {
                gehoert += 1;
            }
        }
        assert!(
            (95..=99).contains(&gehoert),
            "Der Schuss lief {gehoert} Frames, erwartet 95 bis 99"
        );
        assert!(c.ruht(), "Nach dem Ende muss er ruhen");
    }

    #[test]
    fn eine_andere_dateirate_wird_umgerechnet() {
        let mut c = Clip::default();
        // 100 Frames bei 44,1 kHz auf 48 kHz: Der Schritt ist 0,919, also
        // dauert der Schuss laenger als 100 Ausgabeframes.
        let _ = c.setze(Some(rampe(100, 44_100)), 48_000.0);
        c.anschlag(1.0, 1.0);
        let mut n: usize = 0;
        while !c.ruht() && n < 1000 {
            c.naechstes();
            n += 1;
        }
        let erwartet = (100.0 * 48_000.0 / 44_100.0) as usize;
        assert!(
            n.abs_diff(erwartet) <= 2,
            "Der Schuss dauerte {n} Frames, erwartet rund {erwartet}"
        );
    }

    #[test]
    fn die_tonhoehe_wirkt_auf_die_dauer() {
        let mut c = Clip::default();
        let _ = c.setze(Some(rampe(1000, 48_000)), 48_000.0);
        // Eine Oktave hoeher heisst doppelt so schnell gelesen - und damit
        // halb so lang.
        c.anschlag(1.0, 2.0);
        let mut n: usize = 0;
        while !c.ruht() && n < 5000 {
            c.naechstes();
            n += 1;
        }
        assert!(
            (495..=505).contains(&n),
            "Bei doppelter Tonhoehe lief der Schuss {n} Frames, erwartet rund 500"
        );
    }

    #[test]
    fn ein_neuer_clip_gibt_den_alten_zurueck() {
        let mut c = Clip::default();
        let alt = rampe(10, 48_000);
        let zeiger = Arc::as_ptr(&alt);
        assert!(c.setze(Some(alt), 48_000.0).is_none());
        let zurueck = c
            .setze(None, 48_000.0)
            .expect("der alte Puffer muss zurueckkommen");
        assert!(
            core::ptr::eq(Arc::as_ptr(&zurueck), zeiger),
            "Es muss GENAU der alte Puffer sein - sonst wird im Callback freigegeben"
        );
        assert!(!c.belegt());
    }

    #[test]
    fn die_staerke_skaliert() {
        let mut c = Clip::default();
        // Konstante 1,0, damit die Staerke direkt ablesbar ist.
        let pcm = vec![1.0_f32; 50];
        let p: GeteilterTrack = Arc::new(TrackPuffer::fuer_test(
            pcm.into_boxed_slice(),
            1,
            48_000,
            50,
        ));
        let _ = c.setze(Some(p), 48_000.0);
        c.anschlag(0.5, 1.0);
        let wert = c.naechstes();
        assert!(
            (wert - 0.5).abs() < 1e-6,
            "Bei Staerke 0,5 muss 0,5 herauskommen, war {wert}"
        );
    }

    /// Note/Re-Trigger, wechselnde Schritte und Unity werden samplegenau geprüft.
    #[tokio::test]
    async fn owned_sampler_haupt_und_cursor_bleiben_identisch_ohne_callback_heap() {
        use crate::decode::{SamplerBanken, SamplerQuelle, TrackPuffer};
        use crate::ressourcen::broker::{Erzeugt, Laufzeitbroker};
        use crate::ressourcen::{
            Bedarf, Jobklasse, Quellschluessel, Ressourcenart, Ressourcenschluessel,
        };
        let broker = Laufzeitbroker::speicherschonend();
        let key = |part: &str| Ressourcenschluessel {
            quelle: Quellschluessel {
                algorithmus: "owned-clip-test".into(),
                fingerprint: part.into(),
                decoder_revision: 1,
            },
            art: Ressourcenart::SequenzerClip,
            verfahrens_revision: 530,
            parameter_digest: 0,
        };
        let banks = broker
            .anfordern(
                Bedarf {
                    klasse: Jobklasse::Export,
                    cpu_einheiten: 1,
                    io_einheiten: 0,
                    bytes_spitze: 20 * 1024 * 1024,
                    bytes_ergebnis_max: 18 * 1024 * 1024,
                    ergebnis: Some(key("bank")),
                    absicht: None,
                },
                |s| {
                    let q = SamplerBanken::bauen(&mut || s.soll_abbrechen())?;
                    let bytes = q.payload_bytes() as u64;
                    Ok::<_, String>(Erzeugt::neu(q, bytes))
                },
            )
            .await
            .unwrap();
        let (resident, peak) = SamplerQuelle::aufnahmegrenzen_max();
        let frames = 32_768;
        let q = broker
            .anfordern(
                Bedarf {
                    klasse: Jobklasse::Export,
                    cpu_einheiten: 1,
                    io_einheiten: 0,
                    bytes_spitze: peak + frames * 8,
                    bytes_ergebnis_max: resident,
                    ergebnis: Some(key("source")),
                    absicht: None,
                },
                move |s| {
                    let mut pcm = vec![0.0f32; frames as usize * 2];
                    for (n, p) in pcm.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                        p[0] = if n % 31 == 0 { -0.25 } else { 0.25 };
                        p[1] = -0.125;
                    }
                    let raw = TrackPuffer::aus_samples(
                        pcm.into_boxed_slice(),
                        2,
                        48_000,
                        frames as usize,
                    );
                    let q = SamplerQuelle::bauen_fuer_rate(&raw, 48_000, banks, &mut || {
                        s.soll_abbrechen()
                    })?;
                    let bytes = q.payload_bytes() as u64;
                    drop(raw);
                    Ok::<_, String>(Erzeugt::neu(q, bytes))
                },
            )
            .await
            .unwrap();
        let track = TrackPuffer::aus_sampler_leihe(q);
        let mut clip = Clip::default();
        assert!(clip.setze(Some(Arc::clone(&track)), 48_000.0).is_none());
        for step in [0.05, 20.0, 1.0] {
            clip.anschlag(1.0, step);
            let mut voice = clip.neuer_abspieler(1.0, step).unwrap();
            let mut reference = SamplerLeser::default();
            let mut pos = 0.0;
            for _ in 0..64 {
                let expected = track.sampler_mono(pos, step, &mut reference).unwrap();
                assert_eq!(clip.naechstes().to_bits(), expected.to_bits());
                assert_eq!(
                    clip.naechstes_fuer(&mut voice).to_bits(),
                    expected.to_bits()
                );
                pos += step;
            }
        }
        clip.anschlag(1.0, 1.0);
        for n in 0..track.frames() {
            let (l, r) = track.frame(n);
            assert_eq!(clip.naechstes().to_bits(), ((l + r) * 0.5).to_bits());
        }
        assert_eq!(clip.naechstes(), 0.0);
        assert!(clip.ruht());
        let first = clip.neuer_abspieler(1.0, 1.0).unwrap();
        let mut voices = [first; 64];
        crate::haufenzaehler::nullen();
        for n in 0..480 {
            for (i, voice) in voices.iter_mut().enumerate() {
                voice.setze_tonfaktor(0.05 + 19.95 * ((n + i) % 480) as f64 / 479.0);
                let value = clip.naechstes_fuer(voice);
                assert!(value.is_finite());
                assert!(!voice.ruht());
            }
        }
        assert_eq!(
            (
                crate::haufenzaehler::rufe(),
                crate::haufenzaehler::freigegeben()
            ),
            (0, 0)
        );
        drop(clip);
        drop(track);
        for _ in 0..3 {
            broker.haushalt().cache().unbenutzte_entfernen();
        }
        assert_eq!(broker.cachebilanz().bytes, 0);
    }
}
