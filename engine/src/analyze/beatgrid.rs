//! Das Beatgrid: aus rohen Beat-Zeitpunkten ein sauberes, konstantes Raster.
//!
//! Analyse-Pfad. Offline, nie im Callback.
//!
//! Konstantes Grid, kein Marker-Array. Ein Beatgrid aus drei Zahlen — Anker,
//! Abstand, Taktart — beantwortet jede Frage in O(1) und passt in ein
//! `Copy`-Struct, das über den Ringbuffer in den Callback darf.

/// Grenzen des gefalteten Tempobereichs. Alles wird nach [78, 156) geklappt.
///
/// Der Bereich deckt HipHop bis Drum & Bass ab, wenn man die Oktave mitdenkt: 87
/// BPM und 174 BPM sind dieselbe Musik, nur anders gezählt.
pub const FALT_UNTERGRENZE: f64 = 78.0;

/// Wie weit ein Beat vom Raster abweichen darf, bevor er verworfen wird.
const AUSREISSER_S: f64 = 0.025;

/// Wie oft der Fit die Ausreisser aussortiert und neu rechnet.
const ITERATIONEN: usize = 3;

/// Ab dieser Streuung der Restfehler gilt das Tempo als nicht konstant.
const NICHT_KONSTANT_S: f64 = 0.015;

/// Ab diesem Anteil verworfener Beats gilt das Tempo ebenfalls als nicht konstant.
///
/// Der Restfehler allein genügt nicht: Der Fit wirft genau die abweichenden Beats
/// hinaus und sieht danach sauber aus.
const NICHT_KONSTANT_ANTEIL: f64 = 0.10;

/// Ein konstantes Beatgrid.
///
/// `Copy` und klein genug, um über den Ringbuffer in den Audio-Callback zu
/// wandern, ohne dort etwas zu allozieren.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Beatgrid {
    /// Zeitpunkt des Beats mit Index 0, in Sekunden.
    pub anchor_s: f64,
    /// Abstand zweier Beats in Sekunden.
    pub interval_s: f64,
    /// Für Tanzmusik praktisch immer 4.
    pub beats_per_bar: u8,
    /// Welcher Beat-Index der erste Downbeat ist.
    pub downbeat_index: i32,
}

impl Beatgrid {
    /// Tempo in Schlägen pro Minute.
    pub fn bpm(&self) -> f64 {
        if self.interval_s <= 0.0 {
            0.0
        } else {
            60.0 / self.interval_s
        }
    }

    /// Der erste Downbeat ab Sekunde 0 — die Eins, in Sekunden.
    ///
    /// `anchor_s` ist der Beat mit Index 0, und welcher Index auf der Eins steht, sagt
    /// erst `downbeat_index`. Zwei Zahlen für eine Frage sind auf dem Weg zur
    /// Oberfläche eine zu viel: Die Schnittfläche will wissen, wo die Eins liegt, und
    /// soll es nicht dreimal nachrechnen.
    pub fn downbeat_s(&self) -> Option<f64> {
        if !self.interval_s.is_finite() || self.interval_s <= 0.0 || !self.anchor_s.is_finite() {
            return None;
        }
        let periode = f64::from(self.beats_per_bar.max(1)) * self.interval_s;
        let d = self.anchor_s + f64::from(self.downbeat_index) * self.interval_s;
        let heraus = d - (d / periode).floor() * periode;
        heraus.is_finite().then_some(heraus)
    }

    /// Der — auch gebrochene — Beat-Index zu einem Zeitpunkt.
    ///
    /// Darf negativ werden: das Grid gilt mathematisch über den ganzen Track, auch vor
    /// dem ersten erkannten Beat. Sonst liessen sich Cue-Punkte in einem ruhigen Intro
    /// nicht auf den Takt einrasten.
    #[cfg(test)]
    pub fn beat_bei(&self, t_s: f64) -> f64 {
        if self.interval_s <= 0.0 {
            0.0
        } else {
            (t_s - self.anchor_s) / self.interval_s
        }
    }

    /// Der Zeitpunkt eines Beat-Index.
    #[cfg(test)]
    pub fn zeit_von(&self, beat: i64) -> f64 {
        self.anchor_s + beat as f64 * self.interval_s
    }

    /// Ob ein Beat-Index auf der Eins steht.
    #[cfg(test)]
    pub fn ist_downbeat(&self, beat: i64) -> bool {
        let takt = i64::from(self.beats_per_bar.max(1));
        (beat - i64::from(self.downbeat_index)).rem_euclid(takt) == 0
    }

    /// Der nächstgelegene Beat zu einem Zeitpunkt — das Einrasten für Cues.
    #[cfg(test)]
    pub fn naechster_beat(&self, t_s: f64) -> i64 {
        self.beat_bei(t_s).round() as i64
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Guete {
    /// Streuung der Restfehler in Sekunden. Klein heisst: sauber im Raster.
    pub residuen_rms_s: f64,
    pub verwendete_beats: usize,
    pub verworfene_beats: usize,
    /// Das Tempo schwankt — ein konstantes Grid passt hier nicht gut.
    pub nicht_konstant: bool,
}

impl Guete {
    /// Anteil der verworfenen an allen gefundenen Beats.
    ///
    /// Dient der Fehlersuche in den Tests; in die Meldung nach aussen geht
    /// stattdessen das daraus abgeleitete `nicht_konstant`.
    #[cfg(test)]
    pub fn verwurfsanteil(&self) -> f64 {
        let gesamt = self.verwendete_beats + self.verworfene_beats;
        if gesamt == 0 {
            0.0
        } else {
            self.verworfene_beats as f64 / gesamt as f64
        }
    }
}

/// Klappt ein Tempo in den Bereich `[lo, 2·lo)`.
///
/// 87 und 174 BPM sind dieselbe Musik. Ohne das Falten landet Drum & Bass zwischen
/// HipHop, und der Sync liefe mit halbem Tempo.
pub fn falte(bpm: f64, lo: f64) -> f64 {
    if !bpm.is_finite() || bpm <= 0.0 || lo <= 0.0 {
        return 0.0;
    }
    let mut b = bpm;
    // Feste Obergrenze der Schleifen: ein `while` allein wäre bei einem
    // absurden Eingabewert eine Endlosschleife.
    for _ in 0..64 {
        if b >= lo {
            break;
        }
        b *= 2.0;
    }
    for _ in 0..64 {
        if b < 2.0 * lo {
            break;
        }
        b *= 0.5;
    }
    b
}

/// Die Nachbaroktaven eines Tempos.
///
/// Wandern mit ins gespeicherte Ergebnis, damit ein Korrekturknopf in der
/// Oberfläche die Oktave umschalten kann, ohne neu analysieren zu müssen.
/// Genauigkeitserwartungen an einen Detektor sind begrenzt; ein Knopf löst das
/// Problem in fünf Sekunden.
pub fn oktav_kandidaten(bpm: f64) -> [f64; 2] {
    [bpm * 0.5, bpm * 2.0]
}

/// Baut aus rohen Beat-Zeitpunkten ein konstantes Grid.
///
/// Verfahren: typischen Abstand als Median schätzen, daraus jedem Zeitpunkt eine
/// ganzzahlige Beat-Nummer geben, dann Anker und Abstand per linearer Regression
/// bestimmen. Ausreisser über 25 ms fliegen raus, danach wird neu gerechnet — bis
/// zu drei Mal.
#[cfg(test)]
pub fn fitte(zeitpunkte: &[f64]) -> Option<(Beatgrid, Guete)> {
    let gesamt = zeitpunkte.len();
    if gesamt < 3 {
        return None;
    }

    // Nur endliche, aufsteigende Werte. Ein NaN würde jede Statistik vergiften.
    let mut t: Vec<f64> = zeitpunkte
        .iter()
        .copied()
        .filter(|x| x.is_finite())
        .collect();
    t.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    if t.len() < 3 {
        return None;
    }

    let abstand = median_abstand(&t)?;
    if abstand <= 0.0 {
        return None;
    }

    let mut aktiv: Vec<f64> = t;
    let mut steigung = abstand;
    let mut achsenabschnitt = aktiv[0];
    let mut residuen_rms = 0.0;

    for _ in 0..ITERATIONEN {
        let k = beat_nummern(&aktiv, steigung);

        let (a, b) = regression(&k, &aktiv)?;
        steigung = a;
        achsenabschnitt = b;

        let residuen: Vec<f64> = k
            .iter()
            .zip(aktiv.iter())
            .map(|(&ki, &ti)| ti - (a * ki + b))
            .collect();
        residuen_rms = rms(&residuen);

        // Ausreisser aussortieren und im nächsten Durchgang neu rechnen.
        let vorher = aktiv.len();
        let gefiltert: Vec<f64> = aktiv
            .iter()
            .zip(residuen.iter())
            .filter(|(_, r)| r.abs() <= AUSREISSER_S)
            .map(|(&ti, _)| ti)
            .collect();
        if gefiltert.len() < 3 {
            break;
        }
        aktiv = gefiltert;
        if aktiv.len() == vorher {
            break; // nichts mehr zu verwerfen
        }
    }

    if steigung <= 0.0 || !steigung.is_finite() || !achsenabschnitt.is_finite() {
        return None;
    }

    let grid = Beatgrid {
        anchor_s: achsenabschnitt,
        interval_s: steigung,
        beats_per_bar: 4,
        downbeat_index: 0,
    };
    let verworfene = gesamt.saturating_sub(aktiv.len());
    let anteil = if gesamt == 0 {
        0.0
    } else {
        verworfene as f64 / gesamt as f64
    };
    let guete = Guete {
        residuen_rms_s: residuen_rms,
        verwendete_beats: aktiv.len(),
        verworfene_beats: verworfene,
        nicht_konstant: residuen_rms > NICHT_KONSTANT_S || anteil > NICHT_KONSTANT_ANTEIL,
    };
    Some((grid, guete))
}

/// Vergibt jedem Zeitpunkt seine Beat-Nummer.
///
/// Gezählt wird über die Abstände zum Vorgänger, nicht über den Abstand zum
/// ersten Beat. Der Unterschied ist entscheidend: teilt man global durch den
/// geschätzten Abstand, läuft ein kleiner Schätzfehler über den ganzen Track auf —
/// 0,3 % daneben ergeben nach 200 Beats einen halben Beat Versatz, und die
/// Regression bestätigt anschliessend den falschen Startwert, statt ihn zu
/// korrigieren.
#[cfg(test)]
fn beat_nummern(t: &[f64], abstand: f64) -> Vec<f64> {
    let mut k = Vec::with_capacity(t.len());
    let mut laufend = 0.0f64;
    k.push(0.0);
    for paar in t.windows(2) {
        let schritte = ((paar[1] - paar[0]) / abstand).round().max(1.0);
        laufend += schritte;
        k.push(laufend);
    }
    k
}

/// Der Median der Abstände aufeinanderfolgender Zeitpunkte.
///
/// Bei gerader Anzahl der Mittelwert der beiden mittleren Werte. Einfach das obere
/// Element zu nehmen verzerrt den Schätzwert systematisch nach oben — bei
/// periodischem Zittern reicht das, um das Tempo um 2,4 % zu verfehlen.
#[cfg(test)]
fn median_abstand(t: &[f64]) -> Option<f64> {
    if t.len() < 2 {
        return None;
    }
    let mut d: Vec<f64> = t.windows(2).map(|p| p[1] - p[0]).collect();
    d.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = d.len();
    Some(if n % 2 == 1 {
        d[n / 2]
    } else {
        (d[n / 2 - 1] + d[n / 2]) / 2.0
    })
}

/// Lineare Regression `y = a·x + b` nach kleinsten Quadraten.
#[cfg(test)]
fn regression(x: &[f64], y: &[f64]) -> Option<(f64, f64)> {
    let n = x.len();
    if n < 2 || n != y.len() {
        return None;
    }
    let nf = n as f64;
    let sx: f64 = x.iter().sum();
    let sy: f64 = y.iter().sum();
    let sxy: f64 = x.iter().zip(y).map(|(a, b)| a * b).sum();
    let sxx: f64 = x.iter().map(|a| a * a).sum();
    let nenner = nf * sxx - sx * sx;
    if nenner.abs() < f64::EPSILON {
        return None;
    }
    let a = (nf * sxy - sx * sy) / nenner;
    let b = (sy - a * sx) / nf;
    Some((a, b))
}

#[cfg(test)]
fn rms(werte: &[f64]) -> f64 {
    if werte.is_empty() {
        return 0.0;
    }
    (werte.iter().map(|x| x * x).sum::<f64>() / werte.len() as f64).sqrt()
}

// Der Abbruch wird auch in den linearen Fitphasen abgefragt, beim Sortieren nur
// davor und danach.
fn pruefe_bei(
    i: usize,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<(), super::Abgebrochen> {
    if i.is_multiple_of(512) {
        super::pruefe_abbruch(soll_abbrechen)?;
    }
    Ok(())
}

pub(super) fn fitte_mit_abbruch(
    zeitpunkte: &[f64],
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Option<(Beatgrid, Guete)>, super::Abgebrochen> {
    super::pruefe_abbruch(soll_abbrechen)?;
    let gesamt = zeitpunkte.len();
    if gesamt < 3 {
        return Ok(None);
    }
    let mut t: Vec<f64> = zeitpunkte
        .iter()
        .copied()
        .enumerate()
        .filter_map(|(i, x)| {
            if let Err(e) = pruefe_bei(i, soll_abbrechen) {
                Some(Err(e))
            } else if x.is_finite() {
                Some(Ok(x))
            } else {
                None
            }
        })
        .collect::<Result<Vec<_>, super::Abgebrochen>>()?;
    super::pruefe_abbruch(soll_abbrechen)?;
    t.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    super::pruefe_abbruch(soll_abbrechen)?;
    if t.len() < 3 {
        return Ok(None);
    }
    let Some(abstand) = median_abstand_mit_abbruch(&t, soll_abbrechen)? else {
        return Ok(None);
    };
    if abstand <= 0.0 {
        return Ok(None);
    }
    let mut aktiv = t;
    let mut steigung = abstand;
    let mut achsenabschnitt = aktiv[0];
    let mut residuen_rms = 0.0;
    for _ in 0..ITERATIONEN {
        super::pruefe_abbruch(soll_abbrechen)?;
        let k = beat_nummern_mit_abbruch(&aktiv, steigung, soll_abbrechen)?;
        let Some((a, b)) = regression_mit_abbruch(&k, &aktiv, soll_abbrechen)? else {
            return Ok(None);
        };
        steigung = a;
        achsenabschnitt = b;
        let residuen: Vec<f64> = k
            .iter()
            .zip(aktiv.iter())
            .enumerate()
            .map(|(i, (&ki, &ti))| {
                pruefe_bei(i, soll_abbrechen)?;
                Ok(ti - (a * ki + b))
            })
            .collect::<Result<Vec<_>, super::Abgebrochen>>()?;
        residuen_rms = rms_mit_abbruch(&residuen, soll_abbrechen)?;
        let vorher = aktiv.len();
        let gefiltert: Vec<f64> = aktiv
            .iter()
            .zip(residuen.iter())
            .enumerate()
            .filter_map(|(i, (&ti, r))| {
                if let Err(e) = pruefe_bei(i, soll_abbrechen) {
                    Some(Err(e))
                } else if r.abs() <= AUSREISSER_S {
                    Some(Ok(ti))
                } else {
                    None
                }
            })
            .collect::<Result<Vec<_>, super::Abgebrochen>>()?;
        if gefiltert.len() < 3 {
            break;
        }
        aktiv = gefiltert;
        if aktiv.len() == vorher {
            break;
        }
    }
    if steigung <= 0.0 || !steigung.is_finite() || !achsenabschnitt.is_finite() {
        return Ok(None);
    }
    let grid = Beatgrid {
        anchor_s: achsenabschnitt,
        interval_s: steigung,
        beats_per_bar: 4,
        downbeat_index: 0,
    };
    let verworfene = gesamt.saturating_sub(aktiv.len());
    let anteil = if gesamt == 0 {
        0.0
    } else {
        verworfene as f64 / gesamt as f64
    };
    let guete = Guete {
        residuen_rms_s: residuen_rms,
        verwendete_beats: aktiv.len(),
        verworfene_beats: verworfene,
        nicht_konstant: residuen_rms > NICHT_KONSTANT_S || anteil > NICHT_KONSTANT_ANTEIL,
    };
    Ok(Some((grid, guete)))
}

fn beat_nummern_mit_abbruch(
    t: &[f64],
    abstand: f64,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Vec<f64>, super::Abgebrochen> {
    let mut k = Vec::with_capacity(t.len());
    let mut laufend = 0.0f64;
    k.push(0.0);
    for (i, paar) in t.windows(2).enumerate() {
        pruefe_bei(i, soll_abbrechen)?;
        let schritte = ((paar[1] - paar[0]) / abstand).round().max(1.0);
        laufend += schritte;
        k.push(laufend);
    }
    Ok(k)
}

fn median_abstand_mit_abbruch(
    t: &[f64],
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Option<f64>, super::Abgebrochen> {
    if t.len() < 2 {
        return Ok(None);
    }
    let mut d: Vec<f64> = t
        .windows(2)
        .enumerate()
        .map(|(i, p)| {
            pruefe_bei(i, soll_abbrechen)?;
            Ok(p[1] - p[0])
        })
        .collect::<Result<Vec<_>, super::Abgebrochen>>()?;
    super::pruefe_abbruch(soll_abbrechen)?;
    d.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    super::pruefe_abbruch(soll_abbrechen)?;
    let n = d.len();
    Ok(Some(if n % 2 == 1 {
        d[n / 2]
    } else {
        (d[n / 2 - 1] + d[n / 2]) / 2.0
    }))
}

fn regression_mit_abbruch(
    x: &[f64],
    y: &[f64],
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Option<(f64, f64)>, super::Abgebrochen> {
    let n = x.len();
    if n < 2 || n != y.len() {
        return Ok(None);
    }
    let nf = n as f64;
    // Result<Sum> bricht den Iterator ab; Sum behält Start und Summandenfolge.
    let sx: f64 = x
        .iter()
        .enumerate()
        .map(|(i, v)| {
            pruefe_bei(i, soll_abbrechen)?;
            Ok(v)
        })
        .sum::<Result<f64, super::Abgebrochen>>()?;
    let sy: f64 = y
        .iter()
        .enumerate()
        .map(|(i, v)| {
            pruefe_bei(i, soll_abbrechen)?;
            Ok(v)
        })
        .sum::<Result<f64, super::Abgebrochen>>()?;
    let sxy: f64 = x
        .iter()
        .zip(y)
        .enumerate()
        .map(|(i, (a, b))| {
            pruefe_bei(i, soll_abbrechen)?;
            Ok(a * b)
        })
        .sum::<Result<f64, super::Abgebrochen>>()?;
    let sxx: f64 = x
        .iter()
        .enumerate()
        .map(|(i, a)| {
            pruefe_bei(i, soll_abbrechen)?;
            Ok(a * a)
        })
        .sum::<Result<f64, super::Abgebrochen>>()?;
    let nenner = nf * sxx - sx * sx;
    if nenner.abs() < f64::EPSILON {
        return Ok(None);
    }
    let a = (nf * sxy - sx * sy) / nenner;
    let b = (sy - a * sx) / nf;
    Ok(Some((a, b)))
}

fn rms_mit_abbruch(
    werte: &[f64],
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<f64, super::Abgebrochen> {
    if werte.is_empty() {
        return Ok(0.0);
    }
    let summe = werte
        .iter()
        .enumerate()
        .map(|(i, x)| {
            pruefe_bei(i, soll_abbrechen)?;
            Ok(x * x)
        })
        .sum::<Result<f64, super::Abgebrochen>>()?;
    Ok((summe / werte.len() as f64).sqrt())
}

/// Ob zwei Tempo-Schätzungen sich um einen Oktavfaktor unterscheiden.
///
/// Eigene Prüfung statt eines Confidence-Werts aus einer Bibliothek: ein einzelner
/// Schwellwert markiert erfahrungsgemäss entweder alles oder nichts als unsicher.
pub fn oktav_verdacht(a: f64, b: f64) -> bool {
    if !a.is_finite() || !b.is_finite() || b <= 0.0 {
        return false;
    }
    let v = a / b;
    [2.0, 0.5, 1.5, 0.75].iter().any(|f| (v - f).abs() < 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fit_bits(alt: Option<(Beatgrid, Guete)>, neu: Option<(Beatgrid, Guete)>) {
        match (alt, neu) {
            (None, None) => {}
            (Some((a, qa)), Some((n, qn))) => {
                assert_eq!(n.anchor_s.to_bits(), a.anchor_s.to_bits());
                assert_eq!(n.interval_s.to_bits(), a.interval_s.to_bits());
                assert_eq!(n.beats_per_bar, a.beats_per_bar);
                assert_eq!(n.downbeat_index, a.downbeat_index);
                assert_eq!(qn.residuen_rms_s.to_bits(), qa.residuen_rms_s.to_bits());
                assert_eq!(qn.verwendete_beats, qa.verwendete_beats);
                assert_eq!(qn.verworfene_beats, qa.verworfene_beats);
                assert_eq!(qn.nicht_konstant, qa.nicht_konstant);
            }
            _ => panic!("Fit vorhanden/unbrauchbar verändert"),
        }
    }

    #[test]
    fn beatfit_false_bleibt_bitgleich_zum_original() {
        let mut gemischt = beats(174.0, 4096, -0.0, &[0.006, -0.004, 0.002]);
        gemischt[17] += 0.2;
        gemischt.push(f64::NAN);
        gemischt.push(f64::INFINITY);
        gemischt.reverse();
        let luecke: Vec<_> = beats(120.0, 200, 1.0, &[])
            .into_iter()
            .enumerate()
            .filter_map(|(i, t)| (!(20..25).contains(&i)).then_some(t))
            .collect();
        for t in [
            gemischt,
            luecke,
            beats(128.0, 60, 0.185, &[]),
            vec![],
            vec![1.0, 2.0],
            vec![1.0, 1.0, 1.0],
            vec![f64::NAN; 4],
        ] {
            fit_bits(
                fitte(&t),
                fitte_mit_abbruch(&t, &mut || false).expect("kein Abbruch"),
            );
        }
    }

    #[test]
    fn beatfit_stoppt_waehrend_der_inneren_eingangskopie() {
        let t = beats(128.0, 8192, 0.185, &[]);
        assert!(
            fitte(&t).is_some(),
            "das Original muss den Gegenfall vollständig rechnen"
        );
        let mut checks = 0;
        let neu = fitte_mit_abbruch(&t, &mut || {
            checks += 1;
            checks == 3
        });
        // Entry, Element 0, Element 512: der dritte Check ist wirklich in der Kopie.
        assert!(matches!(neu, Err(super::super::Abgebrochen)));
        assert_eq!(checks, 3);
    }

    #[test]
    fn fit_summen_bleiben_bitgleich_und_beobachten_inneren_stop() {
        let x: Vec<_> = (0..4096).map(|i| i as f64).collect();
        let y: Vec<_> = x.iter().map(|v| 0.47 * v + 0.185).collect();
        let a = regression(&x, &y).expect("Original");
        let n = regression_mit_abbruch(&x, &y, &mut || false)
            .unwrap()
            .unwrap();
        assert_eq!(n.0.to_bits(), a.0.to_bits());
        assert_eq!(n.1.to_bits(), a.1.to_bits());
        for v in [vec![], vec![-0.0; 4], vec![1e-15, -1e-15, -0.0, 0.0], y] {
            assert_eq!(
                rms_mit_abbruch(&v, &mut || false).unwrap().to_bits(),
                rms(&v).to_bits()
            );
        }
        let mut checks = 0;
        let stop = regression_mit_abbruch(&x, &x, &mut || {
            checks += 1;
            checks == 2
        });
        // Inneres sx: Index 0 und Index 512, noch vor sy/sxy/sxx.
        assert!(matches!(stop, Err(super::super::Abgebrochen)));
        assert_eq!(checks, 2);
    }

    /// Baut Beat-Zeitpunkte mit exaktem Tempo, optional mit Zittern.
    fn beats(bpm: f64, anzahl: usize, anker: f64, jitter: &[f64]) -> Vec<f64> {
        let d = 60.0 / bpm;
        (0..anzahl)
            .map(|i| {
                anker + i as f64 * d + jitter.get(i % jitter.len().max(1)).copied().unwrap_or(0.0)
            })
            .collect()
    }

    #[test]
    fn exaktes_raster_wird_exakt_zurueckgewonnen() {
        let t = beats(128.0, 60, 0.185, &[0.0]);
        let (g, q) = fitte(&t).expect("Fit");
        assert!((g.bpm() - 128.0).abs() < 1e-9, "BPM war {}", g.bpm());
        assert!(
            (g.anchor_s - 0.185).abs() < 1e-9,
            "Anker war {}",
            g.anchor_s
        );
        assert!(q.residuen_rms_s < 1e-9);
        assert!(!q.nicht_konstant);
        assert_eq!(q.verworfene_beats, 0);
    }

    #[test]
    fn zittern_mittelt_sich_heraus() {
        // ±6 ms Zittern auf 200 Beats. Der Fit muss das Tempo trotzdem auf
        // deutlich besser als 0,1 BPM treffen — genau dafür ist er da.
        let jitter = [0.006, -0.004, 0.002, -0.006, 0.005, -0.003];
        let t = beats(174.0, 200, 1.5, &jitter);
        let (g, q) = fitte(&t).expect("Fit");
        assert!((g.bpm() - 174.0).abs() < 0.05, "BPM war {}", g.bpm());
        assert!(q.residuen_rms_s < 0.01, "Restfehler {}", q.residuen_rms_s);
    }

    #[test]
    fn uebersprungene_beats_verschieben_das_tempo_nicht() {
        // Ein Detektor findet in einem leisen Break ein paar Beats nicht.
        // Die Lücke muss als Lücke erkannt werden, nicht als kürzerer Abstand.
        let voll = beats(120.0, 60, 0.0, &[0.0]);
        let mit_luecke: Vec<f64> = voll
            .iter()
            .enumerate()
            .filter(|(i, _)| !(20..25).contains(i))
            .map(|(_, &x)| x)
            .collect();
        let (g, _) = fitte(&mit_luecke).expect("Fit");
        assert!((g.bpm() - 120.0).abs() < 0.01, "BPM war {}", g.bpm());
    }

    #[test]
    fn median_bei_gerader_anzahl_nimmt_die_mitte() {
        assert!((median_abstand(&[0.0, 1.0, 3.0]).unwrap() - 1.5).abs() < 1e-12);
        assert!((median_abstand(&[0.0, 1.0, 2.0, 4.0]).unwrap() - 1.0).abs() < 1e-12);
    }

    #[test]
    fn ein_ausreisser_wird_verworfen() {
        let mut t = beats(120.0, 40, 0.0, &[0.0]);
        t[17] += 0.2; // ein Beat weit daneben
        let (g, q) = fitte(&t).expect("Fit");
        assert!((g.bpm() - 120.0).abs() < 0.01, "BPM war {}", g.bpm());
        assert!(q.verworfene_beats >= 1, "Ausreisser wurde nicht verworfen");
    }

    #[test]
    fn schwankendes_tempo_wird_als_solches_gemeldet() {
        // Beschleunigt kontinuierlich — ein konstantes Grid passt hier nicht.
        let mut t = Vec::new();
        let mut zeit = 0.0;
        let mut d = 0.5;
        for _ in 0..60 {
            t.push(zeit);
            zeit += d;
            d *= 0.995;
        }
        let (_, q) = fitte(&t).expect("Fit");
        assert!(
            q.nicht_konstant,
            "nicht erkannt: Restfehler {:.4} s, {} von {} Beats verworfen ({:.0} %)",
            q.residuen_rms_s,
            q.verworfene_beats,
            q.verwendete_beats + q.verworfene_beats,
            q.verwurfsanteil() * 100.0
        );
    }

    #[test]
    fn ein_sauberer_track_gilt_nicht_als_schwankend() {
        // Kontrolle zur Regel oben: ein einzelner Ausreisser unter 40 Beats
        // sind 2,5 % — das darf die Anzeige nicht als Tempowechsel melden.
        let mut t = beats(120.0, 40, 0.0, &[0.0]);
        t[17] += 0.2;
        let (_, q) = fitte(&t).expect("Fit");
        assert!(
            !q.nicht_konstant,
            "Verwurfsanteil {:.2}",
            q.verwurfsanteil()
        );
    }

    #[test]
    fn zu_wenige_beats_ergeben_nichts() {
        assert!(fitte(&[]).is_none());
        assert!(fitte(&[1.0]).is_none());
        assert!(fitte(&[1.0, 2.0]).is_none());
    }

    #[test]
    fn nan_wird_aussortiert_statt_zu_vergiften() {
        let mut t = beats(120.0, 20, 0.0, &[0.0]);
        t.push(f64::NAN);
        t.push(f64::INFINITY);
        let (g, _) = fitte(&t).expect("Fit");
        assert!((g.bpm() - 120.0).abs() < 0.01, "BPM war {}", g.bpm());
    }

    #[test]
    fn falten_bringt_jede_oktave_in_denselben_bereich() {
        for bpm in [43.5, 87.0, 174.0, 348.0] {
            let g = falte(bpm, FALT_UNTERGRENZE);
            assert!(
                (FALT_UNTERGRENZE..2.0 * FALT_UNTERGRENZE).contains(&g),
                "{bpm} wurde zu {g}"
            );
            assert!((g - 87.0).abs() < 1e-9, "{bpm} wurde zu {g}, erwartet 87");
        }
    }

    #[test]
    fn falten_entgleist_bei_unsinn_nicht() {
        for bpm in [0.0, -5.0, f64::NAN, f64::INFINITY] {
            let g = falte(bpm, FALT_UNTERGRENZE);
            assert!(g.is_finite(), "{bpm} ergab {g}");
        }
    }

    #[test]
    fn beat_index_darf_negativ_werden() {
        // Vor dem Anker liegt Beat -1, -2 … Das Grid gilt über den ganzen
        // Track, sonst rastet nichts in einem ruhigen Intro ein.
        let g = Beatgrid {
            anchor_s: 10.0,
            interval_s: 0.5,
            beats_per_bar: 4,
            downbeat_index: 0,
        };
        assert_eq!(g.naechster_beat(9.0), -2);
        assert!((g.zeit_von(-2) - 9.0).abs() < 1e-12);
        assert!((g.beat_bei(10.25) - 0.5).abs() < 1e-12);
    }

    #[test]
    fn downbeats_liegen_auf_jedem_vierten_beat() {
        let g = Beatgrid {
            anchor_s: 0.0,
            interval_s: 0.5,
            beats_per_bar: 4,
            downbeat_index: 2,
        };
        assert!(g.ist_downbeat(2));
        assert!(g.ist_downbeat(6));
        assert!(g.ist_downbeat(-2), "auch rückwärts");
        assert!(!g.ist_downbeat(3));
    }

    #[test]
    fn downbeat_s_faltet_in_den_ersten_takt() {
        // 128 bpm: Schlag 0,46875 s, Takt 1,875 s. Der Downbeat sitzt auf
        // Beat 2, also bei 0,9375 s - und das ist schon der erste ab null.
        let g = Beatgrid {
            anchor_s: 0.0,
            interval_s: 0.46875,
            beats_per_bar: 4,
            downbeat_index: 2,
        };
        let d = g.downbeat_s().expect("Grid hat ein Intervall");
        assert!((d - 0.9375).abs() < 1e-12, "{d}");

        // Derselbe Takt, aber der Anker liegt weit im Stück: 20,625 s sind
        // genau 11 Takte (11 · 1,875), die Eins liegt also wieder 0,9375 s
        // dahinter. Gefaltet muss dieselbe Zahl herauskommen - sonst
        // stünden für dasselbe Gitter zwei verschiedene Anker in der
        // Bibliothek.
        let weit = Beatgrid {
            anchor_s: 20.625,
            interval_s: 0.46875,
            beats_per_bar: 4,
            downbeat_index: 2,
        };
        let dw = weit.downbeat_s().expect("Grid hat ein Intervall");
        assert!((dw - 0.9375).abs() < 1e-9, "{dw}");

        // Und rückwärts: ein negativer Anker landet ebenfalls im ersten Takt.
        let vor = Beatgrid {
            anchor_s: -3.75,
            interval_s: 0.46875,
            beats_per_bar: 4,
            downbeat_index: 2,
        };
        let dv = vor.downbeat_s().expect("Grid hat ein Intervall");
        assert!(
            (0.0..1.875).contains(&dv),
            "{dv} liegt nicht im ersten Takt"
        );
        assert!((dv - 0.9375).abs() < 1e-9, "{dv}");
    }

    #[test]
    fn downbeat_s_ohne_intervall_ist_nichts() {
        // Die Kontrolle: Ohne Abstand gibt es kein Gitter, also auch keine Eins. Eine 0,0
        // hier wäre eine erfundene Stelle.
        let g = Beatgrid {
            anchor_s: 1.0,
            interval_s: 0.0,
            beats_per_bar: 4,
            downbeat_index: 0,
        };
        assert_eq!(g.downbeat_s(), None);
    }

    #[test]
    fn bpm_von_null_stuerzt_nicht_ab() {
        let g = Beatgrid {
            anchor_s: 0.0,
            interval_s: 0.0,
            beats_per_bar: 4,
            downbeat_index: 0,
        };
        assert_eq!(g.bpm(), 0.0);
        assert_eq!(g.beat_bei(5.0), 0.0);
    }

    #[test]
    fn oktav_verdacht_erkennt_die_ueblichen_faktoren() {
        assert!(oktav_verdacht(174.0, 87.0), "Faktor 2");
        assert!(oktav_verdacht(87.0, 174.0), "Faktor 0,5");
        assert!(oktav_verdacht(180.0, 120.0), "Faktor 1,5 (Dreiertakt)");
        assert!(!oktav_verdacht(128.0, 128.0), "gleich ist kein Verdacht");
        assert!(!oktav_verdacht(128.0, 0.0), "Division durch null");
    }

    #[test]
    fn kandidaten_sind_die_nachbaroktaven() {
        let [halb, doppelt] = oktav_kandidaten(128.0);
        assert!((halb - 64.0).abs() < 1e-12);
        assert!((doppelt - 256.0).abs() < 1e-12);
    }

    #[test]
    fn grid_ist_klein_genug_fuer_den_ringbuffer() {
        // Muss als Copy-Struct in den Callback passen, ohne dort zu allozieren.
        assert!(
            size_of::<Beatgrid>() <= 32,
            "{} Byte",
            size_of::<Beatgrid>()
        );
    }
}
