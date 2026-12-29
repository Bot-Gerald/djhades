//! Ein kompakter Tempoindex mit genau einer Rundung am Zielframe.

use super::PlanningError;
use crate::projekt::{MusicalTime, TempoMap};

const SUBTICKS_PER_TICK: i128 = 1i128 << 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MusicalRange {
    pub start: MusicalTime,
    pub end: MusicalTime,
}

impl MusicalRange {
    pub fn new(start: MusicalTime, end: MusicalTime) -> Result<Self, PlanningError> {
        if !start.valid() || !end.valid() || start < MusicalTime::ZERO || end <= start {
            return Err(PlanningError::InvalidTime(
                "Musikalischer Bereich braucht einen aufsteigenden Anfang und ein Ende".into(),
            ));
        }
        Ok(Self { start, end })
    }
}

#[derive(Debug, Clone, PartialEq)]
struct TempoSegment {
    at: MusicalTime,
    seconds: f64,
    bpm: f64,
}

/// Beim Bau werden die kumulierten Sekunden einmal berechnet. Eine Abfrage
/// kostet danach eine binaere Suche in den Tempopunkten statt eines Laufs vom
/// Songanfang.
#[derive(Debug, Clone, PartialEq)]
pub struct TempoIndex {
    sample_rate: u32,
    segments: Vec<TempoSegment>,
}

impl TempoIndex {
    pub(crate) fn heap_bytes_fuer(map: &TempoMap) -> u64 {
        (map.0.len() * std::mem::size_of::<TempoSegment>()) as u64
    }

    pub(crate) fn heap_bytes(&self) -> u64 {
        (self.segments.capacity() * std::mem::size_of::<TempoSegment>()) as u64
    }

    pub fn new(map: &TempoMap, sample_rate: u32) -> Result<Self, PlanningError> {
        if sample_rate == 0 {
            return Err(PlanningError::InvalidSampleRate);
        }
        map.validate().map_err(PlanningError::InvalidProject)?;
        let mut seconds = 0.0;
        let mut segments = Vec::with_capacity(map.0.len());
        for (index, point) in map.0.iter().enumerate() {
            if index > 0 {
                let previous = &map.0[index - 1];
                seconds += (point.at.quarters() - previous.at.quarters()) * 60.0 / previous.bpm;
            }
            segments.push(TempoSegment {
                at: point.at,
                seconds,
                bpm: point.bpm,
            });
        }
        Ok(Self {
            sample_rate,
            segments,
        })
    }

    pub(super) fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn seconds_at(&self, time: MusicalTime) -> Result<f64, PlanningError> {
        if !time.valid() || time < MusicalTime::ZERO {
            return Err(PlanningError::InvalidTime(
                "Musikalische Zeit liegt vor dem Projekt oder ausserhalb des Bereichs".into(),
            ));
        }
        let index = self.segments.partition_point(|segment| segment.at <= time);
        let segment = &self.segments[index.saturating_sub(1)];
        Ok(segment.seconds + (time.quarters() - segment.at.quarters()) * 60.0 / segment.bpm)
    }

    /// Inverse derselben vorberechneten Uhr. Negative Kontextursprünge
    /// setzen das erste Tempo linear fort; tatsächliche Clippositionen
    /// werden von ihren Aufrufern weiterhin auf >= 0 geprüft.
    pub fn musical_at_seconds(&self, seconds: f64) -> Result<MusicalTime, PlanningError> {
        if !seconds.is_finite() {
            return Err(PlanningError::InvalidTime(
                "Sekunden sind nicht endlich".into(),
            ));
        }
        let index = self
            .segments
            .partition_point(|segment| segment.seconds <= seconds);
        let segment = &self.segments[index.saturating_sub(1)];
        MusicalTime::from_quarters(
            segment.at.quarters() + (seconds - segment.seconds) * segment.bpm / 60.0,
        )
        .map_err(PlanningError::InvalidTime)
    }

    /// Inverse derselben Geraeteuhr; ausschliesslich auf dem Steuerpfad.
    pub(crate) fn musical_at_frame(&self, frame: u64) -> Result<MusicalTime, PlanningError> {
        self.musical_at_seconds(frame as f64 / f64::from(self.sample_rate))
    }

    /// Rechnerischer Gruppenursprung; das hörbare Fenster bleibt nichtnegativ.
    pub(crate) fn sekunden_im_kontext(&self, time: MusicalTime) -> Result<f64, PlanningError> {
        if !time.valid() {
            return Err(PlanningError::InvalidTime(
                "Ungültiger musikalischer Kontext".into(),
            ));
        }
        if time < MusicalTime::ZERO {
            Ok(time.quarters() * 60.0 / self.segments[0].bpm)
        } else {
            self.seconds_at(time)
        }
    }

    /// Beschnittener Gruppeninhalt kann vor null anfangen. Der erste Tempoabschnitt setzt sich dort fort.
    pub(crate) fn frame_im_kontext(&self, time: MusicalTime) -> Result<i64, PlanningError> {
        if !time.valid() {
            return Err(PlanningError::InvalidTime(
                "Ungültiger musikalischer Kontext".into(),
            ));
        }
        let seconds = self.sekunden_im_kontext(time)?;
        let frames = seconds * f64::from(self.sample_rate);
        if !frames.is_finite() || frames < i64::MIN as f64 || frames >= i64::MAX as f64 {
            return Err(PlanningError::FrameOverflow);
        }
        Ok(frames.round() as i64)
    }

    pub fn frame_at(&self, time: MusicalTime) -> Result<u64, PlanningError> {
        let frames = self.seconds_at(time)? * f64::from(self.sample_rate);
        if !frames.is_finite() || frames < 0.0 || frames > u64::MAX as f64 {
            return Err(PlanningError::FrameOverflow);
        }
        Ok(frames.round() as u64)
    }

    pub(super) fn frame_range(&self, range: MusicalRange) -> Result<FrameRange, PlanningError> {
        let start = self.frame_at(range.start)?;
        let end = self.frame_at(range.end)?;
        if end <= start {
            return Err(PlanningError::InvalidLoop(
                "Die Loop ist bei dieser Abtastrate kuerzer als ein Frame".into(),
            ));
        }
        Ok(FrameRange { start, end })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FrameRange {
    pub start: u64,
    pub end: u64,
}

pub(crate) fn units(time: MusicalTime) -> i128 {
    i128::from(time.tick) * SUBTICKS_PER_TICK + i128::from(time.sub_tick)
}

pub(crate) fn from_units(value: i128) -> Result<MusicalTime, PlanningError> {
    let tick = value.div_euclid(SUBTICKS_PER_TICK);
    let sub_tick = value.rem_euclid(SUBTICKS_PER_TICK);
    let tick = i64::try_from(tick).map_err(|_| PlanningError::FrameOverflow)?;
    let time = MusicalTime {
        tick,
        sub_tick: sub_tick as u32,
    };
    if !time.valid() {
        return Err(PlanningError::InvalidTime(
            "Musikalische Zeit liegt ausserhalb des Bereichs".into(),
        ));
    }
    Ok(time)
}

pub(crate) fn add(a: MusicalTime, b: MusicalTime) -> Result<MusicalTime, PlanningError> {
    from_units(
        units(a)
            .checked_add(units(b))
            .ok_or(PlanningError::FrameOverflow)?,
    )
}

pub(crate) fn sub(a: MusicalTime, b: MusicalTime) -> Result<MusicalTime, PlanningError> {
    from_units(
        units(a)
            .checked_sub(units(b))
            .ok_or(PlanningError::FrameOverflow)?,
    )
}

pub(super) fn min_time(a: MusicalTime, b: MusicalTime) -> MusicalTime {
    if a <= b { a } else { b }
}

#[cfg(test)]
mod position_tests {
    use super::*;
    use crate::projekt::zeit::TempoPoint;

    #[test]
    fn seq_position_frame_inverse_folgt_tempowechseln_und_abtastrate() {
        let map = TempoMap(vec![
            TempoPoint {
                at: MusicalTime::ZERO,
                bpm: 120.0,
            },
            TempoPoint {
                at: MusicalTime::ticks(960),
                bpm: 60.0,
            },
        ]);
        for rate in [44_100, 48_000, 96_000] {
            let index = TempoIndex::new(&map, rate).unwrap();
            assert_eq!(
                index.musical_at_frame(u64::from(rate) / 2).unwrap(),
                MusicalTime::ticks(960)
            );
            assert_eq!(
                index.musical_at_frame(u64::from(rate) * 3 / 2).unwrap(),
                MusicalTime::ticks(1920)
            );
        }
    }
}
