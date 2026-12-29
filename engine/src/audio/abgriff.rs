//! Der Live-Abgriff: Messbilder jeder Quelle, der gerade jemand zusieht.
//!
//! | Pfad | Wer | Was |
//! |---|---|---|
//! | Callback | [`Zapfstelle`] im Mixer | kopiert je gewählter Quelle den Block in ihren `rtrb`-Ring |
//! | Faden `hades-abgriff` | [`starte`] | rechnet daraus Bilder ([`bild`]) und legt sie aus |
//! | WebSocket `/abgriff` | [`Zuschauer`] | sagt, was zu sehen sein soll, und holt die Bilder ab |
//!
//! ## Messstellen
//!
//! Es gibt [`PLAETZE`] Messstellen. Wer eine Quelle ansehen will, die schon jemand ansieht, teilt sich deren Stelle; eine neue
//! Quelle bekommt eine freie. Niemand verdrängt einen anderen.
//!
//! ## Wo eine Quelle abgegriffen wird
//!
//! Dort, wo sie in die Summe geht: eine Spur hinter Kanalzug, Effekten, Fader, Pan und Ducker (`Mix::messe_spur`), ein Kanal hinter
//! Fader und Crossfader (`engine/liveabgriff.rs`), die Summe hinter der Master-Kette (`callback.rs`), die Musik ohne die Kick hinter
//! dem Clubfilter ihres Sequenzers, das Studio vor dem Hörpegel.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use rtrb::{Consumer, Producer, RingBuffer};
use tokio::sync::watch;

use super::MAX_STIMMEN;
use super::effektfolge::Kette;
use super::ereignisleitung::EreignisStand;
use super::sequenzer::Innen;
use crate::deck::MAX_KANAELE;

mod bild;
mod spalten;
mod uhrwerk;
use bild::{Augenblick, Nachlauf, Rechner, Verlauf, trage_ein};
pub use bild::{Bytefolge, Feinspur, MERKER_GEWUENSCHT, MERKER_SIGNAL, nummeriere, stilles_bild};
pub(crate) use spalten::{Klangspalten, SPALTE_BYTES};
use uhrwerk::Uhrwerk;

/// Die Adresse des globalen Sequenzers in [`Stelle::Spur`]; 0 bis 15 sind die der Decks.
pub const GLOBAL: u8 = u8::MAX;

/// Bilder je Sekunde, die ein Zuschauer verlangen kann.
pub const BILDER_MIN: u32 = 15;
pub const BILDER_MAX: u32 = 60;

/// So viele verschiedene Quellen misst die Engine zugleich.
pub const PLAETZE: usize = 16;

/// So viele können zugleich zusehen. Gerechnet wird je Quelle einmal; ein Zuschauer kostet nur seine Sendungen.
const MAX_ZUSCHAUER: usize = 32;

/// So viele Frames sammelt die Zapfstelle je Quelle, bevor sie in den Ring schreibt.
const PUFFER: usize = 256;

/// Der Tonring einer Quelle fasst eine Viertelsekunde (als Bruchteil einer Sekunde), der Markenring so viele Blöcke.
const RING_TEIL: usize = 4;
const MARKEN: usize = 256;

/// So lange schläft der Faden am Stück, wenn niemand zusieht.
const RUHE: Duration = Duration::from_millis(250);

/// Die Sequenzer der Decks und, dahinter, der globale.
const SEQUENZER: usize = MAX_KANAELE + 1;

/// Welche Quelle gemessen wird.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Stelle {
    #[default]
    Keine,
    /// Eine Spur (ab 0) des Sequenzers `adresse`: [`GLOBAL`] oder die Nummer eines Decks.
    Spur { adresse: u8, stimme: u8 },
    /// Ein Kanal des Pults, ab 0.
    Kanal(u8),
    /// Die Summe hinter der Master-Kette.
    Summe,
    /// Was im Sequenzer `adresse` durch den Clubfilter geht: alles außer der Kick, samt Raum und Echo.
    OhneKick(u8),
    /// Das Stück des Studios, wie es in die Datei geht: hinter seinen Griffen, vor dem Hörpegel.
    Studio,
}

impl Stelle {
    /// In ein Wort, das in ein Atomic passt; 0 heißt keine. Dasselbe Wort trägt das Bild, damit die Oberfläche weiß,
    /// wovon es stammt.
    pub fn kode(self) -> u32 {
        let [art, hoch, tief] = match self {
            Self::Keine => [0; 3],
            Self::Spur { adresse, stimme } => [1, adresse, stimme],
            Self::Kanal(kanal) => [2, 0, kanal],
            Self::Summe => [3, 0, 0],
            Self::OhneKick(adresse) => [4, adresse, 0],
            Self::Studio => [5, 0, 0],
        };
        u32::from_be_bytes([0, art, hoch, tief])
    }

    /// Zurück aus dem Wort. Was keine Quelle nennt, ist keine: kein Index, der später panicken könnte.
    fn aus_kode(kode: u32) -> Self {
        let gibt_es = |adresse: u8| adresse == GLOBAL || usize::from(adresse) < MAX_KANAELE;
        match kode.to_be_bytes() {
            [0, 1, adresse, stimme] if usize::from(stimme) < MAX_STIMMEN && gibt_es(adresse) => {
                Self::Spur { adresse, stimme }
            }
            [0, 2, 0, kanal] if usize::from(kanal) < MAX_KANAELE => Self::Kanal(kanal),
            [0, 3, 0, 0] => Self::Summe,
            [0, 4, adresse, 0] if gibt_es(adresse) => Self::OhneKick(adresse),
            [0, 5, 0, 0] => Self::Studio,
            _ => Self::Keine,
        }
    }

    /// Die Zeitlinie, nach der die Quelle spielt: 0 bis 15 die der Decks, dahinter die globale.
    fn zeitlinie(self) -> usize {
        match self {
            Self::Spur { adresse, .. } | Self::OhneKick(adresse) => linie(adresse),
            Self::Kanal(kanal) => usize::from(kanal),
            Self::Summe | Self::Studio | Self::Keine => MAX_KANAELE,
        }
    }
}

fn linie(adresse: u8) -> usize {
    usize::from(adresse).min(MAX_KANAELE)
}

/// Ein Bild und die Stelle, von der es stammt. Nummer und Hülle fehlen noch: Sie gehören der Verbindung, die es
/// verschickt.
#[derive(Debug, Clone, Copy)]
pub struct Bild {
    pub stelle: Stelle,
    pub bytes: Bytefolge,
    pub fein: Feinspur,
    /// Ob sich etwas bewegt: Es klingt, eine Stimme lebt oder der Transport läuft. Ohne das genügt ein stilles Bild
    /// einmal.
    pub lebt: bool,
}

/// Ein Zuschauer in der Liste.
#[derive(Debug, Clone, Copy)]
struct Eintrag {
    nummer: u64,
    stelle: Stelle,
    /// Seine Messstelle.
    platz: usize,
    bilder: u32,
}

#[derive(Debug, Default)]
struct Liste {
    vergeben: u64,
    eintraege: Vec<Eintrag>,
}

/// Je Messstelle die Bildrate ihres eiligsten Zuschauers, 0 ohne einen.
type Raten = [u32; PLAETZE];

/// Der gemeinsame Stand. Der Callback fasst davon nur `wahl` und `stand` an; das Schloss gehört der Steuer- und der
/// Analyseseite.
#[derive(Debug)]
pub struct Abgriff {
    /// Je Messstelle die gewählte Quelle als [`Stelle::kode`], 0 heißt frei.
    wahl: [AtomicU32; PLAETZE],
    /// Zählt jede Änderung von `wahl`, nach ihr und mit Release: Daran sieht der Callback mit einem Laden, ob er die
    /// Messstellen neu lesen muss.
    stand: AtomicU32,
    zuschauer: Mutex<Liste>,
    geweckt: Condvar,
    bilder: [watch::Sender<Bild>; PLAETZE],
}

fn sperre<T>(schloss: &Mutex<T>) -> MutexGuard<'_, T> {
    schloss.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Abgriff {
    fn neu() -> Self {
        let leer = Bild {
            stelle: Stelle::Keine,
            bytes: stilles_bild(0, 0),
            fein: Feinspur::LEER,
            lebt: false,
        };
        Self {
            wahl: std::array::from_fn(|_| AtomicU32::new(0)),
            stand: AtomicU32::new(0),
            zuschauer: Mutex::new(Liste::default()),
            geweckt: Condvar::new(),
            bilder: std::array::from_fn(|_| watch::Sender::new(leer)),
        }
    }

    /// Meldet einen Zuschauer an. `None`: Alle Plätze sind belegt.
    pub fn zuschauen(self: &Arc<Self>, stelle: Stelle, bilder: u32) -> Option<Zuschauer> {
        let mut liste = sperre(&self.zuschauer);
        if liste.eintraege.len() >= MAX_ZUSCHAUER {
            return None;
        }
        let schon = liste.eintraege.iter().find(|e| e.stelle == stelle);
        let frei = |p: &usize| liste.eintraege.iter().all(|e| e.platz != *p);
        let platz = match schon {
            Some(eintrag) => eintrag.platz,
            None => (0..PLAETZE).find(frei)?,
        };
        liste.vergeben += 1;
        let eintrag = Eintrag {
            nummer: liste.vergeben,
            stelle,
            platz,
            bilder: bilder.clamp(BILDER_MIN, BILDER_MAX),
        };
        liste.eintraege.push(eintrag);
        self.richte_aus(&liste);
        Some(Zuschauer {
            abgriff: Arc::clone(self),
            eintrag,
        })
    }

    /// Stellt nach jeder Änderung der Liste ein, was gemessen wird.
    fn richte_aus(&self, liste: &Liste) {
        for (platz, wahl) in self.wahl.iter().enumerate() {
            let stelle = liste
                .eintraege
                .iter()
                .find(|e| e.platz == platz)
                .map_or(Stelle::Keine, |e| e.stelle);
            wahl.store(stelle.kode(), Ordering::Relaxed);
        }
        self.stand.fetch_add(1, Ordering::Release);
        self.geweckt.notify_all();
    }

    /// Sieht niemand zu, wartet der Aufruf bis zu [`RUHE`] und gibt dann vielleicht `None`.
    fn auftrag(&self) -> Option<Raten> {
        let mut liste = sperre(&self.zuschauer);
        if liste.eintraege.is_empty() {
            (liste, _) = self
                .geweckt
                .wait_timeout(liste, RUHE)
                .unwrap_or_else(PoisonError::into_inner);
        }
        let mut raten: Raten = [0; PLAETZE];
        for e in &liste.eintraege {
            if let Some(rate) = raten.get_mut(e.platz) {
                *rate = e.bilder.max(*rate);
            }
        }
        (!liste.eintraege.is_empty()).then_some(raten)
    }
}

/// Ein angemeldeter Zuschauer. Solange er lebt, wird seine Quelle gemessen; fällt der letzte einer Quelle, ist ihre
/// Messstelle frei.
#[derive(Debug)]
pub struct Zuschauer {
    abgriff: Arc<Abgriff>,
    eintrag: Eintrag,
}

impl Zuschauer {
    /// Ob er genau das an genau diesem Abgriff ansieht.
    pub fn sieht(&self, abgriff: &Arc<Abgriff>, stelle: Stelle, bilder: u32) -> bool {
        Arc::ptr_eq(&self.abgriff, abgriff)
            && self.eintrag.stelle == stelle
            && self.eintrag.bilder == bilder.clamp(BILDER_MIN, BILDER_MAX)
    }

    /// Die Bilder seiner Messstelle. Der Empfänger beginnt mit dem nächsten, nicht mit dem letzten.
    pub fn bilder(&self) -> watch::Receiver<Bild> {
        // Der Platz stammt aus der Vergabe in `zuschauen`; das Minimum hält nur den Index sicher.
        self.abgriff.bilder[self.eintrag.platz.min(PLAETZE - 1)].subscribe()
    }
}

impl Drop for Zuschauer {
    fn drop(&mut self) {
        let mut liste = sperre(&self.abgriff.zuschauer);
        liste.eintraege.retain(|e| e.nummer != self.eintrag.nummer);
        self.abgriff.richte_aus(&liste);
    }
}

/// Was eine Spur am Blockende rechnet: ihr Gerät und ihre Effektkette.
#[derive(Debug, Clone, Copy)]
pub struct Rechenwerte {
    pub innen: Innen,
    pub kette: Kette,
}

impl Rechenwerte {
    pub const NICHTS: Self = Self {
        innen: Innen::NICHTS,
        kette: Kette::KEINE,
    };
}

#[derive(Debug, Clone, Copy)]
struct Marke {
    kode: u32,
    frames: u32,
    /// Der Geräteframe am Blockanfang; `None` ohne Ereignisleitung (Tests).
    ab: Option<u64>,
    werte: Rechenwerte,
}

/// Eine Messstelle im Callback.
#[derive(Debug)]
struct Zapfplatz {
    stelle: Stelle,
    kode: u32,
    ton: Producer<f32>,
    marken: Producer<Marke>,
    puffer: [[f32; 2]; PUFFER],
    belegt: usize,
    /// Frames dieses Blocks, die schon im Ring liegen.
    frames: u32,
    /// Ob der ganze Block in die Ringe passt. Ein halber wäre ein Sprung mitten im Bild; dann lieber keiner, und der
    /// Faden sieht die Lücke an der nächsten Marke.
    passt: bool,
}

impl Zapfplatz {
    #[inline]
    fn frame(&mut self, links: f32, rechts: f32) {
        if let Some(platz) = self.puffer.get_mut(self.belegt) {
            *platz = [links, rechts];
            self.belegt += 1;
        }
        if self.belegt >= PUFFER {
            self.schreibe();
        }
    }

    /// Schreibt, was im Puffer steht, in den Ring.
    fn schreibe(&mut self) {
        let frames = std::mem::take(&mut self.belegt);
        if frames > 0
            && self.passt
            && let Ok(stueck) = self.ton.write_chunk_uninit(2 * frames)
        {
            let werte = stueck.fill_from_iter(self.puffer.iter().take(frames).flatten().copied());
            self.frames = self.frames.wrapping_add((werte / 2) as u32);
        }
    }

    /// Schließt den Block ab: erst der Ton, dann seine Marke.
    fn schliesse(&mut self, ab: Option<u64>, werte: Rechenwerte) {
        self.schreibe();
        let frames = std::mem::take(&mut self.frames);
        if frames > 0 {
            // Der Platz dafür ist am Blockanfang geprüft, und niemand sonst schreibt hier.
            let _ = self.marken.push(Marke {
                kode: self.kode,
                frames,
                ab,
                werte,
            });
        }
    }
}

/// Das Schreibende, im Besitz des Mixers. Kein Schloss, keine Allokation. Ist ein Ring voll, fällt der ganze Block weg:
/// Ein Leser, der eine Viertelsekunde lang nicht drankam, beginnt danach neu.
#[derive(Debug)]
pub struct Zapfstelle {
    abgriff: Arc<Abgriff>,
    /// Der zuletzt gelesene [`Abgriff::stand`].
    stand: u32,
    /// Alle [`PLAETZE`] Messstellen, beim Bau angelegt.
    plaetze: Vec<Zapfplatz>,
    /// Die belegten davon, dicht von vorn.
    belegt: [u8; PLAETZE],
    anzahl: usize,
    /// Je Sequenzer die gemessenen Spuren als Bits.
    spuren: [u64; SEQUENZER],
    ohne_kick: u32,
    ohne_kick_gemeldet: u32,
    /// Die gemessenen Kanäle als Bits.
    kanaele: u16,
    /// Die Messstelle der Summe.
    summe: Option<u8>,
    /// Der Geräteframe am Anfang des laufenden Blocks.
    ab: Option<u64>,
}

impl Zapfstelle {
    /// Einmal je Block, vor seinem ersten Frame. `ab`: der Geräteframe am Blockanfang.
    ///
    /// `melde` bekommt je Sequenzer die Spuren, die er messen soll.
    #[inline]
    pub fn beginne_block(
        &mut self,
        ab: Option<u64>,
        frames: usize,
        mut melde: impl FnMut(u8, u64),
    ) -> bool {
        let stand = self.abgriff.stand.load(Ordering::Acquire);
        if stand == self.stand && self.anzahl == 0 {
            return false;
        }
        let vorher = self.spuren;
        if stand != self.stand {
            self.stand = stand;
            self.lies_wahl();
        }
        for (i, (maske, vorher)) in self.spuren.iter().zip(vorher).enumerate() {
            if *maske != 0 || vorher != 0 {
                melde(if i < MAX_KANAELE { i as u8 } else { GLOBAL }, *maske);
            }
        }
        self.ab = ab;
        for i in self.belegt.iter().take(self.anzahl) {
            if let Some(platz) = self.plaetze.get_mut(usize::from(*i)) {
                platz.belegt = 0;
                platz.frames = 0;
                platz.passt = platz.ton.slots() >= 2 * frames && platz.marken.slots() > 0;
            }
        }
        self.anzahl > 0
    }

    /// Ohne Zuschauer ist es ein Vergleich.
    #[inline]
    pub fn melde_ohne_kick(&mut self, mut melde: impl FnMut(u8, bool)) {
        let mut offen = self.ohne_kick | self.ohne_kick_gemeldet;
        self.ohne_kick_gemeldet = self.ohne_kick;
        while offen != 0 {
            let i = offen.trailing_zeros();
            offen &= offen - 1;
            let adresse = u8::try_from(i)
                .ok()
                .filter(|a| usize::from(*a) < MAX_KANAELE);
            melde(adresse.unwrap_or(GLOBAL), (self.ohne_kick >> i) & 1 != 0);
        }
    }

    /// Liest alle Messstellen neu. Nur nach einer Änderung der Zuschauer.
    fn lies_wahl(&mut self) {
        self.anzahl = 0;
        self.spuren = [0; SEQUENZER];
        self.ohne_kick = 0;
        self.kanaele = 0;
        self.summe = None;
        for (i, (platz, wahl)) in self.plaetze.iter_mut().zip(&self.abgriff.wahl).enumerate() {
            platz.kode = wahl.load(Ordering::Relaxed);
            platz.stelle = Stelle::aus_kode(platz.kode);
            match platz.stelle {
                Stelle::Keine => continue,
                Stelle::Spur { adresse, stimme } => {
                    self.spuren[linie(adresse)] |= 1 << (stimme & 63);
                }
                Stelle::Kanal(kanal) => self.kanaele |= 1 << (kanal & 15),
                Stelle::OhneKick(adresse) => self.ohne_kick |= 1 << linie(adresse),
                Stelle::Studio => {}
                Stelle::Summe => self.summe = Some(i as u8),
            }
            if let Some(belegt) = self.belegt.get_mut(self.anzahl) {
                *belegt = i as u8;
                self.anzahl += 1;
            }
        }
    }

    /// Die gemessenen Kanäle als Bits.
    #[inline]
    pub fn kanaele(&self) -> u16 {
        self.kanaele
    }

    #[inline]
    pub fn frame(&mut self, mut wert: impl FnMut(Stelle) -> (f32, f32)) {
        for i in self.belegt.iter().take(self.anzahl) {
            if let Some(platz) = self.plaetze.get_mut(usize::from(*i))
                && platz.stelle != Stelle::Summe
            {
                let (links, rechts) = wert(platz.stelle);
                platz.frame(links, rechts);
            }
        }
    }

    /// Am Blockende, für alle außer der Summe. `stille`: So viele Frames hat der ruhende Mixer nicht gerechnet, sie
    /// zählen als null. `werte` gibt die Rechenwerte einer Spur.
    pub fn beende_block(&mut self, stille: usize, mut werte: impl FnMut(u8, u8) -> Rechenwerte) {
        for i in self.belegt.iter().take(self.anzahl) {
            let Some(platz) = self.plaetze.get_mut(usize::from(*i)) else {
                continue;
            };
            let werte = match platz.stelle {
                Stelle::Summe => continue,
                Stelle::Spur { adresse, stimme } => werte(adresse, stimme),
                Stelle::Kanal(_) | Stelle::OhneKick(_) | Stelle::Studio | Stelle::Keine => {
                    Rechenwerte::NICHTS
                }
            };
            for _ in 0..stille {
                platz.frame(0.0, 0.0);
            }
            platz.schliesse(self.ab, werte);
        }
    }

    /// Der fertige Block der Summe, hinter der Master-Kette. Von mehr als zwei Kanälen zählen die ersten beiden, ein
    /// einziger steht auf beiden Seiten.
    pub fn summe(&mut self, block: &[f32], kanaele: usize) {
        let Some(platz) = self
            .summe
            .and_then(|i| self.plaetze.get_mut(usize::from(i)))
        else {
            return;
        };
        for frame in block.chunks_exact(kanaele.max(1)) {
            let links = frame.first().copied().unwrap_or(0.0);
            platz.frame(links, frame.get(1).copied().unwrap_or(links));
        }
        platz.schliesse(self.ab, Rechenwerte::NICHTS);
    }
}

/// Eine Messstelle im Faden.
#[derive(Debug)]
struct Leseplatz {
    ton: Consumer<f32>,
    marken: Consumer<Marke>,
    kode: u32,
    /// Der Geräteframe hinter dem letzten gelesenen Block.
    ende: Option<u64>,
    werte: Rechenwerte,
}

impl Leseplatz {
    /// Liest den Ring leer.
    fn lies(&mut self, verlauf: &mut Verlauf) -> bool {
        let mut neu = false;
        while let Ok(marke) = self.marken.pop() {
            let luecke = matches!((self.ende, marke.ab), (Some(ende), Some(ab)) if ende != ab);
            if marke.kode != self.kode || luecke {
                self.kode = marke.kode;
                self.werte = Rechenwerte::NICHTS;
                verlauf.leere();
                neu = true;
            }
            if let Ok(stueck) = self.ton.read_chunk(2 * marke.frames as usize) {
                let (erstes, zweites) = stueck.as_slices();
                verlauf.nimm(erstes);
                verlauf.nimm(zweites);
                stueck.commit_all();
            }
            self.ende = marke.ab.map(|ab| ab + u64::from(marke.frames));
            self.werte.innen = marke.werte.innen;
            self.werte.kette.nimm(&marke.werte.kette);
        }
        neu
    }
}

/// Das Leseende aller Ringe, im Besitz des Fadens.
#[derive(Debug)]
pub struct Leser {
    abgriff: Arc<Abgriff>,
    rate: u32,
    plaetze: Vec<Leseplatz>,
}

/// Baut beide Enden, beim Streamaufbau. Die Ringe sind vorab berührt (`ohr::touched_ring`): Der erste Zugriff im Callback
/// trifft auf keine frische Seite.
pub fn baue(rate: u32) -> (Zapfstelle, Leser) {
    let abgriff = Arc::new(Abgriff::neu());
    let (schreiber, leser) = (0..PLAETZE)
        .map(|_| {
            let (ton_hin, ton_her) =
                super::ohr::touched_ring(2 * (rate as usize / RING_TEIL).max(PUFFER));
            let (marken_hin, marken_her) = markenring();
            let schreiber = Zapfplatz {
                stelle: Stelle::Keine,
                kode: 0,
                ton: ton_hin,
                marken: marken_hin,
                puffer: [[0.0; 2]; PUFFER],
                belegt: 0,
                frames: 0,
                passt: false,
            };
            let leser = Leseplatz {
                ton: ton_her,
                marken: marken_her,
                kode: 0,
                ende: None,
                werte: Rechenwerte::NICHTS,
            };
            (schreiber, leser)
        })
        .unzip();
    (
        Zapfstelle {
            abgriff: Arc::clone(&abgriff),
            stand: 0,
            plaetze: schreiber,
            belegt: [0; PLAETZE],
            anzahl: 0,
            spuren: [0; SEQUENZER],
            ohne_kick: 0,
            ohne_kick_gemeldet: 0,
            kanaele: 0,
            summe: None,
            ab: None,
        },
        Leser {
            abgriff,
            rate,
            plaetze: leser,
        },
    )
}

/// Ein Markenring, einmal ganz beschrieben und geleert.
fn markenring() -> (Producer<Marke>, Consumer<Marke>) {
    let (mut hin, mut her) = RingBuffer::new(MARKEN);
    let leer = Marke {
        kode: 0,
        frames: 0,
        ab: None,
        werte: Rechenwerte::NICHTS,
    };
    while hin.push(leer).is_ok() {}
    while her.pop().is_ok() {}
    (hin, her)
}

/// Startet den Faden `hades-abgriff`. Er endet mit `stop`, spätestens eine [`RUHE`] danach. `zeit`: die bestätigten
/// Stellen der Zeitlinien; ohne sie tragen die Bilder keinen Tick.
pub fn starte(
    leser: Leser,
    stop: Arc<AtomicBool>,
    zeit: Option<Arc<EreignisStand>>,
) -> std::io::Result<Arc<Abgriff>> {
    let abgriff = Arc::clone(&leser.abgriff);
    std::thread::Builder::new()
        .name("hades-abgriff".into())
        .spawn(move || Werkstatt::neu(leser, zeit).laufe(&stop))?;
    Ok(abgriff)
}

/// Was der Faden je Messstelle von Bild zu Bild behält.
#[derive(Debug)]
struct Folge {
    verlauf: Verlauf,
    nachlauf: Nachlauf,
    /// Der Stand des Verlaufs beim letzten Bild.
    stand: u64,
    /// Erreicht es die des Fadens, ist eines fällig.
    takt: u32,
}

/// Der Faden.
#[derive(Debug)]
struct Werkstatt {
    leser: Leser,
    rechner: Rechner,
    uhrwerk: Uhrwerk,
    folgen: Vec<Folge>,
}

impl Werkstatt {
    fn neu(leser: Leser, zeit: Option<Arc<EreignisStand>>) -> Self {
        Self {
            rechner: Rechner::neu(leser.rate),
            uhrwerk: Uhrwerk::neu(zeit, leser.rate),
            folgen: (0..PLAETZE)
                .map(|_| Folge {
                    verlauf: Verlauf::neu(),
                    nachlauf: Nachlauf::default(),
                    stand: 0,
                    takt: 0,
                })
                .collect(),
            leser,
        }
    }

    fn laufe(mut self, stop: &AtomicBool) {
        let mut naechstes = Instant::now();
        while !stop.load(Ordering::Relaxed) {
            let Some(raten) = self.leser.abgriff.auftrag() else {
                continue;
            };
            let hoechste = self.runde(&raten);
            naechstes += Duration::from_secs(1) / hoechste;
            let jetzt = Instant::now();
            match naechstes.checked_duration_since(jetzt) {
                Some(pause) => std::thread::sleep(pause),
                // Zu spät oder eben erst geweckt: von hier an zählen, nichts nachholen.
                None => naechstes = jetzt,
            }
        }
    }

    /// Ein Durchgang: je Quelle ein Bild, sofern neue Frames da sind und ihr Takt es will. Zurück kommt die höchste
    /// verlangte Rate; in ihr läuft der Faden.
    fn runde(&mut self, raten: &Raten) -> u32 {
        let Self {
            leser,
            rechner,
            uhrwerk,
            folgen,
        } = self;
        let hoechste = raten.iter().copied().fold(1, u32::max);
        uhrwerk.beginne();
        for (((platz, folge), rate), auslage) in leser
            .plaetze
            .iter_mut()
            .zip(folgen)
            .zip(raten)
            .zip(&leser.abgriff.bilder)
        {
            if *rate == 0 {
                continue;
            }
            if platz.lies(&mut folge.verlauf) {
                folge.nachlauf = Nachlauf::default();
                folge.takt = hoechste;
            }
            folge.takt = (folge.takt + rate).min(2 * hoechste);
            let gesamt = folge.verlauf.gesamt();
            if folge.takt < hoechste || gesamt == folge.stand {
                continue;
            }
            folge.takt -= hoechste;
            folge.stand = gesamt;
            let stelle = Stelle::aus_kode(platz.kode);
            let wann = platz.ende.map_or(Augenblick::UNBEKANNT, |ende| Augenblick {
                geraet_s: ende as f64 / f64::from(leser.rate),
                plan: uhrwerk.zeit(stelle.zeitlinie(), ende),
            });
            rechner.lade(&folge.verlauf);
            let mut bytes = rechner.bild(&mut folge.nachlauf, gesamt);
            let ist_spur = matches!(stelle, Stelle::Spur { .. });
            trage_ein(&mut bytes, stelle.kode(), ist_spur.then_some(&platz.werte));
            let klingt = platz.werte.innen.klingt();
            platz.werte.kette.beginne();
            auslage.send_replace(Bild {
                stelle,
                lebt: bytes[3] & MERKER_SIGNAL != 0 || wann.plan.is_some() || klingt,
                bytes,
                fein: rechner.feinspur(gesamt, folge.verlauf.anfang(), wann),
            });
        }
        hoechste
    }
}

#[cfg(test)]
mod tests;
