//! Styx: das Gerät für Übergänge. Drei Klangmodelle, je eine Gerätestimme:
//!
//! - [`Rauschfahrt`] (`fxsweep`; Rollen `riser`, `down`, `sweep`): zwei unabhängige Rauschquellen (Mitte, Seite) →
//!   Farbe (weiß bis rosa) → SVF-Tief-, Band- oder Hochpass, dessen Eckfrequenz fährt → Tiefenschnitt → Pegel
//!   (Fahrt, Einsatz, Puls, Fahne) → Sättigung je Mitte und Seite.
//! - [`Tonfahrt`] (`fxtone`; Rollen `tonriser`, `drop`): drei Stimmen (Mitte und zwei verstimmte Seitenstimmen),
//!   Sinus bis Säge, gleiten von `tone.startSemitones` zur gespielten Note → Sättigung → SVF-Tiefpass → Tiefenschnitt
//!   → Pegel.
//! - [`Einschlag`] (`fximpact`; Rolle `impact`): Sub-Sinus mit Tonfall, der genau auf der Note landet, Körper eine
//!   Oktave darüber, Klick über 1 kHz, dazu eine Rauschfahne, deren Tiefpass zugeht.

use core::f32::consts::PI;

use super::bausteine::{Rauschen, abklingfaktor, splitmix32};
use super::elysion::saege4;
use super::trommeln::Werte;
use super::{Innen, Takt};

// Indizes der Tafel `fxsweep` (Rauschfahrt). Die Position ist der Index im Werteblock.
pub const RF_DAUER: usize = 0;
pub const RF_KURVE: usize = 1;
pub const RF_FORM: usize = 2;
pub const RF_FARBE: usize = 3;
pub const RF_FILTERART: usize = 4;
pub const RF_FILTER_START: usize = 5;
pub const RF_FILTER_ENDE: usize = 6;
pub const RF_RESONANZ: usize = 7;
pub const RF_TONFOLGE: usize = 8;
pub const RF_TIEFENSCHNITT: usize = 9;
pub const RF_PEGEL_START: usize = 10;
pub const RF_PEGEL_ENDE: usize = 11;
pub const RF_EINSATZ: usize = 12;
pub const RF_FAHNE: usize = 13;
pub const RF_FAHNE_DUNKEL: usize = 14;
pub const RF_PULS_START: usize = 15;
pub const RF_PULS_ENDE: usize = 16;
pub const RF_PULS: usize = 17;
pub const RF_BREITE: usize = 18;
pub const RF_ANSCHLAG: usize = 19;
pub const RF_SAETTIGUNG: usize = 20;
pub const RF_HAND: usize = 21;
pub const RF_DAUER_TAKTE: usize = 22;
pub const RF_PULS_TEILUNG_START: usize = 23;
pub const RF_PULS_TEILUNG_ENDE: usize = 24;

// Indizes der Tafel `fxtone` (Tonfahrt).
pub const TF_DAUER: usize = 0;
pub const TF_KURVE: usize = 1;
pub const TF_START_HT: usize = 2;
pub const TF_WELLE: usize = 3;
pub const TF_STIMMEN: usize = 4;
pub const TF_VERSTIMMUNG: usize = 5;
pub const TF_FILTER_START: usize = 6;
pub const TF_FILTER_ENDE: usize = 7;
pub const TF_RESONANZ: usize = 8;
pub const TF_TIEFENSCHNITT: usize = 9;
pub const TF_PEGEL_START: usize = 10;
pub const TF_PEGEL_ENDE: usize = 11;
pub const TF_EINSATZ: usize = 12;
pub const TF_FAHNE: usize = 13;
pub const TF_FAHNE_DUNKEL: usize = 14;
pub const TF_PULS_START: usize = 15;
pub const TF_PULS_ENDE: usize = 16;
pub const TF_PULS: usize = 17;
pub const TF_BREITE: usize = 18;
pub const TF_ANSCHLAG: usize = 19;
pub const TF_SAETTIGUNG: usize = 20;
pub const TF_HAND: usize = 21;
pub const TF_DAUER_TAKTE: usize = 22;
pub const TF_PULS_TEILUNG_START: usize = 23;
pub const TF_PULS_TEILUNG_ENDE: usize = 24;

const DAUER_TAKTE: [f32; 8] = [0.0, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0];
/// Pulse je Takt je Stufe von `mod.divStart` und `mod.divEnd`: ganze, halbe, Viertel, Achtel, Achteltriole,
/// Sechzehntel, Sechzehnteltriole, Zweiunddreißigstel.
const PULSE_JE_TAKT: [f32; 9] = [0.0, 1.0, 2.0, 4.0, 8.0, 12.0, 16.0, 24.0, 32.0];
/// Hub der Hand: Oktaven am Filter der Rauschfahrt, Oktaven an der Tonfahrt.
const HAND_RAUSCH_OKT: f32 = 4.0;
const HAND_TON_OKT: f32 = 2.0;
/// Anteil des Wegs, den die Dämpfung je Kontrolltakt (16 Frames) zu einer neuen Resonanz geht (rund 1,2 ms bei 48 kHz).
const K_ANTEIL: f32 = 0.25;

// Indizes der Tafel `fximpact` (Einschlag).
pub const ES_FAHNE: usize = 0;
pub const ES_KURVE: usize = 1;
pub const ES_SCHLAG: usize = 2;
pub const ES_TONFALL: usize = 3;
pub const ES_TONFALL_ZEIT: usize = 4;
pub const ES_ABKLINGEN: usize = 5;
pub const ES_KOERPER: usize = 6;
pub const ES_KLICK: usize = 7;
pub const ES_SAETTIGUNG: usize = 8;
pub const ES_RAUSCHEN: usize = 9;
pub const ES_FARBE: usize = 10;
pub const ES_FAHNE_EINSATZ: usize = 11;
pub const ES_FILTER_START: usize = 12;
pub const ES_FILTER_ENDE: usize = 13;
pub const ES_RESONANZ: usize = 14;
pub const ES_TIEFENSCHNITT: usize = 15;
pub const ES_BREITE: usize = 16;
pub const ES_ANSCHLAG: usize = 17;

/// Kontrolltakt: alle 16 Frames (Maske auf den Zähler der Note).
const TAKT: u32 = 16;
const TAKT_MASKE: u32 = TAKT - 1;
const TAKT_F: f32 = TAKT as f32;
/// Unter diesem Pegel endet eine Hüllkurve (−100 dBFS) und wird exakt 0.
const SCHWELLE: f32 = 1.0e-5;
/// log2(10)/20: dB in den Exponenten zur Basis 2.
const DB_ZU_LOG2: f32 = 0.166_096_4;
/// log2(24): die Güte läuft von 0,5 (Resonanz 0) bis 12 (Resonanz 1), `Q = 0,5 · 24^r`.
const LOG2_24: f32 = 4.584_963;
/// Güteausgleich: Der Abgriff mal `0,8409/√Q` hält die Rauschleistung von Tief- und Bandpass bei jeder Güte gleich.
const GUETE_AUSGLEICH: f32 = 0.840_896_4;
/// Die Seite wird unter 200 Hz hochgepasst (Mono-Tiefen).
const SEITE_TIEFENSCHNITT_HZ: f32 = 200.0;
/// Einsatz des Subs im Einschlag.
const SUB_EINSATZ_S: f32 = 0.0015;
const KLICK_T60_S: f64 = 0.012;
const KLICK_HZ: f32 = 1_000.0;
/// Der Tonfall des Subs landet nach vier Zeitkonstanten genau auf der Note: `x = (e^(−t/τ) − e^(−4))/(1 − e^(−4))`.
const TONFALL_ENDE: f32 = 4.0;
const E_HOCH_MINUS_4: f32 = 0.018_315_64;
/// Startphasen von Mitte und Seitenstimmen der Tonfahrt: klein und ungleich. Bei 1/3 und 2/3 löschten sich die
/// Grundtöne der drei Stimmen zu Beginn zu einem Drittel aus, bis die Verstimmung sie auseinanderzöge.
const SEITEN_START: [f32; 3] = [0.0, 0.11, 0.23];
/// Seitenstimmen der Tonfahrt werden zwischen 0,40 und 0,45 · Fs ausgeblendet.
const D_VOLL: f32 = 0.40;
const D_AUS: f32 = 0.45;

/// Bezugspegel der Sättigung in der Rauschfahrt (siehe [`saettigung`]).
const RAUSCH_BEZUG: f32 = 0.25;
/// Exponent des Güteausgleichs `e = a + b·Farbe` je Filterart (Tiefpass, Bandpass, Hochpass): je Farbe 0 / 0,7
/// / 1 der beste Wert über 1 und 4 kHz, dann eine Gerade.
const AUSGLEICH: [(f32, f32); 3] = [(1.11, -0.22), (1.08, 0.08), (0.35, 0.30)];

/// Ausgangspegel der Modelle.
const PEGEL_RAUSCH: f32 = 0.665;
const PEGEL_TON: f32 = 0.6;
const PEGEL_SCHLAG: f32 = 0.5;
const PEGEL_FAHNE: f32 = 0.42;
const PEGEL_KLICK: f32 = 0.5;

// Stufen einer Fahrt.
const RUHE: u8 = 0;
const KLINGT: u8 = 1;
const FAHNE: u8 = 2;

// Filterarten der Rauschfahrt.
const TIEFPASS: u8 = 0;
const BANDPASS: u8 = 1;
const HOCHPASS: u8 = 2;

/// Sättigung `x·(27 + x²)/(27 + 9x²)`: eine rationale Näherung von tanh, die bei |x| = 3 mit Steigung 0 genau ±1
/// erreicht und darüber dort bleibt.
#[inline]
fn sat(x: f32) -> f32 {
    if x >= 3.0 {
        1.0
    } else if x <= -3.0 {
        -1.0
    } else {
        let x2 = x * x;
        x * (27.0 + x2) / (27.0 + 9.0 * x2)
    }
}

/// Sättigung mit Vorverstärkung `k = 10^(dB/20)`, unverändert bei `x = bezug`: `y = sat(k·x)·bezug/sat(k·bezug)`; gibt
/// `(k, bezug/sat(k·bezug))`. Mit `bezug = 1` bleibt die Vollaussteuerung, und die Spitze ist begrenzt. Die
/// Rauschfahrt sättigt hinter dem Pegel, wo das Rauschen um −15 dBFS liegt: Dort hübe `bezug = 1` jeden leisen Anteil
/// um k (6 dB bei 6 dB), darum nimmt sie [`RAUSCH_BEZUG`].
fn saettigung(db: f32, bezug: f32) -> (f32, f32) {
    if db <= 0.0 || !db.is_finite() {
        return (0.0, 1.0);
    }
    let k = (db * DB_ZU_LOG2).exp2();
    (k, bezug / sat(k * bezug))
}

/// Der Güteausgleich `(0,8409/√Q)^e`. In der Rechnung für weißes Rauschen ohne Tiefenschnitt (`e = 1`) hält er die
/// Rauschleistung von Tief- und Bandpass bei jeder Güte gleich; farbiges Rauschen trägt im Tiefpass mehr Leistung
/// unter der Eckfrequenz (der Ausgleich wäre zu stark) und im breiten Bandpass weniger (zu schwach), der Hochpass
/// trägt seinen ganzen Durchlass über `fc`. Darum hat jede Filterart ihren Exponenten, der der Farbe folgt.
fn guete_ausgleich(q: f32, modus: u8, farbe: f32) -> f32 {
    let (a, b) = AUSGLEICH[usize::from(modus.min(HOCHPASS))];
    let e = a + b * farbe.clamp(0.0, 1.0);
    (e * (GUETE_AUSGLEICH / q.sqrt()).log2()).exp2()
}

/// Die Bias-Kurve `q = p/(1 + s·(1 − p))`; `q(0,5) = b`.
#[inline]
fn kurve(p: f32, s: f32) -> f32 {
    p / (1.0 + s * (1.0 - p))
}

/// `s = 1/b − 2` mit `b = 0,5 − 0,4·c`: Bei c > 0 ist zur halben Zeit weniger als die Hälfte geschafft.
fn bias_s(c: f32) -> f32 {
    let b = 0.5 - 0.4 * c.clamp(-1.0, 1.0);
    1.0 / b - 2.0
}

#[inline]
fn smoothstep(x: f32) -> f32 {
    x * x * (3.0 - 2.0 * x)
}

/// Pegel (dB) und Helligkeit (Oktaven) aus dem Anschlag: `I = v/127`, −24 dB und −2 Oktaven mal `(1 − I)·Menge`.
fn anschlag_wirkung(velocity: u8, menge: f32) -> (f32, f32) {
    let i = f32::from(velocity.clamp(1, 127)) / 127.0;
    let rest = (1.0 - i) * menge.clamp(0.0, 1.0);
    (-24.0 * rest, -2.0 * rest)
}

/// Der Eintrag einer Stufentafel zu einem Reglerwert.
fn aus_stufe(tafel: &[f32], wert: f32) -> f32 {
    let i = if wert.is_finite() {
        wert.round().max(0.0) as usize
    } else {
        0
    };
    tafel.get(i).copied().unwrap_or(0.0)
}

/// Frames einer Zeit in Sekunden, mindestens 1.
fn frames(fs: f32, sekunden: f32) -> u32 {
    (f64::from(sekunden) * f64::from(fs))
        .round()
        .clamp(1.0, f64::from(u32::MAX)) as u32
}

/// Die Filtergröße `g = tan(π·fc/Fs)` aus `log2 fc`, `fc` auf 20 Hz bis min(0,45·Fs, 20 kHz). Für `fc` `max` und `min`
/// statt `clamp`: Unter 44,4 Hz Abtastrate wären die Grenzen vertauscht, und `clamp` bräche mit einer Panik ab. Die
/// obere Grenze selbst hat feste, geordnete Grenzen (20 Hz bis 20 kHz), dort ist `clamp` ohne Panik (clippy).
#[inline]
fn g_aus(l: f32, fs: f32) -> f32 {
    let oben = (0.45 * fs).clamp(20.0, 20_000.0);
    let fc = l.exp2().max(20.0).min(oben);
    (PI * fc / fs).tan()
}

/// Der Faktor `G = g/(1 + g)` eines Einpols (TPT) bei `fc` (Grenzen wie [`g_aus`], ohne Panik).
fn einpol(fc: f32, fs: f32) -> f32 {
    let g = (PI * fc.max(20.0).min((0.45 * fs).max(20.0)) / fs).tan();
    g / (1.0 + g)
}

/// Der Versatz der Hand aus einem Reglerwert, auf ±`hub` Oktaven; nicht Endliches und Subnormales ist 0.
#[inline]
fn hand(wert: f32, hub: f32) -> f32 {
    if wert.is_normal() {
        wert.max(-hub).min(hub)
    } else {
        0.0
    }
}

/// Die Güte `Q = 0,5 · 24^Resonanz`.
fn guete(resonanz: f32) -> f32 {
    0.5 * (resonanz.clamp(0.0, 1.0) * LOG2_24).exp2()
}

/// Sinus von `2π·u` für `u` in [0, 1): Spiegelung auf [−π/2, π/2], Taylor bis x⁹ (Fehler unter 4·10⁻⁶).
#[inline]
fn sinus(u: f32) -> f32 {
    let v = if u < 0.25 {
        u
    } else if u < 0.75 {
        0.5 - u
    } else {
        u - 1.0
    };
    let x = v * (2.0 * PI);
    let x2 = x * x;
    x * (1.0
        + x2 * (-1.0 / 6.0 + x2 * (1.0 / 120.0 + x2 * (-1.0 / 5_040.0 + x2 * (1.0 / 362_880.0)))))
}

/// Schritt einer Phase in [0, 1).
#[inline]
fn weiter(phase: f32, d: f32) -> f32 {
    let p = phase + d;
    if p >= 1.0 { p - 1.0 } else { p }
}

/// Die Farbe des Rauschens: `y = (1 − c)·w + c·γ·P(w)`. `P` sind zwei Pol-Nullstellen-Glieder erster Ordnung in
/// geometrischer Folge (Prinzip „Spectral Tilt“): Pole bei 320 und 2560 Hz, Nullstellen je √8-fach darüber (905 und
/// 7241 Hz), bilinear mit Vorverzerrung je Eckfrequenz; `γ` setzt `|P|` bei 1 kHz auf 1.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Farbe {
    weiss: f32,
    rosa: f32,
    qz: [f32; 2],
    qp: [f32; 2],
}

impl Farbe {
    fn neu(fs: f32, farbe: f32) -> Self {
        let c = farbe.clamp(0.0, 1.0);
        let fs64 = f64::from(fs);
        let q = |f: f64| {
            let t = (core::f64::consts::PI * f.min(0.45 * fs64) / fs64).tan();
            (1.0 - t) / (1.0 + t)
        };
        let mut qz = [0.0f32; 2];
        let mut qp = [0.0f32; 2];
        // |P| bei 1 kHz, damit die Mischung dort die Lautstärke behält.
        let w = 2.0 * core::f64::consts::PI * 1_000.0 / fs64;
        let (s1, c1) = w.sin_cos();
        let mut betrag = 1.0f64;
        let mut pol = 320.0f64;
        for (p_k, z_k) in qp.iter_mut().zip(qz.iter_mut()) {
            let zp = q(pol);
            let zz = q(pol * 8.0f64.sqrt());
            *p_k = zp as f32;
            *z_k = zz as f32;
            // |1 − z·e^{−jw}| / |1 − p·e^{−jw}|
            let zaehler = (1.0 - zz * c1).hypot(zz * s1);
            let nenner = (1.0 - zp * c1).hypot(zp * s1);
            betrag *= zaehler / nenner;
            pol *= 8.0;
        }
        Self {
            weiss: 1.0 - c,
            rosa: (f64::from(c) / betrag) as f32,
            qz,
            qp,
        }
    }

    #[inline]
    fn schritt(&self, x: f32, z: &mut [f32; 2]) -> f32 {
        if self.rosa == 0.0 {
            return x;
        }
        let mut y = x;
        for ((z_k, &p_k), &q_k) in z.iter_mut().zip(&self.qp).zip(&self.qz) {
            let v = y + *z_k;
            *z_k = p_k * v - q_k * y;
            y = v;
        }
        self.weiss * x + self.rosa * y
    }
}

/// Zustandsvariablenfilter, trapezförmig integriert: `ic1`, `ic2`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Svf {
    ic1: f32,
    ic2: f32,
}

impl Svf {
    /// Ein Schritt; `a1 = 1/(1 + g(g + k))`, `a2 = g·a1`, `a3 = g·a2`.
    #[inline]
    fn schritt(&mut self, x: f32, a: [f32; 3], k: f32, modus: u8) -> f32 {
        let (v1, v2) = self.schritt_roh(x, a);
        svf_abgriff(modus, x, k, v1, v2)
    }

    /// Ein Schritt ohne Abgriff: `(v1, v2)` für [`svf_abgriff`].
    #[inline]
    fn schritt_roh(&mut self, x: f32, a: [f32; 3]) -> (f32, f32) {
        let v3 = x - self.ic2;
        let v1 = a[0] * self.ic1 + a[1] * v3;
        let v2 = self.ic2 + a[1] * self.ic1 + a[2] * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        (v1, v2)
    }

    fn saeubere(&mut self) {
        null_wenn_subnormal(&mut self.ic1);
        null_wenn_subnormal(&mut self.ic2);
    }
}

/// Der Abgriff des SVF je Filterart: Tiefpass `v2`, Bandpass `v1`, Hochpass `x − k·v1 − v2`.
#[inline]
fn svf_abgriff(modus: u8, x: f32, k: f32, v1: f32, v2: f32) -> f32 {
    match modus {
        TIEFPASS => v2,
        BANDPASS => v1,
        _ => x - k * v1 - v2,
    }
}

/// Die Dämpfung während des Einsatzes nach einem Neuanschlag in die klingende Instanz.
#[inline]
fn daempfung(alt: f32, k: f32, e: f32) -> f32 {
    if e >= 1.0 { k } else { alt + (k - alt) * e }
}

/// Die Koeffizienten des SVF zu `g` und `k`.
#[inline]
fn svf_koeffizienten(g: f32, k: f32) -> [f32; 3] {
    let a1 = 1.0 / (1.0 + g * (g + k));
    let a2 = g * a1;
    [a1, a2, g * a2]
}

/// Tiefenschnitt: `N` Einpol-Hochpässe (TPT) in Reihe, 6·N dB/Okt. Die Tonfahrt nimmt zwei je Seite (12 dB/Okt.);
/// Rauschen und Fahne nehmen in der Mitte drei und in der Seite fünf: Rosa Rauschen trägt viel Tiefe, und erst 18
/// dB/Okt. halten es unter 100 Hz 30 dB unter dem Ganzen; 30 dB/Okt. halten die Seite dort 40 dB unter dem Sub des
/// Einschlags und unter der Mitte des Risers.
#[inline]
fn tiefenschnitt<const N: usize>(z: &mut [f32; N], x: f32, g: f32) -> f32 {
    let mut h = x;
    for z_k in z.iter_mut() {
        let v = (h - *z_k) * g;
        let lp = v + *z_k;
        *z_k = lp + v;
        h -= lp;
    }
    h
}

#[inline]
fn null_wenn_subnormal(x: &mut f32) {
    if x.is_subnormal() {
        *x = 0.0;
    }
}

/// Die Glocke des Pulses `h(φ) = 16·φ²·(1 − φ)²`: 0 am Notenanfang, 1 im Offbeat, glatt an beiden Enden.
#[inline]
fn glocke(phi: f32) -> f32 {
    let u = phi * (1.0 - phi);
    16.0 * u * u
}

/// Was alle Fahrten teilen: Zeit, Bahn von Filter und Pegel, Einsatz, Puls, Fahne.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Fahrt {
    i: u32,
    /// Frames der Fahrt (mindestens 1).
    n: u32,
    /// Ohne Tempowechsel 0 und 0.
    i_ab: u32,
    p_ab: f32,
    stufe: u8,
    bogen: bool,
    l0: f32,
    dl: f32,
    p0: f32,
    dp: f32,
    /// Bias-Kurve ([`kurve`]).
    s: f32,
    /// log2 der Eckfrequenz am nächsten Kontrollpunkt; in der Fahne sinkt er.
    l_ziel: f32,
    /// Pegel der Fahrt, linear interpoliert.
    amp: f32,
    damp: f32,
    /// Pegel beim Anschlag (0 bei frischer Instanz) und `1/Frames des Einsatzes`.
    alt: f32,
    einsatz: f32,
    /// Der zuletzt ausgegebene Gesamtpegel.
    letzt: f32,
    /// Puls: Phase, Schritt, Tiefe, Start und Hub des Schritts.
    phi: f32,
    dphi: f32,
    tiefe: f32,
    r0: f32,
    dr: f32,
    /// Fahne: Faktor je Frame und Absinken des Filters je Kontrollpunkt (Oktaven).
    r_fahne: f32,
    dunkel: f32,
    /// Filtergröße, linear interpoliert.
    g: f32,
    dg: f32,
    /// Der Versatz der Hand in Oktaven, über der ganzen Fahrt.
    hand: f32,
    /// Was der Anschlag zur Eckfrequenz gibt (Tonfolge, Helligkeit), damit ein neuer Start oder ein neues Ende dieselbe
    /// Rechnung bekommt wie am Anschlag.
    versatz: [f32; 2],
    /// Der Anteil der Fahrt am letzten Kontrollpunkt.
    q: f32,
    /// Frames je Takt, mit denen Dauer und Puls gerechnet sind (0: ohne Tempo).
    takt: f32,
    /// [`DAUER_IM_TAKT`], [`START_IM_TAKT`], [`ENDE_IM_TAKT`].
    im_takt: u8,
}

/// Bits von `Fahrt::im_takt`: Was aus Takten gerechnet ist und einer Tempoänderung folgt.
const DAUER_IM_TAKT: u8 = 1;
const START_IM_TAKT: u8 = 2;
const ENDE_IM_TAKT: u8 = 4;
const PULS_RASTER: u8 = START_IM_TAKT | ENDE_IM_TAKT;

impl Fahrt {
    /// Liest Zeit, Kurve, Pegel, Einsatz, Puls und Fahne aus dem Werteblock; `idx` sind die Plätze dieser Tafel in
    /// der Reihenfolge Dauer, Kurve, Pegel Start, Pegel Ende, Einsatz, Fahne, Fahne dunkel, Puls Start, Puls Ende,
    /// Puls, Dauer in Takten, Teilung Start, Teilung Ende. `versatz` ist Tonfolge und Helligkeit des Anschlags, `hand`
    /// der Versatz der Hand in Oktaven, `takt` die Länge eines Takts in Frames (0: unbekannt). `pegel_log2` ist der log2 des festen Ausgangsfaktors (Ausgleich und Kalibrierung), `db_v` der Anschlag.
    #[allow(clippy::too_many_arguments)]
    fn beginne(
        &mut self,
        fs: f32,
        werte: &Werte,
        idx: [usize; 13],
        bogen: bool,
        l0: f32,
        dl: f32,
        versatz: [f32; 2],
        hand: f32,
        takt: f32,
        pegel_log2: f32,
        db_v: f32,
    ) {
        let [
            dauer,
            kurve_i,
            p_start,
            p_ende,
            einsatz,
            fahne,
            dunkel,
            puls_start,
            puls_ende,
            puls,
            dauer_takte,
            teilung_start,
            teilung_ende,
        ] = idx;
        let frisch = self.stufe == RUHE;
        self.alt = if frisch { 0.0 } else { self.letzt };
        self.i = 0;
        self.i_ab = 0;
        self.p_ab = 0.0;
        self.takt = takt;
        self.im_takt = 0;
        let takte = aus_stufe(&DAUER_TAKTE, werte[dauer_takte]);
        self.n = if takte > 0.0 && takt > 0.0 {
            self.im_takt |= DAUER_IM_TAKT;
            (f64::from(takte) * f64::from(takt))
                .round()
                .clamp(1.0, f64::from(u32::MAX)) as u32
        } else {
            frames(fs, werte[dauer])
        };
        self.versatz = versatz;
        self.hand = hand;
        self.q = 0.0;
        self.stufe = KLINGT;
        self.bogen = bogen;
        self.l0 = l0;
        self.dl = dl;
        self.p0 = (werte[p_start] + db_v) * DB_ZU_LOG2 + pegel_log2;
        self.dp = (werte[p_ende] - werte[p_start]) * DB_ZU_LOG2;
        self.s = bias_s(werte[kurve_i]);
        self.einsatz = 1.0 / (werte[einsatz] * fs).max(1.0);
        self.tiefe = werte[puls].clamp(0.0, 1.0);
        self.r0 = werte[puls_start] / fs;
        self.dr = (werte[puls_ende] - werte[puls_start]) / fs;
        let (start, ende) = (
            aus_stufe(&PULSE_JE_TAKT, werte[teilung_start]),
            aus_stufe(&PULSE_JE_TAKT, werte[teilung_ende]),
        );
        if takt > 0.0 && (start > 0.0 || ende > 0.0) {
            let mut bis = werte[puls_ende] / fs;
            if start > 0.0 {
                self.im_takt |= START_IM_TAKT;
                self.r0 = start / takt;
            }
            if ende > 0.0 {
                self.im_takt |= ENDE_IM_TAKT;
                bis = ende / takt;
            }
            self.dr = bis - self.r0;
        }
        self.phi = 0.0;
        let t60 = werte[fahne].max(0.001);
        self.r_fahne = abklingfaktor(f64::from(fs), f64::from(t60)) as f32;
        self.dunkel = werte[dunkel].max(0.0) * TAKT_F / (fs * t60);
        // Werte bei i = 0: q = 0, auch beim Bogen. Ein Neuanschlag in die klingende Instanz behält die Filtergröße:
        // Der Kontrolltakt bei i = 0 führt sie in 16 Frames auf die neue Bahn, statt sie springen zu lassen.
        self.amp = self.p0.exp2();
        self.damp = 0.0;
        self.dphi = self.r0;
        self.l_ziel = l0;
        if frisch {
            self.g = g_aus(l0 + self.hand, fs);
        }
        self.dg = 0.0;
    }

    /// Eine neue Bahn des Filters in die laufende Fahrt (Start und Ende aus der Hand oder einer Reglerfahrt). In der
    /// Fahne verschiebt sich die Lage um denselben Abstand. Dieselben Werte ändern kein Bit.
    fn neue_bahn(&mut self, l0: f32, dl: f32) {
        if l0 == self.l0 && dl == self.dl {
            return;
        }
        if self.stufe == FAHNE {
            self.l_ziel += (l0 + dl * self.q) - (self.l0 + self.dl * self.q);
        }
        self.l0 = l0;
        self.dl = dl;
    }

    /// Ein anderes Tempo in die laufende Fahrt: Was aus Takten gerechnet ist, streckt sich mit; die Fahrt landet weiter auf
    /// ihrem Takt. Ohne Taktbezug ändert sich nichts.
    fn tempo(&mut self, takt: f32) {
        if self.takt <= 0.0 || takt <= 0.0 || takt == self.takt || !takt.is_finite() {
            return;
        }
        let mal = takt / self.takt;
        self.takt = takt;
        if self.im_takt & DAUER_IM_TAKT != 0 && self.n > self.i {
            let rest = f64::from(self.n - self.i) * f64::from(mal);
            self.p_ab = self.lage(self.i);
            self.i_ab = self.i;
            self.n = self.i.saturating_add(rest.round().clamp(1.0, 4.0e9) as u32);
        }
        if self.im_takt & PULS_RASTER != 0 {
            let mut bis = self.r0 + self.dr;
            if self.im_takt & START_IM_TAKT != 0 {
                self.r0 /= mal;
            }
            if self.im_takt & ENDE_IM_TAKT != 0 {
                bis /= mal;
            }
            self.dr = bis - self.r0;
            if self.im_takt & PULS_RASTER == PULS_RASTER {
                self.dphi /= mal;
            }
        }
    }

    /// Die Pulsrate im Raster: vom Start in Verdopplungen (oder Halbierungen) zum Ende, je gleich viel Weg der Fahrt; die
    /// letzte Stufe ist genau das Ende. Höchstens fünf Stufen, darum eine kurze Schleife statt eines Logarithmus.
    #[inline]
    fn rate_im_raster(&self) -> f32 {
        let ende = self.r0 + self.dr;
        let (schritt, steigt) = if ende >= self.r0 {
            (2.0f32, true)
        } else {
            (0.5, false)
        };
        let weiter = |r: f32| {
            if steigt {
                r * 1.001 < ende
            } else {
                r > ende * 1.001
            }
        };
        let mut stufen = 1.0f32;
        let mut r = self.r0;
        for _ in 0..6 {
            if !weiter(r) {
                break;
            }
            r *= schritt;
            stufen += 1.0;
        }
        let platz = (self.q.clamp(0.0, 1.0) * stufen).min(stufen - 1.0) as u32;
        let mut r = self.r0;
        for _ in 0..platz {
            r *= schritt;
        }
        if weiter(r) { r } else { ende }
    }

    /// Wie weit die Fahrt am Frame `i` ist, 0 bis 1 — stetig, auch wenn sich unterwegs das Tempo ändert.
    #[inline]
    fn lage(&self, i: u32) -> f32 {
        let weg = i.saturating_sub(self.i_ab) as f32 / self.n.saturating_sub(self.i_ab) as f32;
        (self.p_ab + (1.0 - self.p_ab) * weg).min(1.0)
    }

    /// Der Anteil `q` der Fahrt am Frame `i + TAKT` (Rampe oder Bogen).
    #[inline]
    fn q_naechster(&self) -> f32 {
        let p = self.lage(self.i.saturating_add(TAKT));
        let p = if self.bogen { 4.0 * p * (1.0 - p) } else { p };
        kurve(p, self.s)
    }

    /// Neue Ziele für Filter, Pegel und Puls am nächsten Kontrollpunkt; gibt `q` zurück (in der Fahne `None`).
    #[inline]
    fn kontrolltakt(&mut self, fs: f32) -> Option<f32> {
        let q = if self.stufe == FAHNE {
            self.l_ziel = (self.l_ziel - self.dunkel).max(4.321_928);
            None
        } else {
            let q = self.q_naechster();
            let ziel = (self.p0 + self.dp * q).exp2();
            self.damp = (ziel - self.amp) / TAKT_F;
            // Im Raster wechselt die Rate nur am Anfang einer Pulsperiode (`schritt`).
            if self.im_takt & PULS_RASTER != PULS_RASTER {
                self.dphi = self.r0 + self.dr * q;
            }
            self.l_ziel = self.l0 + self.dl * q;
            self.q = q;
            Some(q)
        };
        self.dg = (g_aus(self.l_ziel + self.hand, fs) - self.g) / TAKT_F;
        q
    }

    /// Der Anteil des Einsatzes an diesem Frame: 0 beim Anschlag, 1 am Ende des Einsatzes und danach.
    #[inline]
    fn anteil(&self) -> f32 {
        smoothstep((self.i as f32 * self.einsatz).min(1.0))
    }

    /// Der Gesamtpegel dieses Frames (Einsatz, Puls oder Fahne); setzt `letzt`.
    #[inline]
    fn pegel(&mut self) -> f32 {
        let a = if self.stufe == FAHNE {
            self.letzt * self.r_fahne
        } else {
            let e = self.anteil();
            let puls = if self.tiefe > 0.0 {
                1.0 - self.tiefe * (1.0 - glocke(self.phi))
            } else {
                1.0
            };
            self.alt + (self.amp * puls - self.alt) * e
        };
        self.letzt = a;
        a
    }

    /// Schreitet einen Frame fort; in der Fahne endet die Instanz unter der Schwelle.
    #[inline]
    fn schritt(&mut self) {
        self.g += self.dg;
        if self.stufe == FAHNE {
            if self.letzt < SCHWELLE {
                self.stufe = RUHE;
                self.letzt = 0.0;
            }
        } else {
            self.amp += self.damp;
            let phi = self.phi + self.dphi;
            self.phi = if phi >= 1.0 {
                if self.im_takt & PULS_RASTER == PULS_RASTER {
                    self.dphi = self.rate_im_raster();
                }
                phi - 1.0
            } else {
                phi
            };
        }
        self.i = self.i.saturating_add(1);
    }

    fn loslassen(&mut self) {
        if self.stufe == KLINGT {
            self.stufe = FAHNE;
        }
    }

    /// Innenwerte: die Hülle gegen den höchsten Pegel der Fahrt, als Filterhülle ihre Lage zwischen Anfang und Ende, als
    /// LFO die Glocke des Pulses.
    fn innen(&self, fs: f32) -> Innen {
        Innen {
            filter_hz: self.g.atan() * fs / PI,
            huelle: self.letzt / self.p0.max(self.p0 + self.dp).exp2(),
            filterhuelle: self.q,
            lfo: if self.tiefe > 0.0 {
                2.0 * glocke(self.phi) - 1.0
            } else {
                f32::NAN
            },
            ..Innen::NICHTS
        }
    }
}

/// Ein Kontrolltakt der Dämpfung zu einer neuen Resonanz; auf den letzten zehntel Prozent steht sie genau am Ziel.
#[inline]
fn gleite_k(k: f32, ziel: f32) -> f32 {
    let neu = k + (ziel - k) * K_ANTEIL;
    if (ziel - neu).abs() <= 1.0e-3 * ziel {
        ziel
    } else {
        neu
    }
}

/// Rauschfahrt (`fxsweep`): riser, down, sweep.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rauschfahrt {
    fahrt: Fahrt,
    modus: u8,
    /// Filterart und Dämpfung vor einem Neuanschlag in die klingende Instanz: Der Abgriff blendet über den
    /// Einsatz zur neuen Filterart, die Dämpfung gleitet; sonst gleich `modus` und `k`.
    modus_alt: u8,
    k_alt: f32,
    rausch_m: Rauschen,
    rausch_s: Rauschen,
    farbe: Farbe,
    farbe_m: [f32; 2],
    farbe_s: [f32; 2],
    /// Dämpfung `k = 1/Q`, ihr Ziel (die Hand an der Resonanz) und der log2 des Güteausgleichs, der dazu im Pegel steckt.
    k: f32,
    k_ziel: f32,
    ausgleich: f32,
    svf_m: Svf,
    svf_s: Svf,
    tief_m: f32,
    tief_s: f32,
    schnitt_m: [f32; 3],
    schnitt_s: [f32; 5],
    breite: f32,
    drive: f32,
    drive_inv: f32,
}

impl Rauschfahrt {
    /// Still; die Saat speist die Mitte, die Seite nimmt eine daraus abgeleitete.
    pub fn neu(_fs: f32, saat: u32) -> Self {
        Self {
            fahrt: Fahrt::default(),
            modus: TIEFPASS,
            modus_alt: TIEFPASS,
            k_alt: 2.0,
            rausch_m: Rauschen::neu(saat),
            rausch_s: Rauschen::neu(splitmix32(saat ^ 0x5F35_6495)),
            farbe: Farbe::default(),
            farbe_m: [0.0; 2],
            farbe_s: [0.0; 2],
            k: 2.0,
            k_ziel: 2.0,
            ausgleich: 0.0,
            svf_m: Svf::default(),
            svf_s: Svf::default(),
            tief_m: 0.0,
            tief_s: 0.0,
            schnitt_m: [0.0; 3],
            schnitt_s: [0.0; 5],
            breite: 0.0,
            drive: 0.0,
            drive_inv: 1.0,
        }
    }

    /// Schlägt an (frisch oder in die klingende Instanz: Einsatz vom alten Pegel, Filter und Rauschen bleiben; eine
    /// geänderte Filterart blendet, eine geänderte Resonanz gleitet über den Einsatz).
    pub fn anschlag(&mut self, fs: f32, note: u8, velocity: u8, werte: &Werte, takt: Takt) {
        let (db_v, hell) = anschlag_wirkung(velocity, werte[RF_ANSCHLAG]);
        let modus = (werte[RF_FILTERART].round().clamp(0.0, 2.0)) as u8;
        let q = guete(werte[RF_RESONANZ]);
        if self.fahrt.stufe == RUHE {
            (self.modus_alt, self.k_alt) = (modus, 1.0 / q);
        } else {
            // Der Stand dieses Frames ist der Anfang der neuen Blende. Läuft noch eine, zählt ihre stärkere Filterart.
            let e = self.fahrt.anteil();
            self.k_alt = daempfung(self.k_alt, self.k, e);
            if e >= 0.5 {
                self.modus_alt = self.modus;
            }
        }
        self.modus = modus;
        self.k = 1.0 / q;
        self.k_ziel = self.k;
        let abgriff = guete_ausgleich(q, self.modus, werte[RF_FARBE]);
        self.ausgleich = abgriff.log2();
        let ton = werte[RF_TONFOLGE].clamp(0.0, 1.0) * (f32::from(note) - 60.0) / 12.0;
        let start = werte[RF_FILTER_START].max(1.0);
        let ende = werte[RF_FILTER_ENDE].max(1.0);
        let l0 = start.log2() + ton + hell;
        let dl = (ende / start).log2();
        self.fahrt.beginne(
            fs,
            werte,
            [
                RF_DAUER,
                RF_KURVE,
                RF_PEGEL_START,
                RF_PEGEL_ENDE,
                RF_EINSATZ,
                RF_FAHNE,
                RF_FAHNE_DUNKEL,
                RF_PULS_START,
                RF_PULS_ENDE,
                RF_PULS,
                RF_DAUER_TAKTE,
                RF_PULS_TEILUNG_START,
                RF_PULS_TEILUNG_ENDE,
            ],
            werte[RF_FORM] >= 0.5,
            l0,
            dl,
            [ton, hell],
            hand(werte[RF_HAND], HAND_RAUSCH_OKT),
            takt.frames,
            (abgriff * PEGEL_RAUSCH).log2(),
            db_v,
        );
        self.farbe = Farbe::neu(fs, werte[RF_FARBE]);
        let tief = werte[RF_TIEFENSCHNITT];
        self.tief_m = einpol(tief, fs);
        self.tief_s = einpol(tief.max(SEITE_TIEFENSCHNITT_HZ), fs);
        self.breite = werte[RF_BREITE].clamp(0.0, 1.0);
        (self.drive, self.drive_inv) = saettigung(werte[RF_SAETTIGUNG], RAUSCH_BEZUG);
    }

    /// Die Hand an der laufenden Fahrt: Start und Ende des Filters, Resonanz und Versatz sofort (gleitend über den
    /// Kontrolltakt), alles andere am nächsten Anschlag. Dieselben Werte ändern kein Bit. Echtzeit-fest: zwei
    /// `log2`; bei neuer Resonanz dazu zwei `exp2`, zwei `log2`, eine Wurzel.
    pub fn setze_werte(&mut self, werte: &Werte) {
        if self.fahrt.stufe == RUHE {
            return;
        }
        let start = werte[RF_FILTER_START].max(1.0);
        let ende = werte[RF_FILTER_ENDE].max(1.0);
        let [ton, hell] = self.fahrt.versatz;
        self.fahrt
            .neue_bahn(start.log2() + ton + hell, (ende / start).log2());
        self.fahrt.hand = hand(werte[RF_HAND], HAND_RAUSCH_OKT);
        let q = guete(werte[RF_RESONANZ]);
        let k = 1.0 / q;
        if k != self.k_ziel {
            self.k_ziel = k;
            // Der Pegel hält auch mit der neuen Güte die Lautstärke des Rauschens.
            let neu = guete_ausgleich(q, self.modus, werte[RF_FARBE]).log2();
            self.fahrt.p0 += neu - self.ausgleich;
            self.ausgleich = neu;
        }
    }

    /// Ein anderes Tempo: siehe [`Fahrt::tempo`].
    pub fn tempo(&mut self, takt: Takt) {
        self.fahrt.tempo(takt.frames);
    }

    /// Gate zu: Die Fahne beginnt beim zuletzt ausgegebenen Pegel.
    pub fn loslassen(&mut self) {
        self.fahrt.loslassen();
    }

    /// Innenwerte.
    pub fn innen(&self, fs: f32) -> Innen {
        self.fahrt.innen(fs)
    }

    pub fn ruht(&self) -> bool {
        self.fahrt.stufe == RUHE
    }

    /// Der zuletzt ausgegebene Gesamtpegel (für die Prüfvektoren: Hüllkurve ohne Sprung).
    #[cfg(test)]
    pub fn pegel(&self) -> f32 {
        self.fahrt.letzt
    }

    /// Ein Frame, beide Seiten.
    #[inline]
    pub fn naechstes_stereo(&mut self, fs: f32) -> (f32, f32) {
        if self.fahrt.stufe == RUHE {
            return (0.0, 0.0);
        }
        if self.fahrt.i & TAKT_MASKE == 0 {
            self.fahrt.kontrolltakt(fs);
            if self.k != self.k_ziel {
                let k = gleite_k(self.k, self.k_ziel);
                if self.k_alt == self.k {
                    self.k_alt = k;
                }
                self.k = k;
            }
        }
        let m = self
            .farbe
            .schritt(self.rausch_m.naechstes(), &mut self.farbe_m);
        let s = self
            .farbe
            .schritt(self.rausch_s.naechstes(), &mut self.farbe_s);
        let (m, s) = if self.k_alt == self.k && self.modus_alt == self.modus {
            let a = svf_koeffizienten(self.fahrt.g, self.k);
            (
                self.svf_m.schritt(m, a, self.k, self.modus),
                self.svf_s.schritt(s, a, self.k, self.modus),
            )
        } else {
            self.blende(m, s)
        };
        let m = tiefenschnitt(&mut self.schnitt_m, m, self.tief_m);
        let s = tiefenschnitt(&mut self.schnitt_s, s, self.tief_s);
        let pegel = self.fahrt.pegel();
        let mut mo = pegel * m;
        let mut so = pegel * self.breite * s;
        if self.drive > 0.0 {
            mo = sat(self.drive * mo) * self.drive_inv;
            so = sat(self.drive * so) * self.drive_inv;
        }
        self.fahrt.schritt();
        (mo + so, mo - so)
    }

    /// Das Filter während des Einsatzes nach einem Neuanschlag mit anderer Filterart oder Resonanz: Die Dämpfung
    /// gleitet, der Abgriff blendet von der alten zur neuen Filterart; am Ende des Einsatzes gilt nur noch die neue.
    #[inline]
    fn blende(&mut self, m: f32, s: f32) -> (f32, f32) {
        let e = self.fahrt.anteil();
        let k = daempfung(self.k_alt, self.k, e);
        let a = svf_koeffizienten(self.fahrt.g, k);
        let (m1, m2) = self.svf_m.schritt_roh(m, a);
        let (s1, s2) = self.svf_s.schritt_roh(s, a);
        let neu = (
            svf_abgriff(self.modus, m, k, m1, m2),
            svf_abgriff(self.modus, s, k, s1, s2),
        );
        if e >= 1.0 {
            self.k_alt = self.k;
            self.modus_alt = self.modus;
            return neu;
        }
        let alt = (
            svf_abgriff(self.modus_alt, m, k, m1, m2),
            svf_abgriff(self.modus_alt, s, k, s1, s2),
        );
        (alt.0 + (neu.0 - alt.0) * e, alt.1 + (neu.1 - alt.1) * e)
    }

    /// Einmal je Block gegen Denormals.
    pub fn saeubere(&mut self) {
        for z in self
            .farbe_m
            .iter_mut()
            .chain(self.farbe_s.iter_mut())
            .chain(self.schnitt_m.iter_mut())
            .chain(self.schnitt_s.iter_mut())
        {
            null_wenn_subnormal(z);
        }
        self.svf_m.saeubere();
        self.svf_s.saeubere();
    }
}

/// Tonfahrt (`fxtone`): tonriser, drop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tonfahrt {
    fahrt: Fahrt,
    /// Phasen: Mitte, Seite oben, Seite unten.
    phase: [f32; 3],
    /// Phaseninkrement der Mitte, linear interpoliert.
    d: f32,
    dd: f32,
    /// Inkrement der Note und Start der Tonfahrt in Oktaven.
    d_note: f32,
    start: f32,
    /// Verstimmung der Seitenstimmen `2^(±Cent/1200)`.
    oben: f32,
    unten: f32,
    welle: f32,
    gew_mitte: f32,
    gew_seite: f32,
    drive: f32,
    drive_inv: f32,
    k: f32,
    /// Dämpfung vor einem Neuanschlag in die klingende Instanz; sie gleitet über den Einsatz zu `k`.
    k_alt: f32,
    /// Ziel der Dämpfung, wenn die Hand die Resonanz stellt, und der log2 des Güteausgleichs im Pegel.
    k_ziel: f32,
    ausgleich: f32,
    /// Der Versatz der Hand, den die Tonhöhe schon trägt (Oktaven).
    hand_ton: f32,
    svf_m: Svf,
    svf_s: Svf,
    tief_m: f32,
    tief_s: f32,
    schnitt_m: [f32; 2],
    schnitt_s: [f32; 2],
    breite: f32,
}

impl Tonfahrt {
    /// Still; die Seitenstimmen beginnen bei [`SEITEN_START`].
    pub fn neu(_fs: f32, _saat: u32) -> Self {
        Self {
            fahrt: Fahrt::default(),
            phase: SEITEN_START,
            d: 0.0,
            dd: 0.0,
            d_note: 0.0,
            start: 0.0,
            oben: 1.0,
            unten: 1.0,
            welle: 1.0,
            gew_mitte: 1.0,
            gew_seite: 0.0,
            drive: 0.0,
            drive_inv: 1.0,
            k: 2.0,
            k_alt: 2.0,
            k_ziel: 2.0,
            ausgleich: 0.0,
            hand_ton: 0.0,
            svf_m: Svf::default(),
            svf_s: Svf::default(),
            tief_m: 0.0,
            tief_s: 0.0,
            schnitt_m: [0.0; 2],
            schnitt_s: [0.0; 2],
            breite: 0.0,
        }
    }

    /// Schlägt an (frisch oder in die klingende Instanz: Phasen und Filter bleiben, der Pegel blendet, eine geänderte
    /// Resonanz gleitet über den Einsatz).
    pub fn anschlag(&mut self, fs: f32, note: u8, velocity: u8, werte: &Werte, takt: Takt) {
        let (db_v, hell) = anschlag_wirkung(velocity, werte[TF_ANSCHLAG]);
        let q = guete(werte[TF_RESONANZ]);
        self.k_alt = if self.fahrt.stufe == RUHE {
            1.0 / q
        } else {
            daempfung(self.k_alt, self.k, self.fahrt.anteil())
        };
        self.k = 1.0 / q;
        self.k_ziel = self.k;
        let abgriff = (GUETE_AUSGLEICH / q.sqrt()).min(1.0);
        self.ausgleich = abgriff.log2();
        let spread = werte[TF_STIMMEN].clamp(0.0, 1.0);
        // Spitzen-Normierung: |M + w·S| ≤ 1 + spread für jede Breite bis 1.
        let nrm = 1.0 / (1.0 + spread);
        self.gew_mitte = nrm;
        self.gew_seite = 0.5 * spread * nrm;
        self.welle = werte[TF_WELLE].clamp(0.0, 1.0);
        let cent = werte[TF_VERSTIMMUNG].clamp(0.0, 100.0) / 1_200.0;
        self.oben = cent.exp2();
        self.unten = (-cent).exp2();
        let hz = 440.0 * ((f32::from(note.min(127)) - 69.0) / 12.0).exp2();
        self.d_note = hz / fs;
        self.start = werte[TF_START_HT] / 12.0;
        let start = werte[TF_FILTER_START].max(1.0);
        let ende = werte[TF_FILTER_ENDE].max(1.0);
        self.fahrt.beginne(
            fs,
            werte,
            [
                TF_DAUER,
                TF_KURVE,
                TF_PEGEL_START,
                TF_PEGEL_ENDE,
                TF_EINSATZ,
                TF_FAHNE,
                TF_FAHNE_DUNKEL,
                TF_PULS_START,
                TF_PULS_ENDE,
                TF_PULS,
                TF_DAUER_TAKTE,
                TF_PULS_TEILUNG_START,
                TF_PULS_TEILUNG_ENDE,
            ],
            false,
            start.log2() + hell,
            (ende / start).log2(),
            [0.0, hell],
            hand(werte[TF_HAND], HAND_TON_OKT),
            takt.frames,
            (abgriff * PEGEL_TON).log2(),
            db_v,
        );
        self.hand_ton = self.fahrt.hand;
        self.d = self.d_note * (self.start + self.hand_ton).exp2();
        self.dd = 0.0;
        let tief = werte[TF_TIEFENSCHNITT];
        self.tief_m = einpol(tief, fs);
        self.tief_s = einpol(tief.max(SEITE_TIEFENSCHNITT_HZ), fs);
        self.breite = werte[TF_BREITE].clamp(0.0, 1.0);
        (self.drive, self.drive_inv) = saettigung(werte[TF_SAETTIGUNG], 1.0);
    }

    /// Die Hand an der laufenden Tonfahrt: Filterlage, Resonanz und Versatz sofort (siehe [`Rauschfahrt::setze_werte`]);
    /// der Versatz hebt Tonhöhe und Filter gemeinsam, damit die Farbe bleibt. Dieselben Werte ändern kein Bit.
    /// Echtzeit-fest wie dort.
    pub fn setze_werte(&mut self, werte: &Werte) {
        if self.fahrt.stufe == RUHE {
            return;
        }
        let start = werte[TF_FILTER_START].max(1.0);
        let ende = werte[TF_FILTER_ENDE].max(1.0);
        let hell = self.fahrt.versatz[1];
        self.fahrt
            .neue_bahn(start.log2() + hell, (ende / start).log2());
        self.fahrt.hand = hand(werte[TF_HAND], HAND_TON_OKT);
        let q = guete(werte[TF_RESONANZ]);
        let k = 1.0 / q;
        if k != self.k_ziel {
            self.k_ziel = k;
            let neu = (GUETE_AUSGLEICH / q.sqrt()).min(1.0).log2();
            self.fahrt.p0 += neu - self.ausgleich;
            self.ausgleich = neu;
        }
    }

    /// Ein anderes Tempo: siehe [`Fahrt::tempo`].
    pub fn tempo(&mut self, takt: Takt) {
        self.fahrt.tempo(takt.frames);
    }

    pub fn loslassen(&mut self) {
        self.fahrt.loslassen();
    }

    /// Innenwerte, der Ton ohne die Verstimmung der Seiten.
    pub fn innen(&self, fs: f32) -> Innen {
        Innen {
            ton_hz: self.d * fs,
            ..self.fahrt.innen(fs)
        }
    }

    pub fn ruht(&self) -> bool {
        self.fahrt.stufe == RUHE
    }

    /// Der zuletzt ausgegebene Gesamtpegel (für die Prüfvektoren).
    #[cfg(test)]
    pub fn pegel(&self) -> f32 {
        self.fahrt.letzt
    }

    /// Eine Stimme: Sinus und Säge gemischt, nahe Nyquist ausgeblendet.
    #[inline]
    fn stimme(&self, phase: f32, d: f32) -> f32 {
        if d >= D_AUS {
            return 0.0;
        }
        let sin = if self.welle < 1.0 { sinus(phase) } else { 0.0 };
        // Fallende Säge (Grundton in Phase mit dem Sinus): `saege4` steigt, darum das Minus.
        let saw = if self.welle > 0.0 {
            -saege4(phase, d)
        } else {
            0.0
        };
        let y = sin + (saw - sin) * self.welle;
        if d > D_VOLL {
            y * (D_AUS - d) / (D_AUS - D_VOLL)
        } else {
            y
        }
    }

    /// Ein Frame, beide Seiten.
    #[inline]
    pub fn naechstes_stereo(&mut self, fs: f32) -> (f32, f32) {
        if self.fahrt.stufe == RUHE {
            return (0.0, 0.0);
        }
        if self.fahrt.i & TAKT_MASKE == 0 {
            match self.fahrt.kontrolltakt(fs) {
                Some(q) => {
                    self.hand_ton = self.fahrt.hand;
                    let ziel = self.d_note * (self.start * (1.0 - q) + self.hand_ton).exp2();
                    self.dd = (ziel - self.d) / TAKT_F;
                }
                // In der Fahne bleibt die Tonhöhe stehen; nur die Hand verschiebt sie noch.
                None if self.fahrt.hand != self.hand_ton => {
                    let ziel = self.d * (self.fahrt.hand - self.hand_ton).exp2();
                    self.hand_ton = self.fahrt.hand;
                    self.dd = (ziel - self.d) / TAKT_F;
                }
                None => self.dd = 0.0,
            }
            if self.k != self.k_ziel {
                let k = gleite_k(self.k, self.k_ziel);
                if self.k_alt == self.k {
                    self.k_alt = k;
                }
                self.k = k;
            }
        }
        let d = self.d.clamp(0.0, 0.49);
        let c = self.stimme(self.phase[0], d);
        let (mut m, mut s) = (self.gew_mitte * c, 0.0);
        if self.gew_seite > 0.0 {
            let d_oben = (d * self.oben).min(0.49);
            let d_unten = d * self.unten;
            let a = self.stimme(self.phase[1], d_oben);
            let b = self.stimme(self.phase[2], d_unten);
            m += self.gew_seite * (a + b);
            s = self.gew_seite * (a - b);
            self.phase[1] = weiter(self.phase[1], d_oben);
            self.phase[2] = weiter(self.phase[2], d_unten);
        }
        self.phase[0] = weiter(self.phase[0], d);
        s *= self.breite;
        // Sättigung auf Links und Rechts: |M ± w·S| ≤ 1 (Spitzen-Normierung), darum bleibt jede Seite unter 1. Auf
        // Mitte und Seite getrennt triebe sie beide bis 1, und eine Seite erreichte 1 + w (+4,6 dBFS bei w = 0,7).
        if self.drive > 0.0 {
            let l = sat(self.drive * (m + s)) * self.drive_inv;
            let r = sat(self.drive * (m - s)) * self.drive_inv;
            m = 0.5 * (l + r);
            s = 0.5 * (l - r);
        }
        let k = if self.k_alt == self.k {
            self.k
        } else {
            let e = self.fahrt.anteil();
            if e >= 1.0 {
                self.k_alt = self.k;
            }
            daempfung(self.k_alt, self.k, e)
        };
        let a = svf_koeffizienten(self.fahrt.g, k);
        let (m_ein, s_ein) = (m, s);
        let m = self.svf_m.schritt(m, a, k, TIEFPASS);
        let s = self.svf_s.schritt(s, a, k, TIEFPASS);
        let m = tiefenschnitt(&mut self.schnitt_m, m, self.tief_m);
        let s = tiefenschnitt(&mut self.schnitt_s, s, self.tief_s);
        // Ohne Eingang (alle Stimmen über 0,45·Fs, eine Seite ohne Seitenstimmen oder Breite) klingen die Filter frei
        // aus und erreichten Denormals; je Frame gesäubert, damit das Ergebnis nicht davon abhängt, wo ein Block endet.
        if m_ein == 0.0 {
            self.svf_m.saeubere();
            self.schnitt_m.iter_mut().for_each(null_wenn_subnormal);
        }
        if s_ein == 0.0 {
            self.svf_s.saeubere();
            self.schnitt_s.iter_mut().for_each(null_wenn_subnormal);
        }
        let pegel = self.fahrt.pegel();
        let mo = pegel * m;
        let so = pegel * s;
        self.d += self.dd;
        self.fahrt.schritt();
        (mo + so, mo - so)
    }

    /// Einmal je Block gegen Denormals.
    pub fn saeubere(&mut self) {
        for z in self.schnitt_m.iter_mut().chain(self.schnitt_s.iter_mut()) {
            null_wenn_subnormal(z);
        }
        self.svf_m.saeubere();
        self.svf_s.saeubere();
    }
}

/// Einschlag (`fximpact`): impact.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Einschlag {
    i: u32,
    n: u32,
    rausch_m: Rauschen,
    rausch_s: Rauschen,
    farbe: Farbe,
    farbe_m: [f32; 2],
    farbe_s: [f32; 2],
    k: f32,
    /// Dämpfung vor einem Neuanschlag in die klingende Instanz; sie gleitet über den Einsatz der Fahne zu `k`.
    k_alt: f32,
    g: f32,
    dg: f32,
    svf_m: Svf,
    svf_s: Svf,
    tief_m: f32,
    tief_s: f32,
    schnitt_m: [f32; 3],
    schnitt_s: [f32; 5],
    /// Sub: Phase, Inkrement (interpoliert), Inkrement der Note, Tonfall in Oktaven, `1/(Fs·τ)`.
    phase: f32,
    d: f32,
    dd: f32,
    d_note: f32,
    hub: f32,
    c_tau: f32,
    /// Hüllkurve des Subs (mit Schlagpegel), Faktor je Frame, Pegel beim Anschlag.
    sub: f32,
    r_sub: f32,
    sub_von: f32,
    koerper: f32,
    drive: f32,
    drive_inv: f32,
    /// Klick: Zustand und Faktor des Hochpasses, Hüllkurve, Faktor je Frame.
    klick_lp: f32,
    klick_g: f32,
    klick: f32,
    r_klick: f32,
    /// Fahne: Filterbahn (log2), Kurve, Hüllkurve, Faktor je Frame, Pegel beim Anschlag, `1/Frames des Einsatzes`.
    l0: f32,
    dl: f32,
    s: f32,
    fahne: f32,
    r_fahne: f32,
    fahne_von: f32,
    einsatz: f32,
    breite: f32,
}

impl Einschlag {
    /// Still.
    pub fn neu(_fs: f32, saat: u32) -> Self {
        Self {
            i: 0,
            n: 1,
            rausch_m: Rauschen::neu(saat),
            rausch_s: Rauschen::neu(splitmix32(saat ^ 0x5F35_6495)),
            farbe: Farbe::default(),
            farbe_m: [0.0; 2],
            farbe_s: [0.0; 2],
            k: 2.0,
            k_alt: 2.0,
            g: 0.0,
            dg: 0.0,
            svf_m: Svf::default(),
            svf_s: Svf::default(),
            tief_m: 0.0,
            tief_s: 0.0,
            schnitt_m: [0.0; 3],
            schnitt_s: [0.0; 5],
            phase: 0.0,
            d: 0.0,
            dd: 0.0,
            d_note: 0.0,
            hub: 0.0,
            c_tau: 0.0,
            sub: 0.0,
            r_sub: 0.0,
            sub_von: 0.0,
            koerper: 0.0,
            drive: 0.0,
            drive_inv: 1.0,
            klick_lp: 0.0,
            klick_g: 0.0,
            klick: 0.0,
            r_klick: 0.0,
            l0: 0.0,
            dl: 0.0,
            s: 0.0,
            fahne: 0.0,
            r_fahne: 0.0,
            fahne_von: 0.0,
            einsatz: 1.0,
            breite: 0.0,
        }
    }

    /// Die Hüllkurve des Subs an diesem Frame (mit dem Einsatz vom alten Pegel).
    #[inline]
    fn sub_jetzt(&self, fs: f32) -> f32 {
        let t = self.i as f32 / (SUB_EINSATZ_S * fs);
        if t < 1.0 {
            self.sub_von + (self.sub - self.sub_von) * smoothstep(t)
        } else {
            self.sub
        }
    }

    /// Der Anteil des Einsatzes der Fahne an diesem Frame: 0 beim Anschlag, 1 am Ende des Einsatzes und danach.
    #[inline]
    fn anteil(&self) -> f32 {
        smoothstep((self.i as f32 * self.einsatz).min(1.0))
    }

    /// Die Hüllkurve der Fahne an diesem Frame (mit dem Einsatz vom alten Pegel).
    #[inline]
    fn fahne_jetzt(&self) -> f32 {
        let t = self.i as f32 * self.einsatz;
        if t < 1.0 {
            self.fahne_von + (self.fahne - self.fahne_von) * smoothstep(t)
        } else {
            self.fahne
        }
    }

    /// Schlägt an; in eine klingende Instanz blenden Sub und Fahne vom alten Pegel, die Phase des Subs läuft weiter.
    pub fn anschlag(&mut self, fs: f32, note: u8, velocity: u8, werte: &Werte) {
        let (db_v, hell) = anschlag_wirkung(velocity, werte[ES_ANSCHLAG]);
        let gv = (db_v * DB_ZU_LOG2).exp2();
        let frisch = self.ruht();
        self.sub_von = if frisch { 0.0 } else { self.sub_jetzt(fs) };
        self.fahne_von = if frisch { 0.0 } else { self.fahne_jetzt() };
        let k_jetzt = if frisch {
            None
        } else {
            Some(daempfung(self.k_alt, self.k, self.anteil()))
        };
        if frisch {
            self.phase = 0.0;
        }
        self.i = 0;
        // Sub und Körper.
        self.sub = werte[ES_SCHLAG].clamp(0.0, 1.0) * gv;
        self.r_sub = abklingfaktor(f64::from(fs), f64::from(werte[ES_ABKLINGEN])) as f32;
        self.koerper = werte[ES_KOERPER].clamp(0.0, 1.0);
        (self.drive, self.drive_inv) = saettigung(werte[ES_SAETTIGUNG], 1.0);
        let hz = 440.0 * ((f32::from(note.min(127)) - 69.0) / 12.0).exp2();
        self.d_note = hz / fs;
        self.hub = werte[ES_TONFALL].max(0.0) / 12.0;
        self.c_tau = 1.0 / (werte[ES_TONFALL_ZEIT].max(0.001) * fs);
        self.d = self.d_note * self.hub.exp2();
        self.dd = 0.0;
        // Klick.
        self.klick = werte[ES_KLICK].clamp(0.0, 1.0) * gv * PEGEL_KLICK;
        self.r_klick = abklingfaktor(f64::from(fs), KLICK_T60_S) as f32;
        self.klick_g = einpol(KLICK_HZ, fs);
        // Fahne.
        let fahne_s = werte[ES_FAHNE].max(0.01);
        self.n = frames(fs, fahne_s);
        let q = guete(werte[ES_RESONANZ]);
        self.k = 1.0 / q;
        self.k_alt = k_jetzt.unwrap_or(self.k);
        self.fahne = werte[ES_RAUSCHEN].clamp(0.0, 1.0)
            * gv
            * PEGEL_FAHNE
            * guete_ausgleich(q, TIEFPASS, werte[ES_FARBE]);
        self.r_fahne = abklingfaktor(f64::from(fs), f64::from(fahne_s)) as f32;
        self.einsatz = 1.0 / (werte[ES_FAHNE_EINSATZ] * fs).max(1.0);
        let start = werte[ES_FILTER_START].max(1.0);
        let ende = werte[ES_FILTER_ENDE].max(1.0);
        self.l0 = start.log2() + hell;
        self.dl = (ende / start).log2();
        self.s = bias_s(werte[ES_KURVE]);
        // In eine klingende Instanz behält die Fahne ihre Filtergröße; der Kontrolltakt bei i = 0 führt sie in 16
        // Frames auf die neue Bahn.
        if frisch {
            self.g = g_aus(self.l0, fs);
        }
        self.dg = 0.0;
        self.farbe = Farbe::neu(fs, werte[ES_FARBE]);
        let tief = werte[ES_TIEFENSCHNITT];
        self.tief_m = einpol(tief, fs);
        self.tief_s = einpol(tief.max(SEITE_TIEFENSCHNITT_HZ), fs);
        self.breite = werte[ES_BREITE].clamp(0.0, 1.0);
    }

    /// Innenwerte: der längere von Schlag und Fahne, die Lage der Fahne auf ihrer Filterbahn, der fallende Ton.
    pub fn innen(&self, fs: f32) -> Innen {
        let stand = |pegel: f32, r: f32| {
            if pegel > 0.0 {
                (f64::from(r).ln() * f64::from(self.i)).exp() as f32
            } else {
                0.0
            }
        };
        Innen {
            filter_hz: self.g.atan() * fs / PI,
            huelle: stand(self.sub, self.r_sub).max(stand(self.fahne, self.r_fahne)),
            filterhuelle: kurve((self.i as f32 / self.n as f32).min(1.0), self.s),
            ton_hz: self.d * fs,
            ..Innen::NICHTS
        }
    }

    pub fn ruht(&self) -> bool {
        self.sub == 0.0
            && self.sub_von == 0.0
            && self.fahne == 0.0
            && self.fahne_von == 0.0
            && self.klick == 0.0
    }

    /// Die Hüllkurven von Sub und Fahne am nächsten Frame (für die Prüfvektoren).
    #[cfg(test)]
    pub fn pegel(&self, fs: f32) -> (f32, f32) {
        (self.sub_jetzt(fs), self.fahne_jetzt())
    }

    /// Ziele für den Tonfall des Subs und die Filterfahrt der Fahne am nächsten Kontrollpunkt.
    #[inline]
    fn kontrolltakt(&mut self, fs: f32) {
        let naechster = self.i.saturating_add(TAKT);
        let t = naechster as f32 * self.c_tau;
        let x = if t >= TONFALL_ENDE {
            0.0
        } else {
            ((-t).exp() - E_HOCH_MINUS_4) / (1.0 - E_HOCH_MINUS_4)
        };
        let ziel = self.d_note * (self.hub * x).exp2();
        self.dd = (ziel - self.d) / TAKT_F;
        let p = (naechster as f32 / self.n as f32).min(1.0);
        let l = self.l0 + self.dl * kurve(p, self.s);
        self.dg = (g_aus(l, fs) - self.g) / TAKT_F;
    }

    /// Ein Frame, beide Seiten.
    #[inline]
    pub fn naechstes_stereo(&mut self, fs: f32) -> (f32, f32) {
        if self.ruht() {
            return (0.0, 0.0);
        }
        if self.i & TAKT_MASKE == 0 {
            self.kontrolltakt(fs);
        }
        // Sub und Körper, nur Mitte.
        let e = self.sub_jetzt(fs);
        let mut schlag = 0.0;
        if e > 0.0 {
            let doppelt = self.phase + self.phase;
            let zweite = sinus(if doppelt >= 1.0 {
                doppelt - 1.0
            } else {
                doppelt
            });
            let roh = e * (sinus(self.phase) + self.koerper * e * e * zweite);
            let geformt = if self.drive > 0.0 {
                sat(self.drive * roh) * self.drive_inv
            } else {
                roh
            };
            schlag = geformt * PEGEL_SCHLAG;
        }
        // Rauschen: Klick (nur Mitte) und Fahne.
        let wm = self.rausch_m.naechstes();
        let ws = self.rausch_s.naechstes();
        let mut klick = 0.0;
        if self.klick > 0.0 {
            let v = (wm - self.klick_lp) * self.klick_g;
            let lp = v + self.klick_lp;
            self.klick_lp = lp + v;
            klick = (wm - lp) * self.klick;
        }
        let f = self.fahne_jetzt();
        let (mut fahne_m, mut fahne_s) = (0.0, 0.0);
        if f > 0.0 {
            let m = self.farbe.schritt(wm, &mut self.farbe_m);
            let s = self.farbe.schritt(ws, &mut self.farbe_s);
            let k = if self.k_alt == self.k {
                self.k
            } else {
                let e = self.anteil();
                if e >= 1.0 {
                    self.k_alt = self.k;
                }
                daempfung(self.k_alt, self.k, e)
            };
            let a = svf_koeffizienten(self.g, k);
            let m = self.svf_m.schritt(m, a, k, TIEFPASS);
            let s = self.svf_s.schritt(s, a, k, TIEFPASS);
            fahne_m = f * tiefenschnitt(&mut self.schnitt_m, m, self.tief_m);
            fahne_s = f * self.breite * tiefenschnitt(&mut self.schnitt_s, s, self.tief_s);
        }
        let mo = schlag + klick + fahne_m;
        // Fortschritt.
        self.phase = weiter(self.phase, self.d.clamp(0.0, 0.49));
        self.d += self.dd;
        self.g += self.dg;
        self.sub *= self.r_sub;
        if self.sub < SCHWELLE {
            self.sub = 0.0;
        }
        self.klick *= self.r_klick;
        if self.klick < SCHWELLE {
            self.klick = 0.0;
        }
        self.fahne *= self.r_fahne;
        if self.fahne < SCHWELLE {
            self.fahne = 0.0;
        }
        self.i = self.i.saturating_add(1);
        if self.i as f32 >= SUB_EINSATZ_S * fs {
            self.sub_von = 0.0;
        }
        if self.i as f32 * self.einsatz >= 1.0 {
            self.fahne_von = 0.0;
        }
        (mo + fahne_s, mo - fahne_s)
    }

    /// Einmal je Block gegen Denormals.
    pub fn saeubere(&mut self) {
        for z in self
            .farbe_m
            .iter_mut()
            .chain(self.farbe_s.iter_mut())
            .chain(self.schnitt_m.iter_mut())
            .chain(self.schnitt_s.iter_mut())
        {
            null_wenn_subnormal(z);
        }
        null_wenn_subnormal(&mut self.klick_lp);
        self.svf_m.saeubere();
        self.svf_s.saeubere();
    }
}
