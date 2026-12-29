//! Die gezeichnete Tonfahrt der Kick: fünf Punkte statt zweier fester Abfälle.
//!
//! Punkte. Der erste liegt auf dem Anschlag, so hoch, wie die Fahrt auch ohne Zeichnung beginnt; der fünfte liegt an
//! ihrem Ende auf dem Grundton. Die drei dazwischen sind frei: Ihre Höhe steht in Halbtönen über dem Grundton, ihre Zeit als
//! Anteil der Dauer. Darum streckt der Regler „Dauer“ die ganze Zeichnung, und was schon an ihm dreht (eine Fahrt, der Rat
//! im Mixer, das Tempo des Startstücks), wirkt weiter.

/// So viele Punkte trägt die Zeichnung, und so viele davon sind frei.
const PUNKTE: usize = 5;
const FREI: usize = PUNKTE - 2;
const ABSCHNITTE: usize = PUNKTE - 1;
/// Krümmung `κ` bei vollem Bogen: Nach einem Sechstel des Abschnitts sind 63 % des Wegs geschafft.
const KAPPA_MAX: f32 = 6.0;
/// Darunter ist ein Bogen eine Gerade.
const KAPPA_MIN: f32 = 1.0e-3;

/// Was die Regler nennen, schon begrenzt.
#[derive(Debug, Clone, Copy)]
pub struct Zeichnung {
    /// Höhe des ersten Punkts in Halbtönen über dem Grundton.
    pub start: f32,
    /// Dauer der ganzen Fahrt in Sekunden.
    pub dauer_s: f64,
    /// Zeit der freien Punkte als Anteil der Dauer. Ein Punkt vor seinem Vorgänger rückt auf ihn.
    pub zeit: [f32; FREI],
    pub hoehe: [f32; FREI],
    /// Bogen der vier Abschnitte, −1 bis 1: über null erst schnell, dann langsam.
    pub bogen: [f32; ABSCHNITTE],
}

/// Der laufende Stand der Fahrt.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Tonkurve {
    hoehe: [f32; PUNKTE],
    frames: [u32; ABSCHNITTE],
    kappa: [f32; ABSCHNITTE],
    seit: u32,
    // Der laufende Abschnitt: 1/Länge, 1/(e^(−κ) − 1), die Faktoren seiner zwei Punkte.
    je_frame: f32,
    norm: f32,
    von: f32,
    bis: f32,
    /// Abschnitte, die noch laufen; 0: Die Fahrt ist zu Ende, oder es gibt keine.
    offen: u8,
}

/// 2^(Halbtöne/12).
#[inline]
fn halbton(ht: f32) -> f32 {
    (ht * (1.0 / 12.0)).exp2()
}

impl Tonkurve {
    /// Eine Fahrt ab ihrem ersten Punkt.
    pub fn neu(fs: f64, z: &Zeichnung) -> Self {
        let mut k = Self {
            offen: ABSCHNITTE as u8,
            ..Self::default()
        };
        k.hoehe[0] = z.start;
        k.hoehe[1..=FREI].copy_from_slice(&z.hoehe);
        for (kappa, bogen) in k.kappa.iter_mut().zip(&z.bogen) {
            *kappa = KAPPA_MAX * bogen;
        }
        // Gerundet wird die Stelle jedes Punkts, nicht die Länge davor.
        let mut davor = 0u32;
        let mut anteil = 0.0f32;
        for (i, frames) in k.frames.iter_mut().enumerate() {
            anteil = z.zeit.get(i).map_or(1.0, |t| t.clamp(anteil, 1.0));
            let stelle = (f64::from(anteil) * z.dauer_s * fs).round() as u32;
            *frames = stelle.saturating_sub(davor);
            davor = davor.max(stelle);
        }
        k.betritt();
        k
    }

    #[inline]
    pub fn laeuft(&self) -> bool {
        self.offen > 0
    }

    /// Der Faktor auf den Grundton in diesem Frame.
    #[inline]
    pub fn faktor(&self, kurve: f32) -> f32 {
        let i = ABSCHNITTE.wrapping_sub(usize::from(self.offen));
        let (Some(&a), Some(&b), Some(&kappa)) =
            (self.hoehe.get(i), self.hoehe.get(i + 1), self.kappa.get(i))
        else {
            return 1.0;
        };
        let u = self.seit as f32 * self.je_frame;
        let p = if kappa.abs() < KAPPA_MIN {
            u
        } else {
            (-kappa * u).exp_m1() * self.norm
        };
        let hertz = self.von + (self.bis - self.von) * p;
        if kurve > 0.0 {
            hertz + kurve * (halbton(a + (b - a) * p) - hertz)
        } else {
            hertz
        }
    }

    /// Ein Frame weiter.
    #[inline]
    pub fn schritt(&mut self) {
        let i = ABSCHNITTE.wrapping_sub(usize::from(self.offen));
        let Some(&frames) = self.frames.get(i) else {
            return;
        };
        self.seit += 1;
        if self.seit >= frames {
            self.offen -= 1;
            self.betritt();
        }
    }

    /// Rechnet den Abschnitt, der jetzt beginnt; leere werden übergangen (zwei Punkte zur selben Zeit sind ein Sprung).
    fn betritt(&mut self) {
        self.seit = 0;
        while self.offen > 0 {
            let i = ABSCHNITTE.wrapping_sub(usize::from(self.offen));
            if let (Some(&a), Some(&b), Some(&frames), Some(&kappa)) = (
                self.hoehe.get(i),
                self.hoehe.get(i + 1),
                self.frames.get(i),
                self.kappa.get(i),
            ) && frames > 0
            {
                self.je_frame = 1.0 / frames as f32;
                self.norm = if kappa.abs() < KAPPA_MIN {
                    0.0
                } else {
                    1.0 / (-kappa).exp_m1()
                };
                self.von = halbton(a);
                self.bis = halbton(b);
                return;
            }
            self.offen -= 1;
        }
    }
}
