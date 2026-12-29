//! Automation als reine Rechnung.
//!
//! Hier steht kein Zustand des Callbacks und keine Datei. Die Datei trägt
//! [`AutomationLane`] mit Modus und Punkten.
//!
//! 1. *Welcher Wert gilt zu dieser Zeit?* — [`wert_zur_zeit`], mit drei
//!    benannten Kurven zwischen zwei Punkten.
//! 2. *Was macht eine Liveänderung mit der Spur?* — [`Aufzeichner`], mit
//!    den drei Aufzeichnungsarten aus [`AutomationMode`] und einer
//!    sichtbaren [`Zustaendigkeit`], die sagt, wer gerade bestimmt.

use super::{
    AutomationLane, AutomationMode, AutomationPoint, AutomationRhythmusForm, MusicalTime, ObjectId,
};
use std::collections::BTreeMap;

const RHYTHMUS_INTERVALLE: f64 = 32.0;
const RHYTHMUS_ZYKLEN_MAX: f64 = 2048.0;
const RHYTHMUS_PUNKTE_MAX: usize = 65_536;

/// Erzeugt die temporären Planstützpunkte einer Lane im tatsächlichen Quell-
/// und Ausgabefenster. Die Phase bleibt an der Quellzeit verankert.
pub(crate) fn instanzpunkte(
    lane: &AutomationLane,
    quellanfang: MusicalTime,
    quellenlaenge: MusicalTime,
    ausgabeanfang: MusicalTime,
    sichtanfang: MusicalTime,
    sichtende: MusicalTime,
    punkt_limit: usize,
) -> Result<Vec<super::planung::ArrangementPunkt>, String> {
    let mappe = |at: MusicalTime| {
        MusicalTime::from_quarters(
            ausgabeanfang.quarters() + at.quarters() - quellanfang.quarters(),
        )
        .map_err(|fehler| fehler.to_string())
    };
    let Some(rhythmus) = &lane.rhythmus else {
        return lane
            .points
            .iter()
            .map(|punkt| {
                Ok(super::planung::ArrangementPunkt {
                    at: mappe(punkt.at)?,
                    wert: punkt.value,
                    kurve: Kurve::aus(&punkt.curve),
                })
            })
            .collect();
    };
    if rhythmus.tiefe == 0.0 {
        return lane
            .points
            .iter()
            .map(|punkt| {
                Ok(super::planung::ArrangementPunkt {
                    at: mappe(punkt.at)?,
                    wert: punkt.value,
                    kurve: Kurve::aus(&punkt.curve),
                })
            })
            .collect();
    }
    if lane.points.is_empty() {
        return Err(format!(
            "Rhythmusautomation {} hat keine Basisbahn",
            lane.id.0
        ));
    }
    let bereich = match (lane.effect_id.is_some(), lane.parameter.as_str()) {
        (true, parameter) => super::effekt_parameter::klangparameter_bereich(parameter)
            .ok_or_else(|| {
                format!(
                    "Rhythmusautomation {} hat keinen festen Parameterbereich",
                    lane.id.0
                )
            })?,
        (false, "spurPegel") => (0.0, 1.0),
        (false, "filter") => (-1.0, 1.0),
        _ => {
            return Err(format!(
                "Rhythmusautomation {} hat keinen festen Parameterbereich",
                lane.id.0
            ));
        }
    };
    let period = rhythmus.periode.quarters();
    let source_visible_start =
        quellanfang.quarters() + sichtanfang.quarters() - ausgabeanfang.quarters();
    let source_visible_end =
        quellanfang.quarters() + sichtende.quarters() - ausgabeanfang.quarters();
    let source_window_end = quellanfang.quarters() + quellenlaenge.quarters();
    let start = source_visible_start.max(quellanfang.quarters());
    let end = source_visible_end.min(source_window_end);
    if !period.is_finite() || period <= 0.0 || !start.is_finite() || !end.is_finite() || end < start
    {
        return Err(format!(
            "Rhythmusautomation {} hat ein ungueltiges Fenster",
            lane.id.0
        ));
    }
    let cycles = ((end - start) / period).ceil();
    if cycles > RHYTHMUS_ZYKLEN_MAX {
        return Err(format!(
            "Rhythmusautomation {} ueberschreitet {RHYTHMUS_ZYKLEN_MAX} Zyklen je Instanz",
            lane.id.0
        ));
    }
    let step = period / RHYTHMUS_INTERVALLE;
    let origin = -rhythmus.phase * period;
    let first = ((start - origin) / step).ceil();
    let last = ((end - origin) / step).floor();
    if !first.is_finite() || !last.is_finite() || first < i64::MIN as f64 || last > i64::MAX as f64
    {
        return Err(format!(
            "Rhythmusautomation {} liegt ausserhalb des Planbereichs",
            lane.id.0
        ));
    }
    let grid_count = if last >= first {
        (last - first + 1.0) as usize
    } else {
        0
    };
    let on_grid = |q: f64| {
        let steps = (q - origin) / step;
        (steps - steps.round()).abs() < 1e-9
    };
    let mut pre_count = 0usize;
    let epsilon = step / 1024.0;
    if matches!(
        rhythmus.form,
        AutomationRhythmusForm::Saege | AutomationRhythmusForm::Rechteck
    ) {
        let first_cycle = ((start + epsilon - origin) / period).ceil();
        let last_cycle = ((end - origin) / period).floor();
        if last_cycle >= first_cycle {
            pre_count = (last_cycle - first_cycle + 1.0) as usize;
        }
        if rhythmus.form == AutomationRhythmusForm::Rechteck {
            let halb = period * 0.5;
            let first_half = ((start + epsilon - origin - halb) / period).ceil();
            let last_half = ((end - origin - halb) / period).floor();
            if last_half >= first_half {
                pre_count = pre_count.saturating_add((last_half - first_half + 1.0) as usize);
            }
        }
    }
    let extra_enden = usize::from(!on_grid(start)) + usize::from(!on_grid(end));
    let basis_punkte = lane
        .points
        .iter()
        .filter(|punkt| {
            let at = punkt.at.quarters();
            at > start && at < end && !on_grid(at)
        })
        .count();
    let punktzahl = grid_count
        .checked_add(extra_enden)
        .and_then(|count| count.checked_add(pre_count))
        .and_then(|count| count.checked_add(basis_punkte))
        .ok_or_else(|| format!("Rhythmusautomation {} zaehlt ueber", lane.id.0))?;
    if punktzahl > RHYTHMUS_PUNKTE_MAX || punktzahl > punkt_limit {
        return Err(format!(
            "Rhythmusautomation {} ueberschreitet das Stuetzpunktlimit je Instanz/Plan",
            lane.id.0,
        ));
    }

    let amplitude = (bereich.1 - bereich.0) * 0.5 * rhythmus.tiefe;
    let wave = |source_quarters: f64| {
        let x = (source_quarters / period + rhythmus.phase).rem_euclid(1.0);
        match rhythmus.form {
            AutomationRhythmusForm::Sinus => (std::f64::consts::TAU * x).sin(),
            AutomationRhythmusForm::Dreieck => 1.0 - 4.0 * (x - 0.5).abs(),
            AutomationRhythmusForm::Saege => 2.0 * x - 1.0,
            AutomationRhythmusForm::Rechteck => {
                if x < 0.5 {
                    -1.0
                } else {
                    1.0
                }
            }
        }
    };
    let wert = |source_quarters: f64| -> Result<f64, String> {
        let at =
            MusicalTime::from_quarters(source_quarters).map_err(|fehler| fehler.to_string())?;
        let basis = wert_zur_zeit(&lane.points, at).unwrap_or(lane.points[0].value);
        Ok((basis + amplitude * wave(source_quarters)).clamp(bereich.0, bereich.1))
    };
    let mut punkte = BTreeMap::new();
    let mut index = first as i64;
    while (index as f64) <= last {
        let source = origin + index as f64 * step;
        let source_at = MusicalTime::from_quarters(source).map_err(|fehler| fehler.to_string())?;
        let output_at = mappe(source_at)?;
        punkte.insert(
            output_at,
            super::planung::ArrangementPunkt {
                at: output_at,
                wert: wert(source)?,
                kurve: Kurve::Linear,
            },
        );
        index = index
            .checked_add(1)
            .ok_or_else(|| format!("Rhythmusautomation {} zaehlt ueber", lane.id.0))?;
    }
    for source in [start, end] {
        let source_at = MusicalTime::from_quarters(source).map_err(|fehler| fehler.to_string())?;
        let output_at = mappe(source_at)?;
        punkte.insert(
            output_at,
            super::planung::ArrangementPunkt {
                at: output_at,
                wert: wert(source)?,
                kurve: Kurve::Linear,
            },
        );
    }
    for basispunkt in &lane.points {
        let source = basispunkt.at.quarters();
        if source > start && source < end && !on_grid(source) {
            let output_at = mappe(basispunkt.at)?;
            punkte.insert(
                output_at,
                super::planung::ArrangementPunkt {
                    at: output_at,
                    wert: wert(source)?,
                    kurve: Kurve::Linear,
                },
            );
        }
    }
    if pre_count > 0 {
        let sprungzahl = if rhythmus.form == AutomationRhythmusForm::Saege {
            1
        } else {
            2
        };
        for sprung in 0..sprungzahl {
            let offset = if sprung == 0 { 0.0 } else { period * 0.5 };
            let first_jump = ((start + epsilon - origin - offset) / period).ceil();
            let last_jump = ((end - origin - offset) / period).floor();
            if last_jump < first_jump {
                continue;
            }
            let mut n = first_jump as i64;
            while (n as f64) <= last_jump {
                let jump = origin + offset + n as f64 * period;
                let before = jump - epsilon;
                let at = mappe(
                    MusicalTime::from_quarters(before).map_err(|fehler| fehler.to_string())?,
                )?;
                let left_phase = (jump / period + rhythmus.phase - 1e-12).rem_euclid(1.0);
                let left_wave = match rhythmus.form {
                    AutomationRhythmusForm::Rechteck => {
                        if left_phase < 0.5 {
                            -1.0
                        } else {
                            1.0
                        }
                    }
                    _ => 2.0 * left_phase - 1.0,
                };
                let base_at =
                    MusicalTime::from_quarters(before).map_err(|fehler| fehler.to_string())?;
                let basis = wert_zur_zeit(&lane.points, base_at).unwrap_or(lane.points[0].value);
                punkte.insert(
                    at,
                    super::planung::ArrangementPunkt {
                        at,
                        wert: (basis + amplitude * left_wave).clamp(bereich.0, bereich.1),
                        kurve: Kurve::Gehalten,
                    },
                );
                n = n
                    .checked_add(1)
                    .ok_or_else(|| format!("Rhythmusautomation {} zaehlt ueber", lane.id.0))?;
            }
        }
    }
    if punkte.len() > RHYTHMUS_PUNKTE_MAX || punkte.len() > punkt_limit {
        return Err(format!(
            "Rhythmusautomation {} ueberschreitet {RHYTHMUS_PUNKTE_MAX} Stuetzpunkte je Instanz",
            lane.id.0
        ));
    }
    Ok(punkte.into_values().collect())
}

/// Die Kurve gehört dem linken Punkt. Sie beschreibt das Stück, das
/// von ihm zum nächsten führt — so wie in jedem Sequenzer, in dem man den
/// Griff *an* einem Punkt anfasst. Der letzte Punkt hat kein Stück mehr,
/// seine Kurve bleibt darum ohne Wirkung.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kurve {
    /// Gerade Linie. Die Vorgabe, und was ein unbekanntes Wort ergibt.
    Linear,
    /// Der Wert bleibt stehen und springt erst am nächsten Punkt.
    Gehalten,
    /// Langsam los, dann schnell — und beide Enden exakt getroffen.
    Exponentiell,
}

/// Wie stark [`Kurve::Exponentiell`] krümmt.
///
/// Warum eine feste Zahl und keine geometrische Interpolation. Das Lehrbuch
/// schreibt `von · (bis/von)^t`; das trifft die Enden exakt, ist aber nur
/// definiert, wenn beide Enden dasselbe Vorzeichen haben und keines null ist.
const EXP_KRUEMMUNG: f64 = 4.0;

impl Kurve {
    /// Das Wort aus dem Dokument. Unbekanntes wird linear — eine fremde
    /// Kurve darf ein Projekt nicht unlesbar machen.
    pub fn aus(wort: &str) -> Self {
        match wort {
            "gehalten" | "hold" | "step" | "halten" => Self::Gehalten,
            "exponentiell" | "exponential" | "exp" => Self::Exponentiell,
            _ => Self::Linear,
        }
    }

    /// Das Wort, das ins Dokument geht.
    pub fn wort(self) -> &'static str {
        match self {
            Self::Linear => "linear",
            Self::Gehalten => "gehalten",
            Self::Exponentiell => "exponentiell",
        }
    }

    /// Der Wert zwischen zwei Punkten, `anteil` von 0 bis 1.
    pub fn mische(self, von: f64, bis: f64, anteil: f64) -> f64 {
        let t = anteil.clamp(0.0, 1.0);
        match self {
            Self::Linear => von + (bis - von) * t,
            Self::Gehalten => von,
            Self::Exponentiell => {
                let form = (EXP_KRUEMMUNG * t).exp_m1() / EXP_KRUEMMUNG.exp_m1();
                von + (bis - von) * form
            }
        }
    }
}

/// Der Wert einer Punktliste zu einer Zeit — oder `None`, wenn sie leer ist.
///
/// Vor dem ersten und hinter dem letzten Punkt hält die Liste ihren Rand.
/// Das ist die einzige Wahl, die keine Erfindung ist: Ein Wert vor dem
/// ersten Punkt müsste sonst aus dem Nichts kommen.
pub fn wert_zur_zeit(punkte: &[AutomationPoint], at: MusicalTime) -> Option<f64> {
    let erster = punkte.first()?;
    let letzter = punkte.last()?;
    if at <= erster.at {
        return Some(erster.value);
    }
    if at >= letzter.at {
        return Some(letzter.value);
    }
    let paar = punkte.windows(2).find(|w| at >= w[0].at && at < w[1].at)?;
    let (links, rechts) = (&paar[0], &paar[1]);
    let spanne = rechts.at.quarters() - links.at.quarters();
    if spanne <= 0.0 {
        return Some(rechts.value);
    }
    let anteil = (at.quarters() - links.at.quarters()) / spanne;
    Some(Kurve::aus(&links.curve).mische(links.value, rechts.value, anteil))
}

/// Derselbe Wert, aber für eine ganze Spur: eine ausgeschaltete Spur
/// bestimmt nichts.
pub fn wert_der_lane(lane: &AutomationLane, at: MusicalTime) -> Option<f64> {
    if !lane.enabled {
        return None;
    }
    wert_zur_zeit(&lane.points, at)
}

/// Eine Punktliste so, wie das Dokument sie verlangt: aufsteigend, ohne
/// zwei Punkte auf derselben Zeit, ohne unendliche Werte.
///
/// Der letzte auf einer Zeit gewinnt. Wer zwei Punkte übereinander
/// schiebt, meint den neueren; ein Fehler wäre hier eine Absage für eine
/// Geste, die die Oberfläche gar nicht verhindern kann.
pub fn geordnet(mut punkte: Vec<AutomationPoint>) -> Vec<AutomationPoint> {
    punkte.retain(|p| p.value.is_finite() && p.at.valid());
    punkte.sort_by_key(|p| p.at);
    let mut sauber: Vec<AutomationPoint> = Vec::with_capacity(punkte.len());
    for punkt in punkte {
        match sauber.last_mut() {
            Some(letzter) if letzter.at == punkt.at => *letzter = punkt,
            _ => sauber.push(punkt),
        }
    }
    sauber
}

/// Wer eine Spur gerade bestimmt — der sichtbare Zustand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zustaendigkeit {
    /// Die Punkte der Spur bestimmen. Der Ruhezustand.
    Arrangement,
    /// Die Hand bestimmt. Die Rückkehrregel steht bei [`Aufzeichner`].
    Manuell,
}

impl Zustaendigkeit {
    /// Das Wort für die Oberfläche und das Protokoll.
    pub fn wort(self) -> &'static str {
        match self {
            Self::Arrangement => "arrangement",
            Self::Manuell => "manuell",
        }
    }
}

/// Die Aufzeichnung einer Liveänderung in eine Spur.
///
/// Die Rückkehrregel — der Kern von „sichtbare Zuständigkeit".
///
/// | Modus | Wird manuell | Kehrt zurück |
/// |---|---|---|
/// | [`AutomationMode::Read`] | nie | — |
/// | [`AutomationMode::Touch`] | beim Anfassen | beim Loslassen |
/// | [`AutomationMode::Latch`] | bei der ersten Änderung | erst beim Transportstopp |
/// | [`AutomationMode::Write`] | sobald der Transport läuft | beim Transportstopp |
///
/// Was geschrieben wird, ist die Spanne — nicht die Punkte.
#[derive(Debug, Clone, PartialEq)]
pub struct Aufzeichner {
    modus: AutomationMode,
    zustaendig: Zustaendigkeit,
    finger: bool,
    jetzt: MusicalTime,
    /// Von wo bis wo dieser Lauf schreibt. `None` heisst: noch gar nicht.
    spanne: Option<(MusicalTime, MusicalTime)>,
    aufnahme: Vec<(MusicalTime, f64)>,
}

impl Aufzeichner {
    pub fn neu(modus: AutomationMode) -> Self {
        Self {
            modus,
            zustaendig: Zustaendigkeit::Arrangement,
            finger: false,
            jetzt: MusicalTime::ZERO,
            spanne: None,
            aufnahme: Vec::new(),
        }
    }

    pub fn modus(&self) -> AutomationMode {
        self.modus
    }

    pub fn zustaendigkeit(&self) -> Zustaendigkeit {
        self.zustaendig
    }

    /// Ob dieser Lauf etwas zu schreiben hat.
    pub fn hat_aufnahme(&self) -> bool {
        !self.aufnahme.is_empty()
    }

    /// Der Transport ist weitergelaufen. Write öffnet damit seine Spanne;
    /// Touch und Latch dehnen eine schon offene.
    pub fn zeit(&mut self, at: MusicalTime) {
        self.jetzt = at;
        if self.modus == AutomationMode::Write {
            self.zustaendig = Zustaendigkeit::Manuell;
            self.dehne(at);
            return;
        }
        let laeuft = match self.modus {
            AutomationMode::Touch => self.finger,
            AutomationMode::Latch => self.spanne.is_some(),
            _ => false,
        };
        if laeuft {
            self.dehne(at);
        }
    }

    /// Die Hand fasst den Regler an.
    pub fn beruehre(&mut self, at: MusicalTime, wert: f64) {
        self.zeit(at);
        self.finger = true;
        if self.modus == AutomationMode::Read {
            return;
        }
        self.zustaendig = Zustaendigkeit::Manuell;
        self.dehne(at);
        self.merke(at, wert);
    }

    /// Die Hand bewegt den Regler.
    pub fn aendere(&mut self, at: MusicalTime, wert: f64) {
        self.zeit(at);
        let schreibt = match self.modus {
            AutomationMode::Read => false,
            AutomationMode::Touch => self.finger,
            // Latch schreibt weiter, auch wenn der Finger schon weg ist —
            // das ist der ganze Unterschied zu Touch.
            AutomationMode::Latch => self.spanne.is_some() || self.finger,
            AutomationMode::Write => true,
        };
        if !schreibt {
            return;
        }
        self.zustaendig = Zustaendigkeit::Manuell;
        self.dehne(at);
        self.merke(at, wert);
    }

    /// Die Hand lässt los. Nur Touch gibt hier zurück.
    pub fn loslassen(&mut self, at: MusicalTime) {
        self.zeit(at);
        self.finger = false;
        if self.modus == AutomationMode::Touch {
            self.zustaendig = Zustaendigkeit::Arrangement;
        }
    }

    /// Der Transport hält. Latch und Write geben hier zurück.
    ///
    /// Das Aufgezeichnete bleibt liegen, bis es [`Aufzeichner::punkte_fuer`]
    /// abholt — zwischen Stopp und Schreiben liegt der Weg über die Platte.
    pub fn transport_stop(&mut self) {
        self.finger = false;
        self.zustaendig = Zustaendigkeit::Arrangement;
    }

    /// Die Punkte, die die Spur nach diesem Lauf hat.
    ///
    /// Gibt die Liste immer zurück, auch unverändert — so hat der
    /// Aufrufer einen Weg und nicht zwei.
    pub fn punkte_fuer(&self, lane: &AutomationLane) -> Vec<AutomationPoint> {
        let Some((von, bis)) = self.spanne else {
            return lane.points.clone();
        };
        if self.aufnahme.is_empty() {
            return lane.points.clone();
        }
        let mut punkte: Vec<AutomationPoint> = lane
            .points
            .iter()
            .filter(|p| p.at < von || p.at > bis)
            .cloned()
            .collect();
        for (n, &(at, wert)) in self.aufnahme.iter().enumerate() {
            punkte.push(AutomationPoint {
                id: punkt_id(&lane.id, at, n),
                at,
                value: wert,
                curve: Kurve::Linear.wort().to_string(),
            });
        }
        geordnet(punkte)
    }

    fn dehne(&mut self, at: MusicalTime) {
        self.spanne = Some(match self.spanne {
            None => (at, at),
            Some((von, bis)) => (von.min(at), bis.max(at)),
        });
    }

    fn merke(&mut self, at: MusicalTime, wert: f64) {
        if !wert.is_finite() || !at.valid() {
            return;
        }
        // Zwei Werte auf derselben Zeit: der neuere gilt. Dieselbe Regel
        // wie in `geordnet`, nur hier schon, damit die Liste kurz bleibt.
        if let Some(letzter) = self.aufnahme.last_mut()
            && letzter.0 == at
        {
            letzter.1 = wert;
            return;
        }
        self.aufnahme.push((at, wert));
    }
}

/// Eine Kennung, die sich aus Spur, Zeit und laufender Nummer ergibt.
///
/// Gewürfelt wird nichts. Zweimal derselbe Lauf ergibt zweimal
/// dieselben Kennungen; nur so lässt sich eine Aufzeichnung überhaupt
/// Punkt für Punkt prüfen.
fn punkt_id(lane: &ObjectId, at: MusicalTime, n: usize) -> ObjectId {
    ObjectId(format!("{}:p:{}.{}:{n}", lane.0, at.tick, at.sub_tick))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn punkt(quarters: f64, wert: f64, kurve: &str) -> AutomationPoint {
        AutomationPoint {
            id: ObjectId(format!("p{}", (quarters * 1000.0) as i64)),
            at: MusicalTime::from_quarters(quarters).expect("Zeit im Bereich"),
            value: wert,
            curve: kurve.to_string(),
        }
    }

    fn lane(punkte: Vec<AutomationPoint>, modus: AutomationMode) -> AutomationLane {
        AutomationLane {
            effect_id: None,
            rhythmus: None,
            id: ObjectId("lane".into()),
            target_id: ObjectId("deck".into()),
            parameter: "kanalFader".into(),
            enabled: true,
            mode: modus,
            points: punkte,
        }
    }

    fn bei(quarters: f64) -> MusicalTime {
        MusicalTime::from_quarters(quarters).expect("Zeit im Bereich")
    }

    #[test]
    fn rhythmus_expansion_nutzt_physikalische_parameterbereiche() {
        for parameter in [
            "cutoffHz",
            "resonanceQ",
            "driveDb",
            "thresholdDbfs",
            "ratio",
            "attackMs",
            "releaseMs",
            "kneeDb",
            "makeupDb",
        ] {
            let (min, max) =
                super::super::effekt_parameter::klangparameter_bereich(parameter).unwrap();
            let mut lane = rhythmisch(AutomationRhythmusForm::Sinus);
            lane.effect_id = Some(ObjectId("fx:lv4".into()));
            lane.parameter = parameter.into();
            lane.points[0].value = (min + max) / 2.0;
            let punkte =
                instanzpunkte(&lane, bei(0.0), bei(1.0), bei(0.0), bei(0.0), bei(1.0), 64).unwrap();
            assert_eq!(punkte.len(), 33);
            assert!(punkte.iter().all(|p| p.wert >= min && p.wert <= max));
            assert!(punkte.iter().any(|p| (p.wert - max).abs() < 1e-8));
            assert!(punkte.iter().any(|p| (p.wert - min).abs() < 1e-8));
        }
    }

    fn rhythmisch(form: AutomationRhythmusForm) -> AutomationLane {
        let mut lane = lane(vec![punkt(0.0, 0.0, "linear")], AutomationMode::Read);
        lane.parameter = "filter".into();
        lane.rhythmus = Some(super::super::AutomationRhythmus {
            periode: bei(1.0),
            tiefe: 1.0,
            phase: 0.0,
            form,
        });
        lane
    }

    #[test]
    fn rhythmus_erweitert_bounded_und_bleibt_an_quellphase_gebunden() {
        let lane = rhythmisch(AutomationRhythmusForm::Sinus);
        let punkte = instanzpunkte(
            &lane,
            bei(0.0),
            bei(1.0),
            bei(4.0),
            bei(4.25),
            bei(4.75),
            128,
        )
        .unwrap();
        assert_eq!(punkte.len(), 17);
        assert_eq!(punkte.first().unwrap().at, bei(4.25));
        assert_eq!(punkte.last().unwrap().at, bei(4.75));
        assert!((punkte.first().unwrap().wert - 1.0).abs() < 1e-9);
        assert!(punkte.iter().any(|punkt| (punkt.wert + 1.0).abs() < 1e-9));
        let wiederholung = instanzpunkte(
            &lane,
            bei(0.0),
            bei(1.0),
            bei(6.0),
            bei(6.25),
            bei(6.75),
            128,
        )
        .unwrap();
        assert_eq!(wiederholung.first().unwrap().at, bei(6.25));
        assert_eq!(
            wiederholung.first().unwrap().wert,
            punkte.first().unwrap().wert
        );
        assert!(
            instanzpunkte(
                &lane,
                bei(0.0),
                bei(1.0),
                bei(4.0),
                bei(4.25),
                bei(4.75),
                16,
            )
            .is_err()
        );
    }

    #[test]
    fn rhythmus_grenzwerte_zaehlen_endpunkte_und_gesamtplan_exakt() {
        let lane = rhythmisch(AutomationRhythmusForm::Sinus);
        // 2048 Zyklen sind die unabhaengige Zyklusobergrenze. Mit 32
        // Intervallen je Zyklus sind beide Grenzen eines vollen Fensters
        // zusammen 65537 Stuetzpunkte; der eine Punkt ueber dem separaten
        // 65536-Limit wird nicht still abgeschnitten.
        let ende_voller_2048_zyklen = bei(2048.0);
        assert!(
            instanzpunkte(
                &lane,
                bei(0.0),
                ende_voller_2048_zyklen,
                bei(0.0),
                bei(0.0),
                ende_voller_2048_zyklen,
                262_144,
            )
            .is_err()
        );

        // Das letzte Intervall endet auf dem letzten Rasterpunkt: exakt
        // 65536 Stuetzpunkte, obwohl die Fensterlaenge weiterhin 2048
        // aufgerundete Zyklen betraegt.
        let ende_65536 = bei(2047.96875);
        let einzel = instanzpunkte(
            &lane,
            bei(0.0),
            ende_65536,
            bei(0.0),
            bei(0.0),
            ende_65536,
            65_536,
        )
        .expect("exakte Instanzgrenze muss passen");
        assert_eq!(einzel.len(), 65_536);
        drop(einzel);

        // Vier Instanzen erreichen gemeinsam genau 262144. Die fuenfte
        // wird mit dem verbleibenden Nullbudget vor ihrer Expansion
        // abgelehnt.
        let mut planpunkte = 0usize;
        for _ in 0..4 {
            let rest = 262_144 - planpunkte;
            let punkte = instanzpunkte(
                &lane,
                bei(0.0),
                ende_65536,
                bei(0.0),
                bei(0.0),
                ende_65536,
                rest,
            )
            .expect("exakte Planbudgetgrenze muss passen");
            planpunkte += punkte.len();
        }
        assert_eq!(planpunkte, 262_144);
        assert!(
            instanzpunkte(
                &lane,
                bei(0.0),
                ende_65536,
                bei(0.0),
                bei(0.0),
                ende_65536,
                0,
            )
            .is_err()
        );
    }

    #[test]
    fn rhythmus_trim_wiederholung_bleibt_quellgebunden_ueber_tempowechsel() {
        let lane = rhythmisch(AutomationRhythmusForm::Sinus);
        let trim_start = bei(0.25);
        let trim_ende = bei(0.75);
        let erste = instanzpunkte(
            &lane,
            bei(0.0),
            bei(1.0),
            bei(0.0),
            trim_start,
            trim_ende,
            128,
        )
        .unwrap();
        let zweite = instanzpunkte(
            &lane,
            bei(0.0),
            bei(1.0),
            bei(1.0),
            bei(1.25),
            bei(1.75),
            128,
        )
        .unwrap();
        let wert_bei = |punkte: &[super::super::planung::ArrangementPunkt], zeit| {
            punkte.iter().find(|punkt| punkt.at == zeit).unwrap().wert
        };
        for (links, rechts, erwartet) in [
            (bei(0.25), bei(1.25), 1.0),
            (bei(0.5), bei(1.5), 0.0),
            (bei(0.75), bei(1.75), -1.0),
        ] {
            assert!((wert_bei(&erste, links) - erwartet).abs() < 1e-9);
            assert!((wert_bei(&zweite, rechts) - erwartet).abs() < 1e-9);
        }

        let tempo = super::super::TempoMap(vec![
            super::super::zeit::TempoPoint {
                at: bei(0.0),
                bpm: 120.0,
            },
            super::super::zeit::TempoPoint {
                at: bei(1.0),
                bpm: 60.0,
            },
        ]);
        let uhr = super::super::planung::TempoIndex::new(&tempo, 48_000).unwrap();
        assert_eq!(uhr.frame_at(bei(0.25)).unwrap(), 6_000);
        assert_eq!(uhr.frame_at(bei(0.75)).unwrap(), 18_000);
        assert_eq!(uhr.frame_at(bei(1.25)).unwrap(), 36_000);
        assert_eq!(uhr.frame_at(bei(1.75)).unwrap(), 60_000);
    }

    #[test]
    fn rhythmus_tiefe_null_bleibt_exakt_die_bestehende_punktbahn() {
        let mut lane = rhythmisch(AutomationRhythmusForm::Rechteck);
        lane.rhythmus.as_mut().unwrap().tiefe = 0.0;
        lane.points = vec![punkt(0.0, -0.75, "gehalten"), punkt(1.0, 0.4, "linear")];
        let punkte =
            instanzpunkte(&lane, bei(0.0), bei(1.0), bei(2.0), bei(2.0), bei(3.0), 0).unwrap();
        assert_eq!(punkte.len(), 2);
        assert_eq!(punkte[0].at, bei(2.0));
        assert_eq!(punkte[0].wert, -0.75);
        assert_eq!(punkte[0].kurve, Kurve::Gehalten);
        assert_eq!(punkte[1].at, bei(3.0));
        assert_eq!(punkte[1].wert, 0.4);
        assert_eq!(punkte[1].kurve, Kurve::Linear);
    }

    #[test]
    fn rhythmus_saege_markiert_den_sprung_mit_gehaltener_linker_seite() {
        let lane = rhythmisch(AutomationRhythmusForm::Saege);
        let punkte =
            instanzpunkte(&lane, bei(0.0), bei(1.0), bei(0.0), bei(0.0), bei(1.0), 128).unwrap();
        assert!(punkte.iter().any(|punkt| {
            punkt.kurve == Kurve::Gehalten && punkt.at.quarters() < 1.0 && punkt.wert > 0.99
        }));
        assert_eq!(punkte.last().unwrap().wert, -1.0);
    }

    #[test]
    fn rhythmus_phase_eins_wird_kanonisch_auf_null_normalisiert() {
        let rhythmus: super::super::AutomationRhythmus =
            serde_json::from_value(serde_json::json!({
                "periode":{"tick":960,"subTick":0},
                "tiefe":0.5,
                "phase":1.0,
                "form":"dreieck"
            }))
            .unwrap();
        assert_eq!(rhythmus.phase, 0.0);
    }

    #[test]
    fn wert_an_den_punkten_ist_der_punktwert() {
        for kurve in ["linear", "gehalten", "exponentiell"] {
            let punkte = vec![punkt(0.0, 0.2, kurve), punkt(2.0, 0.8, kurve)];
            assert_eq!(wert_zur_zeit(&punkte, bei(0.0)), Some(0.2), "{kurve} links");
            assert_eq!(
                wert_zur_zeit(&punkte, bei(2.0)),
                Some(0.8),
                "{kurve} rechts"
            );
        }
    }

    #[test]
    fn die_drei_kurven_liegen_zwischen_den_punkten_verschieden() {
        let mitte = |kurve: &str| {
            let punkte = vec![punkt(0.0, 0.0, kurve), punkt(2.0, 1.0, kurve)];
            wert_zur_zeit(&punkte, bei(1.0)).expect("zwei Punkte")
        };
        assert!((mitte("linear") - 0.5).abs() < 1e-12);
        assert!((mitte("gehalten") - 0.0).abs() < 1e-12);
        // (e^2 - 1) / (e^4 - 1) = 0,11920292…
        let exp = mitte("exponentiell");
        assert!((exp - 0.119_202_922_022_118_38).abs() < 1e-12, "exp {exp}");
        // Kontrolle: waeren alle drei gleich, sagte der Test nichts.
        assert!(mitte("linear") > exp && exp > mitte("gehalten"));
    }

    #[test]
    fn gehalten_springt_erst_am_naechsten_punkt() {
        let punkte = vec![punkt(0.0, 0.0, "gehalten"), punkt(2.0, 1.0, "gehalten")];
        assert_eq!(wert_zur_zeit(&punkte, bei(1.999)), Some(0.0));
        assert_eq!(wert_zur_zeit(&punkte, bei(2.0)), Some(1.0));
    }

    #[test]
    fn vor_dem_ersten_und_hinter_dem_letzten_punkt_haelt_der_rand() {
        let punkte = vec![punkt(1.0, 0.25, "linear"), punkt(3.0, 0.75, "linear")];
        assert_eq!(wert_zur_zeit(&punkte, bei(-5.0)), Some(0.25));
        assert_eq!(wert_zur_zeit(&punkte, bei(99.0)), Some(0.75));
        assert_eq!(wert_zur_zeit(&[], bei(0.0)), None);
    }

    #[test]
    fn eine_ausgeschaltete_spur_bestimmt_nichts() {
        let mut l = lane(vec![punkt(0.0, 0.5, "linear")], AutomationMode::Read);
        assert_eq!(wert_der_lane(&l, bei(0.0)), Some(0.5));
        l.enabled = false;
        assert_eq!(wert_der_lane(&l, bei(0.0)), None);
    }

    #[test]
    fn geordnet_sortiert_entdoppelt_und_wirft_unendliches_weg() {
        let roh = vec![
            punkt(2.0, 0.2, "linear"),
            punkt(0.0, 0.0, "linear"),
            punkt(2.0, 0.9, "linear"),
            punkt(1.0, f64::NAN, "linear"),
        ];
        let sauber = geordnet(roh);
        assert_eq!(sauber.len(), 2);
        assert_eq!(sauber[0].at, bei(0.0));
        assert_eq!(sauber[1].at, bei(2.0));
        assert_eq!(sauber[1].value, 0.9, "der letzte auf der Zeit gewinnt");
    }

    /// Die vier Grundlinien: vorhanden, angefasst, losgelassen, gestoppt.
    fn vier_punkte() -> Vec<AutomationPoint> {
        vec![
            punkt(0.0, 0.0, "linear"),
            punkt(1.0, 0.1, "linear"),
            punkt(2.0, 0.2, "linear"),
            punkt(3.0, 0.3, "linear"),
        ]
    }

    #[test]
    fn read_zeichnet_nie_auf_und_bleibt_beim_arrangement() {
        let l = lane(vier_punkte(), AutomationMode::Read);
        let mut a = Aufzeichner::neu(l.mode);
        a.beruehre(bei(1.0), 0.9);
        a.aendere(bei(1.5), 0.8);
        a.loslassen(bei(2.0));
        assert_eq!(a.zustaendigkeit(), Zustaendigkeit::Arrangement);
        assert!(!a.hat_aufnahme());
        assert_eq!(a.punkte_fuer(&l), l.points);
    }

    #[test]
    fn touch_wird_manuell_und_kehrt_beim_loslassen_zurueck() {
        let l = lane(vier_punkte(), AutomationMode::Touch);
        let mut a = Aufzeichner::neu(l.mode);
        assert_eq!(a.zustaendigkeit(), Zustaendigkeit::Arrangement);
        a.beruehre(bei(1.0), 0.9);
        assert_eq!(a.zustaendigkeit(), Zustaendigkeit::Manuell);
        a.aendere(bei(1.5), 0.95);
        a.loslassen(bei(2.0));
        assert_eq!(a.zustaendigkeit(), Zustaendigkeit::Arrangement);
        // Nach dem Loslassen bewegt eine Aenderung nichts mehr.
        a.aendere(bei(2.5), 0.1);

        let neu = a.punkte_fuer(&l);
        let zeiten: Vec<f64> = neu.iter().map(|p| p.at.quarters()).collect();
        // Der beruehrte Bereich ist 1,0 bis 2,0: der alte Punkt bei 1,0 und
        // der bei 2,0 weichen, der bei 0,0 und der bei 3,0 bleiben stehen.
        assert_eq!(zeiten, vec![0.0, 1.0, 1.5, 3.0]);
        assert_eq!(neu[1].value, 0.9);
        assert_eq!(neu[2].value, 0.95);
        assert_eq!(neu[3].value, 0.3, "hinter der Spanne bleibt alles");
    }

    #[test]
    fn latch_bleibt_manuell_bis_zum_transportstopp() {
        let l = lane(vier_punkte(), AutomationMode::Latch);
        let mut a = Aufzeichner::neu(l.mode);
        a.beruehre(bei(1.0), 0.9);
        a.loslassen(bei(1.2));
        assert_eq!(
            a.zustaendigkeit(),
            Zustaendigkeit::Manuell,
            "Latch haelt, wo Touch zurueckgibt"
        );
        // Ohne Finger wandert die Spanne mit dem Transport weiter.
        a.zeit(bei(2.5));
        a.aendere(bei(2.5), 0.4);
        a.transport_stop();
        assert_eq!(a.zustaendigkeit(), Zustaendigkeit::Arrangement);

        let neu = a.punkte_fuer(&l);
        let zeiten: Vec<f64> = neu.iter().map(|p| p.at.quarters()).collect();
        assert_eq!(zeiten, vec![0.0, 1.0, 2.5, 3.0]);
    }

    #[test]
    fn write_ueberschreibt_den_ganzen_lauf() {
        let l = lane(vier_punkte(), AutomationMode::Write);
        let mut a = Aufzeichner::neu(l.mode);
        a.zeit(bei(0.5));
        assert_eq!(
            a.zustaendigkeit(),
            Zustaendigkeit::Manuell,
            "Write ist manuell, sobald der Transport laeuft"
        );
        a.aendere(bei(1.0), 0.7);
        a.zeit(bei(2.5));
        a.transport_stop();

        let neu = a.punkte_fuer(&l);
        let zeiten: Vec<f64> = neu.iter().map(|p| p.at.quarters()).collect();
        assert_eq!(zeiten, vec![0.0, 1.0, 3.0]);
        assert_eq!(neu[1].value, 0.7);

        // Kontrolle: Touch haette bei derselben Fahrt nur 1,0 geraeumt.
        let t = lane(vier_punkte(), AutomationMode::Touch);
        let mut b = Aufzeichner::neu(t.mode);
        b.zeit(bei(0.5));
        b.beruehre(bei(1.0), 0.7);
        b.loslassen(bei(1.0));
        b.zeit(bei(2.5));
        let touch: Vec<f64> = b.punkte_fuer(&t).iter().map(|p| p.at.quarters()).collect();
        assert_eq!(touch, vec![0.0, 1.0, 2.0, 3.0]);
    }

    #[test]
    fn ein_lauf_ohne_aenderung_loescht_nichts() {
        let l = lane(vier_punkte(), AutomationMode::Write);
        let mut a = Aufzeichner::neu(l.mode);
        a.zeit(bei(0.0));
        a.zeit(bei(3.0));
        a.transport_stop();
        assert!(!a.hat_aufnahme());
        assert_eq!(a.punkte_fuer(&l), l.points);
    }

    #[test]
    fn aufgezeichnete_punkte_haben_stabile_kennungen() {
        let l = lane(vier_punkte(), AutomationMode::Touch);
        let fahrt = |&()| {
            let mut a = Aufzeichner::neu(l.mode);
            a.beruehre(bei(1.0), 0.9);
            a.aendere(bei(1.5), 0.95);
            a.loslassen(bei(2.0));
            a.punkte_fuer(&l)
        };
        assert_eq!(fahrt(&()), fahrt(&()));
        let ids: Vec<String> = fahrt(&()).iter().map(|p| p.id.0.clone()).collect();
        assert!(ids.iter().all(|id| ObjectId(id.clone()).valid()), "{ids:?}");
        assert_eq!(
            ids.iter().collect::<std::collections::HashSet<_>>().len(),
            ids.len(),
            "keine zwei gleichen Kennungen"
        );
    }
}
