//! Die Lautsprecherboxen: selbst gerechnet, keine fremde Aufnahme.
//!
//! Eine Betragskurve aus Stützstellen, darauf die Eigenschwingungen der Membran aus fester Saat (±2 dB, zur Höhe hin
//! dichter und stärker), dazu die Präsenz der Endstufe. Daraus macht das reelle Cepstrum die Antwort mit der kürzesten
//! Laufzeit (mindestphasig), 256 Werte bei 48 kHz. Den Tiefton trägt nicht die Faltung, sondern ein Hochpass zweiter
//! Ordnung: die Resonanz im Gehäuse.
//!
//! Steuerpfad: gebaut wird beim Einsetzen des Verstärkers.

use crate::analyze::fft::fft;
use std::f64::consts::{LN_10, PI};

/// Eine Box: Resonanz und Güte des Tieftons, Kurve (Hz, dB), Saat der Membran, Präsenz in dB.
struct Box_ {
    tiefton: (f32, f32),
    kurve: &'static [(f64, f64)],
    saat: u32,
    praesenz: f64,
}

/// In der Folge der Wahl `cabinet`: vier Zwölfzöller geschlossen, einer offen, acht Zehnzöller, keine Box.
const BOXEN: [Box_; 4] = [
    Box_ {
        tiefton: (92.0, 1.15),
        kurve: &[
            (100.0, 0.5),
            (160.0, 0.5),
            (250.0, -1.0),
            (400.0, -3.0),
            (600.0, -2.8),
            (1_000.0, -0.8),
            (1_600.0, 1.5),
            (2_300.0, 4.0),
            (3_000.0, 5.5),
            (3_800.0, 4.5),
            (4_600.0, 1.5),
            (5_500.0, -6.0),
            (7_000.0, -17.0),
            (9_000.0, -27.0),
            (12_000.0, -36.0),
            (20_000.0, -52.0),
        ],
        saat: 3,
        praesenz: 3.0,
    },
    Box_ {
        tiefton: (98.0, 0.95),
        kurve: &[
            (100.0, 0.5),
            (180.0, -0.5),
            (300.0, -2.5),
            (500.0, -1.5),
            (900.0, 0.5),
            (1_500.0, -1.5),
            (2_200.0, 3.0),
            (3_200.0, 5.0),
            (4_200.0, 3.5),
            (5_200.0, -2.0),
            (7_000.0, -13.0),
            (9_000.0, -23.0),
            (12_000.0, -33.0),
            (20_000.0, -48.0),
        ],
        saat: 4,
        praesenz: 3.0,
    },
    Box_ {
        tiefton: (52.0, 0.95),
        kurve: &[
            (90.0, 0.5),
            (150.0, 0.0),
            (300.0, -1.5),
            (600.0, -2.5),
            (1_200.0, 0.0),
            (2_500.0, 2.5),
            (3_500.0, 1.5),
            (5_000.0, -2.0),
            (6_500.0, -10.0),
            (9_000.0, -22.0),
            (12_000.0, -32.0),
            (20_000.0, -48.0),
        ],
        saat: 5,
        praesenz: 1.5,
    },
    Box_ {
        tiefton: (24.0, 0.71),
        kurve: &[
            (100.0, 0.0),
            (9_000.0, 0.0),
            (12_000.0, -3.0),
            (16_000.0, -7.0),
            (20_000.0, -12.0),
        ],
        saat: 0,
        praesenz: 0.0,
    },
];

/// Resonanz (Hz) und Güte des Tieftons.
pub(super) fn tiefton(art: usize) -> (f32, f32) {
    BOXEN[art.min(3)].tiefton
}

/// Fester Zufall, 0 bis 1.
fn zufall(z: &mut u32) -> f64 {
    *z = z.wrapping_add(0x9e37_79b9);
    let mut a = *z;
    a = (a ^ (a >> 16)).wrapping_mul(0x21f0_aaad);
    a = (a ^ (a >> 15)).wrapping_mul(0x735a_2d97);
    a ^= a >> 15;
    f64::from(a >> 8) / 16_777_216.0
}

/// Die Kurve zwischen ihren Stützstellen: kubisch über `log₂ f`, ohne Überschwingen.
fn kurve(st: &[(f64, f64)], hz: f64) -> f64 {
    let x = hz.max(1.0).log2();
    let ort = |i: usize| st[i].0.log2();
    let n = st.len();
    if x <= ort(0) {
        return st[0].1;
    }
    if x >= ort(n - 1) {
        return st[n - 1].1;
    }
    let i = (0..n - 2).find(|&i| x <= ort(i + 1)).unwrap_or(n - 2);
    let steigung = |k: usize| (st[k + 1].1 - st[k].1) / (ort(k + 1) - ort(k));
    let tangente = |k: usize| {
        if k == 0 || k == n - 1 {
            return 0.0;
        }
        let (a, b) = (steigung(k - 1), steigung(k));
        if a * b <= 0.0 {
            0.0
        } else {
            2.0 * a * b / (a + b)
        }
    };
    let h = ort(i + 1) - ort(i);
    let t = (x - ort(i)) / h;
    let (t2, t3) = (t * t, t * t * t);
    (2.0 * t3 - 3.0 * t2 + 1.0) * st[i].1
        + (t3 - 2.0 * t2 + t) * h * tangente(i)
        + (3.0 * t2 - 2.0 * t3) * st[i + 1].1
        + (t3 - t2) * h * tangente(i + 1)
}

/// Der Betrag der Box in Dezibel, noch ohne den Tiefton.
fn betrag_db(art: usize) -> impl Fn(f64) -> f64 {
    let b = &BOXEN[art.min(3)];
    let mut z = 0x1d0c_u32.wrapping_mul(b.saat);
    // Eigenschwingungen der Membran: Frequenz, Höhe, Güte.
    let mut moden = Vec::new();
    let mut hz = 360.0f64;
    while b.saat > 0 && hz < 11_000.0 {
        let stark = 0.8 + 2.6 * (hz / 1_400.0).min(1.0);
        let hoehe = 2.0 * (2.0 * zufall(&mut z) - 1.0) * stark;
        moden.push((hz, hoehe, 3.0 + 7.0 * zufall(&mut z)));
        hz *= 1.10 + 0.07 * zufall(&mut z);
    }
    move |hz: f64| {
        let schwingungen: f64 = if hz < 40.0 {
            0.0
        } else {
            moden
                .iter()
                .map(|(f, db, q)| db / (1.0 + (q * (hz / f - f / hz)).powi(2)))
                .sum()
        };
        let praesenz = b.praesenz / (1.0 + (2_600.0 / hz.max(20.0)).powi(2));
        kurve(b.kurve, hz) + praesenz + schwingungen
    }
}

/// Die Antwort der Box, so laut wie ihr Eingang (gemessen an rosa Rauschen von 90 Hz bis 9 kHz).
pub(super) fn antwort(art: usize, rate: f32) -> Box<[f32]> {
    let rate = f64::from(rate);
    let laenge = 256 * ((rate / 50_000.0).ceil() as usize).clamp(1, 4);
    let n = 16 * laenge;
    let betrag = betrag_db(art);
    let mut re = vec![0.0f64; n];
    let mut im = vec![0.0f64; n];
    for k in 0..=n / 2 {
        re[k] = betrag(k as f64 * rate / n as f64) * LN_10 / 20.0;
        re[(n - k) % n] = re[k];
    }
    // Der Logarithmus des Betrags ist reell und gerade: hin ist hier dasselbe wie zurück. Das Cepstrum gefaltet ergibt
    // den Logarithmus der mindestphasigen Antwort.
    fft(&mut re, &mut im);
    for (k, r) in re.iter_mut().enumerate() {
        *r *= match k {
            0 => 1.0,
            k if k == n / 2 => 1.0,
            k if k < n / 2 => 2.0,
            _ => 0.0,
        } / n as f64;
    }
    im.fill(0.0);
    fft(&mut re, &mut im);
    let (mut laut, mut gewicht) = (0.0, 0.0);
    for k in 0..n {
        let (b, phase) = (re[k].exp(), im[k]);
        let hz = k as f64 * rate / n as f64;
        if (90.0..9_000.0).contains(&hz) {
            let f = (hz / 1_500.0).powi(2);
            let w = (1.0 + f) / (1.0 + 0.5 * f) / hz;
            laut += w * b * b;
            gewicht += w;
        }
        // Konjugiert: Dann ist die nächste Transformation die Umkehrung.
        re[k] = b * phase.cos();
        im[k] = -b * phase.sin();
    }
    fft(&mut re, &mut im);
    let mass = (gewicht / laut).sqrt() / n as f64;
    re.iter()
        .take(laenge)
        .enumerate()
        .map(|(i, x)| {
            let u = (i as f64 / laenge as f64 - 0.7) / 0.3;
            let fenster = if u <= 0.0 {
                1.0
            } else {
                0.5 + 0.5 * (u * PI).cos()
            };
            (x * mass * fenster) as f32
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gang_db(h: &[f32], rate: f64, hz: f64) -> f64 {
        let (mut re, mut im) = (0.0, 0.0);
        for (n, x) in h.iter().enumerate() {
            let w = std::f64::consts::TAU * hz * n as f64 / rate;
            re += f64::from(*x) * w.cos();
            im -= f64::from(*x) * w.sin();
        }
        20.0 * re.hypot(im).log10()
    }

    /// Die kurze Antwort trägt die ganze Kurve, bei jeder Abtastrate: Präsenz um 3 kHz, steil zu ab 5 kHz. Verglichen wird
    /// gegen das Mittel über das Band; an einer einzelnen Stelle als Bezug hinge deren eigener Fehler an allen anderen.
    #[test]
    fn boxen_treffen_ihre_kurve() {
        for art in 0..4 {
            for rate in [44_100.0f32, 48_000.0, 96_000.0] {
                let (h, soll) = (antwort(art, rate), betrag_db(art));
                let g = |hz| gang_db(&h, f64::from(rate), hz) - soll(hz);
                let mittel = (0..40)
                    .map(|i| g(200.0 * 30.0f64.powf(f64::from(i) / 39.0)))
                    .sum::<f64>()
                    / 40.0;
                for hz in [
                    100.0, 150.0, 250.0, 400.0, 700.0, 1_000.0, 2_300.0, 3_000.0, 5_500.0, 9_000.0,
                ] {
                    let abweichung = g(hz) - mittel;
                    assert!(
                        abweichung.abs() < 0.8,
                        "Box {art}, {rate}, {hz} Hz: {abweichung}"
                    );
                }
                // Keine unnötige Laufzeit: Die Spitze kommt in den ersten 0,1 ms, und nach einer Millisekunde sind neun
                // Zehntel der Energie heraus. Der Rest ist die Resonanz des Gehäuses, sie klingt länger.
                let energie = |t: &[f32]| t.iter().map(|x| f64::from(x * x)).sum::<f64>();
                let frames = |ms: f32| (ms * rate / 1_000.0).ceil() as usize;
                assert!(
                    energie(&h[..frames(1.0)]) > 0.9 * energie(&h),
                    "Box {art}, {rate}"
                );
                let hoch = |t: &[f32]| t.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                assert_eq!(hoch(&h[..frames(0.1)]), hoch(&h), "Box {art}, {rate}");
            }
        }
        let h = antwort(0, 48_000.0);
        assert!(gang_db(&h, 48_000.0, 9_000.0) < gang_db(&h, 48_000.0, 3_000.0) - 25.0);
    }
}
