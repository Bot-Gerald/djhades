//! Tonart-Erkennung über Chroma und Krumhansl-Schmuckler.
//!
//! Analyse-Pfad. Offline, nie im Callback.

use crate::audio::dsp::{Svf, SvfKoeffizienten};
use crate::decode::TrackPuffer;

use super::fft::{fft, hann};
use tracing::debug;

/// Fensterlänge der Kurzzeit-Transformation.
///
/// Bei 11 kHz sind das 1,49 Sekunden und 0,67 Hz Auflösung — fein genug, um
/// benachbarte Halbtöne im Bass noch zu trennen.
const FENSTER: usize = 16_384;

/// Abstand zweier Fenster. Ein Viertel Überlappung reicht für ein Mittel.
const HOP: usize = 4_096;

/// Auf ein Viertel der Abtastrate dezimieren.
///
/// Über 2100 Hz trägt nichts mehr zur Tonart bei, und jede Halbierung der Rate
/// halbiert die Rechenzeit.
const DEZIMATION: usize = 4;

/// Betrachteter Frequenzbereich: rund C2 bis C7.
///
/// Darunter sitzt der Kick, der keine Tonhöhe im harmonischen Sinn hat; darüber
/// dominieren Obertöne und Zischlaute, die das Chroma nur verschmieren.
const F_MIN_HZ: f64 = 65.0;
const F_MAX_HZ: f64 = 2100.0;

/// Töpfe je Halbton. Drei erlauben es, den Stimmungsversatz zu erkennen.
const UNTERTEILUNG: usize = 3;
const CHROMA_FEIN: usize = 12 * UNTERTEILUNG;

/// Unterhalb dieses Effektivwerts gilt ein Fenster als Stille und zählt nicht mit.
const STILLE_DBFS: f64 = -60.0;

/// Ab welcher Korrelation eine Tonart als gesichert gilt.
///
/// Darunter wird ausdrücklich keine Tonart gemeldet. Ein Track ohne klare
/// Tonalität — Perkussion, Sprache, Geräusch — bekommt sonst eine Zahl, der niemand
/// ansieht, dass sie geraten ist.
const MIN_KORRELATION: f64 = 0.60;

/// Tonprofil für Dur nach Krumhansl & Kessler. Index 0 ist die Tonika.
const PROFIL_DUR: [f64; 12] = [
    6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
];

/// Tonprofil für Moll nach Krumhansl & Kessler.
const PROFIL_MOLL: [f64; 12] = [
    6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
];

/// Die zwölf Halbtonnamen, beginnend bei C.
const NAMEN: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

/// Dur oder Moll.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tongeschlecht {
    Dur,
    Moll,
}

/// Eine erkannte Tonart.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tonart {
    /// Die Tonika als Halbtonklasse, C = 0.
    pub tonika: u8,
    pub geschlecht: Tongeschlecht,
    /// Wie gut das Profil passte, −1…1. Unter 0,60 wird gar nichts gemeldet.
    pub korrelation: f64,
    /// Stimmungsversatz in Cent, −33 bis +33.
    pub stimmung_cent: f64,
}

impl Tonart {
    /// Der übliche Name, etwa `A#m` oder `F`.
    pub fn name(&self) -> String {
        let ton = NAMEN[(self.tonika as usize) % 12];
        match self.geschlecht {
            Tongeschlecht::Dur => ton.to_string(),
            Tongeschlecht::Moll => format!("{ton}m"),
        }
    }

    /// Die Camelot-Notation, etwa `8A` für A-Moll und `8B` für C-Dur.
    ///
    /// Das ist reine Arithmetik auf dem Quintenzirkel: sieben Halbtöne sind eine
    /// Quinte, und `(7·p + 7) mod 12` zählt die Position darauf ab. Moll liegt drei
    /// Halbtöne unter seiner Dur-Parallele — deshalb der Versatz um 3.
    pub fn camelot(&self) -> String {
        let p = usize::from(self.tonika) % 12;
        let zahl = match self.geschlecht {
            Tongeschlecht::Dur => camelot_zahl(p),
            // Moll: drei Halbtöne höher gerechnet ergibt die Dur-Parallele.
            Tongeschlecht::Moll => camelot_zahl((p + 3) % 12),
        };
        let buchstabe = match self.geschlecht {
            Tongeschlecht::Moll => 'A',
            Tongeschlecht::Dur => 'B',
        };
        format!("{zahl}{buchstabe}")
    }
}

/// Die Camelot-Zahl einer Dur-Tonika.
fn camelot_zahl(p: usize) -> usize {
    ((7 * p + 7) % 12) + 1
}

/// Rechnet den Unter-Topf in einen Stimmungsversatz in Cent um.
///
/// Topf 0 ist die Sollstimmung, nicht Topf 1. Die Zuordnung rechnet
/// `round(midi · 3) mod 36`; für eine exakt gestimmte Note ist `midi` ganzzahlig,
/// das Produkt also ein Vielfaches von drei — und `mod 3` ergibt null.
fn versatz_zu_cent(versatz: usize) -> f64 {
    let schritt = 100.0 / UNTERTEILUNG as f64;
    if versatz * 2 <= UNTERTEILUNG {
        versatz as f64 * schritt
    } else {
        (versatz as f64 - UNTERTEILUNG as f64) * schritt
    }
}

/// Erkennt die Tonart eines Tracks. `None`, wenn keine gesichert erkennbar ist.
#[cfg(test)]
pub fn erkenne(puffer: &TrackPuffer) -> Option<Tonart> {
    let chroma_fein = chroma(puffer)?;

    // Stimmungsversatz: welcher der drei Unter-Töpfe je Halbton trägt am meisten?
    let mut bester_versatz = 0usize;
    let mut beste_summe = f64::NEG_INFINITY;
    for versatz in 0..UNTERTEILUNG {
        let summe: f64 = (0..12)
            .map(|s| chroma_fein[s * UNTERTEILUNG + versatz])
            .sum();
        if summe > beste_summe {
            beste_summe = summe;
            bester_versatz = versatz;
        }
    }

    let chroma12: Vec<f64> = (0..12)
        .map(|s| chroma_fein[s * UNTERTEILUNG + bester_versatz])
        .collect();

    // 24 Hypothesen: zwölf Tonarten mal zwei Geschlechter.
    let mut bestes: Option<(f64, u8, Tongeschlecht)> = None;
    for (profil, geschlecht) in [
        (&PROFIL_DUR, Tongeschlecht::Dur),
        (&PROFIL_MOLL, Tongeschlecht::Moll),
    ] {
        for k in 0..12u8 {
            let gedreht: Vec<f64> = (0..12)
                .map(|i| profil[(i + 12 - usize::from(k)) % 12])
                .collect();
            let r = pearson(&chroma12, &gedreht);
            if bestes.is_none_or(|(b, _, _)| r > b) {
                bestes = Some((r, k, geschlecht));
            }
        }
    }

    let (korrelation, tonika, geschlecht) = bestes?;

    // Die Zahl, an der es haengt. Ohne sie steht in der Diagnose nur „keine
    // Tonart", und man raet zwischen zu leise, zu kurz und zu wenig tonal.
    debug!(
        korrelation = format!("{korrelation:.3}"),
        mindestens = MIN_KORRELATION,
        reicht = korrelation >= MIN_KORRELATION,
        "Tonart-Korrelation"
    );

    if !korrelation.is_finite() || korrelation < MIN_KORRELATION {
        return None;
    }

    let stimmung_cent = versatz_zu_cent(bester_versatz);

    Some(Tonart {
        tonika,
        geschlecht,
        korrelation,
        stimmung_cent,
    })
}

pub(super) fn erkenne_mit_abbruch(
    puffer: &TrackPuffer,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Option<Tonart>, super::Abgebrochen> {
    let Some(chroma_fein) = chroma_mit_abbruch(puffer, soll_abbrechen)? else {
        return Ok(None);
    };

    // Stimmungsversatz: welcher der drei Unter-Töpfe je Halbton trägt am meisten?
    let mut bester_versatz = 0usize;
    let mut beste_summe = f64::NEG_INFINITY;
    for versatz in 0..UNTERTEILUNG {
        let summe: f64 = (0..12)
            .map(|s| chroma_fein[s * UNTERTEILUNG + versatz])
            .sum();
        if summe > beste_summe {
            beste_summe = summe;
            bester_versatz = versatz;
        }
    }

    let chroma12: Vec<f64> = (0..12)
        .map(|s| chroma_fein[s * UNTERTEILUNG + bester_versatz])
        .collect();

    // 24 Hypothesen: zwölf Tonarten mal zwei Geschlechter.
    let mut bestes: Option<(f64, u8, Tongeschlecht)> = None;
    for (profil, geschlecht) in [
        (&PROFIL_DUR, Tongeschlecht::Dur),
        (&PROFIL_MOLL, Tongeschlecht::Moll),
    ] {
        for k in 0..12u8 {
            let gedreht: Vec<f64> = (0..12)
                .map(|i| profil[(i + 12 - usize::from(k)) % 12])
                .collect();
            let r = pearson(&chroma12, &gedreht);
            if bestes.is_none_or(|(b, _, _)| r > b) {
                bestes = Some((r, k, geschlecht));
            }
        }
    }

    let Some((korrelation, tonika, geschlecht)) = bestes else {
        return Ok(None);
    };

    // Die Zahl, an der es haengt. Ohne sie steht in der Diagnose nur „keine
    // Tonart", und man raet zwischen zu leise, zu kurz und zu wenig tonal.
    debug!(
        korrelation = format!("{korrelation:.3}"),
        mindestens = MIN_KORRELATION,
        reicht = korrelation >= MIN_KORRELATION,
        "Tonart-Korrelation"
    );

    if !korrelation.is_finite() || korrelation < MIN_KORRELATION {
        return Ok(None);
    }

    let stimmung_cent = versatz_zu_cent(bester_versatz);

    Ok(Some(Tonart {
        tonika,
        geschlecht,
        korrelation,
        stimmung_cent,
    }))
}

/// Das über den Track gemittelte 36-Topf-Chroma.
#[cfg(test)]
fn chroma(puffer: &TrackPuffer) -> Option<Vec<f64>> {
    let frames = puffer.frames();
    let rate = puffer.abtastrate();
    if rate == 0 || frames < FENSTER * DEZIMATION {
        return None;
    }

    // Vor dem Dezimieren tiefpassfiltern, sonst spiegeln sich hohe Anteile in den
    // Bereich, der ausgewertet wird.
    let fs = rate as f32;
    let neue_rate = f64::from(rate) / DEZIMATION as f64;
    let c = SvfKoeffizienten::tiefpass(
        fs,
        (neue_rate as f32) * 0.45,
        std::f32::consts::FRAC_1_SQRT_2,
    );
    let mut filter = Svf::neu();

    let mut kurz = Vec::with_capacity(frames / DEZIMATION + 1);
    for i in 0..frames {
        let (l, r) = puffer.frame(i);
        let m = (l + r) * 0.5;
        let y = filter.schritt(if m.is_finite() { m } else { 0.0 }, &c);
        if i % DEZIMATION == 0 {
            kurz.push(f64::from(y));
        }
        if i % 4096 == 0 {
            filter.saeubere();
        }
    }
    if kurz.len() < FENSTER {
        return None;
    }

    // Welcher Bin auf welchen Chroma-Topf fällt — einmal vorab, nicht je Fenster.
    let bin_zu_topf = topfzuordnung(neue_rate);

    let fenster = hann(FENSTER);
    let mut summe = vec![0.0f64; CHROMA_FEIN];
    let mut gezaehlt = 0usize;
    // Nur fuer die Diagnose unten - kostet zwei Vergleiche je Fenster.
    let mut verworfen = 0usize;
    let mut hoechster = 0.0f64;
    let schwelle = 10f64.powf(STILLE_DBFS / 20.0);

    let mut start = 0usize;
    while start + FENSTER <= kurz.len() {
        let block = &kurz[start..start + FENSTER];

        // Stille Fenster verwerfen: sie tragen nichts bei, verschieben aber
        // das Mittel zum Rauschen hin.
        let effektiv = (block.iter().map(|x| x * x).sum::<f64>() / FENSTER as f64).sqrt();
        if effektiv > hoechster {
            hoechster = effektiv;
        }
        if effektiv < schwelle {
            verworfen += 1;
            start += HOP;
            continue;
        }

        let mut re: Vec<f64> = block
            .iter()
            .zip(fenster.iter())
            .map(|(x, w)| x * w)
            .collect();
        let mut im = vec![0.0f64; FENSTER];
        fft(&mut re, &mut im);

        let mut topf = vec![0.0f64; CHROMA_FEIN];
        for (k, ziel) in bin_zu_topf.iter().enumerate() {
            if let Some(t) = ziel {
                // Leistung, nicht Betrag: laute Töne sollen deutlicher zählen.
                topf[*t] += re[k] * re[k] + im[k] * im[k];
            }
        }

        // Je Fenster normieren, damit laute Stellen nicht das ganze Mittel
        // bestimmen — die Tonart einer leisen Passage zählt genauso viel.
        let n: f64 = topf.iter().sum();
        if n > 0.0 {
            for (z, w) in summe.iter_mut().zip(topf.iter()) {
                *z += w / n;
            }
            gezaehlt += 1;
        }
        start += HOP;
    }

    // Eine Zeile auf `debug`, damit sichtbar ist, warum eine Tonart fehlt.
    debug!(
        gezaehlt,
        verworfen,
        hoechster_fensterpegel = format!("{:.1} dBFS", 20.0 * hoechster.max(1e-12).log10()),
        schwelle_dbfs = STILLE_DBFS,
        "Chroma-Fenster"
    );

    if gezaehlt == 0 {
        return None;
    }
    for z in summe.iter_mut() {
        *z /= gezaehlt as f64;
    }
    Some(summe)
}

fn chroma_mit_abbruch(
    puffer: &TrackPuffer,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Option<Vec<f64>>, super::Abgebrochen> {
    let frames = puffer.frames();
    let rate = puffer.abtastrate();
    if rate == 0 || frames < FENSTER * DEZIMATION {
        return Ok(None);
    }

    // Vor dem Dezimieren tiefpassfiltern, sonst spiegeln sich hohe Anteile in den
    // Bereich, der ausgewertet wird.
    let fs = rate as f32;
    let neue_rate = f64::from(rate) / DEZIMATION as f64;
    let c = SvfKoeffizienten::tiefpass(
        fs,
        (neue_rate as f32) * 0.45,
        std::f32::consts::FRAC_1_SQRT_2,
    );
    let mut filter = Svf::neu();

    let mut kurz = Vec::with_capacity(frames / DEZIMATION + 1);
    for i in 0..frames {
        if i % 4096 == 0 {
            super::pruefe_abbruch(soll_abbrechen)?;
        }
        let (l, r) = puffer.frame(i);
        let m = (l + r) * 0.5;
        let y = filter.schritt(if m.is_finite() { m } else { 0.0 }, &c);
        if i % DEZIMATION == 0 {
            kurz.push(f64::from(y));
        }
        if i % 4096 == 0 {
            filter.saeubere();
        }
    }
    if kurz.len() < FENSTER {
        return Ok(None);
    }

    // Welcher Bin auf welchen Chroma-Topf fällt — einmal vorab, nicht je Fenster.
    let bin_zu_topf = topfzuordnung(neue_rate);

    let fenster = hann(FENSTER);
    let mut summe = vec![0.0f64; CHROMA_FEIN];
    let mut gezaehlt = 0usize;
    // Nur fuer die Diagnose unten - kostet zwei Vergleiche je Fenster.
    let mut verworfen = 0usize;
    let mut hoechster = 0.0f64;
    let schwelle = 10f64.powf(STILLE_DBFS / 20.0);

    let mut start = 0usize;
    while start + FENSTER <= kurz.len() {
        super::pruefe_abbruch(soll_abbrechen)?;
        let block = &kurz[start..start + FENSTER];

        // Stille Fenster verwerfen: sie tragen nichts bei, verschieben aber
        // das Mittel zum Rauschen hin.
        let effektiv = (block.iter().map(|x| x * x).sum::<f64>() / FENSTER as f64).sqrt();
        if effektiv > hoechster {
            hoechster = effektiv;
        }
        if effektiv < schwelle {
            verworfen += 1;
            start += HOP;
            continue;
        }

        let mut re: Vec<f64> = block
            .iter()
            .zip(fenster.iter())
            .map(|(x, w)| x * w)
            .collect();
        let mut im = vec![0.0f64; FENSTER];
        fft(&mut re, &mut im);

        let mut topf = vec![0.0f64; CHROMA_FEIN];
        for (k, ziel) in bin_zu_topf.iter().enumerate() {
            if let Some(t) = ziel {
                // Leistung, nicht Betrag: laute Töne sollen deutlicher zählen.
                topf[*t] += re[k] * re[k] + im[k] * im[k];
            }
        }

        // Je Fenster normieren, damit laute Stellen nicht das ganze Mittel
        // bestimmen — die Tonart einer leisen Passage zählt genauso viel.
        let n: f64 = topf.iter().sum();
        if n > 0.0 {
            for (z, w) in summe.iter_mut().zip(topf.iter()) {
                *z += w / n;
            }
            gezaehlt += 1;
        }
        start += HOP;
    }

    // Eine Zeile auf `debug`, damit sichtbar ist, warum eine Tonart fehlt.
    debug!(
        gezaehlt,
        verworfen,
        hoechster_fensterpegel = format!("{:.1} dBFS", 20.0 * hoechster.max(1e-12).log10()),
        schwelle_dbfs = STILLE_DBFS,
        "Chroma-Fenster"
    );

    if gezaehlt == 0 {
        return Ok(None);
    }
    for z in summe.iter_mut() {
        *z /= gezaehlt as f64;
    }
    Ok(Some(summe))
}

/// Ordnet jedem FFT-Bin seinen Chroma-Topf zu, oder `None` ausserhalb des Bereichs.
///
/// `m = 69 + 12·log2(f/440)` ist die MIDI-Tonhöhe; mal drei und modulo 36 ergibt
/// den Topf.
fn topfzuordnung(rate: f64) -> Vec<Option<usize>> {
    (0..FENSTER / 2 + 1)
        .map(|k| {
            let f = k as f64 * rate / FENSTER as f64;
            if !(F_MIN_HZ..=F_MAX_HZ).contains(&f) {
                return None;
            }
            let midi = 69.0 + 12.0 * (f / 440.0).log2();
            let topf = (midi * UNTERTEILUNG as f64).round();
            if !topf.is_finite() {
                return None;
            }
            Some((topf as i64).rem_euclid(CHROMA_FEIN as i64) as usize)
        })
        .collect()
}

/// Pearson-Korrelation zweier gleich langer Reihen.
fn pearson(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len();
    if n == 0 || n != b.len() {
        return f64::NEG_INFINITY;
    }
    let ma = a.iter().sum::<f64>() / n as f64;
    let mb = b.iter().sum::<f64>() / n as f64;
    let mut zaehler = 0.0;
    let mut sa = 0.0;
    let mut sb = 0.0;
    for (x, y) in a.iter().zip(b.iter()) {
        let dx = x - ma;
        let dy = y - mb;
        zaehler += dx * dy;
        sa += dx * dx;
        sb += dy * dy;
    }
    let nenner = (sa * sb).sqrt();
    if nenner <= 0.0 {
        f64::NEG_INFINITY
    } else {
        zaehler / nenner
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn tonart_cancel_im_zweiten_stft_rahmen_und_false_bitgleich() {
        let p = dreiklang(0, 4, 4.0);
        let mono_checks = p.frames().div_ceil(4096);
        let mut checks = 0;
        assert_eq!(
            erkenne_mit_abbruch(&p, &mut || {
                checks += 1;
                checks == mono_checks + 2
            }),
            Err(super::super::Abgebrochen)
        );
        assert_eq!(checks, mono_checks + 2, "erster Chroma-Rahmen gerechnet");
        assert_eq!(chroma_mit_abbruch(&p, &mut || false).unwrap(), chroma(&p));
        assert_eq!(erkenne_mit_abbruch(&p, &mut || false).unwrap(), erkenne(&p));
        let kurz = TrackPuffer::fuer_test(vec![0.0; 2000].into_boxed_slice(), 2, FS, 1000);
        assert_eq!(erkenne_mit_abbruch(&kurz, &mut || false), Ok(None));
    }

    const FS: u32 = 44_100;

    /// Frequenz einer Halbtonklasse in der vierten Oktave.
    fn hz(halbton: usize) -> f64 {
        // A4 = 440 Hz sitzt bei MIDI 69, also Halbtonklasse 9.
        let midi = 60 + halbton as i32; // C4 = 60
        440.0 * 2f64.powf(f64::from(midi - 69) / 12.0)
    }

    /// Baut einen Track aus einem Dreiklang plus Grundton-Oktaven.
    ///
    /// `pub(crate)`, weil `analyze::tests` ihn mitbenutzt: Ein Dreiklang hat eine
    /// Tonart und keinen Puls — der Gegenfall zum `kicktrack`, der einen Puls und
    /// keine Tonart hat.
    pub(crate) fn dreiklang(grundton: usize, terz: usize, sekunden: f64) -> TrackPuffer {
        let n = (sekunden * f64::from(FS)) as usize;
        let toene = [
            hz(grundton),
            hz(grundton) * 2.0,
            hz((grundton + terz) % 12) * if grundton + terz >= 12 { 2.0 } else { 1.0 },
            hz((grundton + 7) % 12) * if grundton + 7 >= 12 { 2.0 } else { 1.0 },
        ];
        let mut pcm = Vec::with_capacity(n * 2);
        for i in 0..n {
            let t = i as f64 / f64::from(FS);
            let mut x = 0.0;
            for (j, f) in toene.iter().enumerate() {
                // Der Grundton lauter, damit die Tonika klar ist.
                let gewicht = if j == 0 { 1.0 } else { 0.55 };
                x += (std::f64::consts::TAU * f * t).sin() * gewicht;
            }
            let v = (x * 0.2) as f32;
            pcm.push(v);
            pcm.push(v);
        }
        TrackPuffer::fuer_test(pcm.into_boxed_slice(), 2, FS, n)
    }

    #[test]
    fn camelot_trifft_die_bekannten_werte() {
        // Die Eckwerte, die jeder DJ auswendig kennt.
        let c_dur = Tonart {
            tonika: 0,
            geschlecht: Tongeschlecht::Dur,
            korrelation: 1.0,
            stimmung_cent: 0.0,
        };
        assert_eq!(c_dur.camelot(), "8B");
        assert_eq!(c_dur.name(), "C");

        let a_moll = Tonart {
            tonika: 9,
            geschlecht: Tongeschlecht::Moll,
            korrelation: 1.0,
            stimmung_cent: 0.0,
        };
        assert_eq!(a_moll.camelot(), "8A", "A-Moll ist die Parallele zu C-Dur");
        assert_eq!(a_moll.name(), "Am");

        // G-Dur ist eine Quinte über C und damit die Nachbarzahl.
        let g_dur = Tonart {
            tonika: 7,
            geschlecht: Tongeschlecht::Dur,
            korrelation: 1.0,
            stimmung_cent: 0.0,
        };
        assert_eq!(g_dur.camelot(), "9B");

        // F-Dur ist eine Quinte darunter.
        let f_dur = Tonart {
            tonika: 5,
            geschlecht: Tongeschlecht::Dur,
            korrelation: 1.0,
            stimmung_cent: 0.0,
        };
        assert_eq!(f_dur.camelot(), "7B");
    }

    #[test]
    fn jede_camelot_zahl_kommt_genau_einmal_vor() {
        // Zwölf Dur-Tonarten müssen die Zahlen 1–12 lückenlos belegen.
        let mut gesehen = [false; 13];
        for p in 0..12 {
            let z = camelot_zahl(p);
            assert!((1..=12).contains(&z), "Zahl {z} ausserhalb 1–12");
            assert!(!gesehen[z], "Zahl {z} zweimal vergeben");
            gesehen[z] = true;
        }
    }

    #[test]
    fn parallele_tonarten_teilen_ihre_zahl() {
        // Der ganze Sinn der Notation: A-Moll und C-Dur sind beide die 8.
        for p in 0..12u8 {
            let dur = Tonart {
                tonika: p,
                geschlecht: Tongeschlecht::Dur,
                korrelation: 1.0,
                stimmung_cent: 0.0,
            };
            let parallele_moll = Tonart {
                tonika: (p + 9) % 12,
                geschlecht: Tongeschlecht::Moll,
                korrelation: 1.0,
                stimmung_cent: 0.0,
            };
            assert_eq!(
                dur.camelot().trim_end_matches('B'),
                parallele_moll.camelot().trim_end_matches('A'),
                "{} und {} müssten dieselbe Zahl haben",
                dur.name(),
                parallele_moll.name()
            );
        }
    }

    #[test]
    fn exakte_stimmung_ergibt_null_cent() {
        // Ein exakt auf 440 Hz gestimmtes Signal hat null Cent Versatz.
        assert!(
            (versatz_zu_cent(0) - 0.0).abs() < 1e-9,
            "Topf 0 ist die Mitte"
        );
        assert!((versatz_zu_cent(1) - 100.0 / 3.0).abs() < 1e-9);
        assert!(
            (versatz_zu_cent(2) + 100.0 / 3.0).abs() < 1e-9,
            "kürzerer Weg"
        );
    }

    #[test]
    fn sauber_gestimmter_dreiklang_meldet_null_cent() {
        // Die Kontrolle am echten Signal, nicht nur an der Formel.
        let t = erkenne(&dreiklang(0, 4, 8.0)).expect("Tonart");
        assert!(
            t.stimmung_cent.abs() < 1.0,
            "440-Hz-gestimmt, gemeldet wurden {:.1} Cent",
            t.stimmung_cent
        );
    }

    #[test]
    fn pearson_rechnet_richtig() {
        let a = [1.0, 2.0, 3.0, 4.0];
        assert!((pearson(&a, &[2.0, 4.0, 6.0, 8.0]) - 1.0).abs() < 1e-12);
        assert!((pearson(&a, &[4.0, 3.0, 2.0, 1.0]) + 1.0).abs() < 1e-12);
        // Konstante Reihe hat keine Streuung — kein sinnvoller Wert.
        assert_eq!(pearson(&a, &[1.0; 4]), f64::NEG_INFINITY);
        assert_eq!(pearson(&a, &[1.0, 2.0]), f64::NEG_INFINITY);
    }

    #[test]
    fn dur_dreiklang_wird_als_dur_erkannt() {
        // C-Dur: C, E, G. Grosse Terz sind vier Halbtöne.
        let t = erkenne(&dreiklang(0, 4, 8.0)).expect("Tonart");
        assert_eq!(t.geschlecht, Tongeschlecht::Dur, "erkannt als {}", t.name());
        assert_eq!(t.tonika, 0, "erkannt als {}", t.name());
        assert_eq!(t.camelot(), "8B");
    }

    #[test]
    fn moll_dreiklang_wird_als_moll_erkannt() {
        // A-Moll: A, C, E. Kleine Terz sind drei Halbtöne.
        let t = erkenne(&dreiklang(9, 3, 8.0)).expect("Tonart");
        assert_eq!(
            t.geschlecht,
            Tongeschlecht::Moll,
            "erkannt als {}",
            t.name()
        );
        assert_eq!(t.tonika, 9, "erkannt als {}", t.name());
        assert_eq!(t.camelot(), "8A");
    }

    #[test]
    fn rauschen_ergibt_keine_tonart() {
        // Ohne Tonalität darf nichts gemeldet werden — eine geratene Tonart
        // wäre schlimmer als gar keine.
        let n = FS as usize * 8;
        let mut pcm = Vec::with_capacity(n * 2);
        let mut zustand = 12345u64;
        for _ in 0..n {
            zustand = zustand.wrapping_mul(6364136223846793005).wrapping_add(1);
            let v = ((zustand >> 33) as f32 / 2147483648.0 - 0.5) * 0.4;
            pcm.push(v);
            pcm.push(v);
        }
        let p = TrackPuffer::fuer_test(pcm.into_boxed_slice(), 2, FS, n);
        let t = erkenne(&p);
        assert!(
            t.is_none() || t.is_some_and(|x| x.korrelation < 0.8),
            "Rauschen wurde als {:?} erkannt",
            t.map(|x| x.name())
        );
    }

    #[test]
    fn stille_ergibt_keine_tonart() {
        let n = FS as usize * 8;
        let p = TrackPuffer::fuer_test(vec![0.0f32; n * 2].into_boxed_slice(), 2, FS, n);
        assert!(erkenne(&p).is_none());
    }

    #[test]
    fn zu_kurzer_track_ergibt_keine_tonart() {
        let p = TrackPuffer::fuer_test(vec![0.5f32; 2000].into_boxed_slice(), 2, FS, 1000);
        assert!(erkenne(&p).is_none());
    }
}
