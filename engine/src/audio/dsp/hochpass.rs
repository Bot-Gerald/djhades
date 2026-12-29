//! Hochpass 12 oder 24 dB/Okt mit gleitender Grenze: auf dem Rückweg der Returns (Return-Hochpass)
//! und je Spur (Hats 300–500 Hz, Top-Bass 90 Hz/24 dB).
//!
//! Echtzeit-Zone. Kein Puffer, kein Haufen, `Copy`.
//!
//! Butterworth aus TPT-Zustandsvariablenfiltern: 12 dB = eine Stufe mit Q 1/√2; 24 dB = zwei Stufen
//! mit Q 0,5412 und 1,3066 (Butterworth 4. Ordnung, Pole bei ±22,5° und ±67,5°: Q = 1/(2 cos θ)).

use super::mixkern::{Glatt, Regler, TptKoeff, TptSvf};

const TAKT: u32 = 16;
const Q_12: f32 = core::f32::consts::FRAC_1_SQRT_2;
const Q_24A: f32 = 0.541_196_1;
const Q_24B: f32 = 1.306_563;
/// Auf diese Grenze fährt der Filter, bevor er umgangen wird.
const AUS_HZ: f32 = 8.0;

/// Die Reglertafel. `hp.hz` 0 = aus; `hp.slope` 12 oder 24 (dB/Okt, ab 18 gilt 24).
pub const HP_REGLER: [Regler; 2] = [
    Regler {
        kennung: "hp.hz",
        min: 0.0,
        max: 2_000.0,
        vorgabe: 0.0,
        einheit: "Hz",
    },
    Regler {
        kennung: "hp.slope",
        min: 12.0,
        max: 24.0,
        vorgabe: 12.0,
        einheit: "dB/Okt",
    },
];

/// Der Hochpass (stereo).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hochpass {
    fs: f32,
    /// log2 der Grenzfrequenz.
    log_hz: Glatt,
    an: bool,
    steil: bool,
    ka: TptKoeff,
    kb: TptKoeff,
    a: [TptSvf; 2],
    b: [TptSvf; 2],
    takt: u32,
}

impl Hochpass {
    /// Ruhestellung: aus (bitgleich), 12 dB/Okt.
    pub fn neu(abtastrate: f32) -> Self {
        let fs = abtastrate.max(8_000.0);
        Self {
            fs,
            log_hz: Glatt::neu(fs, 30.0, TAKT, AUS_HZ.log2()),
            an: false,
            steil: false,
            ka: TptKoeff::neu(fs, AUS_HZ, Q_12),
            kb: TptKoeff::neu(fs, AUS_HZ, Q_24B),
            a: [TptSvf::default(); 2],
            b: [TptSvf::default(); 2],
            takt: 0,
        }
    }

    fn rechne(&mut self) {
        let hz = self.log_hz.wert().exp2();
        if self.steil {
            self.ka = TptKoeff::neu(self.fs, hz, Q_24A);
            self.kb = TptKoeff::neu(self.fs, hz, Q_24B);
        } else {
            self.ka = TptKoeff::neu(self.fs, hz, Q_12);
        }
    }

    /// Stellt einen Regler der [`HP_REGLER`]-Tafel. `false`: unbekannte Kennung oder kein Wert.
    pub fn setze(&mut self, kennung: &str, wert: f32) -> bool {
        if !wert.is_finite() {
            return false;
        }
        match kennung {
            "hp.hz" => {
                if wert < 20.0 {
                    self.log_hz.setze(AUS_HZ.log2());
                } else {
                    self.log_hz.setze(wert.clamp(20.0, 2_000.0).log2());
                    if !self.an {
                        self.an = true;
                        self.rechne();
                    }
                }
            }
            "hp.slope" => {
                let steil = wert >= 18.0;
                if steil != self.steil {
                    self.steil = steil;
                    for f in &mut self.b {
                        f.leeren();
                    }
                    self.rechne();
                }
            }
            _ => return false,
        }
        true
    }

    /// Ein Frame.
    #[inline]
    pub fn schritt(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        if !self.an {
            return (links, rechts);
        }
        if self.takt == 0 && !self.log_hz.ruht() {
            self.log_hz.naechstes();
            self.rechne();
            // Gefragt wird das Ziel: Von oben kommend bleibt der Wert knapp darüber stehen (`Glatt`).
            if self.log_hz.ruht() && self.log_hz.ziel() <= AUS_HZ.log2() {
                self.an = false;
                self.leeren();
                return (links, rechts);
            }
        }
        self.takt += 1;
        if self.takt >= TAKT {
            self.takt = 0;
        }
        let mut aus = [links, rechts];
        for (c, x) in aus.iter_mut().enumerate() {
            let mut y = self.a[c].hochpass(&self.ka, *x);
            if self.steil {
                y = self.b[c].hochpass(&self.kb, y);
            }
            *x = y;
        }
        (aus[0], aus[1])
    }

    /// Einmal je Block.
    pub fn saeubere(&mut self) {
        for f in self.a.iter_mut().chain(self.b.iter_mut()) {
            f.saeubere();
        }
    }

    /// Umgangen (reicht bitgleich durch) und keine Rampe läuft, oder ohne Zustand und ohne Rampe.
    pub fn ruht(&self) -> bool {
        self.log_hz.ruht() && (!self.an || self.a.iter().chain(self.b.iter()).all(TptSvf::still))
    }

    /// Zustand null, Grenze am Ziel, ohne Allokation.
    pub fn leeren(&mut self) {
        for f in self.a.iter_mut().chain(self.b.iter_mut()) {
            f.leeren();
        }
        self.log_hz.einrasten();
        self.takt = 0;
    }
}
