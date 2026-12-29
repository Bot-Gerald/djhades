//! Musical positions and source seconds have different types, so neither can
//! be mistaken for the other. Conversion rounds once at the destination;
//! scheduling never accumulates rounded step lengths.
//!
//! Zwei Fassungen derselben Umrechnung wären eine zweite Wahrheit darüber, wo ein
//! Ton beginnt.

use serde::{Deserialize, Serialize};

pub const PPQ: u32 = 960;
const SUBTICKS: f64 = 4_294_967_296.0;
const MAX_EXACT_TICK: i64 = 9_007_199_254_740_991;

/// 960 ticks per quarter note plus a fractional tick for unquantized edits.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MusicalTime {
    pub tick: i64,
    #[serde(default)]
    pub sub_tick: u32,
}

impl MusicalTime {
    pub const ZERO: Self = Self {
        tick: 0,
        sub_tick: 0,
    };

    pub const fn ticks(tick: i64) -> Self {
        Self { tick, sub_tick: 0 }
    }

    pub fn from_quarters(quarters: f64) -> Result<Self, String> {
        let ticks = quarters * f64::from(PPQ);
        if !ticks.is_finite() || ticks.abs() >= MAX_EXACT_TICK as f64 {
            return Err("Musikalische Position liegt ausserhalb des Zahlenbereichs".into());
        }
        let mut tick = ticks.floor() as i64;
        let fraction = ((ticks - tick as f64) * SUBTICKS).round() as u64;
        let sub_tick = if fraction == (1u64 << 32) {
            tick += 1;
            0
        } else {
            fraction as u32
        };
        Ok(Self { tick, sub_tick })
    }

    pub fn quarters(self) -> f64 {
        (self.tick as f64 + f64::from(self.sub_tick) / SUBTICKS) / f64::from(PPQ)
    }

    pub fn valid(self) -> bool {
        self.tick.unsigned_abs() <= MAX_EXACT_TICK as u64
    }
}

/// Seconds in the original source, independent of project tempo/device rate.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SourceTime(pub f64);

impl SourceTime {
    pub fn valid(self) -> bool {
        self.0.is_finite() && self.0 >= 0.0
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TempoPoint {
    pub at: MusicalTime,
    pub bpm: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TempoMap(pub Vec<TempoPoint>);

impl TempoMap {
    pub fn constant(bpm: f64) -> Self {
        Self(vec![TempoPoint {
            at: MusicalTime::ZERO,
            bpm,
        }])
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.0.first().map(|p| p.at) != Some(MusicalTime::ZERO) {
            return Err("Die Tempokarte beginnt bei Tick 0".into());
        }
        let mut previous = None;
        for p in &self.0 {
            if !p.at.valid()
                || p.at < MusicalTime::ZERO
                || !p.bpm.is_finite()
                || !(1.0..=1_000.0).contains(&p.bpm)
                || previous.is_some_and(|t| t >= p.at)
            {
                return Err(
                    "Tempopunkte brauchen aufsteigende Positionen und 1 bis 1000 BPM".into(),
                );
            }
            previous = Some(p.at);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_time_preserves_free_positions() {
        let time = MusicalTime::from_quarters(12.345_678_901).unwrap();
        assert!((time.quarters() - 12.345_678_901).abs() < 1e-12);
        assert_eq!(
            serde_json::from_str::<MusicalTime>(&serde_json::to_string(&time).unwrap()).unwrap(),
            time
        );
    }
}
