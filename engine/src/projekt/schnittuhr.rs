//! Eine TempoIndex-Uhr für Schnittprojektion, Drahtadapter und Status.
//! Der existierende samplebasierte DSP erhält äquivalente Referenztakte;
//! musikalische Modellpositionen und Originalsekunden bleiben getrennt.
use super::planung::TempoIndex;
use super::{MusicalTime, TempoMap};
use crate::schnitt_warp::{WarpAbbildung, WarpKontext};

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SchnittUhr {
    tempo: f64,
    index: TempoIndex,
    variabel: bool,
}
impl SchnittUhr {
    pub fn neu(tempo: f64, karte: Option<&TempoMap>) -> Result<Self, String> {
        if !tempo.is_finite() || !(1.0..=1000.0).contains(&tempo) {
            return Err("Schnittuhr braucht 1 bis 1000 BPM".into());
        }
        let konstant = TempoMap::constant(tempo);
        let karte = karte.unwrap_or(&konstant);
        if karte.0.len() > 65_536 {
            return Err("Die Schnittuhr unterstützt höchstens 65536 Tempoereignisse".into());
        }
        let index = TempoIndex::new(karte, 48_000).map_err(|e| e.to_string())?;
        if (karte.0[0].bpm - tempo).abs() > 1e-10 {
            return Err("Schnittreferenztempo widerspricht dem ersten Tempoereignis".into());
        }
        Ok(Self {
            tempo,
            index,
            variabel: karte.0.len() > 1,
        })
    }
    pub fn tempo(&self) -> f64 {
        self.tempo
    }
    pub fn ist_variabel(&self) -> bool {
        self.variabel
    }
    pub fn sekunden(&self, takt: f64) -> Result<f64, String> {
        if !takt.is_finite() {
            return Err("Taktposition ist nicht endlich".into());
        }
        if !self.variabel || takt < 0.0 {
            return Ok(takt * 240.0 / self.tempo);
        }
        self.index
            .seconds_at(MusicalTime::from_quarters(takt * 4.0)?)
            .map_err(|e| e.to_string())
    }
    pub fn takt_an_sekunden(&self, seconds: f64) -> Result<f64, String> {
        if !seconds.is_finite() {
            return Err("Sekunden sind nicht endlich".into());
        }
        if !self.variabel {
            return Ok(seconds * self.tempo / 240.0);
        }
        self.index
            .musical_at_seconds(seconds)
            .map(|time| time.quarters() / 4.0)
            .map_err(|e| e.to_string())
    }
    pub fn referenztakt(&self, takt: f64) -> Result<f64, String> {
        if !self.variabel {
            return if takt.is_finite() {
                Ok(takt)
            } else {
                Err("Taktposition ist nicht endlich".into())
            };
        }
        self.sekunden(takt).map(|s| s * self.tempo / 240.0)
    }
    pub fn spanne(&self, start: f64, laenge: f64) -> Result<f64, String> {
        if !start.is_finite() || !laenge.is_finite() || laenge < 0.0 {
            return Err("Schnittspanne ist ungültig".into());
        }
        if !self.variabel {
            return Ok(laenge * 240.0 / self.tempo);
        }
        Ok(self.sekunden(start + laenge)? - self.sekunden(start)?)
    }
    pub fn referenzspanne(&self, start: f64, laenge: f64) -> Result<f64, String> {
        if !self.variabel {
            return if laenge.is_finite() && laenge >= 0.0 {
                Ok(laenge)
            } else {
                Err("Schnittlänge ist ungültig".into())
            };
        }
        self.spanne(start, laenge).map(|s| s * self.tempo / 240.0)
    }
    pub fn lokaler_warp(
        &self,
        context: &WarpKontext,
        clip_start: f64,
        source_start: f64,
        ratio: f64,
    ) -> Result<WarpAbbildung, String> {
        if !self.variabel {
            let map = WarpAbbildung::neu(context, self.tempo, ratio)?;
            if let Some(phase) = context.phase_takt {
                let expected = context.punkte[0].quelle_s
                    * crate::schnitt_warp::dehnung_sauber(ratio)
                    + phase * 240.0 / self.tempo;
                if (map.ausgabezeit(source_start) - expected).abs() > 1e-8 {
                    return Err("Warpkontextphase widerspricht dem Originalquellanfang".into());
                }
            }
            return Ok(map);
        }
        let origin =
            context.uhrursprung_takt(clip_start, source_start, |takt| self.sekunden(takt))?;
        let t0 = self.sekunden(origin)?;
        let map = WarpAbbildung::neu_mit_zeiten(context, ratio, |takt| {
            Ok(self.sekunden(origin + takt)? - t0)
        })?;
        if context.phase_takt.is_some() {
            let expected = context.punkte[0].quelle_s * crate::schnitt_warp::dehnung_sauber(ratio)
                + self.sekunden(clip_start)?
                - t0;
            if (map.ausgabezeit(source_start) - expected).abs() > 1e-8 {
                return Err("Warpkontextphase widerspricht dem Originalquellanfang".into());
            }
        }
        Ok(map)
    }
    /// Lokale Quellposition vom festen Kontextanker und seiner musikalischen Phase.
    /// Ein bereits interpolierter Quellanfang darf die exakte Phase nicht erneut verschieben.
    pub fn warp_quellzeit(
        &self,
        context: &WarpKontext,
        map: &WarpAbbildung,
        clip_start: f64,
        source_start: f64,
        lokale_takte: f64,
    ) -> Result<f64, String> {
        let output = if let Some(phase) = context.phase_takt {
            let erster = context.punkte.first().ok_or("Warpkontext fehlt")?;
            let origin = clip_start - phase;
            map.ausgabezeit(erster.quelle_s)
                + (self.sekunden(clip_start + lokale_takte)? - self.sekunden(origin)?)
        } else {
            map.ausgabezeit(source_start) + self.spanne(clip_start, lokale_takte)?
        };
        Ok(map.quellzeit(output))
    }

    pub fn explizite_phase(
        &self,
        context: &WarpKontext,
        clip_start: f64,
        source_start: f64,
    ) -> Result<f64, String> {
        if let Some(phase) = context.phase_takt {
            context.pruefe_struktur()?;
            return Ok(phase);
        }
        let origin =
            context.uhrursprung_takt(clip_start, source_start, |takt| self.sekunden(takt))?;
        Ok(clip_start - origin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::zeit::TempoPoint;
    #[test]
    fn schnittuhr_und_zeigen_denselben_frame_auch_mit_subticks() {
        let mut karte = TempoMap::constant(120.0);
        karte.0.push(TempoPoint {
            at: MusicalTime {
                tick: 6 * 960,
                sub_tick: 123,
            },
            bpm: 110.0,
        });
        let uhr = SchnittUhr::neu(120.0, Some(&karte)).unwrap();
        let index = TempoIndex::new(&karte, 96_000).unwrap();
        for tick in [0, 1, 5759, 5760, 5761, 10_000, 1_000_000] {
            let time = MusicalTime {
                tick,
                sub_tick: 987,
            };
            let takt = time.quarters() / 4.0;
            let seconds = uhr.sekunden(takt).unwrap();
            assert_eq!(
                (seconds * 96_000.0).round() as u64,
                index.frame_at(time).unwrap()
            );
            assert!((uhr.takt_an_sekunden(seconds).unwrap() - takt).abs() < 1e-10);
        }
        assert_eq!(uhr.sekunden(-0.75).unwrap(), -1.5);
        assert_eq!(uhr.takt_an_sekunden(-1.5).unwrap(), -0.75);
        assert!(SchnittUhr::neu(121.0, Some(&karte)).is_err());
    }
    #[test]
    fn alte_skalare_auftraege_bleiben_bitgleich() {
        let uhr = SchnittUhr::neu(123.0, None).unwrap();
        for bar in [0.0, 0.333_333_333, 0.75, 1.0, 999.123] {
            assert_eq!(uhr.referenztakt(bar).unwrap().to_bits(), bar.to_bits());
            assert_eq!(
                uhr.referenzspanne(0.333, bar).unwrap().to_bits(),
                bar.to_bits()
            );
        }
    }
}
