//! Der Mikrofon-Eingang — der erste Strom, der in die Engine hinein läuft.
//!
//! [`Eingangsringe::fuelle`] und der Fehler-Callback laufen im Echtzeit-Thread
//! des Eingangsgeräts. Der Rest dieser Datei baut auf und meldet.
//!
//! ## Zwei Ringe, nicht einer
//!
//! Die Datei will jeden Frame und darf dafür Latenz haben; das Mithören will kleine
//! Latenz und darf dafür Frames verlieren. Ein gemeinsamer Ring könnte nur eines
//! von beidem.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rtrb::{Consumer, Producer, RingBuffer};
use tracing::{info, warn};

use super::AufnahmeGrenze;
use super::dsp::{Glaetter, Pegelmesser};
use super::telemetrie::fehlercode;

/// Dieselben zwei Sekunden wie beim Master (`aufnahme::PUFFER_SEKUNDEN`) und
/// aus demselben Grund: Sie decken die üblichen Aussetzer des Betriebssystems
/// ab. Bei 48 kHz mono in `f32` sind das 384 KB.
const DATEI_SEKUNDEN: usize = crate::aufnahme::PUFFER_SEKUNDEN;

/// Wie viele Werte der Datei-Ring bei dieser Rate und Kanalzahl fasst.
///
/// Der Rückfall ist ein ganzer Frame, nicht zwei Werte. Eine Rate von null
/// meldet kein WASAPI-Gerät — die Zusicherung hängt trotzdem hier und nicht an der
/// Gutmütigkeit des Treibers.
fn datei_kapazitaet(rate: u32, kanaele: std::num::NonZeroUsize) -> usize {
    (rate as usize * kanaele.get() * DATEI_SEKUNDEN).max(kanaele.get())
}

/// Wie viel der Monitor-Ring fasst, in Sekunden.
///
/// Dieselbe Zahl wie `bus::KAPAZITAET_S` und aus demselben Grund: Der Ring
/// kostet ein paar Dutzend Kilobyte, und ein zu kleiner wäre bei jedem
/// Lastspitzchen voll.
const MONITOR_KAPAZITAET_S: f32 = 0.25;

/// Wie viele Millisekunden im Monitor-Ring stehen sollen, bevor das Mithören
/// beginnt.
///
/// Dieselben 20 ms wie `bus::ZIEL_MS` — zwei Perioden zu je 10 ms. Weniger wäre ein
/// Unterlauf bei jedem Jitter, mehr wäre hörbarer Versatz.
const MONITOR_ZIEL_MS: f32 = 20.0;

/// Wie schnell das Mithören ein- und ausblendet, in Millisekunden.
///
/// Dieselbe Zeitkonstante wie der Kanalfader (`TAU_GAIN_MS` in `engine.rs`):
/// Ein harter Sprung von null auf voll ist ein Knacks, und ein Mikrofon, das
/// auf die Anlage geschaltet wird, ist der denkbar schlechteste Ort dafür.
const TAU_MITHOEREN_MS: f32 = 10.0;

/// Wie lange nach dem Start gemessen wird, bevor die Periode im Log steht.
///
/// Eine Sekunde ist bei ~10 ms Periode rund hundert Blöcke — genug für einen
/// Mittelwert, der nicht vom ersten Block lebt, und kurz genug, dass niemand
/// auf den Aufbau wartet: Der Stream läuft längst, gemessen wird nebenher.
const MESSFENSTER: Duration = Duration::from_millis(1200);

#[derive(Debug, Default)]
pub struct MikroStand {
    /// Ein eigener Zähler und nicht der Herzschlag des Masters: Der Eingang
    /// hat seine eigene Uhr und kann still stehen, während die Ausgabe läuft.
    pub bloecke: AtomicU64,
    pub frames: AtomicU64,
    /// Frames des letzten Blocks.
    pub block_frames: AtomicU32,
    /// Der grösste bisher gesehene Block, in Frames.
    ///
    /// WASAPI ruft den Eingangs-Callback in einer `GetNextPacketSize`-Schleife
    /// auf, mehrfach je Ereignis und mit verschieden grossen Blöcken
    /// (cpal 0.18.2, `host/wasapi/stream.rs`). Ein Mittelwert allein
    /// verschwiege das; diese Zahl zeigt es.
    pub block_frames_max: AtomicU32,
    pub block_frames_min: AtomicU32,
    pub format_bestaetigt: AtomicBool,
    /// Wie alt die Daten beim Eintreffen sind, in Mikrosekunden.
    pub latenz_us: AtomicU32,
    /// Bei vollem Ring wird verworfen, nie gewartet: Dies ist der
    /// Echtzeit-Thread, und ein wartender Callback reisst den Strom ab.
    pub verworfen: AtomicU64,
    pub ueberlauf: AtomicU64,
    /// Wie oft der Monitor-Ring beim Mithören leer war.
    pub unterlauf: AtomicU64,
    /// Der letzte Fehlercode des Eingangsstreams ([`fehlercode`]).
    ///
    /// Ein eigenes Feld und nicht die Telemetrie des Masters.
    pub letzter_fehler: AtomicU32,
    /// Wie oft cpal am Eingang einen Fehler gemeldet hat.
    pub fehler_zaehler: AtomicU64,

    spitze_bits: AtomicU32,
    rms_bits: AtomicU32,
    gehalten_bits: AtomicU32,
}

impl MikroStand {
    /// Setzt den Pegel — aus dem Echtzeit-Thread, drei `store`.
    fn setze_pegel(&self, spitze: f32, rms: f32, gehalten: f32) {
        self.spitze_bits.store(spitze.to_bits(), Ordering::Relaxed);
        self.rms_bits.store(rms.to_bits(), Ordering::Relaxed);
        self.gehalten_bits
            .store(gehalten.to_bits(), Ordering::Relaxed);
    }

    /// Momentane Spitze, linear.
    pub fn spitze(&self) -> f32 {
        f32::from_bits(self.spitze_bits.load(Ordering::Relaxed))
    }

    /// Geglätteter Effektivwert, linear.
    pub fn rms(&self) -> f32 {
        f32::from_bits(self.rms_bits.load(Ordering::Relaxed))
    }

    pub fn gehalten(&self) -> f32 {
        f32::from_bits(self.gehalten_bits.load(Ordering::Relaxed))
    }

    /// Die mittlere Blockgrösse in Frames, oder `None` ohne einen Block.
    fn mittlere_block_frames(&self) -> Option<f64> {
        let bloecke = self.bloecke.load(Ordering::Relaxed);
        if bloecke == 0 {
            return None;
        }
        Some(self.frames.load(Ordering::Relaxed) as f64 / bloecke as f64)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum MikroFehler {
    #[error("Eingabegeräte nicht aufzählbar: {0}")]
    NichtAufzaehlbar(String),
    #[error("Mikrofon {0} ist nicht da.")]
    NichtDa(String),
    #[error("Mikrofon {geraet}: Konfiguration nicht lesbar ({grund})")]
    Konfiguration { geraet: String, grund: String },
    #[error("Mikrofon {geraet} bietet nur {format}. DJ HADES rechnet in f32.")]
    Sampleformat { geraet: String, format: String },
    #[cfg_attr(
        windows,
        error(
            "Windows verweigert den Zugriff auf {0}. Einstellungen → Datenschutz und Sicherheit → Mikrofon."
        )
    )]
    #[cfg_attr(
        target_os = "macos",
        error(
            "Der Mac gibt {0} nicht frei. Systemeinstellungen → Datenschutz & Sicherheit → Mikrofon."
        )
    )]
    #[cfg_attr(
        not(any(windows, target_os = "macos")),
        error("Das System verweigert den Zugriff auf {0}.")
    )]
    Rechte(String),
    #[error("{0} ist gerade von einem anderen Programm belegt.")]
    Belegt(String),
    #[error("Mikrofon {geraet}: Eingangsstrom liess sich nicht bauen ({grund})")]
    StreamBau { geraet: String, grund: String },
    #[error("Mikrofon {geraet}: Eingangsstrom liess sich nicht starten ({grund})")]
    StreamStart { geraet: String, grund: String },
    #[error("Eingangs-Thread liess sich nicht starten: {0}")]
    Thread(String),
}

impl MikroFehler {
    /// Übersetzt einen cpal-Fehler beim Streambau in den passenden Satz.
    ///
    /// Der Berechtigungsfall bekommt seinen eigenen Satz.
    fn aus_bau(geraet: &str, fehler: &cpal::Error) -> Self {
        match fehler.kind() {
            cpal::ErrorKind::PermissionDenied => MikroFehler::Rechte(geraet.to_string()),
            cpal::ErrorKind::DeviceBusy => MikroFehler::Belegt(geraet.to_string()),
            _ => MikroFehler::StreamBau {
                geraet: geraet.to_string(),
                grund: fehler.to_string(),
            },
        }
    }
}

/// Ein Eingabegerät, wie es die Oberfläche zur Auswahl anbietet.
///
/// Dasselbe Bündel wie [`super::GeraeteInfo`] für Ausgänge, und bewusst ein
/// eigener Typ: Die beiden Listen dürfen sich nie vermischen. Ein
/// Ausgabegerät als Eingang aufgemacht schaltet unter WASAPI das
/// Loopback der Anlage ein (cpal 0.18.2, `host/wasapi/device.rs`) — das ist
/// ein Werkzeug für einen Prüflauf von Hand, kein Mikrofon.
#[derive(Debug, Clone)]
pub struct EingangInfo {
    pub name: String,
    pub endpunkt_id: Option<String>,
    /// Ob Windows dieses Gerät als Standard-Eingang führt.
    pub standard: bool,
    pub abtastrate: Option<u32>,
    pub kanaele: Option<u16>,
    /// Ob die Engine darüber aufnehmen kann. Sie rechnet in `f32`, und der
    /// Eingang bekommt keine Formatwandlung von WASAPI.
    pub nutzbar: bool,
}

/// Die Leseseite des Monitor-Rings.
///
/// `allow(dead_code)`: Der Ring muss hier entstehen, weil er sonst beim
/// Einschalten des Mithörens im Echtzeitpfad entstünde. Wer ihn liest, ist der
/// Master-Callback, und der bekommt ihn mit dem Monitoring.
#[allow(dead_code)]
#[derive(Debug)]
pub struct Monitorseite {
    /// Der Lese-Griff. Wandert später in den Master-Callback.
    pub puffer: Option<Consumer<f32>>,
    /// Schaltet den Abgriff im Eingangs-Callback ein.
    pub an: Arc<AtomicBool>,
    /// Wie viele Stereo-Frames vorgehalten werden, bevor gespielt wird.
    pub ziel_frames: usize,
}

/// Was der Master-Callback zum Mithören braucht: Ring, Zähler, Vorfüllung.
///
/// Wandert als Ganzes durch den Befehlsring in den Mixer. Ein eigener Typ und nicht
/// drei Felder im Befehl: Die drei gehören zusammen — ein Ring ohne seine
/// Zielfüllung ist unbrauchbar, und ein Zähler ohne seinen Ring zählt für den
/// falschen.
impl std::fmt::Debug for Mithoerring {
    /// Ein Ringgriff hat nichts zu zeigen ausser seiner Zielfuellung - und
    /// `Consumer` ist selbst nicht `Debug`. Von Hand geschrieben, damit
    /// `Abfall` es sein kann.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mithoerring")
            .field("ziel_frames", &self.ziel_frames)
            .finish_non_exhaustive()
    }
}

pub struct Mithoerring {
    /// Der Lese-Griff des Monitor-Rings. Stereo, immer geradzahlig.
    pub puffer: Consumer<f32>,
    /// Wie viele Stereo-Frames vorgehalten werden, bevor gespielt wird.
    pub ziel_frames: usize,
    /// Derselbe Stand, den der Eingang führt — hier für den Unterlauf.
    pub stand: Arc<MikroStand>,
}

/// Der Leser des Monitor-Rings, im Master-Callback.
///
/// Das Gegenstück zum Schreiber in [`Eingangsringe`]: Der Eingang schiebt
/// ganze Stereo-Frames hinein, dieser hier holt je Ausgabeframe einen
/// heraus. Beide Seiten sind Echtzeit, der Ring ist SPSC, und keine Seite
/// wartet je auf die andere.
#[derive(Debug)]
pub struct Mithoerer {
    ring: Option<Mithoerring>,
    /// Ob genug vorliegt, um zu spielen. Nach jedem Unterlauf wieder `false`.
    bereit: bool,
    /// Was sich davor im Ring gestaut hat, will niemand mehr hören.
    angelaufen: bool,
    /// Der Weg auf die Anlage und der auf den Kopfhörer, je geglättet.
    ///
    /// Zwei Glätter und nicht zwei Schalter. Ein harter Sprung von 0 auf 1 ist ein
    /// Knacks — dieselbe Begründung wie beim Kanalfader.
    anlage: Glaetter,
    kopfhoerer: Glaetter,
    /// Der Vorverstärker, in Linear. Auch er geglättet.
    gain: Glaetter,
    /// Ob ueberhaupt mitgehoert werden soll.
    ///
    /// Getrennt von den Glaettern, damit der Ruhepfad zurueck in die
    /// Ruhe findet: Ein haengender Ring allein darf die Engine nicht
    /// ewig wachhalten - sonst kostete ein einmal eingeschaltetes
    /// Mithoeren fuer immer die volle Mischschleife.
    gewuenscht: bool,
}

impl Mithoerer {
    /// Ein Mithörer ohne Ring: Er gibt Stille und kostet drei
    /// Glätterschritte je Frame.
    ///
    /// Die Glätter laufen vor dem Ausstieg und müssen das auch: Wird der Ring
    /// mitten in einer Ausblendung ausgehängt, soll sie zu Ende laufen statt
    /// einzufrieren. Drei Multiplikationen sind im Zeitbudget nicht messbar.
    pub fn stumm(abtastrate: f32) -> Self {
        Self {
            ring: None,
            bereit: false,
            angelaufen: false,
            anlage: Glaetter::neu(abtastrate, TAU_MITHOEREN_MS, 0.0),
            kopfhoerer: Glaetter::neu(abtastrate, TAU_MITHOEREN_MS, 0.0),
            gain: Glaetter::neu(abtastrate, TAU_MITHOEREN_MS, 0.0),
            gewuenscht: false,
        }
    }

    /// Hängt einen Ring ein und gibt den vorigen zurück.
    ///
    /// Der Rückgabewert muss den Callback verlassen: Ein `Consumer`, der hier
    /// fällt, gibt womöglich den Ringspeicher frei und ruft damit den Allokator. Der
    /// Aufrufer schickt ihn auf den Müll, genau wie einen verdrängten Track.
    pub fn verbinde(&mut self, neu: Option<Mithoerring>) -> Option<Mithoerring> {
        self.bereit = false;
        self.angelaufen = false;
        std::mem::replace(&mut self.ring, neu)
    }

    /// Wohin es geht: Anlage, Kopfhörer, beides oder nichts.
    pub fn wege(&mut self, anlage: bool, kopfhoerer: bool) {
        self.gewuenscht = anlage || kopfhoerer;
        self.anlage.setze_ziel(if anlage { 1.0 } else { 0.0 });
        self.kopfhoerer
            .setze_ziel(if kopfhoerer { 1.0 } else { 0.0 });
    }

    /// Der Vorverstärker, als linearer Faktor.
    pub fn setze_gain(&mut self, faktor: f32) {
        self.gain.setze_ziel(faktor);
    }

    /// Ob überhaupt ein Ring hängt — für den Ruhepfad.
    /// Ob der Mixer wach bleiben muss: Es haengt ein Ring, und es wird
    /// mitgehoert oder gerade noch ausgeblendet.
    pub fn haengt(&self) -> bool {
        self.ring.is_some()
            && (self.gewuenscht || self.anlage.wert() > 1e-4 || self.kopfhoerer.wert() > 1e-4)
    }

    /// Ein Frame: `(anlage_l, anlage_r, kopfhoerer_l, kopfhoerer_r)`.
    ///
    /// Die Vorfüllung ist dieselbe Regel wie beim Bus, nur andersherum:
    /// Erst wenn `ziel_frames` beieinander liegen, wird gespielt. Ohne sie
    /// stotterte der Anfang jedes Mithörens, weil Eingangs- und
    /// Ausgabe-Callback nie im Gleichtakt aufwachen.
    #[inline]
    pub fn naechstes(&mut self) -> (f32, f32, f32, f32) {
        let a = self.anlage.naechstes();
        let k = self.kopfhoerer.naechstes();
        let g = self.gain.naechstes();
        let Some(ring) = &mut self.ring else {
            return (0.0, 0.0, 0.0, 0.0);
        };
        // Nichts gewünscht und nichts mehr auszublenden: nicht lesen.
        if a <= 1e-4 && k <= 1e-4 {
            self.bereit = false;
            self.angelaufen = false;
            return (0.0, 0.0, 0.0, 0.0);
        }
        if !self.bereit {
            let (da, ziel) = (ring.puffer.slots(), ring.ziel_frames * 2);
            if da < ziel {
                return (0.0, 0.0, 0.0, 0.0);
            }
            // Beim Einschalten beginnt er bei jetzt. Fällt damit ein großer Vorrat im Ausgang weg, rechnet der bis zu 90 ms lang
            // keinen Block, und so lange staut sich hier das Mikrofon.
            let zu_alt = (da - ziel) & !1;
            if !self.angelaufen
                && zu_alt > 0
                && let Ok(stau) = ring.puffer.read_chunk(zu_alt)
            {
                stau.commit_all();
            }
            self.angelaufen = true;
            self.bereit = true;
        }
        // Erst zählen, dann greifen — nie ein halbes Paar nehmen.
        //
        // Trifft der Leser genau dazwischen ein, nimmt das erste `pop` das L, das zweite
        // scheitert — und das L ist weg.
        if ring.puffer.slots() < 2 {
            self.bereit = false;
            // Nur zählen, wenn auch jemand hören will. Beim Ausblenden steht der Eingang
            // schon still (`monitor.an` ist aus, sobald der Schalter fällt), während die
            // Blende noch ein paar Millisekunden herunterläuft.
            if self.gewuenscht {
                ring.stand.unterlauf.fetch_add(1, Ordering::Relaxed);
            }
            return (0.0, 0.0, 0.0, 0.0);
        }
        // Nach der Platzprüfung kann kein `pop` mehr scheitern — dies ist der einzige
        // Leser.
        let (Ok(l), Ok(r)) = (ring.puffer.pop(), ring.puffer.pop()) else {
            self.bereit = false;
            return (0.0, 0.0, 0.0, 0.0);
        };
        let (l, r) = (l * g, r * g);
        (l * a, r * a, l * k, r * k)
    }
}

/// Der Mikrofon-Eingang, so wie ihn der Steuer-Pfad sieht.
///
/// Nach dem Muster von [`super::Busgriff`] gebaut — dieselben fünf
/// Auskünfte (Weg, Gerät, Grund, Zähler, Vorfüllung), nur in die andere
/// Richtung. Zusätzlich hält er, was der Aufnahme-Pfad braucht: den
/// Lese-Griff des Datei-Rings und den Schalter, der den Abgriff einschaltet.
pub struct Mikrofon {
    profil: Option<super::Geraeteprofil>,
    /// Ob wirklich ein Eingangsstrom läuft.
    pub aktiv: bool,
    /// Über welches Gerät. `None` heisst: keiner.
    pub geraet: Option<String>,
    pub fehler: Option<String>,
    /// Abtastrate des Eingangs — die des Geräts, nicht verhandelt.
    pub rate: u32,
    /// Kanalzahl des Eingangs. Mono bleibt Mono, auch in der Datei.
    pub kanaele: u16,
    /// Unter-, Überlauf, Pegel, Periode, Latenz.
    pub stand: Arc<MikroStand>,
    /// Der Lese-Griff des Datei-Rings.
    ///
    /// Er wandert in den Schreib-Thread und kommt danach zurück, genau
    /// wie beim Master (`AudioHandle::aufnahme_puffer`): So bleibt der Ring
    /// über die ganze Laufzeit derselbe, und im Callback stirbt nie einer.
    pub datei_puffer: Option<Consumer<f32>>,
    /// Schaltet den Abgriff für die Datei ein.
    pub datei_an: Arc<AtomicBool>,
    pub(crate) datei_grenze: Arc<AufnahmeGrenze>,
    /// Der Monitor-Ring.
    pub monitor: Monitorseite,

    /// Sagt dem Eingangsthread, dass Schluss ist.
    beenden: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Default for Mikrofon {
    fn default() -> Self {
        Self {
            profil: None,
            aktiv: false,
            geraet: None,
            fehler: None,
            rate: 0,
            kanaele: 0,
            stand: Arc::new(MikroStand::default()),
            datei_puffer: None,
            datei_an: Arc::new(AtomicBool::new(false)),
            datei_grenze: Arc::new(AufnahmeGrenze::default()),
            monitor: Monitorseite {
                puffer: None,
                an: Arc::new(AtomicBool::new(false)),
                ziel_frames: 0,
            },
            beenden: Arc::new(AtomicBool::new(false)),
            thread: None,
        }
    }
}

impl Mikrofon {
    /// Nur Tests: ein Eingang, der als laufend gilt (`aktiv`, die Rate des Geräts) und einen Monitor-Ring hat — ohne
    /// Thread und ohne Gerät. Der Schreiber geht an den Aufrufer, damit der Ring lebt.
    #[cfg(test)]
    pub(crate) fn fuer_test_aktiv(rate: u32) -> (Self, rtrb::Producer<f32>) {
        let (schreiber, leser) = rtrb::RingBuffer::<f32>::new(4_096);
        // Alle Felder ausdrücklich: `..Self::default()` ginge nicht — `Mikrofon` hat ein `Drop`, aus ihm lässt sich nichts
        // herausbewegen (E0509).
        let mikro = Self {
            profil: None,
            aktiv: true,
            geraet: Some("Testmikrofon".to_string()),
            fehler: None,
            rate,
            kanaele: 2,
            stand: Arc::new(MikroStand::default()),
            datei_puffer: None,
            datei_an: Arc::new(AtomicBool::new(false)),
            datei_grenze: Arc::new(AufnahmeGrenze::default()),
            monitor: Monitorseite {
                puffer: Some(leser),
                an: Arc::new(AtomicBool::new(false)),
                ziel_frames: 480,
            },
            beenden: Arc::new(AtomicBool::new(false)),
            thread: None,
        };
        (mikro, schreiber)
    }
}

impl std::fmt::Debug for Mikrofon {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mikrofon")
            .field("aktiv", &self.aktiv)
            .field("geraet", &self.geraet)
            .field("fehler", &self.fehler)
            .field("rate", &self.rate)
            .field("kanaele", &self.kanaele)
            .finish_non_exhaustive()
    }
}

impl Mikrofon {
    pub fn ist_aktiv(&self) -> bool {
        self.aktiv
            && (self.profil.is_none() || self.stand.format_bestaetigt.load(Ordering::Acquire))
    }

    pub fn geraet_id(&self) -> Option<&str> {
        self.profil.as_ref().and_then(|p| p.endpunkt_id.as_deref())
    }

    pub fn geraeteprofil(&self) -> Option<super::Geraeteprofil> {
        let mut profil = self.profil.clone()?;
        let min = self.stand.block_frames_min.load(Ordering::Relaxed);
        let max = self.stand.block_frames_max.load(Ordering::Relaxed);
        profil.puffer_frames = self.stand.block_frames.load(Ordering::Relaxed);
        profil.puffer_min_frames = (min > 0).then_some(min);
        profil.puffer_max_frames = (max > 0).then_some(max);
        profil.format_bestaetigt = self.stand.format_bestaetigt.load(Ordering::Acquire);
        Some(profil)
    }

    /// Ein Eingang, der nicht läuft, mit dem Grund dafür.
    ///
    /// Ausgeschrieben statt `..Self::default()`: Ein Typ mit `Drop` lässt
    /// sich nicht feldweise aus einem anderen füllen — und das `Drop` hier
    /// ist kein Beiwerk, es beendet den Eingangsthread.
    fn abgesagt(fehler: MikroFehler) -> Self {
        let mut m = Self::default();
        m.fehler = Some(fehler.to_string());
        m
    }

    /// Die volle Eingangslatenz in Millisekunden.
    ///
    /// Der gemessene Gerätepuffer plus die Vorfüllung des Monitor-Rings —
    /// dieselbe Rechnung wie [`super::AudioHandle::bus_latenz_ms`], nur in
    /// die andere Richtung. Solange nicht mitgehört wird, ist die
    /// Vorfüllung trotzdem die Wahrheit über den Weg, den ein Sample nimmt,
    /// sobald jemand den Schalter umlegt.
    pub fn latenz_ms(&self) -> f32 {
        if !self.aktiv {
            return 0.0;
        }
        let ring = if self.rate > 0 {
            self.monitor.ziel_frames as f32 * 1000.0 / self.rate as f32
        } else {
            0.0
        };
        ring + self.stand.latenz_us.load(Ordering::Relaxed) as f32 / 1000.0
    }

    /// Die gemessene Eingangsperiode in Millisekunden, oder `None`, solange
    /// noch kein Block angekommen ist.
    ///
    /// Gemessen und nicht angenommen. Für die Ausgabe stehen 10 ms im Projekt; für
    /// den Eingang antwortet `GetDevicePeriod` erst zur Laufzeit, und cpal reicht die
    /// Zahl nicht heraus.
    pub fn periode_ms(&self) -> Option<f32> {
        if self.rate == 0 {
            return None;
        }
        self.stand
            .mittlere_block_frames()
            .map(|f| (f / f64::from(self.rate) * 1000.0) as f32)
    }
}

impl Drop for Mikrofon {
    fn drop(&mut self) {
        self.beenden.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Die Schreibseite: beide Ringe und der Pegel, aus einem Block bedient.
///
/// [`Eingangsringe::fuelle`] läuft im Echtzeit-Thread. Ein eigener Typ und keine
/// Closure: So lässt sich genau das, was dort geschieht, ohne cpal und ohne Gerät
/// messen — das Rückgrat der Prüfung.
pub(crate) struct Eingangsringe {
    block_min_frames: u32,
    block_max_frames: u32,
    datei: Producer<f32>,
    datei_an: Arc<AtomicBool>,
    datei_grenze: Arc<AufnahmeGrenze>,
    monitor: Producer<f32>,
    monitor_an: Arc<AtomicBool>,
    /// Kanalzahl des Eingangs.
    ///
    /// `NonZeroUsize` und nicht `usize`. `fuelle` teilt und `chunks_exact` paniert
    /// durch null — beides im Echtzeit-Thread, wo ein Panic Stille bedeutet.
    kanaele: std::num::NonZeroUsize,
    pegel: Pegelmesser,
    stand: Arc<MikroStand>,
}

impl Eingangsringe {
    /// Nimmt einen Block des Eingangsgeräts auf.
    ///
    /// Echtzeitkontext.
    #[inline]
    pub(crate) fn fuelle(&mut self, daten: &[f32]) {
        self.fuelle_mit_aufnahmeeintritt(daten, || {});
    }

    #[inline]
    fn fuelle_mit_aufnahmeeintritt(&mut self, daten: &[f32], nach_an: impl FnOnce()) {
        let kanaele = self.kanaele.get();
        let frames = daten.len() / kanaele;
        self.stand.bloecke.fetch_add(1, Ordering::Relaxed);
        self.stand
            .frames
            .fetch_add(frames as u64, Ordering::Relaxed);
        let frames_u32 = u32::try_from(frames).unwrap_or(u32::MAX);
        self.stand.block_frames.store(frames_u32, Ordering::Relaxed);
        if frames_u32 > 0 {
            self.block_min_frames = if self.block_min_frames == 0 {
                frames_u32
            } else {
                self.block_min_frames.min(frames_u32)
            };
            self.block_max_frames = self.block_max_frames.max(frames_u32);
            self.stand
                .block_frames_min
                .store(self.block_min_frames, Ordering::Relaxed);
            self.stand
                .block_frames_max
                .store(self.block_max_frames, Ordering::Relaxed);
        }
        if frames == 0 {
            return;
        }

        // ── Ring A: die Datei ────────────────────────────────────────
        // Bei vollem Ring wird verworfen und gezählt, nie gewartet (wie
        // `callback.rs::nimm_auf`): Ein Loch in der Aufnahme ist das kleinere
        // Übel als ein Aussetzer.
        //
        // Ganze Frames am Stück — derselbe Weg wie der Master.
        if let Some(_aufnahme_wache) = self.datei_grenze.eintritt(&self.datei_an) {
            nach_an();
            // `slots()` vor dem Chunk lesen: `write_chunk_uninit` gibt
            // bei zu wenig Platz `Err` zurück, und ein Fehlschlag dort kostete
            // den ganzen Block statt der überzähligen Frames.
            let passt = self.datei.slots() / kanaele;
            let genommen = frames.min(passt);
            let werte = genommen * kanaele;
            let mut geschrieben = 0usize;
            if werte > 0
                && let Some(block) = daten.get(..werte)
                && let Ok(chunk) = self.datei.write_chunk_uninit(werte)
            {
                geschrieben = chunk.fill_from_iter(block.iter().copied());
            }
            // Gezählt wird, was wirklich fehlt, und weiterhin in Samples:
            // So heisst das Feld, und so zeigt es die Oberfläche.
            //
            // Gegen `daten.len()`, nicht gegen `frames * kanaele`. cpal reicht ganze
            // Frames herein — der Callback bekommt den Gerätepuffer, und WASAPI zählt ihn in
            // Frames —, ein angebrochener Frame am Blockende kann also nicht auftreten.
            let verworfen = daten.len().saturating_sub(geschrieben) as u64;
            if verworfen > 0 {
                self.stand.verworfen.fetch_add(verworfen, Ordering::Relaxed);
            }
        }

        // ── Ring B: das Mithören ─────────────────────────────────────
        // Ganze Frames, sonst nichts (dieselbe Zusicherung wie in
        // `bus.rs`): Ginge ein linkes Sample durch und das rechte nicht,
        // stünden Links und Rechts für den Rest der Sitzung vertauscht.
        //
        // Und hier wirft der Schreiber, nicht der Leser — anders als beim Bus.
        if self.monitor_an.load(Ordering::Relaxed) {
            // Der Chunk ist `2 * genommen` gross: Der Monitor-Ring trägt
            // Stereo, gleichgültig wie viele Kanäle der Eingang hat.
            let passt = self.monitor.slots() / 2;
            let genommen = frames.min(passt);
            let werte = genommen * 2;
            let mut geschrieben = 0usize;
            if werte > 0
                && let Ok(chunk) = self.monitor.write_chunk_uninit(werte)
            {
                // `chunks_exact(kanaele)` gibt Scheiben von genau `kanaele`
                // Werten, und `kanaele` ist nie null (`NonZeroUsize`) — der
                // Griff nach `frame[0]` kann also nicht danebengreifen. Das
                // Array aus zwei Werten liegt auf dem Stapel; `flat_map`
                // alloziert nicht.
                let quelle = daten
                    .chunks_exact(kanaele)
                    .take(genommen)
                    .flat_map(|frame| {
                        let links = frame[0];
                        let rechts = if kanaele > 1 { frame[1] } else { links };
                        [links, rechts]
                    });
                geschrieben = chunk.fill_from_iter(quelle);
            }
            // Gezählt wird in Frames — so heisst das Feld, und ein angebrochener Frame ist
            // keiner. Den angebrochenen Rest eines Blocks sieht diese Zählung darum bewusst
            // nicht: Ihn führt `verworfen` (Ring A, in Samples) — läuft nur das Mithören,
            // verschwindet er still.
            let verworfen = (frames as u64).saturating_sub(geschrieben as u64 / 2);
            if verworfen > 0 {
                self.stand.ueberlauf.fetch_add(verworfen, Ordering::Relaxed);
            }
        }

        // ── Der Pegel ────────────────────────────────────────────────
        // Er läuft immer, auch ohne Aufnahme und ohne Mithören: Sein Zweck ist das
        // Einpegeln vor dem Take. Die Quadratsumme in `f64`, wie überall im Projekt — über
        // viele Samples driftet eine f32-Summe.
        let mut spitze = 0.0f32;
        let mut quadrate = 0.0f64;
        for frame in daten.chunks_exact(kanaele) {
            let mut summe = 0.0f64;
            for &x in frame {
                let betrag = x.abs();
                if betrag > spitze {
                    spitze = betrag;
                }
                summe += f64::from(x) * f64::from(x);
            }
            // Mittel über die Kanäle, wie beim Master (`engine.rs`): Sonst
            // stünde ein Stereo-Eingang um 3 dB über einem Mono-Eingang
            // desselben Signals.
            quadrate += summe / kanaele as f64;
        }
        self.pegel.block(spitze, quadrate, frames);
        self.stand
            .setze_pegel(self.pegel.spitze(), self.pegel.rms(), self.pegel.gehalten());
    }
}

/// Zählt die Eingabegeräte auf.
///
/// Läuft in einem eigenen, kurzlebigen Thread, Wort für Wort aus demselben
/// Grund wie [`super::ausgabegeraete`].
///
/// `host.input_devices()` filtert auf `supports_input`, also auf die
/// `eCapture`-Endpunkte.
pub fn eingabegeraete() -> Result<Vec<EingangInfo>, MikroFehler> {
    std::thread::Builder::new()
        .name("hades-eingaenge".into())
        .spawn(zaehle_eingaenge_auf)
        .map_err(|e| MikroFehler::Thread(e.to_string()))?
        .join()
        .map_err(|_| MikroFehler::Thread("Geräteaufzählung abgestürzt".into()))?
}

/// Der eigentliche Aufzählungslauf. Nur aus [`eingabegeraete`] aufrufen.
fn zaehle_eingaenge_auf() -> Result<Vec<EingangInfo>, MikroFehler> {
    let host = cpal::default_host();
    let standard = host.default_input_device();
    let standard_id = standard
        .as_ref()
        .and_then(|d| d.id().ok())
        .map(|id| id.to_string());
    let standardname = standard
        .and_then(|d| d.description().ok())
        .map(|b| b.name().to_string());

    let geraete = host
        .input_devices()
        .map_err(|e| MikroFehler::NichtAufzaehlbar(e.to_string()))?;

    let mut liste = Vec::new();
    for geraet in geraete {
        // Ein Gerät ohne lesbare Beschreibung wird übersprungen statt als
        // „unbenannt" angezeigt: Ein Name, den man nicht wiedererkennt, ist
        // keine Wahl.
        let Ok(beschreibung) = geraet.description() else {
            continue;
        };
        let name = beschreibung.name().to_string();
        let endpunkt_id = geraet.id().ok().map(|id| id.to_string());
        let konfiguration = geraet.default_input_config().ok();
        let nutzbar = konfiguration
            .as_ref()
            .is_some_and(|k| k.sample_format() == cpal::SampleFormat::F32);
        liste.push(EingangInfo {
            standard: match standard_id.as_deref() {
                Some(id) => endpunkt_id.as_deref() == Some(id),
                None => standardname.as_deref() == Some(name.as_str()),
            },
            endpunkt_id,
            abtastrate: konfiguration.as_ref().map(|k| k.sample_rate()),
            kanaele: konfiguration.as_ref().map(|k| k.channels()),
            nutzbar,
            name,
        });
    }

    // Alphabetisch, damit dieselbe Liste bei jeder Abfrage gleich aussieht.
    // Die Reihenfolge, in der WASAPI die Geräte nennt, ist nicht zugesichert.
    liste.sort_by(|a, b| {
        a.name
            .cmp(&b.name)
            .then_with(|| a.endpunkt_id.cmp(&b.endpunkt_id))
    });
    Ok(liste)
}

struct Aufbauergebnis {
    geraet: String,
    profil: super::Geraeteprofil,
    rate: u32,
    kanaele: u16,
    stand: Arc<MikroStand>,
    datei_puffer: Consumer<f32>,
    datei_an: Arc<AtomicBool>,
    datei_grenze: Arc<AufnahmeGrenze>,
    monitor: Monitorseite,
}

/// Startet den Mikrofon-Eingang.
///
/// Gibt immer ein [`Mikrofon`] zurück, auch ein abgesagtes: Ein Eingang,
/// der nicht kommt, darf nie die Ausgabe mitnehmen. Warum keiner läuft,
/// steht dann in [`Mikrofon::fehler`] — als ganzer Satz, nicht als Code.
pub fn starte(wunsch: Option<&str>) -> Mikrofon {
    starte_mit_id(wunsch, None)
}

pub fn starte_mit_id(wunsch: Option<&str>, endpunkt: Option<&str>) -> Mikrofon {
    let Some(gesucht) = wunsch.or(endpunkt).map(str::to_string) else {
        // Kein Wunsch ist kein Fehler: Dann steht im Technik-Panel keine
        // Klage über etwas, das niemand bestellt hat.
        return Mikrofon::default();
    };

    let endpunkt = endpunkt.map(str::to_string);
    let beenden = Arc::new(AtomicBool::new(false));
    let beenden_thread = Arc::clone(&beenden);
    let (rueckmeldung_tx, rueckmeldung_rx) = mpsc::channel::<Result<Aufbauergebnis, MikroFehler>>();

    let thread = match std::thread::Builder::new()
        .name("hades-eingang".into())
        .spawn(move || {
            eingang_thread(
                &gesucht,
                endpunkt.as_deref(),
                &rueckmeldung_tx,
                &beenden_thread,
            )
        }) {
        Ok(t) => t,
        Err(e) => return Mikrofon::abgesagt(MikroFehler::Thread(e.to_string())),
    };

    // Auf das Ergebnis warten — mit Frist, wie beim Ausgang. Ohne sie bliebe
    // die Engine hängen, falls der Treiber nicht antwortet.
    let ergebnis = match rueckmeldung_rx.recv_timeout(Duration::from_secs(10)) {
        Ok(r) => r,
        Err(_) => {
            beenden.store(true, Ordering::Relaxed);
            return Mikrofon::abgesagt(MikroFehler::StreamBau {
                geraet: "?".to_string(),
                grund: "Eingangs-Thread hat nicht geantwortet".to_string(),
            });
        }
    };

    match ergebnis {
        Ok(a) => {
            info!(
                geraet = %a.geraet,
                rate = a.rate,
                kanaele = a.kanaele,
                "Mikrofon-Eingang läuft"
            );
            Mikrofon {
                profil: Some(a.profil),
                aktiv: true,
                geraet: Some(a.geraet),
                fehler: None,
                rate: a.rate,
                kanaele: a.kanaele,
                stand: a.stand,
                datei_puffer: Some(a.datei_puffer),
                datei_an: a.datei_an,
                datei_grenze: a.datei_grenze,
                monitor: a.monitor,
                beenden,
                thread: Some(thread),
            }
        }
        Err(e) => {
            warn!(grund = %e, "Mikrofon-Eingang läuft nicht");
            // Der Thread endet von selbst, sobald er die Absage geschickt
            // hat; `beenden` setzen kostet nichts und schliesst den Fall,
            // dass er noch am Aufräumen ist.
            beenden.store(true, Ordering::Relaxed);
            let _ = thread.join();
            Mikrofon::abgesagt(e)
        }
    }
}

/// Der Eingangsthread: baut den Stream, misst die Periode und hält ihn.
///
/// Er muss leben, solange der Stream lebt: Ein `cpal::Stream`, der aus dem
/// Geltungsbereich fällt, hört sofort und lautlos auf.
fn eingang_thread(
    gesucht: &str,
    endpunkt: Option<&str>,
    rueckmeldung: &mpsc::Sender<Result<Aufbauergebnis, MikroFehler>>,
    beenden: &Arc<AtomicBool>,
) {
    let (stream, stand, rate) = match baue_eingang(gesucht, endpunkt) {
        Ok((stream, ergebnis)) => {
            let stand = Arc::clone(&ergebnis.stand);
            let rate = ergebnis.rate;
            let _ = rueckmeldung.send(Ok(ergebnis));
            (stream, stand, rate)
        }
        Err(e) => {
            let _ = rueckmeldung.send(Err(e));
            return;
        }
    };

    // `GetDevicePeriod` antwortet erst zur Laufzeit, und cpal reicht sie nicht heraus
    // — also wird sie an den Blöcken gemessen, die wirklich ankommen, und ins Log
    // geschrieben.
    let bis = std::time::Instant::now() + MESSFENSTER;
    while !beenden.load(Ordering::Relaxed) && std::time::Instant::now() < bis {
        std::thread::sleep(Duration::from_millis(50));
    }
    if !beenden.load(Ordering::Relaxed) {
        let bloecke = stand.bloecke.load(Ordering::Relaxed);
        let mittel = stand.mittlere_block_frames().unwrap_or(0.0);
        let periode = if rate > 0 {
            mittel / f64::from(rate) * 1000.0
        } else {
            0.0
        };
        info!(
            geraet = %gesucht,
            bloecke,
            block_frames_mittel = format!("{mittel:.1}"),
            block_frames_max = stand.block_frames_max.load(Ordering::Relaxed),
            periode_ms = format!("{periode:.2}"),
            // Momentanwert, und deshalb heisst er so. Die Periode darueber ist ein Mittel
            // ueber alle Bloecke des Messfensters; dies hier ist der Stand des letzten
            // Callbacks.
            latenz_ms_momentan = format!(
                "{:.2}",
                stand.latenz_us.load(Ordering::Relaxed) as f32 / 1000.0
            ),
            "Eingangsperiode gemessen"
        );
        if bloecke == 0 {
            warn!(
                geraet = %gesucht,
                "der Eingangsstrom läuft, hat aber in {} ms keinen Block geliefert",
                MESSFENSTER.as_millis()
            );
        }
    }

    while !beenden.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(100));
    }
    // Ausdrücklich fallen lassen, damit sichtbar ist, dass der Stream hier
    // endet und nicht irgendwo nebenbei.
    drop(stream);
    info!(geraet = %gesucht, "Mikrofon-Eingang beendet");
}

/// Sucht das Gerät, prüft das Format und baut den Strom. Nur aus dem Eingangsthread
/// aufrufen.
fn baue_eingang(
    gesucht: &str,
    endpunkt: Option<&str>,
) -> Result<(cpal::Stream, Aufbauergebnis), MikroFehler> {
    let host = cpal::default_host();
    let geraet = if let Some(endpunkt) = endpunkt {
        endpunkt
            .parse::<cpal::DeviceId>()
            .ok()
            .filter(|id| id.host() == host.id() && !id.id().is_empty())
            .and_then(|id| host.device_by_id(&id))
            .filter(|d| d.supports_input())
    } else {
        let mut geraete = host
            .input_devices()
            .map_err(|e| MikroFehler::NichtAufzaehlbar(e.to_string()))?;
        geraete.find(|g| g.description().is_ok_and(|b| b.name() == gesucht))
    }
    .ok_or_else(|| MikroFehler::NichtDa(endpunkt.unwrap_or(gesucht).to_string()))?;
    let name = geraet
        .description()
        .map(|b| b.name().to_string())
        .unwrap_or_else(|_| gesucht.to_string());

    // Die Konfiguration des Geräts, nicht verhandelt. Der Eingang wird unter
    // WASAPI ohne `AUTOCONVERTPCM` initialisiert (cpal 0.18.2,
    // `host/wasapi/device.rs`): Eine gewünschte Rate wird nicht heruntergerechnet,
    // `Initialize` scheitert stattdessen.
    let unterstuetzt = geraet
        .default_input_config()
        .map_err(|e| MikroFehler::Konfiguration {
            geraet: gesucht.to_string(),
            grund: e.to_string(),
        })?;
    let format = unterstuetzt.sample_format();
    if format != cpal::SampleFormat::F32 {
        return Err(MikroFehler::Sampleformat {
            geraet: gesucht.to_string(),
            format: format!("{format:?}"),
        });
    }

    let konfiguration: cpal::StreamConfig = unterstuetzt.into();
    let rate = konfiguration.sample_rate;
    let kanaele = konfiguration.channels;
    let generation =
        super::naechste_stream_generation().map_err(|grund| MikroFehler::Konfiguration {
            geraet: name.clone(),
            grund,
        })?;
    let profil = super::Geraeteprofil {
        endpunkt_id: geraet.id().ok().map(|id| id.to_string()),
        backend: host.id().name().to_string(),
        sampleformat: format!("{format:?}"),
        stream_generation: generation,
        abtastrate: rate,
        kanaele,
        pufferwahl: "system".into(),
        puffer_frames: 0,
        puffer_min_frames: None,
        puffer_max_frames: None,
        format_bestaetigt: false,
        // Ein Eingang hat keinen Geraetepuffer zu nullen, und seine Echtzeitmeldung ist nicht Gegenstand:
        // Beide Felder fehlen im JSON des Mikrofonprofils.
        stumm: None,
        echtzeit_verweigert: None,
    };
    // Die Kanalzahl haengt am Typ, nicht an dieser Zeile: `fuelle` teilt
    // durch sie und schneidet mit ihr in Frames, beides im Echtzeit-Thread.
    // WASAPI meldet nie null Kanaele; `NonZeroUsize::MIN` ist der Rueckfall,
    // der aus einer theoretischen Null keinen Panic macht.
    let kanalzahl =
        std::num::NonZeroUsize::new(usize::from(kanaele)).unwrap_or(std::num::NonZeroUsize::MIN);

    // Beide Ringe entstehen hier, vor dem ersten Block. Sie später anzulegen
    // hiesse, im Echtzeitpfad zu allozieren.
    let (datei_sender, datei_empfaenger) =
        RingBuffer::<f32>::new(datei_kapazitaet(rate, kanalzahl));
    // Der Monitor-Ring trägt Stereo-Frames, immer geradzahlig.
    let monitor_kapazitaet = (((rate as f32 * MONITOR_KAPAZITAET_S) as usize).max(2)) * 2;
    let (monitor_sender, monitor_empfaenger) = RingBuffer::<f32>::new(monitor_kapazitaet);
    let monitor_ziel = ((rate as f32 * MONITOR_ZIEL_MS / 1000.0) as usize).max(1);

    let stand = Arc::new(MikroStand::default());
    let datei_an = Arc::new(AtomicBool::new(false));
    let datei_grenze = Arc::new(AufnahmeGrenze::default());
    let monitor_an = Arc::new(AtomicBool::new(false));

    let mut ringe = Eingangsringe {
        block_min_frames: 0,
        block_max_frames: 0,
        datei: datei_sender,
        datei_an: Arc::clone(&datei_an),
        datei_grenze: Arc::clone(&datei_grenze),
        monitor: monitor_sender,
        monitor_an: Arc::clone(&monitor_an),
        kanaele: kanalzahl,
        pegel: Pegelmesser::neu(rate as f32),
        stand: Arc::clone(&stand),
    };

    let stand_zeit = Arc::clone(&stand);
    let stand_fehler = Arc::clone(&stand);
    let stream = geraet
        .build_input_stream(
            konfiguration,
            move |daten: &[f32], info: &cpal::InputCallbackInfo| {
                // Echtzeitkontext. Eine Subtraktion, ein Store, dann die
                // Ringe — keine Allokation, kein Lock, kein Panic.
                let zeit = info.timestamp();
                let alter = zeit.callback.saturating_duration_since(zeit.capture);
                stand_zeit.latenz_us.store(
                    alter.as_micros().min(u128::from(u32::MAX)) as u32,
                    Ordering::Relaxed,
                );
                ringe.fuelle(daten);
            },
            move |fehler: cpal::Error| {
                // Echtzeitkontext: nur Atomics setzen. Kein Logging, kein Formatieren, keine
                // Allokation.
                let code = match fehler.kind() {
                    cpal::ErrorKind::Xrun => fehlercode::XRUN,
                    cpal::ErrorKind::DeviceChanged => {
                        stand_fehler
                            .format_bestaetigt
                            .store(false, Ordering::Release);
                        fehlercode::GERAET_GEWECHSELT
                    }
                    cpal::ErrorKind::StreamInvalidated | cpal::ErrorKind::DeviceNotAvailable => {
                        stand_fehler
                            .format_bestaetigt
                            .store(false, Ordering::Release);
                        fehlercode::NEUAUFBAU_NOETIG
                    }
                    cpal::ErrorKind::RealtimeDenied => fehlercode::ECHTZEIT_VERWEIGERT,
                    _ => fehlercode::UNBEKANNT,
                };
                stand_fehler.letzter_fehler.store(code, Ordering::Relaxed);
                stand_fehler.fehler_zaehler.fetch_add(1, Ordering::Relaxed);
            },
            None,
        )
        .map_err(|e| MikroFehler::aus_bau(gesucht, &e))?;

    // Ohne diese Zeile läuft alles fehlerfrei — nur kommt nie ein Sample an.
    stand.format_bestaetigt.store(true, Ordering::Release);
    stream.play().map_err(|e| MikroFehler::StreamStart {
        geraet: gesucht.to_string(),
        grund: e.to_string(),
    })?;

    Ok((
        stream,
        Aufbauergebnis {
            geraet: name,
            profil,
            rate,
            kanaele,
            stand,
            datei_puffer: datei_empfaenger,
            datei_an,
            datei_grenze,
            monitor: Monitorseite {
                puffer: Some(monitor_empfaenger),
                an: monitor_an,
                ziel_frames: monitor_ziel,
            },
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Links bleibt links, auch nach einem Unterlauf.
    ///
    /// Nachgestellt wird genau dieser Moment: ein halbes Paar im Ring, dann
    /// der Rest. Danach muessen alle L wieder −1 und alle R wieder +1 sein.
    #[test]
    fn nach_einem_halben_frame_bleibt_links_links() {
        let (mut sender, empfaenger) = RingBuffer::<f32>::new(4_096);
        let stand = Arc::new(MikroStand::default());
        let mut m = Mithoerer::stumm(48_000.0);
        m.verbinde(Some(Mithoerring {
            puffer: empfaenger,
            ziel_frames: 1,
            stand: Arc::clone(&stand),
        }));
        m.wege(true, false);
        m.setze_gain(1.0);

        // Ein paar ganze Frames, damit die Blenden hochlaufen.
        for _ in 0..1_500 {
            let _ = sender.push(-1.0);
            let _ = sender.push(1.0);
            let _ = m.naechstes();
        }

        // Jetzt das halbe Paar: nur das linke Sample liegt bereit.
        let _ = sender.push(-1.0);
        let (a_l, a_r, ..) = m.naechstes();
        assert_eq!(
            (a_l, a_r),
            (0.0, 0.0),
            "ein halbes Paar darf nicht in die Summe"
        );

        // Und jetzt kommt das rechte nach, gefolgt von ganzen Paaren.
        let _ = sender.push(1.0);
        for _ in 0..500 {
            let _ = sender.push(-1.0);
            let _ = sender.push(1.0);
        }

        // Ab hier muss die Zuordnung wieder stimmen: links negativ, rechts positiv.
        let mut geprueft = 0;
        for _ in 0..400 {
            let (l, r, ..) = m.naechstes();
            if l == 0.0 && r == 0.0 {
                continue;
            }
            assert!(l < 0.0, "links muss negativ bleiben, war {l}");
            assert!(r > 0.0, "rechts muss positiv bleiben, war {r}");
            geprueft += 1;
        }
        assert!(geprueft > 100, "zu wenige Frames geprueft: {geprueft}");
    }

    /// Beim Ausblenden zaehlt ein leerer Ring nicht als Unterlauf.
    ///
    /// Nach dem Ausschalten steht der Eingang still, waehrend die Blende noch
    /// Millisekunden herunterlaeuft. Diese Leerlese ist kein Loch im Ton — sie zu
    /// zaehlen hiesse, bei jedem Ausschalten einen Mangel zu melden, den niemand hoert.
    #[test]
    fn das_ausblenden_zaehlt_keinen_unterlauf() {
        let (mut sender, empfaenger) = RingBuffer::<f32>::new(1_024);
        let stand = Arc::new(MikroStand::default());
        let mut m = Mithoerer::stumm(48_000.0);
        m.verbinde(Some(Mithoerring {
            puffer: empfaenger,
            ziel_frames: 64,
            stand: Arc::clone(&stand),
        }));
        m.wege(true, false);
        m.setze_gain(1.0);
        for _ in 0..64 {
            let _ = sender.push(1.0);
            let _ = sender.push(1.0);
        }
        for _ in 0..64 {
            let _ = m.naechstes();
        }
        // Der Ring ist leer, aber es wird noch gehoert: Das zaehlt.
        let _ = m.naechstes();
        let waehrend = stand.unterlauf.load(Ordering::Relaxed);
        assert!(
            waehrend > 0,
            "bei laufendem Mithoeren zaehlt der leere Ring"
        );

        // Jetzt aus: Die Blende laeuft noch herunter, der Ring bleibt leer.
        m.wege(false, false);
        for _ in 0..2_000 {
            let _ = m.naechstes();
        }
        assert_eq!(
            stand.unterlauf.load(Ordering::Relaxed),
            waehrend,
            "beim Ausblenden darf kein weiterer Unterlauf dazukommen"
        );
    }

    /// Unterlauf gibt Stille und zaehlt — nie Warten.
    ///
    /// Der Master-Callback darf nie auf den Eingang warten. Zwei Uhren, zwei Streams —
    /// der Eingang kann zu spaet sein, und dann ist Stille die richtige Antwort.
    #[test]
    fn unterlauf_gibt_stille_und_zaehlt() {
        let (mut sender, empfaenger) = RingBuffer::<f32>::new(64);
        let stand = Arc::new(MikroStand::default());
        let mut m = Mithoerer::stumm(48_000.0);
        m.verbinde(Some(Mithoerring {
            puffer: empfaenger,
            ziel_frames: 4,
            stand: Arc::clone(&stand),
        }));
        m.wege(true, false);
        m.setze_gain(1.0);

        // Vier Frames hinein — genau, was die Vorfuellung verlangt.
        for i in 0..4 {
            let _ = sender.push(0.5 + i as f32 * 0.1);
            let _ = sender.push(0.5 + i as f32 * 0.1);
        }
        // Die Blende braucht ein paar Frames; gelesen wird trotzdem ab dem
        // ersten. Nach vier Frames ist der Ring leer.
        for _ in 0..4 {
            let _ = m.naechstes();
        }
        assert_eq!(
            stand.unterlauf.load(Ordering::Relaxed),
            0,
            "solange Frames da sind, darf nichts als Unterlauf zaehlen"
        );

        // Jetzt ist er leer: Stille, und der Zaehler geht hoch.
        let (a_l, a_r, k_l, k_r) = m.naechstes();
        assert_eq!((a_l, a_r, k_l, k_r), (0.0, 0.0, 0.0, 0.0));
        assert_eq!(
            stand.unterlauf.load(Ordering::Relaxed),
            1,
            "ein leerer Ring muss als Unterlauf gezaehlt werden"
        );
    }

    /// Die Vorfuellung wird abgewartet — sonst stottert jeder Anfang.
    #[test]
    fn vor_der_vorfuellung_bleibt_es_still() {
        let (mut sender, empfaenger) = RingBuffer::<f32>::new(64);
        let stand = Arc::new(MikroStand::default());
        let mut m = Mithoerer::stumm(48_000.0);
        m.verbinde(Some(Mithoerring {
            puffer: empfaenger,
            ziel_frames: 8,
            stand: Arc::clone(&stand),
        }));
        m.wege(true, false);
        m.setze_gain(1.0);

        // Ein einziger Frame — weit unter der Zielfuellung von acht.
        let _ = sender.push(1.0);
        let _ = sender.push(1.0);
        let (a_l, ..) = m.naechstes();
        assert_eq!(a_l, 0.0, "unter der Vorfuellung wird nicht gespielt");
        assert_eq!(
            stand.unterlauf.load(Ordering::Relaxed),
            0,
            "Warten auf die Vorfuellung ist kein Unterlauf"
        );

        // Genug nachgelegt: Jetzt laeuft es an.
        let mut hoechster = 0.0f32;
        for _ in 0..4_000 {
            let _ = sender.push(1.0);
            let _ = sender.push(1.0);
            let (l, ..) = m.naechstes();
            hoechster = hoechster.max(l);
        }
        assert!(
            hoechster > 0.9,
            "nach der Vorfuellung muss voller Ton kommen, war {hoechster}"
        );
    }

    /// Beim Einschalten hört man sich jetzt, nicht 70 ms später. Hielt der Ausgang gerade viel Vorrat, rechnet er danach bis zu
    /// 90 ms lang nicht, und der Ring läuft voll. Der erste gespielte Frame ist trotzdem einer von eben, mit genau der Vorfüllung
    /// dahinter; Links und Rechts bleiben, wo sie sind.
    #[test]
    fn das_einschalten_beginnt_bei_jetzt() {
        const PLATZ: usize = 24_000;
        let (mut sender, empfaenger) = RingBuffer::<f32>::new(PLATZ);
        let mut m = Mithoerer::stumm(48_000.0);
        m.verbinde(Some(Mithoerring {
            puffer: empfaenger,
            ziel_frames: 960,
            stand: Arc::new(MikroStand::default()),
        }));
        m.setze_gain(1.0);
        let fuelle = |sender: &mut Producer<f32>, frames: usize| {
            for _ in 0..frames {
                assert!(sender.push(-1.0).is_ok() && sender.push(1.0).is_ok());
            }
        };
        let frames_im_ring = |sender: &Producer<f32>| (PLATZ - sender.slots()) / 2;
        for runde in 0..2 {
            m.wege(true, false);
            fuelle(&mut sender, 90 * 48);
            let (l, r, ..) = m.naechstes();
            assert!(l < 0.0 && r > 0.0, "Runde {runde}: {l} {r}");
            assert_eq!(frames_im_ring(&sender), 959, "Runde {runde}");
            // Ausblenden, bis niemand mehr hört; der Rest im Ring läuft dabei aus.
            m.wege(false, false);
            for _ in 0..6_000 {
                let _ = m.naechstes();
            }
        }
        // Kontrolle: Kommt nach einem Unterlauf mehr als die Vorfüllung auf einmal, bleibt es liegen.
        m.wege(true, false);
        fuelle(&mut sender, 960);
        for _ in 0..961 {
            let _ = m.naechstes();
        }
        fuelle(&mut sender, 2_048);
        let _ = m.naechstes();
        assert_eq!(frames_im_ring(&sender), 2_047);
    }

    /// Ohne Weg wird nicht gelesen — und der Ruhepfad findet zurueck.
    ///
    /// Zwei Zusicherungen in einem: Ein Mithoerer, den niemand hoeren will,
    /// leert den Ring nicht (sonst zaehlte er Unterlaeufe fuer etwas, das
    /// niemand bestellt hat), und er haelt die Mischschleife nicht wach.
    #[test]
    fn ohne_weg_wird_nicht_gelesen_und_nichts_wachgehalten() {
        let (mut sender, empfaenger) = RingBuffer::<f32>::new(64);
        let stand = Arc::new(MikroStand::default());
        let mut m = Mithoerer::stumm(48_000.0);
        assert!(!m.haengt(), "ohne Ring haelt nichts wach");
        m.verbinde(Some(Mithoerring {
            puffer: empfaenger,
            ziel_frames: 1,
            stand: Arc::clone(&stand),
        }));
        for _ in 0..8 {
            let _ = sender.push(1.0);
            let _ = sender.push(1.0);
        }
        assert!(
            !m.haengt(),
            "ein Ring allein reicht nicht — es muss auch jemand hoeren wollen"
        );
        for _ in 0..16 {
            assert_eq!(m.naechstes(), (0.0, 0.0, 0.0, 0.0));
        }
        assert_eq!(
            stand.unterlauf.load(Ordering::Relaxed),
            0,
            "ohne Weg wird nicht gelesen, also gibt es auch keinen Unterlauf"
        );

        // Und mit Weg haelt er wach.
        m.wege(false, true);
        assert!(m.haengt(), "mit Weg muss die Mischschleife wach bleiben");
    }

    /// Die zwei Wege sind getrennt: „nur Kopfhoerer" geht nicht in die Summe.
    #[test]
    fn nur_kopfhoerer_bleibt_aus_der_summe() {
        // Gross genug, dass die Blenden oben ankommen: rund 480 Frames je
        // Zeitkonstante bei tau = 10 ms und 48 kHz.
        let (mut sender, empfaenger) = RingBuffer::<f32>::new(16_384);
        let stand = Arc::new(MikroStand::default());
        let mut m = Mithoerer::stumm(48_000.0);
        m.verbinde(Some(Mithoerring {
            puffer: empfaenger,
            ziel_frames: 4_000,
            stand,
        }));
        m.wege(false, true);
        m.setze_gain(1.0);
        for _ in 0..4_000 {
            let _ = sender.push(1.0);
            let _ = sender.push(1.0);
        }
        let mut summe_max = 0.0f32;
        let mut cue_max = 0.0f32;
        for _ in 0..4_000 {
            let (a_l, _, k_l, _) = m.naechstes();
            summe_max = summe_max.max(a_l.abs());
            cue_max = cue_max.max(k_l.abs());
        }
        assert!(
            cue_max > 0.9,
            "auf dem Kopfhoerer muss es ankommen: {cue_max}"
        );
        assert!(
            summe_max < 1e-6,
            "in der Summe darf nichts stehen: {summe_max}"
        );
    }

    /// Ein Eingang, wie ihn der Callback bedient — ohne cpal und ohne Gerät.
    ///
    /// Das ist das Rückgrat der Prüfung: Alles unterhalb des Streams ist gewöhnlicher
    /// Code an einem `rtrb`-Ring.
    struct Probeeingang {
        ringe: Eingangsringe,
        datei: Consumer<f32>,
        monitor: Consumer<f32>,
        stand: Arc<MikroStand>,
        datei_an: Arc<AtomicBool>,
        datei_grenze: Arc<AufnahmeGrenze>,
        monitor_an: Arc<AtomicBool>,
    }

    #[test]
    fn eingangsprofil_zaehlt_unterschiedliche_bloecke_als_frames() {
        let mut p = probeeingang(48_000, 6, 2048);
        assert_eq!(p.stand.block_frames_min.load(Ordering::Relaxed), 0);
        for frames in [480usize, 128, 1024, 257, 0] {
            p.ringe.fuelle(&vec![0.0; frames * 6]);
        }
        assert_eq!(p.stand.block_frames.load(Ordering::Relaxed), 0);
        assert_eq!(p.stand.block_frames_min.load(Ordering::Relaxed), 128);
        assert_eq!(p.stand.block_frames_max.load(Ordering::Relaxed), 1024);
        assert!(!p.stand.format_bestaetigt.load(Ordering::Relaxed));
    }

    fn probeeingang(rate: u32, kanaele: usize, datei_frames: usize) -> Probeeingang {
        let (ds, dc) = RingBuffer::<f32>::new((datei_frames * kanaele).max(2));
        let (ms, mc) = RingBuffer::<f32>::new((((rate as f32 * 0.25) as usize).max(2)) * 2);
        let stand = Arc::new(MikroStand::default());
        let datei_an = Arc::new(AtomicBool::new(false));
        let datei_grenze = Arc::new(AufnahmeGrenze::default());
        let monitor_an = Arc::new(AtomicBool::new(false));
        Probeeingang {
            ringe: Eingangsringe {
                block_min_frames: 0,
                block_max_frames: 0,
                datei: ds,
                datei_an: Arc::clone(&datei_an),
                datei_grenze: Arc::clone(&datei_grenze),
                monitor: ms,
                monitor_an: Arc::clone(&monitor_an),
                // Auch die Probe muss durch dasselbe Nadeloehr: Der Typ
                // laesst eine Null gar nicht erst zu, und damit gibt es
                // keinen Testaufbau, der im Callback panieren koennte.
                kanaele: std::num::NonZeroUsize::new(kanaele).expect("mindestens ein Kanal"),
                pegel: Pegelmesser::neu(rate as f32),
                stand: Arc::clone(&stand),
            },
            datei: dc,
            monitor: mc,
            stand,
            datei_an,
            datei_grenze,
            monitor_an,
        }
    }

    /// Ein Sinus, den die Probe kennt und deshalb nicht misst.
    ///
    /// Eine Quelle, von der man nicht weiss, ob sie Ton hat, taugt zu keiner Messung.
    fn sinus(frames: usize, kanaele: usize, amplitude: f32) -> Vec<f32> {
        let mut v = Vec::with_capacity(frames * kanaele);
        for i in 0..frames {
            let x = amplitude * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 44_100.0).sin();
            for _ in 0..kanaele {
                v.push(x);
            }
        }
        v
    }

    /// Ohne eingeschalteten Abgriff kommt nichts in den Ringen an.
    ///
    /// Die Kontrolle steht im selben Test: Mit Schalter muss etwas
    /// ankommen. Sonst bewiese die Null nur, dass gar nichts floss.
    #[test]
    fn ohne_schalter_bleibt_der_ring_leer() {
        let mut p = probeeingang(44_100, 1, 44_100);
        p.ringe.fuelle(&sinus(512, 1, 0.5));
        assert_eq!(p.datei.slots(), 0, "ohne Abgriff darf nichts hineingehen");
        assert_eq!(p.monitor.slots(), 0, "und in den Monitor-Ring auch nicht");
        // Gezählt wird der Block trotzdem — der Eingang läuft ja.
        assert_eq!(p.stand.bloecke.load(Ordering::Relaxed), 1);
        assert_eq!(p.stand.frames.load(Ordering::Relaxed), 512);

        p.datei_an.store(true, Ordering::Relaxed);
        p.monitor_an.store(true, Ordering::Relaxed);
        p.ringe.fuelle(&sinus(512, 1, 0.5));
        assert_eq!(p.datei.slots(), 512, "Kontrolle: mit Abgriff kommt es an");
        assert_eq!(
            p.monitor.slots(),
            1024,
            "Kontrolle: Mono wird im Monitor-Weg zu Stereo verdoppelt"
        );
    }

    /// Ein voller Datei-Ring verwirft und zählt, er wartet nie.
    #[test]
    fn ein_voller_datei_ring_zaehlt_das_verworfene() {
        let mut p = probeeingang(44_100, 1, 100);
        p.datei_an.store(true, Ordering::Relaxed);
        p.ringe.fuelle(&sinus(250, 1, 0.5));
        assert_eq!(p.datei.slots(), 100, "der Ring fasst 100 Werte");
        assert_eq!(
            p.stand.verworfen.load(Ordering::Relaxed),
            150,
            "die übrigen 150 müssen gezählt sein"
        );
    }

    /// Auch der Datei-Ring reisst keinen Frame auseinander.
    ///
    /// Der gefaehrliche Fall ist der Ring, der genau mitten in einem
    /// Stereo-Frame voll wird: Ginge ein linkes Sample durch und das rechte
    /// nicht, stuenden Links und Rechts fuer den Rest der Aufnahme
    /// vertauscht — ein Fehler, der sich nie von selbst heilt und den man
    /// erst beim Abhoeren merkt. Der Ring fasst hier absichtlich eine
    /// ungerade Zahl Werte, damit genau das passieren koennte.
    #[test]
    fn der_datei_ring_reisst_keinen_frame_auseinander() {
        // 101 Plaetze: Nach 50 Frames (100 Werte) ist noch ein Platz frei —
        // genau die Lage, in der ein wertweiser Schreiber einen halben Frame
        // hineinliesse.
        let (ds, mut dc) = RingBuffer::<f32>::new(101);
        let (ms, _mc) = RingBuffer::<f32>::new(64);
        let stand = Arc::new(MikroStand::default());
        let datei_an = Arc::new(AtomicBool::new(true));
        let datei_grenze = Arc::new(AufnahmeGrenze::default());
        let mut ringe = Eingangsringe {
            block_min_frames: 0,
            block_max_frames: 0,
            datei: ds,
            datei_an: Arc::clone(&datei_an),
            datei_grenze: Arc::clone(&datei_grenze),
            monitor: ms,
            monitor_an: Arc::new(AtomicBool::new(false)),
            kanaele: std::num::NonZeroUsize::new(2).expect("zwei Kanaele"),
            pegel: Pegelmesser::neu(44_100.0),
            stand: Arc::clone(&stand),
        };

        // Links positiv, rechts das Negative davon — so faellt jede
        // Verschiebung um ein Sample sofort auf.
        let mut block = Vec::new();
        for i in 1..=80usize {
            block.push(i as f32);
            block.push(-(i as f32));
        }
        ringe.fuelle(&block);

        assert_eq!(
            dc.slots() % 2,
            0,
            "im Ring steht eine ungerade Zahl Werte — ein halber Frame"
        );
        assert_eq!(
            dc.slots(),
            100,
            "50 ganze Frames passen, der 51. nicht mehr"
        );
        let mut gelesen = 0usize;
        while dc.slots() >= 2 {
            let l = dc.pop().expect("links");
            let r = dc.pop().expect("rechts");
            gelesen += 1;
            assert_eq!(l, gelesen as f32, "Frame {gelesen} links");
            assert_eq!(
                r, -l,
                "Frame {gelesen}: Links und Rechts sind auseinandergelaufen"
            );
        }
        assert_eq!(
            gelesen, 50,
            "Kontrolle: es muessen 50 Frames dagewesen sein"
        );
        assert_eq!(
            stand.verworfen.load(Ordering::Relaxed),
            60,
            "30 nicht geschriebene Frames sind 60 verworfene Werte"
        );
    }

    /// So viele ganze Frames wie Platz ist — nicht alles oder nichts.
    ///
    /// Die zweite Hälfte der Entscheidung.
    ///
    /// Mit Kontrolle im selben Test: Der Ring darf hinterher nicht leer sein.
    #[test]
    fn der_datei_ring_nimmt_so_viele_ganze_frames_wie_platz_ist() {
        // Fünf Frames Platz, acht angeboten.
        let mut p = probeeingang(48_000, 2, 5);
        p.datei_an.store(true, Ordering::Relaxed);
        let mut block = Vec::new();
        for i in 1..=8usize {
            block.push(i as f32);
            block.push(-(i as f32));
        }
        p.ringe.fuelle(&block);

        assert_eq!(p.datei.slots(), 10, "fünf ganze Frames müssen hineingehen");
        assert!(
            p.datei.slots() > 0,
            "Kontrolle: ein ganz verworfener Block wäre die falsche Antwort"
        );
        assert_eq!(
            p.stand.verworfen.load(Ordering::Relaxed),
            6,
            "drei nicht geschriebene Frames sind sechs verworfene Werte"
        );
        // Und was drinsteht, steht der Reihe nach und paarweise drin.
        for n in 1..=5usize {
            let l = p.datei.pop().expect("links");
            let r = p.datei.pop().expect("rechts");
            assert_eq!(l, n as f32, "Frame {n} links");
            assert_eq!(
                r, -l,
                "Frame {n}: Links und Rechts sind auseinandergelaufen"
            );
        }
        assert_eq!(p.datei.slots(), 0, "mehr war nicht drin");
    }

    /// Der Rückfall der Ringgrösse ist ein ganzer Frame — nicht zwei Werte.
    ///
    /// In zwei Werte passte bei drei oder mehr Kanälen und `rate == 0` nie ein Frame:
    /// kein Wert im Ring, kein Fehler, kein Zähler, der es sagt. Der Test prüft beides
    /// — die Zahl und dass wirklich ein Frame hineingeht.
    #[test]
    fn die_ringgroesse_faellt_nie_unter_einen_ganzen_frame() {
        for kanaele in [1usize, 2, 3, 6, 8] {
            let k = std::num::NonZeroUsize::new(kanaele).expect("mindestens ein Kanal");
            let kapazitaet = datei_kapazitaet(0, k);
            assert_eq!(
                kapazitaet % kanaele,
                0,
                "bei {kanaele} Kanaelen ist die Kapazitaet kein Vielfaches"
            );
            assert!(
                kapazitaet >= kanaele,
                "bei {kanaele} Kanaelen passt nicht einmal ein Frame: {kapazitaet}"
            );
        }
        // Kontrolle: Der Rückfall ändert am normalen Fall nichts.
        let zwei = std::num::NonZeroUsize::new(2).expect("zwei Kanaele");
        assert_eq!(
            datei_kapazitaet(48_000, zwei),
            48_000 * 2 * DATEI_SEKUNDEN,
            "mit einer echten Rate gilt die volle Rechnung"
        );

        // Und der Rückfall trägt auch wirklich: drei Kanäle, ein Frame.
        let drei = std::num::NonZeroUsize::new(3).expect("drei Kanaele");
        let (ds, mut dc) = RingBuffer::<f32>::new(datei_kapazitaet(0, drei));
        let (ms, _mc) = RingBuffer::<f32>::new(2);
        let stand = Arc::new(MikroStand::default());
        let mut ringe = Eingangsringe {
            block_min_frames: 0,
            block_max_frames: 0,
            datei: ds,
            datei_an: Arc::new(AtomicBool::new(true)),
            datei_grenze: Arc::new(AufnahmeGrenze::default()),
            monitor: ms,
            monitor_an: Arc::new(AtomicBool::new(false)),
            kanaele: drei,
            pegel: Pegelmesser::neu(48_000.0),
            stand: Arc::clone(&stand),
        };
        ringe.fuelle(&[0.1, 0.2, 0.3]);
        assert_eq!(dc.slots(), 3, "ein ganzer Frame muss hineingehen");
        assert_eq!(
            stand.verworfen.load(Ordering::Relaxed),
            0,
            "und nichts davon darf als verworfen zaehlen"
        );
        assert_eq!(dc.pop().expect("erster Kanal"), 0.1);
    }

    /// Ein angebrochener Frame verschwindet nicht stumm.
    ///
    /// cpal liefert ganze Frames, also darf dieser Fall nicht eintreten —
    /// genau deshalb zählt der Zähler gegen `daten.len()` statt gegen die
    /// abgerundete Framezahl: Träte er doch ein, stünde er im Technik-Panel
    /// statt nirgendwo. Geschrieben wird der Rest nicht; der Ring bleibt
    /// frameweise ausgerichtet.
    #[test]
    fn ein_angebrochener_frame_wird_gezaehlt_und_nicht_geschrieben() {
        let mut p = probeeingang(48_000, 2, 100);
        p.datei_an.store(true, Ordering::Relaxed);
        p.monitor_an.store(true, Ordering::Relaxed);
        // Fünf Werte bei zwei Kanälen: zwei ganze Frames und ein Rest.
        p.ringe.fuelle(&[1.0, -1.0, 2.0, -2.0, 3.0]);
        assert_eq!(
            p.datei.slots(),
            4,
            "nur die zwei ganzen Frames gehen hinein"
        );
        assert_eq!(p.monitor.slots(), 4, "und in den Monitor-Ring auch nur die");
        assert_eq!(
            p.stand.frames.load(Ordering::Relaxed),
            2,
            "gezaehlt werden zwei Frames, der Rest ist keiner"
        );
        assert_eq!(
            p.stand.verworfen.load(Ordering::Relaxed),
            1,
            "der angebrochene Wert muss in der Zaehlung stehen"
        );
        // Kontrolle: Ein Block ohne Rest zählt nichts als verworfen.
        p.ringe.fuelle(&[4.0, -4.0]);
        assert_eq!(
            p.stand.verworfen.load(Ordering::Relaxed),
            1,
            "ein ganzer Block darf nichts dazuzaehlen"
        );
    }

    /// Ring B nimmt den Kopf des Blocks, nicht Stücke daraus.
    #[test]
    fn der_monitor_ring_nimmt_den_kopf_des_blocks() {
        let (ds, _dc) = RingBuffer::<f32>::new(2);
        // Platz für genau drei Stereo-Frames.
        let (ms, mut mc) = RingBuffer::<f32>::new(6);
        let stand = Arc::new(MikroStand::default());
        let mut ringe = Eingangsringe {
            block_min_frames: 0,
            block_max_frames: 0,
            datei: ds,
            datei_an: Arc::new(AtomicBool::new(false)),
            datei_grenze: Arc::new(AufnahmeGrenze::default()),
            monitor: ms,
            monitor_an: Arc::new(AtomicBool::new(true)),
            kanaele: std::num::NonZeroUsize::new(2).expect("zwei Kanaele"),
            pegel: Pegelmesser::neu(48_000.0),
            stand: Arc::clone(&stand),
        };

        // Acht Frames: links +n, rechts −n. Jede Verschiebung faellt auf.
        let mut block = Vec::new();
        for n in 1..=8usize {
            block.push(n as f32);
            block.push(-(n as f32));
        }
        ringe.fuelle(&block);

        assert_eq!(mc.slots(), 6, "drei ganze Frames passen hinein");
        for n in 1..=3usize {
            let l = mc.pop().expect("links");
            let r = mc.pop().expect("rechts");
            assert_eq!(l, n as f32, "Frame {n} muss der {n}. des Blocks sein");
            assert_eq!(
                r, -l,
                "Frame {n}: Links und Rechts sind auseinandergelaufen"
            );
        }
        assert_eq!(
            stand.ueberlauf.load(Ordering::Relaxed),
            5,
            "die fuenf uebrigen Frames muessen gezaehlt sein"
        );
    }

    /// Nach jedem Block steht im Ring eine ganze Zahl Frames.
    ///
    /// Das ist die Zusicherung, auf die sich der Leser in `aufnahme.rs` stützt. Ein
    /// Test kann diesen Moment nicht ohne Flackern nachstellen; prüfbar ist die
    /// Ausrichtung nach jedem Block, und zwar auch bei Blocklängen, die nicht auf den
    /// Ring passen.
    #[test]
    fn nach_jedem_block_steht_eine_ganze_zahl_frames_im_ring() {
        for kanaele in [1usize, 2, 6] {
            let mut p = probeeingang(48_000, kanaele, 97);
            p.datei_an.store(true, Ordering::Relaxed);
            let mut angeboten = 0usize;
            for frames in [7usize, 1, 43, 480, 13] {
                p.ringe.fuelle(&sinus(frames, kanaele, 0.3));
                angeboten += frames;
                assert_eq!(
                    p.datei.slots() % kanaele,
                    0,
                    "bei {kanaele} Kanaelen steht ein halber Frame im Ring"
                );
            }
            assert!(
                angeboten > 97,
                "der Ring muss übergelaufen sein, sonst belegt der Test nichts"
            );
            let verworfen = p.stand.verworfen.load(Ordering::Relaxed);
            assert_eq!(
                verworfen as usize + p.datei.slots(),
                angeboten * kanaele,
                "jeder angebotene Wert steht entweder im Ring oder in der Zählung"
            );
        }
    }

    /// Der Monitor-Ring nimmt ganze Frames oder gar keine.
    ///
    /// Die Zusicherung dahinter ist die wichtigere: Links und Rechts dürfen
    /// nie auseinanderlaufen. Ein halb geschriebener Frame vertauschte die
    /// Seiten für den Rest der Sitzung.
    #[test]
    fn der_monitor_ring_verwirft_ganze_frames_und_zaehlt_sie() {
        // 44,1 kHz, 250 ms: 11 025 Stereo-Frames, also 22 050 Werte.
        let mut p = probeeingang(44_100, 2, 44_100);
        p.monitor_an.store(true, Ordering::Relaxed);
        // Doppelt so viel hineinschieben, wie hineinpasst.
        let mut block = Vec::new();
        for i in 0..22_050usize {
            block.push(i as f32);
            block.push(-(i as f32));
        }
        p.ringe.fuelle(&block);
        let verworfen = p.stand.ueberlauf.load(Ordering::Relaxed);
        assert!(
            verworfen >= 11_000,
            "der Ring fasst 11 025 Frames, verworfen wurden nur {verworfen}"
        );
        assert_eq!(
            p.monitor.slots() % 2,
            0,
            "im Ring steht eine ungerade Zahl Werte — ein halber Frame"
        );
        // Und was drinsteht, steht paarweise drin.
        let mut gelesen = 0;
        while p.monitor.slots() >= 2 {
            let l = p.monitor.pop().expect("links");
            let r = p.monitor.pop().expect("rechts");
            assert_eq!(r, -l, "Links und Rechts sind auseinandergelaufen");
            gelesen += 1;
        }
        assert!(
            gelesen > 0,
            "Kontrolle: es muss überhaupt etwas dagewesen sein"
        );
    }

    /// Ein Mono-Eingang bleibt in der Datei Mono.
    ///
    /// Aufgeblasen wird nur der Monitor-Weg, wo es sein muss. In der Datei
    /// verdoppelte es die Grösse und trüge keine Information.
    #[test]
    fn mono_bleibt_in_der_datei_mono() {
        let mut p = probeeingang(44_100, 1, 44_100);
        p.datei_an.store(true, Ordering::Relaxed);
        p.monitor_an.store(true, Ordering::Relaxed);
        p.ringe.fuelle(&sinus(100, 1, 0.25));
        assert_eq!(p.datei.slots(), 100, "100 Frames sind in Mono 100 Werte");
        assert_eq!(p.monitor.slots(), 200, "und im Monitor-Weg 200");
    }

    /// Bekannte Amplitude hinein, erwartete Spitze heraus.
    ///
    /// Die Kontrolle: Stille danach lässt die gehaltene Spitze stehen, die
    /// momentane fällt ab.
    #[test]
    fn der_pegel_misst_die_bekannte_amplitude() {
        let mut p = probeeingang(44_100, 1, 44_100);
        // Ein voller Sinus über viele Perioden erreicht seine Amplitude.
        p.ringe.fuelle(&sinus(4_410, 1, 0.5));
        let spitze = p.stand.spitze();
        assert!(
            (spitze - 0.5).abs() < 0.01,
            "Spitze müsste bei 0,5 liegen, war {spitze}"
        );
        // Der Effektivwert eines Sinus ist Amplitude / sqrt(2) = 0,354.
        let rms = p.stand.rms();
        assert!(
            rms > 0.2 && rms < 0.4,
            "Effektivwert müsste um 0,354 liegen, war {rms}"
        );

        // Stille: die momentane Spitze fällt, die gehaltene bleibt.
        for _ in 0..20 {
            p.ringe.fuelle(&vec![0.0f32; 4_410]);
        }
        assert!(
            p.stand.spitze() < 0.1,
            "die momentane Spitze muss abfallen, war {}",
            p.stand.spitze()
        );
        assert!(
            (p.stand.gehalten() - 0.5).abs() < 0.01,
            "die gehaltene Spitze muss stehen bleiben, war {}",
            p.stand.gehalten()
        );
    }

    /// Verschieden grosse Blöcke sind der Normalfall, kein Sonderfall.
    ///
    /// WASAPI ruft den Eingangs-Callback in einer Schleife über
    /// `GetNextPacketSize` auf. Der Ring-Schreiber darf keine feste
    /// Blocklänge annehmen — und die gemessene Periode ist der Mittelwert.
    #[test]
    fn verschieden_grosse_bloecke_werden_richtig_gezaehlt() {
        let mut p = probeeingang(48_000, 2, 48_000);
        for frames in [480usize, 96, 1_440, 240] {
            p.ringe.fuelle(&sinus(frames, 2, 0.1));
        }
        assert_eq!(p.stand.bloecke.load(Ordering::Relaxed), 4);
        assert_eq!(p.stand.frames.load(Ordering::Relaxed), 2_256);
        assert_eq!(p.stand.block_frames.load(Ordering::Relaxed), 240);
        assert_eq!(
            p.stand.block_frames_max.load(Ordering::Relaxed),
            1_440,
            "der grösste Block muss festgehalten werden"
        );
        let mittel = p.stand.mittlere_block_frames().expect("vier Blöcke");
        assert!((mittel - 564.0).abs() < 0.01, "Mittelwert war {mittel}");
    }

    /// Ein leerer Block bringt niemanden um.
    #[test]
    fn ein_leerer_block_stuerzt_nicht_ab() {
        let mut p = probeeingang(44_100, 2, 4_410);
        p.datei_an.store(true, Ordering::Relaxed);
        p.monitor_an.store(true, Ordering::Relaxed);
        p.ringe.fuelle(&[]);
        assert_eq!(p.stand.bloecke.load(Ordering::Relaxed), 1);
        assert_eq!(p.stand.frames.load(Ordering::Relaxed), 0);
        assert_eq!(p.datei.slots(), 0);
    }

    /// Ohne Wunsch gibt es keinen Eingang — und keine Klage.
    #[test]
    fn ohne_wunsch_kein_eingang_und_kein_grund() {
        let m = starte(None);
        assert!(!m.aktiv, "ohne Wunsch darf kein Eingang laufen");
        assert!(m.geraet.is_none());
        assert!(
            m.fehler.is_none(),
            "ohne Wunsch gibt es nichts zu beklagen: {:?}",
            m.fehler
        );
        assert_eq!(m.latenz_ms(), 0.0);
        assert_eq!(m.periode_ms(), None);
    }

    /// Ein Wunschgerät, das es nicht gibt, weicht nicht aus — es sagt es.
    #[test]
    fn ein_fehlendes_mikrofon_weicht_nicht_aus() {
        let m = starte(Some("Mikrofon, das es nicht gibt (Prueflauf)"));
        assert!(!m.aktiv, "es darf kein Ersatzgerät genommen werden");
        assert!(m.geraet.is_none(), "und schon gar nicht das Standardgerät");
        // `clone` statt `expect`: `Mikrofon` hat ein `Drop` (es beendet den
        // Eingangsthread), und aus so einem Wert lässt sich kein Feld
        // herausbewegen.
        let text = m
            .fehler
            .clone()
            .expect("eine Absage ohne Begründung ist ein Defekt");
        assert!(
            text.contains("Mikrofon, das es nicht gibt (Prueflauf)"),
            "die Absage muss das gesuchte Gerät nennen: {text}"
        );
    }

    /// Jede Absage ist ein ganzer Satz — Wort für Wort nachgehalten.
    ///
    /// Ein wortloses „geht nicht" wäre auf einer Bühne dasselbe wie ein Defekt.
    #[test]
    fn jede_absage_ist_ein_ganzer_satz() {
        assert_eq!(
            MikroFehler::NichtDa("USB-Mikro".into()).to_string(),
            "Mikrofon USB-Mikro ist nicht da."
        );
        assert_eq!(
            MikroFehler::Sampleformat {
                geraet: "USB-Mikro".into(),
                format: "I16".into(),
            }
            .to_string(),
            "Mikrofon USB-Mikro bietet nur I16. DJ HADES rechnet in f32."
        );
        // Der Berechtigungsfall ist unter Windows der wahrscheinlichste
        // (seit Windows 10 gibt es einen Mikrofonschalter je Anwendung) —
        // deshalb nennt er den Weg dorthin und nicht nur den Zustand.
        #[cfg(windows)]
        assert_eq!(
            MikroFehler::Rechte("USB-Mikro".into()).to_string(),
            "Windows verweigert den Zugriff auf USB-Mikro. \
             Einstellungen → Datenschutz und Sicherheit → Mikrofon."
        );
        assert_eq!(
            MikroFehler::Belegt("USB-Mikro".into()).to_string(),
            "USB-Mikro ist gerade von einem anderen Programm belegt."
        );

        // Die Kontrolle: Jeder Satz nennt das Gerät und endet als Satz.
        for f in [
            MikroFehler::NichtDa("USB-Mikro".into()),
            MikroFehler::Sampleformat {
                geraet: "USB-Mikro".into(),
                format: "I16".into(),
            },
            MikroFehler::Rechte("USB-Mikro".into()),
            MikroFehler::Belegt("USB-Mikro".into()),
        ] {
            let s = f.to_string();
            assert!(s.contains("USB-Mikro"), "ohne Geraetenamen nutzlos: {s}");
            assert!(s.ends_with('.'), "ein ganzer Satz endet mit Punkt: {s}");
        }
    }

    /// Der wirkliche Mic-Abgriff schreibt seinen letzten Mono/Stereo-Frame
    /// in den ersten Take, bevor der echte Writer beendet werden darf.
    #[test]
    fn mikro_stop_wartet_auf_den_wirklichen_letzten_ringpush() {
        use std::sync::mpsc;
        use std::time::{Duration, Instant};
        for kanaele in [1usize, 2] {
            let Probeeingang {
                mut ringe,
                datei,
                datei_an,
                datei_grenze,
                stand,
                ..
            } = probeeingang(44_100, kanaele, 4);
            let ordner = crate::testordner::Testordner::neu("mikro-stoprand");
            let erste = ordner.join("erster.wav");
            let zweite = ordner.join("zweiter.wav");
            let (rueck_tx, rueck_rx) = mpsc::channel();
            let recorder = crate::aufnahme::Aufnahme::starte(
                &erste,
                44_100,
                kanaele as u16,
                datei,
                rueck_tx.clone(),
            )
            .expect("echter Mic-Writer");
            datei_an.store(true, Ordering::SeqCst);
            let (ein_tx, ein_rx) = mpsc::channel();
            let (weiter_tx, weiter_rx) = mpsc::channel();
            let daten = [0.25f32, -0.5];
            let callback = std::thread::spawn(move || {
                ringe.fuelle_mit_aufnahmeeintritt(&daten[..kanaele], || {
                    ein_tx.send(()).unwrap();
                    weiter_rx.recv_timeout(Duration::from_secs(10)).unwrap();
                });
                // Ein spaeterer Block nach Stop darf das Datum nicht neu
                // aufnehmen; der uebrige normale Monitor-/Pegelweg bleibt echt.
                ringe.fuelle(&daten[..kanaele]);
                ringe
            });
            ein_rx.recv_timeout(Duration::from_secs(10)).unwrap();
            datei_grenze.schalte_ab(&datei_an);
            assert!(
                !datei_grenze.warte_auf_ruhe(Instant::now()),
                "der im echten Mic-Abgriff gehaltene Writer ist noch gebunden"
            );
            let stop_grenze = Arc::clone(&datei_grenze);
            let (fertig_tx, fertig_rx) = mpsc::channel();
            let stop = std::thread::spawn(move || {
                assert!(stop_grenze.warte_auf_ruhe(Instant::now() + Duration::from_secs(10)));
                recorder.beende().expect("echter Mic-Join");
                fertig_tx.send(()).unwrap();
            });
            assert!(matches!(
                fertig_rx.try_recv(),
                Err(mpsc::TryRecvError::Empty)
            ));
            weiter_tx.send(()).unwrap();
            callback.join().unwrap();
            stop.join().unwrap();
            fertig_rx.recv_timeout(Duration::from_secs(10)).unwrap();
            let consumer = rueck_rx.recv_timeout(Duration::from_secs(10)).unwrap();
            assert_eq!(consumer.slots(), 0, "kein alter Frame im naechsten Take");
            assert_eq!(stand.verworfen.load(Ordering::Relaxed), 0);
            let wav = std::fs::read(&erste).unwrap();
            assert_eq!(wav.len(), 44 + kanaele * 4);
            assert_eq!(&wav[24..28], &44_100u32.to_le_bytes());
            assert_eq!(&wav[22..24], &(kanaele as u16).to_le_bytes());
            for (i, wert) in daten[..kanaele].iter().enumerate() {
                assert_eq!(&wav[44 + i * 4..48 + i * 4], &wert.to_le_bytes());
            }
            let naechster = crate::aufnahme::Aufnahme::starte(
                &zweite,
                44_100,
                kanaele as u16,
                consumer,
                rueck_tx,
            )
            .unwrap();
            naechster.beende().unwrap();
            assert_eq!(std::fs::read(&zweite).unwrap().len(), 44);
        }
    }

    #[test]
    fn mikro_aufnahme_wache_alloziert_und_entsorgt_nichts() {
        let mut p = probeeingang(44_100, 2, 4);
        p.datei_an.store(true, Ordering::SeqCst);
        crate::haufenzaehler::nullen();
        p.ringe.fuelle(&[0.25, -0.5]);
        p.datei_grenze.schalte_ab(&p.datei_an);
        p.ringe.fuelle(&[0.5, -0.25]);
        let allokationen = crate::haufenzaehler::gezaehlt();
        let freigaben = crate::haufenzaehler::freigegeben();
        assert_eq!(allokationen, 0);
        assert_eq!(freigaben, 0);
        assert_eq!(p.datei.pop().unwrap(), 0.25);
        assert_eq!(p.datei.pop().unwrap(), -0.5);
        assert!(p.datei.pop().is_err());
    }
}
