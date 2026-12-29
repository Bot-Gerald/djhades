//! Der Rechenkern der Stimmformung: untersucht eine Gesangsaufnahme und setzt sie aus tonhöhensynchronen Körnern neu
//! zusammen.
//!
//! Analyse-Pfad, läuft nur in einem Worker. Zwei Teile:
//! * [`Stimmspur::analysiere`]: PCM, abgetrennte Luft, Periodenmarken mit zerlegter Tonhöhe, Silben, Bandhüllkurven.
//! * [`Stimme`]: ein laufender Ton über einer Stimmspur, Zustand in der [`Werkbank`].

use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Abgebrochen;

// ── Masse

/// Innerer Schritt in Frames; an ihn ist alles gebunden, nichts an die Blockgröße des Wirts.
pub const BLOCK: usize = 32;
const TAPS: usize = 16;
const PHASEN: usize = 256;
/// Stufen des gedehnten Lesekerns: Skala 1, 0,89, 0,79 … 0,5 (je zwei Halbtöne).
const STUFEN: usize = 7;
/// Polster vor und hinter dem PCM einer Stimmspur, damit das Lesefenster am Rand nie klemmt.
pub const RAND: usize = 64;
/// Unterstimmen je Ton (Harmonien mal Verdopplung).
pub const UNTER: usize = 8;
/// Gleichzeitige Körner je Unterstimme. Die Flanken sind auf 2,5 Kornabstände begrenzt, also genügen sechs.
const KOERNER: usize = 6;
pub const BAENDER: usize = 20;
/// Raster der Bandhüllkurven in Frames.
pub const BANDSCHRITT: usize = 64;
pub const REGLER: usize = 30;
const HANN: usize = 512;
const SAEGEN: usize = 5;
/// Kleinster Betrag eines Filterzustands; darunter wird auf 0 gesetzt (Denormals).
const STILL: f32 = 1.0e-18;

// ── Regler

pub const HOEHEN: usize = 0;
pub const KOPF: usize = 1;
pub const TONFANG: usize = 2;
pub const NACHLAUF: usize = 3;
pub const VERDOPPLUNG: usize = 4;
pub const WAERME: usize = 5;
// Platz 6 („Raum“) wirkt hier nicht: Der Raum kommt aus dem Schnitt.
pub const PEGEL: usize = 7;
pub const ART: usize = 8;
pub const ZIEL: usize = 9;
pub const GRUNDTON: usize = 10;
pub const TONLEITER: usize = 11;
pub const TONHOEHE: usize = 12;
pub const DRIFT: usize = 13;
pub const VIBRATO_ALT: usize = 14;
pub const VIBRATO: usize = 15;
pub const VIBRATO_HZ: usize = 16;
pub const STIMMEN: usize = 17;
pub const STREUUNG: usize = 18;
pub const HARMONIE: usize = 19;
pub const HARMONIEPEGEL: usize = 20;
pub const TEMPO: usize = 21;
pub const HALTEN: usize = 22;
pub const ANFANG: usize = 23;
pub const STOTTERN: usize = 24;
pub const TORLAENGE: usize = 25;
pub const ATEM: usize = 26;
pub const RAUHEIT: usize = 27;
pub const TRAEGER: usize = 28;
pub const ANSTIEG: usize = 29;

pub type Werte = [f32; REGLER];

#[derive(Clone, Copy, Debug)]
struct Reglerdef {
    min: f32,
    max: f32,
    stufen: bool,
    vorgabe: f32,
}

const fn d(min: f32, max: f32, stufen: bool, vorgabe: f32) -> Reglerdef {
    Reglerdef {
        min,
        max,
        stufen,
        vorgabe,
    }
}

/// Bereich und Vorgabe je Regler; der Platz ist der Index.
static TAFEL: [Reglerdef; REGLER] = [
    d(-1.0, 1.0, false, 0.0),    // Höhen
    d(-12.0, 12.0, false, 0.0),  // Kopf
    d(0.0, 1.0, false, 0.4),     // Tonfang
    d(0.01, 4.0, false, 0.12),   // Nachlauf
    d(0.0, 1.0, false, 0.0),     // Verdopplung
    d(0.0, 1.0, false, 0.0),     // Wärme
    d(0.0, 1.0, false, 0.2),     // Raum (ohne Wirkung)
    d(-36.0, 12.0, false, 0.0),  // Pegel
    d(0.0, 1.0, true, 0.0),      // Art
    d(0.0, 3.0, true, 0.0),      // Ziel
    d(0.0, 11.0, true, 9.0),     // Grundton
    d(0.0, 6.0, true, 0.0),      // Tonleiter
    d(-24.0, 24.0, false, 0.0),  // Tonhöhe
    d(0.0, 1.5, false, 1.0),     // Drift
    d(0.0, 2.0, false, 1.0),     // Vibrato der Aufnahme
    d(0.0, 100.0, false, 0.0),   // Vibrato
    d(3.0, 8.0, false, 5.5),     // Vibratotempo
    d(1.0, 8.0, true, 1.0),      // Stimmen
    d(0.0, 1.0, false, 0.5),     // Streuung
    d(0.0, 7.0, true, 0.0),      // Harmonie
    d(0.0, 1.0, false, 0.6),     // Harmoniepegel
    d(0.1, 2.0, false, 1.0),     // Dehnen
    d(0.0, 2.0, true, 0.0),      // Halten
    d(0.0, 1.0, false, 0.0),     // Anfang
    d(0.0, 5.0, true, 0.0),      // Stottern
    d(0.1, 1.0, false, 0.85),    // Torlänge
    d(-36.0, 9.0, false, 0.0),   // S und Atem
    d(0.0, 1.0, false, 0.0),     // Rauheit
    d(0.0, 1.0, false, 0.0),     // Träger
    d(0.001, 2.0, false, 0.003), // Anstieg
];

pub fn vorgaben() -> Werte {
    let mut w = [0.0; REGLER];
    for (z, d) in w.iter_mut().zip(TAFEL.iter()) {
        *z = d.vorgabe;
    }
    w
}

/// Klemmt jeden Wert auf seinen Bereich; Nicht-Endliches fällt auf die Vorgabe.
#[inline]
pub fn begrenzt(werte: &Werte) -> Werte {
    let mut w = *werte;
    for (z, d) in w.iter_mut().zip(TAFEL.iter()) {
        *z = if z.is_finite() {
            z.clamp(d.min, d.max)
        } else {
            d.vorgabe
        };
    }
    w
}

/// Tonleitern als Stufen in Halbtönen, dazu die siebenstufige Mutterleiter für Harmonien.
const LEITERN: [&[i32]; 7] = [
    &[0, 2, 3, 5, 7, 8, 10],
    &[0, 2, 4, 5, 7, 9, 11],
    &[0, 2, 3, 5, 7, 8, 11],
    &[0, 1, 3, 5, 7, 8, 10],
    &[0, 2, 3, 5, 7, 9, 10],
    &[0, 3, 5, 7, 10],
    &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
];
const MUTTER: [usize; 7] = [0, 1, 2, 3, 4, 0, 0];
/// Harmonien als Schritte in der siebenstufigen Leiter; die erste Stimme ist immer die Leitstimme.
const HARMONIEN: [&[i32]; 8] = [
    &[0],
    &[0, 2],
    &[0, 4],
    &[0, 2, 4],
    &[0, 2, 4, -7],
    &[0, -7, 7],
    &[0, 2, -3, -7],
    &[0, -5],
];

/// Wie viele Stimmen eine Stufe von [`HARMONIE`] singt, die Leitstimme mitgezählt.
pub fn harmoniestimmen(stufe: u8) -> u8 {
    HARMONIEN
        .get(usize::from(stufe))
        .map_or(1, |h| h.len() as u8)
}

// ── Tafeln

/// Unveränderliche Rechentafeln; einmal je Auftrag gebaut, danach nur gelesen.
pub struct Tafeln {
    pub fs: f32,
    /// `[Stufe][Phase 0..=256][Tap]`, jede Zeile auf Summe 1.
    kern: Vec<[f32; TAPS]>,
    hann: Vec<f32>,
    band_g: [f32; BAENDER],
    band_a: [f32; BAENDER],
    pub band_hz: [f32; BAENDER],
    /// Leistung eines Sägezahns hinter jedem Band, je MIDI-Ton ([`saegekraft`]).
    saegekraft: Vec<[f32; BAENDER]>,
}

const BAND_K: f32 = 1.0 / 2.7;

/// Was die zwanzig Bänder (`g` je Band) von einem Sägezahn der Tonhöhe `hz` durchlassen: seine Obertöne unter 0,45 fs,
/// jeder mit der Leistung 2/(πh)², durch zwei Stufen Bandpass. Tief stehen die Obertöne dichter als die Bänder, hoch
/// fallen ganze Bänder zwischen zwei Obertöne.
fn saegekraft(hz: f32, fs: f32, g: &[f32; BAENDER]) -> [f32; BAENDER] {
    let mut kraft = [0.0f64; BAENDER];
    let obertoene = (0.45 * fs / hz) as u32;
    for h in 1..=obertoene.max(1) {
        let tan = f64::from(PI * (h as f32 * hz / fs).min(0.45)).tan();
        let voll = 2.0 / (std::f64::consts::PI * f64::from(h)).powi(2);
        for (kraft, g) in kraft.iter_mut().zip(g) {
            let t = tan / f64::from(*g);
            let stufe = 1.0 / (1.0 + ((t - 1.0 / t) / f64::from(BAND_K)).powi(2));
            *kraft += voll * stufe * stufe;
        }
    }
    kraft.map(|k| k as f32)
}

fn bessel_i0(x: f64) -> f64 {
    let (mut s, mut t, y) = (1.0, 1.0, x * x / 4.0);
    for k in 1..40 {
        t *= y / (k * k) as f64;
        s += t;
    }
    s
}

impl Tafeln {
    pub fn neu(fs: f32) -> Self {
        let mut kern = Vec::with_capacity(STUFEN * (PHASEN + 1));
        let beta = 7.4f64;
        for st in 0..STUFEN {
            // Grenze der Stufe: 24 kHz geteilt durch phi, eine Spur darunter.
            let skala = 2f64.powf(-(st as f64) / 6.0) * if st == 0 { 1.0 } else { 0.96 };
            for ph in 0..=PHASEN {
                let fr = ph as f64 / PHASEN as f64;
                let mut z = [0.0f64; TAPS];
                let mut summe = 0.0;
                for (i, c) in z.iter_mut().enumerate() {
                    let x = i as f64 - (TAPS as f64 / 2.0 - 1.0) - fr;
                    let u = x / (TAPS as f64 / 2.0);
                    let fenster = if u.abs() < 1.0 {
                        bessel_i0(beta * (1.0 - u * u).sqrt()) / bessel_i0(beta)
                    } else {
                        0.0
                    };
                    let p = std::f64::consts::PI * x * skala;
                    let sinc = if p.abs() < 1e-9 { 1.0 } else { p.sin() / p };
                    *c = sinc * fenster * skala;
                    summe += *c;
                }
                let mut zf = [0.0f32; TAPS];
                for (a, b) in zf.iter_mut().zip(z.iter()) {
                    *a = (b / summe) as f32;
                }
                if st == 0 && (ph == 0 || ph == PHASEN) {
                    zf = [0.0; TAPS];
                    zf[TAPS / 2 - 1 + usize::from(ph == PHASEN)] = 1.0;
                }
                kern.push(zf);
            }
        }
        let hann = (0..=HANN + 1)
            .map(|i| {
                let u = (i as f64 / HANN as f64).min(1.0);
                (0.5 + 0.5 * (std::f64::consts::PI * u).cos()) as f32
            })
            .collect();
        let (mut band_g, mut band_a, mut band_hz) =
            ([0.0; BAENDER], [0.0; BAENDER], [0.0; BAENDER]);
        for b in 0..BAENDER {
            let f = 110.0 * (10_000.0f32 / 110.0).powf(b as f32 / (BAENDER - 1) as f32);
            band_hz[b] = f;
            let g = (PI * (f / fs).min(0.45)).tan();
            band_g[b] = g;
            band_a[b] = 1.0 / (1.0 + g * (g + BAND_K));
        }
        let saegekraft = (0..128)
            .map(|ton| saegekraft(ton_zu_hz(ton as f32).min(0.2 * fs), fs, &band_g))
            .collect();
        Self {
            fs,
            kern,
            hann,
            band_g,
            band_a,
            band_hz,
            saegekraft,
        }
    }

    /// Wie laut `x` hinter jedem Band ist (Effektivwert), durch dieselben zwei Stufen Bandpass wie im Vocoder. Die ersten
    /// 50 ms schwingen nur ein. Steuerpfad.
    pub fn bandpegel(&self, x: &[f32]) -> [f32; BAENDER] {
        let ab = ((self.fs * 0.05) as usize).min(x.len() / 2);
        let mut z = [[0.0f32; BAENDER]; 4];
        let mut leistung = [0.0f64; BAENDER];
        for (i, x) in x.iter().enumerate() {
            let mut ein = [*x; BAENDER];
            for [i1, i2] in z.as_chunks_mut::<2>().0 {
                for k in 0..BAENDER {
                    let v1 = self.band_a[k] * (i1[k] + self.band_g[k] * (ein[k] - i2[k]));
                    let v2 = i2[k] + self.band_g[k] * v1;
                    i1[k] = 2.0 * v1 - i1[k];
                    i2[k] = 2.0 * v2 - i2[k];
                    ein[k] = BAND_K * v1;
                }
            }
            if i >= ab {
                for (summe, y) in leistung.iter_mut().zip(ein) {
                    *summe += f64::from(y * y);
                }
            }
        }
        leistung.map(|summe| (summe / (x.len() - ab).max(1) as f64).sqrt() as f32)
    }

    /// Stufe des Lesekerns zu einer Lesegeschwindigkeit: nie höher als nötig, damit nichts zurückspiegelt.
    #[inline]
    fn stufe(phi: f32) -> u32 {
        let p = phi.abs();
        if p <= 1.0005 {
            0
        } else {
            ((p.log2() * 6.0).ceil().max(1.0) as u32).min(STUFEN as u32 - 1)
        }
    }

    #[inline(always)]
    fn fenster(&self, u: f32) -> f32 {
        let p = (u.clamp(0.0, 1.0)) * HANN as f32;
        let i = p as usize;
        let e = p - i as f32;
        match self.hann.get(i..i + 2) {
            Some(h) => h[0] + (h[1] - h[0]) * e,
            None => 0.0,
        }
    }
}

// ── Stimmspur

/// Eine Periodenmarke der Quelle. `links`/`rechts` reichen genau bis zu den Nachbarmarken.
#[derive(Clone, Copy, Debug, Default)]
pub struct Marke {
    pub pos: i32,
    pub bruch: f32,
    pub links: f32,
    pub rechts: f32,
    /// Tonhöhe hier (MIDI, gebrochen); 0 bei Stimmlosem.
    pub ton: f32,
    /// Mitte der gesungenen Note, langsamer und schneller Anteil in Halbtönen: `ton = mitte + drift + vib`.
    pub mitte: f32,
    pub drift: f32,
    pub vib: f32,
    /// Halbtöne, um die eine Hand den Ton versetzt hat, und wie weit sie hier statt der Leiter gilt (0…1).
    pub versatz: f32,
    pub hand: f32,
    /// Hinter einem gezogenen Ton: Die Körner gehen in kleinen Schritten auf die Marken zurück, nicht auf einmal.
    pub einholen: bool,
    /// Stimmhaftigkeit 0…1.
    pub stimme: f32,
    /// Effektivwert um die Marke (linear).
    pub pegel: f32,
}

impl Marke {
    /// Der Ton, auf den sie zielt: der der Leiter, außer eine Hand hat sie gesetzt.
    #[inline]
    pub fn ziel(&self, leiterton: f32) -> f32 {
        leiterton + self.versatz + self.hand * (self.mitte - leiterton)
    }
}

/// Eine gesungene Silbe: von `von` (mit Konsonant) bis `bis`, der Vokal ab `einsatz`, haltbar in `halt_von..halt_bis`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Silbe {
    pub von: i32,
    pub einsatz: i32,
    pub bis: i32,
    pub halt_von: i32,
    pub halt_bis: i32,
    pub ton: f32,
    pub pegel: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Rahmen {
    pub hz: f32,
    pub aper: f32,
    pub rms: f32,
}

/// Alles, was die Stimmen über eine Aufnahme wissen müssen. Einmal gebaut, danach nur gelesen.
#[derive(Clone)]
pub struct Stimmspur {
    pub frames: i32,
    /// Mit [`RAND`] Nullen vorn und hinten. Ohne den Luftanteil.
    pub pcm: Vec<f32>,
    /// Geräuschhafter Hochton stimmhafter Stellen, gleiche Lage wie `pcm`. `pcm + luft` ist die Aufnahme.
    pub luft: Vec<f32>,
    pub marken: Vec<Marke>,
    pub silben: Vec<Silbe>,
    pub baender: Vec<[f32; BAENDER]>,
    pub rahmen: Vec<Rahmen>,
    pub hop: usize,
    /// Bezugspegel (Effektivwert der stimmhaften Stellen).
    pub pegel: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Suchbereich {
    pub min_hz: f32,
    pub max_hz: f32,
}

impl Default for Suchbereich {
    fn default() -> Self {
        Self {
            min_hz: 65.0,
            max_hz: 1100.0,
        }
    }
}

/// `Σ (a−b)²` in acht Teilsummen (vektorisierbar, feste Reihenfolge).
#[inline]
fn quadratabstand(a: &[f32], b: &[f32]) -> f32 {
    let mut t = [0.0f32; 8];
    let n = a.len().min(b.len());
    let (a, b) = (&a[..n], &b[..n]);
    let ((ca, ra), (cb, rb)) = (a.as_chunks::<8>(), b.as_chunks::<8>());
    for (x, y) in ca.iter().zip(cb) {
        for i in 0..8 {
            let d = x[i] - y[i];
            t[i] += d * d;
        }
    }
    let mut s: f32 = t.iter().sum();
    for (x, y) in ra.iter().zip(rb) {
        s += (x - y) * (x - y);
    }
    s
}

/// Skalarprodukt und beide Energien in acht Teilsummen.
#[inline]
fn aehnlichkeit(a: &[f32], b: &[f32]) -> (f32, f32, f32) {
    let (mut ab, mut aa, mut bb) = ([0.0f32; 8], [0.0f32; 8], [0.0f32; 8]);
    for (x, y) in a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0) {
        for i in 0..8 {
            ab[i] += x[i] * y[i];
            aa[i] += x[i] * x[i];
            bb[i] += y[i] * y[i];
        }
    }
    (ab.iter().sum(), aa.iter().sum(), bb.iter().sum())
}

/// Lage des Extrems einer Parabel durch drei Punkte, relativ zur Mitte.
#[inline]
fn parabel(l: f32, m: f32, r: f32) -> f32 {
    let n = l - 2.0 * m + r;
    if n.abs() > 1e-20 {
        (0.5 * (l - r) / n).clamp(-0.5, 0.5)
    } else {
        0.0
    }
}

#[inline]
pub fn hz_zu_ton(hz: f32) -> f32 {
    69.0 + 12.0 * (hz.max(1.0) / 440.0).log2()
}
#[inline]
pub fn ton_zu_hz(t: f32) -> f32 {
    440.0 * ((t - 69.0) / 12.0).exp2()
}

/// Nullphasiges FIR (ungerade Länge), Ränder mit Nullen.
fn falte(x: &[f32], h: &[f32]) -> Vec<f32> {
    let m = h.len() / 2;
    let mut p = vec![0.0f32; m];
    p.extend_from_slice(x);
    p.extend(std::iter::repeat_n(0.0, m));
    (0..x.len())
        .map(|i| {
            let f = &p[i..i + h.len()];
            let mut t = [0.0f32; 8];
            for (a, b) in f.as_chunks::<8>().0.iter().zip(h.as_chunks::<8>().0) {
                for k in 0..8 {
                    t[k] += a[k] * b[k];
                }
            }
            let r = h.len() / 8 * 8;
            t.iter().sum::<f32>() + f[r..].iter().zip(&h[r..]).map(|(a, b)| a * b).sum::<f32>()
        })
        .collect()
}

fn tiefpass_fir(grenze: f64, laenge: usize, beta: f64) -> Vec<f32> {
    let m = (laenge / 2) as f64;
    let mut h: Vec<f64> = (0..laenge)
        .map(|i| {
            let x = i as f64 - m;
            let s = if x == 0.0 {
                2.0 * grenze
            } else {
                (2.0 * std::f64::consts::PI * grenze * x).sin() / (std::f64::consts::PI * x)
            };
            s * bessel_i0(beta * (1.0 - (x / (m + 1.0)).powi(2)).max(0.0).sqrt()) / bessel_i0(beta)
        })
        .collect();
    let s: f64 = h.iter().sum();
    h.iter_mut().for_each(|v| *v /= s);
    h.iter().map(|v| *v as f32).collect()
}

/// Hochpass zweiter Ordnung, vorwärts und rückwärts: keine Phasendrehung.
fn hochpass_nullphasig(x: &[f32], hz: f64, fs: f64) -> Vec<f32> {
    let g = (std::f64::consts::PI * hz / fs).tan();
    let k = std::f64::consts::SQRT_2;
    let a1 = 1.0 / (1.0 + g * (g + k));
    let lauf = |y: &mut Vec<f64>| {
        let (mut i1, mut i2) = (0.0, 0.0);
        for v in y.iter_mut() {
            let v3 = *v - i2;
            let v1 = a1 * (i1 + g * v3);
            let v2 = i2 + g * v1;
            i1 = 2.0 * v1 - i1;
            i2 = 2.0 * v2 - i2;
            *v = *v - k * v1 - v2;
        }
    };
    let mut y: Vec<f64> = x.iter().map(|v| f64::from(*v)).collect();
    lauf(&mut y);
    y.reverse();
    lauf(&mut y);
    y.reverse();
    y.iter().map(|v| *v as f32).collect()
}

impl Stimmspur {
    /// `mono` in der Rate `fs`. `weiter(anteil)` meldet den Fortschritt 0…1; `false` bricht ab.
    pub fn analysiere(
        mono: &[f32],
        fs: f32,
        bereich: Suchbereich,
        tafeln: &Tafeln,
        weiter: &mut dyn FnMut(f32) -> bool,
    ) -> Result<Self, Abgebrochen> {
        let x = hochpass_nullphasig(mono, 55.0, f64::from(fs));
        let hop = (fs / 200.0).round() as usize;
        let mut rahmen = tonhoehe(&x, fs, hop, bereich, weiter)?;
        if !weiter(0.6) {
            return Err(Abgebrochen);
        }
        glaette(&mut rahmen);
        let marken_roh = marken_setzen(&x, fs, hop, &rahmen);
        let (marken, silben, pegel) = zerlege(&x, fs, hop, &rahmen, marken_roh);
        if !weiter(0.75) {
            return Err(Abgebrochen);
        }
        let (pcm, luft) = luft_abtrennen(&x, fs, &marken);
        if !weiter(0.85) {
            return Err(Abgebrochen);
        }
        let baender = bandhuellen(&x, tafeln);
        Ok(Self {
            frames: x.len() as i32,
            pcm,
            luft,
            marken,
            silben,
            baender,
            rahmen,
            hop,
            pegel,
        })
    }

    /// Nächstgelegene Marke; binäre Suche, höchstens rund zwanzig Schritte.
    #[inline]
    fn index(&self, u: i32) -> usize {
        let i = self.marken.partition_point(|m| m.pos < u);
        let links = i.saturating_sub(1);
        match (self.marken.get(links), self.marken.get(i)) {
            (Some(a), Some(b)) if (u - a.pos).abs() <= (b.pos - u).abs() => links,
            (_, Some(_)) => i,
            _ => links,
        }
    }
}

/// YIN auf ein Viertel der Rate, mehrere Kandidaten je Rahmen, bester Weg mit Übergangskosten, Feinstufe bei voller Rate.
fn tonhoehe(
    x: &[f32],
    fs: f32,
    hop: usize,
    b: Suchbereich,
    weiter: &mut dyn FnMut(f32) -> bool,
) -> Result<Vec<Rahmen>, Abgebrochen> {
    let fir = tiefpass_fir(0.5 / 4.0 * 0.82, 65, 7.0);
    let voll = falte(x, &fir);
    let y: Vec<f32> = voll.iter().step_by(4).copied().collect();
    let fs4 = fs / 4.0;
    let (tmin, tmax) = (
        (fs4 / b.max_hz).floor().max(3.0) as usize,
        (fs4 / b.min_hz).ceil() as usize,
    );
    let w = (fs4 * 0.024) as usize;
    let polster = w + tmax + 8;
    let mut p = vec![0.0f32; polster];
    p.extend_from_slice(&y);
    p.extend(std::iter::repeat_n(0.0, polster));
    let anzahl = x.len() / hop + 1;
    let spitze = {
        let mut m = 0.0f32;
        for c in x.chunks(hop) {
            m = m.max((c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32).sqrt());
        }
        m.max(1e-6)
    };
    const K: usize = 7;
    let mut kand: Vec<[(f32, f32); K]> = Vec::with_capacity(anzahl);
    let mut rms = Vec::with_capacity(anzahl);
    let mut d = vec![0.0f32; tmax + 2];
    for r in 0..anzahl {
        if r % 64 == 0 && !weiter(0.5 * r as f32 / anzahl as f32) {
            return Err(Abgebrochen);
        }
        let m = polster + r * hop / 4;
        let mut summe = 0.0f32;
        d[0] = 1.0;
        for tau in 1..=tmax + 1 {
            let a = m - (w + tau) / 2;
            let v = quadratabstand(&p[a..a + w], &p[a + tau..a + tau + w]);
            summe += v;
            d[tau] = if summe > 0.0 {
                v * tau as f32 / summe
            } else {
                1.0
            };
        }
        let mut k = [(0.0f32, 9.0f32); K];
        for tau in tmin..=tmax {
            if d[tau] < 0.65 && d[tau] <= d[tau - 1] && d[tau] < d[tau + 1] {
                let t = tau as f32 + parabel(d[tau - 1], d[tau], d[tau + 1]);
                // Vielfache der Periode sind gleich gut: ein kleiner Aufschlag bevorzugt die kürzere.
                let kosten = d[tau] + 0.045 * (t / tmin as f32).log2();
                if let Some(platz) = (0..K).max_by(|a, b| k[*a].1.total_cmp(&k[*b].1))
                    && kosten < k[platz].1
                {
                    k[platz] = (t, kosten);
                }
            }
        }
        kand.push(k);
        let a = (r * hop).saturating_sub(hop).min(x.len());
        let e = (r * hop + hop).min(x.len());
        rms.push(if e > a {
            (x[a..e].iter().map(|v| v * v).sum::<f32>() / (e - a) as f32).sqrt()
        } else {
            0.0
        });
    }
    // Bester Weg. Zustand K = stimmlos.
    let mut kosten = [0.0f32; K + 1];
    let mut zurueck: Vec<[u8; K + 1]> = Vec::with_capacity(anzahl);
    for (r, k) in kand.iter().enumerate() {
        let leise = (20.0 * (rms[r] / spitze).max(1e-6).log10() + 42.0).clamp(-12.0, 0.0) / -12.0;
        let stimmlos = 0.36 - 0.30 * leise;
        let mut neu = [f32::MAX; K + 1];
        let mut zeiger = [K as u8; K + 1];
        for j in 0..=K {
            let ort = if j < K {
                k[j].1 + 0.5 * leise
            } else {
                stimmlos
            };
            if j < K && k[j].0 == 0.0 {
                continue;
            }
            for i in 0..=K {
                if r > 0 && i < K && kand[r - 1][i].0 == 0.0 {
                    continue;
                }
                let ueber = if r == 0 {
                    0.0
                } else if (i == K) != (j == K) {
                    0.22
                } else if i == K {
                    0.0
                } else {
                    let o = (k[j].0 / kand[r - 1][i].0).log2().abs();
                    // Gleiten ist billig, ein Sprung um eine Oktave teuer.
                    0.9 * o + if o > 0.4 { 0.25 } else { 0.0 }
                };
                let c = kosten[i] + ueber + ort;
                if c < neu[j] {
                    neu[j] = c;
                    zeiger[j] = i as u8;
                }
            }
        }
        let min = neu.iter().copied().fold(f32::MAX, f32::min);
        for j in 0..=K {
            kosten[j] = if neu[j] < f32::MAX { neu[j] - min } else { 1e6 };
        }
        zurueck.push(zeiger);
    }
    let mut j = (0..=K)
        .min_by(|a, b| kosten[*a].total_cmp(&kosten[*b]))
        .unwrap_or(K);
    let mut weg = vec![0.0f32; anzahl];
    for r in (0..anzahl).rev() {
        weg[r] = if j < K { kand[r][j].0 } else { 0.0 };
        j = usize::from(zurueck[r][j]);
    }
    // Feinstufe bei voller Rate, symmetrisch um die Rahmenmitte.
    let rand = (fs / b.min_hz) as usize * 2 + 600;
    let mut px = vec![0.0f32; rand];
    px.extend_from_slice(x);
    px.extend(std::iter::repeat_n(0.0, rand));
    Ok((0..anzahl)
        .map(|r| {
            let t4 = weg[r];
            if t4 <= 0.0 {
                return Rahmen {
                    hz: 0.0,
                    aper: 1.0,
                    rms: rms[r],
                };
            }
            let t = (t4 * 4.0).round() as i64;
            let m = rand + r * hop;
            let w = (t as usize).max(480) / 8 * 8;
            let wert = |tau: i64| -> f32 {
                let a = (m as i64 - (w as i64 + tau) / 2).max(0) as usize;
                let (Some(p), Some(q)) = (
                    px.get(a..a + w),
                    px.get(a + tau as usize..a + tau as usize + w),
                ) else {
                    return f32::MAX;
                };
                quadratabstand(p, q)
            };
            let reihe: Vec<f32> = (-6..=6).map(|i| wert((t + i).max(2))).collect();
            let i = (1..12)
                .min_by(|a, b| reihe[*a].total_cmp(&reihe[*b]))
                .unwrap_or(6);
            let tau = (t - 6 + i as i64) as f32 + parabel(reihe[i - 1], reihe[i], reihe[i + 1]);
            let a = (m as i64 - (w as i64 + t) / 2).max(0) as usize;
            let e: f32 = px[a..a + w].iter().map(|v| v * v).sum::<f32>()
                + px[a + t as usize..a + t as usize + w]
                    .iter()
                    .map(|v| v * v)
                    .sum::<f32>();
            Rahmen {
                hz: fs / tau,
                aper: (reihe[i] / e.max(1e-12)).clamp(0.0, 1.0),
                rms: rms[r],
            }
        })
        .collect())
}

/// Kurze Inseln weg, Ausreißer durch den Median ersetzen.
fn glaette(r: &mut [Rahmen]) {
    let n = r.len();
    let mut i = 0;
    while i < n {
        if r[i].hz > 0.0 {
            let mut e = i;
            while e < n && r[e].hz > 0.0 {
                e += 1;
            }
            if e - i < 6 {
                r[i..e].iter_mut().for_each(|x| x.hz = 0.0);
            }
            i = e;
        } else {
            i += 1;
        }
    }
    let alt: Vec<f32> = r.iter().map(|x| x.hz).collect();
    for i in 1..n.saturating_sub(1) {
        let mut d = [alt[i - 1], alt[i], alt[i + 1]];
        if d.iter().all(|v| *v > 0.0) {
            d.sort_by(f32::total_cmp);
            r[i].hz = d[1];
        }
    }
}

fn hz_an(r: &[Rahmen], hop: usize, n: f32) -> f32 {
    let p = (n / hop as f32).max(0.0);
    let i = p as usize;
    let e = p - i as f32;
    let a = r.get(i).map_or(0.0, |x| x.hz);
    let b = r.get(i + 1).map_or(0.0, |x| x.hz);
    match (a > 0.0, b > 0.0) {
        (true, true) => a + (b - a) * e,
        (true, false) => a,
        (false, true) => b,
        _ => 0.0,
    }
}

/// Periodenmarken: je stimmhafter Strecke vom sichersten Punkt aus nach beiden Seiten, Nachbar = beste Ähnlichkeit eine
/// Periode weiter. Ein sehr kleiner Zug hält die Marke auf dem Energiegipfel der Periode (Stimmlippenschluss).
fn marken_setzen(x: &[f32], fs: f32, hop: usize, r: &[Rahmen]) -> Vec<(f64, bool)> {
    let n = x.len();
    let rand = 2048usize;
    let mut p = vec![0.0f32; rand];
    p.extend_from_slice(x);
    p.extend(std::iter::repeat_n(0.0, rand));
    let gipfel = |mitte: f64, t: f32| -> f64 {
        // Schwerpunkt der Energie über ein Viertel der Periode, gesucht in einer Periode.
        let b = ((t * 0.12) as usize).max(3);
        let halb = (t * 0.5) as i64;
        let m = (mitte + rand as f64) as i64;
        let (mut best, mut ort) = (-1.0f32, 0i64);
        let mut k = -halb;
        while k <= halb {
            let a = m + k - b as i64;
            if a >= 0 && (a as usize) + 2 * b < p.len() {
                let e: f32 = p[a as usize..a as usize + 2 * b]
                    .iter()
                    .map(|v| v * v)
                    .sum();
                if e > best {
                    best = e;
                    ort = k;
                }
            }
            k += 1 + b as i64 / 6;
        }
        ort as f64
    };
    // Bestes tau zwischen dem Stück um a und dem Stück um a + tau (Richtung ±1).
    let schritt = |a: f64, t: f32, richtung: f64| -> f64 {
        let w = ((t * 1.1) as usize / 8 * 8).clamp(48, 1600);
        let ia = (a + rand as f64).round();
        let sa = (ia as i64 - w as i64 / 2).max(0) as usize;
        let Some(fa) = p.get(sa..sa + w) else {
            return f64::from(t);
        };
        let spiel = ((t * 0.14).ceil() as i64).max(3);
        let t0 = f64::from(t).round() as i64;
        let (mut best, mut ort) = (-2.0f32, 0i64);
        let mut werte = vec![-2.0f32; (2 * spiel + 1) as usize];
        for k in -spiel..=spiel {
            let sb = sa as i64 + (richtung as i64) * (t0 + k);
            if sb < 0 {
                continue;
            }
            let Some(fb) = p.get(sb as usize..sb as usize + w) else {
                continue;
            };
            let (ab, aa, bb) = aehnlichkeit(fa, fb);
            let c = ab / (aa * bb).sqrt().max(1e-12) - 0.02 * (k as f32 / spiel as f32).powi(2);
            werte[(k + spiel) as usize] = c;
            if c > best {
                best = c;
                ort = k;
            }
        }
        let i = (ort + spiel) as usize;
        let fein = if i > 0 && i + 1 < werte.len() {
            f64::from(parabel(werte[i - 1], werte[i], werte[i + 1]))
        } else {
            0.0
        };
        (t0 + ort) as f64 + fein
    };
    let mut heraus: Vec<(f64, bool)> = Vec::new();
    let raster = f64::from(fs) / 200.0;
    let mut letzte = 0.0f64;
    let fuelle = |heraus: &mut Vec<(f64, bool)>, von: f64, bis: f64, ende: bool| {
        // Gleichmässige Marken in ganzen Frames zwischen zwei Lagen, `von` steht schon in der Liste.
        let teile = ((bis - von) / raster).round().max(1.0) as usize;
        for i in 1..teile {
            heraus.push(((von + (bis - von) * i as f64 / teile as f64).round(), false));
        }
        if ende {
            heraus.push((bis.round(), false));
        }
    };
    heraus.push((0.0, false));
    let mut i = 0;
    while i < r.len() {
        if r[i].hz <= 0.0 {
            i += 1;
            continue;
        }
        let a = i;
        while i < r.len() && r[i].hz > 0.0 {
            i += 1;
        }
        let (von, bis) = (
            ((a * hop) as f64 - hop as f64 * 0.5).max(1.0),
            (((i - 1) * hop) as f64 + hop as f64 * 0.5).min(n as f64 - 2.0),
        );
        let mitte = (a..i)
            .max_by(|p, q| {
                (r[*p].rms * (1.0 - r[*p].aper)).total_cmp(&(r[*q].rms * (1.0 - r[*q].aper)))
            })
            .unwrap_or(a);
        let t = fs / r[mitte].hz;
        let m0 = (mitte * hop) as f64;
        let start = (m0 + gipfel(m0, t)).clamp(von, bis);
        let mut liste = vec![start];
        for richtung in [-1.0f64, 1.0] {
            let mut m = start;
            loop {
                let hz = hz_an(
                    r,
                    hop,
                    (m + richtung * f64::from(fs / hz_an(r, hop, m as f32).max(40.0)) * 0.5) as f32,
                );
                if hz <= 0.0 {
                    break;
                }
                let t = fs / hz;
                let mut neu = m + richtung * schritt(m, t, richtung);
                let zug =
                    (gipfel(neu, t) * 0.02).clamp(-0.0008 * f64::from(t), 0.0008 * f64::from(t));
                neu += zug;
                if neu < von || neu > bis || (neu - m).abs() < 8.0 {
                    break;
                }
                liste.push(neu);
                m = neu;
            }
        }
        liste.sort_by(f64::total_cmp);
        // Zu dicht an der vorigen Strecke: die ersten Marken fallen weg.
        liste.retain(|m| *m > letzte + 24.0);
        if liste.len() < 3 {
            continue;
        }
        fuelle(&mut heraus, letzte, liste[0], false);
        letzte = liste[liste.len() - 1];
        heraus.extend(liste.iter().map(|m| (*m, true)));
    }
    fuelle(&mut heraus, letzte, n as f64, true);
    heraus
}

pub(super) fn tiefpass_nullphasig(x: &mut [f32], hz: f32, rate: f32) {
    if x.is_empty() {
        return;
    }
    let a = 1.0 - (-TAU * hz / rate).exp();
    for _ in 0..2 {
        let mut z = x[0];
        for v in x.iter_mut() {
            z += a * (*v - z);
            *v = z;
        }
        let mut z = x[x.len() - 1];
        for v in x.iter_mut().rev() {
            z += a * (*v - z);
            *v = z;
        }
    }
}

/// Zwei Silben auf demselben Ton („row, row, row“) trennt kein Tonwechsel, nur das Pegeltal des Konsonanten dazwischen:
/// mindestens 4 dB unter dem Gipfel auf beiden Seiten und 110 ms vom Rand.
fn trenne_an_taelern(
    noten: Vec<(usize, usize, f32)>,
    r: &[Rahmen],
    rate: f32,
) -> Vec<(usize, usize, f32)> {
    let mut db: Vec<f32> = r.iter().map(|v| 20.0 * v.rms.max(1e-6).log10()).collect();
    tiefpass_nullphasig(&mut db, 14.0, rate);
    let rand = (0.11 * rate) as usize;
    let mut offen = noten;
    offen.reverse();
    let mut heraus = Vec::new();
    while let Some((s, e, m)) = offen.pop() {
        let mut best = (4.0f32, 0usize);
        if e - s > 2 * rand {
            for k in s + rand..e - rand {
                let links = db[s..k].iter().copied().fold(f32::MIN, f32::max);
                let rechts = db[k..e].iter().copied().fold(f32::MIN, f32::max);
                let tiefe = links.min(rechts) - db[k];
                if tiefe > best.0 {
                    best = (tiefe, k);
                }
            }
        }
        if best.1 > 0 {
            offen.push((best.1, e, m));
            offen.push((s, best.1, m));
        } else {
            heraus.push((s, e, m));
        }
    }
    heraus
}

/// Zerlegt die Tonhöhenkurve in Note, Drift und Vibrato, findet die Silben und füllt die Marken.
fn zerlege(
    x: &[f32],
    fs: f32,
    hop: usize,
    r: &[Rahmen],
    roh: Vec<(f64, bool)>,
) -> (Vec<Marke>, Vec<Silbe>, f32) {
    let rate = fs / hop as f32;
    let n = r.len();
    let mut ton: Vec<f32> = r
        .iter()
        .map(|v| if v.hz > 0.0 { hz_zu_ton(v.hz) } else { 0.0 })
        .collect();
    let (mut mitte, mut drift, mut vib) = (vec![0.0f32; n], vec![0.0f32; n], vec![0.0f32; n]);
    let mut noten: Vec<(usize, usize, f32)> = Vec::new();
    let mut i = 0;
    while i < n {
        if ton[i] <= 0.0 {
            i += 1;
            continue;
        }
        let a = i;
        while i < n && ton[i] > 0.0 {
            i += 1;
        }
        // Vibrato heraus (Tiefpass 4 Hz), dann in Halbtonstufen mit Vorliebe für die laufende Note.
        let mut glatt = ton[a..i].to_vec();
        tiefpass_nullphasig(&mut glatt, 5.0, rate);
        let mut stuecke: Vec<(usize, usize, f32)> = Vec::new();
        let mut z = glatt[0].round();
        let mut s = a;
        for (k, g) in glatt.iter().enumerate() {
            if (g - z).abs() > 0.68 {
                stuecke.push((s, a + k, z));
                s = a + k;
                z = g.round();
            }
        }
        stuecke.push((s, i, z));
        // Zu kurze Stücke gehen an den Nachbarn mit dem näheren Ton.
        let kurz = (0.075 * rate) as usize;
        let mut k = 0;
        while stuecke.len() > 1 && k < stuecke.len() {
            if stuecke[k].1 - stuecke[k].0 < kurz {
                let links = if k > 0 {
                    (stuecke[k - 1].2 - stuecke[k].2).abs()
                } else {
                    f32::MAX
                };
                let rechts = if k + 1 < stuecke.len() {
                    (stuecke[k + 1].2 - stuecke[k].2).abs()
                } else {
                    f32::MAX
                };
                if links <= rechts {
                    stuecke[k - 1].1 = stuecke[k].1
                } else {
                    stuecke[k + 1].0 = stuecke[k].0
                }
                stuecke.remove(k);
                k = 0;
            } else {
                k += 1;
            }
        }
        for (s, e, _) in stuecke {
            let l = e - s;
            let mut kern: Vec<f32> = ton[s + l / 5..e - l / 5].to_vec();
            if kern.is_empty() {
                kern = ton[s..e].to_vec();
            }
            kern.sort_by(f32::total_cmp);
            let m = kern[kern.len() / 2];
            let mut d: Vec<f32> = ton[s..e].iter().map(|t| t - m).collect();
            let ganz = d.clone();
            tiefpass_nullphasig(&mut d, 3.0, rate);
            for k in 0..l {
                mitte[s + k] = m;
                drift[s + k] = d[k];
                vib[s + k] = ganz[k] - d[k];
            }
            noten.push((s, e, m));
        }
    }
    let noten = trenne_an_taelern(noten, r, rate);
    let laut: Vec<f32> = r
        .iter()
        .filter(|v| v.hz > 0.0)
        .map(|v| v.rms * v.rms)
        .collect();
    let pegel = if laut.is_empty() {
        0.1
    } else {
        (laut.iter().sum::<f32>() / laut.len() as f32)
            .sqrt()
            .max(1e-4)
    };
    // Silben: der Konsonant vor der Note gehört dazu (höchstens 220 ms, nie in die vorige Note).
    let mut silben: Vec<Silbe> = Vec::new();
    for (k, &(s, e, m)) in noten.iter().enumerate() {
        if (e - s) as f32 / rate < 0.09 {
            continue;
        }
        let vor = if k > 0 { noten[k - 1].1 } else { 0 };
        let weit = s.saturating_sub((0.22 * rate) as usize).max(vor);
        let mut von = s;
        while von > weit && r[von - 1].rms > pegel * 0.02 {
            von -= 1;
        }
        let nach = noten.get(k + 1).map_or(n, |v| v.0);
        let mut bis = e;
        while bis < nach.min(e + (0.12 * rate) as usize) && r[bis].rms > pegel * 0.03 {
            bis += 1;
        }
        // Haltbar: das ruhigste Fenster aus Tonhöhe, Klarheit und Pegel.
        let l = e - s;
        let fen = ((0.22 * rate) as usize).min(l * 6 / 10).max(4);
        let (mut best, mut ort) = (f32::MAX, s);
        for a in s + l / 8..=(e - fen).max(s + l / 8) {
            let f = &r[a..(a + fen).min(n)];
            let mw = f.iter().map(|v| v.rms).sum::<f32>() / f.len() as f32;
            let unruhe = f
                .iter()
                .map(|v| (v.rms / mw.max(1e-6) - 1.0).abs() + 2.0 * v.aper)
                .sum::<f32>()
                / f.len() as f32
                + (a..(a + fen).min(n))
                    .map(|q| (ton[q] - m).abs() * 0.4)
                    .sum::<f32>()
                    / f.len() as f32
                + 0.35 * (1.0 - (mw / pegel).min(1.0));
            if unruhe < best {
                best = unruhe;
                ort = a;
            }
        }
        let hp = r[ort..(ort + fen).min(n)]
            .iter()
            .map(|v| v.rms)
            .sum::<f32>()
            / fen as f32;
        silben.push(Silbe {
            von: (von * hop) as i32,
            einsatz: (s * hop) as i32,
            bis: ((bis * hop) as i32).min(x.len() as i32),
            halt_von: (ort * hop) as i32,
            halt_bis: ((ort + fen) * hop) as i32,
            ton: m,
            pegel: hp,
        });
    }
    for v in ton.iter_mut() {
        if *v <= 0.0 {
            *v = 0.0;
        }
    }
    let lese = |f: &[f32], p: f64| -> f32 {
        let q = p / hop as f64;
        let i = (q as usize).min(n.saturating_sub(1));
        let j = (i + 1).min(n.saturating_sub(1));
        let (a, b) = (ton[i] > 0.0, ton[j] > 0.0);
        let e = (q - i as f64) as f32;
        // Über eine Notengrenze hinweg wird nicht gemittelt.
        if a && b && (mitte[i] - mitte[j]).abs() < 0.01 {
            f[i] + (f[j] - f[i]) * e
        } else if a && (e < 0.5 || !b) {
            f[i]
        } else {
            f[j]
        }
    };
    let marken = (0..roh.len())
        .map(|k| {
            let (p, st) = roh[k];
            let l = if k > 0 {
                p - roh[k - 1].0
            } else {
                f64::from(fs) / 200.0
            };
            let re = if k + 1 < roh.len() {
                roh[k + 1].0 - p
            } else {
                f64::from(fs) / 200.0
            };
            let pos = p.floor();
            let i = ((p / hop as f64).round() as usize).min(n.saturating_sub(1));
            let (mi, dr, vi) = if st {
                (lese(&mitte, p), lese(&drift, p), lese(&vib, p))
            } else {
                (0.0, 0.0, 0.0)
            };
            Marke {
                pos: pos as i32,
                bruch: (p - pos) as f32,
                links: l as f32,
                rechts: re as f32,
                ton: mi + dr + vi,
                mitte: mi,
                drift: dr,
                vib: vi,
                versatz: 0.0,
                hand: 0.0,
                einholen: false,
                stimme: if st && mi > 0.0 {
                    (1.0 - (r[i].aper - 0.05).max(0.0) * 2.0).clamp(0.55, 1.0)
                } else {
                    0.0
                },
                pegel: r[i].rms.max(pegel * 0.01),
            }
        })
        .collect();
    (marken, silben, pegel)
}

/// Trennt den geräuschhaften Hochton stimmhafter Stellen ab: Mittel über drei Nachbarperioden = Ton, der Rest über 4,5 kHz
/// = Luft. Die Summe beider Teile ist die Aufnahme.
fn luft_abtrennen(x: &[f32], fs: f32, marken: &[Marke]) -> (Vec<f32>, Vec<f32>) {
    let n = x.len();
    let lese = |p: f64| -> f32 {
        // Kubisch genügt: Der Fehler landet im Rest und damit wieder in der Summe.
        let i = p.floor();
        let e = (p - i) as f32;
        let i = i as i64;
        let g = |k: i64| {
            if k >= 0 && (k as usize) < n {
                x[k as usize]
            } else {
                0.0
            }
        };
        let (a, b, c, d) = (g(i - 1), g(i), g(i + 1), g(i + 2));
        b + 0.5 * e * (c - a + e * (2.0 * a - 5.0 * b + 4.0 * c - d + e * (3.0 * (b - c) + d - a)))
    };
    let mut rest = vec![0.0f32; n];
    for k in 1..marken.len().saturating_sub(2) {
        let (v, m, w, z) = (&marken[k - 1], &marken[k], &marken[k + 1], &marken[k + 2]);
        if m.stimme <= 0.0 || w.stimme <= 0.0 {
            continue;
        }
        let (am, aw) = (
            f64::from(m.pos) + f64::from(m.bruch),
            f64::from(w.pos) + f64::from(w.bruch),
        );
        let (av, az) = (
            f64::from(v.pos) + f64::from(v.bruch),
            f64::from(z.pos) + f64::from(z.bruch),
        );
        let (hat_v, hat_z) = (v.stimme > 0.0, z.stimme > 0.0);
        if !hat_v && !hat_z {
            continue;
        }
        for i in am.ceil() as usize..(aw.ceil() as usize).min(n) {
            let e = (i as f64 - am) / (aw - am);
            let vor = if hat_v {
                lese(av + e * (am - av))
            } else {
                lese(aw + e * (az - aw))
            };
            let nach = if hat_z { lese(aw + e * (az - aw)) } else { vor };
            rest[i] = x[i] - (0.5 * x[i] + 0.25 * (vor + nach));
        }
    }
    let tp = tiefpass_fir(f64::from(4500.0 / fs), 129, 6.0);
    let tief = falte(&rest, &tp);
    let mut pcm = vec![0.0f32; n + 2 * RAND];
    let mut luft = vec![0.0f32; n + 2 * RAND];
    for i in 0..n {
        let l = rest[i] - tief[i];
        luft[RAND + i] = l;
        pcm[RAND + i] = x[i] - l;
    }
    (pcm, luft)
}

/// Bandhüllkurven des Vocoders: Bandpässe vorwärts und rückwärts (keine Laufzeit), Effektivwert über 10 ms.
fn bandhuellen(x: &[f32], t: &Tafeln) -> Vec<[f32; BAENDER]> {
    let n = x.len() / BANDSCHRITT + 2;
    let mut heraus = vec![[0.0f32; BAENDER]; n];
    let halb = (t.fs * 0.006) as i64;
    let mut y = vec![0.0f32; x.len()];
    for b in 0..BAENDER {
        y.copy_from_slice(x);
        for _ in 0..2 {
            let (mut i1, mut i2) = (0.0f32, 0.0f32);
            for v in y.iter_mut() {
                let v1 = t.band_a[b] * (i1 + t.band_g[b] * (*v - i2));
                let v2 = i2 + t.band_g[b] * v1;
                i1 = 2.0 * v1 - i1;
                i2 = 2.0 * v2 - i2;
                *v = BAND_K * v1;
            }
            y.reverse();
        }
        // Laufende Summe mit Dreiecksfenster über zwei Rechtecke wäre glatter; Hann über Teilsummen genügt hier.
        let mut summe = vec![0.0f64; x.len() + 1];
        for (i, v) in y.iter().enumerate() {
            summe[i + 1] = summe[i] + f64::from(v * v);
        }
        for (k, z) in heraus.iter_mut().enumerate() {
            let m = (k * BANDSCHRITT) as i64;
            let fen = |h: i64| {
                let (a, e) = (
                    (m - h).clamp(0, x.len() as i64) as usize,
                    (m + h).clamp(0, x.len() as i64) as usize,
                );
                (summe[e] - summe[a]) / (2 * h) as f64
            };
            z[b] = (0.5 * fen(halb) + 0.5 * fen(halb / 2)).max(0.0).sqrt() as f32;
        }
    }
    heraus
}

// ── Zubringer

impl Stimmspur {
    #[inline]
    fn pcm(&self) -> &[f32] {
        &self.pcm
    }
    #[inline]
    fn luft(&self) -> &[f32] {
        &self.luft
    }
    #[inline]
    fn anfang(&self) -> i32 {
        -(RAND as i32)
    }
    #[inline]
    fn ende(&self) -> i32 {
        self.frames
    }
    #[inline]
    pub fn marke(&self, u: i32) -> Option<Marke> {
        self.marken.get(self.index(u)).copied()
    }
    #[inline]
    fn band(&self, u: i32) -> Option<&[f32; BAENDER]> {
        self.baender.get((u.max(0) as usize) / BANDSCHRITT)
    }
    fn silbe(&self, anfang: f32) -> Silbe {
        let n = self.silben.len();
        let ganz = Silbe {
            von: 0,
            einsatz: 0,
            bis: self.frames,
            halt_von: self.frames / 3,
            halt_bis: self.frames / 2,
            ton: 60.0,
            pegel: self.pegel,
        };
        if n == 0 {
            return ganz;
        }
        let i = ((anfang * n as f32) as usize).min(n - 1);
        let mut s = self.silben.get(i).copied().unwrap_or(ganz);
        // Anfang ganz links heisst: die Aufnahme von vorn, mit allem, was vor der ersten Silbe liegt.
        if anfang <= 0.0 {
            s.von = 0;
        }
        s
    }

    /// Wo ein gehaltener Ton aus `von..bis` anhält (`lauf_weiter`), in Frames ab seinem Anfang, und wie viele danach
    /// noch kommen, bis die letzte Silbe darin verklungen ist. Eine Pause dahinter zählt nicht.
    pub fn haltestelle(&self, von: i32, bis: i32) -> (i32, i32) {
        let silbe = self.silbe_im(von, bis);
        let halt = (silbe.halt_von + silbe.halt_bis) / 2;
        let ende = (self.silben.iter())
            .filter(|s| s.einsatz < bis && s.bis > von)
            .map(|s| s.bis)
            .max()
            .map_or(bis, |ende| ende.min(bis));
        ((halt - von).max(0), (ende - halt).max(0))
    }

    /// Wie weit das Gesungene in `von..bis` neben der Mitte liegt, von der aus der Kern es auf eine Taste setzt (Halbtöne):
    /// Er kennt nur die Mitte der ganzen Silbe, und ein Stück davon klänge um diesen Rest neben seiner Taste. Bei einem
    /// gehaltenen Ton (`haelt`) zählt sein Vokal. Feste Arbeit, ohne Speicher.
    pub fn schieflage(&self, von: i32, bis: i32, haelt: bool) -> f32 {
        const STELLEN: usize = 64;
        let (von, bis) = if haelt {
            let silbe = self.silbe_im(von, bis);
            (silbe.halt_von, silbe.halt_bis)
        } else {
            (von, bis)
        };
        let je = (bis - von).max(0) as f32 / STELLEN as f32;
        let mut neben = [0.0f32; STELLEN];
        let mut n = 0;
        for i in 0..STELLEN {
            let ort = von + (je * (i as f32 + 0.5)) as i32;
            if let Some(m) = self.marke(ort).filter(|m| m.stimme > 0.5)
                && let Some(platz) = neben.get_mut(n)
            {
                *platz = m.drift + m.vib;
                n += 1;
            }
        }
        // Anlauf und Auslaut gleiten; sie sagen nicht, welcher Ton gemeint ist. Von den übrigen zählt die mittlere Hälfte.
        let (ab, ende) = if haelt {
            (0, n)
        } else {
            (n * 3 / 20, n - n / 10)
        };
        let innen = neben.get_mut(ab..ende).unwrap_or_default();
        innen.sort_unstable_by(f32::total_cmp);
        let viertel = innen.len() / 4;
        let mitte = innen
            .get(viertel..innen.len() - viertel)
            .unwrap_or_default();
        mitte.iter().sum::<f32>() / mitte.len().max(1) as f32
    }

    /// Das Stück `von..bis` als Silbe: Gehalten wird der Vokal der Silbe, die am meisten davon trägt.
    fn silbe_im(&self, von: i32, bis: i32) -> Silbe {
        let von = von.clamp(0, self.frames.max(1) - 1);
        let bis = bis.clamp(von + 1, self.frames.max(1));
        let deckung = |s: &Silbe| s.bis.min(bis) - s.von.max(von);
        let mut stueck = Silbe {
            von,
            einsatz: von,
            bis,
            halt_von: von + (bis - von) / 3,
            halt_bis: von + (bis - von) / 2,
            ton: 60.0,
            pegel: self.pegel,
        };
        if let Some(s) = self.silben.iter().max_by_key(|s| deckung(s))
            && deckung(s) > 0
        {
            let (a, b) = (s.halt_von.max(von), s.halt_bis.min(bis));
            stueck.einsatz = s.einsatz.clamp(von, bis);
            stueck.ton = s.ton;
            stueck.pegel = s.pegel;
            if b - a >= 64 {
                stueck.halt_von = a;
                stueck.halt_bis = b;
            }
        }
        stueck
    }
}

// ── Werkbank

/// Ein laufendes oder geplantes Korn. Zeiten zählen ab Tonbeginn.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
struct Korn {
    /// Erstes Frame; `i32::MAX` = leer.
    start: i32,
    /// Abstand des ersten Frames zur Kornmitte (≤ 0).
    d0: f32,
    l_kehr: f32,
    rechts: f32,
    r_kehr: f32,
    /// Quellort bei `d0`: ganzes Frame und Bruchteil.
    q: i32,
    q_bruch: f32,
    phi: f32,
    gl: f32,
    gr: f32,
    stufe: u32,
}

const LEER: i32 = i32::MAX;
const KEIN_ANKER: i32 = i32::MIN;
const KEIN_KORN: Korn = Korn {
    start: LEER,
    d0: 0.0,
    l_kehr: 0.0,
    rechts: 0.0,
    r_kehr: 0.0,
    q: 0,
    q_bruch: 0.0,
    phi: 1.0,
    gl: 0.0,
    gr: 0.0,
    stufe: 0,
};

/// Eine Unterstimme: Leitstimme, Harmonie, Dopplung oder Luft.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
struct Unter {
    plan: Korn,
    /// Nächste Kornmitte, ab Tonbeginn.
    s: i32,
    s_bruch: f32,
    /// Laufende Korrektur und Zielton des Tonfangs.
    c: f32,
    z: f32,
    /// Fest je Note gewürfelt.
    cent: f32,
    kopf: f32,
    zeit: i32,
    vib_phase: f32,
    vib_hz: f32,
    halt_ab: f32,
    /// Langsames Wandern (−1…1) und sein Ziel.
    wandern: f32,
    wander_ziel: f32,
    wander_rest: f32,
    rausch: u32,
    zaehler: u32,
    fertig: u32,
    /// Letzter Kornabstand in Ausgabeframes (die wirkliche Zeit zwischen zwei Planungen) und letzte linke Flanke.
    abstand: f32,
    flanke: f32,
}

const KEINE_UNTER: Unter = Unter {
    plan: KEIN_KORN,
    s: 0,
    s_bruch: 0.0,
    c: 0.0,
    z: -1.0,
    cent: 0.0,
    kopf: 0.0,
    zeit: 0,
    vib_phase: 0.0,
    vib_hz: 5.5,
    halt_ab: 0.0,
    wandern: 0.0,
    wander_ziel: 0.0,
    wander_rest: 0.0,
    rausch: 1,
    zaehler: 0,
    fertig: 0,
    abstand: 240.0,
    flanke: 240.0,
};

/// Zustandsfilter je Band, zwei Stufen, zwei Kanäle.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
struct Bandfilter {
    z: [[f32; BAENDER]; 8],
    pegel: [f32; BAENDER],
}

/// Ein fremder Klang, der statt der Sägen durch die Bänder geht. Der Wirt füllt vor jedem inneren Schritt [`BLOCK`]
/// Stereo-Frames und sagt, wie laut der Klang hinter jedem Band ist; den Rest führt der Vocoder.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct Traeger {
    pub l: [f32; BLOCK],
    pub r: [f32; BLOCK],
    /// Effektivwert hinter jedem Band ([`Tafeln::bandpegel`]).
    pub pegel: [f32; BAENDER],
    /// 1: Er klingt statt der Sägen.
    pub an: u32,
    /// Leistung der Hüllen und Leistung des Klangs, beide über 20 ms gemittelt, und der Ausgleich daraus.
    soll: f32,
    ist: f32,
    faktor: f32,
}

impl Traeger {
    pub const STILL: Self = Self {
        l: [0.0; BLOCK],
        r: [0.0; BLOCK],
        pegel: [0.0; BAENDER],
        an: 0,
        soll: 0.0,
        ist: 0.0,
        faktor: 1.0,
    };
}

/// Bänder, die der Träger kaum hat, hebt der Vocoder nicht weiter, als wären sie 24 dB unter seinem Mittel.
const TRAEGER_BODEN: f32 = 0.063;
/// So viele Sekunden später kommt „S“ und „T“ eines Tons höchstens, wenn ein Träger spricht: Drei Töne eines Akkords spielten
/// sonst dreimal dieselbe Welle, und das Zischen stünde weit über den Vokalen.
const MITLAUT_STREUT: f32 = 0.018;
/// So lange (Sekunden) schließt sich der Mund des Vocoders am Ende seiner Silbe; schneller knackte es mitten im Vokal.
const MUND_ZU: f32 = 0.008;
/// So lange (Sekunden) vor diesem Ende bleibt der Mund schon stehen: Die Hüllen sind über ±6 ms gemittelt, unter einer tiefen
/// Stimme dazu über ihre halbe Periode. Läse er bis zuletzt, klopfte dort der Einsatz der nächsten Silbe an.
const MUND_STEHT: f32 = 0.015;

/// Der grosse Zustand eines Tons. Nur `f32`, `i32` und `u32` ohne Lücken (`repr(C)`), damit er in der Leitung eines
/// Stimmenplatzes liegen kann ([`Self::in_leitung`]).
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct Werkbank {
    aus_l: [f32; BLOCK],
    aus_r: [f32; BLOCK],
    glatt: Werte,
    unter: [Unter; UNTER + 1],
    koerner: [[Korn; KOERNER]; UNTER + 1],
    gewicht: [f32; UNTER + 1],
    /// Abspielkopf in der Quelle am Blockanfang.
    lauf: i32,
    lauf_bruch: f32,
    anker: i32,
    anker_n: i32,
    halt_n: i32,
    silbe_ein: i32,
    silbe_bis: i32,
    halt_von: i32,
    halt_bis: i32,
    halt_pegel: f32,
    tor: f32,
    // Nachbearbeitung
    hoch: [f32; 4],
    tief: [f32; 4],
    satt: [f32; 2],
    satt_dc: [f32; 4],
    pegel_alt: f32,
    huelle: f32,
    // Vocoder
    saege: [f32; SAEGEN],
    rausch: u32,
    band: Bandfilter,
    /// Pegelausgleich des Sägezahns zur gespielten Tonhöhe ([`Stimme::vocoder`]); 0: noch keiner.
    ausgleich: f32,
    pub traeger: Traeger,
    /// Was die Leitstimme zuletzt sang (MIDI, gebrochen); 0 bei Stimmlosem.
    pub gesungen: f32,
}

impl Werkbank {
    pub const LEER: Self = Self {
        aus_l: [0.0; BLOCK],
        aus_r: [0.0; BLOCK],
        glatt: [0.0; REGLER],
        unter: [KEINE_UNTER; UNTER + 1],
        koerner: [[KEIN_KORN; KOERNER]; UNTER + 1],
        gewicht: [0.0; UNTER + 1],
        lauf: 0,
        lauf_bruch: 0.0,
        anker: 0,
        anker_n: KEIN_ANKER,
        halt_n: -1,
        silbe_ein: 0,
        silbe_bis: 0,
        halt_von: 0,
        halt_bis: 0,
        halt_pegel: 0.1,
        tor: 1.0,
        hoch: [0.0; 4],
        tief: [0.0; 4],
        satt: [0.0; 2],
        satt_dc: [0.0; 4],
        pegel_alt: 0.0,
        huelle: 0.0,
        saege: [0.0; SAEGEN],
        rausch: 1,
        band: Bandfilter {
            z: [[0.0; BAENDER]; 8],
            pegel: [0.0; BAENDER],
        },
        ausgleich: 0.0,
        traeger: Traeger::STILL,
        gesungen: 0.0,
    };

    /// So viele `f32` belegt sie in einer Leitung.
    pub const WORTE: usize = size_of::<Self>() / 4;

    /// Callback: die Werkbank im vorab angelegten Speicher eines Stimmenplatzes; `None`, wenn er zu kurz ist.
    #[inline]
    pub fn in_leitung(worte: &mut [f32]) -> Option<&mut Self> {
        const { assert!(align_of::<Werkbank>() == 4 && size_of::<Werkbank>().is_multiple_of(4)) };
        let platz = worte.get_mut(..Self::WORTE)?;
        // SAFETY: `platz` ist genau so lang wie die Werkbank, auf vier Byte ausgerichtet (geprüft), vollständig
        // beschrieben und für die Dauer der Ausleihe nur hier in der Hand; die Werkbank besteht nur aus Zahlen zu vier
        // Byte, für die jedes Bitmuster gilt.
        Some(unsafe { &mut *platz.as_mut_ptr().cast::<Self>() })
    }

    /// Der zuletzt gerechnete Block, links und rechts.
    #[inline]
    pub fn block(&self) -> (&[f32; BLOCK], &[f32; BLOCK]) {
        (&self.aus_l, &self.aus_r)
    }
}

#[inline]
fn wuerfel(z: &mut u32) -> u32 {
    // xorshift32; Zustand nie 0.
    let mut x = if *z == 0 { 0x9E37_79B9 } else { *z };
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *z = x;
    x
}
#[inline]
fn zufall(z: &mut u32) -> f32 {
    (wuerfel(z) >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
}
#[inline]
fn mische(a: u32, b: u32) -> u32 {
    let mut x = a ^ b.wrapping_mul(0x9E37_79B9);
    x = (x ^ (x >> 16)).wrapping_mul(0x85EB_CA6B);
    x = (x ^ (x >> 13)).wrapping_mul(0xC2B2_AE35);
    x ^ (x >> 16)
}

// ── Stimme (ein Ton)

/// Ein laufender Ton; alles Grosse liegt in der [`Werkbank`].
#[derive(Clone, Copy, Debug)]
pub struct Stimme {
    fs: f32,
    saat: u32,
    werte: Werte,
    ton: f32,
    gleit_ziel: f32,
    schlag: f32,
    /// Frames seit Tonbeginn am Anfang des laufenden inneren Schritts.
    frame: i32,
    frisch: bool,
    an: bool,
    gate: bool,
    aus: bool,
    nr: u32,
    /// Frames je Viertel, vom Transport (für das Stottern).
    viertel: f32,
    /// Phase des Taktes am Tonbeginn in Frames (Stottern rastet auf den Takt).
    takt_phase: f32,
    /// Feste Leiterschritte über oder unter der Melodie (eine Harmoniestimme).
    versatz: i32,
    /// Nur dieses Stück der Aufnahme; `bis` 0 heißt: alles.
    von: i32,
    bis: i32,
    /// Hier endet auch der Vocoder ([`Self::begrenze_vocoder`]); 0 heißt: erst mit der Aufnahme.
    vocoder_bis: i32,
}

impl Stimme {
    pub fn neu(fs: f32, saat: u32) -> Self {
        let fs = if fs.is_finite() {
            fs.clamp(8_000.0, 192_000.0)
        } else {
            48_000.0
        };
        Self {
            fs,
            saat,
            werte: vorgaben(),
            ton: 60.0,
            gleit_ziel: 60.0,
            schlag: 1.0,
            frame: 0,
            frisch: true,
            an: false,
            gate: false,
            aus: false,
            nr: 0,
            viertel: fs * 60.0 / 138.0,
            takt_phase: 0.0,
            versatz: 0,
            von: 0,
            bis: 0,
            vocoder_bis: 0,
        }
    }

    /// Der Ton singt nur `von..bis` der Aufnahme (vor [`Self::starte_mit`]).
    pub fn setze_bereich(&mut self, von: i32, bis: i32) {
        self.von = von.max(0);
        self.bis = bis.max(self.von + 1);
    }

    /// Auch der Vocoder endet mit dem Stück aus [`Self::setze_bereich`], wie die Körner am Ende ihrer Silbe. Ohne diesen Ruf
    /// spricht er weiter, bis die Aufnahme zu Ende ist.
    pub fn begrenze_vocoder(&mut self) {
        self.vocoder_bis = self.bis;
    }

    /// Frames je Viertel für das Stottern; es zählt ab dem Tonbeginn.
    #[inline]
    pub fn setze_viertel(&mut self, frames: f32) {
        if frames.is_finite() {
            self.viertel = frames.max(64.0);
        }
    }

    /// Ein Regler im klingenden Ton; der Kern gleitet dorthin.
    #[inline]
    pub fn setze_regler(&mut self, platz: usize, wert: f32) {
        if let (Some(z), Some(d)) = (self.werte.get_mut(platz), TAFEL.get(platz))
            && wert.is_finite()
        {
            *z = wert.clamp(d.min, d.max);
        }
    }

    /// Taste los: Ein gehaltener Vokal singt zu Ende.
    #[inline]
    pub fn loslassen(&mut self) {
        self.gate = false;
    }

    /// So viele `f32` belegt der Ton selbst in einer Leitung.
    pub const WORTE: usize = REGLER + 13;

    /// Callback: legt den Ton als Zahlen ab, die ganzen Zahlen als Bitmuster.
    pub fn lege_ab(&self, z: &mut [f32; Self::WORTE]) {
        let (w, r) = z.split_at_mut(REGLER);
        w.copy_from_slice(&self.werte);
        let schalter = u32::from(self.frisch)
            | u32::from(self.an) << 1
            | u32::from(self.gate) << 2
            | u32::from(self.aus) << 3;
        r.copy_from_slice(&[
            self.fs,
            self.ton,
            self.gleit_ziel,
            self.schlag,
            self.viertel,
            self.takt_phase,
            f32::from_bits(self.saat),
            f32::from_bits(self.frame as u32),
            f32::from_bits(self.nr << 4 | schalter),
            f32::from_bits(self.versatz as u32),
            f32::from_bits(self.von as u32),
            f32::from_bits(self.bis as u32),
            f32::from_bits(self.vocoder_bis as u32),
        ]);
    }

    /// Das Gegenstück zu [`Self::lege_ab`].
    pub fn hole(z: &[f32; Self::WORTE]) -> Self {
        let mut werte = [0.0; REGLER];
        werte.copy_from_slice(&z[..REGLER]);
        let r = &z[REGLER..];
        let schalter = r[8].to_bits();
        Self {
            fs: r[0],
            saat: r[6].to_bits(),
            werte,
            ton: r[1],
            gleit_ziel: r[2],
            schlag: r[3],
            frame: r[7].to_bits() as i32,
            frisch: schalter & 1 != 0,
            an: schalter & 2 != 0,
            gate: schalter & 4 != 0,
            aus: schalter & 8 != 0,
            nr: schalter >> 4,
            viertel: r[4],
            takt_phase: r[5],
            versatz: r[9].to_bits() as i32,
            von: r[10].to_bits() as i32,
            bis: r[11].to_bits() as i32,
            vocoder_bis: r[12].to_bits() as i32,
        }
    }

    /// Setzt die Harmoniestimme auf feste Leiterschritte.
    pub fn setze_versatz(&mut self, schritte: i32) {
        self.versatz = schritte.clamp(-21, 21);
    }

    pub fn starte_mit(&mut self, note: u8, anschlag: u8, werte: &Werte) {
        self.werte = begrenzt(werte);
        self.ton = f32::from(note.min(127));
        self.gleit_ziel = self.ton;
        self.schlag =
            10f32.powf((f32::from(anschlag.clamp(1, 127)) - 100.0) * (12.0 / 100.0) / 20.0);
        self.nr = self.nr.wrapping_add(1);
        self.frame = 0;
        self.frisch = true;
        self.an = true;
        self.gate = true;
        self.aus = false;
    }

    /// Der Träger gleitet auf diesen Ton (MIDI, gebrochen); die Aufnahme läuft weiter.
    pub fn gleite(&mut self, ton: f32) {
        if ton.is_finite() {
            self.gleit_ziel = ton.clamp(12.0, 108.0);
        }
    }

    #[inline]
    pub fn ruht(&self) -> bool {
        !self.an
    }

    /// Der nächste innere Schritt: [`BLOCK`] Stereo-Frames.
    pub fn naechster_block(
        &mut self,
        w: &mut Werkbank,
        quelle: &Stimmspur,
        tafeln: &Tafeln,
    ) -> ([f32; BLOCK], [f32; BLOCK]) {
        if !self.an {
            return ([0.0; BLOCK], [0.0; BLOCK]);
        }
        self.schritt(w, quelle, tafeln);
        if self.aus {
            self.an = false;
        }
        (w.aus_l, w.aus_r)
    }

    /// Welchen Ton der Träger spielt (MIDI, gebrochen): die Taste samt Gleiten, Tonhöhe und Vibrato.
    #[inline]
    pub fn traegerton(&self, w: &Werkbank) -> f32 {
        // Vor dem ersten Schritt steht in der Werkbank noch nichts.
        let b = if self.frisch { &self.werte } else { &w.glatt };
        self.ton
            + b[TONHOEHE]
            + b[VIBRATO]
                * 0.01
                * (TAU * (self.frame as f32 / self.fs * b[VIBRATO_HZ]).fract()).sin()
    }

    // ---- innerer Schritt ----

    fn richte_ein(&mut self, w: &mut Werkbank, quelle: &Stimmspur) {
        *w = Werkbank {
            traeger: w.traeger,
            ..Werkbank::LEER
        };
        w.glatt = self.werte;
        let s = if self.bis > 0 {
            quelle.silbe_im(self.von, self.bis)
        } else {
            quelle.silbe(self.werte[ANFANG])
        };
        w.lauf = s.von;
        w.silbe_ein = s.einsatz;
        w.silbe_bis = s.bis;
        w.halt_von = s.halt_von;
        w.halt_bis = s.halt_bis.max(s.halt_von + 64);
        w.halt_pegel = s.pegel.max(1e-4);
        let mut z = mische(self.saat, mische(self.nr, self.ton as u32 + 1));
        w.rausch = mische(z, 77) | 1;
        for (j, u) in w.unter.iter_mut().enumerate() {
            u.rausch = mische(z, j as u32 + 11) | 1;
            u.cent = zufall(&mut z);
            u.kopf = zufall(&mut z);
            u.zeit = 0;
            u.halt_ab = zufall(&mut z);
            u.vib_phase = 0.5 + 0.5 * zufall(&mut z);
            u.vib_hz = zufall(&mut z);
            u.wandern = zufall(&mut z);
            u.wander_ziel = zufall(&mut z);
            u.wander_rest = 0.5 + 0.5 * zufall(&mut z);
        }
        for p in w.saege.iter_mut() {
            *p = 0.5 + 0.5 * zufall(&mut z);
        }
        self.frisch = false;
    }

    /// Wie viele Stimmen klingen, und welche Harmonie jede singt.
    #[inline]
    fn besetzung(&self) -> (usize, &'static [i32]) {
        let h = HARMONIEN
            .get(self.werte[HARMONIE].round() as usize)
            .copied()
            .unwrap_or(&[0]);
        let mut v = (self.werte[STIMMEN].round() as usize).clamp(1, UNTER);
        if self.werte[VERDOPPLUNG] > 0.001 && v == 1 && h.len() < 3 {
            v = if h.len() == 1 { 3 } else { 2 };
        }
        ((v * h.len()).clamp(1, UNTER), h)
    }

    fn schritt(&mut self, w: &mut Werkbank, quelle: &Stimmspur, t: &Tafeln) {
        let neu = self.frisch;
        if neu {
            self.richte_ein(w, quelle);
        }
        let zeit = BLOCK as f32 / self.fs;
        // Regler gleiten (20 ms); Stufen springen am Raster.
        let a = 1.0 - (-zeit / 0.020).exp();
        for (i, regler) in TAFEL.iter().enumerate() {
            if regler.stufen {
                w.glatt[i] = self.werte[i];
            } else {
                w.glatt[i] += a * (self.werte[i] - w.glatt[i]);
            }
        }
        self.ton += (1.0 - (-zeit / 0.012).exp()) * (self.gleit_ziel - self.ton);
        self.anker_setzen(w);
        let (anzahl, harmonie) = self.besetzung();
        let vocoder = w.glatt[ART] >= 0.5;
        self.verteile(w, anzahl, harmonie.len(), neu);
        if neu && vocoder && w.traeger.an != 0 {
            let u = &mut w.unter[0];
            u.zeit = ((0.5 + 0.5 * u.halt_ab) * MITLAUT_STREUT * self.fs) as i32;
        }
        w.aus_l = [0.0; BLOCK];
        w.aus_r = [0.0; BLOCK];
        // Körner: im Vocoder singt nur die Leitstimme, und von ihr nur „S“ und Atem.
        let mut lebt = false;
        let stumm = self.ausgestottert(w);
        for j in 0..UNTER {
            if j < anzahl && !(vocoder && j > 0) && !stumm {
                let schritte = harmonie
                    .get(j % harmonie.len().max(1))
                    .copied()
                    .unwrap_or(0)
                    + self.versatz;
                lebt |= self.unterstimme(w, j, schritte, quelle, vocoder);
            } else {
                // Abgewählte Stimmen klingen aus und stehen bereit.
                w.unter[j].plan = KEIN_KORN;
                w.unter[j].s = self.frame;
                w.unter[j].fertig = 0;
                w.unter[j].z = -1.0;
            }
            lebt |= koerner_rechnen(
                &mut w.koerner[j],
                self.frame,
                quelle.pcm(),
                quelle.anfang(),
                t,
                &mut w.aus_l,
                &mut w.aus_r,
            );
        }
        lebt |= !stumm && self.luftstimme(w, quelle, anzahl, vocoder);
        lebt |= koerner_rechnen(
            &mut w.koerner[UNTER],
            self.frame,
            quelle.luft(),
            quelle.anfang(),
            t,
            &mut w.aus_l,
            &mut w.aus_r,
        );
        if vocoder {
            lebt |= self.vocoder(w, quelle, t);
        }
        self.nachbearbeiten(w, lebt);
        self.lauf_weiter(w, quelle);
        self.frame += BLOCK as i32;
    }

    /// Pegel und Ort der Unterstimmen; Summe auf gleiche Leistung.
    fn verteile(&self, w: &mut Werkbank, anzahl: usize, harmonien: usize, neu: bool) {
        let h = harmonien.max(1);
        let dopplung = if self.werte[STIMMEN] >= 1.5 {
            0.35 + 0.65 * w.glatt[VERDOPPLUNG]
        } else {
            w.glatt[VERDOPPLUNG]
        };
        let mut summe = 0.0;
        let mut roh = [0.0f32; UNTER + 1];
        for (j, g) in roh.iter_mut().enumerate().take(anzahl) {
            *g = (if j % h == 0 {
                1.0
            } else {
                w.glatt[HARMONIEPEGEL]
            }) * if j < h { 1.0 } else { dopplung * 0.9 };
            summe += *g * *g;
        }
        let norm = 1.0 / summe.max(1.0).sqrt();
        let a = if neu { 1.0 } else { 0.03 };
        for (gewicht, roh) in w.gewicht.iter_mut().zip(&roh).take(UNTER) {
            *gewicht += a * (roh * norm - *gewicht);
        }
        w.gewicht[UNTER] += a * (norm - w.gewicht[UNTER]);
        // Einsatz gestreut: Leitstimme sofort, die übrigen bis 40 ms später.
        if neu {
            let streu = w.glatt[STREUUNG];
            for j in 1..UNTER {
                let u = &mut w.unter[j];
                u.zeit = ((0.006 + 0.034 * streu * (0.5 + 0.5 * u.halt_ab))
                    * self.fs
                    * if streu > 0.001 { 1.0 } else { 0.0 }) as i32;
            }
        }
    }

    /// Ort der Quelle zu einem Zeitpunkt `dn` Frames nach dem Blockanfang.
    #[inline]
    fn kopf_bei(&self, w: &Werkbank, dn: f32, versatz: f32) -> i32 {
        let tempo = w.glatt[TEMPO];
        if w.halt_n >= 0 {
            // Pendeln im haltbaren Stück, jede Stimme an anderer Stelle: keine Schleifennaht, weil Körner überblenden.
            let laenge = (w.halt_bis - w.halt_von).max(64) as f32;
            let lang = self.frame - w.halt_n;
            let umlauf = ((2.0 * laenge / 0.55) as i32).max(1);
            let p = lang as f32 + dn;
            let x = (0.5 + (0.45 * versatz) + ((lang % umlauf) as f32 + dn) * 2.0 / umlauf as f32)
                .rem_euclid(2.0);
            let y = if x < 1.0 { x } else { 2.0 - x };
            let ziel = w.halt_von as f32 + y * laenge - w.lauf as f32;
            // In den ersten 60 ms vom Lauf ins Pendel gleiten.
            let e = (p / (0.06 * self.fs)).clamp(0.0, 1.0);
            return w.lauf + (dn * (1.0 - e) + ziel * e) as i32;
        }
        let schritt = self.stotterschritt(w);
        if w.anker_n != KEIN_ANKER && schritt > 0.0 {
            let p = ((self.frame - w.anker_n) as f32 + dn).rem_euclid(schritt);
            return w.anker + (p * tempo) as i32;
        }
        w.lauf + (w.lauf_bruch + dn * tempo).round() as i32
    }

    /// Schrittlänge des Stotterns in Frames; 0 = aus.
    #[inline]
    fn stotterschritt(&self, w: &Werkbank) -> f32 {
        match w.glatt[STOTTERN].round() as i32 {
            1 => self.viertel * 0.5,
            2 => self.viertel / 3.0,
            3 => self.viertel * 0.25,
            4 => self.viertel / 6.0,
            5 => self.viertel * 0.125,
            _ => 0.0,
        }
    }

    /// Stottern: Anker setzen, sobald eingeschaltet wird.
    fn anker_setzen(&self, w: &mut Werkbank) {
        let schritt = self.stotterschritt(w);
        if schritt > 0.0 && w.anker_n == KEIN_ANKER {
            // Zurück auf das Taktraster gerechnet: Ein Ton neben dem Schlag bekommt zuerst einen verkürzten Schritt.
            let drin = (self.frame as f32 + self.takt_phase).rem_euclid(schritt);
            let drin = if schritt - drin < 8.0 { 0.0 } else { drin };
            w.anker = w.lauf - (drin * w.glatt[TEMPO]) as i32;
            w.anker_n = self.frame - drin as i32;
        } else if schritt <= 0.0 {
            w.anker_n = KEIN_ANKER;
        }
    }

    fn lauf_weiter(&self, w: &mut Werkbank, quelle: &Stimmspur) {
        let halten = w.glatt[HALTEN].round() as i32;
        if halten == 1 && self.gate && w.halt_n < 0 && w.lauf >= (w.halt_von + w.halt_bis) / 2 {
            w.halt_n = self.frame;
        }
        if w.halt_n >= 0 {
            if halten == 1 && self.gate {
                return; // der Lauf steht, bis losgelassen wird
            }
            w.halt_n = -1;
            w.lauf = (w.halt_von + w.halt_bis) / 2;
        }
        let v = w.lauf_bruch + w.glatt[TEMPO] * BLOCK as f32;
        let ganz = v.floor();
        w.lauf += ganz as i32;
        w.lauf_bruch = v - ganz;
        let ende = if self.bis > 0 {
            self.bis.min(quelle.ende())
        } else {
            quelle.ende()
        };
        if halten == 2 && w.lauf >= ende {
            w.lauf = self.von.min(ende - 1).max(0);
        }
    }

    /// Plant und startet die Körner einer Unterstimme. `true`, solange noch etwas kommt.
    fn unterstimme(
        &self,
        w: &mut Werkbank,
        j: usize,
        stufen: i32,
        quelle: &Stimmspur,
        nur_atem: bool,
    ) -> bool {
        let ende = self.frame + BLOCK as i32;
        if self.frame == 0 && w.unter[j].fertig == 0 && w.unter[j].plan.start == LEER {
            // Zusatzstimmen beginnen um ihren Versatz später, sonst läsen sie den Rest der vorigen Silbe.
            w.unter[j].s = w.unter[j].zeit - (0.004 * self.fs) as i32;
        }
        for _ in 0..12 {
            if w.unter[j].fertig != 0 {
                break;
            }
            if w.unter[j].plan.start == LEER {
                self.plane(w, j, stufen, quelle, nur_atem);
                continue;
            }
            if w.unter[j].plan.start >= ende {
                break;
            }
            let k = w.unter[j].plan;
            if let Some(p) = w.koerner[j].iter_mut().find(|p| p.start == LEER) {
                *p = k;
            }
            w.unter[j].plan = KEIN_KORN;
        }
        w.unter[j].fertig == 0
    }

    /// Schritte in der siebenstufigen Leiter ab `ton`.
    #[inline]
    fn harmonieton(&self, w: &Werkbank, ton: f32, schritte: i32) -> f32 {
        if schritte == 0 {
            return ton;
        }
        if schritte % 7 == 0 {
            return ton + (schritte / 7 * 12) as f32;
        }
        let l = LEITERN[MUTTER[(w.glatt[TONLEITER].round() as usize).min(6)]];
        let g = w.glatt[GRUNDTON].round();
        let okt = ((ton - g + 0.01) / 12.0).floor();
        let rest = ton - g - okt * 12.0;
        let mut i = 0usize;
        let mut best = f32::MAX;
        for (k, st) in l.iter().enumerate() {
            let d = (rest - *st as f32).abs();
            if d < best {
                best = d;
                i = k;
            }
        }
        let k = i as i32 + schritte;
        g + okt * 12.0 + (k.div_euclid(7) * 12 + l[k.rem_euclid(7) as usize % l.len()]) as f32
    }

    /// Das nächste Korn: Ort, Tonhöhe, Kopf, Pegel.
    fn plane(&self, w: &mut Werkbank, j: usize, stufen: i32, quelle: &Stimmspur, nur_atem: bool) {
        let mut u = w.unter[j];
        let dn = (u.s - self.frame) as f32 + u.s_bruch;
        let ort = self.kopf_bei(
            w,
            dn - u.zeit as f32,
            u.halt_ab * w.glatt[STREUUNG].max(if j > 0 { 0.4 } else { 0.0 }),
        );
        let ende = quelle.ende();
        let teil = self.bis > 0 || self.werte[ANFANG] > 0.0;
        let bis = if teil && w.glatt[HALTEN].round() as i32 != 2 {
            w.silbe_bis.min(ende)
        } else {
            ende
        };
        if ort >= bis {
            u.fertig = 1;
            w.unter[j] = u;
            return;
        }
        let Some(m) = quelle.marke(ort.max(quelle.anfang())) else {
            u.fertig = 1;
            w.unter[j] = u;
            return;
        };
        let g_stimme = w.gewicht[j];
        let streu = w.glatt[STREUUNG];
        let b = w.glatt;
        // Ort der Marke auf der Zeitachse des Tons, falls ungedehnt gespielt wird.
        let glatt_lauf = w.halt_n < 0
            && w.anker_n == KEIN_ANKER
            && (b[TEMPO] - 1.0).abs() < 1e-4
            && w.lauf_bruch == 0.0;
        let marke_s = self.frame + (m.pos - w.lauf) + u.zeit;
        let mut k = KEIN_KORN;
        let (abstand, l, r, g);
        let stimmhaft = m.stimme > 0.5;
        // Halten: Pegelschwankungen der Aufnahme ausgleichen.
        let ausgleich = if w.halt_n >= 0 {
            (w.halt_pegel / m.pegel).clamp(0.4, 2.5)
        } else {
            1.0
        };
        if stimmhaft {
            let dt = u.abstand / self.fs;
            // Langsames Wandern jeder Zusatzstimme.
            u.wander_rest -= dt * 1.1;
            if u.wander_rest <= 0.0 {
                u.wander_rest = 0.6 + 0.4 * zufall(&mut u.rausch);
                u.wander_ziel = zufall(&mut u.rausch);
            }
            u.wandern += (1.0 - (-dt / 0.35).exp()) * (u.wander_ziel - u.wandern);
            let roh = hz_zu_ton(self.fs / m.rechts.max(8.0));
            let zittern = (roh - m.ton).clamp(-0.6, 0.6);
            let n = m.mitte + b[DRIFT] * m.drift + b[VIBRATO_ALT] * m.vib;
            let h = b[TONFANG];
            let ziel = b[ZIEL].round() as i32;
            let mut ton = match ziel {
                0 => {
                    let z = leiterton(
                        w.glatt[TONLEITER].round() as usize,
                        w.glatt[GRUNDTON].round(),
                        n,
                        u.z,
                    );
                    let wechsel = (z - u.z).abs() > 0.01;
                    u.z = z;
                    let e = z - n;
                    let t95 = 0.4 * (1.0 - h).powi(3);
                    if t95 < 0.0005 || (wechsel && t95 < 0.03) {
                        u.c = e;
                    } else {
                        u.c += (1.0 - (-3.0 * dt / t95).exp()) * (e - u.c);
                    }
                    let grund = n + u.c;
                    // Rasten und Nachziehen laufen am gesungenen Ton: Ein gezogener verstellt die Nachbarn nicht.
                    grund + self.harmonieton(w, m.ziel(z), stufen) - z
                }
                1 => {
                    let grund =
                        self.ton + (1.0 - h * h) * (b[DRIFT] * m.drift + b[VIBRATO_ALT] * m.vib);
                    grund + self.harmonieton(w, self.ton.round(), stufen) - self.ton.round()
                }
                2 => self.harmonieton(w, self.ton.round(), stufen),
                _ => {
                    let n = n + m.versatz;
                    n + self.harmonieton(w, n.round(), stufen) - n.round()
                }
            };
            // Im Tonleiter- und im freien Betrieb verschiebt die Taste gegen C4 (60).
            if ziel == 0 || ziel == 3 {
                ton += self.ton - 60.0;
            }
            ton += b[TONHOEHE];
            let unruhe = if ziel == 2 {
                0.0
            } else {
                zittern * (1.0 - h * h) * b[VIBRATO_ALT].min(1.0)
            };
            // Eigenes Vibrato, blendet nach 0,2 s ein.
            u.vib_phase += dt * (b[VIBRATO_HZ] + if j > 0 { 0.6 * streu * u.vib_hz } else { 0.0 });
            u.vib_phase -= u.vib_phase.floor();
            let ein = ((self.frame as f32 / self.fs - 0.2) / 0.4).clamp(0.0, 1.0);
            ton += b[VIBRATO] * 0.01 * ein * (TAU * u.vib_phase).sin();
            if j > 0 {
                ton += streu * (0.12 * u.cent + 0.09 * u.wandern);
            }
            let ton_ganz = ton + unruhe;
            let ton_ganz = if ton_ganz.is_finite() {
                ton_ganz.clamp(12.0, 118.0)
            } else {
                60.0
            };
            let kopf = b[KOPF] + if j > 0 { streu * 1.0 * u.kopf } else { 0.0 };
            let phi = (kopf / 12.0).exp2().clamp(0.45, 2.1);
            // Unverändert? Dann genau auf der Marke bleiben: Die Fenster ergänzen sich zu eins.
            let gleich = (ton_ganz - roh).abs() < 2.0e-4 && phi == 1.0 && glatt_lauf;
            let periode = 0.5 * (m.links + m.rechts);
            abstand = if gleich {
                m.rechts
            } else {
                self.fs / ton_zu_hz(ton_ganz)
            };
            if gleich && (marke_s - u.s).abs() < (m.links * 0.75) as i32 {
                if m.einholen {
                    // Bis zu einer halben Periode auf einmal wäre ein Stolpern in der Stimme, 3 % je Periode hört niemand.
                    let weg = (marke_s - u.s) as f32 + m.bruch - u.s_bruch;
                    let v = u.s_bruch + weg.clamp(-0.03 * periode, 0.03 * periode);
                    let ganz = v.floor();
                    u.s += ganz as i32;
                    u.s_bruch = v - ganz;
                } else {
                    u.s = marke_s;
                    u.s_bruch = m.bruch;
                }
            }
            let grenze = 2.5 * abstand;
            l = (m.links.min(1.6 * periode) / phi).min(grenze);
            r = (m.rechts.min(1.6 * periode) / phi).min(grenze);
            let verh = (phi * abstand / periode).sqrt().clamp(0.35, 1.7);
            let mut gg = if gleich { 1.0 } else { verh };
            // Rauheit: jedes zweite Korn leiser und versetzt (Unterton bei halber Frequenz).
            if b[RAUHEIT] > 0.001 && u.zaehler & 1 == 1 {
                gg *= 1.0 - 0.7 * b[RAUHEIT];
                u.s_bruch += b[RAUHEIT] * 0.09 * abstand * (1.0 + 0.5 * zufall(&mut u.rausch));
                let ganz = u.s_bruch.floor();
                u.s += ganz as i32;
                u.s_bruch -= ganz;
            }
            g = if nur_atem { 0.0 } else { gg };
            k.phi = phi;
            k.stufe = Tafeln::stufe(phi);
            if j == 0 {
                w.gesungen = ton_ganz;
            }
        } else {
            // „S“, Atem, Pausen: Zeitraster der Quelle, nie verschoben. Zusatzstimmen leiser, sonst zischt der Chor.
            abstand = m.rechts;
            l = m.links;
            r = m.rechts;
            g = 10f32.powf(b[ATEM] / 20.0) * if j > 0 { 0.4 } else { 1.0 };
            u.z = -1.0;
            if glatt_lauf && marke_s > u.s - (m.links * 0.75) as i32 {
                u.s = marke_s;
                u.s_bruch = m.bruch;
            }
            k.phi = 1.0;
            k.stufe = 0;
            if j == 0 {
                w.gesungen = 0.0;
            }
        }
        // Quellort: gedehntes Stimmloses würde als Wiederholung pfeifen, darum versetzt und jedes zweite rückwärts.
        let mut q = m.pos;
        if !stimmhaft && !glatt_lauf {
            q += (zufall(&mut u.rausch) * 0.5 * m.rechts) as i32;
            if u.zaehler & 1 == 1 && w.anker_n == KEIN_ANKER {
                k.phi = -1.0;
            }
        }
        // Erstes Frame des Korns; was schon vorbei ist, wird mitten im Fenster begonnen (nur am Tonanfang).
        let s0 = u.s as f32 + u.s_bruch;
        u.abstand = abstand.clamp(12.0, 4000.0);
        u.flanke = l.clamp(4.0, 4000.0);
        if self.frame > 0 && s0 < self.frame as f32 + 2.0 {
            // Die Mitte liegt schon hinter uns: Dieses Korn begänne in der fallenden Flanke, also mit einem Knack.
            let v = u.s_bruch + u.abstand;
            let ganz = v.floor();
            u.s += ganz as i32;
            u.s_bruch = v - ganz;
            w.unter[j] = u;
            return;
        }
        let mut l = l.max(4.0);
        let start = ((u.s_bruch - l).ceil()) as i32 + u.s;
        let beginn = start.max(self.frame);
        if start < self.frame && self.frame > 0 {
            l = (s0 - self.frame as f32).max(4.0);
        }
        k.start = beginn;
        k.d0 = (beginn - u.s) as f32 - u.s_bruch;
        k.l_kehr = 1.0 / l;
        k.rechts = r.max(4.0);
        k.r_kehr = 1.0 / k.rechts;
        // Quellort bei d0.
        let x = m.bruch + k.d0 * k.phi;
        let ganz = x.floor();
        k.q = q + ganz as i32;
        k.q_bruch = x - ganz;
        // Ganzzahlige Lage bei unverändertem Lauf: Rundungsrest wegnehmen.
        if k.phi == 1.0 && (k.q_bruch < 1e-3 || k.q_bruch > 0.999) {
            if k.q_bruch > 0.5 {
                k.q += 1;
            }
            k.q_bruch = 0.0;
        }
        let ort_st = ort_im_bild(j, w.glatt[VERDOPPLUNG], u.halt_ab);
        let g = g * g_stimme * ausgleich;
        k.gl = g * ort_st.0;
        k.gr = g * ort_st.1;
        u.plan = k;
        u.zaehler = u.zaehler.wrapping_add(1);
        // Weiter um einen Abstand.
        let v = u.s_bruch + u.abstand;
        let ganz = v.floor();
        u.s += ganz as i32;
        u.s_bruch = v - ganz;
        w.unter[j] = u;
    }

    /// Der Luftanteil: festes Zeitraster von 5 ms, unverschoben.
    fn luftstimme(
        &self,
        w: &mut Werkbank,
        quelle: &Stimmspur,
        anzahl: usize,
        vocoder: bool,
    ) -> bool {
        let raster = 240i32;
        let ende = self.frame + BLOCK as i32;
        let mut u = w.unter[UNTER];
        if self.frame == 0 && u.plan.start == LEER {
            u.s = 0;
        }
        for _ in 0..3 {
            if u.fertig != 0 || u.s - raster >= ende {
                break;
            }
            let ort = self.kopf_bei(w, (u.s - self.frame) as f32, 0.0);
            let teil = self.bis > 0 || self.werte[ANFANG] > 0.0;
            let bis = if teil && w.glatt[HALTEN].round() as i32 != 2 {
                w.silbe_bis.min(quelle.ende())
            } else {
                quelle.ende()
            };
            if ort >= bis {
                u.fertig = 1;
                break;
            }
            let ruhig = w.halt_n < 0
                && w.anker_n == KEIN_ANKER
                && (w.glatt[TEMPO] - 1.0).abs() < 1e-4
                && w.lauf_bruch == 0.0;
            let mut k = KEIN_KORN;
            let start = (u.s - raster + 1).max(self.frame);
            k.start = start;
            k.d0 = (start - u.s) as f32;
            k.l_kehr = 1.0 / raster as f32;
            k.rechts = raster as f32;
            k.r_kehr = k.l_kehr;
            let mut q = ort;
            k.phi = 1.0;
            if !ruhig {
                q += (zufall(&mut u.rausch) * 0.5 * raster as f32) as i32;
                if u.zaehler & 1 == 1 {
                    k.phi = -1.0;
                }
            }
            k.q = q + (k.d0 * k.phi) as i32;
            let g = w.gewicht[UNTER]
                * (1.0 + 0.5 * (anzahl as f32 - 1.0)).sqrt()
                * 10f32.powf(w.glatt[ATEM].max(-24.0) * 0.5 / 20.0)
                * if vocoder { 0.35 } else { 1.0 };
            k.gl = g;
            k.gr = g;
            if let Some(p) = w.koerner[UNTER].iter_mut().find(|p| p.start == LEER) {
                *p = k;
            }
            u.zaehler = u.zaehler.wrapping_add(1);
            u.s += raster;
        }
        w.unter[UNTER] = u;
        u.fertig == 0
    }

    /// Wie viel lauter oder leiser der Sägezahn klingen muss, damit die Bänder zusammen so laut sind wie die Hüllen der
    /// Stimme, gleich welche Taste: Die Faustformel `c` je Band stimmt nur, solange viele Obertöne in ein Band fallen.
    /// Höchstens 12 dB nach oben und unten; folgt in 2 ms und bleibt in Pausen stehen.
    fn ausgleich(
        &self,
        w: &mut Werkbank,
        huellen: &[f32; BAENDER],
        c: &[f32; BAENDER],
        hz: f32,
        t: &Tafeln,
    ) -> f32 {
        let ton = hz_zu_ton(hz).clamp(0.0, 126.999);
        let (unten, f) = (ton as usize, ton.fract());
        let Some([a, b]) = t.saegekraft.get(unten..unten + 2) else {
            return 1.0;
        };
        let (mut soll, mut ist) = (0.0f32, 0.0f32);
        for ((h, c), (a, b)) in huellen.iter().zip(c).zip(a.iter().zip(b)) {
            soll += h * h;
            ist += (h / c).powi(2) * (a + (b - a) * f);
        }
        if soll > 1e-7 {
            let ziel = (soll / ist.max(1e-12)).sqrt().clamp(0.25, 4.0);
            let schritt = if w.ausgleich > 0.0 {
                1.0 - (-(BLOCK as f32) / (0.002 * self.fs)).exp()
            } else {
                1.0
            };
            w.ausgleich += schritt * (ziel - w.ausgleich);
        }
        if w.ausgleich > 0.0 { w.ausgleich } else { 1.0 }
    }

    /// Zwanzig Bänder: Hüllkurven der Stimme auf einem fremden Träger, sonst auf einem breiten Sägezahn (oder Rauschen).
    fn vocoder(&self, w: &mut Werkbank, quelle: &Stimmspur, t: &Tafeln) -> bool {
        let ort = self.kopf_bei(w, BLOCK as f32, 0.0);
        let (ort, offen, lebt) = self.mund(w, ort, quelle.ende());
        let huellen = if offen <= 0.0 {
            [0.0; BAENDER]
        } else if w.traeger.an != 0 {
            Self::am_kopf(&self.je_periode(quelle, ort), w.glatt[KOPF])
        } else {
            Self::am_kopf(&Self::huellen(quelle, ort), w.glatt[KOPF])
        };
        let huellen = huellen.map(|h| h * offen);
        if w.traeger.an != 0 {
            self.auf_traeger(w, t, &huellen);
        } else {
            self.auf_saegen(w, t, huellen);
        }
        for z in w.band.z.iter_mut().flatten() {
            if z.abs() < STILL {
                *z = 0.0;
            }
        }
        lebt || w.band.pegel.iter().any(|p| *p > 1e-6)
    }

    /// Wo der Mund des Vocoders steht, wie weit er offen ist (1 bis 0) und ob noch etwas kommt. An der eigenen Grenze bleibt er
    /// stehen und schließt sich: Dahinter beginnt die nächste Silbe, und ein langer Ausklang sänge sie sonst mit.
    #[inline]
    fn mund(&self, w: &Werkbank, ort: i32, ende: i32) -> (i32, f32, bool) {
        let halten = w.glatt[HALTEN].round() as i32;
        if self.vocoder_bis <= 0 || halten == 2 {
            let lebt = ort < ende;
            return (ort, if lebt { 1.0 } else { 0.0 }, lebt);
        }
        let bis = self.vocoder_bis.min(ende);
        let lauf = if halten == 0 { ort.max(w.lauf) } else { ort };
        let offen = (1.0 - (lauf - bis) as f32 / (MUND_ZU * self.fs)).clamp(0.0, 1.0);
        // Eine gehaltene Taste stottert weiter, auch wenn ihre Silbe kürzer ist als die Zelle, und danach noch so lange, bis der
        // Weg ohne Stottern am Ende der Silbe steht.
        let stottert = w.anker_n != KEIN_ANKER && (halten == 1 || w.lauf < bis);
        let steht = (bis - (MUND_STEHT * self.fs) as i32).max(self.von);
        (ort.min(steht), offen, offen > 0.0 || stottert)
    }

    /// Ein Schuss („ganz“) mit eigener Grenze stottert so lange, wie seine Silbe dauert: Die Zellen allein hörten nie auf.
    #[inline]
    fn ausgestottert(&self, w: &Werkbank) -> bool {
        self.vocoder_bis > 0
            && w.anker_n != KEIN_ANKER
            && w.glatt[HALTEN].round() as i32 == 0
            && w.lauf >= self.vocoder_bis
    }

    /// Wie laut die Stimme bei `ort` in jedem Band ist.
    fn huellen(quelle: &Stimmspur, ort: i32) -> [f32; BAENDER] {
        let leer = [0.0f32; BAENDER];
        let (a, b) = (
            quelle.band(ort).unwrap_or(&leer),
            quelle.band(ort + BANDSCHRITT as i32).unwrap_or(&leer),
        );
        let e = (ort.max(0) as usize % BANDSCHRITT) as f32 / BANDSCHRITT as f32;
        std::array::from_fn(|i| a[i] + (b[i] - a[i]) * e)
    }

    /// Dasselbe, über genau eine Periode der Stimme gemittelt: Unter 120 Hz schwingen die Hüllen sonst mit ihrem Grundton, und
    /// neben jedem Oberton des Trägers klänge ein fremder. Stimmloses bleibt so scharf, wie es ist.
    fn je_periode(&self, quelle: &Stimmspur, ort: i32) -> [f32; BAENDER] {
        // Die halbe Periode bei 54 Hz in Schritten des Rasters: sieben bei 48 kHz, höchstens 28.
        let weit = 7.0 * self.fs * (1.0 / 48_000.0);
        let je = 1.0 / BANDSCHRITT as f32;
        let halb = quelle
            .marke(ort)
            .filter(|m| m.stimme > 0.5)
            .map_or(0.5, |m| (0.5 * je * m.rechts).clamp(0.5, weit));
        let mitte = ort.max(0) as f32 * je;
        let ab = (mitte - halb).max(0.0) as usize;
        let mut leistung = [0.0f32; BAENDER];
        let zeilen = (2.0 * halb) as usize + 3;
        for (i, pegel) in quelle.baender.iter().enumerate().skip(ab).take(zeilen) {
            let g = (halb + 0.5 - (i as f32 - mitte).abs()).clamp(0.0, 1.0);
            for (summe, h) in leistung.iter_mut().zip(pegel) {
                *summe += g * h * h;
            }
        }
        leistung.map(|l| (l / (2.0 * halb)).sqrt())
    }

    /// Der Kopf verschiebt die Hüllkurve: Band b holt seinen Pegel bei f/phi, in Bandschritten verschoben.
    fn am_kopf(pegel: &[f32; BAENDER], kopf: f32) -> [f32; BAENDER] {
        let versatz = kopf / 12.0 / ((10_000.0f32 / 110.0).log2() / (BAENDER - 1) as f32);
        std::array::from_fn(|k| {
            let p = (k as f32 - versatz).clamp(0.0, (BAENDER - 1) as f32);
            let i = (p as usize).min(BAENDER - 2);
            let f = p - i as f32;
            pegel[i] + (pegel[i + 1] - pegel[i]) * f
        })
    }

    fn auf_saegen(&self, w: &mut Werkbank, t: &Tafeln, mut ziel: [f32; BAENDER]) {
        // Der BLEP braucht vier getrennte Frames je Sprung: Der Träger endet bei 0,2 fs, sonst liefe die Phase davon.
        let hz = ton_zu_hz(self.traegerton(w)).clamp(8.0, 0.2 * self.fs);
        let q = 2.7 / 0.6436;
        let rauschen = w.glatt[TRAEGER];
        // Der Sägezahn trägt je Band sqrt(2 f0 / (pi² f Q)); das wird hier ausgeglichen.
        let c_saege: [f32; BAENDER] =
            std::array::from_fn(|k| (2.0 * hz / (PI * PI * t.band_hz[k] * q)).sqrt().max(0.02));
        let saege_laut = (1.0 - rauschen) * self.ausgleich(w, &ziel, &c_saege, hz, t);
        for (k, z) in ziel.iter_mut().enumerate() {
            let c_rausch = (t.band_hz[k] / q / (0.5 * self.fs)).sqrt() * 0.577;
            *z *= saege_laut / c_saege[k] + rauschen / c_rausch;
        }
        let dt = [0.0f32, 0.0062, -0.0068, 0.0131, -0.0124]
            .map(|v| (hz * (1.0 + v * (0.35 + w.glatt[STREUUNG]))) / self.fs);
        const LINKS: [f32; SAEGEN] = [0.62, 0.62, 0.18, 0.12, 0.66];
        const RECHTS: [f32; SAEGEN] = [0.62, 0.18, 0.62, 0.66, 0.12];
        let g_kehr = 1.0 / BLOCK as f32;
        let mut stufe = [0.0f32; BAENDER];
        for k in 0..BAENDER {
            stufe[k] = (ziel[k] - w.band.pegel[k]) * g_kehr;
        }
        for i in 0..BLOCK {
            let (mut xl, mut xr) = (0.0f32, 0.0f32);
            if rauschen < 0.999 {
                for (n, p) in w.saege.iter_mut().enumerate() {
                    let y = saege(*p, dt[n]);
                    *p += dt[n];
                    if *p >= 1.0 {
                        *p -= 1.0;
                    }
                    xl += y * LINKS[n];
                    xr += y * RECHTS[n];
                }
                xl *= 1.0 - rauschen;
                xr *= 1.0 - rauschen;
            }
            if rauschen > 0.001 {
                xl += rauschen * zufall(&mut w.rausch);
                xr += rauschen * zufall(&mut w.rausch);
            }
            let (l, r) = baender(&mut w.band, t, &stufe, xl, xr);
            w.aus_l[i] += l;
            w.aus_r[i] += r;
        }
    }

    /// Der fremde Träger spricht (Kreuzsynthese): Jedes Band wird durch seinen eigenen Pegel geteilt und mit dem der Stimme
    /// genommen. Welche Obertöne in welches Band fallen, hängt an der Taste; darum misst ein zweiter Schritt, was
    /// herauskommt, und stellt es in 20 ms auf die Lautheit der Stimme.
    fn auf_traeger(&self, w: &mut Werkbank, t: &Tafeln, huellen: &[f32; BAENDER]) {
        let traeger = &mut w.traeger;
        let q = 2.7 / 0.6436;
        let hauch = w.glatt[TRAEGER];
        let mittel = |x: &[f32; BAENDER]| {
            (x.iter().map(|p| p * p).sum::<f32>() * (1.0 / BAENDER as f32)).sqrt()
        };
        // Das Rauschen steht im Ganzen so laut wie der Träger; „Hauch“ mischt zwischen beiden.
        let rausch: [f32; BAENDER] =
            std::array::from_fn(|k| (t.band_hz[k] / q / (0.5 * self.fs)).sqrt() * 0.577);
        let laut = mittel(&traeger.pegel).max(1.0e-9);
        let (g_klang, g_rausch) = (1.0 - hauch, hauch * laut / mittel(&rausch));
        let boden = TRAEGER_BODEN * laut;
        let g_kehr = 1.0 / BLOCK as f32;
        let mut stufe = [0.0f32; BAENDER];
        for k in 0..BAENDER {
            let da = ((g_klang * traeger.pegel[k]).powi(2) + (g_rausch * rausch[k]).powi(2)).sqrt();
            stufe[k] = (huellen[k] / da.max(boden) - w.band.pegel[k]) * g_kehr;
        }
        let ziel = ((traeger.soll + 1.0e-9) / (traeger.ist + 1.0e-9))
            .sqrt()
            .clamp(0.35, 2.8);
        let (mut v, dv) = (traeger.faktor, (ziel - traeger.faktor) * g_kehr);
        traeger.faktor = ziel;
        let mut leistung = 0.0f32;
        for i in 0..BLOCK {
            let (mut xl, mut xr) = (g_klang * traeger.l[i], g_klang * traeger.r[i]);
            if hauch > 0.001 {
                xl += g_rausch * zufall(&mut w.rausch);
                xr += g_rausch * zufall(&mut w.rausch);
            }
            let (l, r) = baender(&mut w.band, t, &stufe, xl, xr);
            leistung += l * l + r * r;
            v += dv;
            w.aus_l[i] += v * l;
            w.aus_r[i] += v * r;
        }
        let a = 1.0 - (-(BLOCK as f32) / (0.020 * self.fs)).exp();
        traeger.soll += a * (huellen.iter().map(|h| h * h).sum::<f32>() - traeger.soll);
        traeger.ist += a * (leistung * (0.5 / BLOCK as f32) - traeger.ist);
    }

    /// Höhen, Wärme, Hüllkurve, Pegel.
    fn nachbearbeiten(&mut self, w: &mut Werkbank, lebt: bool) {
        let fs = self.fs;
        let b = w.glatt;
        // Höhen: unter null fährt ein Tiefpass zu, über null hebt ein Regal ab 5 kHz.
        let h = b[HOEHEN];
        if h < -0.002 {
            let f = 18_000.0 * (h * 6.0).exp2();
            let g = (PI * (f / fs).min(0.45)).tan();
            let k = 1.25;
            let a1 = 1.0 / (1.0 + g * (g + k));
            // Ein kleines Stück offen blendet das Filter ein, statt es zu schalten.
            let misch = (-h * 20.0).min(1.0);
            for (puffer, z) in [(&mut w.aus_l, 0usize), (&mut w.aus_r, 2usize)] {
                let (mut i1, mut i2) = (w.tief[z], w.tief[z + 1]);
                for x in puffer.iter_mut() {
                    let v1 = a1 * (i1 + g * (*x - i2));
                    let v2 = i2 + g * v1;
                    i1 = 2.0 * v1 - i1;
                    i2 = 2.0 * v2 - i2;
                    *x += misch * (v2 - *x);
                }
                w.tief[z] = if i1.abs() < STILL { 0.0 } else { i1 };
                w.tief[z + 1] = if i2.abs() < STILL { 0.0 } else { i2 };
            }
        } else if h > 0.002 {
            let g = (PI * 5_200.0 / fs).tan();
            let a = g / (1.0 + g);
            let hub = 10f32.powf(h * 9.0 / 20.0) - 1.0;
            for (puffer, z) in [(&mut w.aus_l, 0usize), (&mut w.aus_r, 1usize)] {
                let mut s = w.hoch[z];
                for x in puffer.iter_mut() {
                    let v = (*x - s) * a;
                    let tief = v + s;
                    s = tief + v;
                    *x += hub * (*x - tief);
                }
                w.hoch[z] = if s.abs() < STILL { 0.0 } else { s };
            }
        }
        // Wärme: x/sqrt(1+x²) mit Stammfunktion (kein Treppenklang), leicht unsymmetrisch, lautheitsneutral.
        let wa = b[WAERME];
        if wa > 0.002 {
            let vor = 1.0 + 11.0 * wa * wa;
            let vor = vor * 1.6;
            let schief = 0.16 * wa;
            let misch = (wa * 6.0).min(1.0);
            let nach = (0.92 / vor.powf(0.72)) * 1.25;
            let stamm = |x: f32| (1.0 + x * x).sqrt();
            let ruhe = schief / stamm(schief);
            for (puffer, z) in [(&mut w.aus_l, 0usize), (&mut w.aus_r, 1usize)] {
                let mut alt = w.satt[z];
                let (mut g1, mut g2) = (w.satt_dc[2 * z], w.satt_dc[2 * z + 1]);
                for x in puffer.iter_mut() {
                    let u = *x * vor + schief;
                    let d = u - alt;
                    let y = if d.abs() > 1e-3 {
                        (stamm(u) - stamm(alt)) / d
                    } else {
                        let m = 0.5 * (u + alt);
                        m / stamm(m)
                    };
                    alt = u;
                    let y = (y - ruhe) * nach;
                    // Gleichanteil weg (20 Hz).
                    let hp = y - g1;
                    g1 += 0.0026 * hp;
                    g2 = hp;
                    *x += misch * (hp - *x);
                }
                w.satt[z] = alt;
                w.satt_dc[2 * z] = if g1.abs() < STILL { 0.0 } else { g1 };
                w.satt_dc[2 * z + 1] = g2;
            }
        }
        // Hüllkurve: Anstieg, Halten, Nachlauf; das Tor des Stotterns; Anschlag und Pegel.
        let zeit = BLOCK as f32 / fs;
        if self.gate {
            w.huelle = (w.huelle + zeit / b[ANSTIEG].max(0.001)).min(1.0);
        } else {
            w.huelle *= (-6.9 * zeit / b[NACHLAUF].max(0.01)).exp();
            if w.huelle < 2.0e-4 {
                w.huelle = 0.0;
            }
        }
        let schritt = self.stotterschritt(w);
        let tor = if schritt > 0.0 && w.anker_n != KEIN_ANKER {
            let p = ((self.frame - w.anker_n) as f32 + BLOCK as f32).rem_euclid(schritt) / schritt;
            if p < b[TORLAENGE] || b[TORLAENGE] > 0.995 {
                1.0
            } else {
                0.0
            }
        } else {
            1.0
        };
        w.tor += (1.0 - (-zeit / 0.0022).exp()) * (tor - w.tor);
        let pegel = w.huelle * w.tor * self.schlag * 10f32.powf(b[PEGEL] / 20.0);
        let mut p = w.pegel_alt;
        let dp = (pegel - p) / BLOCK as f32;
        let mut gut = true;
        for (l, r) in w.aus_l.iter_mut().zip(w.aus_r.iter_mut()) {
            p += dp;
            *l *= p;
            *r *= p;
            gut &= l.is_finite() && r.is_finite();
        }
        w.pegel_alt = pegel;
        if !gut {
            // Nicht-Zahl: Zustand leeren, still weiter.
            *w = Werkbank::LEER;
            self.aus = true;
        }
        if (!self.gate && w.huelle == 0.0) || !lebt {
            self.aus = true;
        }
    }
}

/// Nächster Ton der Leiter, mit Vorliebe für den laufenden (`alt`, 0 = keiner).
pub fn leiterton(leiter: usize, grund: f32, n: f32, alt: f32) -> f32 {
    let l = LEITERN[leiter.min(LEITERN.len() - 1)];
    let okt = ((n - grund) / 12.0).floor() * 12.0 + grund;
    let (mut best, mut ziel) = (f32::MAX, n.round());
    // Die oberste Stufe der Oktave darunter und der Grundton darüber gehören dazu.
    for st in l.iter().copied().chain([12, l[l.len() - 1] - 12]) {
        let k = okt + st as f32;
        let d = (n - k).abs();
        if d < best {
            best = d;
            ziel = k;
        }
    }
    if alt > 0.0 && (n - alt).abs() < best + 0.3 {
        alt
    } else {
        ziel
    }
}

/// Die Tonklassen einer Leiter ab dem Grundton.
pub fn leiter(leiter: usize) -> &'static [i32] {
    LEITERN[leiter.min(LEITERN.len() - 1)]
}

/// Die siebenstufige Mutterleiter für Akkorde.
pub fn mutterleiter(leiter: usize) -> &'static [i32] {
    LEITERN[MUTTER[leiter.min(MUTTER.len() - 1)]]
}

/// Ort im Stereobild: Leitstimme Mitte, weitere abwechselnd aussen; gleiche Leistung.
#[inline]
fn ort_im_bild(j: usize, breite: f32, zufall: f32) -> (f32, f32) {
    if j == 0 {
        return (1.0, 1.0);
    }
    const ORTE: [f32; UNTER] = [0.0, -0.75, 0.75, -0.45, 0.45, -1.0, 1.0, 0.15];
    let p = (ORTE[j % UNTER] + 0.12 * zufall).clamp(-1.0, 1.0) * (0.35 + 0.65 * breite);
    let w = (p + 1.0) * 0.25 * PI;
    (
        w.cos() * std::f32::consts::SQRT_2,
        w.sin() * std::f32::consts::SQRT_2,
    )
}

/// Rechnet alle laufenden Körner einer Unterstimme über einen Block. `true`, solange eines läuft.
#[inline]
fn koerner_rechnen(
    koerner: &mut [Korn; KOERNER],
    frame: i32,
    pcm: &[f32],
    anfang: i32,
    t: &Tafeln,
    aus_l: &mut [f32; BLOCK],
    aus_r: &mut [f32; BLOCK],
) -> bool {
    let mut lebt = false;
    for k in koerner.iter_mut() {
        if k.start == LEER {
            continue;
        }
        let von = (k.start - frame).clamp(0, BLOCK as i32) as usize;
        let zeilen = t
            .kern
            .get(k.stufe as usize * (PHASEN + 1)..(k.stufe as usize + 1) * (PHASEN + 1))
            .unwrap_or(&[]);
        let basis = i64::from(k.q) - i64::from(anfang) - (TAPS as i64 / 2 - 1);
        let mut fertig = false;
        if k.gl == 0.0 && k.gr == 0.0 {
            // Stummes Korn (Vocoder): nur die Zeit läuft.
            if (frame + BLOCK as i32 - k.start) as f32 + k.d0 >= k.rechts {
                k.start = LEER;
            } else {
                lebt = true;
            }
            continue;
        }
        for i in von..BLOCK {
            let alter = (frame + i as i32 - k.start) as f32;
            let d = k.d0 + alter;
            if d >= k.rechts {
                fertig = true;
                break;
            }
            let f = if d < 0.0 {
                t.fenster(-d * k.l_kehr)
            } else {
                t.fenster(d * k.r_kehr)
            };
            let q = k.q_bruch + k.phi * alter;
            let ganz = q.floor();
            let phase = ((q - ganz) * PHASEN as f32 + 0.5) as usize;
            let ab = basis + ganz as i64;
            if ab < 0 {
                continue;
            }
            let (Some(x), Some(c)) = (pcm.get(ab as usize..ab as usize + TAPS), zeilen.get(phase))
            else {
                continue;
            };
            let mut s = [0.0f32; 8];
            for h in 0..2 {
                for n in 0..8 {
                    s[n] += x[h * 8 + n] * c[h * 8 + n];
                }
            }
            let y = f * ((s[0] + s[4]) + (s[1] + s[5]) + (s[2] + s[6]) + (s[3] + s[7]));
            aus_l[i] += k.gl * y;
            aus_r[i] += k.gr * y;
        }
        if fertig {
            k.start = LEER;
        } else {
            lebt = true;
        }
    }
    lebt
}

/// Sägezahn mit kubischem B-Spline-BLEP über vier Frames.
#[inline(always)]
fn saege(p: f32, dt: f32) -> f32 {
    let rest = |a: f32| -> f32 {
        // Integral des kubischen B-Splines bei −a, a in 0…2.
        if a >= 2.0 {
            0.0
        } else if a >= 1.0 {
            let u = 2.0 - a;
            u * u * u * u * (1.0 / 24.0)
        } else {
            let x = -a;
            0.5 + (4.0 * x - 2.0 * x * x * x - 0.75 * x * x * x * x) * (1.0 / 6.0)
        }
    };
    let y = 2.0 * p - 1.0;
    let nach = p / dt;
    let vor = (1.0 - p) / dt;
    y + 2.0 * rest(nach) - 2.0 * rest(vor)
}

/// Ein Frame durch 20 Bandpässe zu je zwei Stufen, zwei Kanäle; Pegel laufen linear mit.
#[inline(always)]
fn baender(b: &mut Bandfilter, t: &Tafeln, stufe: &[f32; BAENDER], xl: f32, xr: f32) -> (f32, f32) {
    let mut v = [[0.0f32; BAENDER]; 2];
    for (kanal, x) in [xl, xr].into_iter().enumerate() {
        let (z, aus) = (&mut b.z, &mut v[kanal]);
        let o = kanal * 4;
        let mut ein = [x; BAENDER];
        for st in 0..2 {
            let (i1, i2) = (o + 2 * st, o + 2 * st + 1);
            for k in 0..BAENDER {
                let v1 = t.band_a[k] * (z[i1][k] + t.band_g[k] * (ein[k] - z[i2][k]));
                let v2 = z[i2][k] + t.band_g[k] * v1;
                z[i1][k] = 2.0 * v1 - z[i1][k];
                z[i2][k] = 2.0 * v2 - z[i2][k];
                ein[k] = BAND_K * v1;
            }
        }
        *aus = ein;
    }
    let (mut l, mut r) = ([0.0f32; 4], [0.0f32; 4]);
    for k in 0..BAENDER {
        b.pegel[k] += stufe[k];
        // Nachbarbänder mit wechselndem Vorzeichen, sonst löschen sie sich in der Mitte aus.
        let g = if k & 1 == 0 { b.pegel[k] } else { -b.pegel[k] };
        l[k & 3] += v[0][k] * g;
        r[k & 3] += v[1][k] * g;
    }
    (l.iter().sum(), r.iter().sum())
}
