//! Onset-Kurve: wo im Track ändert sich das Klangbild?
//!
//! Analyse-Pfad. Offline, nie im Callback.
//!
//! Das Verfahren ist Spectral Flux über eine Filterbank: Für jedes von neun
//! Oktavbändern wird die Energie je Zeitfenster gemessen, logarithmisch gestaucht
//! und mit dem Wert von vor zwei Fenstern verglichen. Nur der Anstieg zählt — ein
//! Ton, der leiser wird, ist kein Onset.

use crate::audio::dsp::{Svf, SvfKoeffizienten};
use crate::decode::TrackPuffer;

/// Frames je Analysefenster. Bei 44,1 kHz sind das 11,61 ms.
pub const HOP: usize = 512;

/// Mittenfrequenzen der Bänder, oktavweise.
///
/// Unten der Kick, oben die Hi-Hat. Alles darüber trägt zur Beat-Erkennung
/// kaum noch bei und würde nur Rauschen einsammeln.
const BAENDER_HZ: [f32; 9] = [
    40.0, 80.0, 160.0, 320.0, 640.0, 1280.0, 2560.0, 5120.0, 10240.0,
];

/// Güte für Oktavbandbreite: `1/(2^0,5 − 2^−0,5)`, also genau √2.
const Q_OKTAVE: f32 = std::f32::consts::SQRT_2;

/// Stauchung der Bandenergie: `log(1 + γ·E)`.
///
/// Ohne die Stauchung bestimmt allein der Bass die Kurve — er trägt die meiste
/// Energie. Mit ihr zählt ein Hi-Hat-Einsatz genauso viel wie ein Kick.
const GAMMA: f32 = 5000.0;

/// Um wie viele Fenster zurückgeschaut wird.
///
/// Zwei statt eins ist der SuperFlux-Kniff: bei Vibrato oder gleitender Tonhöhe
/// erzeugt ein Vergleich mit dem direkten Vorgänger dauernd kleine Scheinanstiege.
const RUECKBLICK: usize = 2;

/// Wie oft der Filterzustand in der Offline-Schleife gesäubert wird.
///
/// Subnormale Zahlen kosten je nach CPU ein Vielfaches an Rechenzeit — die Analyse
/// würde ausgerechnet bei leiser Musik zäh. FTZ/DAZ wäre der schnellere Weg und ist
/// laut Rust-Doku Undefined Behavior; deshalb der ausdrückliche Clamp.
const SAEUBERN_ALLE: usize = 4096;

/// Die fertige Onset-Kurve.
#[derive(Debug, Clone)]
pub struct Onsetkurve {
    /// Ein Wert je Fenster, nie negativ.
    pub werte: Vec<f32>,
    /// Abstand zweier Werte in Sekunden.
    pub hop_s: f64,
}

// ── Die Spitzenauswahl
//
// Die Kurve sagt, *wie stark* sich das Klangbild ändert. Sie sagt nicht, *wo ein
// Anschlag ist* — dafür braucht es eine Auswahl mit gleitender Schwelle.

/// Halbe Breite des Fensters für das lokale Maximum, in Fenstern.
///
/// ±3 sind 34,8 ms bei 44,1 kHz — die Grössenordnung, in der ein Anschlag seine
/// Energie abgibt. Enger zerfällt ein Kick in zwei Spitzen, weiter verschluckt die
/// zweite Hälfte eines Flams.
const SPITZE_UMGEBUNG: usize = 3;

/// Länge des gleitenden Fensters für Median und MAD, in Sekunden.
///
/// In Sekunden und nicht in Fenstern: Bei 48 kHz ist ein Fenster 10,67 ms
/// statt 11,61 ms, und eine feste Fensterzahl wäre dort eine andere Zeit.
const SCHWELLE_FENSTER_S: f64 = 0.5;

/// Faktor vor der mittleren absoluten Abweichung.
///
/// Für normalverteiltes Rauschen ist `MAD ≈ 0,6745·σ`; `3·MAD` sind damit
/// rund `2·σ` über dem Median — die übliche robuste Ausreisserregel.
const K_MAD: f32 = 3.0;

/// Untergrenze der Schwelle — der Anstieg, ab dem ein Anschlag einer ist.
///
/// Sie ist absolut und darf es sein, weil die Kurve selbst schon logarithmisch
/// ist: Für `γ·E ≫ 1` ist `ln(1+γE)` gleich `ln(E)`, ein Kurvenwert ist also die
/// Summe der Verhältnisse `ln(E_neu/E_alt)` über die neun Bänder. `1,0` heisst
/// damit: die Bandenergie ist zusammen um den Faktor `e = 2,72` gestiegen, also um
/// +4,3 dB.
const MINDEST_FLUSS: f32 = 1.0;

/// Mindestabstand zweier Onsets in Sekunden.
///
/// 30 ms sind bei 44,1 kHz 2,6 Fenster, also weniger als die ±3 des lokalen
/// Maximums — dort bindet das Maximum. Bei 96 kHz sind ±3 Fenster nur 16 ms, und
/// dann bindet dieser Abstand.
const MINDEST_ABSTAND_S: f64 = 0.030;

/// Perzentile der Überschüsse, an der sich die Stärke 255 misst.
const STAERKE_PERZENTIL: f64 = 0.95;

// ── Die Hülle für Slice-Vorschläge
//
// Die Spitzenauswahl darüber hat feste Zahlen: eine Schwelle, ein
// Mindestabstand, und eine Auflösung von einem Fenster (11,6 ms bei
// 44,1 kHz). Für die Beat-Erkennung ist das richtig — dort zählt das
// Raster, nicht das einzelne Sample.

/// Die mittlere Empfindlichkeit — sie ergibt genau die Schwelle von
/// [`spitzen`].
pub const EMPFINDLICHKEIT_VORGABE: f32 = 0.5;

/// `4^(0,5 − e)`: Bei `e = 0` ist die Schwelle doppelt so hoch (es wird weniger
/// gefunden), bei `e = 1` halb so hoch. Der Faktor 4 über die ganze Spanne ist die
/// Strecke zwischen „nur die Kicks" und „auch die Ghost Notes" — mehr wäre bei `e =
/// 1` Rauschen, weniger bei `e = 0` kein Unterschied.
const EMPFINDLICHKEIT_SPREIZUNG: f32 = 4.0;

/// Wie weit um ein Fenster herum die echte Attacke gesucht wird.
///
/// Zurück genau [`RUECKBLICK`] Fenster, und das ist keine Schätzung. Die Kurve
/// schlägt in dem Fenster aus, in dem die Energie gestiegen ist, und der Anstieg
/// wird gegen das Fenster zwei davor gemessen.
const ATTACKE_VOR_HOPS: usize = RUECKBLICK;
const ATTACKE_NACH_HOPS: usize = 2;

/// Ab welchem Bruchteil der Fensterspitze die Attacke als begonnen gilt.
///
/// Fünf Prozent sind −26 dB unter der Spitze des Anschlags. Darunter liegt
/// bei einer sauberen Aufnahme Stille oder der Ausklang des Vorgängers;
/// darüber hat der neue Klang eingesetzt.
const ATTACKE_FUSS: f32 = 0.05;

/// Zwei Zahlen und nicht fünf. Empfindlichkeit und Mindestabstand sind
/// die beiden Griffe, die jeder Sampler anbietet; alles andere (Fensterlänge,
/// MAD-Faktor, Perzentile) ist Verfahren und keine Bedienung.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slicewahl {
    /// 0 bis 1. [`EMPFINDLICHKEIT_VORGABE`] trifft [`spitzen`] Wert für Wert.
    pub empfindlichkeit: f32,
    /// Mindestabstand zweier Einsätze in Sekunden.
    pub mindest_abstand_s: f64,
}

impl Default for Slicewahl {
    fn default() -> Self {
        Self {
            empfindlichkeit: EMPFINDLICHKEIT_VORGABE,
            mindest_abstand_s: MINDEST_ABSTAND_S,
        }
    }
}

impl Slicewahl {
    /// Nimmt entgegen, was aus dem Netz kommt, und macht daraus eine
    /// brauchbare Wahl.
    ///
    /// Unsinn wird zur Vorgabe, nicht zum Fehler — dieselbe Richtung wie
    /// bei `db_zu_linear_bounce` im Schnitt: Ein kaputtes Feld soll den
    /// Vorschlag nicht scheitern lassen.
    pub fn sauber(self) -> Self {
        let e = if self.empfindlichkeit.is_finite() {
            self.empfindlichkeit.clamp(0.0, 1.0)
        } else {
            EMPFINDLICHKEIT_VORGABE
        };
        let a = if self.mindest_abstand_s.is_finite() {
            self.mindest_abstand_s.clamp(0.001, 10.0)
        } else {
            MINDEST_ABSTAND_S
        };
        Self {
            empfindlichkeit: e,
            mindest_abstand_s: a,
        }
    }

    /// Womit Mindestfluss und MAD-Faktor multipliziert werden.
    ///
    /// Bei der Vorgabe ist der Exponent exakt 0 und der Faktor damit
    /// exakt `1,0` — die Multiplikation ändert dann kein Bit, und
    /// `spitzen_mit(k, Slicewahl::default())` ist Wort für Wort `spitzen(k)`.
    fn schwellenfaktor(self) -> f32 {
        EMPFINDLICHKEIT_SPREIZUNG.powf(EMPFINDLICHKEIT_VORGABE - self.empfindlichkeit)
    }
}

/// Ein erkannter Anschlag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Onset {
    /// Erstes Frame des Fensters, in dem der Anschlag liegt.
    pub frame: u64,
    /// Wie kräftig, 1–255. Die 0 ist reserviert und heisst „kein Onset".
    pub staerke: u8,
}

/// Sucht die Anschläge in einer Onset-Kurve.
///
/// Reine Rechnung über einer Zahlenreihe — kein Puffer, kein Decoder, keine
/// Abtastrate ausser der, die in `hop_s` steckt. Analyse-Pfad, nie im
/// Callback.
///
/// ```text
/// Kandidat w ist Spitze, wenn
///   (1) f[w] >= f[j]  fuer alle j in [w-3, w+3]
///   (2) f[w] >  median(Fenster) + max(K_MAD*MAD(Fenster), MINDEST_FLUSS)
///   (3) w - letzte >= ceil(0,030 s / hop_s)
/// ```
///
/// Die Stärke ist der Überschuss über die Schwelle, bezogen auf die
/// 95-%-Perzentile der Überschüsse aller gefundenen Spitzen — nicht auf die der
/// Kurve.
pub fn spitzen(kurve: &Onsetkurve) -> Vec<Onset> {
    spitzen_mit(kurve, Slicewahl::default())
}

/// Dieselbe Spitzenauswahl mit einstellbarer Schwelle und Mindestabstand.
///
/// Die Vorgabe ergibt Wert für Wert [`spitzen`]; der Faktor ist dort exakt
/// `1,0` (siehe [`Slicewahl::schwellenfaktor`]).
pub fn spitzen_mit(kurve: &Onsetkurve, wahl: Slicewahl) -> Vec<Onset> {
    spitzen_mit_abbruch(kurve, wahl, &mut || false).expect("Kein Abbruchsignal")
}

fn spitzen_mit_abbruch(
    kurve: &Onsetkurve,
    wahl: Slicewahl,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Vec<Onset>, super::Abgebrochen> {
    super::pruefe_abbruch(soll_abbrechen)?;
    let wahl = wahl.sauber();
    let faktor = wahl.schwellenfaktor();
    let f = &kurve.werte;
    let n = f.len();
    if n == 0 || kurve.hop_s.is_nan() || kurve.hop_s <= 0.0 {
        return Ok(Vec::new());
    }

    let halb = ((0.5 * SCHWELLE_FENSTER_S / kurve.hop_s).round() as usize).max(1);
    let mindest = ((wahl.mindest_abstand_s / kurve.hop_s).ceil() as usize).max(1);

    // Fenster und Überschuss je gefundener Spitze.
    let mut roh: Vec<(usize, f32)> = Vec::new();
    let mut fenster: Vec<f32> = Vec::with_capacity(2 * halb + 1);

    for w in 0..n {
        super::pruefe_abbruch(soll_abbrechen)?;
        let x = f[w];
        if x <= 0.0 {
            continue;
        }
        // (1) Lokales Maximum. `>` und nicht `>=`: Ein Plateau darf beide
        // Enden anbieten, die Mindestabstandsregel entscheidet dann.
        let von = w.saturating_sub(SPITZE_UMGEBUNG);
        let bis = (w + SPITZE_UMGEBUNG + 1).min(n);
        if f[von..bis].iter().any(|&y| y > x) {
            continue;
        }

        // (2) Gleitende Schwelle. Nur für Kandidaten gerechnet — für jedes
        // Fenster wären es zwei Sortierungen je Wert statt zwei je siebtem.
        let fvon = w.saturating_sub(halb);
        let fbis = (w + halb + 1).min(n);
        fenster.clear();
        fenster.extend_from_slice(&f[fvon..fbis]);
        let mittel = median(&mut fenster);
        for y in fenster.iter_mut() {
            *y = (*y - mittel).abs();
        }
        let mad = median(&mut fenster);
        let schwelle = mittel + (K_MAD * faktor * mad).max(MINDEST_FLUSS * faktor);
        if x <= schwelle {
            continue;
        }
        let ueberschuss = x - schwelle;

        // (3) Mindestabstand: Von zwei zu dichten Spitzen bleibt die
        // stärkere; bei Gleichstand die frühere.
        if let Some(&(letztes, letzter)) = roh.last()
            && w - letztes < mindest
        {
            if ueberschuss > letzter {
                roh.pop();
            } else {
                continue;
            }
        }
        roh.push((w, ueberschuss));
    }

    if roh.is_empty() {
        return Ok(Vec::new());
    }
    let ueber: Vec<f32> = roh.iter().map(|&(_, u)| u).collect();
    super::pruefe_abbruch(soll_abbrechen)?;
    let bezug = perzentil(&ueber, STAERKE_PERZENTIL);
    super::pruefe_abbruch(soll_abbrechen)?;
    let bezug = if bezug > 0.0 { bezug } else { 1.0 };

    Ok(roh
        .into_iter()
        .map(|(w, u)| Onset {
            frame: (w * HOP) as u64,
            staerke: ((u / bezug) * 255.0).round().clamp(1.0, 255.0) as u8,
        })
        .collect())
}

#[cfg(test)]
fn spitzen_mit_vor_abbruch(kurve: &Onsetkurve, wahl: Slicewahl) -> Vec<Onset> {
    let wahl = wahl.sauber();
    let faktor = wahl.schwellenfaktor();
    let f = &kurve.werte;
    let n = f.len();
    if n == 0 || kurve.hop_s.is_nan() || kurve.hop_s <= 0.0 {
        return Vec::new();
    }

    let halb = ((0.5 * SCHWELLE_FENSTER_S / kurve.hop_s).round() as usize).max(1);
    let mindest = ((wahl.mindest_abstand_s / kurve.hop_s).ceil() as usize).max(1);

    // Fenster und Überschuss je gefundener Spitze.
    let mut roh: Vec<(usize, f32)> = Vec::new();
    let mut fenster: Vec<f32> = Vec::with_capacity(2 * halb + 1);

    for w in 0..n {
        let x = f[w];
        if x <= 0.0 {
            continue;
        }
        // (1) Lokales Maximum. `>` und nicht `>=`: Ein Plateau darf beide
        // Enden anbieten, die Mindestabstandsregel entscheidet dann.
        let von = w.saturating_sub(SPITZE_UMGEBUNG);
        let bis = (w + SPITZE_UMGEBUNG + 1).min(n);
        if f[von..bis].iter().any(|&y| y > x) {
            continue;
        }

        // (2) Gleitende Schwelle. Nur für Kandidaten gerechnet — für jedes
        // Fenster wären es zwei Sortierungen je Wert statt zwei je siebtem.
        let fvon = w.saturating_sub(halb);
        let fbis = (w + halb + 1).min(n);
        fenster.clear();
        fenster.extend_from_slice(&f[fvon..fbis]);
        let mittel = median(&mut fenster);
        for y in fenster.iter_mut() {
            *y = (*y - mittel).abs();
        }
        let mad = median(&mut fenster);
        let schwelle = mittel + (K_MAD * faktor * mad).max(MINDEST_FLUSS * faktor);
        if x <= schwelle {
            continue;
        }
        let ueberschuss = x - schwelle;

        // (3) Mindestabstand: Von zwei zu dichten Spitzen bleibt die
        // stärkere; bei Gleichstand die frühere.
        if let Some(&(letztes, letzter)) = roh.last()
            && w - letztes < mindest
        {
            if ueberschuss > letzter {
                roh.pop();
            } else {
                continue;
            }
        }
        roh.push((w, ueberschuss));
    }

    if roh.is_empty() {
        return Vec::new();
    }
    let ueber: Vec<f32> = roh.iter().map(|&(_, u)| u).collect();
    let bezug = perzentil(&ueber, STAERKE_PERZENTIL);
    let bezug = if bezug > 0.0 { bezug } else { 1.0 };

    roh.into_iter()
        .map(|(w, u)| Onset {
            frame: (w * HOP) as u64,
            staerke: ((u / bezug) * 255.0).round().clamp(1.0, 255.0) as u8,
        })
        .collect()
}

/// Sucht den Anfang der Attacke im Signal, nicht im Fensterraster.
///
/// ```text
/// Fenster [frame − 1·HOP , frame + 2·HOP)
///   spitze = max |mono| darin
///   vom Index der Spitze rueckwaerts, solange |mono| > spitze · 0,05
///   die erste Stelle darunter ist der Einsatz
/// ```
///
/// Rückwärts von der Spitze und nicht vorwärts vom Fensteranfang. Ein
/// Vorwärtslauf fände die erste Stelle über der Schwelle — und das ist bei einem
/// Anschlag, dem der Ausklang des Vorgängers vorausgeht, dessen Ausklang.
fn attacke_suchen_mit_abbruch(
    mono: &[f32],
    frame: usize,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<usize, super::Abgebrochen> {
    super::pruefe_abbruch(soll_abbrechen)?;
    let von = frame.saturating_sub(ATTACKE_VOR_HOPS * HOP);
    let bis = (frame + ATTACKE_NACH_HOPS * HOP).min(mono.len());
    if bis <= von {
        return Ok(frame.min(mono.len().saturating_sub(1)));
    }
    let mut spitze = 0.0f32;
    let mut bei = von;
    for (i, &x) in mono[von..bis].iter().enumerate() {
        if i % HOP == 0 {
            super::pruefe_abbruch(soll_abbrechen)?;
        }
        let a = x.abs();
        if a > spitze {
            spitze = a;
            bei = von + i;
        }
    }
    // `spitze <= 0.0` und nicht `!(spitze > 0.0)`: Die Werte kommen aus der
    // schon gesaeuberten Monokopie, sind also endlich - und clippy verbietet
    // den negierten Vergleich auf einer nur teilweise geordneten Zahl.
    if spitze <= 0.0 {
        return Ok(frame.min(mono.len().saturating_sub(1)));
    }
    let fuss = spitze * ATTACKE_FUSS;
    let mut i = bei;
    while i > von && mono[i - 1].abs() > fuss {
        if (bei - i).is_multiple_of(HOP) {
            super::pruefe_abbruch(soll_abbrechen)?;
        }
        i -= 1;
    }
    Ok(i)
}

#[cfg(test)]
fn attacke_suchen(mono: &[f32], frame: usize) -> usize {
    let von = frame.saturating_sub(ATTACKE_VOR_HOPS * HOP);
    let bis = (frame + ATTACKE_NACH_HOPS * HOP).min(mono.len());
    if bis <= von {
        return frame.min(mono.len().saturating_sub(1));
    }
    let mut spitze = 0.0f32;
    let mut bei = von;
    for (i, &x) in mono[von..bis].iter().enumerate() {
        let a = x.abs();
        if a > spitze {
            spitze = a;
            bei = von + i;
        }
    }
    // `spitze <= 0.0` und nicht `!(spitze > 0.0)`: Die Werte kommen aus der
    // schon gesaeuberten Monokopie, sind also endlich - und clippy verbietet
    // den negierten Vergleich auf einer nur teilweise geordneten Zahl.
    if spitze <= 0.0 {
        return frame.min(mono.len().saturating_sub(1));
    }
    let fuss = spitze * ATTACKE_FUSS;
    let mut i = bei;
    while i > von && mono[i - 1].abs() > fuss {
        i -= 1;
    }
    i
}

/// Die Einsätze einer Quelle als Slice-Vorschläge — samplegenau.
///
/// Analyse-Pfad. Dekodiert nichts selbst (der Aufrufer reicht den Puffer
/// herein), alloziert nach Belieben, nie im Callback.
#[cfg(test)]
pub fn slice_vorschlaege(puffer: &TrackPuffer, wahl: Slicewahl) -> Vec<Onset> {
    slice_vorschlaege_mit_abbruch(puffer, wahl, &mut || false).expect("Kein Abbruchsignal")
}

pub fn slice_vorschlaege_mit_abbruch(
    puffer: &TrackPuffer,
    wahl: Slicewahl,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Vec<Onset>, super::Abgebrochen> {
    slice_vorschlaege_ab_mit_abbruch(puffer, wahl, false, soll_abbrechen)
}

/// `stille_davor` sagt: Der Puffer beginnt am Dateianfang. Dann — und nur dann —
/// zählen die ersten [`RUECKBLICK`] Fenster gegen Stille, und ein Anschlag bei
/// Frame 0 wird gefunden (siehe [`kurve_mit_abbruch`]). Ein Puffer mitten aus einer
/// Quelle gibt `false`: An seiner Kante ist kein Anschlag, nur ein Schnitt.
pub fn slice_vorschlaege_ab_mit_abbruch(
    puffer: &TrackPuffer,
    wahl: Slicewahl,
    stille_davor: bool,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Vec<Onset>, super::Abgebrochen> {
    super::pruefe_abbruch(soll_abbrechen)?;
    let wahl = wahl.sauber();
    let kurve = kurve_mit_abbruch(puffer, stille_davor, soll_abbrechen)?;
    let roh = spitzen_mit_abbruch(&kurve, wahl, soll_abbrechen)?;
    if roh.is_empty() {
        return Ok(roh);
    }
    let frames = puffer.frames();
    let mut mono = Vec::with_capacity(frames);
    for i in 0..frames {
        if i % 4096 == 0 {
            super::pruefe_abbruch(soll_abbrechen)?;
        }
        let (l, r) = puffer.frame(i);
        let m = (l + r) * 0.5;
        mono.push(if m.is_finite() { m } else { 0.0 });
    }
    let rate = puffer.abtastrate();
    let abstand = if rate == 0 {
        1
    } else {
        ((wahl.mindest_abstand_s * f64::from(rate)).round() as usize).max(1)
    };

    let mut heraus: Vec<Onset> = Vec::with_capacity(roh.len());
    for k in roh {
        let genau = attacke_suchen_mit_abbruch(&mono, k.frame as usize, soll_abbrechen)? as u64;
        let neu = Onset {
            frame: genau,
            staerke: k.staerke,
        };
        // Dieselbe Regel wie in der Spitzenauswahl: Von zwei zu dichten
        // bleibt der stärkere, bei Gleichstand der frühere.
        if let Some(letzter) = heraus.last().copied()
            && neu.frame.saturating_sub(letzter.frame) < abstand as u64
        {
            if neu.staerke > letzter.staerke {
                heraus.pop();
                heraus.push(neu);
            }
            continue;
        }
        heraus.push(neu);
    }
    super::pruefe_abbruch(soll_abbrechen)?;
    Ok(heraus)
}

#[cfg(test)]
fn slice_vorschlaege_vor_abbruch(puffer: &TrackPuffer, wahl: Slicewahl) -> Vec<Onset> {
    let wahl = wahl.sauber();
    let kurve = berechne(puffer);
    let roh = spitzen_mit_vor_abbruch(&kurve, wahl);
    if roh.is_empty() {
        return roh;
    }
    let frames = puffer.frames();
    let mut mono = Vec::with_capacity(frames);
    for i in 0..frames {
        let (l, r) = puffer.frame(i);
        let m = (l + r) * 0.5;
        mono.push(if m.is_finite() { m } else { 0.0 });
    }
    let rate = puffer.abtastrate();
    let abstand = if rate == 0 {
        1
    } else {
        ((wahl.mindest_abstand_s * f64::from(rate)).round() as usize).max(1)
    };

    let mut heraus: Vec<Onset> = Vec::with_capacity(roh.len());
    for k in roh {
        let genau = attacke_suchen(&mono, k.frame as usize) as u64;
        let neu = Onset {
            frame: genau,
            staerke: k.staerke,
        };
        // Dieselbe Regel wie in der Spitzenauswahl: Von zwei zu dichten
        // bleibt der stärkere, bei Gleichstand der frühere.
        if let Some(letzter) = heraus.last().copied()
            && neu.frame.saturating_sub(letzter.frame) < abstand as u64
        {
            if neu.staerke > letzter.staerke {
                heraus.pop();
                heraus.push(neu);
            }
            continue;
        }
        heraus.push(neu);
    }
    heraus
}

/// Der echte Median eines Feldes — bei gerader Anzahl das Mittel der
/// beiden inneren Werte.
///
/// Das obere Element allein verzerrte den Wert nach oben. Sortiert an Ort und
/// Stelle; der Aufrufer braucht die Reihenfolge nicht.
fn median(werte: &mut [f32]) -> f32 {
    if werte.is_empty() {
        return 0.0;
    }
    werte.sort_by(f32::total_cmp);
    let m = werte.len() / 2;
    if werte.len() % 2 == 1 {
        werte[m]
    } else {
        0.5 * (werte[m - 1] + werte[m])
    }
}

/// Die Perzentile `p` (0…1) eines Feldes, ohne es zu verändern.
fn perzentil(werte: &[f32], p: f64) -> f32 {
    if werte.is_empty() {
        return 0.0;
    }
    let mut k: Vec<f32> = werte.to_vec();
    k.sort_by(f32::total_cmp);
    let i = (p * (k.len() - 1) as f64).round() as usize;
    k[i.min(k.len() - 1)]
}

/// Rechnet die Onset-Kurve eines Tracks aus.
///
/// Läuft in linearer Zeit über den Track: neun Bänder, jedes zweimal
/// durchlaufen. Für einen Fünf-Minuten-Track sind das rund 240 Millionen
/// Filterschritte — offline unkritisch, im Callback undenkbar.
pub fn berechne(puffer: &TrackPuffer) -> Onsetkurve {
    berechne_mit_abbruch(puffer, &mut || false).expect("Kein Abbruchsignal")
}

pub(super) fn berechne_mit_abbruch(
    puffer: &TrackPuffer,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Onsetkurve, super::Abgebrochen> {
    kurve_mit_abbruch(puffer, false, soll_abbrechen)
}

/// Die Onset-Kurve, mit der Wahl, was vor dem ersten Fenster war. Jedes Fenster
/// wird mit dem [`RUECKBLICK`] davor verglichen. Ein Anschlag bei Frame 0 hat
/// seinen Anstieg aber genau dort — im Fenster 0, gegen die Stille vor dem
/// Dateianfang.
fn kurve_mit_abbruch(
    puffer: &TrackPuffer,
    stille_davor: bool,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Onsetkurve, super::Abgebrochen> {
    let frames = puffer.frames();
    let rate = puffer.abtastrate();
    let hop_s = if rate == 0 {
        0.0
    } else {
        HOP as f64 / f64::from(rate)
    };
    if frames < HOP * 4 || rate == 0 {
        return Ok(Onsetkurve {
            werte: Vec::new(),
            hop_s,
        });
    }

    // Mono für die Analyse. Hier ist der Downmix richtig — anders als bei der
    // Wellenform, wo er den Ausschlag verfälschen würde: für die Frage „wo
    // passiert etwas" zählt der Gesamtklang, nicht die Kanaltrennung.
    let mut mono = Vec::with_capacity(frames);
    for i in 0..frames {
        if i % 4096 == 0 {
            super::pruefe_abbruch(soll_abbrechen)?;
        }
        let (l, r) = puffer.frame(i);
        let m = (l + r) * 0.5;
        mono.push(if m.is_finite() { m } else { 0.0 });
    }

    let fenster = frames.div_ceil(HOP);
    let fs = rate as f32;
    let mut arbeit = vec![0.0f32; frames];
    // Je Band eine Zeile mit der gestauchten Energie je Fenster.
    let mut band_energie = vec![vec![0.0f32; fenster]; BAENDER_HZ.len()];

    for (b, &hz) in BAENDER_HZ.iter().enumerate() {
        // Bänder oberhalb von Nyquist gibt es nicht — überspringen, statt sie
        // auf die Grenzfrequenz zu klemmen und dort Unsinn zu messen.
        if hz >= 0.45 * fs {
            continue;
        }
        let c = SvfKoeffizienten::bandpass(fs, hz, Q_OKTAVE);

        // Vorwärts
        let mut f = Svf::neu();
        for (n, (ziel, &x)) in arbeit.iter_mut().zip(mono.iter()).enumerate() {
            if n % SAEUBERN_ALLE == 0 {
                super::pruefe_abbruch(soll_abbrechen)?;
            }
            *ziel = f.schritt(x, &c);
            if n % SAEUBERN_ALLE == 0 {
                f.saeubere();
            }
        }
        // Rückwärts durch denselben Filter: hebt die Phasendrehung exakt auf.
        let mut g = Svf::neu();
        for (n, x) in arbeit.iter_mut().rev().enumerate() {
            if n % SAEUBERN_ALLE == 0 {
                super::pruefe_abbruch(soll_abbrechen)?;
            }
            *x = g.schritt(*x, &c);
            if n % SAEUBERN_ALLE == 0 {
                g.saeubere();
            }
        }

        for (w, zelle) in band_energie[b].iter_mut().enumerate() {
            super::pruefe_abbruch(soll_abbrechen)?;
            let von = w * HOP;
            let bis = (von + HOP).min(frames);
            let mut summe = 0.0f64;
            for &x in &arbeit[von..bis] {
                summe += f64::from(x) * f64::from(x);
            }
            let anzahl = (bis - von).max(1) as f64;
            let energie = (summe / anzahl) as f32;
            // Stauchen. `ln_1p` ist genauer als `(1+x).ln()` bei kleinem x.
            *zelle = (GAMMA * energie).ln_1p();
        }
    }

    // Spectral Flux: je Fenster die Summe aller Anstiege über alle Bänder.
    let mut werte = vec![0.0f32; fenster];
    for w in RUECKBLICK..fenster {
        super::pruefe_abbruch(soll_abbrechen)?;
        let mut summe = 0.0f32;
        for zeile in &band_energie {
            let anstieg = zeile[w] - zeile[w - RUECKBLICK];
            if anstieg > 0.0 {
                summe += anstieg;
            }
        }
        werte[w] = summe;
    }
    // Am Dateianfang ist der Vorgaenger der ersten Fenster Stille - der Anstieg ist
    // die gestauchte Bandenergie selbst. Keine Abbruchpruefung: zwei Fenster, neun
    // Baender, achtzehn Additionen.
    if stille_davor {
        for (w, wert) in werte.iter_mut().enumerate().take(RUECKBLICK) {
            *wert = band_energie.iter().map(|zeile| zeile[w]).sum();
        }
    }

    Ok(Onsetkurve { werte, hop_s })
}

#[cfg(test)]
fn berechne_vor_abbruch(puffer: &TrackPuffer) -> Onsetkurve {
    let frames = puffer.frames();
    let rate = puffer.abtastrate();
    let hop_s = if rate == 0 {
        0.0
    } else {
        HOP as f64 / f64::from(rate)
    };
    if frames < HOP * 4 || rate == 0 {
        return Onsetkurve {
            werte: Vec::new(),
            hop_s,
        };
    }

    // Mono für die Analyse. Hier ist der Downmix richtig — anders als bei der
    // Wellenform, wo er den Ausschlag verfälschen würde: für die Frage „wo
    // passiert etwas" zählt der Gesamtklang, nicht die Kanaltrennung.
    let mut mono = Vec::with_capacity(frames);
    for i in 0..frames {
        let (l, r) = puffer.frame(i);
        let m = (l + r) * 0.5;
        mono.push(if m.is_finite() { m } else { 0.0 });
    }

    let fenster = frames.div_ceil(HOP);
    let fs = rate as f32;
    let mut arbeit = vec![0.0f32; frames];
    // Je Band eine Zeile mit der gestauchten Energie je Fenster.
    let mut band_energie = vec![vec![0.0f32; fenster]; BAENDER_HZ.len()];

    for (b, &hz) in BAENDER_HZ.iter().enumerate() {
        // Bänder oberhalb von Nyquist gibt es nicht — überspringen, statt sie
        // auf die Grenzfrequenz zu klemmen und dort Unsinn zu messen.
        if hz >= 0.45 * fs {
            continue;
        }
        let c = SvfKoeffizienten::bandpass(fs, hz, Q_OKTAVE);

        // Vorwärts
        let mut f = Svf::neu();
        for (n, (ziel, &x)) in arbeit.iter_mut().zip(mono.iter()).enumerate() {
            *ziel = f.schritt(x, &c);
            if n % SAEUBERN_ALLE == 0 {
                f.saeubere();
            }
        }
        // Rückwärts durch denselben Filter: hebt die Phasendrehung exakt auf.
        let mut g = Svf::neu();
        for (n, x) in arbeit.iter_mut().rev().enumerate() {
            *x = g.schritt(*x, &c);
            if n % SAEUBERN_ALLE == 0 {
                g.saeubere();
            }
        }

        for (w, zelle) in band_energie[b].iter_mut().enumerate() {
            let von = w * HOP;
            let bis = (von + HOP).min(frames);
            let mut summe = 0.0f64;
            for &x in &arbeit[von..bis] {
                summe += f64::from(x) * f64::from(x);
            }
            let anzahl = (bis - von).max(1) as f64;
            let energie = (summe / anzahl) as f32;
            // Stauchen. `ln_1p` ist genauer als `(1+x).ln()` bei kleinem x.
            *zelle = (GAMMA * energie).ln_1p();
        }
    }

    // Spectral Flux: je Fenster die Summe aller Anstiege über alle Bänder.
    let mut werte = vec![0.0f32; fenster];
    for w in RUECKBLICK..fenster {
        let mut summe = 0.0f32;
        for zeile in &band_energie {
            let anstieg = zeile[w] - zeile[w - RUECKBLICK];
            if anstieg > 0.0 {
                summe += anstieg;
            }
        }
        werte[w] = summe;
    }

    Onsetkurve { werte, hop_s }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slice_spitzensuche_cancel_im_scan_und_false_originalgleich() {
        let kurve = Onsetkurve {
            werte: vec![0.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            hop_s: HOP as f64 / f64::from(FS),
        };
        let alt = spitzen_mit_vor_abbruch(&kurve, Slicewahl::default());
        assert!(!alt.is_empty(), "die Kontrolle hat eine wirkliche Spitze");
        let mut checks = 0;
        assert_eq!(
            spitzen_mit_abbruch(&kurve, Slicewahl::default(), &mut || {
                checks += 1;
                checks == 4
            }),
            Err(super::super::Abgebrochen)
        );
        assert_eq!(checks, 4, "Eingang und zwei gescannte Fenster vor Abbruch");
        assert_eq!(
            spitzen_mit_abbruch(&kurve, Slicewahl::default(), &mut || false).unwrap(),
            alt
        );
    }

    #[test]
    fn slice_attacke_cancel_nach_samplefortschritt_und_false_originalgleich() {
        let mut mono = vec![0.0; 4096];
        mono[1000] = 1.0;
        let alt = attacke_suchen(&mono, 1024);
        assert_eq!(alt, 1000);
        let mut checks = 0;
        assert_eq!(
            attacke_suchen_mit_abbruch(&mono, 1024, &mut || {
                checks += 1;
                checks == 4
            }),
            Err(super::super::Abgebrochen)
        );
        assert_eq!(
            checks, 4,
            "die ersten 1024 Samples wurden nach der Eingangswache gelesen"
        );
        assert_eq!(
            attacke_suchen_mit_abbruch(&mono, 1024, &mut || false).unwrap(),
            alt
        );
    }

    #[test]
    fn slice_pipeline_cancel_in_attacke_und_false_originalgleich() {
        let p = puffer_aus(kicktrack(120.0, 2.0));
        let wahl = Slicewahl::default();
        let alt = slice_vorschlaege_vor_abbruch(&p, wahl);
        assert_eq!(alt.len(), 4, "wirkliche Slicevorschlaege als Kontrolle");
        let mut kurven_checks = 0;
        let kurve = berechne_mit_abbruch(&p, &mut || {
            kurven_checks += 1;
            false
        })
        .unwrap();
        let mut spitzen_checks = 0;
        let roh = spitzen_mit_abbruch(&kurve, wahl, &mut || {
            spitzen_checks += 1;
            false
        })
        .unwrap();
        assert!(!roh.is_empty());
        let bis_zur_attacke = 1 + kurven_checks + spitzen_checks + p.frames().div_ceil(4096);
        let mut checks = 0;
        assert_eq!(
            slice_vorschlaege_mit_abbruch(&p, wahl, &mut || {
                checks += 1;
                checks == bis_zur_attacke + 3
            }),
            Err(super::super::Abgebrochen)
        );
        assert_eq!(
            checks,
            bis_zur_attacke + 3,
            "Kurve, Auswahl und Monokopie fertig; erste Attackesamples gelesen"
        );
        assert_eq!(
            slice_vorschlaege_mit_abbruch(&p, wahl, &mut || false).unwrap(),
            alt
        );
        let leer = puffer_aus(Vec::new());
        assert_eq!(
            slice_vorschlaege_mit_abbruch(&leer, wahl, &mut || false),
            Ok(Vec::new())
        );
        assert_eq!(
            slice_vorschlaege_mit_abbruch(&leer, wahl, &mut || true),
            Err(super::super::Abgebrochen)
        );
    }

    #[test]
    fn onset_cancel_im_vorwaertsfilter_und_false_bitgleich() {
        let p = puffer_aus(kicktrack(128.0, 2.0));
        let mono_checks = p.frames().div_ceil(4096);
        let mut checks = 0;
        let abbruch = berechne_mit_abbruch(&p, &mut || {
            checks += 1;
            checks == mono_checks + 2
        });
        assert!(matches!(abbruch, Err(super::super::Abgebrochen)));
        assert_eq!(
            checks,
            mono_checks + 2,
            "Mono fertig; erster Filterblock gerechnet"
        );
        let alt = berechne_vor_abbruch(&p);
        let mut checks = 0;
        let neu = berechne_mit_abbruch(&p, &mut || {
            checks += 1;
            false
        })
        .unwrap();
        assert!(checks > mono_checks + 2);
        assert_eq!(neu.hop_s.to_bits(), alt.hop_s.to_bits());
        assert_eq!(
            neu.werte.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
            alt.werte.iter().map(|x| x.to_bits()).collect::<Vec<_>>()
        );
    }

    const FS: u32 = 44_100;

    /// Baut einen Stereo-Puffer aus einem Mono-Signal.
    fn puffer_aus(mono: Vec<f32>) -> TrackPuffer {
        let frames = mono.len();
        let mut pcm = Vec::with_capacity(frames * 2);
        for x in mono {
            pcm.push(x);
            pcm.push(x);
        }
        TrackPuffer::fuer_test(pcm.into_boxed_slice(), 2, FS, frames)
    }

    /// Ein Kick: Sinus mit fallender Tonhöhe und schneller Hüllkurve.
    fn kick(n: usize) -> f32 {
        let t = n as f32 / FS as f32;
        let huelle = (-t * 28.0).exp();
        let hoehe = 150.0 * (-t * 40.0).exp() + 45.0;
        (std::f32::consts::TAU * hoehe * t).sin() * huelle
    }

    /// Erzeugt ein Signal mit Kicks im gegebenen Tempo.
    fn kicktrack(bpm: f64, sekunden: f64) -> Vec<f32> {
        let n = (sekunden * f64::from(FS)) as usize;
        let mut s = vec![0.0f32; n];
        let abstand = f64::from(FS) * 60.0 / bpm;
        let mut i = 0.0f64;
        while (i * abstand) < n as f64 {
            let start = (i * abstand).round() as usize;
            for k in 0..(FS as usize / 4) {
                if start + k < n {
                    s[start + k] += kick(k);
                }
            }
            i += 1.0;
        }
        s
    }

    #[test]
    fn stille_ergibt_eine_flache_kurve() {
        let k = berechne(&puffer_aus(vec![0.0; FS as usize]));
        assert!(k.werte.iter().all(|&x| x == 0.0), "Stille schlug aus");
    }

    #[test]
    fn zu_kurzer_track_ergibt_eine_leere_kurve() {
        let k = berechne(&puffer_aus(vec![0.1; 100]));
        assert!(k.werte.is_empty());
    }

    #[test]
    fn kurve_ist_nie_negativ() {
        let k = berechne(&puffer_aus(kicktrack(120.0, 5.0)));
        assert!(k.werte.iter().all(|&x| x >= 0.0 && x.is_finite()));
    }

    #[test]
    fn hop_entspricht_der_abtastrate() {
        let k = berechne(&puffer_aus(kicktrack(120.0, 2.0)));
        assert!((k.hop_s - 512.0 / 44_100.0).abs() < 1e-12);
    }

    #[test]
    fn kicks_erzeugen_ausschlaege_im_richtigen_abstand() {
        // Der eigentliche Zweck: aus dem Signal muss das Tempo ablesbar werden.
        let bpm = 128.0;
        let k = berechne(&puffer_aus(kicktrack(bpm, 20.0)));
        assert!(!k.werte.is_empty());

        let t = super::super::tempo::schaetze(&k.werte, k.hop_s).expect("Tempo");
        assert!(
            (t.bpm - bpm).abs() < bpm * 0.04,
            "aus dem Signal kam {:.2} statt {bpm} BPM",
            t.bpm
        );
    }

    #[test]
    fn die_ganze_kette_liefert_ein_grid() {
        // Signal rein, Beatgrid raus — ohne Zwischenschritt von Hand.
        use super::super::{beatgrid, tempo};
        let soll = 120.0;
        let k = berechne(&puffer_aus(kicktrack(soll, 20.0)));
        let t = tempo::schaetze(&k.werte, k.hop_s).expect("Tempo");
        let frames = tempo::verfolge(&k.werte, k.hop_s, t.bpm);
        let zeiten = tempo::frames_zu_sekunden(&frames, k.hop_s);
        let (grid, guete) = beatgrid::fitte(&zeiten).expect("Grid");
        assert!(
            (grid.bpm() - soll).abs() < 1.0,
            "Grid-BPM {:.3} statt {soll}",
            grid.bpm()
        );
        assert!(
            guete.verwendete_beats > 30,
            "{} Beats",
            guete.verwendete_beats
        );
    }

    // ── Die Spitzenauswahl

    const HOP_S: f64 = HOP as f64 / FS as f64;

    /// Eine Kurve von Hand: flacher Grund mit Spitzen an den genannten
    /// Fenstern. So misst der Test die Auswahl und nicht den Detektor.
    fn kurve(laenge: usize, grund: f32, spitzen_bei: &[(usize, f32)]) -> Onsetkurve {
        let mut werte = vec![grund; laenge];
        for &(w, h) in spitzen_bei {
            werte[w] = h;
        }
        Onsetkurve {
            werte,
            hop_s: HOP_S,
        }
    }

    #[test]
    fn vier_klare_spitzen_ergeben_genau_vier_onsets() {
        let bei = [(50, 5.0), (150, 5.0), (250, 5.0), (350, 5.0)];
        let o = spitzen(&kurve(400, 0.1, &bei));
        assert_eq!(o.len(), 4, "gefunden: {o:?}");
        for (k, &(w, _)) in o.iter().zip(bei.iter()) {
            assert_eq!(k.frame, (w * HOP) as u64, "Fenster {w}");
        }
        // Gleich hohe Spitzen sind gleich stark, und keine ist 0 — die 0 ist
        // im Transport reserviert.
        assert!(o.iter().all(|k| k.staerke == 255), "{o:?}");
    }

    #[test]
    fn die_staerke_ordnet_die_spitzen_nach_hoehe() {
        let o = spitzen(&kurve(400, 0.1, &[(50, 2.0), (150, 5.0), (250, 10.0)]));
        assert_eq!(o.len(), 3, "{o:?}");
        assert!(
            o[0].staerke < o[1].staerke && o[1].staerke < o[2].staerke,
            "{:?}",
            o.iter().map(|k| k.staerke).collect::<Vec<_>>()
        );
        // Der Bezug ist die 95-%-Perzentile der Ueberschuesse; bei drei
        // Werten ist das der groesste, also schlaegt der lauteste voll aus.
        assert_eq!(o[2].staerke, 255);
    }

    #[test]
    fn rauschen_ohne_struktur_ergibt_keine_spitzen() {
        // Ein deterministischer Zufall — ein Test mit `rand` waere bei jedem
        // Lauf ein anderer Test.
        let mut z: u32 = 0x1234_5678;
        let mut werte = Vec::with_capacity(2000);
        for _ in 0..2000 {
            z = z.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            werte.push((z >> 8) as f32 / 16_777_216.0);
        }
        let o = spitzen(&Onsetkurve {
            werte,
            hop_s: HOP_S,
        });
        assert!(o.is_empty(), "{} Scheinanschlaege im Rauschen", o.len());
    }

    #[test]
    fn stille_ergibt_keine_spitzen() {
        assert!(spitzen(&kurve(500, 0.0, &[])).is_empty());
        assert!(
            spitzen(&Onsetkurve {
                werte: Vec::new(),
                hop_s: HOP_S
            })
            .is_empty()
        );
    }

    #[test]
    fn ein_dauerton_hat_nach_dem_einschwingen_keinen_anschlag() {
        // Der Gegenbeweis zur Kurve: Ein Sinus, der einmal anfaengt und dann
        // steht, hat genau einen Anschlag — den am Anfang. Alles Weitere
        // waere eine Erfindung des Detektors.
        let n = 3 * FS as usize;
        let mut s = Vec::with_capacity(n);
        for i in 0..n {
            s.push((std::f32::consts::TAU * 440.0 * i as f32 / FS as f32).sin() * 0.5);
        }
        let o = spitzen(&berechne(&puffer_aus(s)));
        let spaet: Vec<_> = o
            .iter()
            .filter(|k| k.frame > (FS as u64) / 5)
            .copied()
            .collect();
        assert!(
            spaet.is_empty(),
            "{} Anschlaege nach 0,2 s in einem Dauerton: {:?}",
            spaet.len(),
            spaet
        );
    }

    #[test]
    fn zwei_spitzen_zwanzig_millisekunden_auseinander_werden_zu_einer() {
        // 20 ms sind bei 44,1 kHz 1,72 Fenster; zwei Fenster Abstand sind
        // 23,2 ms und damit der naechste ganzzahlige Fall darueber.
        let frueher_staerker = spitzen(&kurve(400, 0.1, &[(200, 5.0), (202, 4.0)]));
        assert_eq!(frueher_staerker.len(), 1, "{frueher_staerker:?}");
        assert_eq!(frueher_staerker[0].frame, (200 * HOP) as u64);

        // Und andersherum: Ist die spaetere die staerkere, gewinnt sie.
        let spaeter_staerker = spitzen(&kurve(400, 0.1, &[(200, 4.0), (202, 5.0)]));
        assert_eq!(spaeter_staerker.len(), 1, "{spaeter_staerker:?}");
        assert_eq!(spaeter_staerker[0].frame, (202 * HOP) as u64);
    }

    #[test]
    fn ein_klicktrack_liefert_seine_klicks() {
        // 128 BPM sind 0,46875 s je Klick; in 20 s stehen 43 davon.
        //
        // Auch der bei Frame 0 wird gefunden, und das ist kein Selbstverständnis:
        // `berechne` vergleicht jedes Fenster mit dem zwei davor und setzt die ersten
        // beiden auf null.
        let bpm = 128.0;
        let abstand = f64::from(FS) * 60.0 / bpm;
        let o = spitzen(&berechne(&puffer_aus(kicktrack(bpm, 20.0))));
        assert_eq!(o.len(), 43, "{} Onsets statt 43", o.len());
        for (i, k) in o.iter().enumerate() {
            let soll = (i as f64 * abstand).round() as i64;
            let ist = k.frame as i64;
            assert!(
                (ist - soll).abs() <= 2 * HOP as i64,
                "Klick {i}: Frame {ist} statt {soll} (Abweichung {} Frames)",
                ist - soll
            );
        }
        // Gleich laute Klicks sind gleich stark — ab dem zweiten. Der erste liegt bei
        // Frame 1024, dem ersten Fenster, für das es überhaupt einen Vorgänger gibt, und
        // trägt nur den Einschwinger der Filterbank.
        assert!(o[0].staerke < 20, "erster Onset {:?}", o[0]);
        assert!(o[1..].iter().all(|k| k.staerke > 200), "{:?}", &o[1..]);
    }

    // ── Slice-Vorschlaege

    #[test]
    fn die_vorgabewahl_aendert_an_der_spitzenauswahl_nichts() {
        // Die Kontrolle zur Huelle.
        let k = berechne(&puffer_aus(kicktrack(128.0, 6.0)));
        let alt = spitzen(&k);
        let neu = spitzen_mit(&k, Slicewahl::default());
        assert_eq!(alt, neu, "die Vorgabe hat die Auswahl veraendert");
        assert!(!alt.is_empty(), "ohne Onsets sagt der Vergleich nichts");
    }

    #[test]
    fn eine_hoehere_empfindlichkeit_findet_nie_weniger() {
        let k = berechne(&puffer_aus(kicktrack(128.0, 6.0)));
        let wenig = spitzen_mit(
            &k,
            Slicewahl {
                empfindlichkeit: 0.0,
                ..Slicewahl::default()
            },
        );
        let viel = spitzen_mit(
            &k,
            Slicewahl {
                empfindlichkeit: 1.0,
                ..Slicewahl::default()
            },
        );
        assert!(
            viel.len() >= wenig.len(),
            "empfindlich {} < unempfindlich {}",
            viel.len(),
            wenig.len()
        );
    }

    #[test]
    fn ein_grosser_mindestabstand_duennt_aus() {
        // 128 BPM sind 0,469 s je Kick; ein Mindestabstand von einer Sekunde
        // laesst hoechstens jeden zweiten stehen.
        let k = berechne(&puffer_aus(kicktrack(128.0, 8.0)));
        let dicht = spitzen_mit(&k, Slicewahl::default());
        let duenn = spitzen_mit(
            &k,
            Slicewahl {
                mindest_abstand_s: 1.0,
                ..Slicewahl::default()
            },
        );
        assert!(
            dicht.len() > duenn.len(),
            "{} / {}",
            dicht.len(),
            duenn.len()
        );
        for paar in duenn.windows(2) {
            let weg = (paar[1].frame - paar[0].frame) as f64 / f64::from(FS);
            assert!(weg >= 1.0 - 1e-9, "nur {weg:.3} s Abstand");
        }
    }

    #[test]
    fn slices_treffen_die_einsaetze_auf_zwei_millisekunden() {
        // Die Fensteraufloesung allein waere 11,6 ms - das Nachschaerfen im Signal ist
        // also die Aussage dieses Tests, nicht die Spitzenauswahl.
        let sekunden = 4.0;
        let puffer = puffer_aus(kicktrack(120.0, sekunden));
        let o = slice_vorschlaege(&puffer, Slicewahl::default());
        assert_eq!(o.len(), 8, "{} Slices statt 8", o.len());
        let toleranz = (0.002 * f64::from(FS)) as i64;
        for (i, k) in o.iter().enumerate() {
            let soll = (i as f64 * 0.5 * f64::from(FS)).round() as i64;
            let weg = k.frame as i64 - soll;
            assert!(
                weg.abs() <= toleranz,
                "Slice {i}: Frame {} statt {soll} ({} Frames daneben, erlaubt {toleranz})",
                k.frame,
                weg
            );
        }
    }

    #[test]
    fn das_nachschaerfen_ist_genauer_als_das_fensterraster() {
        // Die Kontrolle zum Test darueber: Ohne Nachschaerfen sitzen die
        // Vorschlaege auf Fenstergrenzen (Vielfache von 512) und verfehlen
        // die 2-ms-Marke.
        let puffer = puffer_aus(kicktrack(120.0, 4.0));
        let roh = spitzen(&berechne(&puffer));
        let toleranz = (0.002 * f64::from(FS)) as i64;
        let weiteste = |liste: &[Onset]| {
            liste
                .iter()
                .enumerate()
                .map(|(i, k)| {
                    let soll = (i as f64 * 0.5 * f64::from(FS)).round() as i64;
                    (k.frame as i64 - soll).abs()
                })
                .max()
                .unwrap_or(0)
        };
        let genau = slice_vorschlaege(&puffer, Slicewahl::default());
        let weg_roh = weiteste(&roh);
        let weg_genau = weiteste(&genau);
        assert!(
            weg_roh > toleranz,
            "die rohe Fensterauswahl war schon genau genug ({weg_roh} Frames) - der Test misst nichts"
        );
        assert!(
            weg_genau <= toleranz && weg_genau < weg_roh,
            "nachgeschaerft {weg_genau} Frames, roh {weg_roh} - das Nachschaerfen hat nichts gebracht"
        );
    }

    #[test]
    fn stille_ergibt_keine_slices() {
        let puffer = puffer_aus(vec![0.0; 2 * FS as usize]);
        assert!(slice_vorschlaege(&puffer, Slicewahl::default()).is_empty());
    }

    // ── Der Einsatz am Dateianfang

    /// Eine Klickspur: je Schlag ein Knack von 10 ms (1 kHz, schnell
    /// abklingend) - kuerzer als ein Analysefenster, und genau das ist
    /// der Unterschied zum Kick oben: Ein Kick klingt 250 ms nach, sein
    /// Einschwingen in den tiefen Baendern traegt in Fenster 2 noch einen
    /// kleinen Anstieg. Ein Klick ist dort schon vorbei.
    fn klickspur(bpm: f64, sekunden: f64, versatz_s: f64) -> Vec<f32> {
        let n = (sekunden * f64::from(FS)) as usize;
        let mut s = vec![0.0f32; n];
        let abstand = f64::from(FS) * 60.0 / bpm;
        let versatz = versatz_s * f64::from(FS);
        let dauer = FS as usize / 100;
        let mut i = 0.0f64;
        while (versatz + i * abstand) < n as f64 {
            let start = (versatz + i * abstand).round() as usize;
            for k in 0..dauer {
                if start + k < n {
                    let t = k as f32 / FS as f32;
                    s[start + k] +=
                        (std::f32::consts::TAU * 1000.0 * t).sin() * (-t * 400.0).exp() * 0.8;
                }
            }
            i += 1.0;
        }
        s
    }

    fn sekunden(liste: &[Onset]) -> Vec<f64> {
        liste
            .iter()
            .map(|k| k.frame as f64 / f64::from(FS))
            .collect()
    }

    /// Die Slices eines Puffers, der am Dateianfang beginnt - so ruft sie
    /// `/schnitt-slices` fuer das Fenster ohne Angabe.
    fn slices_am_dateianfang(puffer: &TrackPuffer) -> Vec<Onset> {
        slice_vorschlaege_ab_mit_abbruch(puffer, Slicewahl::default(), true, &mut || false)
            .expect("Kein Abbruchsignal")
    }

    #[test]
    fn eine_klickspur_ab_null_meldet_auch_den_ersten_klick() {
        let puffer = puffer_aus(klickspur(120.0, 2.2, 0.0));
        let vorher = sekunden(&slice_vorschlaege(&puffer, Slicewahl::default()));
        assert_eq!(vorher.len(), 4, "vorher: {vorher:?}");
        assert!(vorher[0] > 0.4, "vorher: {vorher:?}");
        let o = slices_am_dateianfang(&puffer);
        let zeiten = sekunden(&o);
        assert_eq!(
            o.len(),
            5,
            "Einsaetze bei {zeiten:?} statt 0 / 0,5 / 1 / 1,5 / 2"
        );
        for (i, s) in zeiten.iter().enumerate() {
            let soll = i as f64 * 0.5;
            assert!(
                (s - soll).abs() <= 0.002,
                "Einsatz {i} bei {s:.4} s statt {soll} s ({zeiten:?})"
            );
        }
        // Gleich laute Klicks sind gleich stark - auch der erste. Er steht
        // gegen dieselbe Stille wie die anderen.
        assert!(
            o.iter().all(|k| k.staerke > 200),
            "{:?}",
            o.iter().map(|k| k.staerke).collect::<Vec<_>>()
        );
    }

    #[test]
    fn stille_am_anfang_ergibt_keinen_einsatz_bei_null() {
        // Die Kontrolle: dieselbe Spur, eine Viertelsekunde spaeter. Wer
        // den Anfang einfach immer meldet, faellt hier.
        let puffer = puffer_aus(klickspur(120.0, 2.2, 0.25));
        let o = slices_am_dateianfang(&puffer);
        let zeiten = sekunden(&o);
        assert_eq!(
            o.len(),
            4,
            "Einsaetze bei {zeiten:?} statt 0,25 / 0,75 / 1,25 / 1,75"
        );
        for (i, s) in zeiten.iter().enumerate() {
            let soll = 0.25 + i as f64 * 0.5;
            assert!(
                (s - soll).abs() <= 0.002,
                "Einsatz {i} bei {s:.4} s statt {soll} s ({zeiten:?})"
            );
        }
    }

    #[test]
    fn mitten_im_ton_ist_der_fensteranfang_kein_einsatz() {
        // Die zweite Kontrolle, und sie gilt dem Bereich mitten in der Datei: Ein
        // Fenster, das in laufendem Ton beginnt, hat an seiner Kante keinen Anschlag. Nur
        // wer am Dateianfang steht, darf Stille davor annehmen.
        let n = 2 * FS as usize;
        let mut s = Vec::with_capacity(n);
        for i in 0..n {
            s.push((std::f32::consts::TAU * 440.0 * i as f32 / FS as f32).sin() * 0.5);
        }
        let puffer = puffer_aus(s);
        let mitten =
            slice_vorschlaege_ab_mit_abbruch(&puffer, Slicewahl::default(), false, &mut || false)
                .unwrap();
        // Der Einschwinger der Filterbank darf sich im Vorlauf zeigen (deshalb dekodiert
        // der Aufrufer einen), aber nicht bei Frame 0. Das ist die schwache Haelfte
        // dieses Tests: Sie prueft nur die Kante selbst.
        assert!(
            mitten.iter().all(|k| k.frame > 0),
            "Einsatz an der Fensterkante: {mitten:?}"
        );
        // Am Dateianfang ist derselbe Tonbeginn ein Einsatz.
        //
        // Innerhalb von 50 ms, nicht innerhalb eines Fensters.
        let anfang =
            slice_vorschlaege_ab_mit_abbruch(&puffer, Slicewahl::default(), true, &mut || false)
                .unwrap();
        assert!(
            anfang.first().is_some_and(|k| k.frame < u64::from(FS) / 20),
            "kein Einsatz am Dateianfang: {anfang:?}"
        );
    }

    #[test]
    fn unsinn_in_der_wahl_faellt_auf_die_vorgabe_zurueck() {
        let roh = Slicewahl {
            empfindlichkeit: f32::NAN,
            mindest_abstand_s: f64::INFINITY,
        };
        let sauber = roh.sauber();
        assert_eq!(sauber, Slicewahl::default());
        // Und geklemmt wird auch, was nur zu gross ist.
        let gross = Slicewahl {
            empfindlichkeit: 9.0,
            mindest_abstand_s: 900.0,
        }
        .sauber();
        assert_eq!(gross.empfindlichkeit, 1.0);
        assert_eq!(gross.mindest_abstand_s, 10.0);
    }

    #[test]
    fn nan_im_signal_vergiftet_die_kurve_nicht() {
        let mut s = kicktrack(120.0, 3.0);
        s[1000] = f32::NAN;
        s[2000] = f32::INFINITY;
        let k = berechne(&puffer_aus(s));
        assert!(k.werte.iter().all(|&x| x.is_finite()), "NaN kam durch");
    }
}
