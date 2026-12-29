//! Was am Rechner klingt: der Ton aller anderen Programme, ohne den eigenen.
//!
//! Der Weg. Windows legt zusammen, was alle Programme außer diesem und seinen Kindern gerade spielen, und reicht es in
//! Paketen von knapp elf Millisekunden herüber ([`strom`]). Abgegriffen wird vor dem Lautstärkeregler von Windows: Wer leise
//! hört, nimmt trotzdem voll auf. Ein Mikrofon ist nicht beteiligt.

// Auf Mac und Linux fehlt noch der Strom dahinter.
#![cfg_attr(not(windows), allow(dead_code))]

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use super::dsp::Pegelmesser;

#[cfg(windows)]
mod strom;

/// Die Rate der Aufnahme. Der Tondienst sammelt in Paketen zu 512 Frames bei 48 kHz; bei 44,1 kHz rundet er jedes Paket ab,
/// und die Aufnahme liefe der Uhr davon.
pub(crate) const RATE: u32 = 48_000;
pub(crate) const KANAELE: u16 = 2;
/// So viele Einheiten hat die Uhr der Stempel je Sekunde (100 ns).
const TAKT: u64 = 10_000_000;
/// Kommt so lange nichts, sieht der Faden von selbst nach der Uhr.
const GEDULD: Duration = Duration::from_millis(100);
/// So weit hinter der Uhr füllt er mit Stille auf: Ein Paket ist höchstens 40 ms alt, wenn es gelesen wird.
const NACHLAUF: u64 = TAKT / 10;
/// Kürzere Abstände mitten im Klang sind Rundung, keine Lücke (Frames, 5 ms). Das kürzeste Paket ist doppelt so lang.
const DULDET: u64 = RATE as u64 / 200;
/// Mehr Stille kommt an einer Stelle nie hinein (Frames).
const HOECHSTE_STILLE: u64 = RATE as u64;
/// Danach hört der Mitschnitt von selbst auf (Frames, zehn Minuten): Eine vergessene Aufnahme soll nicht den ganzen Abend
/// mithören. Wer aufnimmt, hört nach Sekunden auf.
const HOECHSTDAUER: u64 = 600 * RATE as u64;
/// So lange darf das Öffnen dauern.
const OEFFNEN_FRIST: Duration = Duration::from_secs(4);

#[derive(Debug, Default)]
pub(crate) struct Stand {
    spitze: AtomicU32,
    rms: AtomicU32,
    hoechst: AtomicU32,
    luecken: AtomicU32,
    verworfen: AtomicU64,
    fehler: Mutex<Option<String>>,
}

impl Stand {
    /// Spitze (fällt wie jede Anzeige ab) und Effektivwert, linear.
    pub(crate) fn pegel(&self) -> (f32, f32) {
        let lies = |a: &AtomicU32| f32::from_bits(a.load(Ordering::Relaxed));
        (lies(&self.spitze), lies(&self.rms))
    }

    pub(crate) fn hoechst(&self) -> f32 {
        f32::from_bits(self.hoechst.load(Ordering::Relaxed))
    }

    /// An wie vielen Stellen mitten im Klang etwas fehlt, weil der Rechner den Faden zu lange anhielt.
    pub(crate) fn luecken(&self) -> u32 {
        self.luecken.load(Ordering::Relaxed)
    }

    pub(crate) fn verworfen(&self) -> u64 {
        self.verworfen.load(Ordering::Relaxed)
    }

    pub(crate) fn fehler(&self) -> Option<String> {
        self.fehler
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn scheitert(&self, grund: String) {
        *self.fehler.lock().unwrap_or_else(|e| e.into_inner()) = Some(grund);
    }
}

/// Der laufende Mitschnitt.
#[derive(Debug)]
pub(crate) struct Rechnerton {
    stand: Arc<Stand>,
    halt: Arc<AtomicBool>,
    faden: Option<JoinHandle<()>>,
}

/// Beginnt zuzuhören und kehrt zurück, sobald der Strom läuft.
#[cfg(windows)]
pub(crate) fn starte(ziel: rtrb::Producer<f32>) -> Result<Rechnerton, String> {
    Rechnerton::mit(ziel, strom::Strom::oeffne)
}

#[cfg(not(windows))]
pub(crate) fn starte(_ziel: rtrb::Producer<f32>) -> Result<Rechnerton, String> {
    Err("Was andere Programme spielen, gibt nur Windows heraus.".into())
}

impl Rechnerton {
    /// Öffnet die Quelle auf einem eigenen Faden und liest sie dort, bis der Mitschnitt fällt.
    pub(crate) fn mit<Q: Paketquelle>(
        ziel: rtrb::Producer<f32>,
        oeffne: impl FnOnce() -> Result<Q, String> + Send + 'static,
    ) -> Result<Self, String> {
        let stand = Arc::new(Stand::default());
        let halt = Arc::new(AtomicBool::new(false));
        let (melde, gemeldet) = mpsc::sync_channel(1);
        let (mein_stand, mein_halt) = (Arc::clone(&stand), Arc::clone(&halt));
        let faden = std::thread::Builder::new()
            .name("hades-rechnerton".into())
            .spawn(move || {
                let mut quelle = match oeffne() {
                    Ok(quelle) => quelle,
                    Err(grund) => {
                        let _ = melde.send(Err(grund));
                        return;
                    }
                };
                let mut schrift = Mitschrift::neu(ziel, Arc::clone(&mein_stand), quelle.jetzt());
                if melde.send(Ok(())).is_err() {
                    return;
                }
                if let Err(grund) = horche(&mut quelle, &mut schrift, &mein_halt) {
                    mein_stand.scheitert(grund);
                }
            })
            .map_err(|e| {
                format!("Der Faden für den Ton des Rechners ließ sich nicht starten: {e}")
            })?;
        let mut ton = Self {
            stand,
            halt,
            faden: Some(faden),
        };
        match gemeldet.recv_timeout(OEFFNEN_FRIST) {
            Ok(Ok(())) => Ok(ton),
            Ok(Err(grund)) => Err(grund),
            Err(_) => {
                // Auf den Faden zu warten hieße mitzuhängen. Er sieht den Halt, sobald Windows zurückkommt.
                ton.halt.store(true, Ordering::Release);
                ton.faden = None;
                Err("Windows antwortet nicht. Versuch es noch einmal.".into())
            }
        }
    }

    pub(crate) fn stand(&self) -> &Arc<Stand> {
        &self.stand
    }
}

impl Drop for Rechnerton {
    fn drop(&mut self) {
        self.halt.store(true, Ordering::Release);
        if let Some(faden) = self.faden.take() {
            let _ = faden.join();
        }
    }
}

/// Der Ton eines Pakets, beide Kanäle verschränkt.
pub(crate) enum Ton<'a> {
    Klang(&'a [f32]),
    /// So viele Frames, die Windows selbst als still meldet; ihr Inhalt gilt nicht.
    Stille(u64),
}

/// Woher die Pakete kommen: im Betrieb Windows, in den Proben eine gerechnete Folge.
pub(crate) trait Paketquelle {
    /// Wartet auf das nächste Paket, höchstens [`GEDULD`].
    fn warte(&mut self) -> Result<(), String>;
    /// Gibt das nächste Paket weiter. `false`: Es liegt keines da.
    fn naechstes(&mut self, nimm: &mut dyn FnMut(Option<u64>, Ton<'_>)) -> Result<bool, String>;
    /// Die Uhr, nach der die Stempel gehen (100 ns).
    fn jetzt(&self) -> u64;
}

fn horche(
    quelle: &mut impl Paketquelle,
    schrift: &mut Mitschrift,
    halt: &AtomicBool,
) -> Result<(), String> {
    while !halt.load(Ordering::Acquire) {
        quelle.warte()?;
        while quelle.naechstes(&mut |wann, ton| schrift.paket(wann, ton))? {}
        schrift.stille_bis(quelle.jetzt().saturating_sub(NACHLAUF));
        if schrift.bis >= HOECHSTDAUER {
            return Err("Nach zehn Minuten hört die Aufnahme auf".into());
        }
    }
    Ok(())
}

/// Legt die Pakete lückenlos hintereinander in den Ring und misst dabei mit.
struct Mitschrift {
    ziel: rtrb::Producer<f32>,
    stand: Arc<Stand>,
    pegel: Pegelmesser,
    /// Zu dieser Uhrzeit beginnt die Datei.
    beginn: u64,
    /// So viele Frames nach dem Beginn endet, was bisher darin steht.
    bis: u64,
    /// Eine Lücke in der Stille ist keine.
    klang: bool,
}

impl Mitschrift {
    fn neu(ziel: rtrb::Producer<f32>, stand: Arc<Stand>, beginn: u64) -> Self {
        Self {
            ziel,
            stand,
            pegel: Pegelmesser::neu(RATE as f32),
            beginn,
            bis: 0,
            klang: false,
        }
    }

    fn paket(&mut self, wann: Option<u64>, ton: Ton<'_>) {
        let ab = wann.map_or(self.bis, |w| self.stelle(w));
        let fehlt = ab.saturating_sub(self.bis);
        // In der Stille gilt der Stempel auf den Frame genau: Dort knackst nichts.
        if fehlt >= if self.klang { DULDET } else { 1 } {
            let mitten_im_klang =
                self.klang && matches!(ton, Ton::Klang(s) if s.iter().take(2).any(|x| *x != 0.0));
            self.stand
                .luecken
                .fetch_add(u32::from(mitten_im_klang), Ordering::Relaxed);
            self.stille(fehlt);
        }
        let frames = match ton {
            Ton::Klang(samples) => {
                self.klinge(samples);
                samples.len() as u64 / u64::from(KANAELE)
            }
            Ton::Stille(frames) => {
                self.stille(frames);
                frames
            }
        };
        // Der Stempel gilt, nicht die Summe der Pakete: Zwei Uhren laufen nie ganz gleich, und keine Rundung sammelt sich an.
        self.bis = self.bis.max(ab + frames);
    }

    fn stille_bis(&mut self, wann: u64) {
        let ab = self.stelle(wann);
        if ab > self.bis {
            self.stille(ab - self.bis);
            self.bis = ab;
        }
    }

    /// Eine Uhrzeit als Frame der Datei, gerundet.
    fn stelle(&self, wann: u64) -> u64 {
        let seit = wann.saturating_sub(self.beginn);
        (seit.saturating_mul(u64::from(RATE)) + TAKT / 2) / TAKT
    }

    fn klinge(&mut self, samples: &[f32]) {
        let (mut spitze, mut quadrate) = (0.0f32, 0.0f64);
        for x in samples.iter().map(heil) {
            spitze = spitze.max(x.abs());
            quadrate += f64::from(x) * f64::from(x);
        }
        let frames = samples.len() / usize::from(KANAELE);
        self.messe(spitze, quadrate / f64::from(KANAELE), frames);
        self.klang = samples.iter().rev().take(2).any(|x| *x != 0.0);
        self.lege(samples.len(), samples.iter().map(heil));
    }

    fn stille(&mut self, frames: u64) {
        let frames = frames.min(HOECHSTE_STILLE) as usize;
        self.messe(0.0, 0.0, frames);
        self.klang = false;
        let samples = frames * usize::from(KANAELE);
        self.lege(samples, std::iter::repeat_n(0.0, samples));
    }

    /// So viele ganze Frames, wie der Ring noch nimmt; der Rest wird gezählt.
    fn lege(&mut self, samples: usize, werte: impl Iterator<Item = f32>) {
        let kanaele = usize::from(KANAELE);
        let passt = samples.min(self.ziel.slots() / kanaele * kanaele);
        let genommen = match self.ziel.write_chunk_uninit(passt) {
            Ok(platz) => platz.fill_from_iter(werte),
            Err(_) => 0,
        };
        self.stand
            .verworfen
            .fetch_add((samples - genommen) as u64, Ordering::Relaxed);
    }

    fn messe(&mut self, spitze: f32, quadrate: f64, frames: usize) {
        self.pegel.block(spitze, quadrate, frames);
        let schreibe = |a: &AtomicU32, w: f32| a.store(w.to_bits(), Ordering::Relaxed);
        schreibe(&self.stand.spitze, self.pegel.spitze());
        schreibe(&self.stand.rms, self.pegel.rms());
        schreibe(&self.stand.hoechst, self.pegel.gehalten());
    }
}

/// Was ein fremdes Programm schickt, muss keine Zahl sein.
fn heil(x: &f32) -> f32 {
    if x.is_finite() { *x } else { 0.0 }
}

#[cfg(test)]
pub(crate) mod proben {
    //! Eine gerechnete Quelle: Pakete zu 512 Frames, wie Windows sie schickt, mit Pausen und Ausfällen nach Plan.
    use super::*;

    pub(crate) const PAKET: usize = 512;
    /// Der Beginn der Folge auf der Stempeluhr.
    const BEGINN: u64 = 5 * TAKT;

    /// Wann das Paket mit dieser Nummer beginnt.
    pub(crate) fn wann(nr: usize) -> u64 {
        BEGINN + (nr * PAKET) as u64 * TAKT / u64::from(RATE)
    }

    /// Der Frame `i` der gerechneten Aufnahme; nie null, damit jede Stille auffällt.
    pub(crate) fn frame(i: usize) -> [f32; 2] {
        let x = (i % 1000) as f32 / 2000.0 + 0.1;
        [x, -x]
    }

    pub(crate) struct Folge {
        uhr: u64,
        /// Je Paket: seine Nummer auf der Zeitachse und ob es klingt.
        pakete: std::vec::IntoIter<(usize, bool)>,
        bereit: Option<(usize, bool)>,
        /// Danach reißt der Strom ab; sonst wartet sie, bis jemand anhält.
        reisst: bool,
    }

    impl Folge {
        pub(crate) fn neu(pakete: Vec<(usize, bool)>, reisst: bool) -> Self {
            Self {
                uhr: BEGINN,
                pakete: pakete.into_iter(),
                bereit: None,
                reisst,
            }
        }
    }

    impl Paketquelle for Folge {
        fn warte(&mut self) -> Result<(), String> {
            match self.pakete.next() {
                Some((nr, klingt)) => {
                    let da = wann(nr + 1);
                    // Kommt lange nichts, wacht der Faden trotzdem alle hundert Millisekunden auf.
                    if da > self.uhr + TAKT / 10 {
                        self.uhr += TAKT / 10;
                        let rest: Vec<_> = std::iter::once((nr, klingt))
                            .chain(self.pakete.by_ref())
                            .collect();
                        self.pakete = rest.into_iter();
                    } else {
                        self.uhr = da;
                        self.bereit = Some((nr, klingt));
                    }
                }
                None if self.reisst => return Err("abgerissen".into()),
                None => std::thread::sleep(Duration::from_millis(1)),
            }
            Ok(())
        }

        fn naechstes(
            &mut self,
            nimm: &mut dyn FnMut(Option<u64>, Ton<'_>),
        ) -> Result<bool, String> {
            let Some((nr, klingt)) = self.bereit.take() else {
                return Ok(false);
            };
            if klingt {
                let samples: Vec<f32> = (nr * PAKET..(nr + 1) * PAKET).flat_map(frame).collect();
                nimm(Some(wann(nr)), Ton::Klang(&samples));
            } else {
                nimm(Some(wann(nr)), Ton::Stille(PAKET as u64));
            }
            Ok(true)
        }

        fn jetzt(&self) -> u64 {
            self.uhr
        }
    }
}

#[cfg(test)]
mod tests {
    use super::proben::*;
    use super::*;

    /// Lässt eine Folge laufen, bis sie abreißt, und gibt heraus, was im Ring liegt.
    fn schreibe_mit(pakete: Vec<(usize, bool)>) -> (Vec<f32>, Arc<Stand>) {
        let (schreiben, mut lesen) = rtrb::RingBuffer::new(20 * RATE as usize);
        let stand = Arc::new(Stand::default());
        let mut quelle = Folge::neu(pakete, true);
        let mut schrift = Mitschrift::neu(schreiben, Arc::clone(&stand), quelle.jetzt());
        let ende = horche(&mut quelle, &mut schrift, &AtomicBool::new(false));
        assert_eq!(ende, Err("abgerissen".to_string()));
        let n = lesen.slots();
        (lesen.read_chunk(n).unwrap().into_iter().collect(), stand)
    }

    fn klang(von: usize, bis: usize) -> impl Iterator<Item = f32> {
        (von * PAKET..bis * PAKET).flat_map(frame)
    }

    #[test]
    fn was_ankommt_steht_frame_fuer_frame_in_der_aufnahme() {
        let (da, stand) = schreibe_mit((0..94).map(|i| (i, true)).collect());
        assert!(da.iter().copied().eq(klang(0, 94)));
        assert_eq!((stand.luecken(), stand.verworfen()), (0, 0));
        assert!(
            (stand.hoechst() - 0.5995).abs() < 1e-3,
            "{}",
            stand.hoechst()
        );
    }

    /// Windows verwirft wortlos, was zu lange liegt. Danach steht alles wieder an seiner Stelle, und die Lücke ist gezählt.
    #[test]
    fn eine_luecke_im_klang_wird_stille_und_verschiebt_nichts() {
        let pakete = (0..40).filter(|i| !(17..20).contains(i)).map(|i| (i, true));
        let (da, stand) = schreibe_mit(pakete.collect());
        assert_eq!(da.len(), 2 * 40 * PAKET);
        assert!(da[..2 * 17 * PAKET].iter().copied().eq(klang(0, 17)));
        assert!(da[2 * 17 * PAKET..2 * 20 * PAKET].iter().all(|x| *x == 0.0));
        assert!(da[2 * 20 * PAKET..].iter().copied().eq(klang(20, 40)));
        assert_eq!(stand.luecken(), 1);
    }

    /// Zwei Sekunden Pause sind zwei Sekunden Stille: ob Windows darin stille Pakete schickt oder gar keine.
    #[test]
    fn eine_pause_bleibt_so_lang_wie_sie_war() {
        let pause = 20..20 + 2 * RATE as usize / PAKET;
        for schweigt in [false, true] {
            let pakete = (0..pause.end + 10)
                .filter(|i| !(schweigt && pause.contains(i)))
                .map(|i| (i, !pause.contains(&i)));
            let (da, stand) = schreibe_mit(pakete.collect());
            let still = da.iter().filter(|x| **x == 0.0).count() / 2;
            assert_eq!(still, pause.len() * PAKET, "schweigt: {schweigt}");
            assert_eq!(da.len(), 2 * (pause.end + 10) * PAKET);
            let danach = &da[2 * pause.end * PAKET..];
            assert!(danach.iter().copied().eq(klang(pause.end, pause.end + 10)));
            assert_eq!(stand.luecken(), 0, "schweigt: {schweigt}");
        }
    }

    #[test]
    fn eine_luecke_in_der_stille_ist_keine() {
        let pakete = (0..40)
            .filter(|i| !(17..20).contains(i))
            .map(|i| (i, i != 16));
        let (da, stand) = schreibe_mit(pakete.collect());
        assert_eq!(da.len(), 2 * 40 * PAKET);
        assert_eq!(stand.luecken(), 0);
    }

    /// Der erste Griff legt die Zeit fest: Bis das erste Paket kommt, ist Stille.
    #[test]
    fn die_aufnahme_beginnt_mit_dem_druck() {
        let (da, stand) = schreibe_mit((3..9).map(|i| (i, true)).collect());
        assert!(da[..2 * 3 * PAKET].iter().all(|x| *x == 0.0));
        assert!(da[2 * 3 * PAKET..].iter().copied().eq(klang(3, 9)));
        assert_eq!(stand.luecken(), 0);
    }

    /// Stand der ganze Rechner, füllt nicht eine Stunde Stille den Ring.
    #[test]
    fn nach_einem_langen_halt_geht_es_mit_kurzer_stille_weiter() {
        let (schreiben, lesen) = rtrb::RingBuffer::new(8 * RATE as usize);
        let stand = Arc::new(Stand::default());
        let mut schrift = Mitschrift::neu(schreiben, Arc::clone(&stand), 0);
        let ton: Vec<f32> = (0..PAKET).flat_map(frame).collect();
        schrift.paket(Some(3600 * TAKT), Ton::Klang(&ton));
        assert_eq!(lesen.slots(), 2 * (RATE as usize + PAKET));
        assert_eq!(stand.verworfen(), 0);
    }

    /// Kommt die Platte nicht mit, fehlen ganze Frames, und sie sind gezählt: Links bleibt links.
    #[test]
    fn ein_voller_ring_verliert_ganze_frames_und_zaehlt_sie() {
        let (schreiben, mut lesen) = rtrb::RingBuffer::new(2 * PAKET + 7);
        let stand = Arc::new(Stand::default());
        let mut schrift = Mitschrift::neu(schreiben, Arc::clone(&stand), wann(0));
        let ton: Vec<f32> = (0..PAKET).flat_map(frame).collect();
        schrift.paket(Some(wann(0)), Ton::Klang(&ton));
        schrift.paket(Some(wann(1)), Ton::Klang(&ton));
        assert_eq!(stand.verworfen(), 2 * PAKET as u64 - 6);
        let da: Vec<f32> = lesen
            .read_chunk(2 * PAKET + 6)
            .unwrap()
            .into_iter()
            .collect();
        assert!(
            da.as_chunks::<2>()
                .0
                .iter()
                .all(|f| f[0] > 0.0 && f[1] == -f[0])
        );
    }

    #[test]
    fn was_keine_zahl_ist_wird_stille() {
        let (schreiben, mut lesen) = rtrb::RingBuffer::new(8);
        let stand = Arc::new(Stand::default());
        let mut schrift = Mitschrift::neu(schreiben, Arc::clone(&stand), 0);
        schrift.paket(
            None,
            Ton::Klang(&[0.5, f32::NAN, f32::INFINITY, -0.25, f32::NEG_INFINITY, 0.1]),
        );
        let da: Vec<f32> = lesen.read_chunk(6).unwrap().into_iter().collect();
        assert_eq!(da, [0.5, 0.0, 0.0, -0.25, 0.0, 0.1]);
        assert_eq!(stand.hoechst(), 0.5);
    }

    /// Eine vergessene Aufnahme hört auf und sagt es.
    #[test]
    fn nach_zehn_minuten_ist_schluss() {
        let grenze = HOECHSTDAUER as usize / PAKET;
        for (letztes, ende) in [
            (grenze + 1, "Nach zehn Minuten hört die Aufnahme auf"),
            (grenze - 94, "abgerissen"),
        ] {
            let (schreiben, _lesen) = rtrb::RingBuffer::new(8 * PAKET);
            let mut quelle = Folge::neu(vec![(letztes, true)], true);
            let mut schrift =
                Mitschrift::neu(schreiben, Arc::new(Stand::default()), quelle.jetzt());
            let grund = horche(&mut quelle, &mut schrift, &AtomicBool::new(false));
            assert_eq!(grund.unwrap_err(), ende);
        }
    }

    /// Kennt Windows die Zeit eines Pakets nicht, schließt es an das vorige an.
    #[test]
    fn ein_paket_ohne_stempel_schliesst_an() {
        let (schreiben, lesen) = rtrb::RingBuffer::new(8 * PAKET);
        let stand = Arc::new(Stand::default());
        let mut schrift = Mitschrift::neu(schreiben, Arc::clone(&stand), wann(0));
        let ton: Vec<f32> = (0..PAKET).flat_map(frame).collect();
        for wann in [Some(wann(0)), None, Some(wann(2))] {
            schrift.paket(wann, Ton::Klang(&ton));
        }
        assert_eq!(lesen.slots(), 2 * 3 * PAKET);
        assert_eq!(stand.luecken(), 0);
    }

    /// Der Faden meldet sich erst, wenn der Strom läuft; scheitert das Öffnen, gibt es seinen Satz und keinen Faden.
    #[test]
    fn wer_nicht_oeffnen_kann_sagt_warum() {
        let (schreiben, _lesen) = rtrb::RingBuffer::new(8);
        let absage = Rechnerton::mit(schreiben, || Err::<Folge, _>("kein Tondienst".to_string()));
        assert_eq!(absage.map(|_| ()).unwrap_err(), "kein Tondienst");
    }

    #[test]
    fn fallen_lassen_haelt_an_und_ein_abriss_wird_gemerkt() {
        let (schreiben, mut lesen) = rtrb::RingBuffer::new(8 * RATE as usize);
        let ton = Rechnerton::mit(schreiben, || {
            Ok(Folge::neu((0..30).map(|i| (i, true)).collect(), false))
        })
        .unwrap();
        let stand = Arc::clone(ton.stand());
        warte_bis(|| lesen.slots() == 2 * 30 * PAKET);
        drop(ton);
        assert_eq!(stand.fehler(), None);
        let da: Vec<f32> = lesen
            .read_chunk(2 * 30 * PAKET)
            .unwrap()
            .into_iter()
            .collect();
        assert!(da.iter().copied().eq(klang(0, 30)));

        let (schreiben, _lesen) = rtrb::RingBuffer::new(8 * PAKET);
        let ton = Rechnerton::mit(schreiben, || Ok(Folge::neu(vec![(0, true)], true))).unwrap();
        warte_bis(|| ton.stand().fehler().is_some());
        assert_eq!(ton.stand().fehler().as_deref(), Some("abgerissen"));
    }

    fn warte_bis(gilt: impl Fn() -> bool) {
        for _ in 0..5_000 {
            if gilt() {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("fünf Sekunden sind um");
    }
}
