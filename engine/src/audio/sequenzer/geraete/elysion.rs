//! Makaria (`supersawpoly`): Eine Note einer Supersaw für Leads, Plucks, Pads und Stabs. Die Akkorde macht der
//! Instanzpool (`polyphonie.rs`, eine Instanz je Note); der Chorus ist ein Insert der Effektfolge der Spur (Bewegung,
//! `audio/dsp/bewegung.rs`), nicht Teil der Note. Signalfluss je Frame: sieben Sägen `f_i = f·(1 + o_i·D)` (Szabo 2010,
//! Tab. 1; `D` aus den 17 Messpunkten der Tab. 2, stückweise linear), bandbegrenzt mit dem 4-Punkt-PolyBLEP
//! (integrierter kubischer B-Spline, Välimäki/Pekonen/Nam 2012), Startphasen zufällig je Anschlag aus der Saat des
//! Schlags und danach frei laufend (Szabo Kap. 3.4) → Gewichte Mitte/Seiten nach Szabo Kap. 3.2, mit der Schicht auf
//! konstante Leistung normiert → Fächer nach dem Gesetz `√2·cos/sin` (Mitte 1), als Mitte/Seite gerechnet → Entzerrer
//! mit zwei Abgriffen (hebt, was der B-Spline in den Höhen senkt) → Hochpass 2. Ordnung → Tiefpass, Bandpass oder
//! Hochpass → Verstärker-Hüllkurve.

use core::f32::consts::{FRAC_1_SQRT_2, PI, SQRT_2};

use super::bausteine::{splitmix32, toward_faktor};
use super::trommeln::Werte;
use super::{GERAET_PARAM_MAX, Innen};

// Indizes der Tafel `supersawpoly` (TAFEL_ELYSION). Die Position ist der Index im Werteblock.
pub const DETUNE: usize = 0;
pub const MIX: usize = 1;
pub const SCHICHT: usize = 2;
pub const SCHICHT_PEGEL: usize = 3;
pub const TRANSPOSE: usize = 4;
pub const BREITE: usize = 5;
pub const FILTER_ART: usize = 6;
pub const LOWCUT_HZ: usize = 7;
pub const FILTER_HZ: usize = 8;
pub const RESONANZ: usize = 9;
pub const FILTER_HUELLE: usize = 10;
pub const TONFOLGE: usize = 11;
pub const FILTER_ANSCHLAG: usize = 12;
pub const FILTER_ANSTIEG: usize = 13;
pub const FILTER_ABFALL: usize = 14;
pub const FILTER_HALTEN: usize = 15;
pub const ANSTIEG: usize = 16;
pub const ABFALL: usize = 17;
pub const HALTEN: usize = 18;
pub const AUSKLANG: usize = 19;
pub const ANSCHLAG: usize = 20;
pub const LFO_TEMPO: usize = 21;
pub const VIBRATO: usize = 22;
pub const LFO_VERZUG: usize = 23;
/// Bauart: Mischung, Breite und Schichtpegel hören Fahrten und Sätze am Anschlag (0, jede gespeicherte Spur) oder
/// sofort (1, die Presets).
pub const MISCHWEG: usize = 24;
/// Offen und Alter.
pub const OFFEN: usize = 25;
pub const ALTER: usize = 26;
#[cfg(test)]
/// So viele Regler hat die Tafel.
pub const REGLER: usize = 27;

/// Die Vorgaben der Tafel in Tafelreihenfolge.
pub const VORGABEN: Werte = {
    let mut w = [0.0; GERAET_PARAM_MAX];
    w[DETUNE] = 0.50;
    w[MIX] = 0.75;
    w[SCHICHT] = 0.0;
    w[SCHICHT_PEGEL] = 0.5;
    w[TRANSPOSE] = 0.0;
    w[BREITE] = 0.70;
    w[FILTER_ART] = 0.0;
    w[LOWCUT_HZ] = 180.0;
    w[FILTER_HZ] = 8_000.0;
    w[RESONANZ] = 0.10;
    w[FILTER_HUELLE] = 0.0;
    w[TONFOLGE] = 0.5;
    w[FILTER_ANSCHLAG] = 0.4;
    w[FILTER_ANSTIEG] = 0.005;
    w[FILTER_ABFALL] = 0.30;
    w[FILTER_HALTEN] = 0.0;
    w[ANSTIEG] = 0.005;
    w[ABFALL] = 0.50;
    w[HALTEN] = 1.0;
    w[AUSKLANG] = 0.40;
    w[ANSCHLAG] = 0.5;
    w[LFO_TEMPO] = 5.5;
    w[VIBRATO] = 0.0;
    w[LFO_VERZUG] = 0.3;
    w[MISCHWEG] = 0.0;
    w[OFFEN] = 0.0;
    w[ALTER] = 0.0;
    w
};

/// Relative Frequenzversätze der sieben Sägen bei `D = 1` (Szabo 2010, Tab. 1, S. 9; Oszillator 1 tiefst).
pub const VERSATZ: [f32; 7] = [
    -0.110_023_13,
    -0.062_884_39,
    -0.019_523_56,
    0.0,
    0.019_912_21,
    0.062_165_38,
    0.107_452_42,
];

/// Die 17 Messpunkte der Verstimmungskennlinie (Szabo 2010, Tab. 2, S. 11): Regler MIDI 0, 7, 15 …
const KENNLINIE: [f32; 17] = [
    0.0,
    0.009_672_68,
    0.022_036_3,
    0.033_963_6,
    0.046_763_6,
    0.059_127_3,
    0.071_490_9,
    0.083_854_5,
    0.096_727_3,
    0.121_527,
    0.147_127,
    0.193_455,
    0.243_418,
    0.293_381_5,
    0.343_345,
    0.392_8,
    1.0,
];

/// Die Richtung jedes Paars im Fächer: Oszillator 1, 2, 3 (ihre Partner 7, 6, 5 liegen gespiegelt). Wechselnde
/// Vorzeichen, damit jede Seite tiefe und hohe Sägen trägt und das Bild bei viel Verstimmung nicht kippt.
const FAECHER: [f32; 3] = [-1.0, 0.61, -0.24];

/// Wohin Offen das Filter fährt, in Oktaven über 1 Hz: Tiefpass 18 kHz, Bandpass 5 kHz, Hochpass 30 Hz.
const OFFEN_TIEFPASS: f32 = 14.135_709;
const OFFEN_BANDPASS: f32 = 12.287_712;
const OFFEN_HOCHPASS: f32 = 4.906_890_6;
/// Wie weit Offen die Mischung zu den Seitensägen fährt (der Rest bis 1 bliebe ohne die Mitte dünn).
const OFFEN_MISCHUNG: f32 = 0.7;
/// Alter bei voller Menge: Abweichung in Halbtönen, in Oktaven am Filter und im Verhältnis der Zeiten.
const ALTER_TON: f32 = 0.03;
const ALTER_OKT: f32 = 0.05;
const ALTER_ZEIT: f32 = 0.08;

/// Kontrolltakt: alle acht Frames (Maske auf den Zähler der Note).
const TAKT_MASKE: u32 = 7;
const TAKT: f32 = 8.0;
/// Glättung der sofort wirkenden Regler.
const GLATT_S: f32 = 0.005;
/// ln 6: Der Anstieg lädt gegen 1,2 und erreicht 1 nach der eingestellten Zeit (wie Lethe).
const LN_SECHS: f64 = 1.791_759_469_228_055;
const ANSTIEG_ZIEL: f32 = 1.2;
/// Unter diesem Wert ist der Ausklang zu Ende (−90 dB); ein Abfall auf Halten 0 endet dort ebenso.
const HUELLE_NULL: f32 = 3.0e-5;
/// Kleinerer Abstand zum Haltewert gilt als erreicht (−180 dB, weit vor dem subnormalen Bereich).
const REST_NULL: f32 = 1.0e-9;
/// Größtes Phaseninkrement einer Säge (darüber überlappen die Korrekturen mehrerer Sprünge).
const D_MAX: f32 = 0.45;
/// Entzerrer `y[n] = (1 + a)·x[n] − a·x[n−1]`: hebt, was der B-Spline (`sinc⁴`) in den Höhen senkt. Mit a = 0,5
/// bleibt die Säge bis 14 kHz innerhalb ±1 dB (bei 48 kHz).
const ENTZERR: f32 = 0.5;
/// Ausgangspegel einer Note: vier Noten bleiben damit im Mittel unter Vollaussteuerung.
const AUSGANG: f32 = 0.25;
/// Güten des Tiefpasses 24 dB bei Resonanz 0: die zwei Abschnitte eines Butterworth 4. Ordnung.
const Q_BUTTER_A: f32 = 1.306_563;
/// Dämpfung `k = 1/Q` des zweiten Abschnitts (Q 0,541 196 1).
const K_BUTTER_B: f32 = 1.847_759;
/// Höchste Güte der resonanten Stufe (Resonanz 1) und `ln(Q_MAX/Q_0)` für beide Grundgüten.
const LN_Q_TP24: f32 = 1.812_068;
const LN_Q_TP12: f32 = 2.426_015;
/// Tonfolge dreht um C4 (Ton 60).
const C4_HZ: f32 = 261.625_58;
/// Frequenzfaktor der Schicht je Stufe: aus, −12, +7, +12, +19 Halbtöne (`2^(n/12)`).
const SCHICHT_FAKTOR: [f32; 5] = [1.0, 0.5, 1.498_307_1, 2.0, 2.996_614_2];

// Stufen der Hüllkurven.
const RUHE: u8 = 0;
const IM_ANSTIEG: u8 = 1;
const IM_ABFALL: u8 = 2;
const IM_AUSKLANG: u8 = 3;

// Filterarten.
const TP24: u8 = 0;
const TP12: u8 = 1;
const BP12: u8 = 2;
const HP24: u8 = 3;
const HP12: u8 = 4;

// Plätze der Hüllkurvenfaktoren.
const C_AA: usize = 0;
const C_AD: usize = 1;
const C_AR: usize = 2;
const C_FA: usize = 3;
const C_FD: usize = 4;

/// xorshift32: der nächste Zustand (nie 0, solange der Anfang nicht 0 ist).
#[inline]
fn xorshift(mut s: u32) -> u32 {
    s ^= s << 13;
    s ^= s >> 17;
    s ^= s << 5;
    s
}

/// Die Verstimmung `D` zum Reglerwert 0 … 1: die 17 Messpunkte Szabos, stückweise linear (das Polynom 11. Grades
/// derselben Arbeit hat Koeffizienten bis 1,4·10⁵ und liefert bei 0 nicht 0).
pub fn detune_kennlinie(regler: f32) -> f32 {
    if !regler.is_finite() {
        return 0.0;
    }
    let m = regler.clamp(0.0, 1.0) * 127.0;
    if m <= 7.0 {
        return KENNLINIE[1] * (m / 7.0);
    }
    let lage = (m - 7.0) / 8.0;
    let i = (lage as usize).min(14);
    let t = lage - i as f32;
    let a = KENNLINIE.get(i + 1).copied().unwrap_or(1.0);
    let b = KENNLINIE.get(i + 2).copied().unwrap_or(1.0);
    a + (b - a) * t
}

/// Die Gewichte von Mitte und Seiten zum Regler Mischung (Szabo 2010, Kap. 3.2, S. 15).
pub fn mischgewichte(mix: f32) -> (f32, f32) {
    let x = mix.clamp(0.0, 1.0);
    (
        -0.553_66 * x + 0.997_85,
        -0.737_64 * x * x + 1.284_1 * x + 0.044_372,
    )
}

/// Vor dem Sprung gilt `−rest(−t)`.
#[inline]
fn rest(t: f32) -> f32 {
    if t < 1.0 {
        let t2 = t * t;
        -0.5 + t * (2.0 / 3.0) - t2 * t * (1.0 / 3.0) + t2 * t2 * 0.125
    } else {
        let r = 2.0 - t;
        let r2 = r * r;
        -(r2 * r2) * (1.0 / 24.0)
    }
}

/// Sägezahn `2u − 1` mit dem 4-Punkt-PolyBLEP am Phasenüberlauf (Sprung der Höhe −2). `d` ist das Phaseninkrement.
#[inline]
pub fn saege4(u: f32, d: f32) -> f32 {
    let mut y = 2.0 * u - 1.0;
    let zone = 2.0 * d;
    if u < zone {
        y -= 2.0 * rest(u / d);
    }
    if u > 1.0 - zone {
        y += 2.0 * rest((1.0 - u) / d);
    }
    y
}

/// Ein Schritt des TPT-SVF (Simper): gibt Bandpass- und Tiefpassanteil `(v1, v2)`.
#[inline(always)]
fn svf(ic1: &mut f32, ic2: &mut f32, x: f32, a1: f32, a2: f32, a3: f32) -> (f32, f32) {
    let v3 = x - *ic2;
    let v1 = a1 * *ic1 + a2 * v3;
    let v2 = *ic2 + a2 * *ic1 + a3 * v3;
    *ic1 = 2.0 * v1 - *ic1;
    *ic2 = 2.0 * v2 - *ic2;
    (v1, v2)
}

/// Die drei Koeffizienten des SVF aus `g = tan(π·fc/fs)` und der Dämpfung `k = 1/Q`.
#[inline(always)]
fn svf_koeff(g: f32, k: f32) -> (f32, f32, f32) {
    let a1 = 1.0 / (1.0 + g * (g + k));
    let a2 = g * a1;
    (a1, a2, g * a2)
}

/// Dämpfung der resonanten Stufe: Resonanz 0 ist die Grundgüte der Filterart, Resonanz 1 die Güte 8.
fn daempfung(art: u8, resonanz: f32) -> f32 {
    let r = if resonanz.is_finite() {
        resonanz.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if art == TP24 || art == HP24 {
        (-r * LN_Q_TP24).exp() / Q_BUTTER_A
    } else {
        (-r * LN_Q_TP12).exp() / FRAC_1_SQRT_2
    }
}

/// Dreieck aus der Phase, beginnt bei 0 und steigt.
#[inline]
fn dreieck(u: f32) -> f32 {
    if u < 0.25 {
        4.0 * u
    } else if u < 0.75 {
        2.0 - 4.0 * u
    } else {
        4.0 * u - 4.0
    }
}

/// Eine Stufe aus einem Reglerwert.
#[inline]
fn stufe_aus(wert: f32, hoechste: u8) -> u8 {
    if wert.is_finite() {
        wert.round().clamp(0.0, f32::from(hoechste)) as u8
    } else {
        0
    }
}

/// Frequenzschutz: 1 bis 0,40·Fs, linear auf 0 bis 0,45·Fs (am Anschlag gerechnet).
#[inline]
fn schutz(d: f32) -> f32 {
    ((D_MAX - d) / (D_MAX - 0.40)).clamp(0.0, 1.0)
}

/// Ein Glätter einen Kontrolltakt weiter; unter `eps` Abstand steht er auf dem Ziel.
#[inline]
fn glaette(wert: f32, ziel: f32, c: f32, eps: f32) -> f32 {
    let n = wert + (ziel - wert) * c;
    if (ziel - n).abs() < eps { ziel } else { n }
}

/// Ein Reglerwert ohne Nicht-Zahl und ohne subnormalen Rest (der würde je Frame mitgerechnet).
#[inline]
fn sauber(werte: &Werte, i: usize) -> f32 {
    let x = werte.get(i).copied().unwrap_or(0.0);
    if x.is_finite() && !x.is_subnormal() {
        x
    } else {
        0.0
    }
}

/// Der Laufzustand einer Note. Jedes Feld ist f32 oder kleiner; die Summe ist 300 B.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Makaria {
    /// Phasen: 0 … 6 die sieben Sägen, 7 die Schicht.
    u: [f32; 8],
    /// Entzerrer: `x[n−1]` links, rechts.
    fir: [f32; 2],
    /// Hochpass: links, rechts.
    hp: [f32; 4],
    tp: [f32; 8],
    /// Gewichte mit dem Notenpegel: Mitte, drei Paare Mitte, drei Paare Seite, Schicht.
    gew: [f32; 8],
    /// Wohin die Gewichte gleiten, wenn sich Mischung, Breite oder Schichtpegel im gehaltenen Ton ändern.
    gew_ziel: [f32; 8],
    /// Mischung, Breite und Schichtpegel, aus denen das Ziel gerechnet ist (roh), dazu Notenpegel und Frequenzschutz
    /// der Schicht vom Anschlag.
    gemischt: [f32; 3],
    pegel: f32,
    schicht_schutz: f32,
    /// Offen (0 bis 1), wie es in `gew_ziel` und `okt_ziel` steckt.
    offen: f32,
    /// Alter: die drei Würfe dieser Note in `[−1, 1)`, die Abweichung am Filter und der Faktor der Zeiten.
    wurf: [f32; 3],
    streu_okt: f32,
    streu_zeit: f32,
    /// `tan(π·fc/fs)` des Tiefpasses (im Kontrolltakt), Dämpfung der resonanten Stufe und ihr Ziel.
    g_tp: f32,
    k_tp: f32,
    k_ziel: f32,
    /// `tan(π·fc/fs)` des Hochpasses (am Anschlag).
    g_hp: f32,
    /// Phaseninkrement der Note jetzt (mit Vibrato) und ohne.
    d: f32,
    d0: f32,
    /// Verstimmung `D` und ihr Ziel.
    det: f32,
    det_ziel: f32,
    /// Grundlage des Filters in Oktaven über 1 Hz, mit der Tonfolge, und ihr Ziel.
    okt: f32,
    okt_ziel: f32,
    /// Filterhülle in Oktaven, mit dem Anschlaganteil (am Anschlag).
    huelle_okt: f32,
    /// Abstand der Verstärker- und der Filterhülle zum Ziel ihrer Stufe.
    amp: f32,
    filt: f32,
    /// Faktoren der Hüllkurven: Anstieg, Abfall, Ausklang (Verstärker), Anstieg, Abfall (Filter).
    c: [f32; 5],
    halten_a: f32,
    halten_f: f32,
    /// Vibrato: Hub in Halbtönen, LFO-Zyklen je Frame, Kehrwert der Einblendzeit in Frames.
    vibrato: f32,
    lfo_schritt: f32,
    verzug: f32,
    alter: u32,
    stufe_a: u8,
    stufe_f: u8,
    art: u8,
    schicht: u8,
    /// Geht die Breite im Klingen auf, endet das sofort.
    mono: bool,
}

impl Makaria {
    /// Eine Note in Ruhe bei der Rate `fs`. Die Saat des Schlags gibt die sieben Startphasen und die der Schicht.
    pub fn neu(fs: f32, saat: u32) -> Self {
        let mut s = splitmix32(saat ^ 0x5EED_E1F5);
        let mut u = [0.0f32; 8];
        for p in &mut u {
            s = xorshift(s);
            *p = (s >> 8) as f32 * (1.0 / 16_777_216.0);
        }
        let mut wurf = [0.0f32; 3];
        for w in &mut wurf {
            s = xorshift(s);
            *w = (s >> 8) as f32 * (1.0 / 8_388_608.0) - 1.0;
        }
        let mut e = Self {
            u,
            fir: [0.0; 2],
            hp: [0.0; 4],
            tp: [0.0; 8],
            gew: [0.0; 8],
            gew_ziel: [0.0; 8],
            gemischt: [0.0; 3],
            pegel: 0.0,
            schicht_schutz: 0.0,
            offen: 0.0,
            wurf,
            streu_okt: 0.0,
            streu_zeit: 1.0,
            g_tp: 0.0,
            k_tp: 1.0,
            k_ziel: 1.0,
            g_hp: 0.0,
            d: 0.0,
            d0: 0.0,
            det: 0.0,
            det_ziel: 0.0,
            okt: 0.0,
            okt_ziel: 0.0,
            huelle_okt: 0.0,
            amp: 0.0,
            filt: 0.0,
            c: [1.0; 5],
            halten_a: 1.0,
            halten_f: 0.0,
            vibrato: 0.0,
            lfo_schritt: 0.0,
            verzug: 1.0,
            alter: 0,
            stufe_a: RUHE,
            stufe_f: RUHE,
            art: TP24,
            schicht: 0,
            mono: false,
        };
        e.starte_mit(fs, &VORGABEN);
        e
    }

    #[cfg(test)]
    /// Prüfmodus: alle Startphasen 0,25 statt zufällig (Prüfvektoren; im Betrieb nie gerufen).
    pub fn pruefe_mit_festen_phasen(&mut self) {
        self.u = [0.25; 8];
    }

    /// Der Wert der Verstärkerhülle jetzt.
    #[inline]
    fn wert_a(&self) -> f32 {
        match self.stufe_a {
            IM_ANSTIEG => ANSTIEG_ZIEL + self.amp,
            IM_ABFALL => self.halten_a + self.amp,
            IM_AUSKLANG => self.amp,
            _ => 0.0,
        }
    }

    /// Der Wert der Filterhülle jetzt.
    #[inline]
    fn wert_f(&self) -> f32 {
        match self.stufe_f {
            IM_ANSTIEG => ANSTIEG_ZIEL + self.filt,
            IM_ABFALL => self.halten_f + self.filt,
            IM_AUSKLANG => self.filt,
            _ => 0.0,
        }
    }

    /// Übernimmt den Reglerblock in eine laufende Note: die sofort wirkenden Regler als Ziel der Glättung, Zeiten,
    /// Haltewerte und Vibrato ab dem nächsten Frame. Regler, die am Anschlag wirken, liest nur [`Self::anschlag`].
    /// Echtzeit-fest: fünf `exp_m1`, zwei `log2`, ein `exp`, bei neuer Mischung, Breite oder neuem Schichtpegel drei
    /// `sin_cos` und eine Wurzel; läuft bei einem Reglerwechsel, nie je Frame.
    pub fn setze_werte(&mut self, fs: f32, werte: &Werte) {
        self.setze_werte_mit_hand(fs, werte, 0);
    }

    /// Wie [`Self::setze_werte`]; `hand` nennt die Regler, die gerade die Hand führt (Bit je Platz der Tafel). Mischung,
    /// Breite und Schichtpegel übernimmt die laufende Note nur von der Hand oder mit [`MISCHWEG`] „sofort“.
    pub fn setze_werte_mit_hand(&mut self, fs: f32, werte: &Werte, hand: u64) {
        let fs = fs.max(1.0);
        let f = f64::from(fs);
        let w = |i: usize| sauber(werte, i);
        self.det_ziel = detune_kennlinie(w(DETUNE));
        let ton_okt = if self.d0 > 0.0 {
            (self.d0 * fs / C4_HZ).log2()
        } else {
            0.0
        };
        self.okt_ziel =
            w(FILTER_HZ).max(1.0).log2() + w(TONFOLGE).clamp(0.0, 1.0) * ton_okt + self.streu_okt;
        let offen = w(OFFEN).clamp(0.0, 1.0);
        if offen > 0.0 {
            // Offen gilt der Grenzfrequenz, wie sie klingt: Die Filterhülle kommt danach noch dazu.
            let ganz = match self.art {
                HP24 | HP12 => OFFEN_HOCHPASS,
                BP12 => OFFEN_BANDPASS,
                _ => OFFEN_TIEFPASS,
            };
            self.okt_ziel += offen * (ganz - self.okt_ziel);
        }
        self.k_ziel = daempfung(self.art, w(RESONANZ));
        let c = |tau: f32| toward_faktor(f, f64::from(tau)) as f32;
        let ln6 = LN_SECHS as f32;
        self.c = [
            c(w(ANSTIEG) / ln6),
            c(w(ABFALL) * self.streu_zeit),
            c(w(AUSKLANG) * self.streu_zeit),
            c(w(FILTER_ANSTIEG) / ln6),
            c(w(FILTER_ABFALL) * self.streu_zeit),
        ];
        // Ein neuer Haltewert verschiebt den Abstand mit: Der Pegel bleibt stetig und gleitet mit der Abfallzeit.
        let halten_a = w(HALTEN).clamp(0.0, 1.0);
        if self.stufe_a == IM_ABFALL {
            self.amp += self.halten_a - halten_a;
        }
        self.halten_a = halten_a;
        let halten_f = w(FILTER_HALTEN).clamp(0.0, 1.0);
        if self.stufe_f == IM_ABFALL {
            self.filt += self.halten_f - halten_f;
        }
        self.halten_f = halten_f;
        self.vibrato = w(VIBRATO).clamp(0.0, 200.0) * 0.01;
        self.lfo_schritt = w(LFO_TEMPO).clamp(0.0, 40.0) / fs;
        self.verzug = 1.0 / (w(LFO_VERZUG).clamp(0.0, 10.0) * fs).max(1.0);
        let sofort = w(MISCHWEG) >= 0.5;
        let mut gemischt = self.gemischt;
        for (wert, platz) in gemischt.iter_mut().zip([MIX, BREITE, SCHICHT_PEGEL]) {
            if sofort || (hand >> platz) & 1 != 0 {
                *wert = w(platz);
            }
        }
        if (gemischt != self.gemischt || offen != self.offen) && self.pegel > 0.0 {
            self.gemischt = gemischt;
            self.offen = offen;
            self.gew_ziel = self.gewichte();
            if gemischt[1] > 0.0 || offen > 0.0 {
                self.mono = false;
            }
        }
    }

    /// Eine neue Note beginnt mit den Werten ihrer Spur, ohne von den Vorgaben her zu gleiten.
    pub fn starte_mit(&mut self, fs: f32, werte: &Werte) {
        self.setze_werte(fs, werte);
        self.det = self.det_ziel;
        self.okt = self.okt_ziel;
        self.k_tp = self.k_ziel;
    }

    /// Anschlag: Tonhöhe, Anschlagstärke, die am Anschlag wirkenden Regler und der Start beider Hüllkurven. Eine
    /// stille Note beginnt mit leeren Filtern; eine klingende behält Phasen und Filter und steigt von ihrem Pegel an.
    /// Echtzeit-fest: ein `exp2`, ein `powf`, ein `tan`, drei `sin_cos`, ein `sqrt` und `setze_werte`; einmal
    /// je Note.
    pub fn anschlag(&mut self, fs: f32, note: u8, velocity: u8, werte: &Werte) {
        let fs = fs.max(1.0);
        let still = self.ruht();
        let w = |i: usize| sauber(werte, i);
        self.art = stufe_aus(w(FILTER_ART), HP12);
        self.schicht = stufe_aus(w(SCHICHT), 4);
        let alter = w(ALTER).clamp(0.0, 1.0);
        self.streu_okt = ALTER_OKT * alter * self.wurf[1];
        self.streu_zeit = 1.0 + ALTER_ZEIT * alter * self.wurf[2];
        let ton = f32::from(note.min(127))
            + w(TRANSPOSE).clamp(-24.0, 24.0)
            + ALTER_TON * alter * self.wurf[0];
        let hz = 440.0 * ((ton - 69.0) / 12.0).exp2();
        let d0 = hz / fs;
        self.d0 = d0.min(D_MAX);
        self.d = self.d0;
        let faktor = SCHICHT_FAKTOR
            .get(usize::from(self.schicht))
            .copied()
            .unwrap_or(1.0);
        let v = f32::from(velocity.min(127)) / 127.0;
        let staerke = w(ANSCHLAG).clamp(0.0, 1.0);
        // Die äußerste Säge liegt bei voller Verstimmung 11 % über dem Ton.
        let pegel = AUSGANG * schutz(d0 * 1.11) * ((1.0 - staerke) + staerke * v.powf(1.4));
        let schicht_schutz = if self.schicht == 0 {
            0.0
        } else {
            schutz(d0 * faktor)
        };
        self.pegel = pegel;
        self.schicht_schutz = schicht_schutz;
        self.gemischt = [w(MIX), w(BREITE), w(SCHICHT_PEGEL)];
        self.offen = w(OFFEN).clamp(0.0, 1.0);
        self.gew = self.gewichte();
        self.gew_ziel = self.gew;
        self.mono = w(BREITE).clamp(0.0, 1.0) == 0.0 && self.offen == 0.0;
        let anteil = w(FILTER_ANSCHLAG).clamp(0.0, 1.0);
        self.huelle_okt = w(FILTER_HUELLE).clamp(-8.0, 10.0) * ((1.0 - anteil) + anteil * v);
        // Hochpass am tieferen von Grundton und Schicht, mindestens am Low-Cut.
        let tiefster = if faktor < 1.0 { hz * faktor } else { hz };
        let hoch = (0.45 * fs).max(20.0);
        let ecke = tiefster.max(w(LOWCUT_HZ)).clamp(20.0f32.min(hoch), hoch);
        self.g_hp = (PI * ecke / fs).tan();
        let (wert_a, wert_f) = (self.wert_a(), self.wert_f());
        self.setze_werte(fs, werte);
        if still {
            self.det = self.det_ziel;
            self.okt = self.okt_ziel;
            self.k_tp = self.k_ziel;
            self.fir = [0.0; 2];
            self.hp = [0.0; 4];
            self.tp = [0.0; 8];
        }
        self.amp = wert_a - ANSTIEG_ZIEL;
        self.filt = wert_f - ANSTIEG_ZIEL;
        self.alter = 0;
        self.stufe_a = IM_ANSTIEG;
        self.stufe_f = IM_ANSTIEG;
    }

    /// Gewichte aus Mischung, Breite und Schicht, mit dem Notenpegel; konstante Leistung über alles.
    fn gewichte(&self) -> [f32; 8] {
        let [mut mix, mut breite, schicht_pegel] = self.gemischt;
        if self.offen > 0.0 {
            mix += self.offen * OFFEN_MISCHUNG * (1.0 - mix).max(0.0);
            breite += self.offen * (1.0 - breite).max(0.0);
        }
        let schicht_pegel = schicht_pegel * self.schicht_schutz;
        let pegel = self.pegel;
        let (mitte, seite) = mischgewichte(mix);
        let schicht = if self.schicht == 0 {
            0.0
        } else {
            schicht_pegel.clamp(0.0, 1.0)
        };
        let norm = pegel / (mitte * mitte + 6.0 * seite * seite + schicht * schicht).sqrt();
        let b = breite.clamp(0.0, 1.0);
        // Lage p = Breite·Richtung; Mitte cos(p·π/4), Seite −sin(p·π/4): das Gesetz √2·cos/sin als M/S.
        let paar = |richtung: f32| -> (f32, f32) {
            let (s, co) = (b * richtung * (PI / 4.0)).sin_cos();
            (seite * norm * co, -seite * norm * s)
        };
        let (m0, q0) = paar(FAECHER[0]);
        let (m1, q1) = paar(FAECHER[1]);
        let (m2, q2) = paar(FAECHER[2]);
        [mitte * norm, m0, m1, m2, q0, q1, q2, schicht * norm]
    }

    /// Gate zu: Beide Hüllkurven gehen von ihrem Wert aus in den Ausklang.
    pub fn loslassen(&mut self) {
        if self.stufe_a == RUHE || self.stufe_a == IM_AUSKLANG {
            return;
        }
        self.amp = self.wert_a();
        self.filt = self.wert_f();
        self.stufe_a = IM_AUSKLANG;
        self.stufe_f = IM_AUSKLANG;
    }

    /// Innenwerte: was der letzte Kontrolltakt gestellt hat, und beide Hüllen jetzt.
    pub fn innen(&self, fs: f32) -> Innen {
        let ein = (self.alter as f32 * self.verzug).min(1.0);
        let phase = (f64::from(self.alter) * f64::from(self.lfo_schritt)).fract() as f32;
        Innen {
            filter_hz: self.g_tp.atan() * fs / PI,
            huelle: self.wert_a(),
            filterhuelle: self.wert_f(),
            lfo: dreieck(phase) * ein,
            ton_hz: self.d * fs,
            ..Innen::NICHTS
        }
    }

    /// Ob nichts mehr klingt: Der Verstärker steht auf null, alle Filterzustände sind null.
    #[inline]
    pub fn ruht(&self) -> bool {
        self.stufe_a == RUHE
    }

    /// Die Note ist zu Ende: alles auf null, damit eine ruhende Note exakt still ist.
    #[inline]
    fn verstumme(&mut self) {
        self.amp = 0.0;
        self.filt = 0.0;
        self.fir = [0.0; 2];
        self.hp = [0.0; 4];
        self.tp = [0.0; 8];
        self.stufe_a = RUHE;
        self.stufe_f = RUHE;
    }

    /// Der Kontrolltakt: Glätter, Tonhöhe, Filterkoeffizient, Denormals. Läuft alle acht Frames am Zähler der
    /// Note, darum unabhängig von der Blockgröße.
    #[inline]
    fn kontrolltakt(&mut self, fs: f32) {
        if self.det != self.det_ziel || self.okt != self.okt_ziel || self.k_tp != self.k_ziel {
            let c = -(-TAKT / (fs * GLATT_S)).exp_m1();
            self.det = glaette(self.det, self.det_ziel, c, 1.0e-6);
            self.okt = glaette(self.okt, self.okt_ziel, c, 1.0e-5);
            self.k_tp = glaette(self.k_tp, self.k_ziel, c, 1.0e-6);
        }
        if self.gew != self.gew_ziel {
            let c = -(-TAKT / (fs * GLATT_S)).exp_m1();
            for (g, z) in self.gew.iter_mut().zip(self.gew_ziel) {
                *g = glaette(*g, z, c, 1.0e-7);
            }
        }
        if self.vibrato > 0.0 {
            let ein = (self.alter as f32 * self.verzug).min(1.0);
            let phase = (f64::from(self.alter) * f64::from(self.lfo_schritt)).fract() as f32;
            let ht = self.vibrato * ein * dreieck(phase);
            self.d = (self.d0 * (ht * (1.0 / 12.0)).exp2()).min(D_MAX);
        } else {
            self.d = self.d0;
        }
        let okt = self.okt + self.huelle_okt * self.wert_f();
        // Bewusst min/max statt clamp: Auch ein NaN ergibt hier eine endliche Grenze, und das `clamp` der
        // nächsten Zeile kann nie mit NaN als Grenze in Panik geraten (Callback).
        #[allow(clippy::manual_clamp)]
        let hoch = (0.45 * fs).min(20_000.0).max(20.0);
        let fc = okt.clamp(-10.0, 15.0).exp2().clamp(20.0, hoch);
        self.g_tp = (PI * fc / fs).tan();
        self.raeume();
    }

    /// Ein Frame, beide Seiten. Bei Breite 0 ist `l.to_bits() == r.to_bits()`.
    #[inline]
    pub fn naechstes_stereo(&mut self, fs: f32) -> (f32, f32) {
        if self.stufe_a == RUHE {
            return (0.0, 0.0);
        }
        if self.alter & TAKT_MASKE == 0 {
            self.kontrolltakt(fs.max(1.0));
        }
        self.alter = self.alter.wrapping_add(1);

        // Die sieben Sägen.
        let d = self.d;
        let dd = d * self.det;
        let mut x = [0.0f32; 7];
        for ((u, o), xi) in self.u.iter_mut().zip(VERSATZ.iter()).zip(x.iter_mut()) {
            let di = (d + dd * o).min(D_MAX);
            *xi = saege4(*u, di);
            let weiter = *u + di;
            *u = if weiter >= 1.0 { weiter - 1.0 } else { weiter };
        }
        let g = &self.gew;
        let mut mitte =
            g[0] * x[3] + g[1] * (x[0] + x[6]) + g[2] * (x[1] + x[5]) + g[3] * (x[2] + x[4]);
        let seite = g[4] * (x[0] - x[6]) + g[5] * (x[1] - x[5]) + g[6] * (x[2] - x[4]);
        // Die Schicht: eine Säge im Intervall, in der Mitte.
        if self.schicht != 0 {
            let faktor = SCHICHT_FAKTOR
                .get(usize::from(self.schicht))
                .copied()
                .unwrap_or(1.0);
            let di = (d * faktor).min(D_MAX);
            let u = self.u[7];
            mitte += self.gew[7] * saege4(u, di);
            let weiter = u + di;
            self.u[7] = if weiter >= 1.0 { weiter - 1.0 } else { weiter };
        }
        let (ein_l, ein_r) = if self.mono {
            (mitte, mitte)
        } else {
            (mitte + seite, mitte - seite)
        };

        // Entzerrer, Hochpass, Tiefpass je Seite.
        let el = (1.0 + ENTZERR) * ein_l - ENTZERR * self.fir[0];
        let er = (1.0 + ENTZERR) * ein_r - ENTZERR * self.fir[1];
        self.fir = [ein_l, ein_r];
        let (h1, h2, h3) = svf_koeff(self.g_hp, SQRT_2);
        let [h1l, h2l, h1r, h2r] = &mut self.hp;
        let (v1, v2) = svf(h1l, h2l, el, h1, h2, h3);
        let hl = el - SQRT_2 * v1 - v2;
        let (v1, v2) = svf(h1r, h2r, er, h1, h2, h3);
        let hr = er - SQRT_2 * v1 - v2;
        let (g_tp, k) = (self.g_tp, self.k_tp);
        let (a1, a2, a3) = svf_koeff(g_tp, k);
        let [t1l, t2l, t1r, t2r, t3l, t4l, t3r, t4r] = &mut self.tp;
        let (bl, tl) = svf(t1l, t2l, hl, a1, a2, a3);
        let (br, tr) = svf(t1r, t2r, hr, a1, a2, a3);
        let (yl, yr) = match self.art {
            TP24 => {
                let (b1, b2, b3) = svf_koeff(g_tp, K_BUTTER_B);
                (
                    svf(t3l, t4l, tl, b1, b2, b3).1,
                    svf(t3r, t4r, tr, b1, b2, b3).1,
                )
            }
            TP12 => (tl, tr),
            // Hochpass: was Band- und Tiefpass übrig lassen; 24 dB als zweite Stufe mit der festen Dämpfung.
            HP24 | HP12 => {
                let (el, er) = (hl - k * bl - tl, hr - k * br - tr);
                if self.art == HP12 {
                    (el, er)
                } else {
                    let (b1, b2, b3) = svf_koeff(g_tp, K_BUTTER_B);
                    let (v1l, v2l) = svf(t3l, t4l, el, b1, b2, b3);
                    let (v1r, v2r) = svf(t3r, t4r, er, b1, b2, b3);
                    (el - K_BUTTER_B * v1l - v2l, er - K_BUTTER_B * v1r - v2r)
                }
            }
            _ => (k * bl, k * br),
        };
        let faktor = self.wert_a();
        let (aus_l, aus_r) = (yl * faktor, yr * faktor);

        // Nach dem ausgegebenen Wert: die Hüllkurven.
        self.schritt_huellen();
        if !(aus_l.is_finite() && aus_r.is_finite()) {
            // Ein ungültiger Zustand endet still, statt NaN weiterzutragen.
            self.verstumme();
            return (0.0, 0.0);
        }
        (aus_l, aus_r)
    }

    /// Beide Hüllkurven einen Frame weiter (der Abstand zum Stufenziel schrumpft um seinen Faktor).
    #[inline]
    fn schritt_huellen(&mut self) {
        match self.stufe_a {
            IM_ANSTIEG => {
                self.amp -= self.amp * self.c[C_AA];
                if ANSTIEG_ZIEL + self.amp >= 1.0 {
                    self.amp = 1.0 - self.halten_a;
                    self.stufe_a = IM_ABFALL;
                }
            }
            IM_ABFALL => {
                self.amp -= self.amp * self.c[C_AD];
                if self.amp.abs() < REST_NULL {
                    self.amp = 0.0;
                }
                // Halten 0 (Pluck, Stab): Die Note endet, sobald sie verklungen ist, nicht erst am Note-aus.
                if self.halten_a == 0.0 && self.amp < HUELLE_NULL {
                    self.verstumme();
                    return;
                }
            }
            IM_AUSKLANG => {
                self.amp -= self.amp * self.c[C_AR];
                if self.amp < HUELLE_NULL {
                    self.verstumme();
                    return;
                }
            }
            _ => {}
        }
        match self.stufe_f {
            IM_ANSTIEG => {
                self.filt -= self.filt * self.c[C_FA];
                if ANSTIEG_ZIEL + self.filt >= 1.0 {
                    self.filt = 1.0 - self.halten_f;
                    self.stufe_f = IM_ABFALL;
                }
            }
            IM_ABFALL => {
                self.filt -= self.filt * self.c[C_FD];
                if self.filt.abs() < REST_NULL {
                    self.filt = 0.0;
                }
            }
            IM_AUSKLANG => {
                self.filt -= self.filt * self.c[C_AR];
                if self.filt.abs() < REST_NULL {
                    self.filt = 0.0;
                }
            }
            _ => {}
        }
    }

    /// Setzt subnormale Zustände auf null (nie FTZ). Im Kontrolltakt und je Block dasselbe.
    #[inline]
    fn raeume(&mut self) {
        for z in self.tp.iter_mut().chain(&mut self.hp).chain(&mut self.fir) {
            if z.is_subnormal() {
                *z = 0.0;
            }
        }
        if self.amp.is_subnormal() {
            self.amp = 0.0;
        }
        if self.filt.is_subnormal() {
            self.filt = 0.0;
        }
    }

    /// Einmal je Block gegen Denormals (dieselbe Säuberung wie im Kontrolltakt, darum blockunabhängig).
    pub fn saeubere(&mut self) {
        self.raeume();
    }

    #[cfg(test)]
    /// Die Phaseninkremente der sieben Sägen (für die Prüfvektoren).
    pub fn inkremente(&self) -> [f32; 7] {
        let dd = self.d * self.det;
        let mut aus = [0.0; 7];
        for (a, o) in aus.iter_mut().zip(VERSATZ) {
            *a = self.d + dd * o;
        }
        aus
    }

    #[cfg(test)]
    /// Hüllkurvenwerte und Stufen (für die Prüfvektoren).
    pub fn sicht(&self) -> (f32, f32, u8, u8) {
        (self.wert_a(), self.wert_f(), self.stufe_a, self.stufe_f)
    }

    #[cfg(test)]
    /// Ob alle Zustände exakt null sind (für den Prüfvektor „nach dem Ausklang still“).
    pub fn zustaende_null(&self) -> bool {
        self.amp == 0.0
            && self.filt == 0.0
            && self
                .tp
                .iter()
                .chain(&self.hp)
                .chain(&self.fir)
                .all(|z| *z == 0.0)
    }
}
