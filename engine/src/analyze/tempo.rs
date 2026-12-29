//! Tempo-Schätzung und Beat-Verfolgung auf einer Onset-Kurve.
//!
//! Analyse-Pfad. Offline, nie im Callback.
//!
//! Zwei Schritte, beide auf derselben Eingabe — einer Kurve, die je Frame sagt, wie
//! sehr sich das Klangbild gerade geändert hat: erst das Tempo (Autokorrelation),
//! dann die Beat-Folge (dynamische Programmierung).

/// Erwartetes Tempo, um das der Prior liegt. Deckt House und Techno ab.
pub const START_BPM: f64 = 125.0;

/// Breite des Priors in Oktaven. 0,5 heisst: eine halbe Oktave gilt als normal.
pub const STD_BPM: f64 = 0.5;

/// Untere und obere Grenze der Suche.
pub const MIN_BPM: f64 = 60.0;
pub const MAX_BPM: f64 = 200.0;

/// Klein heisst: der Tracker folgt jedem lauten Ausschlag und wird unruhig.
/// Gross heisst: er hält stur das Tempo und verpasst echte Wechsel. 100 ist
/// der eingeführte Wert.
const STRAFFHEIT: f64 = 100.0;

/// Ab welcher `staerke` ein Tempo als belegt gilt.
///
/// Geometrisch mittig zwischen zwei Enden: weisses Rauschen kommt auf 0,019, die
/// schwaechste der acht Beat-Dateien auf 0,705. `sqrt(0,019 · 0,705) = 0,116`,
/// aufgerundet auf 0,12 — das sind 6,3-fache Reserve nach unten und 5,9-fache nach
/// oben.
pub const MIN_STAERKE: f64 = 0.12;

/// Verhaeltnisse zum gewaehlten Beat-Abstand, die dasselbe Raster meinen.
///
/// Die Autokorrelation eines Takts hat nicht einen Gipfel, sondern eine ganze
/// Familie: beim halben, doppelten, dreifachen Abstand ebenso. Wer den Vorsprung
/// des Gipfels messen will, darf ihn nicht gegen seine eigenen Verwandten messen —
/// sonst waere jeder saubere Takt sein eigener bester Konkurrent.
const RASTER_VERHAELTNISSE: [f64; 9] = [0.25, 1.0 / 3.0, 0.5, 2.0 / 3.0, 1.0, 1.5, 2.0, 3.0, 4.0];

/// Wie weit ein Verhaeltnis danebenliegen darf und noch als verwandt gilt.
///
/// Absolut in Verhaeltniseinheiten: Bei 120 BPM und 11,61 ms Hop ist ein
/// Beat 43 Frames lang, 0,12 sind also gut fuenf Frames um das Vielfache
/// herum. Ein Autokorrelationsgipfel ist etwa so breit wie der Anschlag,
/// der ihn erzeugt.
const RASTER_TOLERANZ: f64 = 0.12;

/// Die Tempo-Schätzung samt ihrer Nachbaroktaven.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tempo {
    /// Das geschätzte Tempo in Schlägen pro Minute.
    pub bpm: f64,
    /// Der Beweis fuer einen Takt, 0…1 — siehe [`MIN_STAERKE`].
    ///
    /// Der Vorsprung des gewaehlten Gipfels vor dem besten Gipfel, der
    /// nicht zu seinem Raster gehoert, gemessen in Einheiten der
    /// Kurvenvarianz. Null heisst: Es gibt keinen ausgezeichneten Abstand,
    /// in dem sich etwas wiederholt.
    pub staerke: f64,
}

/// Schätzt das Tempo aus einer Onset-Kurve.
///
/// `hop_s` ist der Abstand zweier Kurvenwerte in Sekunden.
///
/// Der Prior ist der Grund, warum das überhaupt funktioniert: die Autokorrelation
/// hat bei jedem Vielfachen und Teiler des Tempos einen Gipfel, und ohne Vorwissen
/// ist keiner davon ausgezeichnet.
#[cfg(test)]
pub fn schaetze(onset: &[f32], hop_s: f64) -> Option<Tempo> {
    if onset.len() < 16 || hop_s <= 0.0 {
        return None;
    }

    // Mittelwert abziehen: sonst dominiert der Gleichanteil jede Autokorrelation.
    let mittel = onset.iter().map(|&x| f64::from(x)).sum::<f64>() / onset.len() as f64;
    let zentriert: Vec<f64> = onset.iter().map(|&x| f64::from(x) - mittel).collect();

    let lag_min = (60.0 / (MAX_BPM * hop_s)).floor().max(1.0) as usize;
    let lag_max = (60.0 / (MIN_BPM * hop_s)).ceil() as usize;
    let lag_max = lag_max.min(zentriert.len() / 2);
    if lag_max <= lag_min {
        return None;
    }

    // Die Autokorrelation bei Lag 0 ist die Varianz der Kurve. Sie ist der
    // Massstab, in dem der Vorsprung des Gipfels gemessen wird — ohne ihn
    // haenge die Zahl an der Lautstaerke des Materials.
    let ac0 = zentriert.iter().map(|x| x * x).sum::<f64>() / zentriert.len() as f64;

    let mut bestes: Option<(f64, f64, usize)> = None;
    let mut ac_kurve: Vec<f64> = Vec::with_capacity(lag_max - lag_min + 1);

    for lag in lag_min..=lag_max {
        let mut summe = 0.0;
        for n in 0..(zentriert.len() - lag) {
            summe += zentriert[n] * zentriert[n + lag];
        }
        // Auf die Zahl der Summanden beziehen, sonst gewinnt immer der
        // kleinste Lag, weil er die meisten Summanden hat.
        let ac = summe / (zentriert.len() - lag) as f64;
        ac_kurve.push(ac);

        let bpm = 60.0 / (lag as f64 * hop_s);
        let prior = -0.5 * ((bpm.log2() - START_BPM.log2()) / STD_BPM).powi(2);
        // log1p hält die Bewertung auch bei sehr kleinen Werten endlich.
        let bewertung = (1.0 + 1e6 * ac.max(0.0)).ln() + prior;

        if bestes.is_none_or(|(b, _, _)| bewertung > b) {
            bestes = Some((bewertung, bpm, lag));
        }
    }

    let (_, bpm, best_lag) = bestes?;
    Some(Tempo {
        bpm,
        staerke: beweis(&ac_kurve, lag_min, best_lag, ac0),
    })
}

pub(super) fn schaetze_mit_abbruch(
    onset: &[f32],
    hop_s: f64,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Option<Tempo>, super::Abgebrochen> {
    if onset.len() < 16 || hop_s <= 0.0 {
        return Ok(None);
    }

    // Mittelwert abziehen: sonst dominiert der Gleichanteil jede Autokorrelation.
    let mittel = onset.iter().map(|&x| f64::from(x)).sum::<f64>() / onset.len() as f64;
    let zentriert: Vec<f64> = onset.iter().map(|&x| f64::from(x) - mittel).collect();

    let lag_min = (60.0 / (MAX_BPM * hop_s)).floor().max(1.0) as usize;
    let lag_max = (60.0 / (MIN_BPM * hop_s)).ceil() as usize;
    let lag_max = lag_max.min(zentriert.len() / 2);
    if lag_max <= lag_min {
        return Ok(None);
    }

    // Die Autokorrelation bei Lag 0 ist die Varianz der Kurve. Sie ist der
    // Massstab, in dem der Vorsprung des Gipfels gemessen wird — ohne ihn
    // haenge die Zahl an der Lautstaerke des Materials.
    let ac0 = zentriert.iter().map(|x| x * x).sum::<f64>() / zentriert.len() as f64;

    let mut bestes: Option<(f64, f64, usize)> = None;
    let mut ac_kurve: Vec<f64> = Vec::with_capacity(lag_max - lag_min + 1);

    for lag in lag_min..=lag_max {
        super::pruefe_abbruch(soll_abbrechen)?;
        let mut summe = 0.0;
        for n in 0..(zentriert.len() - lag) {
            if n % 4096 == 0 {
                super::pruefe_abbruch(soll_abbrechen)?;
            }
            summe += zentriert[n] * zentriert[n + lag];
        }
        // Auf die Zahl der Summanden beziehen, sonst gewinnt immer der
        // kleinste Lag, weil er die meisten Summanden hat.
        let ac = summe / (zentriert.len() - lag) as f64;
        ac_kurve.push(ac);

        let bpm = 60.0 / (lag as f64 * hop_s);
        let prior = -0.5 * ((bpm.log2() - START_BPM.log2()) / STD_BPM).powi(2);
        // log1p hält die Bewertung auch bei sehr kleinen Werten endlich.
        let bewertung = (1.0 + 1e6 * ac.max(0.0)).ln() + prior;

        if bestes.is_none_or(|(b, _, _)| bewertung > b) {
            bestes = Some((bewertung, bpm, lag));
        }
    }

    let Some((_, bpm, best_lag)) = bestes else {
        return Ok(None);
    };
    Ok(Some(Tempo {
        bpm,
        staerke: beweis(&ac_kurve, lag_min, best_lag, ac0),
    }))
}

/// Wie stark der gewaehlte Gipfel belegt ist, dass es einen Takt gibt.
///
/// Der Vorsprung vor dem besten fremden Gipfel, gemessen in Einheiten
/// der Kurvenvarianz `ac0`:
///
/// ```text
/// staerke = clamp((AC[bester Lag] - max{AC[l] : l nicht verwandt}) / AC[0], 0, 1)
/// verwandt: |l/bester Lag - f| < 0,12 fuer f aus {1/4, 1/3, 1/2, 2/3, 1, 3/2, 2, 3, 4}
/// ```
///
/// Warum nicht die Gipfelhoehe selbst: Der beste Gipfel ist meistens das
/// Rohmaximum, der Quotient also fast immer 1.
fn beweis(ac: &[f64], lag_min: usize, best_lag: usize, ac0: f64) -> f64 {
    // Eine Kurve ohne jede Schwankung — digitale Stille. Kein Massstab,
    // kein Beweis.
    if ac0.is_nan() || ac0 <= 0.0 || best_lag < lag_min {
        return 0.0;
    }
    let Some(&gipfel) = ac.get(best_lag - lag_min) else {
        return 0.0;
    };

    let mut fremd = f64::NEG_INFINITY;
    for (i, &wert) in ac.iter().enumerate() {
        let q = (lag_min + i) as f64 / best_lag as f64;
        let verwandt = RASTER_VERHAELTNISSE
            .iter()
            .any(|f| (q - f).abs() < RASTER_TOLERANZ);
        if !verwandt && wert > fremd {
            fremd = wert;
        }
    }

    // Kein einziger fremder Abstand im Suchbereich — dann gibt es nichts
    // zu vergleichen, und ohne Vergleich keinen Beweis. Kommt bei einer
    // sehr kurzen Kurve vor, wo der Suchbereich auf wenige Lags schrumpft.
    if !fremd.is_finite() {
        return 0.0;
    }
    ((gipfel - fremd) / ac0).clamp(0.0, 1.0)
}

/// Sucht die Beat-Folge zu einem gegebenen Tempo.
///
/// Dynamische Programmierung über die ganze Kurve: für jeden Frame wird die
/// beste Vorgängerwahl gemerkt, am Ende einmal rückwärts verfolgt. Das findet
/// die global beste Folge, nicht nur lokal die lautesten Stellen — deshalb
/// stolpert es nicht über eine einzelne laute Snare zwischen zwei Beats.
#[cfg(test)]
pub fn verfolge(onset: &[f32], hop_s: f64, bpm: f64) -> Vec<usize> {
    let n = onset.len();
    if n < 4 || hop_s <= 0.0 || !bpm.is_finite() || bpm <= 0.0 {
        return Vec::new();
    }
    let periode = 60.0 / (bpm * hop_s);
    if !periode.is_finite() || periode < 1.0 {
        return Vec::new();
    }

    // Kurve auf 0…1 bringen, damit Straffheit und Ausschlag vergleichbar sind.
    let spitze = onset.iter().fold(0.0f32, |m, &x| m.max(x.abs()));
    let norm: Vec<f64> = if spitze > 0.0 {
        onset.iter().map(|&x| f64::from(x / spitze)).collect()
    } else {
        vec![0.0; n]
    };

    let mut punkte = vec![f64::NEG_INFINITY; n];
    let mut vorgaenger = vec![usize::MAX; n];

    // Suchfenster um die erwartete Periode: von der halben bis zur doppelten.
    let von = (periode * 0.5).round().max(1.0) as usize;
    let bis = (periode * 2.0).round() as usize;

    for t in 0..n {
        let mut bester = f64::NEG_INFINITY;
        let mut bester_index = usize::MAX;

        // Kein Vorgänger möglich: das ist ein Startpunkt.
        if t < von {
            punkte[t] = norm[t];
            continue;
        }

        let untergrenze = t.saturating_sub(bis);
        let obergrenze = t - von;
        for (versatz, &p_v) in punkte[untergrenze..=obergrenze].iter().enumerate() {
            if p_v == f64::NEG_INFINITY {
                continue;
            }
            let v = untergrenze + versatz;
            let abstand = (t - v) as f64;
            // Straffe: quadratischer Logarithmus des Verhältnisses. Symmetrisch
            // in dem Sinn, dass halbe und doppelte Periode gleich teuer sind.
            let strafe = STRAFFHEIT * (abstand / periode).ln().powi(2);
            let wert = p_v - strafe;
            if wert > bester {
                bester = wert;
                bester_index = v;
            }
        }

        if bester_index == usize::MAX {
            punkte[t] = norm[t];
        } else {
            punkte[t] = norm[t] + bester;
            vorgaenger[t] = bester_index;
        }
    }

    // Den besten Endpunkt im letzten Periodenfenster suchen.
    let ab = n.saturating_sub(bis.max(1));
    let mut ende = ab;
    let mut bestwert = f64::NEG_INFINITY;
    for (t, &p) in punkte.iter().enumerate().skip(ab) {
        if p > bestwert {
            bestwert = p;
            ende = t;
        }
    }

    let mut folge = Vec::new();
    let mut t = ende;
    // Feste Obergrenze: die Kette kann nicht länger sein als die Kurve.
    for _ in 0..n {
        folge.push(t);
        let v = vorgaenger[t];
        if v == usize::MAX {
            break;
        }
        t = v;
    }
    folge.reverse();
    folge
}

pub(super) fn verfolge_mit_abbruch(
    onset: &[f32],
    hop_s: f64,
    bpm: f64,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Vec<usize>, super::Abgebrochen> {
    let n = onset.len();
    if n < 4 || hop_s <= 0.0 || !bpm.is_finite() || bpm <= 0.0 {
        return Ok(Vec::new());
    }
    let periode = 60.0 / (bpm * hop_s);
    if !periode.is_finite() || periode < 1.0 {
        return Ok(Vec::new());
    }

    // Kurve auf 0…1 bringen, damit Straffheit und Ausschlag vergleichbar sind.
    let spitze = onset.iter().fold(0.0f32, |m, &x| m.max(x.abs()));
    let norm: Vec<f64> = if spitze > 0.0 {
        onset.iter().map(|&x| f64::from(x / spitze)).collect()
    } else {
        vec![0.0; n]
    };

    let mut punkte = vec![f64::NEG_INFINITY; n];
    let mut vorgaenger = vec![usize::MAX; n];

    // Suchfenster um die erwartete Periode: von der halben bis zur doppelten.
    let von = (periode * 0.5).round().max(1.0) as usize;
    let bis = (periode * 2.0).round() as usize;

    for t in 0..n {
        super::pruefe_abbruch(soll_abbrechen)?;
        let mut bester = f64::NEG_INFINITY;
        let mut bester_index = usize::MAX;

        // Kein Vorgänger möglich: das ist ein Startpunkt.
        if t < von {
            punkte[t] = norm[t];
            continue;
        }

        let untergrenze = t.saturating_sub(bis);
        let obergrenze = t - von;
        for (versatz, &p_v) in punkte[untergrenze..=obergrenze].iter().enumerate() {
            if p_v == f64::NEG_INFINITY {
                continue;
            }
            let v = untergrenze + versatz;
            let abstand = (t - v) as f64;
            // Straffe: quadratischer Logarithmus des Verhältnisses. Symmetrisch
            // in dem Sinn, dass halbe und doppelte Periode gleich teuer sind.
            let strafe = STRAFFHEIT * (abstand / periode).ln().powi(2);
            let wert = p_v - strafe;
            if wert > bester {
                bester = wert;
                bester_index = v;
            }
        }

        if bester_index == usize::MAX {
            punkte[t] = norm[t];
        } else {
            punkte[t] = norm[t] + bester;
            vorgaenger[t] = bester_index;
        }
    }

    // Den besten Endpunkt im letzten Periodenfenster suchen.
    let ab = n.saturating_sub(bis.max(1));
    let mut ende = ab;
    let mut bestwert = f64::NEG_INFINITY;
    for (t, &p) in punkte.iter().enumerate().skip(ab) {
        if p > bestwert {
            bestwert = p;
            ende = t;
        }
    }

    let mut folge = Vec::new();
    let mut t = ende;
    // Feste Obergrenze: die Kette kann nicht länger sein als die Kurve.
    for _ in 0..n {
        super::pruefe_abbruch(soll_abbrechen)?;
        folge.push(t);
        let v = vorgaenger[t];
        if v == usize::MAX {
            break;
        }
        t = v;
    }
    folge.reverse();
    Ok(folge)
}

/// Rechnet Frame-Indizes in Sekunden um.
#[cfg(test)]
pub fn frames_zu_sekunden(frames: &[usize], hop_s: f64) -> Vec<f64> {
    frames.iter().map(|&f| f as f64 * hop_s).collect()
}

/// Dieselbe Umrechnung mit dem Abbruchschein des Analyseworkers.
pub(super) fn frames_zu_sekunden_mit_abbruch(
    frames: &[usize],
    hop_s: f64,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Vec<f64>, super::Abgebrochen> {
    super::pruefe_abbruch(soll_abbrechen)?;
    let mut zeiten = Vec::with_capacity(frames.len());
    for (i, &f) in frames.iter().enumerate() {
        if i != 0 && i % 4096 == 0 {
            super::pruefe_abbruch(soll_abbrechen)?;
        }
        zeiten.push(f as f64 * hop_s);
    }
    Ok(zeiten)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_sekunden_beobachtet_cancel_in_der_echten_umrechnung() {
        let n = (crate::ressourcen::wellenfenster::ANALYSE_FENSTER_FRAMES_MAX as usize)
            .div_ceil(super::super::onset::HOP);
        assert_eq!(n, 8438, "der gebundene produktive Mengenrahmen");
        let frames: Vec<_> = (0..n).collect();
        // Die Rechnung ohne Abbruchschein beendet die ganze Konvertierung.
        let alt = frames_zu_sekunden(&frames, HOP_S);
        assert_eq!(alt.len(), n);
        for nach_check in [2, 3] {
            let mut checks = 0;
            let neu = frames_zu_sekunden_mit_abbruch(&frames, HOP_S, &mut || {
                checks += 1;
                checks == nach_check
            });
            assert_eq!(neu, Err(super::super::Abgebrochen));
            assert_eq!(checks, nach_check);
        }
    }

    #[test]
    fn frames_sekunden_entry_cancel_gilt_auch_fuer_leere_eingabe() {
        for frames in [&[][..], &[0, 1, 512][..]] {
            let mut checks = 0;
            assert_eq!(
                frames_zu_sekunden_mit_abbruch(frames, HOP_S, &mut || {
                    checks += 1;
                    true
                }),
                Err(super::super::Abgebrochen)
            );
            assert_eq!(checks, 1, "Abbruch vor der Ergebnisallokation");
            assert_eq!(frames_zu_sekunden(frames, HOP_S).len(), frames.len());
        }
    }

    #[test]
    fn frames_sekunden_false_ist_bis_zur_produktgrenze_bitgleich() {
        let n = (crate::ressourcen::wellenfenster::ANALYSE_FENSTER_FRAMES_MAX as usize)
            .div_ceil(super::super::onset::HOP);
        for laenge in [0, 1, 4095, 4096, 4097, 8192, n] {
            let frames: Vec<_> = (0..laenge).collect();
            for hop_s in [512.0 / 44_100.0, 512.0 / 48_000.0] {
                let alt = frames_zu_sekunden(&frames, hop_s);
                let mut checks = 0;
                let neu = frames_zu_sekunden_mit_abbruch(&frames, hop_s, &mut || {
                    checks += 1;
                    false
                })
                .unwrap();
                assert_eq!(
                    neu.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
                    alt.iter().map(|x| x.to_bits()).collect::<Vec<_>>()
                );
                assert_eq!(checks, 1 + laenge.saturating_sub(1) / 4096);
            }
        }
    }

    #[test]
    fn frames_sekunden_false_bewahrt_cast_und_ieee_sonderwerte() {
        let frames = [0, 1, 512, usize::MAX / 2, usize::MAX];
        for hop_s in [
            0.0,
            -0.0,
            f64::MIN_POSITIVE,
            f64::from_bits(1),
            f64::MAX,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::from_bits(0x7ff8_0000_0000_0123),
        ] {
            let alt = frames_zu_sekunden(&frames, hop_s);
            let neu = frames_zu_sekunden_mit_abbruch(&frames, hop_s, &mut || false).unwrap();
            assert_eq!(
                neu.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
                alt.iter().map(|x| x.to_bits()).collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn tempo_cancel_nach_einem_lag_und_einem_dp_frame() {
        let k = kurve(128.0, 10.0, 1.0, 0.02);
        let mut checks = 0;
        let abbruch = schaetze_mit_abbruch(&k, HOP_S, &mut || {
            checks += 1;
            checks == 3
        });
        assert_eq!(abbruch, Err(super::super::Abgebrochen));
        assert_eq!(
            checks, 3,
            "erster Lag voll gerechnet, zweiter Lag abgebrochen"
        );
        let mut checks = 0;
        assert_eq!(
            verfolge_mit_abbruch(&k, HOP_S, 128.0, &mut || {
                checks += 1;
                checks == 3
            }),
            Err(super::super::Abgebrochen)
        );
        assert_eq!(checks, 3);
        assert_eq!(
            schaetze_mit_abbruch(&k, HOP_S, &mut || false).unwrap(),
            schaetze(&k, HOP_S)
        );
        assert_eq!(
            verfolge_mit_abbruch(&k, HOP_S, 128.0, &mut || false).unwrap(),
            verfolge(&k, HOP_S, 128.0)
        );
    }

    const HOP_S: f64 = 512.0 / 44_100.0; // 11,61 ms

    /// Baut eine Onset-Kurve mit Spitzen im gegebenen Tempo.
    fn kurve(bpm: f64, sekunden: f64, spitzenwert: f32, grundrauschen: f32) -> Vec<f32> {
        let n = (sekunden / HOP_S) as usize;
        let periode = 60.0 / (bpm * HOP_S);
        let mut k = vec![grundrauschen; n];
        let mut i = 0.0;
        while (i * periode) < n as f64 {
            let pos = (i * periode).round() as usize;
            if pos < n {
                k[pos] = spitzenwert;
            }
            i += 1.0;
        }
        k
    }

    #[test]
    fn tempo_wird_aus_der_kurve_erkannt() {
        for soll in [90.0, 120.0, 128.0, 140.0] {
            let k = kurve(soll, 30.0, 1.0, 0.02);
            let t = schaetze(&k, HOP_S).expect("Schätzung");
            // Die Frame-Auflösung begrenzt die Genauigkeit: bei 128 BPM sind
            // das 40,4 Frames je Beat, ein Frame daneben sind 2,5 %.
            let toleranz = soll * 0.03;
            assert!(
                (t.bpm - soll).abs() < toleranz,
                "{soll} BPM wurde als {:.2} erkannt",
                t.bpm
            );
        }
    }

    #[test]
    fn leere_oder_zu_kurze_kurve_ergibt_nichts() {
        assert!(schaetze(&[], HOP_S).is_none());
        assert!(schaetze(&[1.0; 8], HOP_S).is_none());
        assert!(schaetze(&[1.0; 100], 0.0).is_none(), "hop_s 0 ist unsinnig");
    }

    #[test]
    fn stille_kurve_stuerzt_nicht_ab() {
        let t = schaetze(&[0.0; 500], HOP_S);
        // Ein Ergebnis darf kommen, aber es muss endlich sein.
        if let Some(t) = t {
            assert!(t.bpm.is_finite() && t.bpm > 0.0);
            assert!(t.staerke.is_finite());
        }
    }

    #[test]
    fn beats_landen_auf_den_spitzen() {
        let bpm = 120.0;
        let k = kurve(bpm, 20.0, 1.0, 0.01);
        let frames = verfolge(&k, HOP_S, bpm);
        assert!(frames.len() > 30, "nur {} Beats gefunden", frames.len());

        let periode = 60.0 / (bpm * HOP_S);
        for paar in frames.windows(2) {
            let abstand = (paar[1] - paar[0]) as f64;
            assert!(
                (abstand - periode).abs() <= 1.5,
                "Abstand {abstand} statt {periode}"
            );
        }
        // Jeder gefundene Beat muss auf einer Spitze sitzen, nicht daneben.
        let treffer = frames.iter().filter(|&&f| k[f] > 0.5).count();
        assert!(
            treffer * 10 >= frames.len() * 9,
            "nur {treffer} von {} Beats auf einer Spitze",
            frames.len()
        );
    }

    #[test]
    fn eine_laute_stoerung_bringt_das_raster_nicht_aus_dem_takt() {
        // Genau dafür ist die dynamische Programmierung da: eine einzelne
        // laute Stelle zwischen zwei Beats darf die Folge nicht verbiegen.
        let bpm = 128.0;
        let mut k = kurve(bpm, 20.0, 1.0, 0.01);
        let periode = 60.0 / (bpm * HOP_S);
        let stoerung = (periode * 10.5).round() as usize;
        k[stoerung] = 1.0;

        let frames = verfolge(&k, HOP_S, bpm);
        let abstaende: Vec<f64> = frames.windows(2).map(|p| (p[1] - p[0]) as f64).collect();
        let schlimmster = abstaende
            .iter()
            .map(|a| (a - periode).abs())
            .fold(0.0f64, f64::max);
        assert!(
            schlimmster <= 1.5,
            "grösste Abweichung {schlimmster} Frames"
        );
        assert!(
            !frames.contains(&stoerung),
            "die Störung wurde als Beat genommen"
        );
    }

    #[test]
    fn verfolgen_mit_unsinnigen_werten_gibt_leer_zurueck() {
        let k = kurve(120.0, 5.0, 1.0, 0.0);
        assert!(verfolge(&k, HOP_S, 0.0).is_empty());
        assert!(verfolge(&k, HOP_S, f64::NAN).is_empty());
        assert!(verfolge(&k, 0.0, 120.0).is_empty());
        assert!(verfolge(&[], HOP_S, 120.0).is_empty());
    }

    #[test]
    fn ganze_kette_liefert_ein_sauberes_grid() {
        // Der eigentliche Zweck: Kurve rein, Beatgrid raus.
        use super::super::beatgrid;
        let soll = 128.0;
        let k = kurve(soll, 60.0, 1.0, 0.02);
        let t = schaetze(&k, HOP_S).expect("Tempo");
        let frames = verfolge(&k, HOP_S, t.bpm);
        let zeiten = frames_zu_sekunden(&frames, HOP_S);
        let (grid, guete) = beatgrid::fitte(&zeiten).expect("Grid");

        // Nach dem Fit muss das Tempo deutlich genauer sein als die reine
        // Frame-Auflösung — das ist der ganze Sinn der Regression.
        assert!(
            (grid.bpm() - soll).abs() < 0.5,
            "Grid-BPM {:.3} statt {soll} (Schätzung war {:.3})",
            grid.bpm(),
            t.bpm
        );
        assert!(!guete.nicht_konstant, "sollte als konstant gelten");
        assert!(
            guete.verwendete_beats > 100,
            "{} Beats",
            guete.verwendete_beats
        );
    }
}
