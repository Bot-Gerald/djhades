//! Allpassketten in vier Bahnen — das Halbband für zweifache Überabtastung und das Paar im Abstand einer
//! Viertelschwingung für den Frequenzschieber.
//!
//! Halbband: `G(z) = ½ · (A₀(z²) + z⁻¹ · A₁(z²))` mit zwei Ketten reeller Allpässe 1. Ordnung. Aus einem Frame werden
//! zwei: `u₀ = A₀(x)`, `u₁ = A₁(x)`; zurück geht es mit `y = ½ · (A₀(u₁) + A₁(u₀))`. Hin und zurück ist das genau ein
//! Allpass: Der Durchlass verliert nichts, nur die Phase der höchsten Töne dreht.

/// Die Koeffizienten eines Glieds: Bahn 0 und 1 durch A₀, Bahn 2 und 3 durch A₁.
type Glied = [f32; 4];

const fn glieder<const N: usize, const M: usize>(a: [f32; N]) -> [Glied; M] {
    let mut aus = [[0.0; 4]; M];
    let mut i = 0;
    while i < M {
        aus[i] = [a[2 * i], a[2 * i], a[2 * i + 1], a[2 * i + 1]];
        i += 1;
    }
    aus
}

/// Sechs Allpässe: Durchlass bis 20 kHz, Sperre ab 28 kHz bei doppelter Rate 96 kHz, −96 dB. Laufzeit bei tiefen
/// Tönen 2,7 Frames.
pub(super) const HALBBAND_FEIN: [Glied; 3] = glieder([
    0.044_181_91,
    0.164_188_86,
    0.330_744_16,
    0.515_086_95,
    0.702_052_85,
    0.894_889_65,
]);
/// Vier Allpässe: derselbe Übergang, −65 dB, 1,7 Frames.
pub(super) const HALBBAND_KURZ: [Glied; 2] =
    glieder([0.089_698_03, 0.310_919_4, 0.577_350_3, 0.850_669_8]);
/// Zwei Allpässe für die zweite Verdopplung (192 kHz): Dort liegt zwischen 20 und 76 kHz nichts, −70 dB ab 76 kHz.
pub(super) const HALBBAND_WEIT: [Glied; 1] = glieder([0.126_620_44, 0.565_795_7]);

/// Zwölf Allpässe für zwei Töne im Abstand einer Viertelschwingung (Hilbert-Paar, dieselbe Entwurfsrechnung): Das falsche
/// Seitenband liegt von 20 Hz bis kurz unter die halbe Rate 67 dB tiefer. Die Glieder laufen über zwei Frames; das Minus
/// kürzt sich in sechs Gliedern weg.
const VIERTELSCHWINGUNG: [Glied; 6] = glieder([
    -0.081_303_77,
    -0.278_148_3,
    -0.498_889_3,
    -0.681_052,
    -0.808_001_5,
    -0.888_277_6,
    -0.936_304_3,
    -0.964_179,
    -0.980_141_1,
    -0.989_317,
    -0.994_789_26,
    -0.998_443_5,
]);

/// Beide Seiten als Paar: derselbe Ton zweimal, der zweite eine Viertelschwingung hinter dem ersten.
#[derive(Debug, Clone, Copy)]
pub(super) struct Viertelpaar {
    /// Zwei Frames je Glied: zwei Ketten, die sich abwechseln.
    ketten: [Allpasskette<6>; 2],
    welche: usize,
    vorher: [f32; 2],
}

impl Viertelpaar {
    pub(super) const fn neu() -> Self {
        Self {
            ketten: [Allpasskette::neu(); 2],
            welche: 0,
            vorher: [0.0; 2],
        }
    }

    /// `[i, q]`, je links und rechts: `i·cos φ − q·sin φ` ist der nach oben verschobene Ton.
    #[inline(always)]
    pub(super) fn schritt(&mut self, x: [f32; 2]) -> [[f32; 2]; 2] {
        self.welche ^= 1;
        let u = self.ketten[self.welche & 1].schritt(&VIERTELSCHWINGUNG, [x[0], x[1], x[0], x[1]]);
        let q = std::mem::replace(&mut self.vorher, [u[2], u[3]]);
        [[u[0], u[1]], q]
    }

    /// Ausgeklungenes auf null; wahr, wenn danach alles null ist.
    pub(super) fn raeume(&mut self) -> bool {
        let [a, b] = &mut self.ketten;
        a.raeume() & b.raeume() & super::bewegung::raeume(std::slice::from_mut(&mut self.vorher))
    }
}

/// Der Zustand einer Kette aus `N` Gliedern.
#[derive(Debug, Clone, Copy)]
pub(super) struct Allpasskette<const N: usize> {
    ein: [f32; 4],
    z: [[f32; 4]; N],
}

impl<const N: usize> Allpasskette<N> {
    pub(super) const fn neu() -> Self {
        Self {
            ein: [0.0; 4],
            z: [[0.0; 4]; N],
        }
    }

    /// Ein Schritt aller Bahnen: je Glied `y[n] = a · (x[n] − y[n−1]) + x[n−1]`.
    #[inline(always)]
    #[allow(
        clippy::needless_range_loop,
        reason = "vier Bahnen über gleich lange Felder"
    )]
    pub(super) fn schritt(&mut self, a: &[Glied; N], mut x: [f32; 4]) -> [f32; 4] {
        let mut vorher = self.ein;
        self.ein = x;
        for (a, z) in a.iter().zip(&mut self.z) {
            let alt = *z;
            for i in 0..4 {
                x[i] = a[i] * (x[i] - alt[i]) + vorher[i];
            }
            *z = x;
            vorher = alt;
        }
        x
    }

    /// Ausgeklungenes auf null; wahr, wenn danach alles null ist.
    #[inline]
    pub(super) fn raeume(&mut self) -> bool {
        super::bewegung::raeume(std::slice::from_mut(&mut self.ein))
            & super::bewegung::raeume(&mut self.z)
    }

    /// Hinauf: aus einem Frame zwei Teilabtastwerte.
    #[inline(always)]
    pub(super) fn hinauf(&mut self, a: &[Glied; N], x: [f32; 2]) -> [[f32; 2]; 2] {
        let u = self.schritt(a, [x[0], x[1], x[0], x[1]]);
        [[u[0], u[1]], [u[2], u[3]]]
    }

    /// Hinunter: aus zwei Teilabtastwerten ein Frame.
    #[inline(always)]
    pub(super) fn hinunter(&mut self, a: &[Glied; N], w: [[f32; 2]; 2]) -> [f32; 2] {
        let v = self.schritt(a, [w[1][0], w[1][1], w[0][0], w[0][1]]);
        [0.5 * (v[0] + v[2]), 0.5 * (v[1] + v[3])]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Der Gang des Halbbands bei doppelter Rate 96 kHz, aus der Impulsantwort des Hinunterwegs.
    fn gang_db<const N: usize>(a: &[Glied; N], hz: f64) -> f64 {
        let mut re = 0.0f64;
        let mut im = 0.0f64;
        // Ein Einheitsimpuls einmal auf dem ersten und einmal auf dem zweiten Teilabtastwert.
        for teil in 0..2 {
            let mut k = Allpasskette::<N>::neu();
            for n in 0..2_048 {
                let mut w = [[0.0; 2]; 2];
                if n == 0 {
                    w[teil][0] = 1.0;
                }
                let y = f64::from(k.hinunter(a, w)[0]);
                let phase = std::f64::consts::TAU * hz / 96_000.0 * (2 * n + 1 - teil) as f64;
                re += y * phase.cos();
                im -= y * phase.sin();
            }
        }
        20.0 * (re.hypot(im) + 1.0e-12).log10()
    }

    #[test]
    fn halbband_haelt_den_durchlass_und_sperrt() {
        for hz in [20.0, 1_000.0, 10_000.0, 16_000.0, 20_000.0] {
            assert!(gang_db(&HALBBAND_FEIN, hz).abs() < 0.001, "{hz}");
            assert!(gang_db(&HALBBAND_KURZ, hz).abs() < 0.001, "{hz}");
        }
        let schlimmster = |f: &dyn Fn(f64) -> f64| {
            (0..400)
                .map(|i| f(28_000.0 + 50.0 * f64::from(i)))
                .fold(f64::MIN, f64::max)
        };
        let fein = schlimmster(&|hz| gang_db(&HALBBAND_FEIN, hz));
        let kurz = schlimmster(&|hz| gang_db(&HALBBAND_KURZ, hz));
        assert!(fein < -94.0, "{fein}");
        assert!(kurz < -63.0, "{kurz}");
        // Die zweite Verdopplung hat viermal so viel Platz; `gang_db` rechnet in Bruchteilen der doppelten Rate.
        let weit = (0..200)
            .map(|i| gang_db(&HALBBAND_WEIT, 38_000.0 + 50.0 * f64::from(i)))
            .fold(f64::MIN, f64::max);
        assert!(
            weit < -69.0 && gang_db(&HALBBAND_WEIT, 10_000.0).abs() < 0.001,
            "{weit}"
        );
        // Kontrolle: Im Übergang sperrt es noch nicht.
        assert!(gang_db(&HALBBAND_FEIN, 23_000.0) > -4.0);
    }

    /// Hin und zurück ist ein Allpass: Die Energie bleibt.
    #[test]
    fn hin_und_zurueck_verliert_nichts() {
        let (mut auf, mut ab) = (Allpasskette::<3>::neu(), Allpasskette::<3>::neu());
        let mut energie = 0.0f64;
        for n in 0..4_096 {
            let x = if n == 0 { 1.0 } else { 0.0 };
            let u = auf.hinauf(&HALBBAND_FEIN, [x, 0.0]);
            let y = ab.hinunter(&HALBBAND_FEIN, u);
            energie += f64::from(y[0]).powi(2);
            assert_eq!(y[1], 0.0);
        }
        assert!((energie - 1.0).abs() < 1.0e-5, "{energie}");
        assert!(auf.raeume() && ab.raeume(), "ausgeklungen");
    }
}
