//! Phlegethon: Ein Ton aus zwei Wellentafel-Oszillatoren, stereo.
//!
//! Signalweg: Tafel A (mit Biegung) und Tafel B, je bis sieben Stimmen → Rauschen → Vorstufe → Leiterfilter → Kamm- oder
//! Vokalfilter, dahinter oder daneben → Unterton → Verstärker → Ausgangssättigung → Bass in die Mitte. Gerechnet wird in
//! Takten zu sechzehn Frames ab dem ersten Frame des Tons, darum unabhängig von der Blockgröße; `loslassen`, `binde` und
//! `setze_werte` greifen am nächsten Takt (höchstens 0,33 ms). Innen läuft alles mit doppelter Rate (ab 64 kHz mit
//! einfacher) und geht durch zwei Allpassketten zurück.
//!
//! Kein Aliasing, keine Treppe: Jede Tafel liegt je halbe Oktave bandbegrenzt vor ([`super::phlegethon_tafeln`]).

use super::bausteine::splitmix32;
use super::faecher::Faecher;
use super::katalog::GERAET_PARAM_MAX;
use super::lethe::LFO_JE_TAKT;
use super::phlegethon_tafeln::{
    self as tafeln, BITS, FORMEN, KANTE, Kantentafel, OBERTOENE, STUFEN, VOKAL_PEGEL, VOKALE,
    Wellentafeln,
};
use super::vierer::{I4, V4};
use super::{Innen, Takt};

/// Der Laufzeitblock der Spur in der Reihenfolge der Tafel (`katalog.rs`, `TAFEL_PHLEGETHON`).
type Werte = [f32; GERAET_PARAM_MAX];

const TAFEL_A: usize = 0;
const LAGE_A: usize = 1;
const BIEGEART: usize = 2;
const BIEGUNG: usize = 3;
const TAFEL_B: usize = 4;
const LAGE_B: usize = 5;
const INTERVALL: usize = 6;
const MISCHUNG: usize = 7;
const EINKLANG: usize = 8;
const VERSTIMMUNG: usize = 9;
const BREITE: usize = 10;
const SUB_ART: usize = 11;
const SUB: usize = 12;
const RAUSCHEN: usize = 13;
const STIMMUNG: usize = 14;
const VORSTUFE: usize = 15;
const FILTER_ART: usize = 16;
const FILTER_HZ: usize = 17;
const RESONANZ: usize = 18;
const FILTER_HUB: usize = 19;
const TONFOLGE: usize = 20;
const FILTER2_ART: usize = 21;
const FILTER2_LAGE: usize = 22;
const FILTER2_ANTEIL: usize = 23;
const ANSTIEG: usize = 24;
const ABFALL: usize = 25;
const HALTEN: usize = 26;
const AUSKLANG: usize = 27;
const B_ANSTIEG: usize = 28;
const B_ABFALL: usize = 29;
const B_HALTEN: usize = 30;
const B_LAGE: usize = 31;
const B_BIEGUNG: usize = 32;
const LFO1_HZ: usize = 33;
const LFO1_TAKT: usize = 34;
const LFO1_FORM: usize = 35;
const LFO1_LAGE: usize = 36;
const LFO2_HZ: usize = 37;
const LFO2_TAKT: usize = 38;
const LFO2_FORM: usize = 39;
const LFO2_ZIEL: usize = 40;
const LFO2_TIEFE: usize = 41;
const DYNAMIK: usize = 42;
const DYN_FILTER: usize = 43;
const DYN_LAGE: usize = 44;
const SPIELART: usize = 45;
const GLEITEN: usize = 46;
const AUSGANG_DB: usize = 47;

/// Frames je Kontrolltakt.
const TAKT: usize = 16;
/// Werte je Takt bei doppelter Rate.
const WERTE: usize = 2 * TAKT;
/// Dieselben in Vierern, und die Nummern eines Vierers vom Anfang seines Blocks.
const BLOECKE: usize = WERTE / 4;
const SCHRITTE: [f32; 4] = [1.0, 2.0, 3.0, 4.0];
/// Höchstens so viele Stimmen je Oszillator.
pub const EINKLANG_MAX: usize = 7;
/// Ab dieser Rate rechnet das Gerät ohne Überabtastung.
const RATE_HOCH: f32 = 64_000.0;
/// So viele Werte schaut die Kantenkorrektur voraus.
const VORAUS: usize = KANTE / 2;
/// Länge einer Kammleitung in Werten.
const RING: usize = 4096;

// Biegung der Phase von Oszillator A.
const AUS: u8 = 0;
const BIEGEN: u8 = 1;
const SYNCHRON: u8 = 2;
const SPIEGELN: u8 = 3;
const FM: u8 = 4;
// Zweites Filter.
const KAMM_REIHE: u8 = 1;
const KAMM_NEBEN: u8 = 2;
const VOKAL_REIHE: u8 = 3;
const VOKAL_NEBEN: u8 = 4;
// Ziele des zweiten LFO.
const AUF_FILTER: u8 = 0;
const AUF_BIEGUNG: u8 = 1;
const AUF_TON: u8 = 2;
const AUF_PEGEL: u8 = 3;
const AUF_FILTER2: u8 = 4;
// Spielart.
const POLY: u8 = 0;
const LEGATO: u8 = 2;
// Stufen einer Hüllkurve.
const RUHE: u8 = 0;
const IM_ANSTIEG: u8 = 1;
const IM_ABFALL: u8 = 2;
const IM_AUSKLANG: u8 = 3;

// Geglättete Regler (5 ms).
const Z_LAGE_A: usize = 0;
const Z_LAGE_B: usize = 1;
const Z_PEGEL_A: usize = 2;
const Z_PEGEL_B: usize = 3;
const Z_BIEGUNG: usize = 4;
const Z_VERSTIMMUNG: usize = 5;
const Z_BREITE: usize = 6;
const Z_SUB: usize = 7;
const Z_RAUSCHEN: usize = 8;
const Z_TON: usize = 9;
const Z_INTERVALL: usize = 10;
const Z_VORSTUFE: usize = 11;
const Z_ECKE: usize = 12;
const Z_RESONANZ: usize = 13;
const Z_HUB: usize = 14;
const Z_FOLGE: usize = 15;
const Z_F2_LAGE: usize = 16;
const Z_F2_ANTEIL: usize = 17;
const Z_BEW_LAGE: usize = 18;
const Z_BEW_BIEGUNG: usize = 19;
const Z_LFO_LAGE: usize = 20;
const Z_LFO_TIEFE: usize = 21;
const Z_AUSGANG: usize = 22;
const ZIELE: usize = 23;

// Was am Ende eines Takts gilt; dazwischen läuft es gerade ([`Fahrt`]).
const S_F: usize = 0; // Umläufe je Wert, A und B
const S_VERSTIMMUNG: usize = 2;
const S_BREITE: usize = 3;
const S_PEGEL: usize = 4; // A und B
const S_BIEGUNG: usize = 6; // drei Beiwerte
const S_SUB: usize = 9;
const S_RAUSCHEN: usize = 10;
const S_AMP: usize = 11;
const S_VORSTUFE: usize = 12; // drei Beiwerte
const S_AUSGANG: usize = 15; // drei Beiwerte
const S_LEITER: usize = 18; // G, k, Nenner, fünf Abgriffe
const S_TROCKEN: usize = 26;
const S_F2: usize = 27; // Kamm: Länge, Rückführung, Pegel; Vokal: vier mal vier Beiwerte
const STAND: usize = 43;

/// Zeit bis eins bei einem Ziel von 1,2 ist `τ·ln 6`: ein runder Anstieg, der ankommt.
const LN_SECHS: f32 = 1.791_759_5;
const ANSTIEG_ZIEL: f32 = 1.2;
/// Ein Anstieg darunter beginnt gleich oben.
const SOFORT_S: f32 = 0.000_6;
/// Ende einer Hüllkurve: −80 dB.
const HUELLE_ENDE: f32 = 1.0e-4;
/// So viele Takte klingen Rückrechnung und Gleichanteil nach dem letzten Ton aus.
const REST_TAKTE: u8 = 8;
/// Pegel des Tons: eine Säge mit offenem Filter liegt bei Anschlag 100 um −12 dBFS effektiv.
const AUSGANG: f32 = 0.5;
/// Rückkopplung der Leiter bei voller Resonanz; ab 4 schwingt sie von selbst.
const RESONANZ_MAX: f32 = 4.7;
/// Bis hierhin (Umläufe je Wert) darf die Momentanfrequenz einer FM reichen: Was darüber noch ausläuft, spiegelt erst ab
/// drei Vierteln der inneren Rate unter 20 kHz.
const FM_GRENZE: f32 = 0.46;
/// So viel des Bassverlusts durch die Resonanz gleicht der Tiefpass aus.
const BASSAUSGLEICH: f32 = 0.45;
/// Aussteuerung der Leiter: Ein lauter Ton (Spitze 1,4) bleibt im weichen Teil ihrer Kennlinie.
const LEITER_EIN: f32 = 0.5;
/// Laufzeit des Tiefpasses in der Kammschleife bei tiefen Frequenzen, in Werten.
const KAMM_TIEFPASS: f32 = 0.45;
const KAMM_LAUFZEIT: f32 = (1.0 - KAMM_TIEFPASS) / KAMM_TIEFPASS;

/// Beiwerte des Halbband-Filters aus zwei Allpassketten (elliptisch, 11. Ordnung, 90 dB): die erste Kette nimmt 0, 2
/// und 4, die zweite 1 und 3.
pub(super) const HALBBAND: [f32; 5] = [
    0.051_418_014,
    0.190_778_28,
    0.385_234_4,
    0.607_944_7,
    0.856_706,
];

/// Verstimmung und Ort der Stimmen je Besetzung. Leicht ungleich, damit die Schwebungen nicht im Gleichschritt laufen;
/// Nachbarn stehen auf verschiedenen Seiten.
const VERSATZ: [[f32; EINKLANG_MAX]; EINKLANG_MAX] = [
    [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    [-1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    [-1.0, 0.0, 0.94, 0.0, 0.0, 0.0, 0.0],
    [-1.0, -0.36, 0.31, 0.95, 0.0, 0.0, 0.0],
    [-1.0, -0.52, 0.0, 0.47, 0.96, 0.0, 0.0],
    [-1.0, -0.60, -0.21, 0.17, 0.55, 0.97, 0.0],
    [-1.0, -0.62, -0.28, 0.0, 0.24, 0.57, 0.95],
];
const ORT: [[f32; EINKLANG_MAX]; EINKLANG_MAX] = [
    [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    [-1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    [-1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0],
    [-1.0, 0.45, -0.45, 1.0, 0.0, 0.0, 0.0],
    [-1.0, 0.6, 0.0, -0.6, 1.0, 0.0, 0.0],
    [-1.0, 0.65, -0.3, 0.3, -0.65, 1.0, 0.0],
    [-1.0, 0.7, -0.35, 0.0, 0.35, -0.7, 1.0],
];
/// `1/√n`.
const TEIL: [f32; EINKLANG_MAX] = [
    1.0,
    core::f32::consts::FRAC_1_SQRT_2,
    0.577_350_3,
    0.5,
    0.447_213_6,
    0.408_248_3,
    0.377_964_47,
];
/// Abgriffe der Leiter (Eingang, erste bis vierte Stufe) je Filterart: Tiefpass 24 und 12, Bandpass, Hochpass 24.
const ABGRIFF: [[f32; 5]; 4] = [
    [0.0, 0.0, 0.0, 0.0, 1.0],
    [0.0, 0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 4.0, -8.0, 4.0],
    [1.0, -4.0, 6.0, -4.0, 1.0],
];

/// Beiwerte einer Hüllkurve je Takt.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Huelle {
    auf: f32,
    ab: f32,
    halten: f32,
    aus: f32,
}

impl Huelle {
    /// Ein Takt weiter.
    #[inline]
    fn schritt(&self, wert: f32, stufe: u8) -> (f32, u8) {
        match stufe {
            IM_ANSTIEG => {
                let w = wert + self.auf * (ANSTIEG_ZIEL - wert);
                if w >= 1.0 {
                    (1.0, IM_ABFALL)
                } else {
                    (w, IM_ANSTIEG)
                }
            }
            IM_ABFALL => {
                let w = wert + self.ab * (self.halten - wert);
                if self.halten <= 0.0 && w < HUELLE_ENDE {
                    (0.0, RUHE)
                } else {
                    (w, IM_ABFALL)
                }
            }
            IM_AUSKLANG => {
                let w = wert - self.aus * wert;
                if w < HUELLE_ENDE {
                    (0.0, RUHE)
                } else {
                    (w, IM_AUSKLANG)
                }
            }
            _ => (0.0, RUHE),
        }
    }
}

/// Die Form „Feder“ des LFO: ein Sinus, der immer mit der Note beginnt, auch im Takt, und je Umlauf auf
/// `e^−FEDER_FALL` fällt, rund 55 %.
const FEDER: u8 = 6;
const FEDER_FALL: f32 = 0.6;

/// Eine langsame Schwingung.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Lfo {
    /// 0 bis 1.
    phase: f32,
    /// Umläufe je Takt des Geräts.
    schritt: f32,
    hz: f32,
    /// Bestimmt den Zufallswert des laufenden Umlaufs.
    saat: u32,
    rest: f32,
    form: u8,
    /// Umläufe je Musiktakt, Index in [`LFO_JE_TAKT`]; 0 heisst in Hertz.
    im_takt: u8,
}

impl Lfo {
    /// Ein Takt weiter.
    #[inline]
    fn schritt(&mut self) {
        self.phase += self.schritt;
        if self.phase >= 1.0 {
            self.phase -= self.phase.floor();
            self.saat = splitmix32(self.saat);
        }
        if self.form == FEDER {
            self.rest -= self.rest * FEDER_FALL * self.schritt;
            if self.rest < 1.0e-5 {
                self.rest = 0.0;
            }
        }
    }

    /// −1 bis 1: Sinus, Dreieck, fallende und steigende Säge, Rechteck, Zufall, Feder.
    #[inline]
    fn wert(&self) -> f32 {
        let p = self.phase;
        match self.form {
            0 => sinus(p),
            1 => {
                if p < 0.25 {
                    4.0 * p
                } else if p < 0.75 {
                    2.0 - 4.0 * p
                } else {
                    4.0 * p - 4.0
                }
            }
            2 => 1.0 - 2.0 * p,
            3 => 2.0 * p - 1.0,
            4 => {
                if p < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            FEDER => sinus(p) * self.rest,
            _ => zufall(self.saat) * 2.0 - 1.0,
        }
    }
}

/// Ein Ton von Phlegethon.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Phlegethon {
    fs: f32,
    /// Die innere Rate.
    innen: f32,
    /// Die höchste erlaubte Frequenz in Umläufen je Wert.
    oben: f32,
    /// Frames je Musiktakt; 0 heisst unbekannt.
    musiktakt: f32,
    ziel: [f32; ZIELE],
    c_glatt: f32,
    c_lfo: f32,
    c_seite: f32,
    ton: f32,
    ton_ziel: f32,
    c_gleit: f32,
    amp: f32,
    bew: f32,
    h_amp: Huelle,
    h_bew: Huelle,
    lfo: [Lfo; 2],
    /// Was der Anschlag tut: Pegel, Oktaven am Filter, Formen an der Lage.
    v: [f32; 3],
    saat: u32,
    rauschen: u32,
    uhr: u32,
    tafel: [u8; 2],
    biegeart: u8,
    stimmen: u8,
    sub_art: u8,
    filter: u8,
    filter2: u8,
    lfo_ziel: u8,
    spielart: u8,
    stufe_amp: u8,
    stufe_bew: u8,
    /// Nächster Frame im Taktpuffer; [`TAKT`] heisst: neuer Takt nötig.
    stelle: u8,
    rest: u8,
    frisch: bool,
    /// Ein Neuanschlag hat Biegung oder zweites Filter gewechselt: Ihre Beiwerte gelten sofort statt zu laufen.
    umbau: bool,
    /// Ob links und rechts getrennt laufen; einmal an, bleibt es an.
    stereo: bool,
}

/// `sin(2π·x)` für jedes endliche x; Fehler unter 4e−6.
#[inline]
fn sinus(x: f32) -> f32 {
    let u = x - (x + 0.5).floor();
    viertel(if u > 0.25 {
        0.5 - u
    } else if u < -0.25 {
        -0.5 - u
    } else {
        u
    })
}

/// `sin(2π·v)` auf dem Viertelumlauf −0,25 … 0,25.
#[inline(always)]
fn viertel(v: f32) -> f32 {
    let q = v * v;
    v * (core::f32::consts::TAU + q * (-41.341_7 + q * (81.605_1 + q * (-76.705_4 + q * 42.0))))
}

/// Zufallszahl 0 … 1 aus einer Saat.
#[inline]
fn zufall(saat: u32) -> f32 {
    (splitmix32(saat) >> 8) as f32 * (1.0 / 16_777_216.0)
}

/// Frequenz eines Tons in Hertz (69 ist a¹ mit 440 Hz).
#[inline]
fn hertz(ton: f32) -> f32 {
    440.0 * ((ton - 69.0) * (1.0 / 12.0)).exp2()
}

/// Glättungsbeiwert je Takt für eine Zeitkonstante in Sekunden.
#[inline]
fn beiwert(fs: f32, tau: f32) -> f32 {
    if tau <= 0.0 {
        1.0
    } else {
        -(-(TAKT as f32) / (fs * tau)).exp_m1()
    }
}

/// Hier erreicht die weiche Kennlinie ihre Decke.
const KNIE: f32 = 1.5;

#[inline(always)]
fn weich(u: f32) -> f32 {
    let c = u.clamp(-KNIE, KNIE);
    c - (4.0 / 27.0) * c * c * c
}

/// Der Mittelwert von [`weich`] zwischen `v` und `u` (Antialiasing erster Ordnung). Zerlegt in den Teil innerhalb des
/// Knies und die geraden Stücke dahinter; so löscht sich in einfacher Genauigkeit nichts aus.
#[inline(always)]
fn weich_gemittelt(u: f32, v: f32) -> f32 {
    let (a, b) = (v.clamp(-KNIE, KNIE), u.clamp(-KNIE, KNIE));
    let innen = (a + b) * (0.5 - (a * a + b * b) * (1.0 / 27.0));
    let d = u - v;
    if a == v && b == u {
        innen
    } else if d.abs() < 1.0e-4 {
        weich(0.5 * (u + v))
    } else {
        ((b - a) * innen + (u - b).abs() - (v - a).abs()) / d
    }
}

/// So weit geht der Ausgang unberührt durch [`begrenze`].
const FREI: f32 = 1.4;

/// Lässt alles bis ±[`FREI`] unberührt und biegt darüber weich auf höchstens 2,5.
#[inline(always)]
fn begrenze(x: f32) -> f32 {
    let u = (x.abs() - FREI) * (1.0 / 1.1);
    if u <= 0.0 {
        x
    } else {
        (FREI + 1.1 * u / (1.0 + u)).copysign(x)
    }
}

/// Beiwerte einer Sättigung bei `db`: Verstärkung davor, Pegel dahinter, unverzerrter Anteil. Bei 0 dB bleibt das
/// Signal unberührt; der Pegel dahinter hält die Lautheit.
#[inline]
fn saettiger(db: f32) -> [f32; 3] {
    if db <= 0.0 {
        return [0.5, 0.0, 1.0];
    }
    let g = (db * 0.166_096_4).exp2();
    let anteil = (db * (1.0 / 3.0)).min(1.0);
    let pegel = ((1.0 / (g * g) + 0.09) * (1.0 / 1.09)).sqrt();
    [0.5 * g, 2.0 * pegel * anteil, 1.0 - anteil]
}

/// Eine Größe, die in einem Takt gerade von Stand zu Stand läuft.
#[derive(Clone, Copy)]
struct Fahrt<const N: usize> {
    wert: [f32; N],
    schritt: [f32; N],
}

impl<const N: usize> Fahrt<N> {
    #[inline(always)]
    fn neu(alt: &[f32; STAND], neu: &[f32; STAND], ab: usize, werte: usize) -> Self {
        let teil = 1.0 / werte as f32;
        Self {
            wert: core::array::from_fn(|i| alt[ab + i]),
            schritt: core::array::from_fn(|i| (neu[ab + i] - alt[ab + i]) * teil),
        }
    }

    #[inline(always)]
    fn weiter(&mut self) -> [f32; N] {
        for i in 0..N {
            self.wert[i] += self.schritt[i];
        }
        self.wert
    }

    /// Dieselbe Fahrt vier Werte nebeneinander: die ersten vier und was je Block dazukommt.
    #[inline(always)]
    fn vierer(&self) -> ([V4; N], [V4; N]) {
        (
            core::array::from_fn(|i| {
                V4::gleich(self.wert[i]) + V4::gleich(self.schritt[i]) * V4::von(&SCHRITTE)
            }),
            self.schritt.map(|d| V4::gleich(4.0 * d)),
        )
    }
}

/// Die Gewichte des kubischen B-Splines an der Stelle `t` in 0 … 1.
#[inline(always)]
fn gewichte(t: f32) -> [f32; 4] {
    let u = 1.0 - t;
    let (t2, u2) = (t * t, u * u);
    [
        u2 * u * (1.0 / 6.0),
        2.0 / 3.0 - t2 * (1.0 - 0.5 * t),
        2.0 / 3.0 - u2 * (1.0 - 0.5 * u),
        t2 * t * (1.0 / 6.0),
    ]
}

/// Dasselbe an vier Stellen zugleich.
#[inline(always)]
fn gewichte4(t: V4) -> [V4; 4] {
    let (eins, halb) = (V4::gleich(1.0), V4::gleich(0.5));
    let (sechstel, mitte) = (V4::gleich(1.0 / 6.0), V4::gleich(2.0 / 3.0));
    let u = eins - t;
    let (t2, u2) = (t * t, u * u);
    [
        u2 * u * sechstel,
        mitte - t2 * (eins - halb * t),
        mitte - u2 * (eins - halb * u),
        t2 * t * sechstel,
    ]
}

/// [`viertel`] an vier Stellen zugleich.
#[inline(always)]
fn viertel4(v: V4) -> V4 {
    let q = v * v;
    let g = V4::gleich;
    v * (g(core::f32::consts::TAU)
        + q * (g(-41.341_7) + q * (g(81.605_1) + q * (g(-76.705_4) + q * g(42.0)))))
}

/// Sinus und Kosinus des halben Winkels einer Phase, von der Mitte des Umlaufs aus gezählt: `sin(π·x)`, `cos(π·x)` für
/// `x` = Phase als Zahl von −0,5 bis 0,5.
#[inline(always)]
fn halber_winkel(phase: I4) -> (V4, V4) {
    let halb = phase.zahl() * V4::gleich(0.5 / 4_294_967_296.0);
    (viertel4(halb), viertel4(V4::gleich(0.25) - halb.betrag()))
}

/// Platz und Bruchteil einer Phase in einer Form mit `2^bits` Stützstellen.
#[inline(always)]
fn stelle(phase: u32, bits: u32) -> (usize, f32) {
    (
        (phase >> (32 - bits)) as usize,
        ((phase << bits) >> 1) as i32 as f32 * (1.0 / 2_147_483_648.0),
    )
}

#[inline(always)]
fn vier(form: &[f32], ab: usize) -> &[f32; 4] {
    const STILL: [f32; 4] = [0.0; 4];
    form.get(ab..)
        .and_then(|f| f.first_chunk())
        .unwrap_or(&STILL)
}

/// Was ein Oszillator in einem Takt liest: zwei benachbarte Formen in einer Stufe, beim Wechsel auch in der nächsten.
struct Lesung<'a> {
    /// Jede Form hat mindestens `2^bits + 3` Werte; das prüft [`Lesung::neu`], und nur darauf stützt sich [`lies_paar`].
    form: [&'a [f32]; 4],
    bits: [u32; 2],
    /// Gewichte der vier Formen, je Block vier Werte nebeneinander.
    gewicht: [[V4; 4]; BLOECKE],
    zwei_stufen: bool,
    #[cfg(target_arch = "x86_64")]
    avx2: bool,
}

#[inline]
fn schreite(ist: &mut f32, soll: f32, hoechster: usize) -> (usize, f32, f32) {
    let unten = if soll >= *ist {
        ist.floor()
    } else {
        ist.ceil() - 1.0
    };
    let unten = unten.clamp(0.0, (hoechster - 1) as f32);
    let ende = soll.clamp(unten, unten + 1.0);
    let anfang = (*ist - unten).clamp(0.0, 1.0);
    *ist = ende;
    (unten as usize, anfang, ende - unten)
}

impl<'a> Lesung<'a> {
    #[inline]
    fn neu(
        t: &'a Wellentafeln,
        tafel: u8,
        lage: (&mut f32, f32),
        stufe: (&mut f32, f32),
        werte: usize,
    ) -> Self {
        let tafel = usize::from(tafel);
        let (f, fa, fb) = schreite(lage.0, lage.1, FORMEN - 1);
        let (l, la, lb) = schreite(stufe.0, stufe.1, STUFEN - 1);
        let teil = 1.0 / werte as f32;
        let eins = V4::gleich(1.0);
        let mut gewicht = [[V4::gleich(0.0); 4]; BLOECKE];
        for (b, g) in gewicht.iter_mut().take(werte / 4).enumerate() {
            let x = V4::gleich(4.0 * b as f32) + V4::von(&SCHRITTE);
            let oben = V4::gleich(fa) + V4::gleich((fb - fa) * teil) * x;
            let grob = V4::gleich(la) + V4::gleich((lb - la) * teil) * x;
            let (unten, fein) = (eins - oben, eins - grob);
            *g = [unten * fein, oben * fein, unten * grob, oben * grob];
        }
        let bits = [l, l + 1].map(|l| u32::from(BITS[l.min(STUFEN - 1)]));
        let form = |i: usize, f: usize| {
            static STILL: [f32; (1 << 11) + 3] = [0.0; (1 << 11) + 3];
            let form = t.form(tafel, l + i, f);
            if form.len() >= (1usize << bits[i]) + 3 {
                form
            } else {
                &STILL[..]
            }
        };
        Self {
            form: [form(0, f), form(0, f + 1), form(1, f), form(1, f + 1)],
            bits,
            gewicht,
            zwei_stufen: la > 0.0 || lb > 0.0,
            #[cfg(target_arch = "x86_64")]
            avx2: t.avx2,
        }
    }

    /// Vier aufeinanderfolgende Werte an den Phasen `pos`; `g`: die Gewichte ihres Blocks.
    #[inline(always)]
    fn lies<const ZWEI: bool>(&self, g: &[V4; 4], pos: I4) -> V4 {
        // SAFETY: `neu` lässt nur Formen zu, die für ihre `bits` lang genug sind.
        unsafe {
            let v = lies_paar(self.form[0], self.form[1], self.bits[0], pos, g[0], g[1]);
            if ZWEI {
                v + lies_paar(self.form[2], self.form[3], self.bits[1], pos, g[2], g[3])
            } else {
                v
            }
        }
    }

    /// Wert, Steigung und Krümmung nach der Phase (je Umlauf) an der Stelle `pos`; `g`: die Gewichte der vier Formen.
    #[inline]
    fn kante(&self, g: &[f32; 4], pos: u32) -> [f32; 3] {
        let mut aus = [0.0f32; 3];
        for stufe in 0..if self.zwei_stufen { 2 } else { 1 } {
            let bits = self.bits[stufe];
            let n = (1u32 << bits) as f32;
            let (ab, t) = stelle(pos, bits);
            let (a, b) = (
                vier(self.form[2 * stufe], ab),
                vier(self.form[2 * stufe + 1], ab),
            );
            let u = 1.0 - t;
            let w = gewichte(t);
            let w1 = [
                -0.5 * u * u,
                1.5 * t * t - 2.0 * t,
                -1.5 * t * t + t + 0.5,
                0.5 * t * t,
            ];
            let w2 = [u, 3.0 * t - 2.0, 1.0 - 3.0 * t, t];
            for j in 0..4 {
                let c = a[j] * g[2 * stufe] + b[j] * g[2 * stufe + 1];
                aus[0] += c * w[j];
                aus[1] += c * w1[j] * n;
                aus[2] += c * w2[j] * n * n;
            }
        }
        aus
    }
}

/// Vier Stützstellen je Phase aus zwei Formen, mit deren Gewichten gemischt und kubisch gelesen.
///
/// # Safety
/// `a` und `b` haben je mindestens `2^bits + 3` Werte, `bits` liegt in 1 … 31.
#[inline(always)]
unsafe fn lies_paar(a: &[f32], b: &[f32], bits: u32, pos: I4, ga: V4, gb: V4) -> V4 {
    let ab = pos.rechts(32 - bits).feld();
    let t = pos.links(bits).rechts(1).zahl() * V4::gleich(1.0 / 2_147_483_648.0);
    let w = gewichte4(t);
    let spalten = |form: &[f32]| {
        V4::gewendet(ab.map(|ab| {
            debug_assert!(ab as usize + 4 <= form.len());
            // SAFETY: Von 32 Bit bleiben `bits`, also ist `ab` höchstens 2^bits − 1; mit den vier Werten dahinter
            // endet der Zugriff bei 2^bits + 3, und so lang ist jede Form (Bedingung des Aufrufs).
            V4::von(unsafe { &*form.as_ptr().add(ab as usize).cast::<[f32; 4]>() })
        }))
    };
    let (a, b) = (spalten(a), spalten(b));
    let p = |j: usize| (a[j] * ga + b[j] * gb) * w[j];
    (p(0) + p(2)) + (p(1) + p(3))
}

/// Der Weg einer Stimme durch einen Takt.
#[derive(Clone, Copy)]
struct Zug {
    /// Phasenzuwachs je Wert am Anfang und sein Wachstum.
    schritt: u32,
    dschritt: i32,
    /// Pegel links und rechts am Anfang und ihr Wachstum.
    g: [f32; 2],
    dg: [f32; 2],
}

/// Derselbe Weg, vier Werte nebeneinander.
#[derive(Clone, Copy)]
struct Vierer {
    phase: I4,
    schritt: I4,
    /// Was vier Werte weiter zum Zuwachs und zur Phase dazukommt.
    mehr: I4,
    mehr_phase: I4,
    g: [V4; 2],
    dg: [V4; 2],
}

impl Zug {
    #[inline]
    fn neu(f: [f32; 2], g: [[f32; 2]; 2], werte: usize) -> Self {
        const UMLAUF: f32 = 4_294_967_296.0;
        let (a, b) = ((f[0] * UMLAUF) as u32, (f[1] * UMLAUF) as u32);
        let teil = 1.0 / werte as f32;
        Self {
            schritt: a,
            dschritt: ((i64::from(b) - i64::from(a)) / werte as i64) as i32,
            g: g[0],
            dg: [(g[1][0] - g[0][0]) * teil, (g[1][1] - g[0][1]) * teil],
        }
    }

    #[inline(always)]
    fn vierer(&self, phase: u32) -> Vierer {
        let d = self.dschritt as u32;
        let s: [u32; 4] =
            core::array::from_fn(|i| self.schritt.wrapping_add(d.wrapping_mul(i as u32 + 1)));
        let p1 = phase.wrapping_add(s[0]);
        let p2 = p1.wrapping_add(s[1]);
        let zahl = V4::von(&SCHRITTE);
        Vierer {
            phase: I4::von(&[phase, p1, p2, p2.wrapping_add(s[2])]),
            schritt: I4::von(&s),
            mehr: I4::gleich(d.wrapping_mul(4)),
            mehr_phase: I4::gleich(d.wrapping_mul(6)),
            g: [0, 1].map(|k: usize| V4::gleich(self.g[k]) + V4::gleich(self.dg[k]) * zahl),
            dg: self.dg.map(|d| V4::gleich(4.0 * d)),
        }
    }

    /// Die Phase `n` Werte später, ohne sie zu lesen.
    #[inline]
    fn danach(&self, phase: u32, n: usize) -> u32 {
        let n = n as u32;
        phase
            .wrapping_add(self.schritt.wrapping_mul(n))
            .wrapping_add((self.dschritt as u32).wrapping_mul(n * (n + 1) / 2))
    }
}

impl Vierer {
    /// Vier Werte weiter: Der Zuwachs wächst je Wert um `d`, vier Zuwächse ab `s` sind `4·s + 6·d`.
    #[inline(always)]
    fn weiter(&mut self) {
        self.phase = self.phase.plus(self.schritt.links(2)).plus(self.mehr_phase);
        self.schritt = self.schritt.plus(self.mehr);
        self.g = [self.g[0] + self.dg[0], self.g[1] + self.dg[1]];
    }

    /// Die Phase des nächsten Werts.
    #[inline(always)]
    fn stand(&self) -> u32 {
        self.phase.feld()[0]
    }
}

/// Addiert vier Werte einer Stimme mit ihren Pegeln auf beide Seiten.
#[inline(always)]
fn addiere(aus: &mut [[f32; 2]; 4], v: V4, g: &[V4; 2]) {
    let neu = V4::verschraenkt(v * g[0], v * g[1]);
    for (aus, neu) in aus
        .as_flattened_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(neu)
    {
        *aus = (V4::von(aus) + neu).feld();
    }
}

/// Eine Stimme ohne Biegung.
#[inline]
fn gerade<const ZWEI: bool>(aus: &mut [[f32; 2]], l: &Lesung, phase: &mut u32, z: Zug) {
    #[cfg(target_arch = "x86_64")]
    if l.avx2 {
        // SAFETY: `avx2` ist nur wahr, wenn `is_x86_feature_detected!` es beim Bau der Tafeln bestätigt hat.
        return unsafe { gerade_avx2::<ZWEI>(aus, l, phase, z) };
    }
    let mut z = z.vierer(*phase);
    for (aus, g) in aus.as_chunks_mut::<4>().0.iter_mut().zip(&l.gewicht) {
        addiere(aus, l.lies::<ZWEI>(g, z.phase), &z.g);
        z.weiter();
    }
    *phase = z.stand();
}

/// [`gerade`] mit acht Werten je Befehl, Zahl für Zahl dieselbe Rechnung (kein FMA).
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn gerade_avx2<const ZWEI: bool>(aus: &mut [[f32; 2]], l: &Lesung, phase: &mut u32, z: Zug) {
    use core::arch::x86_64::*;
    let d = z.dschritt as u32;
    let anfang: [u32; 8] = core::array::from_fn(|n| z.danach(*phase, n));
    let zuwachs: [u32; 8] =
        core::array::from_fn(|n| z.schritt.wrapping_add(d.wrapping_mul(n as u32 + 1)));
    // SAFETY (auch für die beiden unten): geladen und gespeichert wird über Felder von acht Werten auf dem Stapel oder im
    // Ausgang, ohne Ausrichtungszwang.
    let (mut pos, mut schritt) = unsafe {
        (
            _mm256_loadu_si256(anfang.as_ptr().cast()),
            _mm256_loadu_si256(zuwachs.as_ptr().cast()),
        )
    };
    // Acht Zuwächse ab `s` sind `8·s + 28·d`.
    let mehr_schritt = _mm256_set1_epi32(d.wrapping_mul(8) as i32);
    let mehr_pos = _mm256_set1_epi32(d.wrapping_mul(28) as i32);
    // Die Pegel laufen wie in `Vierer` von Block zu Block: je Register zwei Blöcke, je Durchgang zwei Schritte.
    let vier = z.vierer(*phase);
    let mut g = [_mm256_setzero_ps(); 2];
    let mut dg = [_mm256_setzero_ps(); 2];
    for ((g, dg), (erste, mehr)) in g
        .iter_mut()
        .zip(&mut dg)
        .zip(vier.g.into_iter().zip(vier.dg))
    {
        *g = V4::achter(erste, erste + mehr);
        *dg = V4::achter(mehr, mehr);
    }
    let ziele = aus.as_flattened_mut().as_chunks_mut::<16>().0;
    for (ziel, [unten, oben]) in ziele.iter_mut().zip(l.gewicht.as_chunks::<2>().0) {
        // SAFETY: `Lesung::neu` lässt nur Formen zu, die für ihre `bits` lang genug sind.
        let v = unsafe {
            let v = lies_paar_avx2(
                [l.form[0], l.form[1]],
                l.bits[0],
                pos,
                V4::achter(unten[0], oben[0]),
                V4::achter(unten[1], oben[1]),
            );
            if ZWEI {
                let grob = lies_paar_avx2(
                    [l.form[2], l.form[3]],
                    l.bits[1],
                    pos,
                    V4::achter(unten[2], oben[2]),
                    V4::achter(unten[3], oben[3]),
                );
                _mm256_add_ps(v, grob)
            } else {
                v
            }
        };
        let (links, rechts) = (_mm256_mul_ps(v, g[0]), _mm256_mul_ps(v, g[1]));
        let (a, b) = (
            _mm256_unpacklo_ps(links, rechts),
            _mm256_unpackhi_ps(links, rechts),
        );
        let neu = [
            _mm256_permute2f128_ps::<0x20>(a, b),
            _mm256_permute2f128_ps::<0x31>(a, b),
        ];
        for (ziel, neu) in ziel.as_chunks_mut::<8>().0.iter_mut().zip(neu) {
            unsafe {
                let summe = _mm256_add_ps(_mm256_loadu_ps(ziel.as_ptr()), neu);
                _mm256_storeu_ps(ziel.as_mut_ptr(), summe);
            }
        }
        pos = _mm256_add_epi32(
            _mm256_add_epi32(pos, _mm256_slli_epi32::<3>(schritt)),
            mehr_pos,
        );
        schritt = _mm256_add_epi32(schritt, mehr_schritt);
        for (g, dg) in g.iter_mut().zip(dg) {
            *g = _mm256_add_ps(_mm256_add_ps(*g, dg), dg);
        }
    }
    *phase = z.danach(*phase, aus.len());
}

/// [`lies_paar`] an acht Phasen.
///
/// # Safety
/// Beide Formen haben mindestens `2^bits + 3` Werte, `bits` liegt in 1 … 31.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
#[inline]
unsafe fn lies_paar_avx2(
    form: [&[f32]; 2],
    bits: u32,
    pos: core::arch::x86_64::__m256i,
    ga: core::arch::x86_64::__m256,
    gb: core::arch::x86_64::__m256,
) -> core::arch::x86_64::__m256 {
    use core::arch::x86_64::*;
    let mut ab = [0u32; 8];
    let platz = _mm256_srl_epi32(pos, _mm_cvtsi32_si128(32 - bits as i32));
    // SAFETY: ein Feld von acht Zahlen auf dem Stapel, ohne Ausrichtungszwang.
    unsafe { _mm256_storeu_si256(ab.as_mut_ptr().cast(), platz) };
    let t = _mm256_srli_epi32::<1>(_mm256_sll_epi32(pos, _mm_cvtsi32_si128(bits as i32)));
    let t = _mm256_mul_ps(_mm256_cvtepi32_ps(t), _mm256_set1_ps(1.0 / 2_147_483_648.0));
    let (eins, halb) = (_mm256_set1_ps(1.0), _mm256_set1_ps(0.5));
    let (sechstel, mitte) = (_mm256_set1_ps(1.0 / 6.0), _mm256_set1_ps(2.0 / 3.0));
    let u = _mm256_sub_ps(eins, t);
    let (t2, u2) = (_mm256_mul_ps(t, t), _mm256_mul_ps(u, u));
    let (flach_t, flach_u) = (
        _mm256_sub_ps(eins, _mm256_mul_ps(halb, t)),
        _mm256_sub_ps(eins, _mm256_mul_ps(halb, u)),
    );
    let w = [
        _mm256_mul_ps(_mm256_mul_ps(u2, u), sechstel),
        _mm256_sub_ps(mitte, _mm256_mul_ps(t2, flach_t)),
        _mm256_sub_ps(mitte, _mm256_mul_ps(u2, flach_u)),
        _mm256_mul_ps(_mm256_mul_ps(t2, t), sechstel),
    ];
    // Je Form vier Zeilen zu zweimal vier Stützstellen, danach Zeilen und Spalten vertauscht.
    let mut spalten = [[_mm256_setzero_ps(); 4]; 2];
    for (spalten, form) in spalten.iter_mut().zip(form) {
        let mut z = [_mm256_setzero_ps(); 4];
        for (i, z) in z.iter_mut().enumerate() {
            debug_assert!(ab[i].max(ab[i + 4]) as usize + 4 <= form.len());
            // SAFETY: Von 32 Bit bleiben `bits`, also ist jeder Platz höchstens 2^bits − 1; mit den vier Werten dahinter
            // endet der Zugriff bei 2^bits + 3, und so lang ist jede Form (Bedingung des Aufrufs).
            *z = unsafe {
                _mm256_set_m128(
                    _mm_loadu_ps(form.as_ptr().add(ab[i + 4] as usize)),
                    _mm_loadu_ps(form.as_ptr().add(ab[i] as usize)),
                )
            };
        }
        let (a, b) = (
            _mm256_unpacklo_ps(z[0], z[1]),
            _mm256_unpackhi_ps(z[0], z[1]),
        );
        let (c, d) = (
            _mm256_unpacklo_ps(z[2], z[3]),
            _mm256_unpackhi_ps(z[2], z[3]),
        );
        *spalten = [
            _mm256_shuffle_ps::<0b01_00_01_00>(a, c),
            _mm256_shuffle_ps::<0b11_10_11_10>(a, c),
            _mm256_shuffle_ps::<0b01_00_01_00>(b, d),
            _mm256_shuffle_ps::<0b11_10_11_10>(b, d),
        ];
    }
    let mut p = [_mm256_setzero_ps(); 4];
    for (((p, a), b), w) in p.iter_mut().zip(spalten[0]).zip(spalten[1]).zip(w) {
        let gemischt = _mm256_add_ps(_mm256_mul_ps(a, ga), _mm256_mul_ps(b, gb));
        *p = _mm256_mul_ps(gemischt, w);
    }
    _mm256_add_ps(_mm256_add_ps(p[0], p[2]), _mm256_add_ps(p[1], p[3]))
}

/// Eine Stimme, deren Phase vor dem Lesen verbogen wird. `k`: die drei Beiwerte der Biegung; `m`: Oszillator B (nur FM).
#[inline]
fn gebogen<const ART: u8, const ZWEI: bool>(
    aus: &mut [[f32; 2]],
    l: &Lesung,
    phase: &mut u32,
    z: Zug,
    k: &Fahrt<3>,
    m: &[V4; BLOECKE],
) {
    let mut z = z.vierer(*phase);
    let (mut k, dk) = k.vierer();
    let g4 = V4::gleich;
    for ((aus, g), m) in aus.as_chunks_mut::<4>().0.iter_mut().zip(&l.gewicht).zip(m) {
        let weg = if ART == FM {
            k[0] * *m
        } else {
            // Von der Mitte des Umlaufs aus: s = sin(π·x), c = cos(π·x), daraus Sinus und Kosinus der Phase.
            let (s, c) = halber_winkel(z.phase.entweder(I4::gleich(0x8000_0000)));
            let (sin1, cos1) = (g4(-2.0) * s * c, g4(2.0) * s * s - g4(1.0));
            if ART == SPIEGELN {
                k[0] * (g4(1.0) - cos1)
            } else {
                sin1 * (k[0] + g4(2.0) * k[1] * cos1 + k[2] * (g4(3.0) - g4(4.0) * sin1 * sin1))
            }
        };
        let pos = z.phase.plus((weg * g4(16_777_216.0)).ganz().links(8));
        addiere(aus, l.lies::<ZWEI>(g, pos), &z.g);
        z.weiter();
        for (k, d) in k.iter_mut().zip(dk) {
            *k = *k + d;
        }
    }
    *phase = z.stand();
}

/// Eine Stimme, die der Grundton in jedem Umlauf neu beginnen lässt; `r`: wie oft die Form je Umlauf läuft. Schreibt um
/// [`VORAUS`] Werte verzögert, damit die Kantenkorrektur vor dem Rücksprung beginnen kann.
#[inline]
fn synchron<const ZWEI: bool>(
    aus: &mut [[f32; 2]; WERTE + KANTE],
    (l, kante): (&Lesung, &Kantentafel),
    phase: &mut u32,
    z: Zug,
    r: &Fahrt<3>,
    werte: usize,
) {
    let mut z = z.vierer(*phase);
    let ([mut r, ..], [dr, ..]) = r.vierer();
    for (b, g) in l.gewicht.iter().take(werte / 4).enumerate() {
        let fest = (r * V4::gleich(16_777_216.0)).ganz();
        let v = l.lies::<ZWEI>(g, z.phase.mal_festkomma(fest));
        if let Some(aus) = aus
            .get_mut(4 * b + VORAUS..)
            .and_then(|a| a.first_chunk_mut::<4>())
        {
            addiere(aus, v, &z.g);
        }
        let vorher = z;
        z.weiter();
        // Vier Zuwächse sind immer weniger als ein Umlauf.
        if z.stand() < vorher.stand()
            && let Some(aus) = aus.get_mut(4 * b + 1..)
        {
            ruecksprung(aus, (l, kante), g, &vorher, (r, fest));
        }
        r = r + dr;
    }
    *phase = z.stand();
}

/// Die Kantenkorrektur des Rücksprungs in einem Vierer.
#[inline(never)]
fn ruecksprung(
    aus: &mut [[f32; 2]],
    (l, kante): (&Lesung, &Kantentafel),
    g: &[V4; 4],
    z: &Vierer,
    (r, fest): (V4, I4),
) {
    let (phase, schritt) = (z.phase.feld(), z.schritt.feld());
    let (r, fest) = (r.feld(), fest.feld());
    let (gl, gr) = (z.g[0].feld(), z.g[1].feld());
    let gewicht = g.map(V4::feld);
    for i in 0..4 {
        let (neu, umlauf) = phase[i].overflowing_add(schritt[i]);
        if !umlauf || schritt[i] == 0 {
            continue;
        }
        // Die Form springt von ihrer Stelle frac(r) auf den Anfang, `bruch` Werte vor dem nächsten Wert.
        let bruch = neu as f32 / schritt[i] as f32;
        let g = [gewicht[0][i], gewicht[1][i], gewicht[2][i], gewicht[3][i]];
        let (a, b) = (l.kante(&g, 0), l.kante(&g, fest[i] << 8));
        let s = r[i] * schritt[i] as f32 * (1.0 / 4_294_967_296.0);
        let mut k = [0.0f32; KANTE];
        kante.addiere(
            &mut k,
            bruch,
            [a[0] - b[0], (a[1] - b[1]) * s, (a[2] - b[2]) * s * s],
        );
        for (a, k) in aus.iter_mut().skip(i).zip(&k) {
            a[0] += k * gl[i];
            a[1] += k * gr[i];
        }
    }
}

/// Der Zustand eines Tons in der Leitung seines Stimmenplatzes.
struct Speicher<'a> {
    /// Der fertige Takt, links und rechts abwechselnd.
    puffer: &'a mut [f32; 2 * TAKT],
    /// Phasen als Bitmuster: A, B, Unterton.
    phase: &'a mut [f32; 2 * EINKLANG_MAX + 1],
    ist: &'a mut [f32; ZIELE],
    stand: &'a mut [f32; STAND],
    /// Lage und Stufe, wo das Lesen gerade steht: Lage A, B; Stufe A, B, Unterton, Modulator.
    lage: &'a mut [f32; 6],
    lfo: &'a mut [f32; 2],
    /// Der Rest der Kantenkorrektur aus dem vorigen Takt.
    kante: &'a mut [f32; 2 * KANTE],
    /// Je Seite: Gleichanteil davor, Vorstufe, Kammtiefpass, Ausgangssättigung, Gleichanteil danach.
    einzeln: &'a mut [f32; 10],
    leiter: &'a mut [f32; 8],
    vokal: &'a mut [f32; 16],
    halbband: &'a mut [f32; 10],
    seite: &'a mut [f32; 2],
    kamm: [&'a mut [f32; RING]; 2],
}

/// Wo in der Leitung die Phasen liegen: ganze Zahlen als Bitmuster, mit denen niemand als Gleitkomma rechnet.
#[cfg(test)]
pub const PHASEN: core::ops::Range<usize> = 2 * TAKT..2 * TAKT + 2 * EINKLANG_MAX + 1;

/// So viele Werte der Leitung benutzt ein Ton.
pub const PLATZ: usize = 2 * TAKT
    + (2 * EINKLANG_MAX + 1)
    + ZIELE
    + STAND
    + 6
    + 2
    + 2 * KANTE
    + 10
    + 8
    + 16
    + 10
    + 2
    + 2 * RING;

impl<'a> Speicher<'a> {
    #[inline]
    fn neu(leitung: &'a mut [f32]) -> Option<Self> {
        let mut f = Faecher::neu(leitung);
        Some(Self {
            puffer: f.nimm()?,
            phase: f.nimm()?,
            ist: f.nimm()?,
            stand: f.nimm()?,
            lage: f.nimm()?,
            lfo: f.nimm()?,
            kante: f.nimm()?,
            einzeln: f.nimm()?,
            leiter: f.nimm()?,
            vokal: f.nimm()?,
            halbband: f.nimm()?,
            seite: f.nimm()?,
            kamm: [f.nimm()?, f.nimm()?],
        })
    }

    /// Räumt den Rest des Vorgängers weg. Die Kammleitungen bleiben: Vor dem ersten eigenen Wert liest der Kamm null.
    fn leere(&mut self) {
        self.kante.fill(0.0);
        self.einzeln.fill(0.0);
        self.leiter.fill(0.0);
        self.vokal.fill(0.0);
        self.halbband.fill(0.0);
        self.seite.fill(0.0);
    }

    /// Die rechte Seite übernimmt den Stand der linken: Ein Ton in der Mitte wird im Klingen breit.
    fn verdopple(&mut self) {
        for paar in self.einzeln.as_chunks_mut::<2>().0 {
            paar[1] = paar[0];
        }
        for (haelfte, reihe) in [(4, &mut self.leiter[..]), (8, &mut self.vokal[..])] {
            let (l, r) = reihe.split_at_mut(haelfte);
            r.copy_from_slice(l);
        }
        let (l, r) = self.halbband.split_at_mut(5);
        r.copy_from_slice(l);
        let [l, r] = &mut self.kamm;
        r.copy_from_slice(&l[..]);
    }
}

type Signal = [[f32; 2]; WERTE];

/// Der Zustand eines Takts zwischen altem und neuem Stand.
struct Stand {
    wert: [f32; STAND],
    /// Soll der Lage von A und B in Formen.
    lage: [f32; 2],
    /// Soll der Stufe: A, B, Unterton, Modulator.
    stufe: [f32; 4],
}

impl Phlegethon {
    /// Ein Ton in Ruhe; `saat` verteilt die Startphasen und das Rauschen.
    pub fn neu(abtastrate: f32, saat: u32) -> Self {
        let fs = abtastrate.max(8_000.0);
        let doppelt = fs < RATE_HOCH;
        let innen = if doppelt { 2.0 * fs } else { fs };
        // Bei doppelter Rate darf ein Oberton so weit über die halbe Rate, dass sein Spiegel über 20 kHz bleibt.
        let oben = if doppelt {
            fs - 20_500.0
        } else {
            27_500.0f32.min(0.45 * fs)
        };
        const STILL: Huelle = Huelle {
            auf: 1.0,
            ab: 1.0,
            halten: 0.0,
            aus: 1.0,
        };
        let lfo = |saat| Lfo {
            phase: 0.0,
            schritt: 0.0,
            hz: 1.0,
            saat,
            rest: 1.0,
            form: 0,
            im_takt: 0,
        };
        Self {
            fs,
            innen,
            oben: oben.max(0.2 * fs) / innen,
            musiktakt: 0.0,
            ziel: [0.0; ZIELE],
            c_glatt: beiwert(fs, 0.005),
            c_lfo: beiwert(fs, 0.002),
            c_seite: -(-core::f32::consts::TAU * 130.0 / fs).exp_m1(),
            ton: 60.0,
            ton_ziel: 60.0,
            c_gleit: 1.0,
            amp: 0.0,
            bew: 0.0,
            h_amp: STILL,
            h_bew: STILL,
            lfo: [lfo(saat), lfo(splitmix32(saat))],
            v: [1.0, 0.0, 0.0],
            saat,
            rauschen: splitmix32(saat ^ 0x5bd1_e995),
            uhr: 0,
            tafel: [0; 2],
            biegeart: AUS,
            stimmen: 1,
            sub_art: 0,
            filter: 0,
            filter2: 0,
            lfo_ziel: 0,
            spielart: POLY,
            stufe_amp: RUHE,
            stufe_bew: RUHE,
            stelle: TAKT as u8,
            rest: 0,
            frisch: true,
            umbau: false,
            stereo: false,
        }
    }

    /// Ein neuer Ton. In eine klingende Instanz (einstimmig) schlägt er neu an und gleitet zur neuen Höhe; Phasen und
    /// Filter laufen weiter.
    pub fn anschlag(&mut self, note: u8, velocity: u8, w: &Werte, takt: Takt) {
        let klingt = !self.frisch && !self.ruht();
        self.musiktakt = takt.frames;
        let stufe = |i: usize| w[i].max(0.0) as u8;
        self.tafel = [stufe(TAFEL_A), stufe(TAFEL_B)];
        self.umbau |= self.biegeart != stufe(BIEGEART) || self.filter2 != stufe(FILTER2_ART);
        self.biegeart = stufe(BIEGEART);
        self.stimmen = (stufe(EINKLANG) + 1).min(EINKLANG_MAX as u8);
        self.sub_art = stufe(SUB_ART);
        self.filter2 = stufe(FILTER2_ART);
        self.lfo_ziel = stufe(LFO2_ZIEL);
        self.setze_werte(w);
        let v = f32::from(velocity.clamp(1, 127));
        let ueber = (v - 100.0) * 0.02;
        self.v = [
            (v * 0.01).powf(1.4 * w[DYNAMIK]),
            2.0 * ueber * w[DYN_FILTER],
            (FORMEN - 1) as f32 * ueber * w[DYN_LAGE],
        ];
        self.ton_ziel = f32::from(note);
        if !klingt || w[GLEITEN] <= 0.0 {
            self.ton = self.ton_ziel;
        }
        self.stufe_amp = IM_ANSTIEG;
        self.rest = REST_TAKTE;
        if w[B_ANSTIEG] < SOFORT_S {
            self.bew = 1.0;
            self.stufe_bew = IM_ABFALL;
        } else {
            self.stufe_bew = IM_ANSTIEG;
        }
        for (i, lfo) in self.lfo.iter_mut().enumerate() {
            let am_raster = lfo.im_takt > 0 && lfo.form != FEDER && takt.frames > 0.0;
            let umlaeufe = if am_raster {
                takt.lage * f64::from(je_musiktakt(lfo.im_takt))
            } else {
                0.0
            };
            lfo.rest = 1.0;
            lfo.phase = (umlaeufe - umlaeufe.floor()) as f32;
            lfo.saat = splitmix32(self.saat ^ (i as u32 + 1) ^ (umlaeufe as u32).rotate_left(8));
        }
    }

    /// Ein gebundener Ton: neue Höhe, sonst läuft alles weiter.
    pub fn binde(&mut self, note: u8, w: &Werte, takt: Takt) {
        self.musiktakt = takt.frames;
        self.setze_werte(w);
        self.ton_ziel = f32::from(note);
        if w[GLEITEN] <= 0.0 {
            self.ton = self.ton_ziel;
        }
    }

    /// Gate zu.
    #[inline]
    pub fn loslassen(&mut self) {
        if self.stufe_amp != RUHE {
            self.stufe_amp = IM_AUSKLANG;
        }
        if self.stufe_bew != RUHE {
            self.stufe_bew = IM_AUSKLANG;
        }
    }

    /// Ob ein neuer Ton in diesen gleitet, statt anzuschlagen.
    #[inline]
    pub fn bindet(&self) -> bool {
        self.spielart == LEGATO && !self.ruht()
    }

    /// Ob ein neuer Ton diese Instanz übernimmt.
    #[inline]
    pub fn einstimmig(&self) -> bool {
        self.spielart != POLY && !self.ruht()
    }

    /// Alle Regler, die im Klingen wirken. Echtzeit-fest: rund zehn `exp`, nur wenn sich der Block ändert.
    pub fn setze_werte(&mut self, w: &Werte) {
        const RUND: f32 = core::f32::consts::LN_2 / 1200.0;
        let stufe = |i: usize| w[i].max(0.0) as u8;
        self.filter = stufe(FILTER_ART).min(3);
        self.spielart = stufe(SPIELART);
        let formen = (FORMEN - 1) as f32;
        self.ziel = [
            w[LAGE_A] * formen,
            w[LAGE_B] * formen,
            sinus(0.25 - 0.25 * w[MISCHUNG]),
            sinus(0.25 * w[MISCHUNG]),
            w[BIEGUNG],
            w[VERSTIMMUNG] * RUND,
            w[BREITE],
            w[SUB],
            w[RAUSCHEN] * w[RAUSCHEN],
            w[STIMMUNG],
            w[INTERVALL],
            w[VORSTUFE],
            w[FILTER_HZ].max(16.0).log2(),
            w[RESONANZ] * RESONANZ_MAX,
            w[FILTER_HUB],
            w[TONFOLGE],
            w[FILTER2_LAGE],
            w[FILTER2_ANTEIL],
            w[B_LAGE] * formen,
            w[B_BIEGUNG],
            w[LFO1_LAGE] * formen,
            w[LFO2_TIEFE],
            w[AUSGANG_DB],
        ];
        let fs = self.fs;
        self.h_amp = Huelle {
            auf: beiwert(fs, w[ANSTIEG] / LN_SECHS),
            ab: beiwert(fs, w[ABFALL]),
            halten: w[HALTEN],
            aus: beiwert(fs, w[AUSKLANG]),
        };
        self.h_bew = Huelle {
            auf: beiwert(fs, w[B_ANSTIEG] / LN_SECHS),
            ab: beiwert(fs, w[B_ABFALL]),
            halten: w[B_HALTEN],
            aus: beiwert(fs, w[B_ABFALL]),
        };
        self.c_gleit = beiwert(fs, w[GLEITEN]);
        for (lfo, (hz, takt, form)) in self.lfo.iter_mut().zip([
            (w[LFO1_HZ], LFO1_TAKT, LFO1_FORM),
            (w[LFO2_HZ], LFO2_TAKT, LFO2_FORM),
        ]) {
            lfo.hz = hz;
            lfo.im_takt = stufe(takt);
            lfo.form = stufe(form);
        }
        self.stelle_lfo();
    }

    /// Ein anderes Tempo.
    #[inline]
    pub fn tempo(&mut self, takt: Takt) {
        if self.musiktakt != takt.frames {
            self.musiktakt = takt.frames;
            self.stelle_lfo();
        }
    }

    fn stelle_lfo(&mut self) {
        for lfo in &mut self.lfo {
            lfo.schritt = if lfo.im_takt > 0 && self.musiktakt > 0.0 {
                je_musiktakt(lfo.im_takt) * TAKT as f32 / self.musiktakt
            } else {
                lfo.hz * TAKT as f32 / self.fs
            };
        }
    }

    #[inline]
    pub fn ruht(&self) -> bool {
        self.stufe_amp == RUHE && self.rest == 0 && usize::from(self.stelle) >= TAKT
    }

    fn verstumme(&mut self) {
        self.stufe_amp = RUHE;
        self.stufe_bew = RUHE;
        self.rest = 0;
        self.stelle = TAKT as u8;
        self.frisch = true;
    }

    #[inline]
    pub fn gewicht(&self) -> u8 {
        let oszillatoren = if self.ziel[Z_PEGEL_B] > 0.001 && self.ziel[Z_PEGEL_A] > 0.001 {
            2
        } else {
            1
        };
        let einklang = u32::from(self.stimmen);
        let biegen = match self.biegeart {
            0 => 0,
            BIEGEN => 10,
            SPIEGELN => 7,
            _ => 5,
        };
        let filter2 = match self.filter2 {
            0 => 0,
            KAMM_REIHE | KAMM_NEBEN => 30,
            _ => 15,
        };
        super::katalog::gewicht_aus_ns(74 + (6 * oszillatoren + biegen) * einklang + filter2)
    }

    /// Das nächste Frame. Echtzeit-Zone.
    #[inline]
    pub fn naechstes_stereo(&mut self, leitung: &mut [f32]) -> (f32, f32) {
        if usize::from(self.stelle) >= TAKT {
            if self.ruht() {
                return (0.0, 0.0);
            }
            self.takt(leitung);
        }
        let i = 2 * usize::from(self.stelle);
        let (Some(l), Some(r)) = (leitung.get(i), leitung.get(i + 1)) else {
            return (0.0, 0.0);
        };
        if usize::from(self.stelle) >= TAKT {
            return (0.0, 0.0);
        }
        self.stelle += 1;
        (*l, *r)
    }

    /// Wo das Leiterfilter steht, in Hertz: Regler, Bewegung, Anschlag, Tonfolge und LFO 2.
    #[inline]
    fn ecke(&self, ist: &[f32; ZIELE], ton: f32, lfo: f32) -> f32 {
        let okt = ist[Z_ECKE]
            + self.bew * ist[Z_HUB]
            + self.v[1]
            + ist[Z_FOLGE] * (ton - 48.0) * (1.0 / 12.0)
            + 4.0 * lfo;
        okt.clamp(4.0, 15.0)
            .exp2()
            .min(21_000.0)
            .min(0.45 * self.innen)
    }

    /// Innenwerte: Filter und Ton, beide Hüllen, LFO 1, dazu um wie viel die Lage beider Tafeln gerade verschoben ist, die
    /// Biegung und die Lage des zweiten Filters, wie sie am Ende des letzten Takts klingen.
    pub fn innen(&self) -> Innen {
        let tiefe = self.ziel[Z_LFO_TIEFE];
        let auf = |ziel: u8| {
            if self.lfo_ziel == ziel {
                tiefe * self.lfo[1].wert()
            } else {
                0.0
            }
        };
        let ton = self.ton + self.ziel[Z_TON] + 12.0 * tiefe.abs() * auf(AUF_TON);
        let schub = (self.bew * self.ziel[Z_BEW_LAGE]
            + self.lfo[0].wert() * self.ziel[Z_LFO_LAGE]
            + self.v[2])
            / (FORMEN - 1) as f32;
        let biegung = self.ziel[Z_BIEGUNG] + self.bew * self.ziel[Z_BEW_BIEGUNG] + auf(AUF_BIEGUNG);
        let lage2 = self.ziel[Z_F2_LAGE] + auf(AUF_FILTER2);
        Innen {
            filter_hz: self.ecke(&self.ziel, ton, auf(AUF_FILTER)),
            huelle: self.amp,
            filterhuelle: self.bew,
            lfo: self.lfo[0].wert(),
            ton_hz: hertz(ton),
            eigen: [schub, biegung.clamp(-1.0, 1.0), lage2.clamp(0.0, 1.0)],
            ..Innen::NICHTS
        }
    }

    /// Alle Größen am Ende eines Takts, aus den Modulatoren gerechnet.
    fn stand(&self, ist: &[f32; ZIELE], lfo: &[f32; 2]) -> Stand {
        let mut s = [0.0f32; STAND];
        let tiefe = ist[Z_LFO_TIEFE];
        let auf = |ziel: u8| {
            if self.lfo_ziel == ziel {
                tiefe * lfo[1]
            } else {
                0.0
            }
        };
        let formen = (FORMEN - 1) as f32;
        let ton = self.ton + ist[Z_TON] + 12.0 * tiefe.abs() * auf(AUF_TON);
        let f = |ton: f32| (hertz(ton) / self.innen).clamp(1.0e-5, 0.2);
        let (fa, fb) = (f(ton), f(ton + ist[Z_INTERVALL]));
        s[S_F] = fa;
        s[S_F + 1] = fb;
        s[S_VERSTIMMUNG] = ist[Z_VERSTIMMUNG];
        s[S_BREITE] = ist[Z_BREITE];
        s[S_PEGEL] = ist[Z_PEGEL_A];
        s[S_PEGEL + 1] = ist[Z_PEGEL_B];
        s[S_SUB] = ist[Z_SUB];
        s[S_RAUSCHEN] = ist[Z_RAUSCHEN];
        let bebung = if self.lfo_ziel == AUF_PEGEL {
            1.0 - tiefe.abs() * (0.5 - 0.5 * lfo[1] * tiefe.signum())
        } else {
            1.0
        };
        s[S_AMP] = self.amp * self.v[0] * bebung;

        // Lage und Biegung.
        let dazu = self.bew * ist[Z_BEW_LAGE] + lfo[0] * ist[Z_LFO_LAGE] + self.v[2];
        let lage = [
            (ist[Z_LAGE_A] + dazu).clamp(0.0, formen),
            (ist[Z_LAGE_B] + dazu).clamp(0.0, formen),
        ];
        let w =
            (ist[Z_BIEGUNG] + self.bew * ist[Z_BEW_BIEGUNG] + auf(AUF_BIEGUNG)).clamp(-1.0, 1.0);
        let weit = 1.0 + ist[Z_VERSTIMMUNG];
        let stufe_b = stufenlage(self.oben / (fb * weit));
        // Als Modulator trägt B höchstens acht Obertöne und keinen über einem Sechzehntel der Rate.
        let stufe_m = stufenlage((0.0625 / (fb * weit)).clamp(1.0, 8.0)).max(stufe_b);
        let steigung = match self.biegeart {
            BIEGEN => {
                let b = 0.85 * w.abs();
                let (b2, b3) = (0.75 * b * b, 0.4 * b * b * b);
                use core::f32::consts::{FRAC_1_PI, PI};
                s[S_BIEGUNG] = (b * FRAC_1_PI).copysign(w);
                s[S_BIEGUNG + 1] = b2 / (2.0 * PI);
                s[S_BIEGUNG + 2] = (b3 / (3.0 * PI)).copysign(w);
                1.0 + 2.0 * (b + b2 + b3)
            }
            SYNCHRON => {
                let r = (3.0 * w.abs()).exp2();
                s[S_BIEGUNG] = r;
                r
            }
            SPIEGELN => {
                s[S_BIEGUNG] = 0.75 * w;
                1.0 + 4.71 * w.abs()
            }
            FM => {
                // Keine Form mit h Obertönen läuft steiler als 1 + 5,3·h je Umlauf (über alle Tafeln gerechnet). Passt
                // auch der Grundton allein nicht unter die Grenze, wird die Modulation flacher.
                let h = OBERTOENE.get(stufe_m as usize).copied().unwrap_or(1);
                let steil = (1.0 + 5.3 * f32::from(h)) * fb / fa;
                let hoechstens = ((FM_GRENZE / (fa * weit) - 1.0) / steil).max(0.0);
                s[S_BIEGUNG] = (0.6 * w * w.abs()).clamp(-hoechstens, hoechstens);
                1.0 + steil * s[S_BIEGUNG].abs()
            }
            _ => 1.0,
        };
        // Die steilste Stelle einer Biegung ist kurz; ihre Obertöne dürfen darum etwas weiter reichen.
        let grenze = match self.biegeart {
            BIEGEN | SPIEGELN => 1.15 * self.oben,
            FM => FM_GRENZE,
            _ => self.oben,
        };
        let sub = if self.sub_art < 2 { 0.5 } else { 0.25 } * fa;
        let stufe = [
            stufenlage(grenze / (fa * weit * steigung)),
            stufe_b,
            stufenlage(self.oben / sub),
            stufe_m,
        ];

        let v = saettiger(ist[Z_VORSTUFE]);
        s[S_VORSTUFE..S_VORSTUFE + 3].copy_from_slice(&v);
        let a = saettiger(ist[Z_AUSGANG]);
        s[S_AUSGANG..S_AUSGANG + 3].copy_from_slice(&a);

        // Leiter.
        let hz = self.ecke(ist, ton, auf(AUF_FILTER));
        let g = (core::f32::consts::PI * hz / self.innen).tan();
        let g = g / (1.0 + g);
        let k = ist[Z_RESONANZ];
        s[S_LEITER] = g;
        s[S_LEITER + 1] = k;
        s[S_LEITER + 2] = 1.0 / (1.0 + k * g * g * g * g);
        let laut = if self.filter < 2 {
            1.0 + BASSAUSGLEICH * k
        } else {
            1.0
        } / LEITER_EIN;
        for (i, a) in ABGRIFF[usize::from(self.filter)].iter().enumerate() {
            s[S_LEITER + 3 + i] = a * laut;
        }

        // Zweites Filter.
        let a = ist[Z_F2_ANTEIL];
        let lage2 = (ist[Z_F2_LAGE] + auf(AUF_FILTER2)).clamp(0.0, 1.0);
        let m = match self.filter2 {
            KAMM_REIHE | KAMM_NEBEN => {
                let m = (1.6 * a.abs()).min(1.0);
                let rueck = 1.0 - a.abs();
                let rueck = (0.97 * (1.0 - rueck * rueck)).copysign(a);
                let mut laenge = self.innen / hertz(ton - 12.0 + 48.0 * lage2) - KAMM_LAUFZEIT;
                // Zu tiefe Töne rücken um ganze Oktaven nach oben.
                for _ in 0..4 {
                    if laenge > (RING - 8) as f32 {
                        laenge *= 0.5;
                    }
                }
                s[S_F2] = laenge.clamp(3.0, (RING - 8) as f32);
                s[S_F2 + 1] = rueck;
                // Ein gestimmter Kamm liegt genau auf den Obertönen der Stimme: gleiche Leistung (die Wurzel daraus)
                // wäre dort 10 dB zu laut.
                s[S_F2 + 2] = 1.1 * m * (1.0 - rueck * rueck);
                m
            }
            VOKAL_REIHE | VOKAL_NEBEN => {
                let m = a.abs();
                let weg = lage2 * (VOKALE.len() - 1) as f32;
                let i = (weg as usize).min(VOKALE.len() - 2);
                let x = weg - i as f32;
                for j in 0..4 {
                    let zwischen = |t: &[[f64; 4]; 5]| {
                        let (a, b) = (t[i][j] as f32, t[i + 1][j] as f32);
                        a + (b - a) * x
                    };
                    let (hz, laut) = (zwischen(&VOKALE), zwischen(&VOKAL_PEGEL));
                    let k = 1.3 * (60.0 + 0.05 * hz) / hz;
                    let g = (core::f32::consts::PI * hz / self.innen).tan();
                    let a1 = 1.0 / (1.0 + g * (g + k));
                    s[S_F2 + j] = a1;
                    s[S_F2 + 4 + j] = g * a1;
                    s[S_F2 + 8 + j] = g * g * a1;
                    s[S_F2 + 12 + j] = 3.0 * m * laut * k;
                }
                m
            }
            _ => 0.0,
        };
        s[S_TROCKEN] = if self.filter2 == KAMM_NEBEN || self.filter2 == VOKAL_NEBEN {
            1.0 - 0.5 * m
        } else {
            1.0 - m
        };
        Stand {
            wert: s,
            lage,
            stufe,
        }
    }

    /// Rechnet die nächsten sechzehn Frames in den Taktpuffer.
    fn takt(&mut self, leitung: &mut [f32]) {
        let Some(t) = tafeln::bereit() else {
            self.verstumme();
            return;
        };
        let Some(mut s) = Speicher::neu(leitung) else {
            self.verstumme();
            return;
        };
        let doppelt = self.innen > self.fs;
        let n = if doppelt { WERTE } else { TAKT };

        if self.frisch {
            self.frisch = false;
            self.stereo = false;
            self.uhr = 0;
            s.leere();
            *s.ist = self.ziel;
            *s.lfo = [self.lfo[0].wert(), self.lfo[1].wert()];
            let anfang = self.stand(s.ist, s.lfo);
            *s.stand = anfang.wert;
            *s.lage = [
                anfang.lage[0],
                anfang.lage[1],
                anfang.stufe[0],
                anfang.stufe[1],
                anfang.stufe[2],
                anfang.stufe[3],
            ];
            // Auch ein Ton aus einer Stimme verteilt die übrigen schon: Kommen sie im laufenden Ton dazu, setzen sie sonst
            // gleichphasig ein, rund 8 dB zu laut. Die eine Stimme selbst beginnt in beiden Oszillatoren bei null.
            let allein = self.stimmen == 1;
            for (i, p) in s.phase.iter_mut().enumerate() {
                let null = i >= 2 * EINKLANG_MAX || (allein && i.is_multiple_of(EINKLANG_MAX));
                *p = f32::from_bits(if null {
                    0
                } else {
                    splitmix32(self.saat ^ (i as u32 + 1).wrapping_mul(0x9e37_79b1))
                });
            }
        }

        // Modulatoren einen Takt weiter.
        for (i, z) in s.ist.iter_mut().zip(&self.ziel) {
            let d = z - *i;
            *i = if d.abs() < 1.0e-5 {
                *z
            } else {
                *i + self.c_glatt * d
            };
        }
        self.ton += self.c_gleit * (self.ton_ziel - self.ton);
        (self.amp, self.stufe_amp) = self.h_amp.schritt(self.amp, self.stufe_amp);
        (self.bew, self.stufe_bew) = self.h_bew.schritt(self.bew, self.stufe_bew);
        for (ist, lfo) in s.lfo.iter_mut().zip(&mut self.lfo) {
            lfo.schritt();
            *ist += self.c_lfo * (lfo.wert() - *ist);
        }
        let klingt = self.stufe_amp != RUHE || s.stand[S_AMP] > 0.0;
        let mut alt = *s.stand;
        let neu = self.stand(s.ist, s.lfo);
        *s.stand = neu.wert;
        if core::mem::take(&mut self.umbau) {
            for ab in [S_BIEGUNG..S_SUB, S_TROCKEN..STAND] {
                alt[ab.clone()].copy_from_slice(&neu.wert[ab]);
            }
            s.vokal.fill(0.0);
        }

        // Klangquellen.
        let mut akku = [[0.0f32; 2]; WERTE + KANTE];
        for (a, k) in akku.iter_mut().zip(s.kante.as_chunks::<2>().0) {
            *a = *k;
        }
        let mut unten = [0.0f32; WERTE];
        if klingt {
            if !self.stereo && self.stimmen > 1 && (alt[S_BREITE] > 0.0 || neu.wert[S_BREITE] > 0.0)
            {
                self.stereo = true;
                s.verdopple();
            }
            self.oszillatoren(t, &mut s, &alt, &neu, &mut akku, n);
            self.unterton(t, &mut s, &alt, &neu, &mut unten, n);
            self.rausche(&alt, &neu.wert, &mut akku[..n]);
        }
        for (k, a) in s.kante.as_chunks_mut::<2>().0.iter_mut().zip(&akku[n..]) {
            *k = *a;
        }

        // Klangweg.
        let mut signal = [[0.0f32; 2]; WERTE];
        signal[..n].copy_from_slice(&akku[..n]);
        let staende = (&alt, &neu.wert);
        #[cfg(target_arch = "x86_64")]
        if t.avx2 {
            // SAFETY: `avx2` ist nur wahr, wenn `is_x86_feature_detected!` es beim Bau der Tafeln bestätigt hat.
            unsafe { self.weg_avx2(&mut s, &mut signal, &unten, staende, n) };
        } else {
            self.weg(&mut s, &mut signal, &unten, staende, n);
        }
        #[cfg(not(target_arch = "x86_64"))]
        self.weg(&mut s, &mut signal, &unten, staende, n);
        self.uhr = self.uhr.wrapping_add(n as u32);

        if self.stufe_amp == RUHE {
            self.rest = self.rest.saturating_sub(1);
            let (a, b) = (f32::from(self.rest) + 1.0, f32::from(self.rest));
            let teil = 1.0 / f32::from(REST_TAKTE);
            for (i, p) in s.puffer.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                let g = (a + (b - a) * (i + 1) as f32 * (1.0 / TAKT as f32)) * teil;
                p[0] *= g;
                p[1] *= g;
            }
        }
        if s.puffer.iter().all(|x| x.is_finite()) {
            self.stelle = 0;
        } else {
            self.verstumme();
        }
    }

    /// Alle Stimmen beider Oszillatoren.
    fn oszillatoren(
        &self,
        t: &Wellentafeln,
        s: &mut Speicher,
        alt: &[f32; STAND],
        neu: &Stand,
        akku: &mut [[f32; 2]; WERTE + KANTE],
        n: usize,
    ) {
        let bis = &neu.wert;
        let [lage_a, lage_b, stufe_a, stufe_b, _, stufe_m] = &mut *s.lage;
        let a = Lesung::neu(
            t,
            self.tafel[0],
            (lage_a, neu.lage[0]),
            (stufe_a, neu.stufe[0]),
            n,
        );
        let laut_b = alt[S_PEGEL + 1] > 0.0005 || bis[S_PEGEL + 1] > 0.0005;
        let laut_a = alt[S_PEGEL] > 0.0005 || bis[S_PEGEL] > 0.0005;
        // B und der Modulator lesen dieselbe Lage; der Modulator nur in groben Stufen.
        let mut lage_m = *lage_b;
        let b = Lesung::neu(
            t,
            self.tafel[1],
            (lage_b, neu.lage[1]),
            (stufe_b, neu.stufe[1]),
            n,
        );
        let m = (self.biegeart == FM).then(|| {
            let soll = (neu.lage[1], neu.stufe[3]);
            Lesung::neu(
                t,
                self.tafel[1],
                (&mut lage_m, soll.0),
                (stufe_m, soll.1),
                n,
            )
        });
        let biegung = Fahrt::<3>::neu(alt, bis, S_BIEGUNG, n);
        let versatz = if self.biegeart == SYNCHRON { VORAUS } else { 0 };
        let zahl = usize::from(self.stimmen).clamp(1, EINKLANG_MAX);
        let teil = TEIL[zahl - 1];
        let mut modulator = [V4::gleich(0.0); BLOECKE];
        for j in 0..zahl {
            let (d, ort) = (VERSATZ[zahl - 1][j], ORT[zahl - 1][j]);
            let zug = |osz: usize, d: f32, ort: f32| {
                let f = |s: &[f32; STAND]| {
                    let x = d * s[S_VERSTIMMUNG];
                    s[S_F + osz] * (1.0 + x * (1.0 + 0.5 * x))
                };
                let g = |s: &[f32; STAND]| {
                    let g = s[S_PEGEL + osz] * teil;
                    let x = 0.125 * ort * s[S_BREITE];
                    [
                        core::f32::consts::SQRT_2 * g * viertel(0.125 - x),
                        core::f32::consts::SQRT_2 * g * viertel(0.125 + x),
                    ]
                };
                let laut = g(alt);
                let ruht =
                    alt[S_PEGEL + osz] == bis[S_PEGEL + osz] && alt[S_BREITE] == bis[S_BREITE];
                let danach = if ruht { laut } else { g(bis) };
                Zug::neu([f(alt), f(bis)], [laut, danach], n)
            };
            let (za, zb) = (zug(0, d, ort), zug(1, -0.93 * d, -ort));
            let mut pa = s.phase[j].to_bits();
            let mut pb = s.phase[EINKLANG_MAX + j].to_bits();
            if let Some(m) = &m {
                let mut z = zb.vierer(pb);
                for (aus, g) in modulator.iter_mut().zip(&m.gewicht).take(n / 4) {
                    *aus = if m.zwei_stufen {
                        m.lies::<true>(g, z.phase)
                    } else {
                        m.lies::<false>(g, z.phase)
                    };
                    z.weiter();
                }
            }
            if laut_a {
                let ziel = &mut akku[..n];
                match (self.biegeart, a.zwei_stufen) {
                    (AUS, false) => gerade::<false>(ziel, &a, &mut pa, za),
                    (AUS, true) => gerade::<true>(ziel, &a, &mut pa, za),
                    (BIEGEN, false) => {
                        gebogen::<BIEGEN, false>(ziel, &a, &mut pa, za, &biegung, &modulator);
                    }
                    (BIEGEN, true) => {
                        gebogen::<BIEGEN, true>(ziel, &a, &mut pa, za, &biegung, &modulator);
                    }
                    (SPIEGELN, false) => {
                        gebogen::<SPIEGELN, false>(ziel, &a, &mut pa, za, &biegung, &modulator);
                    }
                    (SPIEGELN, true) => {
                        gebogen::<SPIEGELN, true>(ziel, &a, &mut pa, za, &biegung, &modulator);
                    }
                    (SYNCHRON, false) => {
                        synchron::<false>(akku, (&a, &t.kante), &mut pa, za, &biegung, n);
                    }
                    (SYNCHRON, true) => {
                        synchron::<true>(akku, (&a, &t.kante), &mut pa, za, &biegung, n);
                    }
                    (_, false) => gebogen::<FM, false>(ziel, &a, &mut pa, za, &biegung, &modulator),
                    (_, true) => gebogen::<FM, true>(ziel, &a, &mut pa, za, &biegung, &modulator),
                }
            } else {
                pa = za.danach(pa, n);
            }
            if laut_b {
                let ziel = &mut akku[versatz..versatz + n];
                if b.zwei_stufen {
                    gerade::<true>(ziel, &b, &mut pb, zb);
                } else {
                    gerade::<false>(ziel, &b, &mut pb, zb);
                }
            } else {
                pb = zb.danach(pb, n);
            }
            s.phase[j] = f32::from_bits(pa);
            s.phase[EINKLANG_MAX + j] = f32::from_bits(pb);
        }
    }

    /// Der Unterton: ein Sinus oder Rechteck eine oder zwei Oktaven unter A, immer in der Mitte.
    fn unterton(
        &self,
        t: &Wellentafeln,
        s: &mut Speicher,
        alt: &[f32; STAND],
        neu: &Stand,
        aus: &mut [f32; WERTE],
        n: usize,
    ) {
        let bis = &neu.wert;
        if alt[S_SUB] <= 0.0 && bis[S_SUB] <= 0.0 {
            return;
        }
        let teiler = if self.sub_art < 2 { 0.5 } else { 0.25 };
        let zug = Zug::neu(
            [alt[S_F] * teiler, bis[S_F] * teiler],
            [[alt[S_SUB]; 2], [bis[S_SUB]; 2]],
            n,
        );
        let phase = &mut s.phase[2 * EINKLANG_MAX];
        let mut z = zug.vierer(phase.to_bits());
        let bloecke = aus[..n].as_chunks_mut::<4>().0;
        if self.sub_art.is_multiple_of(2) {
            for aus in bloecke {
                let (sin, cos) = halber_winkel(z.phase);
                *aus = (V4::gleich(2.0) * sin * cos * z.g[0]).feld();
                z.weiter();
            }
        } else {
            // Das Rechteck ist Form 20 der Grundformen.
            let mut lage = 20.0;
            let l = Lesung::neu(t, 0, (&mut lage, 20.0), (&mut s.lage[4], neu.stufe[2]), n);
            for (aus, g) in bloecke.iter_mut().zip(&l.gewicht) {
                *aus = (z.g[0] * l.lies::<true>(g, z.phase)).feld();
                z.weiter();
            }
        }
        *phase = f32::from_bits(z.stand());
    }

    /// Rauschen in beide Seiten; rechts um die Breite verschieden.
    fn rausche(&mut self, alt: &[f32; STAND], neu: &[f32; STAND], aus: &mut [[f32; 2]]) {
        if alt[S_RAUSCHEN] <= 0.0 && neu[S_RAUSCHEN] <= 0.0 {
            return;
        }
        let mut g = Fahrt::<1>::neu(alt, neu, S_RAUSCHEN, aus.len());
        let mut x = self.rauschen;
        let mut naechste = || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as i32 as f32 * (1.0 / 2_147_483_648.0)
        };
        let breit = self.stereo;
        for aus in aus {
            let g = g.weiter()[0];
            let l = naechste();
            let r = if breit { naechste() } else { l };
            aus[0] += g * l;
            aus[1] += g * r;
        }
        self.rauschen = x;
    }

    /// Der Weg vom Rohklang bis in den Taktpuffer. Links und rechts rechnen nebeneinander; bei einem Ton in der Mitte sind
    /// beide gleich.
    #[inline(always)]
    fn weg(
        &self,
        s: &mut Speicher,
        x: &mut Signal,
        unten: &[f32; WERTE],
        (alt, neu): (&[f32; STAND], &[f32; STAND]),
        n: usize,
    ) {
        let mut vorne = Vorne {
            // Gleichanteil weg (10 Hz): Eine verbogene Form hat einen.
            c: V4::gleich(core::f32::consts::TAU * 10.0 / self.innen),
            mitte: V4::paar(s.einzeln[0], s.einzeln[1]),
            vorstufe: Saettigung::neu(
                Fahrt::neu(alt, neu, S_VORSTUFE, n),
                [s.einzeln[2], s.einzeln[3]],
            ),
            leiter: Leiter::neu(Fahrt::neu(alt, neu, S_LEITER, n), s.leiter),
        };
        let ein_zug = self.filter2 == 0;
        if !ein_zug {
            let x = &mut x[..n];
            let mut ein = [[0.0f32; 2]; WERTE];
            let neben = self.filter2 == KAMM_NEBEN || self.filter2 == VOKAL_NEBEN;
            for (x, ein) in x.iter_mut().zip(&mut ein) {
                let (davor, danach) = vorne.schritt(V4::paar(x[0], x[1]));
                *x = danach.als_paar();
                *ein = if neben { davor.als_paar() } else { *x };
            }
            self.zweites_filter(s, &ein[..n], x, (alt, neu));
        }
        let mut hinten = Hinten {
            pegel: Fahrt::neu(alt, neu, S_AMP, n),
            ausgang: Saettigung::neu(
                Fahrt::neu(alt, neu, S_AUSGANG, n),
                [s.einzeln[6], s.einzeln[7]],
            ),
        };
        let mut halbband: [V4; 5] =
            core::array::from_fn(|i| V4::paar(s.halbband[i], s.halbband[5 + i]));
        let mut gleich = V4::paar(s.einzeln[8], s.einzeln[9]);
        let c_gleich = V4::gleich(core::f32::consts::TAU * 8.0 / self.fs);
        let doppelt = n > TAKT;
        for (i, p) in s.puffer.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let mut y = if doppelt {
                // Zurück auf die Rate des Geräts.
                let j = 2 * i;
                let mut b = durch(&mut vorne, &mut hinten, ein_zug, &x[j], unten[j]);
                let mut a = durch(&mut vorne, &mut hinten, ein_zug, &x[j + 1], unten[j + 1]);
                let [h0, h1, h2, h3, h4] = &mut halbband;
                for (z, c) in [(h0, HALBBAND[0]), (h2, HALBBAND[2]), (h4, HALBBAND[4])] {
                    a = allpass_paar(z, c, a);
                }
                for (z, c) in [(h1, HALBBAND[1]), (h3, HALBBAND[3])] {
                    b = allpass_paar(z, c, b);
                }
                V4::gleich(0.5) * (a + b)
            } else {
                durch(&mut vorne, &mut hinten, ein_zug, &x[i], unten[i])
            };
            if self.stereo {
                // Unter 130 Hz steht der Ton in der Mitte.
                let [l, r] = y.als_paar();
                let (m, mut d) = (0.5 * (l + r), 0.5 * (l - r));
                for z in s.seite.iter_mut() {
                    *z += self.c_seite * (d - *z);
                    d -= *z;
                }
                y = V4::paar(m + d, m - d);
            }
            gleich = gleich + c_gleich * (y - gleich);
            *p = ((y - gleich) * V4::gleich(AUSGANG)).als_paar();
        }

        for (z, v) in s.einzeln.as_chunks_mut::<2>().0.iter_mut().zip([
            Some(vorne.mitte),
            Some(vorne.vorstufe.v),
            None,
            Some(hinten.ausgang.v),
            Some(gleich),
        ]) {
            if let Some(v) = v {
                *z = v.als_paar();
            }
        }
        for (i, v) in vorne.leiter.s.into_iter().enumerate() {
            [s.leiter[i], s.leiter[4 + i]] = v.als_paar();
        }
        for (i, v) in halbband.into_iter().enumerate() {
            [s.halbband[i], s.halbband[5 + i]] = v.als_paar();
        }
        for z in s
            .einzeln
            .iter_mut()
            .chain(s.leiter.iter_mut())
            .chain(s.vokal.iter_mut())
            .chain(s.halbband.iter_mut())
            .chain(s.seite.iter_mut())
        {
            if z.abs() < 1.0e-15 {
                *z = 0.0;
            }
        }
    }

    /// [`Self::weg`] mit den Befehlen von AVX2: weniger Kopien, dieselbe Rechnung (kein FMA).
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    fn weg_avx2(
        &self,
        s: &mut Speicher,
        x: &mut Signal,
        unten: &[f32; WERTE],
        staende: (&[f32; STAND], &[f32; STAND]),
        n: usize,
    ) {
        self.weg(s, x, unten, staende, n);
    }

    /// Kamm- oder Vokalfilter über einen ganzen Takt: `x` wird zum trockenen Anteil, das Filter hört `ein` und legt dazu.
    #[inline(never)]
    fn zweites_filter(
        &self,
        s: &mut Speicher,
        ein: &[[f32; 2]],
        x: &mut [[f32; 2]],
        (alt, neu): (&[f32; STAND], &[f32; STAND]),
    ) {
        let n = x.len();
        let mut trocken = Fahrt::<1>::neu(alt, neu, S_TROCKEN, n);
        for x in x.iter_mut() {
            let g = trocken.weiter()[0];
            x[0] *= g;
            x[1] *= g;
        }
        if self.filter2 <= KAMM_NEBEN {
            let seiten = s.kamm.iter_mut().zip(&mut s.einzeln[4..6]);
            let weg = Fahrt::<3>::neu(alt, neu, S_F2, n);
            for (k, (ring, tiefpass)) in seiten.enumerate().take(1 + usize::from(self.stereo)) {
                kamm(k, ein, x, ring, tiefpass, self.uhr, weg);
            }
        } else if self.stereo {
            vokal::<2>(ein, x, s.vokal, Fahrt::<16>::neu(alt, neu, S_F2, n));
        } else {
            vokal::<1>(ein, x, s.vokal, Fahrt::<16>::neu(alt, neu, S_F2, n));
        }
        if !self.stereo {
            for x in x {
                x[1] = x[0];
            }
        }
    }
}

/// Ein Wert durch den Klangweg: in einem Zug von vorn bis hinten, sonst nur durch den Teil hinter dem zweiten Filter. Eine
/// Funktion und kein Abschluss: Den übersetzte der Übersetzer für sich, ohne die breiten Befehle, und riefe ihn je Wert.
#[inline(always)]
fn durch(vorne: &mut Vorne, hinten: &mut Hinten, ein_zug: bool, x: &[f32; 2], unten: f32) -> V4 {
    let x = V4::paar(x[0], x[1]);
    let x = if ein_zug { vorne.schritt(x).1 } else { x };
    begrenze_paar(hinten.schritt(x, unten))
}

/// Umläufe eines LFO je Musiktakt.
#[inline]
fn je_musiktakt(stufe: u8) -> f32 {
    LFO_JE_TAKT.get(usize::from(stufe)).copied().unwrap_or(0.0)
}

/// Welche Stufe der Pyramide bei höchstens `x` Obertönen gelesen wird; zwischen zwei Stufen der Anteil der gröberen.
/// Zwei Nachbarn unterscheiden sich nur in Obertönen über 19 kHz; darum genügt eine schmale Blende (ein Drittel Halbton
/// über dem Rand), und fast jeder Ton liest nur eine Stufe.
#[inline]
fn stufenlage(x: f32) -> f32 {
    const BLENDE: f32 = 48.0;
    for (l, h) in OBERTOENE.iter().enumerate() {
        let h = f32::from(*h);
        if x >= h {
            return l as f32 + (1.0 - (x / h - 1.0) * BLENDE).max(0.0);
        }
    }
    (STUFEN - 1) as f32
}

#[inline(always)]
pub(super) fn allpass(z: &mut f32, c: f32, x: f32) -> f32 {
    let y = c * x + *z;
    *z = x - c * y;
    y
}

/// [`allpass`] auf beiden Seiten.
#[inline(always)]
fn allpass_paar(z: &mut V4, c: f32, x: V4) -> V4 {
    let c = V4::gleich(c);
    let y = c * x + *z;
    *z = x - c * y;
    y
}

/// [`begrenze`] auf beiden Seiten.
#[inline(always)]
fn begrenze_paar(x: V4) -> V4 {
    if x.begrenzt(FREI).paar_gleich(x) {
        x
    } else {
        let [l, r] = x.als_paar();
        V4::paar(begrenze(l), begrenze(r))
    }
}

/// [`weich_gemittelt`] auf beiden Seiten.
#[cold]
#[inline(never)]
fn weich_gemittelt_paar(u: V4, v: V4) -> V4 {
    let ([ul, ur], [vl, vr]) = (u.als_paar(), v.als_paar());
    V4::paar(weich_gemittelt(ul, vl), weich_gemittelt(ur, vr))
}

/// Vorstufe und Ausgang: die weiche Kennlinie, gemittelt zwischen zwei Werten.
struct Saettigung {
    /// Ohne nassen Anteil geht der Klang den ganzen Takt unberührt hindurch.
    an: bool,
    /// Verstärkung davor, nasser und trockener Anteil.
    b: Fahrt<3>,
    /// Der letzte ausgesteuerte Wert, auf das Knie begrenzt, dessen Quadrat und ob er innerhalb liegt.
    v: V4,
    c: V4,
    q: V4,
    innen: bool,
}

impl Saettigung {
    #[inline(always)]
    fn neu(b: Fahrt<3>, [l, r]: [f32; 2]) -> Self {
        let v = V4::paar(l, r);
        let c = v.begrenzt(KNIE);
        Self {
            an: b.wert[1] != 0.0 || b.schritt[1] != 0.0,
            b,
            v,
            c,
            q: c * c,
            innen: c.paar_gleich(v),
        }
    }

    #[inline(always)]
    fn schritt(&mut self, x: V4) -> V4 {
        if !self.an {
            self.v = V4::gleich(0.5) * x;
            return x;
        }
        let [vor, nass, trocken] = self.b.weiter().map(V4::gleich);
        let u = vor * x;
        let c = u.begrenzt(KNIE);
        let (q, innen) = (c * c, c.paar_gleich(u));
        // Innerhalb des Knies bleibt von `weich_gemittelt` nur ein Polynom, und das ist fast immer so.
        let geformt = if innen && self.innen {
            (self.c + c) * (V4::gleich(0.5) - (self.q + q) * V4::gleich(1.0 / 27.0))
        } else {
            weich_gemittelt_paar(u, self.v)
        };
        (self.v, self.c, self.q, self.innen) = (u, c, q, innen);
        trocken * x + nass * geformt
    }
}

/// Das Leiterfilter: vier Einpole in Trapezform, die Rückführung ohne Verzögerung gelöst, der Eingang der Schleife weich
/// gesättigt.
struct Leiter {
    /// G, Rückkopplung, Nenner, fünf Abgriffe.
    b: Fahrt<8>,
    s: [V4; 4],
}

impl Leiter {
    #[inline(always)]
    fn neu(b: Fahrt<8>, z: &[f32; 8]) -> Self {
        Self {
            b,
            s: core::array::from_fn(|i| V4::paar(z[i], z[4 + i])),
        }
    }

    #[inline(always)]
    fn schritt(&mut self, x: V4) -> V4 {
        let [g, rueck, nenner, a0, a1, a2, a3, a4] = self.b.weiter().map(V4::gleich);
        let [s0, s1, s2, s3] = self.s;
        let h = V4::gleich(1.0) - g;
        let g2 = g * g;
        let ein = V4::gleich(LEITER_EIN) * x;
        let rest = h * (g2 * (g * s0 + s1) + g * s2 + s3);
        let c = (ein - rueck * (g2 * g2 * ein + rest) * nenner).begrenzt(KNIE);
        let u = c - V4::gleich(4.0 / 27.0) * c * c * c;
        let y1 = g * u + h * s0;
        let y2 = g * y1 + h * s1;
        let y3 = g * y2 + h * s2;
        let y4 = g * y3 + h * s3;
        let zwei = V4::gleich(2.0);
        self.s = [
            zwei * y1 - s0,
            zwei * y2 - s1,
            zwei * y3 - s2,
            zwei * y4 - s3,
        ];
        a0 * u + a1 * y1 + a2 * y2 + a3 * y3 + a4 * y4
    }
}

/// Der Klangweg vor dem zweiten Filter.
struct Vorne {
    c: V4,
    mitte: V4,
    vorstufe: Saettigung,
    leiter: Leiter,
}

impl Vorne {
    /// Der Wert hinter der Vorstufe und der hinter der Leiter.
    #[inline(always)]
    fn schritt(&mut self, x: V4) -> (V4, V4) {
        self.mitte = self.mitte + self.c * (x - self.mitte);
        let davor = self.vorstufe.schritt(x - self.mitte);
        (davor, self.leiter.schritt(davor))
    }
}

/// Der Klangweg dahinter: Unterton dazu, Verstärker, Ausgangssättigung.
struct Hinten {
    pegel: Fahrt<1>,
    ausgang: Saettigung,
}

impl Hinten {
    #[inline(always)]
    fn schritt(&mut self, x: V4, unten: f32) -> V4 {
        let [pegel] = self.pegel.weiter();
        self.ausgang
            .schritt((x + V4::gleich(unten)) * V4::gleich(pegel))
    }
}

/// Der Kamm auf einer Seite: eine Leitung, auf den Ton gestimmt, mit Tiefpass in der Rückführung. Liest zwischen vier
/// Werten (Lagrange, in der Mitte nie über eins, darum stabil). `b`: Länge, Rückführung, Pegel.
#[inline]
fn kamm(
    k: usize,
    ein: &[[f32; 2]],
    aus: &mut [[f32; 2]],
    ring: &mut [f32; RING],
    tiefpass: &mut f32,
    uhr: u32,
    mut b: Fahrt<3>,
) {
    const MASKE: u32 = RING as u32 - 1;
    for (i, (ein, aus)) in ein.iter().zip(aus).enumerate() {
        let uhr = uhr.wrapping_add(i as u32);
        let [laenge, rueck, pegel] = b.weiter();
        let ganz = laenge as u32;
        let t = laenge - ganz as f32;
        let v = if uhr > ganz + 2 {
            let p = |d: u32| ring[(uhr.wrapping_sub(ganz.wrapping_add(d)) & MASKE) as usize];
            let (a, b, c, d) = (p(u32::MAX), p(0), p(1), p(2));
            let (m, q, r) = (t - 1.0, t - 2.0, t + 1.0);
            a * (-t * m * q * (1.0 / 6.0))
                + b * (r * m * q * 0.5)
                + c * (-r * t * q * 0.5)
                + d * (r * t * m * (1.0 / 6.0))
        } else {
            0.0
        };
        *tiefpass += KAMM_TIEFPASS * (v - *tiefpass);
        // Die kleine Zahl hin und zurück macht aus einem subnormalen Rest eine Null.
        let y = (ein[k & 1] + rueck * *tiefpass + 1.0e-18) - 1.0e-18;
        ring[(uhr & MASKE) as usize] = y;
        aus[k & 1] += pegel * y;
    }
}

/// Vier Bandpässe auf den Resonanzen eines Vokals. `b`: drei Beiwerte des Zustandsfilters und der Pegel, je vierfach.
#[inline]
fn vokal<const K: usize>(
    ein: &[[f32; 2]],
    aus: &mut [[f32; 2]],
    z: &mut [f32; 16],
    mut b: Fahrt<16>,
) {
    for (ein, aus) in ein.iter().zip(aus) {
        let b = b.weiter();
        for k in 0..K {
            let z = &mut z[8 * k..8 * k + 8];
            let mut y = 0.0;
            for j in 0..4 {
                let (ic1, ic2) = (z[j], z[4 + j]);
                let v3 = ein[k] - ic2;
                let v1 = b[j] * ic1 + b[4 + j] * v3;
                let v2 = ic2 + b[4 + j] * ic1 + b[8 + j] * v3;
                z[j] = 2.0 * v1 - ic1;
                z[4 + j] = 2.0 * v2 - ic2;
                y += b[12 + j] * v1;
            }
            aus[k] += y;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eine Folge scheinbar zufälliger Zahlen von −1 bis 1.
    struct Wuerfel(u32);

    impl Wuerfel {
        fn wirf(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            self.0 as i32 as f32 * (1.0 / 2_147_483_648.0)
        }

        /// Von 0 bis `bis`.
        #[cfg(target_arch = "x86_64")]
        fn wert(&mut self, bis: f32) -> f32 {
            (0.5 + 0.5 * self.wirf()) * bis
        }
    }

    /// Eine Sättigungsstufe auf einer Seite, Wert für Wert: der Maßstab für [`Saettigung`].
    fn saettige(x: &mut [f32], v: &mut f32, mut b: Fahrt<3>) {
        if b.wert[1] == 0.0 && b.schritt[1] == 0.0 {
            *v = 0.5 * x.last().unwrap();
            return;
        }
        for x in x {
            let [vor, nass, trocken] = b.weiter();
            let u = vor * *x;
            *x = trocken * *x + nass * weich_gemittelt(u, *v);
            *v = u;
        }
    }

    /// Das Leiterfilter auf einer Seite, Wert für Wert: der Maßstab für [`Leiter`].
    fn leiter(x: &mut [f32], s: &mut [f32; 4], mut b: Fahrt<8>) {
        for x in x {
            let [g, rueck, nenner, a0, a1, a2, a3, a4] = b.weiter();
            let h = 1.0 - g;
            let g2 = g * g;
            let ein = LEITER_EIN * *x;
            let rest = h * (g2 * (g * s[0] + s[1]) + g * s[2] + s[3]);
            let u = weich(ein - rueck * (g2 * g2 * ein + rest) * nenner);
            let mut y = [u; 5];
            for i in 0..4 {
                y[i + 1] = g * y[i] + h * s[i];
                s[i] = 2.0 * y[i + 1] - s[i];
            }
            *x = a0 * u + a1 * y[1] + a2 * y[2] + a3 * y[3] + a4 * y[4];
        }
    }

    /// Beide Seiten nebeneinander klingen wie jede für sich, Bit für Bit: Vorstufe und Leiter über viele Takte, von leise
    /// bis weit über das Knie, mit fahrender Ecke und einer Resonanz, die von selbst schwingt. Kontrolle: Das Knie
    /// kommt vor, und um einen Wert verschoben stimmt kaum noch etwas.
    #[test]
    fn beide_seiten_klingen_wie_jede_fuer_sich() {
        let mut w = Wuerfel(1);
        let (mut jenseits, mut verschoben) = (0, 0);
        for db in [0.0f32, 2.0, 12.0, 30.0] {
            let staende =
                [(db, 0.003f32, 0.6f32), (0.8 * db, 0.35, RESONANZ_MAX)].map(|(db, g, k)| {
                    let mut s = [0.0f32; STAND];
                    s[S_VORSTUFE..S_VORSTUFE + 3].copy_from_slice(&saettiger(db));
                    s[S_LEITER..S_LEITER + 8].copy_from_slice(&[
                        g,
                        k,
                        1.0 / (1.0 + k * g * g * g * g),
                        0.3,
                        -1.0,
                        2.0,
                        0.5,
                        1.0,
                    ]);
                    s
                });
            let (mut v, mut s) = ([0.0f32; 2], [0.0f32; 8]);
            let (mut v_soll, mut s_soll) = ([0.0f32; 2], [[0.0f32; 4]; 2]);
            for takt in 0..60 {
                let (alt, neu) = (&staende[takt % 2], &staende[(takt + 1) % 2]);
                let vorstufe = Fahrt::<3>::neu(alt, neu, S_VORSTUFE, WERTE);
                let weg = Fahrt::<8>::neu(alt, neu, S_LEITER, WERTE);
                let laut = [0.05, 1.0, 6.0][takt % 3];
                let x: [[f32; 2]; WERTE] =
                    core::array::from_fn(|_| [w.wirf() * laut, w.wirf() * laut]);
                let mut stufe = Saettigung::neu(vorstufe, v);
                let mut filter = Leiter::neu(weg, &s);
                let ist = x.map(|[l, r]| filter.schritt(stufe.schritt(V4::paar(l, r))).als_paar());
                v = stufe.v.als_paar();
                for (i, z) in filter.s.into_iter().enumerate() {
                    [s[i], s[4 + i]] = z.als_paar();
                }
                for k in 0..2 {
                    let mut soll = x.map(|x| x[k]);
                    let davor = v_soll[k];
                    saettige(&mut soll, &mut v_soll[k], vorstufe);
                    jenseits += u32::from(davor.abs() > KNIE);
                    leiter(&mut soll, &mut s_soll[k], weg);
                    for n in 0..WERTE {
                        assert_eq!(
                            ist[n][k].to_bits(),
                            soll[n].to_bits(),
                            "{db} dB, Takt {takt}, Wert {n}, Seite {k}: {} statt {}",
                            ist[n][k],
                            soll[n]
                        );
                        verschoben += u32::from(ist[(n + 1) % WERTE][k] != soll[n]);
                    }
                    assert_eq!(v[k].to_bits(), v_soll[k].to_bits());
                }
            }
        }
        assert!(
            jenseits > 20 && verschoben > 10_000,
            "Kontrolle: {jenseits}, {verschoben}"
        );
    }

    /// Acht Werte je Befehl ändern kein Bit: dieselbe Stimme mit und ohne AVX2, in jeder Tafel, Lage und Stufe, mit
    /// fahrenden Phasen und Pegeln. Ohne AVX2 rechnen beide denselben Weg.
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn breite_register_aendern_kein_bit() {
        let t = tafeln::tafeln();
        let mut w = Wuerfel(7);
        for runde in 0..400u32 {
            let n = if runde % 3 == 0 { TAKT } else { WERTE };
            let mut lage = w.wert((FORMEN - 1) as f32);
            let mut stufe = w.wert((STUFEN - 1) as f32);
            let (lage_soll, stufe_soll) = (lage + w.wirf(), stufe + w.wirf());
            let mut l = Lesung::neu(
                t,
                (runde % tafeln::TAFELN as u32) as u8,
                (&mut lage, lage_soll),
                (&mut stufe, stufe_soll),
                n,
            );
            let zug = Zug::neu(
                [w.wert(0.2), w.wert(0.2)],
                [[w.wirf(), w.wirf()], [w.wirf(), w.wirf()]],
                n,
            );
            let anfang = splitmix32(runde);
            let breit = l.avx2;
            let [a, b] = [breit, false].map(|avx2| {
                l.avx2 = avx2;
                let mut aus = [[0.25f32; 2]; WERTE];
                let mut phase = anfang;
                gerade::<true>(&mut aus[..n], &l, &mut phase, zug);
                gerade::<false>(&mut aus[..n], &l, &mut phase, zug);
                (aus.map(|x| x.map(f32::to_bits)), phase)
            });
            assert_eq!(a, b, "Runde {runde}");
        }
    }
}
