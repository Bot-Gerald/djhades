//! Vier gekoppelte Filterstufen mit impliziter Rückkopplung: die Leiter von Charon.
//!
//! Gerechnet in `f64`: Trapezverfahren mit dem gespeicherten Zustandsvektor `S`, `g
//! = tan(π·fc/F)/√2,5`, zwei Tridiagonallösungen mit geteilten Faktoren, `k =
//! 37,125·r`, `L = 0,5`, geschlossene Lösung der quadratischen Gleichung für `h(z)`
//! und `S = 2y − S`.
//!
//! Echtzeit-Zone: `Copy`, ohne Haufen; je Frame ein `tan`, eine Wurzel und feste
//! Schleifen über vier Stufen. Kein Pfad kann in Panik geraten. Zwei Kerne stehen
//! zur Wahl ([`LeiterKern`]).

/// `√2,5`: Die Frequenzskala bezieht sich auf den rechnerischen Schwingungseinsatz
/// bei `s = j·√2,5`.
const WURZEL_2_5: f64 = 1.581_138_830_084_189_8;
/// `k = 37,125 · r`; bei `k = 41,25` läge die Stabilitätsgrenze.
const K_JE_RESONANZ: f64 = 37.125;
/// Der Diodenkern schwingt bei `ω² = 2` ein: Frequenzskala `√2`.
const WURZEL_2: f64 = core::f64::consts::SQRT_2;
/// `k = 15,3 · r` im Diodenkern ohne Hochpass ([`Leiter::schritt_kern`]): `17 · 37,125/41,25`, die
/// Schwelle liegt wie beim Hades-Kern bei der Resonanz 1,111.
const K_JE_RESONANZ_OHNE_HP: f64 = 15.3;
/// Der Hochpass hält die Leiter auch bei r = 1 stabil.
const K_JE_RESONANZ_DIODE: f64 = 17.0;
/// Grenzfrequenz des Hochpasses im Rückweg.
const RUECKWEG_HOCHPASS_HZ: f64 = 150.0;
/// Grenze der Sättigung `h(z) = L·z/(L + |z|)`.
const L: f64 = 0.5;

/// Der Koeffizient `G = gₕ/(1 + gₕ)` eines Einpols erster Ordnung (TPT) bei `f_hz`, mit
/// `gₕ = tan(π·f/Fs)` als Reihe bis `x⁷`: Für Hochpässe unter 200 Hz ist `x` unter 0,08 (ab 8 kHz Rate),
/// der Restfehler unter 1e-9 relativ — ohne `tan` je Frame und auf jeder Plattform gleich.
#[inline]
pub fn einpol_koeffizient(f_hz: f64, fs: f64) -> f64 {
    let x = (core::f64::consts::PI * f_hz / fs.max(1.0)).min(0.5);
    let x2 = x * x;
    let gh = x * (1.0 + x2 * (1.0 / 3.0 + x2 * (2.0 / 15.0 + x2 * (17.0 / 315.0))));
    gh / (1.0 + gh)
}

/// Der Koeffizient des Hochpasses im Rückweg für [`Leiter::schritt_diode_mit`]. Er hängt nur an der Rate: einmal rechnen
/// und behalten.
pub fn rueckweg_koeffizient(fs: f64) -> f64 {
    einpol_koeffizient(RUECKWEG_HOCHPASS_HZ, fs)
}

/// Der Pegelausgleich des Diodenkerns: die Referenz hebt den Ausgang mit `g = ((k₀/17 − 1)·r + 1)·(1 + r)` an. `k₀`
/// ist der Rückkopplungsfaktor vor der Multiplikation mit der Resonanz, `k = k₀·r`; die Referenz rechnet ihn aus
/// der Grenzfrequenz (rund 17 bei tiefer), dieser Kern nimmt fest `k₀ = 17`, und dann ist `g = 1 + r`. Mit dem
/// Hochpass im Rückweg steht der Bass damit über der Resonanz statt 16 bis 22 dB darunter.
#[inline]
pub fn ausgleich_diode(r: f64) -> f64 {
    1.0 + r.clamp(0.0, 1.0)
}

/// Welche Kopplung die Leiter rechnet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LeiterKern {
    /// Der Hades-Kern: letzte Zeile `[·,·,−1,2]`, Eingang ×5, Schwingungseinsatz bei `k
    /// = 41,25`, `ω² = 2,5`.
    #[default]
    Hades,
    /// Der Kern der Diodenleiter (Stinchcombe = Zavalishin): letzte Zeile `[·,·,−2,2]`, Eingang ×1,
    /// Schwingungseinsatz bei `k = 17`, `ω² = 2`.
    Diode,
}

impl LeiterKern {
    /// Frequenzskala, `k` je Resonanz und Eingangsfaktor.
    #[inline]
    const fn konstanten(self) -> (f64, f64, f64) {
        match self {
            Self::Hades => (WURZEL_2_5, K_JE_RESONANZ, 5.0),
            Self::Diode => (WURZEL_2, K_JE_RESONANZ_OHNE_HP, 1.0),
        }
    }
}

/// Der Zustand einer Leiter: vier Speicher, der Speicher des Hochpasses im Rückweg (nur
/// [`Leiter::schritt_diode_mit`]; als `f32` im Platz neben dem Zähler, die Leiter bleibt 40 B) und ein
/// Zähler für ungültige Zustände.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Leiter {
    s: [f64; 4],
    hp: f32,
    ungueltig: u32,
}

impl Leiter {
    /// Eine Leiter in Ruhe.
    pub const fn neu() -> Self {
        Self {
            s: [0.0; 4],
            hp: 0.0,
            ungueltig: 0,
        }
    }

    /// Ein Schritt des Diodenkerns mit Hochpass im Rückweg: Eingang `x`, Resonanzreferenz `fc` in Hz, Resonanz `r` (0
    /// bis 1, `k = 17·r`) bei der Rate `fs`, `gross_g` aus [`rueckweg_koeffizient`]. Gibt `y₄` zurück; den
    /// Pegelausgleich [`ausgleich_diode`] rechnet der Aufrufer. Nicht endliche Eingaben oder ein ungültiger Zustand
    /// setzen den Zustand auf null und zählen.
    #[inline]
    pub fn schritt_diode_mit(
        &mut self,
        x: f64,
        fc: f64,
        r: f64,
        fs: f64,
        gross_g: f64,
        biss: f64,
    ) -> f64 {
        if !r.is_finite() {
            self.verwerfe();
            return 0.0;
        }
        let k = K_JE_RESONANZ_DIODE * r.clamp(0.0, 1.0);
        self.loese_hp(x, fc, k, fs, gross_g, biss).0
    }

    /// [`Self::schritt_diode_mit`] mit dem Koeffizienten der Rate (für die Prüfvektoren).
    #[cfg(test)]
    pub fn schritt_diode(&mut self, x: f64, fc: f64, r: f64, fs: f64, biss: f64) -> f64 {
        self.schritt_diode_mit(x, fc, r, fs, rueckweg_koeffizient(fs), biss)
    }

    /// Leert den Speicher des Hochpasses im Rückweg (ein Wechsel des Kerns beginnt ihn leer).
    #[inline]
    pub fn leere_rueckweg(&mut self) {
        self.hp = 0.0;
    }

    /// Ein Schritt bei der Rate `fs`: Eingang `x`, Resonanzreferenz `fc` in Hz,
    /// Resonanz `r` (0 bis 1). Gibt `y₄` zurück.
    ///
    /// Nicht endliche Eingaben oder ein ungültiger Zustand setzen `S = 0`, zählen und
    /// geben 0 zurück.
    #[inline]
    #[cfg(test)]
    pub fn schritt(&mut self, x: f64, fc: f64, r: f64, fs: f64) -> f64 {
        self.schritt_mit_rest(x, fc, r, fs, LeiterKern::Hades, 1.0)
            .0
    }

    /// Ein Schritt mit dem Kern `kern`: Eingang `x`, Resonanzreferenz `fc` in Hz, Resonanz `r` (0 bis 1) bei
    /// der Rate `fs`. Gibt `y₄` zurück; nicht endliche Eingaben oder ein ungültiger Zustand setzen `S = 0`,
    /// zählen und geben 0 zurück. `biss` ab 1.
    #[inline]
    pub fn schritt_kern(
        &mut self,
        x: f64,
        fc: f64,
        r: f64,
        fs: f64,
        kern: LeiterKern,
        biss: f64,
    ) -> f64 {
        self.schritt_mit_rest(x, fc, r, fs, kern, biss).0
    }

    /// Wie [`Self::schritt_kern`], dazu die Lösung `z` der skalaren Gleichung.
    #[inline]
    fn schritt_mit_rest(
        &mut self,
        x: f64,
        fc: f64,
        r: f64,
        fs: f64,
        kern: LeiterKern,
        biss: f64,
    ) -> (f64, f64) {
        if !r.is_finite() {
            self.verwerfe();
            return (0.0, 0.0);
        }
        let (_, k_je, _) = kern.konstanten();
        self.loese(x, fc, k_je * r.clamp(0.0, 1.0), fs, kern, biss)
    }

    #[inline]
    #[allow(
        clippy::needless_range_loop,
        reason = "die Stufen werden über ihren Index gekoppelt"
    )]
    fn loese(
        &mut self,
        x: f64,
        fc: f64,
        k: f64,
        fs: f64,
        kern: LeiterKern,
        biss: f64,
    ) -> (f64, f64) {
        if !(x.is_finite() && fc.is_finite() && k.is_finite() && fs.is_finite())
            || fc <= 0.0
            || fs <= 0.0
        {
            self.verwerfe();
            return (0.0, 0.0);
        }
        let (b, v) = self.linear(x, fc, fs, kern);

        // z + c·h(z) = b₄, positive Lösung ohne Iteration.
        let c = k * v[3];
        let (grenze, knie) = haerte(biss);
        let z = loese_z(c * biss, b[3], knie);
        let h = grenze * z / (knie + z.abs());

        let mut y = [0.0f64; 4];
        for i in 0..4 {
            y[i] = b[i] - k * v[i] * h;
            self.s[i] = 2.0 * y[i] - self.s[i];
        }
        if !self.s.iter().all(|s| s.is_finite()) {
            self.verwerfe();
            return (0.0, 0.0);
        }
        (y[3], z)
    }

    /// Wie [`Self::loese`] im Diodenkern, mit Hochpass erster Ordnung im Rückweg: Die
    /// Rückkopplung ist `(1 − G)·(u − s)` mit `u = k·h(y₄)` und dem Speicher `s`. Damit bleibt
    /// die Gleichung skalar: `c' = (1 − G)·k·v₄`, `bᵢ' = bᵢ + (1 − G)·s·vᵢ`, `z + c'·h(z) =
    /// b₄'`, `yᵢ = bᵢ' − (1 − G)·k·vᵢ·h`; danach `w = G·(u − s)`, `s ← s + 2w`.
    #[inline]
    #[allow(
        clippy::needless_range_loop,
        reason = "die Stufen werden über ihren Index gekoppelt"
    )]
    fn loese_hp(
        &mut self,
        x: f64,
        fc: f64,
        k: f64,
        fs: f64,
        gross_g: f64,
        biss: f64,
    ) -> (f64, f64) {
        if !(x.is_finite() && fc.is_finite() && k.is_finite() && fs.is_finite())
            || fc <= 0.0
            || fs <= 0.0
        {
            self.verwerfe();
            return (0.0, 0.0);
        }
        let (b, v) = self.linear(x, fc, fs, LeiterKern::Diode);
        let durch = 1.0 - gross_g;
        let s = f64::from(self.hp);
        let mut b2 = [0.0f64; 4];
        for i in 0..4 {
            b2[i] = b[i] + durch * s * v[i];
        }
        let kd = durch * k;
        let (grenze, knie) = haerte(biss);
        let z = loese_z(kd * v[3] * biss, b2[3], knie);
        let h = grenze * z / (knie + z.abs());

        let mut y = [0.0f64; 4];
        for i in 0..4 {
            y[i] = b2[i] - kd * v[i] * h;
            self.s[i] = 2.0 * y[i] - self.s[i];
        }
        let w = gross_g * (k * h - s);
        let neu = s + 2.0 * w;
        // Unter 1e-30 auf null (wie die Hüllkurven der Stimme): kein Auslaufen in subnormale Zahlen.
        self.hp = if neu.abs() < 1e-30 { 0.0 } else { neu as f32 };
        if !(self.s.iter().all(|s| s.is_finite()) && self.hp.is_finite()) {
            self.verwerfe();
            return (0.0, 0.0);
        }
        (y[3], z)
    }

    /// Die beiden Tridiagonallösungen eines Schritts: `b` antwortet auf Zustand und Eingang,
    /// `v` auf eine Einspeisung `g·e₁` (die Rückkopplung).
    #[inline]
    #[allow(
        clippy::needless_range_loop,
        reason = "die Stufen werden über ihren Index gekoppelt"
    )]
    fn linear(&self, x: f64, fc: f64, fs: f64, kern: LeiterKern) -> ([f64; 4], [f64; 4]) {
        let (wurzel, _, eingang) = kern.konstanten();
        let g = (core::f64::consts::PI * fc / fs).tan() / wurzel;

        // Vorwärtselimination für A = I + g·T (Hauptdiagonale 1 + 2g, Nebendiagonalen −g,
        // im Diodenkern die letzte Unterdiagonale −2g), beide rechten Seiten zugleich: w =
        // S + Eingang·g·x·e₁ und g·e₁.
        let haupt = 1.0 + 2.0 * g;
        let mut d = [0.0f64; 4];
        let mut ub = [0.0f64; 4];
        let mut uv = [0.0f64; 4];
        d[0] = haupt;
        ub[0] = self.s[0] + eingang * g * x;
        uv[0] = g;
        for i in 1..4 {
            let unten = if i == 3 && kern == LeiterKern::Diode {
                2.0 * g
            } else {
                g
            };
            let m = unten / d[i - 1];
            d[i] = haupt - m * g;
            ub[i] = self.s[i] + m * ub[i - 1];
            uv[i] = m * uv[i - 1];
        }
        // Rückwärts: q₄ = u₄/d₄, qᵢ = (uᵢ + g·qᵢ₊₁)/dᵢ.
        let mut b = [0.0f64; 4];
        let mut v = [0.0f64; 4];
        b[3] = ub[3] / d[3];
        v[3] = uv[3] / d[3];
        for i in (0..3).rev() {
            b[i] = (ub[i] + g * b[i + 1]) / d[i];
            v[i] = (uv[i] + g * v[i + 1]) / d[i];
        }
        (b, v)
    }

    /// Setzt den Zustand auf null und zählt den Fall.
    #[inline]
    fn verwerfe(&mut self) {
        self.s = [0.0; 4];
        self.hp = 0.0;
        self.ungueltig = self.ungueltig.saturating_add(1);
    }

    #[allow(dead_code, reason = "Diagnosezähler; gelesen nur von den Prüfvektoren")]
    pub fn ungueltig(&self) -> u32 {
        self.ungueltig
    }
}

/// Grenze und Knie der Sättigung im Rückweg bei der Härte `s`: `L·s^(−3/4)` und ein `s`-tel davon, damit die Steigung
/// bei null `s` ist. Bei `s = 1` beide `L`.
#[inline]
fn haerte(s: f64) -> (f64, f64) {
    if s > 1.0 {
        let w = s.sqrt();
        let grenze = L / (w * w.sqrt());
        (grenze, grenze / s)
    } else {
        (L, L)
    }
}

/// `z + c·h(z) = b₄`, positive Lösung ohne Iteration, mit `h(z) = knie·z/(knie + |z|)`; `knie` ist `L` oder kommt aus
/// [`haerte`] (dann trägt `c` den Faktor `s`).
#[inline]
fn loese_z(c: f64, b4: f64, knie: f64) -> f64 {
    let a = b4.abs();
    let gross_b = knie * (1.0 + c) - a;
    let wurzel = (gross_b * gross_b + 4.0 * knie * a).sqrt();
    let t = if gross_b >= 0.0 {
        let nenner = gross_b + wurzel;
        if nenner > 0.0 {
            2.0 * knie * a / nenner
        } else {
            0.0
        }
    } else {
        (wurzel - gross_b) / 2.0
    };
    t.copysign(b4)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f64 = 48_000.0;

    /// Einheitsimpuls, fc 1000 Hz, r 0,8.
    #[test]
    fn einheitsimpuls() {
        let soll = [
            0.000_010_782_713_035_399,
            0.000_079_828_138_420_731,
            0.000_289_692_661_537_942,
            0.000_709_716_249_075_588,
            0.001_361_040_978_166_977,
        ];
        let mut l = Leiter::neu();
        for (n, s) in soll.iter().enumerate() {
            let x = if n == 0 { 1.0 } else { 0.0 };
            let y = l.schritt(x, 1000.0, 0.8, FS);
            println!("y4[{n}] = {y:.18} (soll {s:.18})");
            assert!((y - s).abs() < 1e-11, "y4[{n}] = {y:e}, soll {s:e}");
        }
    }

    /// Kleinsignal 30 000 × 1e-6, r 1: `y₄/x` gegen 0,118694387.
    #[test]
    fn kleinsignal() {
        let mut l = Leiter::neu();
        let mut y = 0.0;
        for _ in 0..30_000 {
            y = l.schritt(1e-6, 1000.0, 1.0, FS);
        }
        let verhaeltnis = y / 1e-6;
        println!(
            "y4/x = {verhaeltnis:.10} (soll 0,118694387, linear 5/42,125 = {})",
            5.0 / 42.125
        );
        assert!((verhaeltnis - 0.118_694_387).abs() < 1e-8, "{verhaeltnis}");
    }

    /// Wechselstress 20 000 Schritte: Maximum von `|y₄|` rund 0,85126126, Lösungsrest
    /// `|z − y₄|` unter 1e-12.
    #[test]
    fn wechselstress() {
        let mut l = Leiter::neu();
        let (mut hoechst, mut rest) = (0.0f64, 0.0f64);
        for n in 0..20_000u32 {
            let x = if (n / 7) % 2 == 0 { 1.0 } else { -1.0 };
            let r = f64::from((n / 3) % 2);
            let fc = if n % 2 == 0 { 20.0 } else { 19_200.0 };
            let (y, z) = l.schritt_mit_rest(x, fc, r, FS, LeiterKern::Hades, 1.0);
            hoechst = hoechst.max(y.abs());
            rest = rest.max((z - y).abs());
        }
        println!("max |y4| = {hoechst:.10}, Rest |z - y4| = {rest:e}");
        assert!((hoechst - 0.851_261_26).abs() < 1e-7, "{hoechst}");
        assert!(rest < 1e-12, "Rest {rest:e}");
        assert_eq!(l.ungueltig(), 0);
    }

    /// Polynome in `q = z⁻¹`, Koeffizienten aufsteigend.
    fn mal(a: &[f64], b: &[f64]) -> Vec<f64> {
        let mut c = vec![0.0; a.len() + b.len() - 1];
        for (i, x) in a.iter().enumerate() {
            for (j, y) in b.iter().enumerate() {
                c[i + j] += x * y;
            }
        }
        c
    }

    /// Fehler unter 1e-6 über 4800 Schritte (f64, ein Impuls von 1e-9, damit die Sättigung
    /// schweigt). Kontrolle: Die Hades-Kopplung mit demselben `k` trifft die Referenz
    /// nicht.
    #[test]
    fn diodenkern_hat_die_erwartete_uebertragung() {
        let (fc, k, eps, n) = (1_000.0, 0.8 * K_JE_RESONANZ_OHNE_HP, 1e-9, 4_800usize);
        let g = (core::f64::consts::PI * fc / FS).tan() / WURZEL_2;
        let c = 1.0 / g;
        let e = [1.0 + c / 2.0, 1.0 - c / 2.0];
        let w = [1.0, 1.0];
        let e2 = mal(&e, &e);
        let e4 = mal(&e2, &e2);
        let w2 = mal(&w, &w);
        let w4 = mal(&w2, &w2);
        let e2w2 = mal(&e2, &w2);
        let nenner: Vec<f64> = (0..5)
            .map(|i| 8.0 * e4[i] - 8.0 * e2w2[i] + (1.0 + k) * w4[i])
            .collect();
        let mut referenz = vec![0.0f64; n];
        for t in 0..n {
            let mut v = w4.get(t).copied().unwrap_or(0.0);
            for (i, d) in nenner.iter().enumerate().skip(1) {
                if t >= i {
                    v -= d * referenz[t - i];
                }
            }
            referenz[t] = v / nenner[0];
        }
        let fehler = |kern: LeiterKern| {
            let mut l = Leiter::neu();
            (0..n)
                .map(|t| {
                    let x = if t == 0 { eps } else { 0.0 };
                    let y = l.loese(x, fc, k, FS, kern, 1.0).0 / eps;
                    (y - referenz[t]).abs()
                })
                .fold(0.0f64, f64::max)
        };
        let (dreinull, hades) = (fehler(LeiterKern::Diode), fehler(LeiterKern::Hades));
        let spitze = referenz.iter().fold(0.0f64, |m, y| m.max(y.abs()));
        println!(
            "Diodenkern Fehler {dreinull:.2e}, Hades-Kopplung {hades:.2e}, Spitze {spitze:.4}"
        );
        assert!(spitze > 1e-3, "die Referenz ist leer");
        assert!(dreinull < 1e-6, "Diodenkern: {dreinull:e}");
        assert!(hades > 1e-3, "Kontrolle: {hades:e}");
    }

    /// Schwingungseinsatz. Der Diodenkern klingt bei `0,99 · 17` ab und schwingt bei
    /// `1,01 · 17` an, bis die Sättigung ihn hält; der Hades-Kern ebenso um `41,25`.
    /// Kontrolle (k vertauscht): Der Hades-Kern klingt bei `1,01 · 17` ab.
    #[test]
    fn schwingungseinsatz_je_kern() {
        let spitzen = |kern: LeiterKern, k: f64| -> (f64, f64, u32) {
            let mut l = Leiter::neu();
            let mut aus = Vec::with_capacity(48_000);
            for t in 0..48_000 {
                let x = if t == 0 { 1e-3 } else { 0.0 };
                aus.push(l.loese(x, 1_000.0, k, FS, kern, 1.0).0);
            }
            let max = |s: &[f64]| s.iter().fold(0.0f64, |m, y| m.max(y.abs()));
            (max(&aus[..4_800]), max(&aus[43_200..]), l.ungueltig())
        };
        for (kern, krit) in [(LeiterKern::Diode, 17.0), (LeiterKern::Hades, 41.25)] {
            let (a0, a1, u) = spitzen(kern, 0.99 * krit);
            let (b0, b1, v) = spitzen(kern, 1.01 * krit);
            println!("{kern:?}: 0,99 von {a0:.2e} auf {a1:.2e}, 1,01 von {b0:.2e} auf {b1:.2e}");
            assert!(
                a1 < a0 * 1e-2,
                "{kern:?} 0,99: klingt nicht ab ({a0:e} auf {a1:e})"
            );
            assert!(
                b1 > b0 * 10.0,
                "{kern:?} 1,01: schwingt nicht an ({b0:e} auf {b1:e})"
            );
            assert!(
                b1.is_finite() && b1 < 10.0,
                "{kern:?} 1,01: unbegrenzt ({b1})"
            );
            assert_eq!((u, v), (0, 0), "{kern:?}: ungültige Zustände");
        }
        let (a0, a1, _) = spitzen(LeiterKern::Hades, 1.01 * 17.0);
        assert!(
            a1 < a0 * 1e-2,
            "Kontrolle: Hades schwingt bei 17,17 ({a0:e} auf {a1:e})"
        );
    }

    /// Ungültige Eingaben setzen den Zustand zurück und zählen; danach rechnet
    /// die Leiter wie neu.
    #[test]
    fn ungueltiges_setzt_zurueck_und_zaehlt() {
        let mut l = Leiter::neu();
        for _ in 0..100 {
            let _ = l.schritt(0.5, 800.0, 0.7, FS);
        }
        assert_eq!(l.schritt(f64::NAN, 800.0, 0.7, FS), 0.0);
        assert_eq!(l.ungueltig(), 1);
        let mut frisch = Leiter::neu();
        assert_eq!(
            l.schritt(1.0, 1000.0, 0.8, FS).to_bits(),
            frisch.schritt(1.0, 1000.0, 0.8, FS).to_bits()
        );
    }

    /// Impulsantwort einer rationalen Übertragung in `q = z⁻¹` (Koeffizienten aufsteigend).
    fn impulsantwort(zaehler: &[f64], nenner: &[f64], n: usize) -> Vec<f64> {
        let mut h = vec![0.0f64; n];
        for t in 0..n {
            let mut v = zaehler.get(t).copied().unwrap_or(0.0);
            for (i, d) in nenner.iter().enumerate().skip(1) {
                if t >= i {
                    v -= d * h[t - i];
                }
            }
            h[t] = v / nenner[0];
        }
        h
    }

    /// Die Antwort des Diodenkerns auf einen Impuls von 1e-9 (die Sättigung schweigt), normiert.
    fn impuls_diode(fc: f64, r: f64, n: usize) -> Vec<f64> {
        let eps = 1e-9;
        let mut l = Leiter::neu();
        (0..n)
            .map(|t| l.schritt_diode(if t == 0 { eps } else { 0.0 }, fc, r, FS, 1.0) / eps)
            .collect()
    }

    /// Die Impulsantwort des Diodenkerns ist die bilinear abgebildete Übertragung `H = 1/(D(s) +
    /// k·HP(s))` mit `D(s) = 8(1+s)⁴ − 8(1+s)² + 1` (Zavalishin). Fehler unter 1e-6 über 4800
    /// Schritte. Kontrolle: Die Referenz ohne Hochpass trifft den Diodenkern nicht.
    #[test]
    fn diodenkern_ist_die_uebertragung_mit_hochpass() {
        let (fc, r, n) = (1_000.0, 0.8, 4_800usize);
        let k = K_JE_RESONANZ_DIODE * r;
        let g = (core::f64::consts::PI * fc / FS).tan() / WURZEL_2;
        let c = 1.0 / g;
        let e = [1.0 + c / 2.0, 1.0 - c / 2.0];
        let w = [1.0, 1.0];
        let e2 = mal(&e, &e);
        let e4 = mal(&e2, &e2);
        let w2 = mal(&w, &w);
        let w4 = mal(&w2, &w2);
        let e2w2 = mal(&e2, &w2);
        let leiter: Vec<f64> = (0..5)
            .map(|i| 8.0 * e4[i] - 8.0 * e2w2[i] + w4[i])
            .collect();
        let gross_g = einpol_koeffizient(RUECKWEG_HOCHPASS_HZ, FS);
        let ch = (1.0 - gross_g) / gross_g;
        let (hp_zaehler, hp_nenner) = ([ch, -ch], [1.0 + ch, 1.0 - ch]);
        let zaehler = mal(&w4, &hp_nenner);
        let rueckweg = mal(&hp_zaehler, &w4);
        let nenner: Vec<f64> = mal(&leiter, &hp_nenner)
            .iter()
            .zip(&rueckweg)
            .map(|(a, b)| a + k * b)
            .collect();
        let referenz = impulsantwort(&zaehler, &nenner, n);
        let ohne: Vec<f64> = (0..5).map(|i| leiter[i] + k * w4[i]).collect();
        let ohne_hp = impulsantwort(&w4, &ohne, n);
        let antwort = impuls_diode(fc, r, n);
        let abstand = |a: &[f64], b: &[f64]| {
            a.iter()
                .zip(b)
                .map(|(x, y)| (x - y).abs())
                .fold(0.0f64, f64::max)
        };
        let (fehler, gegen) = (abstand(&antwort, &referenz), abstand(&antwort, &ohne_hp));
        let spitze = referenz.iter().fold(0.0f64, |m, y| m.max(y.abs()));
        println!("Fehler {fehler:.2e}, ohne Hochpass {gegen:.2e}, Spitze {spitze:.4}");
        assert!(spitze > 1e-3, "die Referenz ist leer");
        assert!(fehler < 1e-6, "Diodenkern: {fehler:e}");
        assert!(gegen > 1e-3, "Kontrolle: {gegen:e}");
    }

    /// Der Hochpass nimmt die Rückkopplung bei Gleichspannung heraus — die Gleichverstärkung des
    /// Diodenkerns ist bei jeder Resonanz 1 (Summe der Impulsantwort über 2 s). Kontrolle: Der Kern
    /// ohne Hochpass hat bei r = 1 die Gleichverstärkung `1/(1 + 15,3)`.
    #[test]
    fn diodenkern_behaelt_die_gleichverstaerkung() {
        for fc in [300.0, 1_500.0] {
            for r in [0.0, 0.5, 1.0] {
                let summe: f64 = impuls_diode(fc, r, 96_000).iter().sum();
                println!("fc {fc} r {r}: Gleichverstärkung {summe:.6}");
                assert!((summe - 1.0).abs() < 1e-4, "fc {fc} r {r}: {summe}");
            }
        }
        let mut l = Leiter::neu();
        let summe: f64 = (0..96_000)
            .map(|t| {
                let x = if t == 0 { 1e-9 } else { 0.0 };
                l.schritt_kern(x, 300.0, 1.0, FS, LeiterKern::Diode, 1.0) / 1e-9
            })
            .sum();
        assert!((summe - 1.0 / 16.3).abs() < 1e-4, "Kontrolle: {summe}");
    }

    /// Mit dem Hochpass schwingt der Diodenkern bei r = 1 (`k = 17`) nicht an: Ein Impuls 1e-3 klingt bei
    /// 200 bis 18 000 Hz binnen einer Sekunde um mehr als 40 dB ab, ohne ungültigen Zustand. 18 kHz ist
    /// die obere Grenze der Resonanzreferenz (`charon.rs`).
    #[test]
    fn diodenkern_schwingt_nicht_an() {
        for fc in [200.0, 300.0, 1_000.0, 3_000.0, 8_000.0, 12_000.0, 18_000.0] {
            let mut l = Leiter::neu();
            let y: Vec<f64> = (0..48_000)
                .map(|t| l.schritt_diode(if t == 0 { 1e-3 } else { 0.0 }, fc, 1.0, FS, 1.0))
                .collect();
            let max = |s: &[f64]| s.iter().fold(0.0f64, |m, v| m.max(v.abs()));
            let (anfang, ende) = (max(&y[..4_800]), max(&y[43_200..]));
            println!("fc {fc}: Spitze {anfang:.2e} auf {ende:.2e}");
            assert!(anfang > 1e-7, "fc {fc}: still");
            assert!(ende < anfang * 1e-2, "fc {fc}: {anfang:e} auf {ende:e}");
            assert_eq!(l.ungueltig(), 0, "fc {fc}");
        }
    }

    #[test]
    fn diodenkern_bleibt_unter_wechselstress_begrenzt() {
        let mut l = Leiter::neu();
        let mut hoechst = 0.0f64;
        for n in 0..20_000u32 {
            let x = if (n / 7) % 2 == 0 { 1.0 } else { -1.0 };
            let r = f64::from((n / 3) % 2);
            let fc = if n % 2 == 0 { 200.0 } else { 19_200.0 };
            let y = l.schritt_diode(x, fc, r, FS, 1.0);
            assert!(y.is_finite(), "Schritt {n}");
            hoechst = hoechst.max(y.abs());
            assert!(!l.hp.is_subnormal(), "Schritt {n}: Speicher subnormal");
        }
        println!("Diodenkern Wechselstress: max |y4| = {hoechst:.6}");
        assert!(hoechst < 4.0, "{hoechst}");
        assert_eq!(l.ungueltig(), 0);
        // Ausklingen: nach dem Stress 2 s Stille, der Speicher rastet auf null statt subnormal zu werden.
        for _ in 0..96_000 {
            let _ = l.schritt_diode(0.0, 200.0, 1.0, FS, 1.0);
            assert!(!l.hp.is_subnormal());
        }
        assert_eq!(l.hp, 0.0, "Speicher nach 2 s Stille");
    }
}
