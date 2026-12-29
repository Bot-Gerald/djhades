//! Echtzeit-Zone: `Copy`, ohne Haufen; `anschlag` rechnet Koeffizienten
//! (ein paar `exp`, `sin_cos`, `tan`-freie Cookbook-Formeln), `naechstes` nur
//! Multiplikationen, eine Wurzel und eine Taylorreihe statt `sin_cos`, solange
//! die Kick ihre Frequenz fährt, und ein `sin_cos` je fahrendem Modus.

use super::Innen;
use super::bausteine::{
    Abklingen, Biquad, Einpol, FAHRT_ENDE_HZ, Filterart, Lebenszeit, Modus, Rauschen, Resonator,
    abklingfaktor, anschlagkurve, klein_sin_cos, saettige,
};

/// Werte in der Reihenfolge der Tafel, schon begrenzt.
pub type Werte = [f32; super::GERAET_PARAM_MAX];

/// 2^(Halbtöne/12).
#[inline]
fn stimmfaktor(halbtoene: f32) -> f32 {
    (halbtoene / 12.0).exp2()
}

/// Länge des Triggerpulses in Sekunden.
const KICK_PULS_S: f32 = 0.001;
/// Ende der Anschlagphase: Die Anhebung kehrt bis hierher zurück, hier füllt der Schub
/// auf.
const KICK_ANSCHLAG_S: f32 = 0.006;
/// Die zweite Flanke des Triggerpulses.
const KICK_FLANKE: f32 = 0.3;
const KICK_SCHWELLE: f32 = 0.05;
/// Der kleinste Schlagpegel: 4 V von 14 V Triggerspannung. Darunter wächst die Schwelle mit
/// dem Anschlag; sonst überwöge sie die Anregung, und jeder Schlag unter Anschlag 18 bliebe bei rund −26
/// dB stehen, statt leiser zu werden.
const KICK_SCHWELLE_AB: f32 = 4.0 / 14.0;
/// Der Puls im Ausgang läuft durch diesen Hochpass erster Ordnung.
const KICK_KLICK_HP_HZ: f32 = 300.0;
/// Höhe des Pulses im Ausgang je Klick und Schlagpegel.
const KICK_KLICK: f32 = 1.0;

/// Die Kick: ein Brücken-T als ausschwingender Zeiger.
///
/// Indizes: 0 Akzent, 1 Ton (Hz), 2 Abklingen, 3 Klick, 4 Schub, 5 Farbe (Hz), 6 Druck, 7 Tiefe (HT),
/// 8 Seufzer (HT).
///
/// - Anregung in zwei Flanken: `+g` beim Schlag, `−(0,3 · g + 0,05)` nach 1 ms.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Kick {
    z: Resonator,
    r: f32,
    f0: f32,
    k: f32,
    rr_re: f32,
    rr_im: f32,
    /// `F − 1` der Anschlagfahrt.
    anhebung: f32,
    /// `β` des Seufzers.
    seufzer: f32,
    /// `1 / |z₀|`: Bezug des Seufzers.
    bezug: f32,
    /// Die zweite Flanke, die nach 1 ms vom Zeiger abgeht.
    fall: f32,
    /// `Schub · g`, in Zeigerrichtung am Ende der Anschlagphase.
    schub: f32,
    /// Höhe des Pulses im Ausgang.
    klick: f32,
    /// `d` der Sättigung und sein Kehrwert; `d = 1` heisst: keine Sättigung.
    treiber: f32,
    treiber_kehr: f32,
    alter: u32,
    puls: u32,
    ende: u32,
    /// Fährt nichts mehr: fester Schritt.
    fest: bool,
    klick_hp: Einpol,
    farbe: Einpol,
    leben: Lebenszeit,
    /// Abklingen und Farbe (Hz), wie sie gerade gelten: Daran misst [`Self::setze_werte`] eine Änderung im
    /// Ausklang. Gleiche Werte ändern kein Bit.
    t60: f32,
    farbe_hz: f32,
    /// Ziel des Farbkoeffizienten nach einer Änderung im Ausklang und der Gleitfaktor dorthin (5 ms): Ein Sprung des
    /// Koeffizienten knickte die Steigung des Tiefpasses.
    farbe_ziel: f32,
    farbe_gleiten: f32,
}

/// So schnell gleitet die Farbe der Kick nach einer Änderung im Ausklang (wie die 5-ms-Glättung der Synthgeräte).
const FARBE_GLEITEN_S: f64 = 0.005;

impl Kick {
    /// Ein Schlag. Auf einen klingenden Zustand addiert sich der neue Stoss;
    /// Anschlagphase, Flanke und Schub beginnen neu, die Farbe behält ihren Zustand
    /// (ein gebundener Schlag springt nicht).
    pub fn anschlag(&mut self, fs: f32, werte: &Werte, g: f32, _saat: u32) {
        let t60 = werte[2];
        let fsd = f64::from(fs);
        let r = abklingfaktor(fsd, f64::from(t60));
        self.r = r as f32;
        self.f0 = werte[1];
        self.k = (2.0 * core::f64::consts::PI / fsd) as f32;
        let (s, c) = (2.0 * core::f64::consts::PI / fsd * f64::from(self.f0)).sin_cos();
        self.rr_re = (r * c) as f32;
        self.rr_im = (r * s) as f32;
        self.anhebung = stimmfaktor(werte[7]) - 1.0;
        self.seufzer = stimmfaktor(werte[8]) - 1.0;
        self.fall = KICK_FLANKE * g + KICK_SCHWELLE * (g / KICK_SCHWELLE_AB).min(1.0);
        self.schub = werte[4] * g;
        self.klick = KICK_KLICK * werte[3] * g;
        self.treiber = 1.0 + 2.0 * werte[6];
        self.treiber_kehr = 1.0 / self.treiber;
        self.alter = 0;
        self.puls = ((KICK_PULS_S * fs).round() as u32).max(1);
        self.ende = ((KICK_ANSCHLAG_S * fs).round() as u32).max(self.puls + 1);
        self.fest = false;
        self.z.stoss(g);
        let b = self.z.betrag();
        self.bezug = if b > 0.0 { 1.0 / b } else { 0.0 };
        self.klick_hp = Einpol::neu(fs, KICK_KLICK_HP_HZ);
        self.farbe.stimme(fs, werte[5]);
        self.leben = Lebenszeit::neu(fs, t60);
        self.t60 = t60;
        self.farbe_hz = werte[5];
        self.farbe_ziel = self.farbe.koeffizient();
    }

    /// Live-Werte im Ausklang: Abklingen und Farbe wirken auf den klingenden Schlag, gerechnet wie beim Anschlag.
    /// Der Zeiger läuft stetig weiter (nur seine Rate ändert sich), der Tiefpass behält seinen Zustand: kein
    /// Sprung. Ton, Klick, Schub, Druck, Tiefe und Tonfall bleiben am Anschlag.
    pub fn setze_werte(&mut self, fs: f32, werte: &Werte) {
        if !self.leben.lebt() {
            return;
        }
        let t60 = werte[2];
        if t60 != self.t60 && t60 > 0.0 && self.t60 > 0.0 {
            let fsd = f64::from(fs);
            let r = abklingfaktor(fsd, f64::from(t60));
            self.r = r as f32;
            let (s, c) = (2.0 * core::f64::consts::PI / fsd * f64::from(self.f0)).sin_cos();
            self.rr_re = (r * c) as f32;
            self.rr_im = (r * s) as f32;
            self.leben.dehne_hinter(0, t60 / self.t60);
            self.t60 = t60;
        }
        if werte[5] != self.farbe_hz {
            // Der neue Koeffizient wird das Ziel; `naechstes` gleitet in 5 ms dorthin (kein Knick).
            self.farbe_ziel = Einpol::neu(fs, werte[5]).koeffizient();
            self.farbe_gleiten =
                -(-1.0 / (f64::from(fs.max(1.0)) * FARBE_GLEITEN_S)).exp_m1() as f32;
            self.farbe_hz = werte[5];
        }
    }

    /// Der Verlauf der Anschlagfahrt.
    #[inline]
    fn anschlagverlauf(&self) -> f32 {
        if self.alter < self.puls {
            1.0
        } else if self.alter < self.ende {
            let x = (self.alter - self.puls) as f32 / (self.ende - self.puls) as f32;
            1.0 - x * x * (3.0 - 2.0 * x)
        } else {
            0.0
        }
    }

    /// Die relative Anhebung durch den Seufzer.
    #[inline]
    fn seufzer_jetzt(&self) -> f32 {
        self.seufzer * (self.z.betrag() * self.bezug).min(1.0)
    }

    /// Die momentane Frequenz des Resonators in Hz (Prüfvektoren).
    #[inline]
    pub fn frequenz(&self) -> f32 {
        if self.fest {
            return self.f0;
        }
        self.f0 * (1.0 + self.anhebung * self.anschlagverlauf() + self.seufzer_jetzt())
    }

    /// Innenwerte: der Ausschlag des Schwingers gegen den am Ende des Stosses und seine Frequenz.
    pub fn innen(&self) -> Innen {
        Innen {
            huelle: self.z.betrag() * self.bezug,
            ton_hz: self.frequenz(),
            ..Innen::NICHTS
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
        if self.alter == self.puls {
            // Die fallende Flanke des Triggerpulses.
            self.z.re -= self.fall;
        }
        if self.alter == self.ende {
            let b = self.z.betrag();
            if self.schub != 0.0 && b > 0.0 {
                let s = 1.0 + self.schub / b;
                let teiler = (b * s / 2.0).max(1.0);
                self.z.re *= s / teiler;
                self.z.im *= s / teiler;
            }
            let b = self.z.betrag();
            self.bezug = if b > 0.0 { 1.0 / b } else { 0.0 };
        }
        let mut aus = self.z.im;
        if self.treiber > 1.0 {
            aus = saettige(self.treiber * aus) * self.treiber_kehr;
        }
        let puls = if self.alter < self.puls {
            self.klick
        } else {
            0.0
        };
        aus += self.klick_hp.hochpass(puls);
        // Die Farbe gleitet nach einer Änderung im Ausklang; ohne Änderung ein Vergleich.
        let a = self.farbe.koeffizient();
        if a != self.farbe_ziel {
            let neu = a + (self.farbe_ziel - a) * self.farbe_gleiten;
            let fertig = neu == a || (self.farbe_ziel - neu).abs() <= 1e-4 * self.farbe_ziel.abs();
            self.farbe
                .setze_koeffizient(if fertig { self.farbe_ziel } else { neu });
        }
        aus = self.farbe.tiefpass(aus) * self.leben.faktor();
        if self.fest {
            self.z.drehe(self.rr_re, self.rr_im);
        } else {
            let seufzer = self.seufzer_jetzt();
            if self.alter >= self.ende && seufzer * self.f0 < FAHRT_ENDE_HZ {
                self.fest = true;
            }
            let d = self.anhebung * self.anschlagverlauf() + seufzer;
            let (s, c) = klein_sin_cos(self.k * self.f0 * (1.0 + d));
            self.z.drehe(self.r * c, self.r * s);
        }
        self.alter = self.alter.saturating_add(1);
        self.leben.schritt();
        aus
    }

    pub fn saeubere(&mut self) {
        self.z.saeubere();
        self.klick_hp.saeubere();
        self.farbe.saeubere();
    }
}

/// Anteil des Teppichs, der beide Moden der Snare mit anstösst.
const SNARE_TEPPICH_STOSS: f32 = 0.1;
/// Pegel des Rauschzweigs der Snare.
const SNARE_RAUSCHEN: f32 = 1.4;
/// Bis hierher ist der Ton-Hochpass aus (Vorgabe der Tafel: 20 Hz).
const SNARE_HP_AUS: f32 = 20.5;

/// Welche Trommel ein [`Fell`] ist: Davon hängt ab, welche Regler ihre Abklingzeiten tragen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum FellArt {
    #[default]
    Keine,
    Snare,
    Tom,
    Rim,
}

/// Die Abklingzeiten der beiden Modi und des Rauschzweigs je Einheit des Reglers, der sie trägt (Snare: Kessel für
/// die Modi, Nachlauf für das Rauschen; Tom und Rim: Abklingen für alle drei). Dieselben Zahlen wie in den
/// Konstruktoren.
const SNARE_ZEITEN: [f32; 3] = [0.210, 0.125, 0.150];
const TOM_ZEITEN: [f32; 3] = [0.430, 0.160, 0.065];
const RIM_ZEITEN: [f32; 3] = [0.068, 0.031, 0.013];

/// Zwei Modi und ein gefilterter Rauschzweig: Snare, Tom und Rim.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Fell {
    a: Modus,
    b: Modus,
    filter1: Biquad,
    huelle1: Abklingen,
    /// Snare: der Hochpass des Tonzweigs, wenn `ton_hp`.
    ton_filter: Biquad,
    rauschen: Rauschen,
    ton_hp: bool,
    /// Für Live-Werte im Ausklang: welche Trommel und die Reglerwerte, die gerade die Abklingzeiten der Modi und
    /// des Rauschens tragen.
    art: FellArt,
    zeit_ton: f32,
    zeit_rausch: f32,
}

impl Fell {
    /// Snare: Indizes 0 Akzent, 1 Stimmung (HT), 2 Fell, 3 Teppich, 4 Nachlauf, 5 Kessel
    /// (Abklingen des Tons), 6 Ton (Pegel des Tons), 7 Ton-Hochpass (Hz; 20 Hz ist aus).
    ///
    /// Ein Rauschzweig durch einen Hochpass zweiter Ordnung bei 1,8 kHz mit `T60 = 150 ms · Nachlauf`
    /// statt Tief- und Hochpass, der Teppich stösst beide Moden ein wenig mit an, und Kessel, Ton und
    /// Ton-Hochpass formen den Tonzweig. Teppich 0 schaltet das Rauschen aus: Dann ändert die Saat
    /// nichts.
    pub fn snare(fs: f32, werte: &Werte, g: f32, saat: u32) -> Self {
        let s = stimmfaktor(werte[1]);
        let fell = werte[2];
        let teppich = werte[3];
        let nl = werte[4];
        let kessel = werte[5];
        let ton = g * werte[6];
        let mit = SNARE_TEPPICH_STOSS * teppich;
        let mut z = Self {
            a: Modus::starte(
                fs,
                ton * (0.85 * (1.0 - fell) + mit),
                182.0 * s,
                20.0 * s,
                0.006,
                SNARE_ZEITEN[0] * kessel,
            ),
            b: Modus::starte(
                fs,
                ton * (0.85 * fell + mit),
                327.0 * s,
                35.0 * s,
                0.006,
                SNARE_ZEITEN[1] * kessel,
            ),
            ..Self::default()
        };
        z.huelle1 = Abklingen::starte(fs, SNARE_ZEITEN[2] * nl, g * teppich * SNARE_RAUSCHEN);
        if z.huelle1.lebt() {
            z.filter1 = Biquad::neu(Filterart::Hochpass, fs, 1800.0, 0.7);
            z.rauschen = Rauschen::neu(saat);
        }
        if werte[7] > SNARE_HP_AUS {
            z.ton_filter = Biquad::neu(Filterart::Hochpass, fs, werte[7], 0.7);
            z.ton_hp = true;
        }
        z.art = FellArt::Snare;
        z.zeit_ton = kessel;
        z.zeit_rausch = nl;
        z
    }

    /// Tom: Indizes 0 Akzent, 1 Ton (Hz), 2 Abklingen (Faktor).
    pub fn tom(fs: f32, werte: &Werte, g: f32, saat: u32) -> Self {
        let f = werte[1];
        let d = werte[2];
        let mut z = Self {
            a: Modus::starte(fs, g, f, 0.17 * f, 0.023, TOM_ZEITEN[0] * d),
            b: Modus::starte(fs, g * 0.22, 1.58 * f, 0.0, 0.001, TOM_ZEITEN[1] * d),
            ..Self::default()
        };
        z.huelle1 = Abklingen::starte(fs, TOM_ZEITEN[2] * d, g * 0.08);
        if z.huelle1.lebt() {
            z.filter1 = Biquad::neu(Filterart::Bandpass, fs, 1700.0, 1.2);
            z.rauschen = Rauschen::neu(saat);
        }
        z.art = FellArt::Tom;
        z.zeit_ton = d;
        z.zeit_rausch = d;
        z
    }

    /// Rim: Indizes 0 Akzent, 1 Stimmung (HT), 2 Abklingen (Faktor).
    pub fn rim(fs: f32, werte: &Werte, g: f32, saat: u32) -> Self {
        let s = stimmfaktor(werte[1]);
        let d = werte[2];
        let mut z = Self {
            a: Modus::starte(fs, g * 0.65, 480.0 * s, 0.0, 0.001, RIM_ZEITEN[0] * d),
            b: Modus::starte(fs, g * 0.35, 1640.0 * s, 0.0, 0.001, RIM_ZEITEN[1] * d),
            ..Self::default()
        };
        z.huelle1 = Abklingen::starte(fs, RIM_ZEITEN[2] * d, g * 0.12);
        if z.huelle1.lebt() {
            z.filter1 = Biquad::neu(Filterart::Hochpass, fs, 3400.0, 0.7);
            z.rauschen = Rauschen::neu(saat);
        }
        z.art = FellArt::Rim;
        z.zeit_ton = d;
        z.zeit_rausch = d;
        z
    }

    #[inline]
    pub fn lebt(&self) -> bool {
        self.a.lebt() || self.b.lebt() || self.huelle1.lebt()
    }

    pub fn innen(&self) -> Innen {
        let modus = [&self.a, &self.b].into_iter().find(|m| m.lebt());
        Innen {
            huelle: self
                .a
                .huelle()
                .max(self.b.huelle())
                .max(self.huelle1.huelle()),
            ton_hz: modus.map_or(f32::NAN, Modus::frequenz),
            ..Innen::NICHTS
        }
    }

    /// Live-Werte im Ausklang: Die Abklingzeiten der Modi (Snare: Kessel; Tom, Rim: Abklingen) und des Rauschens
    /// (Snare: Nachlauf) wirken auf den klingenden Schlag; Stimmung, Fell, Teppich, Ton und Hochpass bleiben am
    /// Anschlag. Gleiche Werte ändern kein Bit. Echtzeit-fest.
    pub fn setze_werte(&mut self, fs: f32, werte: &Werte) {
        let (ton, rausch, zeiten) = match self.art {
            FellArt::Snare => (werte[5], werte[4], SNARE_ZEITEN),
            FellArt::Tom => (werte[2], werte[2], TOM_ZEITEN),
            FellArt::Rim => (werte[2], werte[2], RIM_ZEITEN),
            FellArt::Keine => return,
        };
        if ton != self.zeit_ton && ton > 0.0 && self.zeit_ton > 0.0 {
            let alt = self.zeit_ton;
            self.a.neue_zeit(fs, zeiten[0] * alt, zeiten[0] * ton);
            self.b.neue_zeit(fs, zeiten[1] * alt, zeiten[1] * ton);
            self.zeit_ton = ton;
        }
        if rausch != self.zeit_rausch && rausch > 0.0 && self.zeit_rausch > 0.0 {
            let alt = self.zeit_rausch;
            self.huelle1
                .neue_zeit(fs, zeiten[2] * alt, zeiten[2] * rausch);
            self.zeit_rausch = rausch;
        }
    }

    #[inline]
    pub fn naechstes(&mut self) -> f32 {
        let mut aus = self.a.naechstes() + self.b.naechstes();
        if self.ton_hp {
            // Nur solange ein Modus klingt.
            aus = if self.a.lebt() || self.b.lebt() {
                self.ton_filter.naechstes(aus)
            } else {
                0.0
            };
        }
        if self.huelle1.lebt() {
            let w = self.rauschen.naechstes();
            aus += self.filter1.naechstes(w) * self.huelle1.naechstes();
        }
        aus
    }

    pub fn saeubere(&mut self) {
        self.a.saeubere();
        self.b.saeubere();
        self.filter1.saeubere();
        self.ton_filter.saeubere();
    }
}

/// Einsätze des Claps in Sekunden und ihre Pegel.
const CLAP_EINSAETZE: [(f32, f32); 4] = [(0.0, 1.0), (0.009, 0.75), (0.020, 0.9), (0.031, 0.7)];
/// Abklingzeit jedes Einsatzes.
const CLAP_STOSS_T60: f32 = 0.024;
/// Anteil der Fahne.
const CLAP_FAHNE: f32 = 0.3;

/// Clap: vier kurze Einsätze und eine Fahne auf bandbegrenztem Rauschen. Indizes: 0
/// Akzent, 1 Breite, 2 Fahne.
///
/// Alle vier Einsätze klingen mit derselben Zeit ab; darum trägt ein einziger
/// Zustand ihre Summe, und ein Einsatz addiert seinen Pegel darauf.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Clap {
    filter: Biquad,
    rauschen: Rauschen,
    stoss: f32,
    r_stoss: f32,
    fahne: f32,
    r_fahne: f32,
    einsatz: [u32; 4],
    alter: u32,
    g: f32,
    leben: Lebenszeit,
    /// Die Abklingzeit der Fahne, wie sie gerade gilt.
    fahne_t60: f32,
    /// Die Hülle des letzten Frames vor dem Rauschen.
    #[cfg(test)]
    pub huelle: f32,
}

impl Clap {
    pub fn neu(fs: f32, werte: &Werte, g: f32, saat: u32) -> Self {
        let breite = werte[1];
        let fahne_t60 = werte[2];
        let fsd = f64::from(fs);
        let mut einsatz = [0u32; 4];
        for (ziel, (t, _)) in einsatz.iter_mut().zip(CLAP_EINSAETZE) {
            *ziel = (f64::from(t * breite) * fsd).round() as u32;
        }
        let letzter = einsatz[3];
        let laengste = CLAP_STOSS_T60.max(fahne_t60);
        let frames = letzter.saturating_add((1.5 * f64::from(laengste) * fsd).round() as u32);
        Self {
            filter: Biquad::neu(Filterart::Bandpass, fs, 1200.0, 0.9),
            rauschen: Rauschen::neu(saat),
            stoss: 0.0,
            r_stoss: abklingfaktor(fsd, f64::from(CLAP_STOSS_T60)) as f32,
            fahne: 0.0,
            r_fahne: abklingfaktor(fsd, f64::from(fahne_t60)) as f32,
            einsatz,
            alter: 0,
            g,
            leben: if g == 0.0 {
                Lebenszeit::default()
            } else {
                Lebenszeit::frames(fs, frames)
            },
            fahne_t60,
            #[cfg(test)]
            huelle: 0.0,
        }
    }

    /// Innenwerte: die Summe aus Stoss und Fahne.
    pub fn innen(&self) -> Innen {
        Innen {
            huelle: self.stoss + self.fahne,
            ..Innen::NICHTS
        }
    }

    #[inline]
    pub fn lebt(&self) -> bool {
        self.leben.lebt()
    }

    /// Live-Werte im Ausklang: Die Fahne klingt ab jetzt mit der neuen Zeit ab, ihr Pegel läuft stetig weiter.
    /// Breite bleibt am Anschlag. Echtzeit-fest.
    pub fn setze_werte(&mut self, fs: f32, werte: &Werte) {
        let neu = werte[2];
        if neu == self.fahne_t60 || !self.leben.lebt() || !(neu > 0.0 && self.fahne_t60 > 0.0) {
            return;
        }
        self.r_fahne = abklingfaktor(f64::from(fs), f64::from(neu)) as f32;
        let faktor = CLAP_STOSS_T60.max(neu) / CLAP_STOSS_T60.max(self.fahne_t60);
        self.leben
            .dehne_hinter(self.einsatz[3].saturating_sub(self.alter), faktor);
        self.fahne_t60 = neu;
    }

    #[inline]
    pub fn naechstes(&mut self) -> f32 {
        if !self.leben.lebt() {
            return 0.0;
        }
        for (e, (_, pegel)) in self.einsatz.iter().zip(CLAP_EINSAETZE) {
            if *e == self.alter {
                self.stoss += pegel;
            }
        }
        if self.alter == self.einsatz[3] {
            self.fahne = CLAP_FAHNE;
        }
        let huelle = self.stoss + self.fahne;
        #[cfg(test)]
        {
            self.huelle = huelle;
        }
        let w = self.rauschen.naechstes();
        let aus = self.g * self.filter.naechstes(w) * huelle * self.leben.faktor();
        self.stoss *= self.r_stoss;
        self.fahne *= self.r_fahne;
        self.alter = self.alter.saturating_add(1);
        self.leben.schritt();
        aus
    }

    pub fn saeubere(&mut self) {
        self.filter.saeubere();
        // Der Stoß klingt in 24 ms ab, die Clap lebt aber 1,5 × Fahne. Dieselbe Schwelle wie die Bausteine
        // (1e-20); hörbar ist der Unterschied nicht.
        if self.stoss.abs() < 1e-20 {
            self.stoss = 0.0;
        }
        if self.fahne.abs() < 1e-20 {
            self.fahne = 0.0;
        }
    }
}

/// Der Schlagpegel aus rohem Anschlag und Akzentregler (Index 0 jeder Tafel).
#[inline]
pub fn schlagpegel(velocity: u8, werte: &Werte) -> f32 {
    anschlagkurve(velocity, werte[0])
}
