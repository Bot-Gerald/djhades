//! Das Ohr — die Summe fortlaufend mitgehört und neben dem Callback ausgewertet.
//!
//! Summenanalyse außerhalb des Callbacks. `callback::write_ear_block` kopiert den fertigen Summenblock in einen `rtrb`-Ring und verwirft,
//! wenn er voll ist. Alles in dieser Datei läuft im Faden `hades-ohr` — er liest den Ring blockweise, rechnet und legt das Ergebnis unter einem
//! Mutex der Steuerseite ab. Der Callback sieht weder den Faden noch den Mutex und wartet nie auf einen von beiden.

use std::f64::consts::PI;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rtrb::{Consumer, Producer, RingBuffer};

use super::dsp::{TRENNUNG_1_HZ, TRENNUNG_2_HZ};
use crate::analyze::lautheit::{Biquad, SlidingLoudness, TEILE_JE_BLOCK};

mod integriert;
pub(crate) mod quellen;
use integriert::IntegratedMeasurement;
pub use integriert::{IntegratedReading, MAX_MEASUREMENT_SECONDS, MeasurementAction};

/// Wie viele Sekunden Stereo der Ring zwischen Callback und Ohr fasst.
///
/// Der Faden liest alle 25 ms; eine Sekunde ist das Vierzigfache. Erst wenn der Faden so lange nicht
/// drankommt, verwirft der Callback — und zählt es.
pub const EAR_RING_SECONDS: usize = 1;

pub const HISTORY_SECONDS: usize = 60;

/// Teilstücke je Verlaufseintrag: zehn zu 100 ms.
const PARTS_PER_SECOND: usize = 10;

/// Nach welcher Zeit ohne neues Teilstück das Ohr als taub gilt.
///
/// Fünf Teilstücke. Ein gesunder Strom liefert alle 100 ms eines.
pub const DEAF_AFTER: Duration = Duration::from_millis(500);

const THREAD_PAUSE: Duration = Duration::from_millis(25);

/// Wie viele Biquads ein Bandfilter hat: drei, also Butterworth sechster Ordnung.
///
/// Die Ecken liegen 3,3 Oktaven auseinander, die Bandmitten 1,3 Oktaven von der nächsten Ecke. Bei 36 dB
/// je Oktave steht ein Ton in der Mitte seines Bands 48 dB über seinem Durchgriff ins Nachbarband — die
/// vierte Ordnung käme auf 32 dB.
const BAND_SECTIONS: usize = 3;

/// Unter welcher mittleren Leistung ein Band nicht messbar ist: 1e-12, also −120 dBFS.
///
/// Dieselbe Grenze, an der dieses Werkzeug überall aufhört anzuzeigen (`db_aus_linear`). Ohne sie stünde
/// nach jedem Tonende die Abklingfahne der Bandfilter als Zahl da.
pub const BAND_FLOOR: f64 = 1e-12;

/// Welche Hälfte einer Weiche ein Filter ist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pass {
    Low,
    High,
}

/// Ein Butterworth-Filter der Ordnung `2 · BAND_SECTIONS` als Kette von Biquads.
///
/// Die bilineare Form mit vorverzerrter Ecke: `K = tan(π·f/fs)`, je Biquad die Güte
/// `Q = 1 / (2·cos φ)` mit den Polwinkeln `φ = π·(2k+1) / (2n)` gegen die negative reelle Achse
/// (15°, 45° und 75° bei n = 6). Tief- und Hochpass haben denselben Nenner; nur darum ergänzen sie
/// sich in der Leistung.
fn butterworth(pass: Pass, corner_hz: f64, sample_rate: f64) -> [Biquad; BAND_SECTIONS] {
    let k = (PI * corner_hz.min(0.45 * sample_rate) / sample_rate).tan();
    let order = 2 * BAND_SECTIONS;
    std::array::from_fn(|section| {
        let angle = PI * (2 * section + 1) as f64 / (2 * order) as f64;
        let q = 1.0 / (2.0 * angle.cos());
        let norm = 1.0 / (1.0 + k / q + k * k);
        let b = match pass {
            Pass::Low => [k * k * norm, 2.0 * k * k * norm, k * k * norm],
            Pass::High => [norm, -2.0 * norm, norm],
        };
        Biquad::neu(
            b,
            [2.0 * (k * k - 1.0) * norm, (1.0 - k / q + k * k) * norm],
        )
    })
}

#[inline]
fn cascade(sections: &mut [Biquad; BAND_SECTIONS], x: f64) -> f64 {
    sections
        .iter_mut()
        .fold(x, |signal, section| section.schritt(signal))
}

/// Die Weiche einer Seite: ein Sample hinein, drei Bänder heraus.
#[derive(Debug, Clone)]
struct BandSplit {
    low: [Biquad; BAND_SECTIONS],
    above_low: [Biquad; BAND_SECTIONS],
    mid: [Biquad; BAND_SECTIONS],
    high: [Biquad; BAND_SECTIONS],
}

impl BandSplit {
    fn new(sample_rate: u32) -> Self {
        let rate = f64::from(sample_rate);
        let (edge_low, edge_high) = (f64::from(TRENNUNG_1_HZ), f64::from(TRENNUNG_2_HZ));
        Self {
            low: butterworth(Pass::Low, edge_low, rate),
            above_low: butterworth(Pass::High, edge_low, rate),
            mid: butterworth(Pass::Low, edge_high, rate),
            high: butterworth(Pass::High, edge_high, rate),
        }
    }

    /// Tief, Mitte, Hoch — in dieser Reihenfolge.
    #[inline]
    fn step(&mut self, x: f64) -> [f64; 3] {
        let low = cascade(&mut self.low, x);
        let above = cascade(&mut self.above_low, x);
        [
            low,
            cascade(&mut self.mid, above),
            cascade(&mut self.high, above),
        ]
    }

    /// Der Denormal-Schutz aller zwölf Biquads (`Biquad::beruhige`), einmal je Teilstück.
    fn settle(&mut self) {
        for sections in [
            &mut self.low,
            &mut self.above_low,
            &mut self.mid,
            &mut self.high,
        ] {
            for section in sections {
                section.beruhige();
            }
        }
    }
}

/// Die mittlere Leistung in den drei Bändern, linear. 1,0 wäre ein Rechteck auf Vollaussteuerung.
///
/// Über beide Seiten gemittelt, wie der Effektivwert je Seite: Die drei Bänder ergeben zusammen das
/// Mittel der beiden mittleren Quadrate.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BandPowers {
    /// Unter 250 Hz.
    pub low: f64,
    /// 250 Hz bis 2500 Hz.
    pub mid: f64,
    /// Über 2500 Hz.
    pub high: f64,
}

impl BandPowers {
    /// Aus den Quadratsummen beider Seiten zusammen über `frames` Frames.
    fn from_sums(sums: [f64; 3], frames: f64) -> Self {
        let scale = 1.0 / (2.0 * frames);
        Self {
            low: sums[0] * scale,
            mid: sums[1] * scale,
            high: sums[2] * scale,
        }
    }

    #[cfg(test)]
    pub fn total(&self) -> f64 {
        self.low + self.mid + self.high
    }
}

/// Was ein Teilstück von 100 ms hergibt: Spitze und Quadratsumme je Seite, und die Quadratsumme je Band
/// über beide Seiten.
#[derive(Debug, Clone, Copy, Default)]
struct LevelPart {
    peak: [f32; 2],
    square: [f64; 2],
    band: [f64; 3],
}

/// Ein Eintrag des Verlaufs: eine Sekunde.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HistoryEntry {
    /// Die lauteste Momentanlautheit der Sekunde.
    pub momentary_lufs_max: Option<f64>,
    pub silent: Option<bool>,
    /// Die mittlere Bandleistung der Sekunde, jedes Sample mit gleichem Gewicht.
    pub bands: BandPowers,
    pub gap: bool,
}

/// Der Stand des Ohrs zu einem Zeitpunkt. Alle Pegel linear; Dezibel macht erst die Route.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EarSnapshot {
    /// Historische Start-/Stopp-Messung mit eigenem Bereich, nicht Momentanlautheit.
    pub integrated: IntegratedReading,
    pub frames_heard: u64,
    pub momentary_lufs: Option<f64>,
    pub short_term_lufs: Option<f64>,
    /// Die Spitze der Abtastwerte je Seite über 400 ms.
    pub peak: Option<[f64; 2]>,
    /// Das mittlere Quadrat je Seite über 400 ms.
    pub mean_square: Option<[f64; 2]>,
    /// Die Bandleistungen über dieselben 400 ms, über beide Seiten gemittelt.
    pub bands: Option<BandPowers>,
    /// Ob die Summe still ist: Das Fenster von 400 ms ist voll und hat keine Lautheit über −70 LUFS.
    /// `None`, solange das Fenster nicht voll ist.
    pub silent: Option<bool>,
    pub silent_parts: u64,
    /// Der Verlauf, jüngste Sekunde zuerst.
    pub history: Vec<HistoryEntry>,
}

/// Die Rechnung des Ohrs — ohne Faden, ohne Ring, ohne Uhr.
///
/// Sie bekommt verschachtelte Stereowerte in beliebig grossen Stücken und kommt bei jeder Stückelung auf
/// dieselben Zahlen (ein halber Frame am Ende eines Stücks wird behalten).
/// Die gleitenden Fenster sind fest; nur eine ausdrücklich gestartete
/// integrierte Messung hält begrenzt Teilstückleistungen auf dem Ohr-Faden.
#[derive(Debug)]
pub struct EarAnalyzer {
    integrated: IntegratedMeasurement,
    dropped_frames: u64,
    loudness: SlidingLoudness,
    /// Die Weichen der beiden Seiten.
    split: [BandSplit; 2],
    /// Ein linker Wert, dessen rechter im nächsten Stück kommt.
    carry: Option<f32>,
    frames_heard: u64,
    parts: u64,

    part: LevelPart,
    level_parts: [LevelPart; TEILE_JE_BLOCK],
    level_next: usize,
    level_filled: usize,

    silent: Option<bool>,
    silent_parts: u64,

    second_parts: usize,
    second_momentary_max: Option<f64>,
    second_measured: bool,
    second_band: [f64; 3],
    second_gap: bool,
    history: [HistoryEntry; HISTORY_SECONDS],
    history_next: usize,
    history_filled: usize,
}

impl EarAnalyzer {
    pub fn new(sample_rate: u32) -> Self {
        let rate = if sample_rate == 0 {
            48_000
        } else {
            sample_rate
        };
        Self {
            integrated: IntegratedMeasurement::new(rate),
            dropped_frames: 0,
            loudness: SlidingLoudness::new(rate),
            split: [BandSplit::new(rate), BandSplit::new(rate)],
            carry: None,
            frames_heard: 0,
            parts: 0,
            part: LevelPart::default(),
            level_parts: [LevelPart::default(); TEILE_JE_BLOCK],
            level_next: 0,
            level_filled: 0,
            silent: None,
            silent_parts: 0,
            second_parts: 0,
            second_momentary_max: None,
            second_measured: false,
            second_band: [0.0; 3],
            second_gap: false,
            history: [HistoryEntry::default(); HISTORY_SECONDS],
            history_next: 0,
            history_filled: 0,
        }
    }

    /// Wie viele Teilstücke fertig sind — der Takt, an dem der Faden erkennt, dass es Neues gibt.
    pub fn parts(&self) -> u64 {
        self.parts
    }

    /// Nimmt verschachtelte Stereowerte auf: links, rechts, links, rechts …
    pub fn feed(&mut self, interleaved: &[f32]) {
        let mut rest = interleaved;
        if let Some(left) = self.carry.take() {
            let Some((right, tail)) = rest.split_first() else {
                self.carry = Some(left);
                return;
            };
            self.frame(left, *right);
            rest = tail;
        }
        let (frames, odd) = rest.as_chunks::<2>();
        for frame in frames {
            self.frame(frame[0], frame[1]);
        }
        if let Some(left) = odd.first() {
            self.carry = Some(*left);
        }
    }

    #[inline]
    fn frame(&mut self, left: f32, right: f32) {
        // Dieselbe Vorsicht wie im Lautheitsmesser: Ein nicht endlicher Wert zählt als null.
        let l = if left.is_finite() { left } else { 0.0 };
        let r = if right.is_finite() { right } else { 0.0 };
        self.frames_heard += 1;
        self.integrated.frame(l, r);
        self.part.peak[0] = self.part.peak[0].max(l.abs());
        self.part.peak[1] = self.part.peak[1].max(r.abs());
        self.part.square[0] += f64::from(l) * f64::from(l);
        self.part.square[1] += f64::from(r) * f64::from(r);
        let left_bands = self.split[0].step(f64::from(l));
        let right_bands = self.split[1].step(f64::from(r));
        for (sum, (a, b)) in self
            .part
            .band
            .iter_mut()
            .zip(left_bands.into_iter().zip(right_bands))
        {
            *sum += a * a + b * b;
        }
        if self.loudness.step(l, r) {
            self.finish_part();
        }
    }

    /// Schliesst ein Teilstück von 100 ms ab.
    fn finish_part(&mut self) {
        self.parts += 1;
        for split in &mut self.split {
            split.settle();
        }
        for (sum, part) in self.second_band.iter_mut().zip(self.part.band) {
            *sum += part;
        }
        self.level_parts[self.level_next] = self.part;
        self.level_next = (self.level_next + 1) % TEILE_JE_BLOCK;
        self.level_filled = (self.level_filled + 1).min(TEILE_JE_BLOCK);
        self.part = LevelPart::default();

        // Still ist: gemessen und nichts über dem Gate. Vor dem vollen Fenster ist die Frage offen.
        let momentary = self.loudness.momentary_lufs();
        let measured = self.loudness.momentary_ready();
        self.silent = measured.then(|| momentary.is_none());
        // Seit wann, zählt an den Teilstücken selbst: Das Fenster wird erst still, wenn der Ton fast ganz
        // hinausgelaufen ist.
        if self.loudness.last_part_is_silent() {
            self.silent_parts += 1;
        } else {
            self.silent_parts = 0;
        }

        self.second_measured |= measured;
        if let Some(lufs) = momentary {
            self.second_momentary_max =
                Some(self.second_momentary_max.map_or(lufs, |max| max.max(lufs)));
        }
        self.second_parts += 1;
        if self.second_parts == PARTS_PER_SECOND {
            self.finish_second();
        }
    }

    fn finish_second(&mut self) {
        let frames = (PARTS_PER_SECOND * self.loudness.part_frames()) as f64;
        self.history[self.history_next] = HistoryEntry {
            momentary_lufs_max: self.second_momentary_max,
            silent: self
                .second_measured
                .then(|| self.second_momentary_max.is_none()),
            bands: BandPowers::from_sums(self.second_band, frames),
            gap: self.second_gap,
        };
        self.history_next = (self.history_next + 1) % HISTORY_SECONDS;
        self.history_filled = (self.history_filled + 1).min(HISTORY_SECONDS);
        self.second_parts = 0;
        self.second_momentary_max = None;
        self.second_measured = false;
        self.second_band = [0.0; 3];
        self.second_gap = false;
    }

    /// Vermerkt, dass an dieser Stelle Frames fehlen — der Callback hat sie verworfen.
    ///
    /// Alle gleitenden Fenster beginnen neu. Die laufende Sekunde des Verlaufs trägt den Vermerk.
    pub fn mark_gap(&mut self, frames: u64) {
        if frames == 0 {
            return;
        }
        self.dropped_frames = self.dropped_frames.saturating_add(frames);
        self.integrated.gap(frames);
        self.second_gap = true;
        self.loudness.clear_window();
        self.carry = None;
        self.part = LevelPart::default();
        self.level_filled = 0;
        self.level_next = 0;
        self.silent = None;
        self.silent_parts = 0;
    }

    pub fn write_snapshot(&self, out: &mut EarSnapshot) {
        out.integrated = self.integrated.reading();
        out.frames_heard = self.frames_heard;
        out.momentary_lufs = self.loudness.momentary_lufs();
        out.short_term_lufs = self.loudness.short_term_lufs();
        if self.level_filled == TEILE_JE_BLOCK {
            let frames = (TEILE_JE_BLOCK * self.loudness.part_frames()) as f64;
            let mut peak = [0.0f64; 2];
            let mut square = [0.0f64; 2];
            let mut band = [0.0f64; 3];
            for part in &self.level_parts {
                for (max, value) in peak.iter_mut().zip(part.peak) {
                    *max = max.max(f64::from(value));
                }
                for (sum, value) in square.iter_mut().zip(part.square) {
                    *sum += value;
                }
                for (sum, value) in band.iter_mut().zip(part.band) {
                    *sum += value;
                }
            }
            out.peak = Some(peak);
            out.mean_square = Some([square[0] / frames, square[1] / frames]);
            out.bands = Some(BandPowers::from_sums(band, frames));
        } else {
            out.peak = None;
            out.mean_square = None;
            out.bands = None;
        }
        out.silent = self.silent;
        out.silent_parts = self.silent_parts;
        out.history.clear();
        for back in 1..=self.history_filled {
            let i = (self.history_next + HISTORY_SECONDS - back) % HISTORY_SECONDS;
            out.history.push(self.history[i]);
        }
    }

    /// Der Stand als neuer Schnappschuss — nur Tests; der Faden schreibt in den bestehenden.
    #[cfg(test)]
    pub fn snapshot(&self) -> EarSnapshot {
        let mut out = EarSnapshot {
            history: Vec::with_capacity(HISTORY_SECONDS),
            ..EarSnapshot::default()
        };
        self.write_snapshot(&mut out);
        out
    }
}

#[derive(Debug, Default)]
struct EarShared {
    snapshot: EarSnapshot,
    updated: Option<Instant>,
    request_id: u64,
    request: Option<(u64, MeasurementAction)>,
}

#[derive(Debug, Clone)]
pub struct EarReading {
    pub snapshot: EarSnapshot,
    /// `None`, solange das Ohr noch kein Teilstück gehört hat.
    pub age: Option<Duration>,
    /// Ob das Ohr hört: Das letzte Teilstück ist höchstens [`DEAF_AFTER`] alt.
    pub hears: bool,
}

/// Der geteilte Stand des Ohrs: geschrieben vom Faden, gelesen von der Route.
///
/// Der Mutex liegt auf der Steuerseite. Der Callback kennt ihn nicht; er hält nur das Schreibende des
/// Rings und denselben Verlustzähler, der hier gelesen wird.
#[derive(Debug)]
pub struct EarState {
    shared: Mutex<EarShared>,
    dropped_frames: Arc<AtomicU64>,
    sample_rate: u32,
}

impl EarState {
    pub fn new(sample_rate: u32, dropped_frames: Arc<AtomicU64>) -> Self {
        Self {
            shared: Mutex::new(EarShared {
                snapshot: EarSnapshot {
                    history: Vec::with_capacity(HISTORY_SECONDS),
                    ..EarSnapshot::default()
                },
                updated: None,
                request_id: 0,
                request: None,
            }),
            dropped_frames,
            sample_rate,
        }
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn dropped_frames(&self) -> u64 {
        self.dropped_frames.load(Ordering::Relaxed)
    }

    /// Steuerauftrag; angewendet wird er vom Ohr-Faden nach dem nächsten
    /// Ring-Lesedurchgang. Ein neuerer Auftrag ersetzt einen noch offenen.
    pub fn request_measurement(&self, action: MeasurementAction) -> u64 {
        let mut shared = self.shared.lock().unwrap_or_else(|p| p.into_inner());
        shared.request_id = shared.request_id.saturating_add(1);
        let id = shared.request_id;
        shared.request = Some((id, action));
        id
    }

    fn take_request(&self) -> Option<(u64, MeasurementAction)> {
        self.shared
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .request
            .take()
    }

    /// Legt den Stand des Analysators ab. `now` kommt vom Aufrufer, damit ein Test die Uhr stellen kann.
    pub fn publish(&self, analyzer: &EarAnalyzer, now: Instant) {
        let mut shared = self
            .shared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        analyzer.write_snapshot(&mut shared.snapshot);
        shared.updated = Some(now);
    }

    fn publish_without_audio(&self, analyzer: &EarAnalyzer) {
        let mut shared = self.shared.lock().unwrap_or_else(|p| p.into_inner());
        analyzer.write_snapshot(&mut shared.snapshot);
    }

    /// Liest den Stand, bezogen auf den Zeitpunkt `now`.
    pub fn read_at(&self, now: Instant) -> EarReading {
        let shared = self
            .shared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let age = shared
            .updated
            .map(|updated| now.saturating_duration_since(updated));
        EarReading {
            snapshot: shared.snapshot.clone(),
            age,
            hears: age.is_some_and(|age| age <= DEAF_AFTER),
        }
    }
}

/// Legt den Ring zwischen Callback und Ohr an und berührt seinen Speicher, bevor ihn jemand bekommt.
///
/// `rtrb` holt den Speicher mit `Vec::with_capacity` und fasst ihn nicht an (rtrb 0.4.0, `lib.rs:150`).
/// Soweit der Allokator dafür frische Seiten vom System holt, ist jeder erste Schreibzugriff auf eine
/// davon ein Seitenfehler.
pub fn ear_ring(sample_rate: u32) -> (Producer<f32>, Consumer<f32>) {
    touched_ring(sample_rate as usize * 2 * EAR_RING_SECONDS)
}

/// Ein Ring, dessen Speicher einmal ganz beschrieben und gelesen ist — leer wie ein frischer.
pub(super) fn touched_ring(capacity: usize) -> (Producer<f32>, Consumer<f32>) {
    let (mut producer, mut consumer) = RingBuffer::<f32>::new(capacity);
    // Ein frischer Ring hat genau `capacity` freie Plätze. Schlüge das Beschreiben doch fehl, bliebe
    // der Ring unberührt und leer — das Ohr hörte trotzdem, nur ohne diesen Vorlauf.
    if let Ok(chunk) = producer.write_chunk_uninit(capacity) {
        let written = chunk.fill_from_iter(std::iter::repeat_n(0.0f32, capacity));
        debug_assert_eq!(written, capacity);
    }
    if let Ok(chunk) = consumer.read_chunk(capacity) {
        let (first, second) = chunk.as_slices();
        // Gelesen, nicht nur freigegeben: Der Übersetzer darf das Schreiben darüber nicht für tot halten.
        std::hint::black_box(first.iter().chain(second).sum::<f32>());
        chunk.commit_all();
    }
    (producer, consumer)
}

/// Startet den Faden des Ohrs. Er endet, sobald `stop` gesetzt ist — beim Fallen des `AudioHandle`.
///
/// Scheitert der Start, gibt es kein Ohr; die Musik läuft davon unberührt, und der Callback verwirft in
/// einen Ring, den niemand liest.
pub fn spawn_ear_thread(
    ring: Consumer<f32>,
    state: Arc<EarState>,
    stop: Arc<AtomicBool>,
) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("hades-ohr".into())
        .spawn(move || run(ring, &state, &stop))
        .map(|_| ())
}

/// Die Schleife des Fadens: lesen, rechnen, ablegen, schlafen.
fn run(mut ring: Consumer<f32>, state: &EarState, stop: &AtomicBool) {
    let mut analyzer = EarAnalyzer::new(state.sample_rate());
    // Der Zähler beginnt mit seinem Stream bei null.
    let mut dropped_seen = 0u64;
    let mut published = analyzer.parts();
    while !stop.load(Ordering::Relaxed) {
        let dropped_before = dropped_seen;
        pass(
            &mut ring,
            &mut analyzer,
            &state.dropped_frames,
            &mut dropped_seen,
        );
        let request = state.take_request();
        if let Some((id, action)) = request {
            analyzer.integrated.apply(
                id,
                action,
                analyzer
                    .frames_heard
                    .saturating_add(analyzer.dropped_frames),
            );
        }
        if analyzer.parts() != published {
            published = analyzer.parts();
            state.publish(&analyzer, Instant::now());
        } else if request.is_some() || dropped_before != dropped_seen {
            // Ein Steuerauftrag ist kein neuer Audioblock und darf ein
            // taubes Ohr nicht wieder als hörend ausgeben.
            state.publish_without_audio(&analyzer);
        }
        std::thread::sleep(THREAD_PAUSE);
    }
}

/// An welcher Stelle eines Durchgangs ein Test den Schreiber arbeiten lässt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// Gelesen ist, freigegeben noch nicht: Der Callback sieht den Ring so voll wie vor dem Lesen.
    Reading,
    /// Der Platz ist frei; der Zähler wird gleich gelesen.
    Released,
}

/// Ein Durchgang des Fadens: alles lesen, was im Ring liegt, und eine Lücke an ihre Stelle im Strom
/// setzen.
fn pass(
    ring: &mut Consumer<f32>,
    analyzer: &mut EarAnalyzer,
    dropped: &AtomicU64,
    dropped_seen: &mut u64,
) {
    pass_with(ring, analyzer, dropped, dropped_seen, |_| {});
}

/// [`pass`] mit einer Stelle, an der ein Test den Schreiber arbeiten lässt (im Betrieb leer).
///
/// Der Callback verwirft nur, wenn der Ring voll ist: Was dann darin liegt, ist älter als die
/// Lücke.
fn pass_with(
    ring: &mut Consumer<f32>,
    analyzer: &mut EarAnalyzer,
    dropped: &AtomicU64,
    dropped_seen: &mut u64,
    mut at: impl FnMut(Stage),
) {
    let ready = ring.slots();
    // Alles in einem Stück — nie ein `pop` je Wert.
    if ready > 0
        && let Ok(chunk) = ring.read_chunk(ready)
    {
        let (first, second) = chunk.as_slices();
        analyzer.feed(first);
        analyzer.feed(second);
        at(Stage::Reading);
        chunk.commit_all();
    } else {
        at(Stage::Reading);
    }
    at(Stage::Released);

    let now = dropped.load(Ordering::Relaxed);
    if now == *dropped_seen {
        return;
    }
    let before_gap = ring
        .buffer()
        .capacity()
        .saturating_sub(ready)
        .min(ring.slots());
    if before_gap > 0
        && let Ok(chunk) = ring.read_chunk(before_gap)
    {
        let (first, second) = chunk.as_slices();
        analyzer.feed(first);
        analyzer.feed(second);
        chunk.commit_all();
    }
    analyzer.mark_gap(now.wrapping_sub(*dropped_seen));
    *dropped_seen = now;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyze::lautheit::GATE_ABSOLUT_LUFS;
    use std::f64::consts::TAU;

    /// Dezibel aus einer mittleren Leistung.
    fn db(power: f64) -> f64 {
        10.0 * power.log10()
    }

    /// Ein Stereo-Sinus. `right_sign` dreht die rechte Seite (−1,0 = gegenphasig, 0 = stumm).
    fn tone(amplitude: f64, hz: f64, seconds: f64, rate: u32, right_sign: f32) -> Vec<f32> {
        let n = (seconds * f64::from(rate)).round() as usize;
        let mut pcm = Vec::with_capacity(n * 2);
        for i in 0..n {
            let x = (amplitude * (TAU * hz * i as f64 / f64::from(rate)).sin()) as f32;
            pcm.push(x);
            pcm.push(x * right_sign);
        }
        pcm
    }

    /// Weisses Rauschen aus einem festen Zufallsgenerator (xorshift), gleichverteilt in ±`amplitude`.
    fn noise(amplitude: f32, seconds: f64, rate: u32) -> Vec<f32> {
        let n = (seconds * f64::from(rate)).round() as usize;
        let mut state = 0x2545_F491_4F6C_DD1Du64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            ((state >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
        };
        let mut pcm = Vec::with_capacity(n * 2);
        for _ in 0..n {
            pcm.push(next() * amplitude);
            pcm.push(next() * amplitude);
        }
        pcm
    }

    fn heard(pcm: &[f32], rate: u32) -> EarSnapshot {
        let mut ear = EarAnalyzer::new(rate);
        ear.feed(pcm);
        ear.snapshot()
    }

    /// Das Mittel der beiden mittleren Quadrate — die Gesamtleistung, gegen die die Bänder stehen.
    fn mean_power(s: &EarSnapshot) -> f64 {
        let square = s.mean_square.expect("Pegel");
        (square[0] + square[1]) / 2.0
    }

    /// Ein Takt aus kurzen Tonstücken: alle `period` Frames ein Klick von `click` Frames, der erste bei
    /// `offset`. Beide Seiten gleich.
    fn clicks(
        rate: u32,
        seconds: f64,
        period: usize,
        offset: usize,
        click: usize,
        hz: f64,
    ) -> Vec<f32> {
        let n = (seconds * f64::from(rate)).round() as usize;
        let mut pcm = vec![0.0f32; n * 2];
        for i in offset..n {
            let in_click = (i - offset) % period;
            if in_click < click {
                let x = (0.5 * (TAU * hz * in_click as f64 / f64::from(rate)).sin()) as f32;
                pcm[i * 2] = x;
                pcm[i * 2 + 1] = x;
            }
        }
        pcm
    }

    /// Ein Schlagzeugtakt: alle `period` Frames eine Kick (60 Hz, klingt mit 40 ms ab) und ein Hi-Hat-Stoss
    /// (8 kHz, 10 ms), der erste bei `offset`. `kick` ist die Amplitude der Kick.
    fn drums(rate: u32, seconds: f64, period: usize, offset: usize, kick: f64) -> Vec<f32> {
        let n = (seconds * f64::from(rate)).round() as usize;
        let hat = rate as usize / 100;
        let mut pcm = vec![0.0f32; n * 2];
        for i in offset..n {
            let t = ((i - offset) % period) as f64 / f64::from(rate);
            let mut x = kick * (-t / 0.040).exp() * (TAU * 60.0 * t).sin();
            if (i - offset) % period < hat {
                x += 0.2 * (TAU * 8000.0 * t).sin();
            }
            pcm[i * 2] = x as f32;
            pcm[i * 2 + 1] = x as f32;
        }
        pcm
    }

    /// Bänder am bekannten Ton. 1 kHz mit Amplitude 0,25 steht mit −15,05 dB in der Mitte (0,25²/2),
    /// tief und hoch liegen mindestens 40 dB darunter. Kontrollen: 100 Hz landet tief, 8 kHz hoch — ein
    /// Messer, der alles in die Mitte legte, fiele an beiden.
    #[test]
    fn ein_ton_steht_mit_seiner_leistung_in_seinem_band() {
        for rate in [44_100u32, 48_000, 96_000] {
            let mitte = heard(&tone(0.25, 1000.0, 1.0, rate, 1.0), rate)
                .bands
                .expect("Bänder nach einer Sekunde");
            assert!(
                (db(mitte.mid) + 15.05).abs() < 0.05,
                "{rate} Hz: Mitte {:.2} dB",
                db(mitte.mid)
            );
            assert!(
                db(mitte.mid) - db(mitte.low) > 40.0,
                "{rate} Hz tief {:.1}",
                db(mitte.low)
            );
            assert!(
                db(mitte.mid) - db(mitte.high) > 40.0,
                "{rate} Hz hoch {:.1}",
                db(mitte.high)
            );

            let tief = heard(&tone(0.25, 100.0, 1.0, rate, 1.0), rate)
                .bands
                .expect("Bänder");
            assert!(
                (db(tief.low) + 15.05).abs() < 0.05,
                "{rate} Hz: tief {:.2} dB",
                db(tief.low)
            );
            assert!(db(tief.low) - db(tief.mid) > 40.0);

            let hoch = heard(&tone(0.25, 8000.0, 1.0, rate, 1.0), rate)
                .bands
                .expect("Bänder");
            assert!(
                (db(hoch.high) + 15.05).abs() < 0.05,
                "{rate} Hz: hoch {:.2} dB",
                db(hoch.high)
            );
            assert!(db(hoch.high) - db(hoch.mid) > 40.0);
        }
    }

    /// Die Weiche ergänzt sich in der Leistung, an der härtesten Stelle: Ein Ton genau auf einer Ecke
    /// steht in beiden Nachbarbändern mit je der halben Leistung (−3,01 dB), und die drei Bänder zusammen
    /// sind der Ton — bei 250 wie bei 2500 Hz, bei jeder Rate.
    ///
    /// Kontrolle: Dieselbe Weiche doppelt hintereinander ist die des Isolators (Linkwitz-Riley).
    #[test]
    fn die_weiche_ergaenzt_sich_in_der_leistung_auch_auf_der_ecke() {
        for rate in [44_100u32, 48_000, 96_000] {
            for (ecke, unten) in [(250.0, true), (2500.0, false)] {
                let s = heard(&tone(0.25, ecke, 2.0, rate, 1.0), rate);
                let bands = s.bands.expect("Bänder");
                let gesamt = mean_power(&s);
                let (links, rechts) = if unten {
                    (bands.low, bands.mid)
                } else {
                    (bands.mid, bands.high)
                };
                for zweig in [links, rechts] {
                    assert!(
                        (db(zweig) - db(gesamt) + 3.0103).abs() < 0.02,
                        "{rate} Hz, Ecke {ecke}: Zweig {:.3} dB unter dem Ton",
                        db(gesamt) - db(zweig)
                    );
                }
                assert!(
                    (db(bands.total()) - db(gesamt)).abs() < 0.01,
                    "{rate} Hz, Ecke {ecke}: Summe {:.3} dB gegen {:.3} dB",
                    db(bands.total()),
                    db(gesamt)
                );
            }

            let pcm = tone(0.25, 250.0, 2.0, rate, 1.0);
            let mut tief = [
                butterworth(Pass::Low, 250.0, f64::from(rate)),
                butterworth(Pass::Low, 250.0, f64::from(rate)),
            ];
            let mut hoch = [
                butterworth(Pass::High, 250.0, f64::from(rate)),
                butterworth(Pass::High, 250.0, f64::from(rate)),
            ];
            let (mut p_tief, mut p_hoch, mut p_ton, mut n) = (0.0f64, 0.0f64, 0.0f64, 0usize);
            for (i, frame) in pcm.as_chunks::<2>().0.iter().enumerate() {
                let x = f64::from(frame[0]);
                let a = tief.iter_mut().fold(x, |s, f| cascade(f, s));
                let b = hoch.iter_mut().fold(x, |s, f| cascade(f, s));
                // Die erste Sekunde ist Einschwingen.
                if i >= rate as usize {
                    p_tief += a * a;
                    p_hoch += b * b;
                    p_ton += x * x;
                    n += 1;
                }
            }
            assert!(n > 0);
            assert!((db(p_tief) - db(p_ton) + 6.0206).abs() < 0.02);
            assert!(
                (db(p_tief + p_hoch) - db(p_ton) + 3.0103).abs() < 0.02,
                "{rate} Hz: die doppelte Weiche müsste 3 dB verlieren, verlor {:.3}",
                db(p_ton) - db(p_tief + p_hoch)
            );
        }
    }

    /// Die drei Bänder ergeben zusammen die Leistung des Signals — an Rauschen, das alle drei füllt.
    /// Kontrolle der Normierung: Die halbe Amplitude ist in jedem Band 6,02 dB weniger.
    #[test]
    fn die_baender_ergeben_zusammen_die_gesamtleistung() {
        let rate = 48_000;
        let pcm = noise(0.5, 2.0, rate);
        let s = heard(&pcm, rate);
        let bands = s.bands.expect("Bänder");
        assert!(bands.low > 0.0 && bands.mid > 0.0 && bands.high > 0.0);
        // Gleichverteilt in ±a hat die Leistung a²/3: 0,25/3 = −10,79 dB.
        let erwartet = db(0.5f64 * 0.5 / 3.0);
        assert!(
            (db(bands.total()) - erwartet).abs() < 0.2,
            "Summe {:.2} dB gegen {erwartet:.2} dB",
            db(bands.total())
        );
        // Und gegen das, was der Pegelabgriff über dieselben 400 ms misst — zwei Wege, eine Zahl.
        assert!(
            (db(bands.total()) - db(mean_power(&s))).abs() < 0.05,
            "Bänder {:.3} dB, Effektivwert {:.3} dB",
            db(bands.total()),
            db(mean_power(&s))
        );

        let halb: Vec<f32> = pcm.iter().map(|x| x * 0.5).collect();
        let leiser = heard(&halb, rate).bands.expect("Bänder");
        for (laut, leise) in [
            (bands.low, leiser.low),
            (bands.mid, leiser.mid),
            (bands.high, leiser.high),
        ] {
            assert!((db(laut) - db(leise) - 6.0206).abs() < 0.01);
        }
    }

    /// Gegenphase ändert nichts. Die Bänder mitteln Leistungen, keine Abtastwerte: links = −rechts ist
    /// genauso laut wie links = rechts. Kontrolle: Eine stumme rechte Seite halbiert die Leistung (−3,01 dB).
    #[test]
    fn gegenphase_laesst_die_baender_stehen_und_eine_stumme_seite_halbiert_sie() {
        let rate = 48_000;
        let gleich = heard(&tone(0.25, 1000.0, 1.0, rate, 1.0), rate)
            .bands
            .expect("Bänder");
        let gegen = heard(&tone(0.25, 1000.0, 1.0, rate, -1.0), rate)
            .bands
            .expect("Bänder");
        assert!((db(gleich.mid) - db(gegen.mid)).abs() < 1e-6);
        let einseitig = heard(&tone(0.25, 1000.0, 1.0, rate, 0.0), rate)
            .bands
            .expect("Bänder");
        assert!((db(gleich.mid) - db(einseitig.mid) - 3.0103).abs() < 0.01);
    }

    /// Der Klicktakt steht in den Bändern.
    ///
    /// Das Fenster 1,4 … 1,8 s trägt einen Klick, die Bänder ergeben zusammen seine Leistung (1/80 des
    /// Tonquadrats, −28,06 dB), und der Grossteil steht in der Mitte.
    #[test]
    fn ein_klicktakt_steht_in_den_baendern() {
        let rate = 48_000u32;
        let takt = |bpm: f64, seconds: f64| {
            let period = (60.0 / bpm * f64::from(rate)).round() as usize;
            clicks(rate, seconds, period, 0, rate as usize * 5 / 1000, 1000.0)
        };
        // Tonquadrat 0,5²/2 = 0,125; ein Klick von 5 ms in 400 ms ist 1/80 davon.
        let langsam = heard(&takt(120.0, 1.8), rate);
        let gesamt = mean_power(&langsam);
        assert!(
            (db(gesamt) - db(0.125 / 80.0)).abs() < 0.1,
            "120 BPM: {:.2} dB",
            db(gesamt)
        );
        let bands = langsam.bands.expect("Bänder");
        assert!(
            (db(bands.total()) - db(gesamt)).abs() < 0.2,
            "die Bänder {:.2} dB gegen den Pegel {:.2} dB",
            db(bands.total()),
            db(gesamt)
        );
        assert!(
            db(gesamt) - db(bands.mid) < 1.0,
            "der Klick steht in der Mitte: {:.2} dB unter dem Pegel",
            db(gesamt) - db(bands.mid)
        );
        assert_eq!(langsam.silent, Some(false));
        assert!((langsam.peak.expect("Spitze")[0] - 0.5).abs() < 1e-3);

        let zwei_sekunden = heard(&takt(120.0, 2.0), rate);
        let sekunde = zwei_sekunden.history[0];
        assert!(
            (db(sekunde.bands.total()) - db(0.125 / 100.0)).abs() < 0.2,
            "Sekunde: {:.2} dB",
            db(sekunde.bands.total())
        );
        assert_eq!(sekunde.silent, Some(false));
        assert!(sekunde.momentary_lufs_max.is_some());

        let schnell = heard(&takt(240.0, 1.8), rate);
        assert!((db(mean_power(&schnell)) - db(gesamt) - 3.0103).abs() < 0.1);
        let doppelt = schnell.bands.expect("Bänder");
        assert!((db(doppelt.total()) - db(bands.total()) - 3.0103).abs() < 0.1);

        // Zwischen zwei Klicks: 1,1 … 1,5 s enthält keinen.
        let pause = heard(&takt(120.0, 1.5), rate);
        assert_eq!(pause.silent, Some(true));
        assert!(pause.momentary_lufs.is_none());
        let leer = pause.bands.expect("das Fenster ist voll");
        assert!(leer.low < BAND_FLOOR && leer.mid < BAND_FLOOR && leer.high < BAND_FLOOR);
        assert_eq!(
            pause.history[0].silent,
            Some(false),
            "die Sekunde trägt den Takt"
        );
    }

    /// Die Summe der Bänder ist die Gesamtleistung — auch für Einsätze, in jeder Lage. Derselbe Klick,
    /// um 0, 10, 20, 40, 57,3, 80 und 95 ms gegen das Raster der Teilstücke verschoben: Die Bänder
    /// ergeben zusammen den Pegel auf 0,2 dB, und die Mitte steht in jeder Lage gleich.
    ///
    /// Kontrolle: Ein halb so lauter Klick steht 6,02 dB tiefer — der Vergleich sähe einen Lagefehler.
    #[test]
    fn die_baender_ergeben_den_pegel_auch_fuer_einsaetze_in_jeder_lage() {
        let rate = 48_000u32;
        let period = rate as usize / 2;
        let click = rate as usize * 5 / 1000;
        let mut mitten = Vec::new();
        for versatz_ms in [0.0f64, 10.0, 20.0, 40.0, 57.3, 80.0, 95.0] {
            let offset = (versatz_ms * f64::from(rate) / 1000.0).round() as usize;
            // Der Klick bei 1,5 s + Versatz liegt ganz im Fenster 1,4 … 1,8 s, der davor ganz davor.
            let s = heard(&clicks(rate, 1.8, period, offset, click, 1000.0), rate);
            let bands = s.bands.expect("Bänder");
            let gesamt = mean_power(&s);
            assert!(
                (db(gesamt) - db(0.125 / 80.0)).abs() < 0.1,
                "{versatz_ms} ms"
            );
            assert!(
                (db(bands.total()) - db(gesamt)).abs() < 0.2,
                "{versatz_ms} ms: Bänder {:.3} dB, Pegel {:.3} dB",
                db(bands.total()),
                db(gesamt)
            );
            mitten.push(db(bands.mid));
        }
        let spanne = mitten.iter().copied().fold(f64::MIN, f64::max)
            - mitten.iter().copied().fold(f64::MAX, f64::min);
        assert!(
            spanne < 0.1,
            "die Mitte hängt an der Lage: {spanne:.3} dB über {mitten:?}"
        );

        let leiser: Vec<f32> = clicks(rate, 1.8, period, 0, click, 1000.0)
            .iter()
            .map(|x| x * 0.5)
            .collect();
        let halb = heard(&leiser, rate).bands.expect("Bänder");
        assert!((mitten[0] - db(halb.mid) - 6.0206).abs() < 0.01);
    }

    /// Derselbe Klang, verschoben, ergibt dieselben Bänder. Kick (60 Hz) und Hi-Hat (8 kHz), um eine
    /// halbe Teilstücklänge (50 ms) und um weitere Lagen gegen das Raster verschoben: tief und hoch
    /// stehen auf 0,5 dB gleich.
    ///
    /// Geprüft wird jede Zahl an dem Takt, dessen Schlagabstand ihr Fenster teilt — nur dann enthält
    /// das Fenster bei jeder Lage dieselbe Musik: das Fenster von 400 ms bei 150 BPM (ein Schlag), die
    /// Sekunde des Verlaufs bei 120 BPM (zwei Schläge).
    #[test]
    fn derselbe_klang_verschoben_ergibt_dieselben_baender() {
        let rate = 48_000u32;
        let je_fenster = rate as usize * 4 / 10;
        let je_halbe_sekunde = rate as usize / 2;
        let mut tief = Vec::new();
        let mut hoch = Vec::new();
        let mut tief_sekunde = Vec::new();
        let mut hoch_sekunde = Vec::new();
        for versatz_ms in [0.0f64, 10.0, 20.0, 40.0, 50.0, 57.3, 80.0, 95.0] {
            let offset = (versatz_ms * f64::from(rate) / 1000.0).round() as usize;
            let s = heard(&drums(rate, 4.0, je_fenster, offset, 0.5), rate);
            let bands = s.bands.expect("Bänder");
            tief.push(db(bands.low));
            hoch.push(db(bands.high));
            assert!(
                (db(bands.total()) - db(mean_power(&s))).abs() < 0.2,
                "{versatz_ms} ms: Summe gegen Pegel"
            );
            let sekunde = heard(&drums(rate, 4.0, je_halbe_sekunde, offset, 0.5), rate).history[0];
            tief_sekunde.push(db(sekunde.bands.low));
            hoch_sekunde.push(db(sekunde.bands.high));
        }
        for (name, werte) in [
            ("tief", &tief),
            ("hoch", &hoch),
            ("tief je Sekunde", &tief_sekunde),
            ("hoch je Sekunde", &hoch_sekunde),
        ] {
            let spanne = werte.iter().copied().fold(f64::MIN, f64::max)
                - werte.iter().copied().fold(f64::MAX, f64::min);
            assert!(
                spanne < 0.5,
                "{name} hängt an der Lage: {spanne:.3} dB über {werte:?}"
            );
        }

        let leiser = heard(
            &drums(rate, 4.0, je_fenster, 0, 0.5 * 10f64.powf(-3.0 / 20.0)),
            rate,
        )
        .bands
        .expect("Bänder");
        assert!(
            (tief[0] - db(leiser.low) - 3.0).abs() < 0.05,
            "{:.3}",
            tief[0] - db(leiser.low)
        );
        assert!((hoch[0] - db(leiser.high)).abs() < 0.05);
    }

    /// Pegel am bekannten Ton: Spitze 0,5, mittleres Quadrat 0,125 je Seite. Kontrolle: Die rechte
    /// Seite 6 dB leiser steht 6 dB tiefer — und nur sie.
    #[test]
    fn spitze_und_effektivwert_stimmen_je_seite() {
        let rate = 48_000;
        let mut pcm = tone(0.5, 440.0, 1.0, rate, 1.0);
        for frame in pcm.as_chunks_mut::<2>().0 {
            frame[1] *= 0.5;
        }
        let s = heard(&pcm, rate);
        let peak = s.peak.expect("Spitze");
        let square = s.mean_square.expect("Quadrat");
        assert!((peak[0] - 0.5).abs() < 1e-3, "links {}", peak[0]);
        assert!((peak[1] - 0.25).abs() < 1e-3, "rechts {}", peak[1]);
        assert!((square[0] - 0.125).abs() < 1e-3);
        assert!((db(square[0]) - db(square[1]) - 6.0206).abs() < 0.01);
    }

    /// Still ist nicht taub und nicht leise. Nullen ergeben `silent`, keine Lautheit und keinen Pegel
    /// als Zahl. Kontrollen: Ein Ton ist nicht still; und vor dem vollen Fenster ist die Frage offen
    /// (`None`), nicht mit „still" beantwortet.
    #[test]
    fn stille_ist_still_ohne_erfundene_zahl() {
        let rate = 48_000;
        let still = heard(&vec![0.0f32; rate as usize * 2 * 2], rate);
        assert_eq!(still.silent, Some(true));
        assert_eq!(still.silent_parts, 20);
        assert!(still.momentary_lufs.is_none());
        assert!(still.short_term_lufs.is_none());
        assert_eq!(still.peak, Some([0.0, 0.0]));
        assert_eq!(still.bands, Some(BandPowers::default()));
        assert_eq!(still.history[0].silent, Some(true));
        assert_eq!(still.history[1].silent, Some(true));

        let ton = heard(&tone(0.25, 1000.0, 2.0, rate, 1.0), rate);
        assert_eq!(ton.silent, Some(false));
        assert_eq!(ton.silent_parts, 0);
        assert_eq!(ton.history[0].silent, Some(false));

        // 300 ms: drei Teilstücke, das Fenster von 400 ms ist nicht voll.
        let mut kurz = EarAnalyzer::new(rate);
        kurz.feed(&vec![0.0f32; (rate as usize * 3 / 10) * 2]);
        assert_eq!(kurz.parts(), 3);
        assert_eq!(kurz.snapshot().silent, None);
        assert!(kurz.snapshot().peak.is_none());
        assert!(kurz.snapshot().bands.is_none());
    }

    /// Nach dem Ton kommt Stille, keine Zahl. Zu jedem Zehntel danach steht in Lautheit und Bändern
    /// entweder ein Wert über dem Messboden oder keiner; die zweite Sekunde nach dem Stopp steht im
    /// Verlauf als still ohne Zahl.
    ///
    /// Kontrolle: Im Ton stehen dieselben Felder als Zahlen da.
    #[test]
    fn nach_dem_ton_kommt_stille_und_keine_zahl() {
        let rate = 48_000u32;
        let teil = rate as usize / 10 * 2;
        let mut ear = EarAnalyzer::new(rate);
        ear.feed(&tone(0.25, 1000.0, 4.0, rate, 1.0));
        let im_ton = ear.snapshot();
        assert!(im_ton.momentary_lufs.is_some() && im_ton.short_term_lufs.is_some());
        assert!(im_ton.bands.expect("Bänder").mid > BAND_FLOOR);
        assert_eq!(im_ton.silent_parts, 0);

        let null = vec![0.0f32; teil];
        for zehntel in 1..=60u64 {
            ear.feed(&null);
            let s = ear.snapshot();
            for lufs in [s.momentary_lufs, s.short_term_lufs].into_iter().flatten() {
                assert!(
                    lufs >= GATE_ABSOLUT_LUFS,
                    "+{zehntel} Zehntel: {lufs} LUFS unter dem Gate"
                );
            }
            // Das erste Teilstück nach dem Tonende trägt noch die Fahne des Messfilters; danach zählt es.
            assert_eq!(
                s.silent_parts,
                zehntel.saturating_sub(1),
                "+{zehntel} Zehntel"
            );
            if zehntel >= 5 {
                assert_eq!(s.silent, Some(true), "+{zehntel} Zehntel");
                assert!(s.momentary_lufs.is_none(), "+{zehntel} Zehntel");
                assert_eq!(s.peak, Some([0.0, 0.0]));
                let bands = s.bands.expect("volles Fenster");
                assert!(
                    bands.low < BAND_FLOOR && bands.mid < BAND_FLOOR && bands.high < BAND_FLOOR,
                    "+{zehntel} Zehntel: {bands:?}"
                );
            }
        }
        let s = ear.snapshot();
        assert_eq!(s.history.len(), 10);
        // Sekunde 4 … 5 trägt das Ausklingen (laut), ab Sekunde 5 ist jede still und ohne Zahl.
        assert!(s.history[5].momentary_lufs_max.is_some());
        assert_eq!(s.history[5].silent, Some(false));
        for (vor, eintrag) in s.history.iter().take(5).enumerate() {
            assert_eq!(eintrag.silent, Some(true), "vor {} s", vor + 1);
            assert_eq!(eintrag.momentary_lufs_max, None, "vor {} s", vor + 1);
            assert!(eintrag.bands.mid < BAND_FLOOR, "vor {} s", vor + 1);
        }
        // Und kein Filter rechnet im Leerlauf weiter: alle Zustände stehen auf null.
        for split in &ear.split {
            for sections in [&split.low, &split.above_low, &split.mid, &split.high] {
                assert!(sections.iter().all(Biquad::ruht), "{sections:?}");
            }
        }
    }

    /// Ein Ton unter dem Gate ist still, obwohl er nicht null ist: −80 dBFS Spitze hat keine Lautheit,
    /// aber einen Pegel und ein Band. Kontrolle: −60 dBFS ist nicht still und hat eine Lautheit.
    #[test]
    fn das_gate_trennt_still_von_leise() {
        let rate = 48_000;
        let unter = heard(&tone(1e-4, 1000.0, 1.0, rate, 1.0), rate);
        assert_eq!(unter.silent, Some(true));
        assert!(
            unter.momentary_lufs.is_none(),
            "unter dem Gate steht keine Zahl"
        );
        assert!((db(mean_power(&unter)) + 83.01).abs() < 0.1);
        assert!(unter.bands.expect("Bänder").mid > BAND_FLOOR);
        let ueber = heard(&tone(1e-3, 1000.0, 1.0, rate, 1.0), rate);
        assert_eq!(ueber.silent, Some(false));
        assert!(ueber.momentary_lufs.expect("messbar") > GATE_ABSOLUT_LUFS);
    }

    /// Gestückelt wie am Stück. Dieselben Werte in Stücken von 1, 7, 480·2 und 1000 Werten — auch in
    /// ungeraden, die mitten im Frame enden — ergeben denselben Schnappschuss, Feld für Feld.
    /// Kontrolle: Ein um ein Sample versetzter Strom ergibt einen anderen (links und rechts vertauscht).
    #[test]
    fn die_stueckelung_aendert_keine_zahl() {
        let rate = 48_000;
        let mut pcm = tone(0.3, 300.0, 2.3, rate, 1.0);
        for (i, frame) in pcm.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            frame[1] = 0.1 * ((i % 97) as f32 / 97.0 - 0.5);
        }
        let ganz = heard(&pcm, rate);
        for stueck in [1usize, 7, 960, 1000] {
            let mut ear = EarAnalyzer::new(rate);
            for teil in pcm.chunks(stueck) {
                ear.feed(teil);
            }
            assert_eq!(ear.snapshot(), ganz, "Stücke von {stueck} Werten");
        }
        let versetzt = heard(&pcm[1..], rate);
        assert_ne!(versetzt.mean_square, ganz.mean_square);
    }

    /// Eine Lücke steht im Verlauf und leert die Fenster. Kontrolle: Ohne Lücke trägt keine Sekunde
    /// den Vermerk, und `mark_gap(0)` ist keiner.
    #[test]
    fn eine_luecke_wird_vermerkt_und_leert_die_fenster() {
        let rate = 48_000;
        let pcm = tone(0.25, 1000.0, 2.5, rate, 1.0);
        let mut ear = EarAnalyzer::new(rate);
        ear.feed(&pcm);
        let vorher = ear.snapshot();
        assert_eq!(vorher.history.len(), 2);
        assert!(vorher.history.iter().all(|e| !e.gap));
        assert!(vorher.momentary_lufs.is_some());

        ear.mark_gap(0);
        assert_eq!(ear.snapshot(), vorher, "null Frames sind keine Lücke");

        ear.mark_gap(4_800);
        let danach = ear.snapshot();
        assert!(danach.momentary_lufs.is_none());
        assert!(danach.peak.is_none());
        assert!(danach.bands.is_none());
        assert_eq!(danach.silent, None);

        ear.feed(&tone(0.25, 1000.0, 0.5, rate, 1.0));
        let s = ear.snapshot();
        assert_eq!(s.history.len(), 3);
        assert!(s.history[0].gap, "die jüngste Sekunde trägt die Lücke");
        assert!(!s.history[1].gap && !s.history[2].gap);
        assert!(
            s.momentary_lufs.is_some(),
            "nach 400 ms steht das Fenster wieder"
        );
    }

    /// Der Verlauf läuft mit und vergisst nach sechzig Sekunden. Jüngste Sekunde zuerst: Ein lauter
    /// Schluss steht vorn. Kontrolle: Der leise Anfang steht hinten und ist 20 dB leiser.
    #[test]
    fn der_verlauf_traegt_die_juengste_sekunde_zuerst() {
        let rate = 44_100;
        let mut ear = EarAnalyzer::new(rate);
        ear.feed(&tone(0.02, 1000.0, 3.0, rate, 1.0));
        ear.feed(&tone(0.2, 1000.0, 2.0, rate, 1.0));
        let s = ear.snapshot();
        assert_eq!(s.history.len(), 5);
        let jung = s.history[0].momentary_lufs_max.expect("messbar");
        let alt = s.history[4].momentary_lufs_max.expect("messbar");
        assert!((jung - alt - 20.0).abs() < 0.1, "{jung:.2} gegen {alt:.2}");
        assert!((db(s.history[0].bands.mid) - db(0.2f64 * 0.2 / 2.0)).abs() < 0.05);
        assert!(s.history.iter().all(|e| e.silent == Some(false)));

        ear.feed(&vec![0.0f32; rate as usize * 2 * 70]);
        let s = ear.snapshot();
        assert_eq!(s.history.len(), HISTORY_SECONDS);
        assert!(s.history.iter().all(|e| e.momentary_lufs_max.is_none()));
        assert!(s.history.iter().all(|e| e.silent == Some(true)));
    }

    /// Hören ist eine Frage der Zeit. Ohne ein einziges Teilstück hört das Ohr nicht; nach einem hört
    /// es, bis das letzte älter als eine halbe Sekunde ist.
    #[test]
    fn das_ohr_ist_taub_ohne_zufuhr() {
        let rate = 48_000;
        let state = EarState::new(rate, Arc::new(AtomicU64::new(0)));
        let start = Instant::now();
        let leer = state.read_at(start);
        assert!(!leer.hears);
        assert!(leer.age.is_none());
        assert_eq!(leer.snapshot.silent, None, "taub ist nicht still");

        let mut ear = EarAnalyzer::new(rate);
        ear.feed(&vec![0.0f32; rate as usize * 2]);
        state.publish(&ear, start);
        let frisch = state.read_at(start + Duration::from_millis(100));
        assert!(frisch.hears);
        assert_eq!(frisch.age, Some(Duration::from_millis(100)));
        assert_eq!(frisch.snapshot.silent, Some(true), "still, aber hörend");

        let alt = state.read_at(start + Duration::from_millis(600));
        assert!(!alt.hears);
        assert_eq!(alt.snapshot, frisch.snapshot);
    }

    /// Schreibt wie der Callback: nur ganze Frames, nur was passt, in einem Stück. Gibt zurück, wie viele
    /// Werte hineingingen.
    fn write(tx: &mut rtrb::Producer<f32>, frames: usize, value: f32) -> usize {
        let fits = (tx.slots() / 2).min(frames) * 2;
        if fits > 0 {
            let chunk = tx.write_chunk_uninit(fits).expect("Platz geprüft");
            chunk.fill_from_iter(std::iter::repeat_n(value, fits));
        }
        fits
    }

    /// Der Ring kommt berührt und leer beim Callback an — für jede Abtastrate, die das Gerät haben
    /// kann. „Wie ein frischer" heisst dreierlei: nichts zu lesen, alle Plätze zu schreiben, und was in
    /// Blöcken von 480 Frames hineingeht, kommt in derselben Reihenfolge heraus. Zweimal hintereinander,
    /// weil der Ring nach dem Berühren an seiner Nahtstelle steht und der zweite Umlauf über sie läuft.
    #[test]
    fn der_ring_ist_nach_dem_beruehren_leer_und_voll_beschreibbar() {
        fn wie_frisch(
            tx: &mut Producer<f32>,
            rx: &mut Consumer<f32>,
            capacity: usize,
        ) -> Result<(), String> {
            if rx.slots() != 0 {
                return Err(format!("{} Werte liegen noch im Ring", rx.slots()));
            }
            if tx.slots() != capacity {
                return Err(format!(
                    "nur {} von {capacity} Plätzen sind frei",
                    tx.slots()
                ));
            }
            let mut written = 0usize;
            while written < capacity {
                let block = 960.min(capacity - written);
                let chunk = tx
                    .write_chunk_uninit(block)
                    .map_err(|e| format!("der Block ab Wert {written} passt nicht: {e}"))?;
                let start = written;
                written += chunk.fill_from_iter((0..block).map(|i| (start + i) as f32));
            }
            if !tx.is_full() {
                return Err(format!("nach {capacity} Werten ist der Ring nicht voll"));
            }
            let chunk = rx.read_chunk(capacity).map_err(|e| e.to_string())?;
            let (first, second) = chunk.as_slices();
            let in_order = first
                .iter()
                .chain(second)
                .enumerate()
                .all(|(i, value)| *value == i as f32);
            chunk.commit_all();
            if in_order {
                Ok(())
            } else {
                Err("die Werte kommen nicht so heraus, wie sie hineingingen".into())
            }
        }

        for rate in [44_100u32, 48_000, 96_000] {
            let capacity = rate as usize * 2 * EAR_RING_SECONDS;
            let (mut tx, mut rx) = ear_ring(rate);
            assert_eq!(tx.buffer().capacity(), capacity, "{rate} Hz");
            assert_eq!(wie_frisch(&mut tx, &mut rx, capacity), Ok(()), "{rate} Hz");
            assert_eq!(
                wie_frisch(&mut tx, &mut rx, capacity),
                Ok(()),
                "{rate} Hz, zweiter Umlauf"
            );
        }
        // Auch die Grenzfälle der Länge: ein Platz, und eine Länge, die kein ganzer Block ist.
        for capacity in [1usize, 961, 1919] {
            let (mut tx, mut rx) = touched_ring(capacity);
            assert_eq!(
                wie_frisch(&mut tx, &mut rx, capacity),
                Ok(()),
                "{capacity} Plätze"
            );
        }

        let (mut tx, mut rx) = RingBuffer::<f32>::new(64);
        tx.write_chunk_uninit(64)
            .expect("ein frischer Ring hat Platz")
            .fill_from_iter(std::iter::repeat_n(0.0f32, 64));
        let voll = wie_frisch(&mut tx, &mut rx, 64).expect_err("nicht geleert");
        assert!(voll.contains("64 Werte liegen noch"), "{voll}");
        rx.read_chunk(32).expect("64 liegen darin").commit_all();
        let halb = wie_frisch(&mut tx, &mut rx, 64).expect_err("nur halb geleert");
        assert!(halb.contains("32 Werte liegen noch"), "{halb}");
    }

    /// Die Lücke liegt an ihrer Stelle im Strom. Der Ring fasst 2400 Frames. Darin liegen 1000 (A);
    /// während der Faden sie auswertet, schreibt der Callback weiter, bis der Ring voll ist (B, 1400
    /// Frames), und verwirft dann 300.
    #[test]
    fn die_luecke_liegt_zwischen_dem_ton_davor_und_dem_danach() {
        let rate = 48_000u32;
        let durchgang = |verlust: u64| {
            let (mut tx, mut rx) = rtrb::RingBuffer::<f32>::new(4_800);
            let dropped = AtomicU64::new(0);
            let mut seen = 0u64;
            let mut ear = EarAnalyzer::new(rate);
            assert_eq!(write(&mut tx, 1000, 0.9), 2000);
            pass_with(
                &mut rx,
                &mut ear,
                &dropped,
                &mut seen,
                |stage| match stage {
                    Stage::Reading => {
                        // Der Platz von A ist noch nicht frei: Es passen genau die restlichen 1400 Frames.
                        assert_eq!(write(&mut tx, 5000, 0.5), 2800);
                        dropped.fetch_add(verlust, Ordering::Relaxed);
                    }
                    Stage::Released => assert_eq!(write(&mut tx, 200, 0.1), 400),
                },
            );
            (ear, rx, seen)
        };

        let (mut ear, mut rx, mut seen) = durchgang(300);
        assert_eq!(ear.frames_heard, 2400, "A und B, beide älter als die Lücke");
        assert!(ear.second_gap, "die Lücke ist vermerkt");
        assert_eq!(seen, 300);
        assert_eq!(rx.slots(), 400, "C liegt noch im Ring");
        assert_eq!(
            ear.part.peak,
            [0.0, 0.0],
            "nach der Lücke ist das Fenster leer"
        );
        pass(&mut rx, &mut ear, &AtomicU64::new(300), &mut seen);
        assert_eq!(ear.frames_heard, 2600);
        assert_eq!(
            ear.part.peak,
            [0.1, 0.1],
            "das Fenster nach der Lücke trägt nur C — B stünde mit 0,5 da"
        );

        let (ear, rx, seen) = durchgang(0);
        assert_eq!(
            ear.frames_heard, 1000,
            "ohne Verlust nur, was beim Blick da war"
        );
        assert!(!ear.second_gap);
        assert_eq!((seen, rx.slots()), (0, 3200));
    }

    /// Der Faden beginnt beim Zählerstand null; findet er den Ring voll und den Zähler schon bei 96,
    /// steht die Lücke hinter dem vollen Ring. Kontrolle: Derselbe volle Ring mit dem Zähler auf
    /// null ist keine.
    #[test]
    fn ein_verlust_vor_dem_fadenstart_wird_vermerkt() {
        for (verlust, erwartet) in [(96u64, true), (0, false)] {
            let (mut tx, mut rx) = rtrb::RingBuffer::<f32>::new(4_800);
            assert_eq!(write(&mut tx, 2400, 0.7), 4800);
            let dropped = AtomicU64::new(verlust);
            let mut seen = 0u64;
            let mut ear = EarAnalyzer::new(48_000);
            pass(&mut rx, &mut ear, &dropped, &mut seen);
            assert_eq!(ear.frames_heard, 2400);
            assert_eq!(ear.second_gap, erwartet, "Zähler {verlust}");
            assert_eq!(seen, verlust);
        }
    }

    /// Der Faden liest den Ring und legt ab — das eine Stück, das die Rechnung oben nicht prüft.
    /// Kontrolle: Der Verlustzähler des Callbacks wird zur Lücke im Verlauf.
    #[test]
    fn der_faden_hoert_was_im_ring_liegt_und_vermerkt_verluste() {
        let rate = 48_000u32;
        let (mut tx, rx) = rtrb::RingBuffer::<f32>::new(rate as usize * 2 * EAR_RING_SECONDS);
        let dropped = Arc::new(AtomicU64::new(0));
        let state = Arc::new(EarState::new(rate, Arc::clone(&dropped)));
        let stop = Arc::new(AtomicBool::new(false));
        spawn_ear_thread(rx, Arc::clone(&state), Arc::clone(&stop)).expect("Faden");

        let pcm = tone(0.25, 1000.0, 1.6, rate, 1.0);
        let mut schreibe = |teil: &[f32]| {
            // Wie der Callback: nur was passt, in einem Stück.
            let mut rest = teil;
            while !rest.is_empty() {
                let passt = (tx.slots() & !1).min(rest.len());
                if passt == 0 {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                }
                let chunk = tx.write_chunk_uninit(passt).expect("Platz geprüft");
                chunk.fill_from_iter(rest[..passt].iter().copied());
                rest = &rest[passt..];
            }
        };
        for teil in pcm.chunks(960) {
            schreibe(teil);
        }
        let warte_bis = |was: &str, erfuellt: &dyn Fn(&EarReading) -> bool| {
            let frist = Instant::now() + Duration::from_secs(5);
            loop {
                let gelesen = state.read_at(Instant::now());
                if erfuellt(&gelesen) {
                    return gelesen;
                }
                assert!(Instant::now() < frist, "der Faden kam nicht so weit: {was}");
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        // 1,6 s sind genau sechzehn Teilstücke; abgelegt wird nach jedem fertigen.
        let alles = pcm.len() as u64 / 2;
        let gehoert = warte_bis("1,6 s gehört", &|r| r.snapshot.frames_heard >= alles);
        assert!(gehoert.hears);
        assert_eq!(gehoert.snapshot.frames_heard, alles);
        let m = gehoert.snapshot.momentary_lufs.expect("messbar");
        // Stereo-Sinus, Spitze 0,25 = −12,04 dBFS. Die Lautheit ist −12,03 LUFS (die K-Gewichtung hat bei
        // 1 kHz +0,698 dB, die Konstante −0,691 hebt nur 997 Hz auf); geprüft wird auf ein Zehntel.
        assert!((m + 12.04).abs() < 0.1, "momentan {m:.2}");
        assert!(gehoert.snapshot.history.iter().all(|e| !e.gap));

        // Der Verlust. Im Verlauf steht er, sobald die Sekunde, die ihn trägt, abgeschlossen ist; dafür
        // muss der Strom weiterlaufen.
        dropped.store(480, Ordering::Relaxed);
        let halbe_sekunde = tone(0.25, 1000.0, 0.5, rate, 1.0);
        let mut gefunden = false;
        for _ in 0..40 {
            schreibe(&halbe_sekunde);
            std::thread::sleep(Duration::from_millis(60));
            if state
                .read_at(Instant::now())
                .snapshot
                .history
                .iter()
                .any(|e| e.gap)
            {
                gefunden = true;
                break;
            }
        }
        assert!(
            gefunden,
            "der Verlust des Callbacks steht nach zwanzig Sekunden Ton nicht als Lücke im Verlauf"
        );
        assert_eq!(state.dropped_frames(), 480);
        stop.store(true, Ordering::Relaxed);
    }

    /// Was die Auswertung im Faden kostet — nur im Release-Lauf sinnvoll, darum ignoriert:
    /// `cargo test --release ohr_faden_kosten -- --ignored --nocapture`.
    ///
    /// Sechzig Sekunden Rauschen, gefüttert in den Stücken, in denen der Faden liest (25 ms). Gemeldet
    /// wird die Rechenzeit je Sekunde Ton: 10 ms je Sekunde sind ein Prozent eines Kerns.
    #[test]
    #[ignore = "Messung, nur im Release-Lauf aussagekräftig"]
    fn ohr_faden_kosten_release() {
        for rate in [48_000u32, 96_000] {
            let pcm = noise(0.3, 60.0, rate);
            let stueck = rate as usize / 40 * 2;

            let mut ear = EarAnalyzer::new(rate);
            let start = Instant::now();
            for teil in pcm.chunks(stueck) {
                ear.feed(std::hint::black_box(teil));
            }
            let ganz_ms = start.elapsed().as_secs_f64() * 1000.0 / 60.0;
            std::hint::black_box(ear.snapshot());

            let mut split = [BandSplit::new(rate), BandSplit::new(rate)];
            let mut summe = [0.0f64; 3];
            let start = Instant::now();
            for frame in pcm.as_chunks::<2>().0 {
                let l = split[0].step(f64::from(frame[0]));
                let r = split[1].step(f64::from(frame[1]));
                for (s, (a, b)) in summe.iter_mut().zip(l.into_iter().zip(r)) {
                    *s += a * a + b * b;
                }
            }
            let baender_ms = start.elapsed().as_secs_f64() * 1000.0 / 60.0;
            std::hint::black_box(summe);

            let mut laut = SlidingLoudness::new(rate);
            let start = Instant::now();
            for frame in pcm.as_chunks::<2>().0 {
                std::hint::black_box(laut.step(frame[0], frame[1]));
            }
            let lautheit_ms = start.elapsed().as_secs_f64() * 1000.0 / 60.0;

            println!(
                "OHR-FADEN rate={rate} ganz_ms_je_s={ganz_ms:.3} ({:.2} % eines Kerns) baender_ms_je_s={baender_ms:.3} lautheit_ms_je_s={lautheit_ms:.3}",
                ganz_ms / 10.0
            );
            assert!(
                ganz_ms < 100.0,
                "die Auswertung braucht mehr als ein Zehntel eines Kerns"
            );
        }
    }
}
