//! Die musikalische Zeit eines Frames.
//!
//! Die Ereignisleitung bestätigt je Block, an welchem Tick er beginnt ([`EreignisStand::position`]), in demselben
//! Geräteframe, den auch die Marke des Abgriffs trägt. Zwei solche Stellen hintereinander geben die Steigung; damit steht
//! jeder Frame auf seinem Tick, unabhängig davon, wann der Faden drankam und wann das Bild den Bildschirm erreicht.
//!
//! Analyse-Pfad, nur gelesen.

use std::sync::Arc;

use super::super::ereignisleitung::EreignisStand;
use crate::deck::MAX_KANAELE;
use crate::projekt::zeit::PPQ;

/// Tempi, die als solche gelten. Alles andere ist ein Sprung der Stelle, kein Lauf.
const BPM: std::ops::RangeInclusive<f64> = 20.0..=999.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zeit {
    /// Der Tick auf der Planachse seiner Zeitlinie. Läuft ein Muster in Schleife, beginnt er mit jedem Umlauf neu.
    pub tick: f64,
    pub ticks_je_s: f64,
}

/// Eine Zeitlinie.
#[derive(Debug, Clone, Copy, Default)]
struct Linie {
    /// In diesem Durchgang schon nachgesehen.
    gelesen: bool,
    laeuft: bool,
    epoche: u32,
    umlauf: u64,
    frame: u64,
    tick: f64,
    /// 0 heißt: noch unbekannt.
    ticks_je_frame: f64,
}

/// Alle Zeitlinien, je Durchgang des Fadens höchstens einmal gelesen.
#[derive(Debug)]
pub struct Uhrwerk {
    stand: Option<Arc<EreignisStand>>,
    rate: f64,
    linien: [Linie; MAX_KANAELE + 1],
}

impl Uhrwerk {
    pub fn neu(stand: Option<Arc<EreignisStand>>, rate: u32) -> Self {
        Self {
            stand,
            rate: f64::from(rate.max(1)),
            linien: [Linie::default(); MAX_KANAELE + 1],
        }
    }

    /// Ein neuer Durchgang: Jede Linie wird beim nächsten Fragen neu gelesen.
    pub fn beginne(&mut self) {
        for linie in &mut self.linien {
            linie.gelesen = false;
        }
    }

    /// Die Zeit des Geräteframes `frame` auf der Zeitlinie `index`.
    pub fn zeit(&mut self, index: usize, frame: u64) -> Option<Zeit> {
        let stand = self.stand.as_ref()?;
        let linie = self.linien.get_mut(index)?;
        if !linie.gelesen {
            linie.gelesen = true;
            // Ein Leserennen mit dem Callback ist nach einem weiteren Blick vorbei; ein Halt bleibt einer.
            let stelle = (0..3).find_map(|_| stand.position(index));
            linie.nimm(
                stelle.map(|p| Stelle {
                    epoche: p.zeitlinien_epoche,
                    umlauf: p.umlauf,
                    frame: p.geraeteframe,
                    tick: p.position.tick as f64
                        + f64::from(p.position.sub_tick) / (1u64 << 32) as f64,
                }),
                self.rate,
            );
        }
        (linie.laeuft && linie.ticks_je_frame > 0.0).then_some(Zeit {
            tick: linie.tick + (frame as f64 - linie.frame as f64) * linie.ticks_je_frame,
            ticks_je_s: linie.ticks_je_frame * self.rate,
        })
    }
}

/// Eine bestätigte Stelle.
#[derive(Debug, Clone, Copy)]
struct Stelle {
    epoche: u32,
    umlauf: u64,
    frame: u64,
    tick: f64,
}

impl Linie {
    fn nimm(&mut self, stelle: Option<Stelle>, rate: f64) {
        let Some(neu) = stelle else {
            self.laeuft = false;
            self.ticks_je_frame = 0.0;
            return;
        };
        // Über einen Umlauf oder einen Neustart hinweg gäbe die Steigung Unsinn; bis zur nächsten Stelle gilt die alte.
        if self.laeuft
            && self.epoche == neu.epoche
            && self.umlauf == neu.umlauf
            && neu.frame > self.frame
        {
            let steigung = (neu.tick - self.tick) / (neu.frame - self.frame) as f64;
            if BPM.contains(&(steigung * rate * 60.0 / f64::from(PPQ))) {
                self.ticks_je_frame = steigung;
            }
        }
        *self = Self {
            gelesen: true,
            laeuft: true,
            epoche: neu.epoche,
            umlauf: neu.umlauf,
            frame: neu.frame,
            tick: neu.tick,
            ticks_je_frame: self.ticks_je_frame,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 48_000.0;

    fn stelle(epoche: u32, umlauf: u64, frame: u64, tick: f64) -> Option<Stelle> {
        Some(Stelle {
            epoche,
            umlauf,
            frame,
            tick,
        })
    }

    /// 150 BPM sind 2400 Ticks je Sekunde, also 0,05 je Frame. Ein Umlauf und ein Neustart behalten das Tempo, ein Halt
    /// vergisst es, und ein Sprung ist kein Tempo.
    #[test]
    fn zwei_stellen_geben_das_tempo_und_ein_umlauf_stoert_es_nicht() {
        let mut linie = Linie::default();
        linie.nimm(stelle(1, 0, 1_000, 0.0), RATE);
        assert!(linie.laeuft);
        assert_eq!(linie.ticks_je_frame, 0.0, "eine Stelle ist kein Tempo");
        linie.nimm(stelle(1, 0, 1_480, 24.0), RATE);
        assert!((linie.ticks_je_frame - 0.05).abs() < 1e-12);
        linie.nimm(stelle(1, 1, 1_960, 0.0), RATE);
        assert!((linie.ticks_je_frame - 0.05).abs() < 1e-12, "Umlauf");
        linie.nimm(stelle(2, 0, 2_440, 960.0), RATE);
        assert!((linie.ticks_je_frame - 0.05).abs() < 1e-12, "Neustart");
        linie.nimm(stelle(2, 0, 2_920, 9_600.0), RATE);
        assert!((linie.ticks_je_frame - 0.05).abs() < 1e-12, "Sprung");
        linie.nimm(None, RATE);
        assert!(!linie.laeuft);
        assert_eq!(linie.ticks_je_frame, 0.0, "nach dem Halt gilt nichts mehr");
    }

    #[test]
    fn ohne_ereignisleitung_gibt_es_keine_zeit() {
        assert_eq!(Uhrwerk::neu(None, 48_000).zeit(16, 480), None);
    }
}
