//! Die Wellentafeln von Phlegethon: zwölf Tafeln mit je 32 Formen, alle selbst gerechnet.
//!
//! Jede Form ist eine Reihe aus bis zu 512 Obertönen. Aus ihr entsteht eine Pyramide von [`STUFEN`] Fassungen im Abstand
//! einer halben Oktave, jede nur mit den Obertönen, die in ihrer Lage noch unter die Grenze passen. Gelesen wird mit
//! kubischen B-Splines (vier Stützstellen); damit die Kurve genau durch die Reihe geht, sind die Stützstellen vorab um
//! `1/sinc⁴(k/N)` entzerrt. Zwischen Formen und zwischen Stufen wird geblendet, nie gesprungen.

use crate::analyze::fft::fft;
use std::f64::consts::{PI, TAU};
use std::sync::OnceLock;

/// So viele Tafeln gibt es, in der Reihenfolge der Stufen von `phlegethon.table1` (`katalog.rs`, `WELLENTAFELN`). Die
/// Nummer steht in Projekten: neue nur anhängen.
pub const TAFELN: usize = 12;
/// Formen je Tafel.
pub const FORMEN: usize = 32;
/// Stufen der Pyramide.
pub const STUFEN: usize = 18;
/// Obertöne je Stufe, im Abstand einer halben Oktave.
pub const OBERTOENE: [u16; STUFEN] = [
    512, 362, 256, 181, 128, 90, 64, 45, 32, 22, 16, 11, 8, 5, 4, 3, 2, 1,
];
/// Stützstellen je Umlauf als Zweierexponent: mindestens elfmal so viele wie Obertöne. Die vier Bassstufen haben vier-
/// bis elfmal so viele; dort sind die höchsten Obertöne ohnehin leise.
pub const BITS: [u8; STUFEN] = [11, 11, 11, 11, 11, 10, 10, 9, 9, 8, 8, 7, 7, 6, 6, 6, 6, 6];
const REIHE: usize = 512;
/// Stützstellen, die über den Umlauf hinausstehen: eine davor, zwei dahinter. So liest der Kern ohne Umbruch.
const RAND: usize = 3;
/// Abtastung der Formen, die als Funktion der Zeit gegeben sind.
const ZEITPUNKTE: usize = 8192;

/// Wo eine Stufe innerhalb einer Form beginnt; der letzte Eintrag ist die Länge der ganzen Form.
const STUFE_AB: [usize; STUFEN + 1] = {
    let mut ab = [0usize; STUFEN + 1];
    let mut l = 0;
    while l < STUFEN {
        ab[l + 1] = ab[l] + (1usize << BITS[l]) + RAND;
        l += 1;
    }
    ab
};
/// Werte je Tafel.
const TAFEL_WERTE: usize = STUFE_AB[STUFEN] * FORMEN;
/// Tafeln je Rechenfaden beim Bau.
const JE_FADEN: usize = 3;

/// Länge der Kantenkorrektur in Werten.
pub const KANTE: usize = 12;
/// Zwischenlagen der Kantenkorrektur je Wert.
const KANTE_LAGEN: usize = 64;

/// Was eine Kante an den Nachbarwerten ändert: je Zwischenlage [`KANTE`] Beiträge für den Sprung, den Knick und die
/// Krümmung (Rest zwischen der bandbegrenzten und der idealen Sprung-, Rampen- und Parabelfunktion).
#[derive(Debug)]
pub struct Kantentafel {
    lagen: Box<[[[f32; KANTE]; 3]]>,
}

impl Kantentafel {
    fn neu() -> Self {
        // Fensterfilter mit der Grenze 0,42 der Rate, danach dreimal aufsummiert (Trapezregel).
        let m = KANTE * KANTE_LAGEN;
        let schritt = 1.0 / KANTE_LAGEN as f64;
        let ort = |i: usize| (i as f64 - m as f64 / 2.0) * schritt;
        let stoss: Vec<f64> = (0..=m)
            .map(|i| {
                let x = PI * 0.84 * ort(i);
                let sinc = if x == 0.0 { 1.0 } else { x.sin() / x };
                let r = 2.0 * i as f64 / m as f64 - 1.0;
                sinc * bessel(7.0 * (1.0 - r * r).max(0.0).sqrt())
            })
            .collect();
        let stamm = |v: &[f64]| -> Vec<f64> {
            let mut s = 0.0;
            let mut aus = vec![0.0];
            for paar in v.windows(2) {
                s += 0.5 * (paar[0] + paar[1]) * schritt;
                aus.push(s);
            }
            aus
        };
        let mut sprung = stamm(&stoss);
        let ende = sprung[m];
        for w in &mut sprung {
            *w /= ende;
        }
        let knick = stamm(&sprung);
        let bogen = stamm(&knick);
        // Der Rest zur Rampe und zur Parabel; was die endliche Länge am Rand übrig lässt, geht gerade auf null.
        let rest = |v: &[f64], ideal: &dyn Fn(f64) -> f64| -> Vec<f64> {
            let r: Vec<f64> = v
                .iter()
                .enumerate()
                .map(|(i, w)| w - ideal(ort(i).max(0.0)))
                .collect();
            let (a, b) = (r[0], r[m]);
            r.iter()
                .enumerate()
                .map(|(i, w)| w - a - (b - a) * i as f64 / m as f64)
                .collect()
        };
        let knick = rest(&knick, &|x| x);
        let bogen = rest(&bogen, &|x| 0.5 * x * x);
        let lagen = (0..=KANTE_LAGEN)
            .map(|p| {
                let platz = |j: usize| j * KANTE_LAGEN + p;
                [
                    core::array::from_fn(|j| {
                        (sprung[platz(j)] - if j >= KANTE / 2 { 1.0 } else { 0.0 }) as f32
                    }),
                    core::array::from_fn(|j| knick[platz(j)] as f32),
                    core::array::from_fn(|j| bogen[platz(j)] as f32),
                ]
            })
            .collect();
        Self { lagen }
    }

    /// Addiert eine Kante, die `bruch` Werte (0 bis 1) vor dem Wert `KANTE / 2` von `ziel` liegt. `d`: Sprung, Knick und
    /// Krümmung je Wert. Echtzeit-fest.
    #[inline]
    pub fn addiere(&self, ziel: &mut [f32; KANTE], bruch: f32, d: [f32; 3]) {
        let p = bruch.clamp(0.0, 1.0) * KANTE_LAGEN as f32;
        let i = (p as usize).min(KANTE_LAGEN - 1);
        let f = p - i as f32;
        let (Some(a), Some(b)) = (self.lagen.get(i), self.lagen.get(i + 1)) else {
            return;
        };
        for (r, d) in d.into_iter().enumerate() {
            for (z, (a, b)) in ziel.iter_mut().zip(a[r].iter().zip(&b[r])) {
                *z += d * (a + (b - a) * f);
            }
        }
    }
}

/// Die Besselfunktion nullter Ordnung am imaginären Argument (Kaiserfenster), als Potenzreihe.
fn bessel(x: f64) -> f64 {
    let (mut summe, mut glied) = (1.0, 1.0);
    for k in 1..40 {
        glied *= (x / (2.0 * f64::from(k))).powi(2);
        summe += glied;
    }
    summe
}

/// Alle Tafeln und die Kantenkorrektur.
#[derive(Debug)]
pub struct Wellentafeln {
    werte: Box<[f32]>,
    pub kante: Kantentafel,
    /// Ob der Prozessor AVX2 kann; gefragt wird beim Bau, nie im Callback.
    #[cfg(target_arch = "x86_64")]
    pub avx2: bool,
}

impl Wellentafeln {
    fn neu() -> Self {
        let mut werte = vec![0.0f32; TAFEL_WERTE * TAFELN].into_boxed_slice();
        // Im Browser gibt es keine Fäden: dieselben Tafeln, eine nach der anderen.
        #[cfg(target_arch = "wasm32")]
        for (i, tafel) in werte.chunks_mut(TAFEL_WERTE).enumerate() {
            baue(i, tafel);
        }
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::scope(|s| {
            for (teil, stueck) in werte.chunks_mut(TAFEL_WERTE * JE_FADEN).enumerate() {
                s.spawn(move || {
                    for (i, tafel) in stueck.chunks_mut(TAFEL_WERTE).enumerate() {
                        baue(teil * JE_FADEN + i, tafel);
                    }
                });
            }
        });
        Self {
            werte,
            kante: Kantentafel::neu(),
            #[cfg(target_arch = "x86_64")]
            avx2: std::arch::is_x86_feature_detected!("avx2"),
        }
    }

    /// Eine Form in einer Stufe: `2^BITS + 3` Stützstellen, die erste gehört zum Platz −1. Echtzeit-fest; eine
    /// ungültige Nummer nimmt die letzte.
    #[inline]
    pub fn form(&self, tafel: usize, stufe: usize, form: usize) -> &[f32] {
        let (tafel, stufe) = (tafel.min(TAFELN - 1), stufe.min(STUFEN - 1));
        let laenge = STUFE_AB[stufe + 1] - STUFE_AB[stufe];
        let ab = tafel * TAFEL_WERTE + STUFE_AB[stufe] * FORMEN + form.min(FORMEN - 1) * laenge;
        self.werte.get(ab..ab + laenge).unwrap_or(&[])
    }
}

static ALLE: OnceLock<Wellentafeln> = OnceLock::new();

/// Die Tafeln; der erste Ruf rechnet sie. Nur im Steuerpfad.
pub fn tafeln() -> &'static Wellentafeln {
    ALLE.get_or_init(Wellentafeln::neu)
}

/// Die Tafeln, wenn sie schon gerechnet sind. Echtzeit-fest.
#[inline]
pub fn bereit() -> Option<&'static Wellentafeln> {
    ALLE.get()
}

/// Eine Form als Reihe: je Oberton `(Kosinusanteil, Sinusanteil)`, Platz 0 gehört zum Grundton.
type Reihe = Vec<(f64, f64)>;
/// Zwei Rechenpuffer der FFT.
type Puffer = (Vec<f64>, Vec<f64>);

/// Rechnet eine ganze Tafel in ihren Platz.
fn baue(tafel: usize, aus: &mut [f32]) {
    let mut puffer = Puffer::default();
    let mut reihen: Vec<Reihe> = (0..FORMEN).map(|i| reihe(tafel, i, &mut puffer)).collect();
    for paar in reihen.as_chunks_mut::<2>().0 {
        normiere(paar, &mut puffer);
    }
    for (l, bits) in BITS.iter().enumerate() {
        let n = 1usize << bits;
        let entzerrung: Vec<f64> = (1..=usize::from(OBERTOENE[l]))
            .map(|k| {
                let w = PI * k as f64 / n as f64;
                (w / w.sin()).powi(4)
            })
            .collect();
        let stufe = &mut aus[STUFE_AB[l] * FORMEN..STUFE_AB[l + 1] * FORMEN];
        for (paar, ziel) in reihen
            .as_chunks::<2>()
            .0
            .iter()
            .zip(stufe.chunks_exact_mut(2 * (n + RAND)))
        {
            synthese(&paar[0], &paar[1], &entzerrung, n, &mut puffer);
            let (erste, zweite) = ziel.split_at_mut(n + RAND);
            for (ziel, quelle) in [(erste, &puffer.0), (zweite, &puffer.1)] {
                for (i, z) in ziel.iter_mut().enumerate() {
                    *z = quelle[(i + n - 1) % n] as f32;
                }
            }
        }
    }
}

/// Zwei Reihen auf einmal in die Zeit: Der erste Puffer wird die erste, der zweite die zweite. `gewicht` gilt je
/// Oberton und nennt zugleich, wie viele es sind.
fn synthese(a: &Reihe, b: &Reihe, gewicht: &[f64], n: usize, (re, im): &mut Puffer) {
    re.clear();
    re.resize(n, 0.0);
    im.clear();
    im.resize(n, 0.0);
    for (i, ((g, (a1, b1)), (a2, b2))) in gewicht.iter().zip(a).zip(b).enumerate() {
        // Spektrum von x1 + i·x2; die Rückrichtung rechnet die Vorwärts-FFT über die konjugierten Werte.
        let k = i + 1;
        re[k] = 0.5 * g * (a1 + b2);
        im[k] = -0.5 * g * (a2 - b1);
        re[n - k] = 0.5 * g * (a1 - b2);
        im[n - k] = -0.5 * g * (a2 + b1);
    }
    fft(re, im);
    for w in im.iter_mut() {
        *w = -*w;
    }
}

/// Alle Formen klingen gleich laut (Effektivwert 0,5), keine geht über eine Spitze von 1,4.
fn normiere(paar: &mut [Reihe], puffer: &mut Puffer) {
    let [a, b] = paar else {
        return;
    };
    synthese(a, b, &[1.0; REIHE], 2048, puffer);
    for (reihe, zeit) in [(a, &puffer.0), (b, &puffer.1)] {
        let effektiv = (reihe.iter().map(|(a, b)| a * a + b * b).sum::<f64>() * 0.5).sqrt();
        let spitze = zeit.iter().fold(0.0f64, |m, w| m.max(w.abs()));
        let g = (0.5 / effektiv).min(1.4 / spitze);
        for (a, b) in reihe.iter_mut() {
            *a *= g;
            *b *= g;
        }
    }
}

/// Weicher Übergang 0 … 1.
fn glatt(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Eine Glocke um `r` mit der Breite `w`.
fn glocke(k: f64, r: f64, w: f64) -> f64 {
    let d = (k - r) / w;
    (-d * d).exp()
}

/// Zwischen den Zeilen einer Liste, weich von Zeile zu Zeile.
fn weg<const N: usize>(liste: &[[f64; N]], x: f64) -> [f64; N] {
    let s = x.clamp(0.0, 1.0) * (liste.len() - 1) as f64;
    let i = (s as usize).min(liste.len() - 2);
    let u = glatt(s - i as f64);
    core::array::from_fn(|j| liste[i][j] + (liste[i + 1][j] - liste[i][j]) * u)
}

/// Eine feste Zufallszahl 0 … 1 (dieselbe Rechnung wie in der Oberfläche).
fn los(s: u32) -> f64 {
    let mut x = s.wrapping_add(0x9E37_79B9);
    x = (x ^ (x >> 16)).wrapping_mul(0x85EB_CA6B);
    x = (x ^ (x >> 13)).wrapping_mul(0xC2B2_AE35);
    f64::from(x ^ (x >> 16)) / 4_294_967_296.0
}

/// Die vier Resonanzen der Vokale U, O, A, E und I in Hertz, bei einem Grundton von 110 Hz.
pub const VOKALE: [[f64; 4]; 5] = [
    [310.0, 870.0, 2250.0, 3300.0],
    [480.0, 860.0, 2410.0, 3400.0],
    [740.0, 1180.0, 2600.0, 3600.0],
    [500.0, 1880.0, 2550.0, 3650.0],
    [280.0, 2290.0, 3010.0, 3800.0],
];
pub const VOKAL_PEGEL: [[f64; 4]; 5] = [
    [1.0, 0.35, 0.06, 0.03],
    [1.0, 0.55, 0.08, 0.04],
    [1.0, 0.75, 0.25, 0.10],
    [1.0, 0.55, 0.40, 0.15],
    [1.0, 0.35, 0.45, 0.25],
];
/// Die Obertöne der neun Orgelzüge und acht Mischungen davon (0 bis 8 je Zug).
const ZUEGE: [usize; 9] = [1, 3, 2, 4, 6, 8, 10, 12, 16];
const ORGEL: [[f64; 9]; 8] = [
    [8.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    [8.0, 0.0, 8.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    [8.0, 8.0, 8.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    [6.0, 0.0, 8.0, 6.0, 0.0, 3.0, 0.0, 0.0, 0.0],
    [8.0, 3.0, 8.0, 5.0, 3.0, 2.0, 4.0, 5.0, 8.0],
    [0.0, 0.0, 8.0, 8.0, 8.0, 8.0, 0.0, 0.0, 0.0],
    [8.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 6.0, 8.0],
    [8.0, 8.0, 8.0, 8.0, 8.0, 8.0, 8.0, 8.0, 8.0],
];
/// Die Teiltöne des Glases.
const GLAS: [usize; 7] = [5, 11, 18, 27, 37, 49, 63];

/// Eine Reihe nur aus Sinusanteilen.
fn sinusreihe(f: impl Fn(f64) -> f64) -> Reihe {
    (1..=REIHE).map(|k| (0.0, f(k as f64))).collect()
}

/// Form `i` der Tafel als Reihe.
fn reihe(tafel: usize, i: usize, puffer: &mut Puffer) -> Reihe {
    let x = i as f64 / (FORMEN - 1) as f64;
    match tafel {
        0 => grundform(i),
        // Resonanz: eine Säge durch ein zweipoliges Filter, dessen Ecke wandert.
        1 => {
            let r = 1.3 * 26.0f64.powf(x);
            sinusreihe(|k| {
                let v = k / r;
                let h = ((1.0 - v * v).powi(2) + (v / 5.0).powi(2)).sqrt();
                1.0 / (h * (1.0 + 0.4 * v * v).sqrt() * k)
            })
        }
        2 => {
            let f = weg(&VOKALE.map(|z| z.map(f64::ln)), x).map(f64::exp);
            let g = weg(&VOKAL_PEGEL, x);
            sinusreihe(|k| {
                let hz = 110.0 * k;
                let summe: f64 = f
                    .iter()
                    .zip(&g)
                    .map(|(f, g)| g / (1.0 + ((hz - f) / (60.0 + 0.05 * f)).powi(2)))
                    .sum();
                (0.02 + summe) / k.powf(0.3) + koerper(k, 0.45, 0.20)
            })
        }
        3 => {
            let r = 1.5 * 9.0f64.powf(x);
            sinusreihe(|k| {
                glocke(k, r, 0.8 + 0.11 * r)
                    + 0.55 * glocke(k, 2.63 * r, 0.9 + 0.13 * r)
                    + 0.25 * glocke(k, 4.4 * r, 1.0 + 0.16 * r)
                    + koerper(k, 0.75, 0.25)
            })
        }
        4 => {
            let mut aus = vec![(0.0, 0.0); REIHE];
            for (k, g) in ZUEGE.iter().zip(&weg(&ORGEL, x)) {
                aus[k - 1].1 += g / 8.0;
            }
            aus
        }
        5 => {
            let mut aus = vec![(0.0, 0.0); REIHE];
            aus[0].1 = 1.0;
            aus[1].1 = 0.35 * (1.0 - x);
            aus[2].1 = 0.2 * glatt(2.0 * x);
            for (j, h) in GLAS.iter().enumerate() {
                let d = 3.2 * (x - j as f64 / 7.0);
                let laut = if j < 3 { 0.9 } else { 0.7 };
                let g = laut * (-d * d).exp() + 0.22 * glatt(1.6 * x - 0.12 * (j + 1) as f64);
                aus[h - 1].1 += g;
                aus[*h].1 += 0.45 * g * x;
                aus[h - 2].1 += 0.30 * g * x;
            }
            aus
        }
        // Saite: Die Zupfstelle wandert zum Steg.
        6 => {
            let q = 0.5 * 0.09f64.powf(x);
            sinusreihe(|k| (PI * k * q).sin() / k.powf(1.7 - 0.55 * x))
        }
        7 => {
            let (a, b) = (2.4 * glatt(2.0 * x), 2.6 * glatt(2.0 * x - 1.0));
            aus_der_zeit(puffer, |t| (t + a * t.sin() + b * (4.0 * t).sin()).sin())
        }
        8 => {
            let g = 1.1 * 11.0f64.powf(x);
            aus_der_zeit(puffer, |t| (g * t.sin() + 0.6 * x).sin())
        }
        // Knurren: eine Resonanz im harten Sättiger.
        9 => {
            let r = 1.6 * 9.0f64.powf(x);
            let vorher = sinusreihe(|k| {
                if k > 64.0 {
                    0.0
                } else {
                    0.62 / k + (0.55 + 0.25 * x) * glocke(k, r, 0.7 + 0.1 * r)
                }
            });
            let still = vec![(0.0, 0.0); REIHE];
            synthese(&vorher, &still, &[1.0; 64], ZEITPUNKTE, puffer);
            for w in &mut puffer.0 {
                *w = ((1.4 + 1.6 * x) * *w).tanh();
            }
            zurueck(puffer, 0.0)
        }
        // Kanten: ein Sinus und eine Säge in immer gröberen Stufen.
        10 => {
            let n = 32.0 * (3.0f64 / 32.0).powf(x);
            aus_der_zeit(puffer, |t| {
                let q = ((t / TAU * n).floor() + 0.5) / n;
                (TAU * q).sin() + 0.8 * (0.5 - q)
            })
        }
        // Glut: Jeder Teilton atmet in seinem eigenen Schritt.
        _ => (1..=REIHE)
            .map(|k| {
                if k == 1 {
                    return (0.0, 1.0);
                }
                let s = 3 * (k as u32 - 1);
                let w = 0.5 + 0.5 * (TAU * ((0.5 + 2.0 * los(s + 1)) * x + los(s + 2))).sin();
                let a = (0.08 + 0.92 * w * w) / (k as f64).powf(0.85);
                let phase = TAU * los(s + 3);
                (a * phase.sin(), a * phase.cos())
            })
            .collect(),
    }
}

/// Der feste Anteil an Grundton und Oktave, damit eine Formantform Körper hat.
fn koerper(k: f64, grundton: f64, oktave: f64) -> f64 {
    match k as u32 {
        1 => grundton,
        2 => oktave,
        _ => 0.0,
    }
}

fn grundform(i: usize) -> Reihe {
    if i < 10 {
        let r = (-5.0 * 0.5f64.powi(i as i32)).exp();
        return sinusreihe(|k| r.powf(k - 1.0) / k);
    }
    if i <= 20 {
        let m = (i - 10) as f64 / 10.0;
        return sinusreihe(|k| (1.0 - m * if k % 2.0 == 0.0 { 1.0 } else { -1.0 }) / k);
    }
    let breite = 0.5 * 0.08f64.powf((i - 20) as f64 / 11.0);
    (1..=REIHE)
        .map(|k| {
            let w = TAU * k as f64 * breite;
            (w.sin() / k as f64, (1.0 - w.cos()) / k as f64)
        })
        .collect()
}

/// Die Reihe einer Funktion der Zeit (`t` im Bogenmass); der Gleichanteil fällt weg.
fn aus_der_zeit(puffer: &mut Puffer, f: impl Fn(f64) -> f64) -> Reihe {
    puffer.0.clear();
    puffer
        .0
        .extend((0..ZEITPUNKTE).map(|i| f(TAU * (i as f64 + 0.5) / ZEITPUNKTE as f64)));
    zurueck(puffer, 0.5)
}

/// Die Reihe des ersten Puffers; `versatz`: Bruchteil eines Schritts, um den seine Abtastung nach null beginnt.
fn zurueck((re, im): &mut Puffer, versatz: f64) -> Reihe {
    let n = re.len();
    im.clear();
    im.resize(n, 0.0);
    fft(re, im);
    (1..=REIHE)
        .map(|k| {
            let (s, c) = (-TAU * k as f64 * versatz / n as f64).sin_cos();
            let (r, i) = (re[k] * c - im[k] * s, re[k] * s + im[k] * c);
            (2.0 * r / n as f64, -2.0 * i / n as f64)
        })
        .collect()
}

/// Die Reihe einer fertigen Form, für die Stützwerte der Oberfläche.
#[cfg(test)]
pub fn reihe_normiert(tafel: usize, form: usize) -> Vec<(f64, f64)> {
    let mut puffer = Puffer::default();
    let mut paar = [
        reihe(tafel, form, &mut puffer),
        reihe(tafel, form, &mut puffer),
    ];
    normiere(&mut paar, &mut puffer);
    let [a, _] = paar;
    a
}
