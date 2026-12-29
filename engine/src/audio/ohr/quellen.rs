//! Feste Quellenmesser des Ohrs. Kein Heapzugriff im Renderpfad.
//!
//! Die Messung liegt vor der gemeinsamen Masterkette. Ein Quellenweg kann
//! während einer Quellenblende mehrere Signale tragen; das ist kein Solo-Stem.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering, fence};

use crate::analyze::lautheit::SlidingLoudness;
use crate::deck::MAX_KANAELE;

pub const GLOBAL: usize = 0;
pub const CUT: usize = MAX_KANAELE + 1;
pub const SOURCE_COUNT: usize = MAX_KANAELE + 2;

#[derive(Debug, Clone, Copy, Default)]
pub struct SourceReading {
    pub peak: f32,
    pub rms: f32,
    pub momentary_lufs: Option<f64>,
    pub loudness_ready: bool,
    pub frames: u64,
}

#[derive(Debug)]
struct SourceMeter {
    loudness: SlidingLoudness,
    peak: f32,
    square: f64,
    frames: u64,
    reading: SourceReading,
}

impl SourceMeter {
    fn new(rate: u32) -> Self {
        Self {
            loudness: SlidingLoudness::new(rate),
            peak: 0.0,
            square: 0.0,
            frames: 0,
            reading: SourceReading::default(),
        }
    }

    #[inline]
    fn frame(&mut self, left: f32, right: f32) {
        let l = if left.is_finite() { left } else { 0.0 };
        let r = if right.is_finite() { right } else { 0.0 };
        self.peak = self.peak.max(l.abs()).max(r.abs());
        self.square += (f64::from(l).powi(2) + f64::from(r).powi(2)) * 0.5;
        self.frames += 1;
        self.loudness.step(l, r);
    }

    fn finish(&mut self, block_frames: usize) {
        // Übersprungene/inaktive Quellen tragen digitale Null bei. Ein altes
        // Lautheitsfenster darf nach Entfernen oder Ruhe nicht stehen bleiben.
        if self.frames == 0 {
            self.loudness.clear_window();
        } else {
            while self.frames < block_frames as u64 {
                self.frame(0.0, 0.0);
            }
        }
        self.reading = SourceReading {
            peak: self.peak,
            rms: if block_frames == 0 {
                0.0
            } else {
                (self.square / block_frames as f64).sqrt() as f32
            },
            momentary_lufs: self.loudness.momentary_lufs(),
            loudness_ready: self.loudness.momentary_ready(),
            frames: block_frames as u64,
        };
        self.peak = 0.0;
        self.square = 0.0;
        self.frames = 0;
    }
}

#[derive(Debug)]
pub struct SourceMeters {
    pub enabled: bool,
    meters: [SourceMeter; SOURCE_COUNT],
}

impl SourceMeters {
    /// Nur beim Mixeraufbau: Filterkoeffizienten und feste Fenster vorbereiten.
    pub fn new(rate: u32) -> Self {
        Self {
            enabled: false,
            meters: std::array::from_fn(|_| SourceMeter::new(rate)),
        }
    }

    #[inline]
    pub fn frame(&mut self, source: usize, offset: usize, left: f32, right: f32) {
        if self.enabled
            && let Some(meter) = self.meters.get_mut(source)
        {
            // Ein Quellenwechsel kann mitten im Block erfolgen. Vorherige
            // Nullframes zählen zeitlich mit, statt das LUFS-Fenster zu stauchen.
            while meter.frames < offset as u64 {
                meter.frame(0.0, 0.0);
            }
            meter.frame(left, right);
        }
    }

    pub fn finish(&mut self, frames: usize) {
        if self.enabled {
            for meter in &mut self.meters {
                meter.finish(frames);
            }
        }
    }

    pub fn publish(&self, telemetry: &SourceTelemetry) {
        if self.enabled {
            telemetry.set(self.meters.each_ref().map(|m| m.reading));
        }
    }
}

#[derive(Debug, Default)]
struct AtomicSource {
    peak: AtomicU32,
    rms: AtomicU32,
    lufs: AtomicU64,
    ready: AtomicU32,
    frames: AtomicU64,
}

/// Ein Schreiber, begrenzt lesender Steuerpfad; Muster StereoTelemetrie.
#[derive(Debug, Default)]
pub struct SourceTelemetry {
    sequence: AtomicU64,
    sources: [AtomicSource; SOURCE_COUNT],
}

impl SourceTelemetry {
    fn set(&self, readings: [SourceReading; SOURCE_COUNT]) {
        self.sequence.fetch_add(1, Ordering::AcqRel);
        fence(Ordering::Release);
        for (target, reading) in self.sources.iter().zip(readings) {
            target.peak.store(reading.peak.to_bits(), Ordering::Relaxed);
            target.rms.store(reading.rms.to_bits(), Ordering::Relaxed);
            target.lufs.store(
                reading.momentary_lufs.unwrap_or(f64::NAN).to_bits(),
                Ordering::Relaxed,
            );
            target
                .ready
                .store(u32::from(reading.loudness_ready), Ordering::Relaxed);
            target.frames.store(reading.frames, Ordering::Relaxed);
        }
        self.sequence.fetch_add(1, Ordering::Release);
    }

    pub fn read(&self) -> Option<[SourceReading; SOURCE_COUNT]> {
        for _ in 0..3 {
            let before = self.sequence.load(Ordering::Acquire);
            if before == 0 || before & 1 != 0 {
                continue;
            }
            let readings = self.sources.each_ref().map(|s| {
                let lufs = f64::from_bits(s.lufs.load(Ordering::Relaxed));
                SourceReading {
                    peak: f32::from_bits(s.peak.load(Ordering::Relaxed)),
                    rms: f32::from_bits(s.rms.load(Ordering::Relaxed)),
                    momentary_lufs: lufs.is_finite().then_some(lufs),
                    loudness_ready: s.ready.load(Ordering::Relaxed) != 0,
                    frames: s.frames.load(Ordering::Relaxed),
                }
            });
            fence(Ordering::Acquire);
            if self.sequence.load(Ordering::Relaxed) == before {
                return Some(readings);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn teilblock_zaehlt_fehlende_nullframes_an_ihrer_zeitstelle() {
        let mut sparse = SourceMeters::new(48_000);
        let mut full = SourceMeters::new(48_000);
        sparse.enabled = true;
        full.enabled = true;
        let a = SourceTelemetry::default();
        let b = SourceTelemetry::default();
        for _ in 0..50 {
            for offset in 0..480 {
                let tone = (std::f32::consts::TAU * 1000.0 * offset as f32 / 48_000.0).sin() * 0.25;
                if (120..360).contains(&offset) {
                    sparse.frame(1, offset, tone, tone);
                    full.frame(1, offset, tone, tone);
                } else {
                    full.frame(1, offset, 0.0, 0.0);
                }
            }
            sparse.finish(480);
            full.finish(480);
        }
        sparse.publish(&a);
        full.publish(&b);
        let a = a.read().unwrap()[1];
        let b = b.read().unwrap()[1];
        assert!(a.rms > 0.0);
        assert!(a.momentary_lufs.is_some());
        assert_eq!(a.rms, b.rms);
        assert_eq!(a.momentary_lufs, b.momentary_lufs);
        assert_eq!(a.frames, 480);
    }

    #[test]
    fn jede_quelle_hat_ton_und_stille_als_gegenprobe() {
        let telemetry = SourceTelemetry::default();
        assert!(telemetry.read().is_none());
        for source in 0..SOURCE_COUNT {
            let mut meters = SourceMeters::new(48_000);
            meters.enabled = true;
            for _ in 0..50 {
                for i in 0..480 {
                    let tone = (std::f32::consts::TAU * 1000.0 * i as f32 / 48_000.0).sin() * 0.25;
                    meters.frame(source, i, tone, tone);
                }
                meters.finish(480);
            }
            meters.publish(&telemetry);
            let readings = telemetry.read().unwrap();
            let reading = readings[source];
            assert!((reading.rms - 0.17678).abs() < 0.0001);
            assert!((reading.momentary_lufs.unwrap() + 12.04).abs() < 0.15);
            assert!(reading.loudness_ready);
            for (i, other) in readings.iter().enumerate() {
                if i != source {
                    assert_eq!(other.rms, 0.0);
                }
            }
            meters.finish(480);
            meters.publish(&telemetry);
            let silent = telemetry.read().unwrap()[source];
            assert_eq!(silent.rms, 0.0);
            assert_eq!(silent.peak, 0.0);
            assert!(silent.momentary_lufs.is_none());
        }
    }

    #[test]
    fn null_ungueltig_und_abgeschaltet_erfinden_keinen_pegel() {
        let mut meters = SourceMeters::new(48_000);
        let telemetry = SourceTelemetry::default();
        meters.frame(GLOBAL, 0, 1.0, 1.0);
        meters.finish(480);
        meters.publish(&telemetry);
        assert!(telemetry.read().is_none());
        meters.enabled = true;
        meters.frame(SOURCE_COUNT, 0, 1.0, 1.0);
        meters.frame(GLOBAL, 0, f32::NAN, f32::INFINITY);
        meters.finish(0);
        meters.publish(&telemetry);
        assert_eq!(telemetry.read().unwrap()[GLOBAL].rms, 0.0);
    }
}
