//! Die DSP-Bausteine der Beatgeräte.
//!
//! Echtzeit-Zone: alles `Copy`, ohne Haufen, ohne Sperre. Koeffizienten
//! werden in `f64` gerechnet und als `f32` abgelegt; sie entstehen beim
//! Anschlag, nie je Frame.

use core::f64::consts::PI;

/// ln(1000): von 1 auf -60 dB.
const LN_TAUSEND: f64 = 6.907_755_278_982_137;

/// Unter diesem Betrag gilt ein Filter- oder Schwingzustand als Null (Denormals).
const DENORMAL: f32 = 1e-20;

/// Der Abklingfaktor je Frame für eine Zeit `t60` bis -60 dB: `r = exp(-ln 1000 /
/// (Fs · T))`.
pub fn abklingfaktor(abtastrate: f64, t60: f64) -> f64 {
    if t60 <= 0.0 || abtastrate <= 0.0 {
        return 0.0;
    }
    (-LN_TAUSEND / (abtastrate * t60)).exp()
}

/// Der Faktor von `toward` für eine Zeitkonstante `tau` in Sekunden: `−expm1(−1/(F
/// · τ))`; `τ = 0` heisst „sofort“. Gerechnet beim Anschlag oder bei einer
/// Änderung, nie je Frame.
pub fn toward_faktor(abtastrate: f64, tau: f64) -> f64 {
    if tau <= 0.0 || abtastrate <= 0.0 || !tau.is_finite() {
        return 1.0;
    }
    -(-1.0 / (abtastrate * tau)).exp_m1()
}

/// `toward(v, ziel, τ) = v + (ziel − v) · (−expm1(−1/(F · τ)))` mit dem
/// vorberechneten [`toward_faktor`].
#[inline]
pub fn toward(v: f64, ziel: f64, faktor: f64) -> f64 {
    v + (ziel - v) * faktor
}

/// Wo ein Abfall mit dem Faktor `r` je Frame steht, der in `n` Frames bei −90 dB endet: `10^(−90/20) · r^(−n)`, 1 beim
/// Anschlag. So lässt sich der Stand einer Hülle aus ihrer Lebenszeit lesen, ohne ihn mitzuführen und auch nach einer
/// neuen Abklingzeit im Ausklang; ein Halten vor dem Abfall ergibt 1.
pub fn huelle_aus_rest(n: u32, r: f32) -> f32 {
    /// `ln(10^(90/20))`.
    const BODEN: f64 = 4.5 * core::f64::consts::LN_10;
    if n == 0 || r.is_nan() || r <= 0.0 {
        return 0.0;
    }
    (-f64::from(n) * f64::from(r).ln() - BODEN).min(0.0).exp() as f32
}

/// Nach `1,5 · T` steht die Kurve bei -90 dB.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Lebenszeit {
    rest: u32,
    rampe: u32,
}

impl Lebenszeit {
    pub fn neu(abtastrate: f32, t60: f32) -> Self {
        if t60 <= 0.0 {
            return Self::default();
        }
        let frames = (1.5 * f64::from(t60) * f64::from(abtastrate)).round() as u32;
        Self::frames(abtastrate, frames)
    }

    /// Lebenszeit aus einer Frame-Zahl vor der Rampe.
    pub fn frames(abtastrate: f32, frames: u32) -> Self {
        let rampe = ((0.001 * abtastrate).round() as u32).max(1);
        Self {
            rest: frames.saturating_add(rampe),
            rampe,
        }
    }

    #[inline]
    pub fn lebt(&self) -> bool {
        self.rest > 0
    }

    /// Der Faktor dieses Frames: 1, in der letzten Millisekunde linear auf 0.
    #[inline]
    pub fn faktor(&self) -> f32 {
        if self.rest >= self.rampe {
            1.0
        } else {
            self.rest as f32 / self.rampe as f32
        }
    }

    #[inline]
    pub fn schritt(&mut self) {
        self.rest = self.rest.saturating_sub(1);
    }

    /// Der Stand eines Abfalls mit dem Faktor `r`, 1 beim Anschlag ([`huelle_aus_rest`]).
    pub fn huelle(&self, r: f32) -> f32 {
        huelle_aus_rest(self.rest.saturating_sub(self.rampe), r)
    }

    /// Eine neue Abklingzeit im Ausklang: Die Zeit bis zur Endrampe streckt sich um `faktor` (neue durch alte
    /// Abklingzeit), ausser den ersten `fest` Frames (Halten, Einsätze vor der Fahne). In der Endrampe und ohne
    /// endlichen, positiven Faktor geschieht nichts. Echtzeit-fest: eine Multiplikation, keine Schleife.
    pub fn dehne_hinter(&mut self, fest: u32, faktor: f32) {
        if !(faktor.is_finite() && faktor > 0.0) || self.rest <= self.rampe {
            return;
        }
        let vor = self.rest - self.rampe;
        let fest = fest.min(vor);
        let frei = (f64::from(vor - fest) * f64::from(faktor)).round();
        let frei = frei.clamp(1.0, f64::from(u32::MAX / 2)) as u32;
        self.rest = fest.saturating_add(frei).saturating_add(self.rampe);
    }
}

/// Abklingen `E(T)`: `e[0] = 1`, `e[n+1] = r · e[n]`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Abklingen {
    e: f32,
    r: f32,
    leben: Lebenszeit,
}

impl Abklingen {
    /// Startet bei `hoehe` (statt 1, damit Anteil und Anschlag gleich mitwirken).
    pub fn starte(abtastrate: f32, t60: f32, hoehe: f32) -> Self {
        if hoehe == 0.0 {
            return Self::default();
        }
        Self {
            e: hoehe,
            r: abklingfaktor(f64::from(abtastrate), f64::from(t60)) as f32,
            leben: Lebenszeit::neu(abtastrate, t60),
        }
    }

    #[inline]
    pub fn lebt(&self) -> bool {
        self.leben.lebt()
    }

    #[inline]
    pub fn naechstes(&mut self) -> f32 {
        if !self.leben.lebt() {
            return 0.0;
        }
        let aus = self.e * self.leben.faktor();
        self.e *= self.r;
        self.leben.schritt();
        aus
    }

    /// Der Stand des Abfalls, 1 beim Anschlag.
    pub fn huelle(&self) -> f32 {
        self.leben.huelle(self.r)
    }

    /// Eine neue Abklingzeit im Ausklang, gerechnet wie in [`Self::starte`]: Der Pegel läuft stetig weiter, nur
    /// seine Steigung ändert sich — kein Sprung, kein Knack. Echtzeit-fest: ein `exp`.
    pub fn neue_zeit(&mut self, abtastrate: f32, t60_alt: f32, t60_neu: f32) {
        if !self.lebt() || !(t60_alt > 0.0 && t60_neu > 0.0) {
            return;
        }
        self.r = abklingfaktor(f64::from(abtastrate), f64::from(t60_neu)) as f32;
        self.leben.dehne_hinter(0, t60_neu / t60_alt);
    }
}

/// Welcher Filter: Cookbook-Bandpass mit 0 dB in der Mitte, Tief- und Hochpass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filterart {
    Bandpass,
    Tiefpass,
    Hochpass,
}

/// Die normierten Koeffizienten `[b0, b1, b2, a1, a2]` in `f64`; `fc` auf 20 Hz bis
/// `0,45 · Fs`, `Q` auf 0,4 bis 12 begrenzt.
pub fn koeffizienten(art: Filterart, abtastrate: f64, fc: f64, q: f64) -> [f64; 5] {
    let fc = fc.clamp(20.0, 0.45 * abtastrate);
    let q = q.clamp(0.4, 12.0);
    let w = 2.0 * PI * fc / abtastrate;
    let (sin_w, cos_w) = w.sin_cos();
    let alpha = sin_w / (2.0 * q);
    let (b0, b1, b2) = match art {
        Filterart::Bandpass => (alpha, 0.0, -alpha),
        Filterart::Tiefpass => {
            let b = (1.0 - cos_w) / 2.0;
            (b, 2.0 * b, b)
        }
        Filterart::Hochpass => {
            let b = (1.0 + cos_w) / 2.0;
            (b, -2.0 * b, b)
        }
    };
    let a0 = 1.0 + alpha;
    [
        b0 / a0,
        b1 / a0,
        b2 / a0,
        -2.0 * cos_w / a0,
        (1.0 - alpha) / a0,
    ]
}

#[cfg(test)]
pub fn betrag(k: &[f64; 5], abtastrate: f64, f: f64) -> f64 {
    let w = 2.0 * PI * f / abtastrate;
    // z^-1 = e^{-jw}
    let (s1, c1) = (-w).sin_cos();
    let (s2, c2) = (-2.0 * w).sin_cos();
    let zaehler = (k[0] + k[1] * c1 + k[2] * c2, k[1] * s1 + k[2] * s2);
    let nenner = (1.0 + k[3] * c1 + k[4] * c2, k[3] * s1 + k[4] * s2);
    (zaehler.0.hypot(zaehler.1)) / (nenner.0.hypot(nenner.1))
}

/// Biquad in transponierter Form II. Ein Filter je Schlag: startet mit dem Schlag
/// neu, Zustände 0.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    pub fn neu(art: Filterart, abtastrate: f32, fc: f32, q: f32) -> Self {
        let k = koeffizienten(art, f64::from(abtastrate), f64::from(fc), f64::from(q));
        Self {
            b0: k[0] as f32,
            b1: k[1] as f32,
            b2: k[2] as f32,
            a1: k[3] as f32,
            a2: k[4] as f32,
            z1: 0.0,
            z2: 0.0,
        }
    }

    #[inline]
    pub fn naechstes(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }

    pub fn saeubere(&mut self) {
        if self.z1.abs() < DENORMAL {
            self.z1 = 0.0;
        }
        if self.z2.abs() < DENORMAL {
            self.z2 = 0.0;
        }
    }
}

/// Vor dem Sprung gilt `−sprungrest(−t)`.
#[inline]
pub fn sprungrest(t: f64) -> f64 {
    if t < 1.0 {
        let t2 = t * t;
        -0.5 + t * (2.0 / 3.0) - t2 * t * (1.0 / 3.0) + t2 * t2 * 0.125
    } else if t < 2.0 {
        let r = 2.0 - t;
        let r2 = r * r;
        -(r2 * r2) * (1.0 / 24.0)
    } else {
        0.0
    }
}

/// Der gebrochene Teil `x − ⌊x⌋`. Zwischen −1 und 2, und dort liegt jede weitergezählte Phase, reicht ein Vergleich; `floor`
/// wäre ohne SSE4.1 ein Ruf in die Bibliothek.
#[inline]
pub fn umlauf(x: f64) -> f64 {
    if x >= 0.0 {
        if x < 1.0 {
            x
        } else if x < 2.0 {
            x - 1.0
        } else {
            x - x.floor()
        }
    } else if x >= -1.0 {
        x + 1.0
    } else {
        x - x.floor()
    }
}

/// [`riss`] mit `a = 1` und `p0 = 0`, die gewöhnliche Säge: dieselben Schritte ohne die, die dort nichts ändern. Geteilt wird
/// nur in den vier Frames um den Sprung. Genau am Sprung (`u = 1`, gerundet aus einer Phase in einfacher Genauigkeit) gibt sie 0, die
/// Mitte; der allgemeine Riss gibt dort −1.
#[inline]
fn saege_fein(u: f64, d: f64) -> f64 {
    let mut y = 2.0 * u - 1.0;
    if u < 2.0 * d {
        y -= 2.0 * sprungrest(u / d);
    }
    let rest = 1.0 - u;
    if rest < 2.0 * d {
        y += 2.0 * sprungrest(rest / d);
    }
    y
}

/// Riss: eine Säge, die mit jedem Umlauf der Leitphase `u` bei `p0` neu beginnt und dazwischen `a` mal so schnell läuft;
/// ohne Gleichanteil, jeder Sprung über vier Frames bandbegrenzt. `a = 1` mit `p0 = 0` ist die gewöhnliche Säge `2u − 1`.
/// Ein Puls der Breite `w` ist `riss(…, 1 − w) − riss(…, 0)`.
#[inline]
pub fn riss(u: f64, d: f64, a: f64, p0: f64) -> f64 {
    if a == 1.0 && p0 == 0.0 {
        return saege_fein(u, d);
    }
    riss_allgemein(u, d, a, p0)
}

/// [`riss`] für jedes `a` und `p0`.
#[inline]
pub(super) fn riss_allgemein(u: f64, d: f64, a: f64, p0: f64) -> f64 {
    let ds = a * d;
    let lauf = p0 + a * u;
    let k = lauf.floor();
    let p = lauf - k;
    let n = (p0 + a).ceil() - 1.0;
    let e = p0 + a - n;
    let mut y = 2.0 * p - 1.0;
    if k >= 1.0 {
        y -= 2.0 * sprungrest(p / ds);
    }
    if k < n {
        y += 2.0 * sprungrest((1.0 - p) / ds);
    }
    let hoehe = 2.0 * (p0 - e);
    let seit = u / d;
    if seit < 2.0 {
        y += hoehe * sprungrest(seit);
        if n >= 1.0 {
            y -= 2.0 * sprungrest(seit + e / ds);
        }
    }
    let bis = (1.0 - u) / d;
    if bis < 2.0 {
        y -= hoehe * sprungrest(bis);
        y += 2.0 * sprungrest(bis + (1.0 - p0) / ds);
    }
    y - (e * e - e - p0 * p0 + p0) / a
}

/// Rauschen nach xorshift32: `w` in [-1, 1), Zustand nie 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rauschen {
    s: u32,
}

impl Default for Rauschen {
    fn default() -> Self {
        Self::neu(1)
    }
}

impl Rauschen {
    pub fn neu(saat: u32) -> Self {
        Self { s: saat.max(1) }
    }

    #[inline]
    pub fn naechstes(&mut self) -> f32 {
        let mut s = self.s;
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        self.s = s;
        (2.0 * (f64::from(s) / 4_294_967_296.0) - 1.0) as f32
    }
}

/// splitmix32 (Mischfunktion für Saaten), nie 0.
pub const fn splitmix32(x: u32) -> u32 {
    let mut z = x.wrapping_add(0x9E37_79B9);
    z = (z ^ (z >> 16)).wrapping_mul(0x85EB_CA6B);
    z = (z ^ (z >> 13)).wrapping_mul(0xC2B2_AE35);
    z ^= z >> 16;
    if z == 0 { 1 } else { z }
}

/// Führt geglättete Regler einen Frame weiter: `ist += (ziel − ist)·c`, unter 1e-6 Abstand rasten sie ein. Stehen alle am
/// Ziel, und das tun sie fast immer, bleibt es beim Vergleich.
#[inline]
pub(super) fn gleite<const N: usize>(ist: &mut [f32; N], ziel: &[f32; N], c: f32) {
    let mut offen = 0;
    for (i, z) in ist.iter().zip(ziel) {
        offen |= i.to_bits() ^ z.to_bits();
    }
    if offen == 0 {
        return;
    }
    for (i, z) in ist.iter_mut().zip(ziel) {
        *i += (z - *i) * c;
        if (z - *i).abs() < 1e-6 {
            *i = *z;
        }
    }
}

pub fn fnv1a(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0x811C_9DC5;
    for &b in bytes {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// Die Saat einer Gerätespur: `splitmix32(fnv1a(kennung) ^ rollenindex)`, nie 0.
/// Der Steuerpfad legt sie in `GeraeteEintrag::saat`; so ändert eine stumme Snare
/// keinen Tom, und ein Render ist reproduzierbar.
pub fn spursaat(geraet_kennung: &str, rollenindex: u8) -> u32 {
    splitmix32(fnv1a(geraet_kennung.as_bytes()) ^ u32::from(rollenindex))
}

/// `(v/127)^1,4` für v = 0 … 127, beim Bau gerechnet; der Test
/// `die_anschlagtabelle_ist_die_potenz` hält sie gegen `powf`.
const ANSCHLAG_POTENZ: [f32; 128] = [
    0.0,
    0.0011341613,
    0.0029930694,
    0.005280129,
    0.007898757,
    0.010795252,
    0.013934344,
    0.01729068,
    0.020844946,
    0.024581835,
    0.02848884,
    0.032555513,
    0.036772955,
    0.041133482,
    0.045630377,
    0.050257694,
    0.055010144,
    0.05988296,
    0.064871855,
    0.069972895,
    0.075182505,
    0.08049739,
    0.085914515,
    0.09143106,
    0.09704441,
    0.10275212,
    0.10855191,
    0.11444163,
    0.12041928,
    0.12648295,
    0.13263085,
    0.13886128,
    0.14517264,
    0.15156339,
    0.15803209,
    0.16457735,
    0.17119785,
    0.17789233,
    0.18465957,
    0.19149844,
    0.19840781,
    0.20538664,
    0.21243389,
    0.21954858,
    0.22672977,
    0.23397654,
    0.24128802,
    0.24866335,
    0.25610173,
    0.26360238,
    0.27116448,
    0.27878734,
    0.2864702,
    0.29421243,
    0.30201328,
    0.30987215,
    0.3177884,
    0.32576138,
    0.3337905,
    0.3418752,
    0.3500149,
    0.35820904,
    0.3664571,
    0.37475857,
    0.38311288,
    0.39151958,
    0.3999782,
    0.40848818,
    0.41704917,
    0.42566067,
    0.4343222,
    0.4430334,
    0.45179382,
    0.46060303,
    0.46946067,
    0.4783663,
    0.48731953,
    0.49632004,
    0.5053674,
    0.51446134,
    0.52360135,
    0.53278726,
    0.5420186,
    0.5512951,
    0.5606164,
    0.5699822,
    0.5793922,
    0.588846,
    0.59834343,
    0.6078841,
    0.61746776,
    0.62709415,
    0.6367629,
    0.64647377,
    0.6562265,
    0.6660209,
    0.67585653,
    0.68573326,
    0.6956508,
    0.7056089,
    0.71560735,
    0.72564584,
    0.7357242,
    0.7458421,
    0.75599945,
    0.7661959,
    0.77643126,
    0.7867053,
    0.7970179,
    0.80736864,
    0.81775755,
    0.82818425,
    0.8386486,
    0.84915036,
    0.8596894,
    0.8702655,
    0.88087845,
    0.891528,
    0.9022141,
    0.91293645,
    0.92369485,
    0.93448925,
    0.94531935,
    0.95618504,
    0.96708614,
    0.9780224,
    0.98899376,
    1.0,
];

/// Der Schlagpegel der Trommeln `g = (v/127)^1,4 · (0,78 + 0,22 · a)`; `a` ist
/// `drum.accentAmount` ab dem rohen Anschlag [`super::AKZENT_AB`], sonst 0.
#[inline]
pub fn anschlagkurve(velocity: u8, akzent: f32) -> f32 {
    let v = usize::from(velocity.min(127));
    let a = if velocity >= super::AKZENT_AB {
        akzent.clamp(0.0, 1.0)
    } else {
        0.0
    };
    ANSCHLAG_POTENZ[v] * (0.78 + 0.22 * a)
}

/// Ab hier gilt eine Frequenzfahrt als beendet: Ihre Restabweichung liegt
/// unter 1 mHz; der Phasenfehler danach ist kleiner als 1e-3 rad.
pub const FAHRT_ENDE_HZ: f32 = 0.001;

/// Ein sinusförmiger Modus `M(f0, Δf, τ, T)`: `sin(φ) · E(T)`, `φ` beginnt bei 0,
/// `f(t) = f0 + Δf · exp(-t/τ)`.
///
/// Gerechnet als Zeiger `p`, der je Frame mit `r · e^{jω(t)}` gedreht wird:
/// Während der Fahrt wird `ω` je Frame neu bestimmt (die Abweichung als
/// Multiplikation mit `exp(-1/(Fs·τ))`), danach dreht ein fester Schritt.
/// Die Abweichung zur wörtlichen Form misst der Test
/// `der_modus_folgt_der_woertlichen_form`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Modus {
    p_re: f32,
    p_im: f32,
    r: f32,
    f0: f32,
    abw: f32,
    q: f32,
    k: f32,
    rr_re: f32,
    rr_im: f32,
    leben: Lebenszeit,
}

impl Modus {
    /// Startet den Modus mit Ausschlag `hoehe`; `hoehe = 0` oder `t60 = 0`
    /// schaltet ihn aus.
    pub fn starte(abtastrate: f32, hoehe: f32, f0: f32, df: f32, tau: f32, t60: f32) -> Self {
        if hoehe == 0.0 || t60 <= 0.0 {
            return Self::default();
        }
        let fs = f64::from(abtastrate);
        let r = abklingfaktor(fs, f64::from(t60));
        let k = 2.0 * PI / fs;
        let (s, c) = (k * f64::from(f0)).sin_cos();
        let (abw, q) = if df != 0.0 && tau > 0.0 {
            (df, (-1.0 / (fs * f64::from(tau))).exp() as f32)
        } else {
            (0.0, 0.0)
        };
        Self {
            p_re: hoehe,
            p_im: 0.0,
            r: r as f32,
            f0,
            abw,
            q,
            k: k as f32,
            rr_re: (r * c) as f32,
            rr_im: (r * s) as f32,
            leben: Lebenszeit::neu(abtastrate, t60),
        }
    }

    #[inline]
    pub fn lebt(&self) -> bool {
        self.leben.lebt()
    }

    /// Die momentane Frequenz in Hz.
    pub fn frequenz(&self) -> f32 {
        self.f0 + self.abw
    }

    /// Der Stand des Abfalls, 1 beim Anschlag.
    pub fn huelle(&self) -> f32 {
        self.leben.huelle(self.r)
    }

    #[inline]
    pub fn naechstes(&mut self) -> f32 {
        if !self.leben.lebt() {
            return 0.0;
        }
        let aus = self.p_im * self.leben.faktor();
        let (re, im) = if self.abw != 0.0 {
            let (s, c) = (self.k * (self.f0 + self.abw)).sin_cos();
            self.abw *= self.q;
            if self.abw.abs() < FAHRT_ENDE_HZ {
                self.abw = 0.0;
            }
            (self.r * c, self.r * s)
        } else {
            (self.rr_re, self.rr_im)
        };
        let neu_re = self.p_re * re - self.p_im * im;
        self.p_im = self.p_re * im + self.p_im * re;
        self.p_re = neu_re;
        self.leben.schritt();
        aus
    }

    /// Eine neue Abklingzeit im Ausklang, gerechnet wie in [`Self::starte`]: Der Zeiger dreht mit derselben
    /// Frequenz weiter und schrumpft ab jetzt mit der neuen Rate; die Lebenszeit streckt sich im Verhältnis der
    /// Zeiten. Echtzeit-fest: ein `exp` und ein `sin_cos`.
    pub fn neue_zeit(&mut self, abtastrate: f32, t60_alt: f32, t60_neu: f32) {
        if !self.lebt() || !(t60_alt > 0.0 && t60_neu > 0.0) {
            return;
        }
        let fs = f64::from(abtastrate);
        let r = abklingfaktor(fs, f64::from(t60_neu));
        let (s, c) = (2.0 * PI / fs * f64::from(self.f0)).sin_cos();
        self.r = r as f32;
        self.rr_re = (r * c) as f32;
        self.rr_im = (r * s) as f32;
        self.leben.dehne_hinter(0, t60_neu / t60_alt);
    }

    pub fn saeubere(&mut self) {
        if self.p_re.abs() < DENORMAL && self.p_im.abs() < DENORMAL {
            self.p_re = 0.0;
            self.p_im = 0.0;
        }
    }
}

/// Der komplexe Resonator der Kick: ein Zustand `z`, den ein Stoss verschiebt und
/// jeder Frame mit `r · e^{jω}` dreht. Ein neuer Stoss addiert sich auf den
/// Restzustand.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Resonator {
    pub re: f32,
    pub im: f32,
}

impl Resonator {
    /// `z += g`, danach `z /= max(1, |z| / 2)`.
    #[inline]
    pub fn stoss(&mut self, g: f32) {
        self.re += g;
        let teiler = (self.betrag() / 2.0).max(1.0);
        self.re /= teiler;
        self.im /= teiler;
    }

    #[inline]
    pub fn betrag(&self) -> f32 {
        self.re.hypot(self.im)
    }

    #[inline]
    pub fn drehe(&mut self, rr_re: f32, rr_im: f32) {
        let neu_re = self.re * rr_re - self.im * rr_im;
        self.im = self.re * rr_im + self.im * rr_re;
        self.re = neu_re;
    }

    pub fn saeubere(&mut self) {
        if self.re.abs() < DENORMAL && self.im.abs() < DENORMAL {
            self.re = 0.0;
            self.im = 0.0;
        }
    }
}

// ---------------------------------------------------------------------------
// Alles darüber bleibt unverändert.
// ---------------------------------------------------------------------------

impl Biquad {
    /// Ein Filter, das nichts tut (`y = x`): der Platz eines Filters, das eine Bauart nicht hat.
    pub fn durchlass() -> Self {
        Self {
            b0: 1.0,
            ..Self::default()
        }
    }
}

/// `(sin w, cos w)` als Taylorreihe bis `w⁵` und `w⁶`. Für `|w| ≤ 0,1` (700 Hz bei 44,1 kHz; die Kick
/// erreicht höchstens 90 Hz · (1 + 3 + 1) = 450 Hz, also w ≈ 0,064) liegt der Fehler unter `2e-11`,
/// weit unter der Auflösung von `f32`. Die Kick dreht damit je Frame ihren Zeiger, solange ihre
/// Frequenz fährt, statt `sin_cos` zu rufen.
#[inline]
pub fn klein_sin_cos(w: f32) -> (f32, f32) {
    let w2 = w * w;
    let s = w * (1.0 - w2 * (1.0 / 6.0 - w2 * (1.0 / 120.0)));
    let c = 1.0 - w2 * (0.5 - w2 * (1.0 / 24.0 - w2 * (1.0 / 720.0)));
    (s, c)
}

/// Weiche Sättigung mit Steigung 1 im Nullpunkt: `x · (27 + x²) / (27 + 9 · x²)`, ab `|x| ≥ 3` genau
/// ±1 und dort mit Steigung 0 (stetig differenzierbar). Eine rationale Näherung des Tangens
/// hyperbolicus ohne Exponentialfunktion; sie weicht höchstens 2,5 % von ihm ab.
#[inline]
pub fn saettige(x: f32) -> f32 {
    if x >= 3.0 {
        1.0
    } else if x <= -3.0 {
        -1.0
    } else {
        let x2 = x * x;
        x * (27.0 + x2) / (27.0 + 9.0 * x2)
    }
}

/// Ein Filter erster Ordnung: `z += a · (x − z)`; der Tiefpass gibt `z`, der Hochpass `x − z`, mit
/// `a = 1 − exp(−2π · fc / Fs)`. Mit `a = 0` ([`Einpol::default`]) lässt der Hochpass alles durch.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Einpol {
    a: f32,
    z: f32,
}

impl Einpol {
    pub fn neu(abtastrate: f32, fc: f32) -> Self {
        let mut e = Self::default();
        e.stimme(abtastrate, fc);
        e
    }

    /// Eine neue Grenzfrequenz; der Zustand bleibt, damit ein gebundener Schlag nicht springt.
    pub fn stimme(&mut self, abtastrate: f32, fc: f32) {
        let fs = f64::from(abtastrate.max(1.0));
        // Die obere Grenze ist nie kleiner als die untere: `clamp` kann nicht in Panik geraten.
        let fc = f64::from(fc).clamp(1.0, (0.45 * fs).max(1.0));
        self.a = -(-2.0 * PI * fc / fs).exp_m1() as f32;
    }

    #[inline]
    pub fn koeffizient(&self) -> f32 {
        self.a
    }

    /// Setzt den Koeffizienten unmittelbar; der Zustand bleibt.
    #[inline]
    pub fn setze_koeffizient(&mut self, a: f32) {
        self.a = a;
    }

    #[inline]
    pub fn tiefpass(&mut self, x: f32) -> f32 {
        self.z += self.a * (x - self.z);
        self.z
    }

    #[inline]
    pub fn hochpass(&mut self, x: f32) -> f32 {
        self.z += self.a * (x - self.z);
        x - self.z
    }

    pub fn saeubere(&mut self) {
        if self.z.abs() < DENORMAL {
            self.z = 0.0;
        }
    }
}

/// Bis hierher ist die Kennlinie ein Polynom; darüber begrenzt sie auf ±1.
const KNIE: f64 = 1.5;
/// `1,5 − F(1,5)` für die Stammfunktion jenseits des Knies: `F(x) = |x| − 0,5625`.
const KNIE_REST: f64 = 0.5625;

/// Die Kennlinie eines Transistor-VCAs, der bei grossem Ausschlag begrenzt: `f(u) = u − (4/27) ·
/// u³` bis `|u| = 1,5`, darüber ±1, stetig differenzierbar.
///
/// Den Höhenverlust des Mittelns, `cos(π·f/Fs)`, gleicht [`Hoehenausgleich`] vor dem VCA aus.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Kennlinie {
    vorher: f32,
}

impl Kennlinie {
    #[inline]
    pub fn naechstes(&mut self, u: f32) -> f32 {
        let v = self.vorher;
        self.vorher = u;
        kennlinie_gemittelt(u, v)
    }

    pub fn saeubere(&mut self) {
        // Auch ein nicht endlicher Vorwert wird null: Sonst bliebe die Stimme bis zu ihrem Ende NaN.
        if self.vorher.abs() < DENORMAL || !self.vorher.is_finite() {
            self.vorher = 0.0;
        }
    }
}

/// `(F(u) − F(v)) / (u − v)` für die [`Kennlinie`]. Innerhalb des Knies geschlossen und ohne
/// Division, `(u + v)/2 − (u + v)(u² + v²)/27`; sonst über die Stammfunktion in `f64`, bei fast
/// gleichen Werten `f` am Mittelpunkt.
#[inline]
fn kennlinie_gemittelt(u: f32, v: f32) -> f32 {
    let (u, v) = (f64::from(u), f64::from(v));
    if u.abs() <= KNIE && v.abs() <= KNIE {
        let s = u + v;
        return (0.5 * s - s * (u * u + v * v) / 27.0) as f32;
    }
    let d = u - v;
    if d.abs() > 1e-9 {
        ((stamm(u) - stamm(v)) / d) as f32
    } else {
        kennlinie(0.5 * (u + v)) as f32
    }
}

/// `f(x)`.
#[inline]
fn kennlinie(x: f64) -> f64 {
    if x.abs() <= KNIE {
        x - 4.0 / 27.0 * x * x * x
    } else {
        x.signum()
    }
}

/// Stammfunktion `F` von `f`, stetig am Knie (`F(1,5) = 0,9375`).
#[inline]
fn stamm(x: f64) -> f64 {
    if x.abs() <= KNIE {
        0.5 * x * x - x * x * x * x / 27.0
    } else {
        x.abs() - KNIE_REST
    }
}

/// Pol `b` des [`Hoehenausgleich`]s, `H(z) = (1 + b)/(1 + b·z⁻¹)`; bei Nyquist hebt er um 19 dB.
const AUSGLEICH_POL: f32 = 0.8;

/// Gleicht vor einer [`Kennlinie`] aus, was ihr Mitteln dem linearen Anteil nimmt (`|H| = cos(π·f/Fs)`, −1,0
/// dB bei 7,1 kHz, −3,3 dB bei 12,5 kHz und 48 kHz): ein Regal erster Ordnung `y = (1 + b)·x − b·y₋₁`, 0 dB
/// bei Gleichspannung, fest in der normierten Frequenz und darum für jede Rate dasselbe `b`. Zusammen mit dem
/// Mitteln bleibt der lineare Weg bis 16 kHz innerhalb 0,25 dB und bis 18 kHz innerhalb 0,6 dB (44,1 kHz)
/// bzw. 0,3 dB (48 kHz). Er steht vor dem VCA, als Teil der linearen Filterkette davor: So bleibt der
/// VCA-Ausgang ein Mittelwert der Kennlinie (nie über 1), und hinter ihm hebt niemand die Obertöne und
/// Spiegelfrequenzen, die die Kennlinie erzeugt (hinter dem VCA mit `b = 0,6` läge die dritte Harmonische 5,5
/// dB über der ideal bandbegrenzten Kennlinie, die Spitze bei 1,29, bei 7,1 kHz und Ausschlag 1,8).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Hoehenausgleich {
    y: f32,
}

impl Hoehenausgleich {
    #[inline]
    pub fn naechstes(&mut self, x: f32) -> f32 {
        self.y = (1.0 + AUSGLEICH_POL) * x - AUSGLEICH_POL * self.y;
        self.y
    }

    pub fn saeubere(&mut self) {
        if self.y.abs() < DENORMAL || !self.y.is_finite() {
            self.y = 0.0;
        }
    }
}
