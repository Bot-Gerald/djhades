//! Die Klangregelung des Verstärkers: das passive Netz aus drei Kondensatoren und vier Widerständen, exakt gerechnet.
//!
//! `H(s) = (b₁s + b₂s² + b₃s³)/(1 + a₁s + a₂s² + a₃s³)`, die Koeffizienten aus Bauteilen und Stellung der drei Regler.
//! Ein Netz ohne Spulen hat nur reelle Pole; darum steht es hier als drei Einpole nebeneinander: `H = g + Σ wᵢ · pᵢ/(s +
//! pᵢ)`. Das rechnet in `f32`, bleibt beim Drehen stabil und kostet je Pol eine Multiplikation und zwei Additionen.
//!
//! Gerechnet wird in `f64` im Kontrolltakt, nur solange ein Regler gleitet.

/// R1, R2, R3, R4 in Ohm, C1, C2, C3 in Farad: rund und scharf.
pub(super) const BAUTEILE: [[f64; 7]; 2] = [
    [250e3, 1e6, 25e3, 56e3, 250e-12, 20e-9, 20e-9],
    [220e3, 1e6, 22e3, 33e3, 470e-12, 22e-9, 22e-9],
];

/// Pole (als Kreisfrequenz), ihre Gewichte und der gerade Anteil.
#[derive(Debug, Clone, Copy)]
pub(super) struct Netz {
    pub(super) pol: [f64; 3],
    pub(super) gewicht: [f64; 3],
    pub(super) gerade: f64,
}

/// Höhen `t` und Mitten `m` geradlinig 0 bis 1, Bass `l` als Anteil seines Widerstands.
pub(super) fn netz(bauteile: &[f64; 7], t: f64, m: f64, l: f64) -> Netz {
    let [r1, r2, r3, r4, c1, c2, c3] = *bauteile;
    let (c12, c13, c23, c123) = (c1 * c2, c1 * c3, c2 * c3, c1 * c2 * c3);
    let r33 = r3 * r3;
    let b1 = t * c1 * r1 + m * c3 * r3 + l * (c1 * r2 + c2 * r2) + (c1 * r3 + c2 * r3);
    let b2 = t * (c12 * r1 * r4 + c13 * r1 * r4) - m * m * (c13 * r33 + c23 * r33)
        + m * (c13 * r1 * r3 + c13 * r33 + c23 * r33)
        + l * (c12 * r1 * r2 + c12 * r2 * r4 + c13 * r2 * r4)
        + l * m * (c13 * r2 * r3 + c23 * r2 * r3)
        + (c12 * r1 * r3 + c12 * r3 * r4 + c13 * r3 * r4);
    let b3 = c123
        * (l * m * (r1 * r2 * r3 + r2 * r3 * r4) - m * m * (r1 * r33 + r33 * r4)
            + m * (r1 * r33 + r33 * r4)
            + t * r1 * r3 * r4
            - t * m * r1 * r3 * r4
            + t * l * r1 * r2 * r4);
    let a1 =
        (c1 * r1 + c1 * r3 + c2 * r3 + c2 * r4 + c3 * r4) + m * c3 * r3 + l * (c1 * r2 + c2 * r2);
    let a2 = m * (c13 * r1 * r3 - c23 * r3 * r4 + c13 * r33 + c23 * r33)
        + l * m * (c13 * r2 * r3 + c23 * r2 * r3)
        - m * m * (c13 * r33 + c23 * r33)
        + l * (c12 * r2 * r4 + c12 * r1 * r2 + c13 * r2 * r4 + c23 * r2 * r4)
        + (c12 * r1 * r4
            + c13 * r1 * r4
            + c12 * r3 * r4
            + c12 * r1 * r3
            + c13 * r3 * r4
            + c23 * r3 * r4);
    let a3 = c123
        * (l * m * (r1 * r2 * r3 + r2 * r3 * r4) - m * m * (r1 * r33 + r33 * r4)
            + m * (r33 * r4 + r1 * r33 - r1 * r3 * r4)
            + l * r1 * r2 * r4
            + r1 * r3 * r4);
    // Die Pole −p: p³ − (a₂/a₃)p² + (a₁/a₃)p − 1/a₃ = 0, alle drei reell und positiv.
    let (a, b, c) = (-a2 / a3, a1 / a3, -1.0 / a3);
    let q = ((a * a - 3.0 * b) / 9.0).max(1.0e-30);
    let r = (2.0 * a * a * a - 9.0 * a * b + 27.0 * c) / 54.0;
    let winkel = (r / (q * q * q).sqrt()).clamp(-1.0, 1.0).acos();
    let pol = [0.0, 1.0, 2.0].map(|i| {
        let mut x = -2.0 * q.sqrt() * ((winkel + std::f64::consts::TAU * i) / 3.0).cos() - a / 3.0;
        // Zwei Schritte nach Newton: Der kleinste Pol ist die Differenz zweier grosser Zahlen.
        for _ in 0..2 {
            let wert = ((x + a) * x + b) * x + c;
            let steigung = (3.0 * x + 2.0 * a) * x + b;
            if steigung.abs() > 1.0e-30 {
                x -= wert / steigung;
            }
        }
        x.max(1.0)
    });
    let gewicht = [0usize, 1, 2].map(|i| {
        let (p, u, v) = (pol[i], pol[(i + 1) % 3], pol[(i + 2) % 3]);
        let nenner = a3 * (u - p) * (v - p) * p;
        if nenner.abs() > 1.0e-300 {
            (-b1 * p + b2 * p * p - b3 * p * p * p) / nenner
        } else {
            0.0
        }
    });
    Netz {
        pol,
        gewicht,
        gerade: b3 / a3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Netz {
        fn gang_db(&self, hz: f64) -> f64 {
            let w = std::f64::consts::TAU * hz;
            let (mut re, mut im) = (self.gerade, 0.0);
            for (p, g) in self.pol.iter().zip(self.gewicht) {
                let n = p * p + w * w;
                re += g * p * p / n;
                im -= g * p * w / n;
            }
            20.0 * re.hypot(im).log10()
        }
    }

    /// Alles auf Mitte: die bekannte Senke von rund zwölf Dezibel unter einem Kilohertz.
    #[test]
    fn alles_auf_mitte_macht_die_senke() {
        let n = netz(&BAUTEILE[0], 0.5, 0.5, 0.5);
        for (hz, soll) in [
            (100.0, -2.8),
            (400.0, -10.3),
            (800.0, -12.4),
            (4_000.0, -5.7),
        ] {
            assert!(
                (n.gang_db(hz) - soll).abs() < 0.1,
                "{hz}: {}",
                n.gang_db(hz)
            );
        }
        // Jeder Regler hebt seinen Bereich, und kein Netz schwingt: Alle Pole sind reell und endlich.
        let bei = |t, m, l, hz| netz(&BAUTEILE[0], t, m, l).gang_db(hz);
        assert!(bei(1.0, 0.5, 0.5, 8_000.0) > bei(0.0, 0.5, 0.5, 8_000.0) + 10.0);
        assert!(bei(0.5, 1.0, 0.5, 600.0) > bei(0.5, 0.0, 0.5, 600.0) + 6.0);
        assert!(bei(0.5, 0.5, 1.0, 60.0) > bei(0.5, 0.5, 0.004, 60.0) + 10.0);
        for b in &BAUTEILE {
            for t in [0.0, 0.5, 1.0] {
                for m in [0.0, 0.5, 1.0] {
                    for l in [0.004, 0.063, 1.0] {
                        let n = netz(b, t, m, l);
                        assert!(n.pol.iter().all(|p| (1.0..1.0e7).contains(p)), "{n:?}");
                        assert!(n.gewicht.iter().all(|g| g.is_finite()) && n.gerade.is_finite());
                        assert!(
                            n.gang_db(1_000.0) < 0.5,
                            "ein passives Netz verstärkt nicht"
                        );
                    }
                }
            }
        }
    }
}
