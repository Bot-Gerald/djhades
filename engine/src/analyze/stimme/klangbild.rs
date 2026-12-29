//! Das gemittelte Spektrum einer Stimme als Formantkurve für das Bild.

use crate::analyze::fft::{fft, hann};

pub const PUNKTE: usize = 72;
const VON_HZ: f64 = 80.0;
const BIS_HZ: f64 = 12_000.0;
const FENSTER: usize = 2048;

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Klangbild {
    pub von_hz: f32,
    pub bis_hz: f32,
    /// dB, logarithmisch verteilt zwischen `von_hz` und `bis_hz`.
    pub vorher: Vec<f32>,
    pub nachher: Vec<f32>,
}

/// Leistungssummen je Frequenzpunkt; Abschnitte zählen zusammen.
#[derive(Clone, Default)]
pub struct Summe(Vec<f64>);

impl Summe {
    /// Zehn Fenster je Sekunde reichen für ein Mittel über Sekunden.
    pub fn miss(&mut self, stereo: &[f32], fs: u32) {
        self.0.resize(PUNKTE, 0.0);
        let form = hann(FENSTER);
        let schritt = (fs as usize / 10).max(1);
        let hz_je_bin = f64::from(fs) / FENSTER as f64;
        let mut leistung = vec![0.0f64; FENSTER / 2 + 1];
        let mut ab = 0;
        while let Some(x) = stereo.get(ab * 2..(ab + FENSTER) * 2) {
            let mut re: Vec<f64> = x
                .as_chunks::<2>()
                .0
                .iter()
                .zip(&form)
                .map(|(f, h)| 0.5 * f64::from(f[0] + f[1]) * h)
                .collect();
            let mut im = vec![0.0; FENSTER];
            fft(&mut re, &mut im);
            for (l, (a, b)) in leistung.iter_mut().zip(re.iter().zip(&im)) {
                *l += a * a + b * b;
            }
            ab += schritt;
        }
        for (i, z) in self.0.iter_mut().enumerate() {
            let hz = VON_HZ * (BIS_HZ / VON_HZ).powf(i as f64 / (PUNKTE - 1) as f64);
            // Breiter als der Abstand der Teiltöne: Man soll die Formanten sehen, nicht die einzelnen Töne.
            let halb = (hz * 0.12).max(130.0);
            let bin = |f: f64| ((f / hz_je_bin).round().max(1.0) as usize).min(FENSTER / 2);
            let (a, b) = (bin(hz - halb), bin(hz + halb));
            let teil = &leistung[a..=b.max(a)];
            // Rosa gewogen wie das Ohr: Eine gleichmäßige Stimme fiele sonst immer nach rechts ab.
            *z += teil.iter().sum::<f64>() / teil.len() as f64 * hz;
        }
    }

    fn db(&self, bezug: f64) -> Vec<f32> {
        self.0
            .iter()
            .map(|p| ((10.0 * (p / bezug).max(1e-9).log10() * 10.0).round() / 10.0) as f32)
            .collect()
    }
}

pub fn klangbild(vorher: &Summe, nachher: &Summe) -> Klangbild {
    let bezug = vorher.0.iter().fold(1e-12f64, |m, x| m.max(*x));
    Klangbild {
        von_hz: VON_HZ as f32,
        bis_hz: BIS_HZ as f32,
        vorher: vorher.db(bezug),
        nachher: nachher.db(bezug),
    }
}
