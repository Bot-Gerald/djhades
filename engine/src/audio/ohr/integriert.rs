//! Begrenzte Start-/Stopp-Messung auf dem Ohr-Faden, niemals im Callback.
use crate::analyze::lautheit::Lautheitsmesser;

/// Keine unbegrenzte Datenhaltung: maximal eine Stunde je Messung.
pub const MAX_MEASUREMENT_SECONDS: u64 = 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeasurementAction {
    Start,
    Stop,
    Reset,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct IntegratedReading {
    pub applied_request: u64,
    pub running: bool,
    pub start_frame: Option<u64>,
    pub end_frame: Option<u64>,
    pub measured_frames: u64,
    pub dropped_frames: u64,
    pub lufs: Option<f64>,
    pub blocks: usize,
    pub counted_blocks: usize,
    /// bereit, laeuft, angehalten, luecke oder zeitgrenze.
    pub reason: &'static str,
}

#[derive(Debug)]
pub(super) struct IntegratedMeasurement {
    meter: Option<Lautheitsmesser>,
    rate: u32,
    reading: IntegratedReading,
}

impl IntegratedMeasurement {
    pub(super) fn new(rate: u32) -> Self {
        Self {
            meter: None,
            rate: rate.max(1),
            reading: IntegratedReading {
                reason: "bereit",
                ..IntegratedReading::default()
            },
        }
    }
    pub(super) fn apply(&mut self, request: u64, action: MeasurementAction, frame: u64) {
        match action {
            MeasurementAction::Start => {
                self.meter = Some(Lautheitsmesser::neu(self.rate, frame));
                self.reading = IntegratedReading {
                    applied_request: request,
                    running: true,
                    start_frame: Some(frame),
                    end_frame: Some(frame),
                    reason: "laeuft",
                    ..IntegratedReading::default()
                };
            }
            MeasurementAction::Stop => {
                self.update();
                self.reading.running = false;
                if self.reading.reason == "laeuft" {
                    self.reading.reason = "angehalten";
                }
                self.reading.applied_request = request;
            }
            MeasurementAction::Reset => {
                self.meter = None;
                self.reading = IntegratedReading {
                    applied_request: request,
                    reason: "bereit",
                    ..IntegratedReading::default()
                };
            }
        }
    }
    pub(super) fn frame(&mut self, left: f32, right: f32) {
        if !self.reading.running {
            return;
        }
        if let Some(meter) = self.meter.as_mut() {
            meter.schritt(left, right);
            self.reading.measured_frames += 1;
            self.reading.end_frame = self
                .reading
                .start_frame
                .map(|s| s + self.reading.measured_frames);
        }
        if self.reading.measured_frames >= MAX_MEASUREMENT_SECONDS * u64::from(self.rate) {
            self.update();
            self.reading.running = false;
            self.reading.reason = "zeitgrenze";
        } else if self
            .reading
            .measured_frames
            .is_multiple_of(u64::from(self.rate))
        {
            self.update();
        }
    }
    fn update(&mut self) {
        if self.reading.dropped_frames > 0 {
            return;
        }
        if let Some(meter) = &self.meter
            && let Ok(result) = meter.fertig_mit_abbruch(&mut || false)
        {
            self.reading.lufs = result.integriert_lufs;
            self.reading.blocks = result.bloecke;
            self.reading.counted_blocks = result.bloecke_gezaehlt;
        }
    }
    pub(super) fn gap(&mut self, frames: u64) {
        if !self.reading.running || frames == 0 {
            return;
        }
        self.reading.dropped_frames = self.reading.dropped_frames.saturating_add(frames);
        self.reading.end_frame = self.reading.end_frame.map(|f| f.saturating_add(frames));
        self.reading.lufs = None;
        self.reading.running = false;
        self.reading.reason = "luecke";
        self.meter = None;
    }
    pub(super) fn reading(&self) -> IntegratedReading {
        self.reading.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn integriertes_ohr_ist_der_vorhandene_offline_kern_und_stop_reset_sind_explizit() {
        let rate = 8000;
        let mut live = IntegratedMeasurement::new(rate);
        live.apply(1, MeasurementAction::Start, 1234);
        let mut reference = Lautheitsmesser::neu(rate, 1234);
        for i in 0..rate * 3 {
            let x =
                (std::f64::consts::TAU * 997.0 * f64::from(i) / f64::from(rate)).sin() as f32 * 0.1;
            live.frame(x, x);
            reference.schritt(x, x);
        }
        live.apply(2, MeasurementAction::Stop, 0);
        let expected = reference.fertig_mit_abbruch(&mut || false).unwrap();
        assert_eq!(live.reading.lufs, expected.integriert_lufs);
        assert_eq!(live.reading.start_frame, Some(1234));
        assert_eq!(live.reading.end_frame, Some(1234 + u64::from(rate) * 3));
        assert!(!live.reading.running);
        let stopped = live.reading();
        live.frame(0.9, 0.9);
        assert_eq!(stopped, live.reading());
        live.apply(3, MeasurementAction::Reset, 0);
        assert_eq!(live.reading.lufs, None);
        assert_eq!(live.reading.start_frame, None);
    }
    #[test]
    fn ringluecke_ungueltig_statt_einer_erfundenen_lautheit_ueber_fehlende_frames() {
        let mut m = IntegratedMeasurement::new(8000);
        m.apply(1, MeasurementAction::Start, 0);
        for _ in 0..8000 {
            m.frame(0.2, -0.2);
        }
        m.gap(64);
        assert_eq!(m.reading.reason, "luecke");
        assert_eq!(m.reading.lufs, None);
        assert_eq!(m.reading.dropped_frames, 64);
        assert!(!m.reading.running);
        m.apply(2, MeasurementAction::Start, 9000);
        assert_eq!(m.reading.dropped_frames, 0);
        assert!(m.reading.running);
    }
}
