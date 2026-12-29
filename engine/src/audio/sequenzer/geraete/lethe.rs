//! Signalfluss je Frame: Tonhöhe `p` (Gleiten) + Stimmung + Tonhöhenhüllkurve + LFO → Oszillator 1 mit Säge und Puls (Breite,
//! PWM aus dem LFO), Oszillator 2 als Säge im eingestellten Abstand, beide bandbegrenzt mit PolyBLEP → Sub aus der Phase von
//! Oszillator 1 geteilt (−1 Okt. Rechteck, −2 Okt. Rechteck, −2 Okt. schmaler Puls, −1 Okt. Sinus, 0 Okt. Sinus), Rauschen →
//! Mischer → Vorstufe (Pegel in den sättigenden Filtereingang) → Tiefpass 24 dB/Okt. als Kaskade aus vier TPT-Gliedern mit
//! verzögerungsfreier Rückkopplung (Zavalishin, „The Art of VA Filter Design“) → Verstärker mit ADSR oder Gate.

use super::bausteine::{Rauschen, gleite, riss, splitmix32, toward, toward_faktor, umlauf};
use super::trommeln::Werte;
use super::{AKZENT_AB, Innen, Takt};

/// Indizes der Tafel `monoota`.
const STIMMUNG: usize = 0;
const BREITE: usize = 1;
const PWM: usize = 2;
const OSZ2_TON: usize = 3;
const TONHUELLE: usize = 4;
const TONZEIT: usize = 5;
const SAEGE: usize = 6;
const PULS: usize = 7;
const OSZ2: usize = 8;
const SUB: usize = 9;
const SUB_ART: usize = 10;
const RAUSCHEN: usize = 11;
const FILTER_HZ: usize = 12;
const RESONANZ: usize = 13;
const HUELLKURVE: usize = 14;
const TONFOLGE: usize = 15;
const VORSTUFE: usize = 16;
const ANSTIEG: usize = 17;
const ABFALL: usize = 18;
const HALTEN: usize = 19;
const AUSKLANG: usize = 20;
const VCA_ART: usize = 21;
const LFO_TEMPO: usize = 22;
const LFO_FORM: usize = 23;
const LFO_TON: usize = 24;
const LFO_FILTER: usize = 25;
const GLEITEN: usize = 26;
const GLEIT_ART: usize = 27;
const AKZENT: usize = 28;
/// Die drei Club-Regler auf den freien Plätzen des Laufzeitblocks; ohne Tafeleintrag stehen sie auf 0.
const DYNAMIK: usize = 29;
const STARTPHASE: usize = 30;
const STEILHEIT: usize = 31;
/// LFO im Takt und die Hüllkurve des Filters.
const LFO_TAKT: usize = 32;
const LFO_START: usize = 33;
const FILTERHUELLE: usize = 34;
const F_ANSTIEG: usize = 35;
const F_ABFALL: usize = 36;
const F_HALTEN: usize = 37;
const F_AUSKLANG: usize = 38;
/// Riss, Rückführung, Bass halten, Schwarm, Alter und die feine Welle.
const RISS: usize = 39;
const RISS_HUB: usize = 40;
const RUECKFUEHRUNG: usize = 41;
const BASS_HALTEN: usize = 42;
const SCHWARM: usize = 43;
const ALTER: usize = 44;
const WELLE: usize = 45;
/// Nachfedern des LFO.
const NACHFEDERN: usize = 46;

/// Perioden des LFO je Takt je Stufe von `lethe.lfoSync`: vier und zwei Takte, ganze, punktierte Halbe, Halbe,
/// punktierte Viertel, Halbtriole, Viertel, punktierte Achtel, Vierteltriole, Achtel, Achteltriole, Sechzehntel,
/// Zweiunddreißigstel.
pub(super) const LFO_JE_TAKT: [f32; 15] = [
    0.0,
    0.25,
    0.5,
    1.0,
    4.0 / 3.0,
    2.0,
    8.0 / 3.0,
    3.0,
    4.0,
    16.0 / 3.0,
    6.0,
    8.0,
    12.0,
    16.0,
    32.0,
];

/// Neustart des LFO.
const START_NOTE: u8 = 1;
const START_TAKT: u8 = 2;

/// Nachfedern: So viel des Ausschlags bleibt je Periode mindestens (bei 1 steht der LFO nach einer Periode fast), und ab
/// hier ist er in Ruhe.
const FEDER_REST: f32 = 0.02;
const FEDER_NULL: f32 = 1e-5;

const DYN_BEZUG: f32 = 100.0;
const DYN_PEGEL_EXP: f32 = 1.4;
const DYN_HUELLE_EXP: f32 = 0.5;
/// Dynamik unter diesem Wert ist aus (auch subnormal).
const DYN_AB: f32 = 1e-6;
/// Die Startphase wird nur gesetzt, wenn der Verstärker unter −60 dB steht: Der Sprung der Phase und der leeren
/// Filterzustände liegt dann mindestens 60 dB unter dem Pegel des Tons (bei Gate 8,6 ms nach dem Notenende).
const PHASE_STILL: f32 = 1e-3;

/// ln(6): Der Anstieg läuft gegen 1,2 und erreicht 1 nach genau der eingestellten Zeit.
const LN_SECHS: f64 = 1.791_759_469_228_055;
/// Ziel des Anstiegs (analog: der Kondensator lädt gegen mehr als den Umschaltpunkt).
const ANSTIEG_ZIEL: f64 = 1.2;
/// Glättung der sofort wirkenden Regler; die Gate-Rampe des Verstärkers und der Akzent folgen mit einem Viertel davon
/// (1,25 ms).
const GLATT_S: f64 = 0.005;
/// Unter diesem Wert ist die Hüllkurve im Ausklang null (−100 dB).
const HUELLE_NULL: f32 = 1e-5;
/// Unter diesem Betrag sind Filterzustände, Hüllkurve, Gleit- und Tonhöhenabstand null (Denormals).
const KLEIN: f32 = 1e-30;
/// Gleitabstand und Tonhöhenhüllkurve unter diesem Betrag (Halbtöne) sind am Ziel.
const TON_NULL: f32 = 1e-6;
/// Frequenzschutz der Oszillatoren wie bei Charon (0,40 … 0,45 · Fs).
const SCHUTZ_AB: f64 = 0.40;
const SCHUTZ_BIS: f64 = 0.45;
/// Rückkopplung bei Resonanz 1: knapp über 4, damit der Vierpol selbst schwingt und die Sättigung ihn hält.
const K_MAX: f64 = 4.2;
/// Eingangspegel in den Filter vor der Vorstufe.
const EINGANG: f64 = 0.5;
/// Schwarm: Pegel jeder der zwei Sägen bei voller Menge, ihr Abstand in Cent (`6 + 20 · Menge`), und um wie viel enger die
/// untere steht (so wiederholt sich die Schwebung nicht).
const SCHWARM_PEGEL: f64 = 0.7;
const SCHWARM_CENT_AB: f32 = 6.0;
const SCHWARM_CENT_HUB: f32 = 20.0;
const SCHWARM_UNTEN: f32 = 0.93;
/// Rückführung bei voller Menge: Druck in die Sättigung, Pegel vor dem Filter, der Hochpass davor und der Ausgleich der
/// dicken Seite (sonst würde es dort bis 6 LU lauter).
const RUECK_DRUCK: f64 = 3.0;
const RUECK_PEGEL: f64 = 0.6;
const RUECK_HOCHPASS_HZ: f64 = 120.0;
const RUECK_AUSGLEICH: f64 = 0.5;
/// Alter bei voller Menge: Abweichung jedes Tons in Halbtönen, in Oktaven am Filter und im Verhältnis der Zeiten.
const ALTER_TON: f32 = 0.03;
const ALTER_OKT: f32 = 0.05;
const ALTER_ZEIT: f32 = 0.08;
/// Entzerrer der feinen Welle `(1 + a)·x[n] − a·x[n−1]`: hebt, was der B-Spline in den Höhen senkt (wie Makaria).
const ENTZERR: f64 = 0.5;
/// Pulsbreite: schmalster Wert und Hub der PWM (bei voller Menge von der Breite bis 0,05).
const BREITE_MIN: f64 = 0.05;
const BREITE_HUB: f64 = 0.225;
/// Akzent bei Menge 1: Pegel +6 dB, Filter +2 Oktaven entlang der Hüllkurve.
const AKZENT_PEGEL: f64 = 0.995_262_315_4;
const AKZENT_OKT: f64 = 2.0;

/// Stufen der Hüllkurve.
const RUHE: u8 = 0;
const IM_ANSTIEG: u8 = 1;
const IM_ABFALL: u8 = 2;
const IM_AUSKLANG: u8 = 3;

/// Gleitarten.
const GLEITEN_AUS: u8 = 0;
const GLEITEN_IMMER: u8 = 2;

#[inline]
fn blep(u: f64, d: f64) -> f64 {
    if u < d {
        let t = 1.0 - u / d;
        -(t * t)
    } else if u > 1.0 - d {
        let t = 1.0 + (u - 1.0) / d;
        t * t
    } else {
        0.0
    }
}

/// Sägezahn mit PolyBLEP: `2u − 1 − blep(u, d)`.
#[inline]
pub(super) fn saege(u: f64, d: f64) -> f64 {
    2.0 * u - 1.0 - blep(u, d)
}

/// Puls der Breite `w` mit PolyBLEP an beiden Flanken, ohne Gleichanteil: oben `1`, unten `−1`, minus `2w − 1`.
#[inline]
pub(super) fn puls(u: f64, d: f64, w: f64) -> f64 {
    let roh = if u < w { 1.0 } else { -1.0 };
    let versetzt = umlauf(u - w);
    roh + blep(u, d) - blep(versetzt, d) - (2.0 * w - 1.0)
}

/// Dreieck aus der Phase, beginnt bei 0 und steigt.
#[inline]
fn dreieck(u: f64) -> f64 {
    if u < 0.25 {
        4.0 * u
    } else if u < 0.75 {
        2.0 - 4.0 * u
    } else {
        4.0 * u - 4.0
    }
}

/// Weiche Sättigung `x(27 + x²)/(27 + 9x²)`, ab |x| = 3 genau ±1 (stetig, Steigung 1 im Ursprung).
#[inline]
fn saettige(x: f64) -> f64 {
    if x <= -3.0 {
        -1.0
    } else if x >= 3.0 {
        1.0
    } else {
        let q = x * x;
        x * (27.0 + q) / (27.0 + 9.0 * q)
    }
}

/// Die Stammfunktion von `saettige(x) − x`.
#[inline]
fn stamm_krumm(x: f64) -> f64 {
    let q = x * x;
    let ganz = if q >= 9.0 {
        // 1/2 + 4/3·ln 4 am Knick, danach wächst sie mit der Begrenzung auf eins.
        x.abs() - 3.0 + 2.348_392_481_493_187
    } else {
        q / 18.0 + (4.0 / 3.0) * (1.0 + q / 3.0).ln()
    };
    ganz - 0.5 * q
}

/// Wie weit der halbe Schritt in [`saettige_fein`] unverändert durchläuft (die Sättigung selbst endet bei eins).
const SCHRITT_FREI: f64 = 1.4;

/// [`saettige`] mit gemitteltem Knick: Der gerade Anteil läuft unverändert durch, nur der krumme steht als Mittel über den
/// Schritt von `vorher` bis `x`. Das senkt die Spiegelungen um rund 13 dB und verstimmt die Resonanz nicht.
///
/// Der gerade Anteil ist das Mittel plus ein halber Schritt.
#[inline]
fn saettige_fein(x: f64, vorher: f64) -> f64 {
    let schritt = x - vorher;
    let mitte = 0.5 * (x + vorher);
    let krumm = if schritt.abs() < 1e-4 {
        saettige(mitte) - mitte
    } else {
        (stamm_krumm(x) - stamm_krumm(vorher)) / schritt
    };
    let halb = 0.5 * schritt;
    let zuviel = halb.abs() - SCHRITT_FREI;
    let halb = if zuviel > 0.0 {
        (SCHRITT_FREI + zuviel / (1.0 + zuviel / SCHRITT_FREI)).copysign(halb)
    } else {
        halb
    };
    mitte + krumm + halb
}

/// Ein TPT-Glied erster Ordnung: `v = (x − s)·G`, `y = v + s`, neuer Zustand `y + v`.
#[inline]
fn glied(x: f64, s: f64, g: f64) -> (f64, f64) {
    let v = (x - s) * g;
    let y = v + s;
    (y, y + v)
}

/// Frequenzschutz: 1 bis 0,40·Fs, eine halbe Kosinuskurve bis 0,45·Fs, darüber 0.
#[inline]
fn schutz(freq: f64, f: f64) -> f64 {
    if freq <= SCHUTZ_AB * f {
        1.0
    } else if freq >= SCHUTZ_BIS * f {
        0.0
    } else {
        let x = (freq - SCHUTZ_AB * f) / ((SCHUTZ_BIS - SCHUTZ_AB) * f);
        0.5 * (1.0 + (core::f64::consts::PI * x).cos())
    }
}

/// Eine Stufe aus einem begrenzten Reglerwert.
#[inline]
fn stufe_aus(wert: f32, hoechste: u8) -> u8 {
    if wert.is_finite() {
        wert.round().clamp(0.0, f32::from(hoechste)) as u8
    } else {
        0
    }
}

/// Setzt einen kleinen Betrag auf null.
#[inline]
fn klein_null(x: &mut f32, grenze: f32) {
    if x.abs() < grenze {
        *x = 0.0;
    }
}

/// Die Faktoren der Anschlagsdynamik für Pegel und Filterhüllkurve: `(v/100)^(1,4·a)` und `(v/100)^(0,5·a)`, `a`
/// auf 0 bis 1 begrenzt. Unter [`DYN_AB`] (auch nicht endlich oder subnormal) genau `(1, 1)`. Zwei `powf` je
/// Anschlag, nie je Frame.
#[inline]
fn dynamik(velocity: u8, a: f32) -> (f32, f32) {
    if a.is_finite() && a >= DYN_AB {
        let a = a.min(1.0);
        let v = f32::from(velocity.max(1)) / DYN_BEZUG;
        (v.powf(DYN_PEGEL_EXP * a), v.powf(DYN_HUELLE_EXP * a))
    } else {
        (1.0, 1.0)
    }
}

/// Der Laufzustand einer Lethe-Instanz: 376 B, das größte Modell im Platz der Stimme; das feste Feld bleibt bei
/// höchstens 384 B (`geraete/mod.rs`, Test `groesse_lethe`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lethe {
    /// Phase von Oszillator 1 in `[0, 1)`; aus ihr entsteht auch der Sub.
    u: f64,
    /// Phase des LFO im Takt (nur dann geführt; `lfo_u` ist ihre Kopie).
    lfo_fein: f64,
    /// Tonhöhe = `ziel + ab`; `ab` gleitet gegen null (als Abstand, damit `f32` nicht vor dem Ziel stehen bleibt).
    /// Das Ziel ist immer eine ganze Note.
    ab: f32,
    ziel: u8,
    /// Pegel der ADSR.
    huelle: f32,
    /// Phase des LFO und von Oszillator 2.
    lfo_u: f32,
    u2: f32,
    /// Zustände der vier TPT-Glieder.
    s: [f32; 4],
    /// Pegel der Gate-Rampe.
    vca: f32,
    /// Gehaltener Zufallswert des LFO.
    lfo_halt: f32,
    /// Tonhöhenhüllkurve in Halbtönen, läuft gegen null.
    tonhuelle: f32,
    /// Akzent: wirksamer Wert und Ziel (Menge dieses Tons, 0 ohne Akzent). Das Ziel setzt der Neuanschlag, der Wert
    /// folgt ihm mit der Gate-Rampe (1,25 ms), damit ein Neuanschlag in den Ausklang nicht um bis zu 6 dB und zwei
    /// Oktaven Filter in einem Sample springt.
    akzent: f32,
    akzent_ziel: f32,
    /// Dynamik: Pegelfaktor dieses Tons und sein Ziel. 1 heisst aus.
    dyn_pegel: f32,
    dyn_pegel_ziel: f32,
    /// Faktor auf die Tiefe der Filterhüllkurve; er springt am Anschlag (eine sprunghafte Grenzfrequenz lässt den
    /// Ausgang der TPT-Glieder stetig). 1 heisst aus.
    dyn_huelle: f32,
    /// Geglättet: log2 Filter, Resonanz, Hüllkurve (Okt), Pulsbreite, Säge, Puls, Osz 2, Sub, Vorstufe (linear),
    /// Tonfolge, LFO auf Filter, PWM, Rauschen.
    glatt: [f32; 13],
    glatt_ziel: [f32; 13],
    /// Sofort und ohne Glättung: Tonhöhe ändert sich phasenstetig, ein Sprung dort knackt nicht.
    stimmung: f32,
    osz2_faktor: f32,
    lfo_ton: f32,
    halten: f32,
    lfo_schritt: f32,
    /// LFO-Perioden je Takt (0: der LFO läuft in Hz) und Frames je Takt (0: Tempo unbekannt).
    lfo_pulse: f32,
    takt: f32,
    lfo_rest: f32,
    lfo_lambda: f32,
    /// Die gewählte Startphase gilt bei jeder Note, nicht erst nach Stille.
    phase_neu: bool,
    /// Riss, Rückführung, Bass halten und Schwarm: geglättet wie `glatt`, und ihre Ziele.
    mehr: [f32; 4],
    mehr_ziel: [f32; 4],
    /// Hub des Risses in Halbtönen: Er folgt der Hülle des Filters.
    riss_hub: f32,
    /// Phasen der zwei Sägen des Schwarms und ihr Verhältnis zu Oszillator 1.
    schwarm_u: [f32; 2],
    schwarm_faktor: [f32; 2],
    /// Letzter Wert der feinen Oszillatoren; Ausgang ohne Tiefbass und der Tiefpass davor (Rückführung).
    fein_alt: f32,
    rueck: f32,
    rueck_tief: f32,
    /// Alter: Abweichung dieses Tons in Halbtönen, in Oktaven und als Faktor der Zeiten, dazu die Saat der nächsten.
    alter_ton: f32,
    alter_okt: f32,
    alter_zeit: f32,
    alter_saat: u32,
    fein: bool,
    fein_lief: bool,
    /// Letzter Eingang der Leiter (für [`saettige_fein`]).
    ein_alt: f32,
    /// Eigene Hüllkurve des Filters: Pegel, Haltewert, Faktoren für Anstieg, Abfall und Ausklang.
    fh: f32,
    fh_halten: f32,
    fh_c: [f32; 3],
    c_anstieg: f32,
    c_abfall: f32,
    c_ausklang: f32,
    c_gleiten: f32,
    c_tonzeit: f32,
    c_glatt: f32,
    rauschen: Rauschen,
    /// Zähler der Perioden von Oszillator 1: aus ihm entsteht der Sub.
    teiler: u8,
    /// Sub-Art (0 −1 Okt. ▭, 1 −2 Okt. ▭, 2 −2 Okt. Puls 25 %, 3 −1 Okt. Sinus, 4 0 Okt.
    /// Sinus).
    sub_art: u8,
    sub_art_ziel: u8,
    /// LFO-Form (0 Dreieck, 1 Rechteck, 2 Zufall je Periode, 3 Rauschen); die neue gilt ab der nächsten LFO-Periode.
    lfo_form: u8,
    lfo_form_ziel: u8,
    /// Verstärker: 0 Hüllkurve, 1 Gate. Die neue Art gilt beim nächsten Anschlag einer ruhenden Instanz; von der
    /// Hüllkurve auf das Gate auch mitten im Klang, dann beginnt die Gate-Rampe beim Pegel der Hüllkurve.
    vca_art: u8,
    vca_art_ziel: u8,
    /// Steilheit: 0 24 dB/Okt. (Abgriff nach dem vierten Glied), 1 12 dB/Okt. (nach dem zweiten); die neue gilt wie
    /// die Verstärkerart beim nächsten Anschlag einer ruhenden Instanz, ein Wechsel im Klang springt nie.
    steil: u8,
    steil_ziel: u8,
    /// Gleiten: 0 aus, 1 nur gebunden, 2 immer.
    gleit_art: u8,
    /// Neustart des LFO: 0 frei, 1 je Note, 2 am Takt.
    lfo_start: u8,
    /// Ob der Filter seiner eigenen Hüllkurve folgt; die Wahl gilt ab dem nächsten Anschlag.
    fh_eigen: bool,
    fh_eigen_ziel: bool,
    fh_stufe: u8,
    stufe: u8,
    gate: bool,
    gespielt: bool,
}

impl Lethe {
    /// Eine Instanz in Ruhe bei der Rate `fs`, Rauschen mit der Saat der Spur.
    pub fn neu(fs: f32, saat: u32) -> Self {
        let f = f64::from(fs.max(1.0));
        let mut l = Self {
            u: 0.0,
            lfo_fein: 0.0,
            ab: 0.0,
            ziel: 48,
            huelle: 0.0,
            lfo_u: 0.0,
            u2: 0.0,
            s: [0.0; 4],
            vca: 0.0,
            lfo_halt: 0.0,
            tonhuelle: 0.0,
            akzent: 0.0,
            akzent_ziel: 0.0,
            dyn_pegel: 1.0,
            dyn_pegel_ziel: 1.0,
            dyn_huelle: 1.0,
            glatt: [0.0; 13],
            glatt_ziel: [0.0; 13],
            stimmung: 0.0,
            osz2_faktor: 1.0,
            lfo_ton: 0.0,
            halten: 0.0,
            lfo_schritt: 0.0,
            lfo_pulse: 0.0,
            takt: 0.0,
            lfo_rest: 1.0,
            lfo_lambda: 0.0,
            phase_neu: false,
            mehr: [0.0, 0.0, 0.5, 0.0],
            mehr_ziel: [0.0, 0.0, 0.5, 0.0],
            riss_hub: 0.0,
            schwarm_u: [0.31, 0.67],
            schwarm_faktor: [1.0; 2],
            fein_alt: 0.0,
            rueck: 0.0,
            rueck_tief: 0.0,
            alter_ton: 0.0,
            alter_okt: 0.0,
            alter_zeit: 1.0,
            alter_saat: saat,
            fein: false,
            fein_lief: false,
            ein_alt: 0.0,
            fh: 0.0,
            fh_halten: 0.0,
            fh_c: [1.0; 3],
            c_anstieg: 1.0,
            c_abfall: 1.0,
            c_ausklang: 1.0,
            c_gleiten: 1.0,
            c_tonzeit: 1.0,
            c_glatt: toward_faktor(f, GLATT_S) as f32,
            rauschen: Rauschen::neu(saat),
            teiler: 0,
            sub_art: 0,
            sub_art_ziel: 0,
            lfo_form: 0,
            lfo_form_ziel: 0,
            vca_art: 0,
            vca_art_ziel: 0,
            steil: 0,
            steil_ziel: 0,
            gleit_art: 0,
            lfo_start: 0,
            fh_eigen: false,
            fh_eigen_ziel: false,
            fh_stufe: RUHE,
            stufe: RUHE,
            gate: false,
            gespielt: false,
        };
        l.starte_mit(fs, &super::vorgaben(super::GeraeteStimme::MonoOta));
        l
    }

    /// Übernimmt den Reglerblock: sofort wirkende Regler als Ziel der 5-ms-Glättung (Filter logarithmisch, Vorstufe
    /// linear; Stimmung, Abstand von Osz. 2 und LFO auf Ton ungeglättet, sie ändern die Tonhöhe phasenstetig), die
    /// Zeiten für den nächsten Wert ihrer Hüllkurve, die Sub-Form am gemeinsamen Anfang der Sub-Perioden, die LFO-Form
    /// ab der nächsten LFO-Periode, die Verstärkerart beim nächsten Anschlag. Die Werte sind auf die Tafel begrenzt.
    pub fn setze_werte(&mut self, fs: f32, werte: &Werte) {
        let f = f64::from(fs.max(1.0));
        // Ein subnormaler Reglerwert (etwa über MCP) würde je Frame mitgerechnet: als 0 übernehmen.
        let werte = &werte.map(|x| if x.is_subnormal() { 0.0 } else { x });
        let zeit = |i: usize| f64::from(werte[i]);
        let gealtert = |i: usize| f64::from(werte[i]) * f64::from(self.alter_zeit);
        self.glatt_ziel = [
            werte[FILTER_HZ].max(1.0).log2(),
            werte[RESONANZ],
            werte[HUELLKURVE],
            werte[BREITE],
            werte[SAEGE],
            werte[PULS],
            werte[OSZ2],
            werte[SUB],
            10f32.powf(werte[VORSTUFE] / 20.0),
            werte[TONFOLGE],
            werte[LFO_FILTER],
            werte[PWM],
            werte[RAUSCHEN],
        ];
        self.mehr_ziel = [
            werte[RISS],
            werte[RUECKFUEHRUNG],
            0.5 + 0.5 * f32::from(stufe_aus(werte[BASS_HALTEN], 1)),
            werte[SCHWARM],
        ];
        self.riss_hub = werte[RISS_HUB];
        self.fein = stufe_aus(werte[WELLE], 1) == 1;
        let cent = (SCHWARM_CENT_AB + SCHWARM_CENT_HUB * werte[SCHWARM]) / 1200.0;
        self.schwarm_faktor = [cent.exp2(), (-SCHWARM_UNTEN * cent).exp2()];
        self.stimmung = werte[STIMMUNG];
        self.osz2_faktor = (werte[OSZ2_TON] / 12.0).exp2();
        self.lfo_ton = werte[LFO_TON];
        self.halten = werte[HALTEN];
        self.lfo_schritt = (zeit(LFO_TEMPO) / f) as f32;
        self.c_anstieg = toward_faktor(f, zeit(ANSTIEG) / LN_SECHS) as f32;
        self.c_abfall = toward_faktor(f, gealtert(ABFALL)) as f32;
        self.c_ausklang = toward_faktor(f, gealtert(AUSKLANG)) as f32;
        self.c_gleiten = toward_faktor(f, zeit(GLEITEN)) as f32;
        self.c_tonzeit = toward_faktor(f, zeit(TONZEIT)) as f32;
        self.sub_art_ziel = stufe_aus(werte[SUB_ART], 4);
        self.lfo_form_ziel = stufe_aus(werte[LFO_FORM], 3);
        self.vca_art_ziel = stufe_aus(werte[VCA_ART], 1);
        self.steil_ziel = stufe_aus(werte[STEILHEIT], 1);
        self.gleit_art = stufe_aus(werte[GLEIT_ART], 2);
        let pulse = LFO_JE_TAKT
            .get(usize::from(stufe_aus(werte[LFO_TAKT], 14)))
            .copied()
            .unwrap_or(0.0);
        if pulse > 0.0 && self.lfo_pulse == 0.0 {
            self.lfo_fein = f64::from(self.lfo_u);
        }
        self.lfo_pulse = pulse;
        self.lfo_start = stufe_aus(werte[LFO_START], 2);
        self.lfo_lambda = if werte[NACHFEDERN] > 0.0 {
            -(1.0 - werte[NACHFEDERN]).max(FEDER_REST).ln()
        } else {
            0.0
        };
        self.phase_neu = stufe_aus(werte[STARTPHASE], 8) > 4;
        self.fh_eigen_ziel = stufe_aus(werte[FILTERHUELLE], 1) == 1;
        if self.fh_eigen_ziel {
            self.fh_halten = werte[F_HALTEN];
            self.fh_c = [
                toward_faktor(f, zeit(F_ANSTIEG) / LN_SECHS) as f32,
                toward_faktor(f, gealtert(F_ABFALL)) as f32,
                toward_faktor(f, zeit(F_AUSKLANG)) as f32,
            ];
        }
    }

    /// Das Tempo des Sequenzers: Frames je Takt für den LFO im Takt. Echtzeit-fest: ein Vergleich.
    #[inline]
    pub fn tempo(&mut self, takt: Takt) {
        if takt.frames.is_finite() && takt.frames > 0.0 {
            self.takt = takt.frames;
        }
    }

    /// Der Neustart des LFO nach einem Anschlag (`neu`) oder einer Bindung: je Note beginnt die Periode mit dem Anschlag,
    /// am Takt folgt die Phase der Lage im Lauf. „Frei“ ändert nichts. Form und Zufallswert der neuen Periode gelten
    /// sofort.
    pub fn starte_lfo(&mut self, takt: Takt, neu: bool) {
        let phase = match self.lfo_start {
            START_NOTE if neu => 0.0,
            START_TAKT if takt.frames > 0.0 => {
                let je_takt = if self.lfo_pulse > 0.0 {
                    f64::from(self.lfo_pulse)
                } else {
                    f64::from(self.lfo_schritt) * f64::from(takt.frames)
                };
                let p = takt.lage * je_takt;
                if p.is_finite() { p - p.floor() } else { 0.0 }
            }
            _ => return,
        };
        self.lfo_fein = phase;
        self.lfo_u = phase as f32;
        if neu {
            self.lfo_form = self.lfo_form_ziel;
            self.lfo_halt = self.rauschen.naechstes();
        }
    }

    /// Eine neue Instanz beginnt mit den Werten ihrer Spur, ohne von den Vorgaben her zu gleiten (wie Charon).
    pub fn starte_mit(&mut self, fs: f32, werte: &Werte) {
        self.setze_werte(fs, werte);
        self.glatt = self.glatt_ziel;
        self.mehr = self.mehr_ziel;
        self.sub_art = self.sub_art_ziel;
        self.lfo_form = self.lfo_form_ziel;
        self.vca_art = self.vca_art_ziel;
        self.steil = self.steil_ziel;
        self.fh_eigen = self.fh_eigen_ziel;
    }

    /// Ein neues Tonziel; `gleitet` hält die erreichte Tonhöhe und gleitet von dort, sonst springt sie.
    #[inline]
    fn ziele(&mut self, note: u8, gleitet: bool) {
        self.ab = if gleitet {
            f32::from(self.ziel) + self.ab - f32::from(note)
        } else {
            0.0
        };
        self.ziel = note;
    }

    /// Phase und Filter bleiben, ausser eine Startphase ist gewählt und der Verstärker steht unter [`PHASE_STILL`].
    pub fn anschlag(&mut self, fs: f32, note: u8, velocity: u8, werte: &Werte) {
        let still = !self.gespielt || self.ruht();
        self.altere(werte[ALTER]);
        self.setze_werte(fs, werte);
        if still {
            if self.vca_art == 1 && self.vca_art_ziel == 0 {
                self.huelle = 0.0;
            }
            self.vca_art = self.vca_art_ziel;
            self.steil = self.steil_ziel;
        } else if self.vca_art == 0 && self.vca_art_ziel == 1 {
            // Mitten im Klang von der Hüllkurve auf das Gate: Die Rampe beginnt beim Pegel der Hüllkurve, stetig.
            self.vca = self.huelle;
            self.vca_art = 1;
        }
        if self.fh_eigen_ziel {
            if still {
                self.fh = 0.0;
            } else if !self.fh_eigen {
                // Mitten im Klang auf die eigene Hüllkurve: Sie beginnt, wo der Filter gerade steht.
                self.fh = self.huelle;
            }
            self.fh_stufe = IM_ANSTIEG;
        }
        self.fh_eigen = self.fh_eigen_ziel;
        self.setze_startphase(werte[STARTPHASE]);
        let gleitet = self.gleit_art == GLEITEN_IMMER && self.gespielt;
        self.ziele(note, gleitet);
        self.tonhuelle = werte[TONHUELLE];
        let menge = werte[AKZENT];
        self.akzent_ziel = if velocity >= AKZENT_AB && !menge.is_subnormal() {
            menge
        } else {
            0.0
        };
        let (dyn_pegel, dyn_huelle) = dynamik(velocity, werte[DYNAMIK]);
        self.dyn_pegel_ziel = dyn_pegel;
        self.dyn_huelle = dyn_huelle;
        if still {
            self.akzent = self.akzent_ziel;
            self.dyn_pegel = self.dyn_pegel_ziel;
        }
        // Ein Anschlag spannt das Gummi neu, auch wenn die Phase des LFO frei weiterläuft.
        self.lfo_rest = 1.0;
        self.gespielt = true;
        self.gate = true;
        self.stufe = IM_ANSTIEG;
    }

    /// Alter: jeder Anschlag zieht seine eigene kleine Abweichung in Höhe, Filter und Zeiten. Bei Menge 0 gilt genau (0,
    /// 0, 1). Echtzeit-fest: Ganzzahlrechnung.
    fn altere(&mut self, menge: f32) {
        if !menge.is_finite() || menge < DYN_AB {
            (self.alter_ton, self.alter_okt, self.alter_zeit) = (0.0, 0.0, 1.0);
            return;
        }
        let menge = menge.min(1.0);
        let mut wurf = || {
            self.alter_saat = splitmix32(self.alter_saat);
            (self.alter_saat >> 8) as f32 * (1.0 / 8_388_608.0) - 1.0
        };
        let (ton, okt, zeit) = (wurf(), wurf(), wurf());
        self.alter_ton = ALTER_TON * menge * ton;
        self.alter_okt = ALTER_OKT * menge * okt;
        self.alter_zeit = 1.0 + ALTER_ZEIT * menge * zeit;
    }

    /// Ob die nächste nicht gebundene Note eine neue Instanz in Ruhe bekommt, statt diese zu übernehmen: Startphase bei jeder
    /// Note. Wer immer gleitet, braucht seine Tonhöhe und behält die Instanz.
    #[inline]
    pub fn beginnt_neu(&self) -> bool {
        self.phase_neu && self.gleit_art != GLEITEN_IMMER
    }

    #[inline]
    fn setze_startphase(&mut self, wert: f32) {
        let art = stufe_aus(wert, 8);
        if art == 0 {
            return;
        }
        let pegel = if self.vca_art == 0 {
            self.huelle
        } else {
            self.vca
        };
        if pegel >= PHASE_STILL {
            return;
        }
        let u = f64::from((art - 1) % 4) * 0.25;
        self.u = u;
        self.u2 = u as f32;
        self.schwarm_u = [0.31, 0.67].map(|v| (u as f32 + v).fract());
        self.teiler = 0;
        self.sub_art = self.sub_art_ziel;
        self.s = [0.0; 4];
    }

    /// Bindung an eine gehaltene Vornote (legato): Gate bleibt offen, Hüllkurve, Tonhöhenhüllkurve und Akzent laufen
    /// weiter; die Tonhöhe gleitet, ausser die Gleitart ist „aus“.
    pub fn binde(&mut self, fs: f32, note: u8, _velocity: u8, werte: &Werte) {
        self.setze_werte(fs, werte);
        let gleitet = self.gleit_art != GLEITEN_AUS;
        self.ziele(note, gleitet);
        self.gate = true;
        self.gespielt = true;
        if self.stufe == RUHE || self.stufe == IM_AUSKLANG {
            self.stufe = IM_ANSTIEG;
        }
        if self.fh_stufe == RUHE || self.fh_stufe == IM_AUSKLANG {
            self.fh_stufe = IM_ANSTIEG;
        }
    }

    /// Gate zu: Die Hüllkurve geht in den Ausklang, das Gleiten läuft weiter.
    pub fn loslassen(&mut self) {
        self.gate = false;
        if self.stufe != RUHE {
            self.stufe = IM_AUSKLANG;
        }
        if self.fh_stufe != RUHE {
            self.fh_stufe = IM_AUSKLANG;
        }
    }

    /// Innenwerte, gerechnet wie der nächste Frame. Beim Rauschen ist der LFO je Frame ein anderer: Er hat dann keinen
    /// Stand, und Filter und Ton stehen in ihrer Mitte.
    pub fn innen(&self, fs: f32) -> Innen {
        let lfo = match self.lfo_form {
            0 => dreieck(f64::from(self.lfo_u)),
            1 if self.lfo_u < 0.5 => 1.0,
            1 => -1.0,
            2 => f64::from(self.lfo_halt),
            _ => f64::NAN,
        };
        let lfo = self.gefedert(lfo);
        let schwung = if lfo.is_nan() { 0.0 } else { lfo };
        let [log_basis, _, okt, .., tonfolge, lfo_filter, _, _] = self.glatt.map(f64::from);
        let filterhuelle = f64::from(if self.fh_eigen { self.fh } else { self.huelle });
        let ton = f64::from(self.ziel) + f64::from(self.ab) + f64::from(self.stimmung);
        let klingend = ton
            + f64::from(self.tonhuelle)
            + f64::from(self.lfo_ton) * schwung
            + f64::from(self.alter_ton);
        let weg = (okt * f64::from(self.dyn_huelle) + AKZENT_OKT * f64::from(self.akzent))
            * filterhuelle
            + tonfolge * (ton - 48.0) / 12.0
            + lfo_filter * schwung
            + f64::from(self.alter_okt);
        let oben = (0.40 * f64::from(fs)).clamp(20.0, 18_000.0);
        Innen {
            filter_hz: (log_basis + weg).exp2().clamp(20.0, oben) as f32,
            huelle: if self.vca_art == 0 {
                self.huelle
            } else {
                self.vca
            },
            filterhuelle: filterhuelle as f32,
            lfo: lfo as f32,
            ton_hz: (440.0 * ((klingend - 69.0) / 12.0).exp2()) as f32,
            ..Innen::NICHTS
        }
    }

    /// Was Lethe im Livebudget wiegt: zwei Einheiten, mit Riss, Schwarm oder feiner Welle drei.
    #[inline]
    pub fn gewicht(&self) -> u8 {
        let [riss, _, _, schwarm] = self.mehr_ziel;
        if self.fein || riss > 0.0 || self.riss_hub != 0.0 || schwarm > 0.0 {
            3
        } else {
            2
        }
    }

    /// Der LFO mit dem, was vom Anschlag noch in ihm steckt; ohne Nachfedern genau `lfo`.
    #[inline]
    fn gefedert(&self, lfo: f64) -> f64 {
        if self.lfo_lambda > 0.0 {
            lfo * f64::from(self.lfo_rest)
        } else {
            lfo
        }
    }

    /// Ob nichts mehr klingt: Gate zu und der Verstärker auf null.
    #[inline]
    pub fn ruht(&self) -> bool {
        let still = if self.vca_art == 0 {
            self.huelle == 0.0
        } else {
            self.vca == 0.0
        };
        !self.gate && still
    }

    /// Das nächste Sample.
    #[inline]
    pub fn naechstes(&mut self, fs: f32) -> f32 {
        if self.ruht() {
            return 0.0;
        }
        let f = f64::from(fs.max(1.0));
        let cg = self.c_glatt;
        gleite(&mut self.glatt, &self.glatt_ziel, cg);
        let [
            log_basis,
            resonanz,
            huell_okt,
            breite,
            l_saege,
            l_puls,
            l_osz2,
            l_sub,
            vorstufe,
            tonfolge,
            lfo_filter,
            pwm,
            l_rauschen,
        ] = self.glatt.map(f64::from);
        gleite(&mut self.mehr, &self.mehr_ziel, cg);
        let [riss_ton, rueckfuehrung, bass_halten, l_schwarm] = self.mehr.map(f64::from);

        // Rauschen des Mischers: je Frame ein Wert, gleich wie laut. Der LFO zieht aus demselben Generator (Form
        // Rauschen je Frame, Zufall je LFO-Periode).
        let weiss = f64::from(self.rauschen.naechstes());

        // LFO; Zufallswert und neue Form wechseln am Anfang jeder LFO-Periode.
        let lfo = match self.lfo_form {
            0 => dreieck(f64::from(self.lfo_u)),
            1 => {
                if self.lfo_u < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            2 => f64::from(self.lfo_halt),
            _ => f64::from(self.rauschen.naechstes()),
        };
        let lfo = self.gefedert(lfo);
        if self.lfo_lambda > 0.0 {
            let schritt = if self.lfo_pulse > 0.0 && self.takt > 0.0 {
                self.lfo_pulse / self.takt
            } else {
                self.lfo_schritt
            };
            self.lfo_rest -= self.lfo_rest * self.lfo_lambda * schritt;
            if self.lfo_rest < FEDER_NULL {
                self.lfo_rest = 0.0;
            }
        }
        let lfo_weiter = self.lfo_u + self.lfo_schritt;
        if self.lfo_pulse > 0.0 && self.takt > 0.0 {
            let weiter = self.lfo_fein + f64::from(self.lfo_pulse) / f64::from(self.takt);
            if weiter >= 1.0 {
                self.lfo_fein = weiter - weiter.floor();
                self.lfo_halt = self.rauschen.naechstes();
                self.lfo_form = self.lfo_form_ziel;
            } else if weiter.is_finite() {
                self.lfo_fein = weiter;
            }
            self.lfo_u = self.lfo_fein as f32;
        } else if lfo_weiter >= 1.0 {
            self.lfo_u = lfo_weiter - lfo_weiter.floor();
            self.lfo_halt = self.rauschen.naechstes();
            self.lfo_form = self.lfo_form_ziel;
        } else if lfo_weiter.is_finite() {
            self.lfo_u = lfo_weiter;
        }

        // Tonhöhe, Oszillatoren und Sub.
        let ton = f64::from(self.ziel) + f64::from(self.ab) + f64::from(self.stimmung);
        let klingend = ton
            + f64::from(self.tonhuelle)
            + f64::from(self.lfo_ton) * lfo
            + f64::from(self.alter_ton);
        let freq = 440.0 * ((klingend - 69.0) / 12.0).exp2();
        let d = freq / f;
        let huelle = f64::from(self.huelle);
        // Die Hülle des Filters fährt auch den Riss.
        let filterhuelle = if self.fh_eigen {
            f64::from(self.fh)
        } else {
            huelle
        };
        let mut mix = l_rauschen * weiss;
        if d.is_finite() && d > 0.0 {
            let w = (breite - pwm * BREITE_HUB * (1.0 + lfo)).clamp(BREITE_MIN, 0.5);
            let schutz1 = schutz(freq, f);
            // Der Riss läuft, sobald Abstand oder Hub nicht null sind; mit der feinen Welle steht er auf Verhältnis 1.
            let gerissen = riss_ton > 0.0 || self.riss_hub != 0.0;
            // Was vier geglättete Frames je Sprung hat, sammelt sich hier und läuft durch den Entzerrer.
            let mut fein = 0.0;
            if schutz1 > 0.0 {
                if gerissen || self.fein {
                    let ht = riss_ton + f64::from(self.riss_hub) * filterhuelle;
                    let a = if gerissen {
                        (ht / 12.0).exp2().min(0.45 / d).max(1.0)
                    } else {
                        1.0
                    };
                    let saege = riss(self.u, d, a, 0.0);
                    fein += schutz1 * (l_saege - l_puls) * saege;
                    if l_puls > 0.0 {
                        fein += schutz1 * l_puls * riss(self.u, d, a, 1.0 - w);
                    }
                } else {
                    let mut roh = l_saege * saege(self.u, d);
                    if l_puls > 0.0 {
                        roh += l_puls * puls(self.u, d, w);
                    }
                    mix += schutz1 * roh;
                }
                if l_schwarm > 0.0 {
                    for (u, faktor) in self.schwarm_u.iter_mut().zip(self.schwarm_faktor) {
                        let (p, ds) = (f64::from(*u), d * f64::from(faktor));
                        fein += schutz1 * SCHWARM_PEGEL * l_schwarm * riss(p, ds, 1.0, 0.0);
                        let weiter = p + ds;
                        *u = (weiter - weiter.floor()) as f32;
                    }
                }
            }
            if l_sub > 0.0 {
                let sub = match self.sub_art {
                    0 => puls((f64::from(self.teiler % 2) + self.u) / 2.0, d / 2.0, 0.5),
                    1 => puls((f64::from(self.teiler % 4) + self.u) / 4.0, d / 4.0, 0.5),
                    2 => puls((f64::from(self.teiler % 4) + self.u) / 4.0, d / 4.0, 0.25),
                    3 => (core::f64::consts::PI * (f64::from(self.teiler % 2) + self.u)).sin(),
                    _ => (2.0 * core::f64::consts::PI * self.u).sin(),
                };
                mix += l_sub * sub;
            }
            let weiter = self.u + d;
            if weiter >= 1.0 {
                self.u = weiter - weiter.floor();
                self.teiler = self.teiler.wrapping_add(1);
                // Gemeinsamer Anfang aller Sub-Perioden (256 ist durch 4 teilbar, der Überlauf bleibt im Takt).
                if self.teiler.is_multiple_of(4) {
                    self.sub_art = self.sub_art_ziel;
                }
            } else {
                self.u = weiter;
            }
            // Oszillator 2: eigene Phase im eingestellten Abstand.
            let freq2 = freq * f64::from(self.osz2_faktor);
            let d2 = freq2 / f;
            let schutz2 = schutz(freq2, f);
            let u2 = f64::from(self.u2);
            if schutz2 > 0.0 && d2 < 1.0 {
                if self.fein {
                    fein += schutz2 * l_osz2 * riss(u2, d2, 1.0, 0.0);
                } else {
                    mix += schutz2 * l_osz2 * saege(u2, d2);
                }
            }
            if gerissen || self.fein || l_schwarm > 0.0 {
                let vorher = if self.fein_lief {
                    f64::from(self.fein_alt)
                } else {
                    fein
                };
                mix += (1.0 + ENTZERR) * fein - ENTZERR * vorher;
                self.fein_alt = fein as f32;
                self.fein_lief = true;
            } else {
                self.fein_lief = false;
            }
            let weiter2 = u2 + d2;
            if weiter2.is_finite() {
                self.u2 = umlauf(weiter2) as f32;
            }
        }

        // Filter: Grenzfrequenz aus Basis, Hüllkurve, Akzent, Tonfolge und LFO; dann der Vierpol.
        let akzent = f64::from(self.akzent);
        let okt = (huell_okt * f64::from(self.dyn_huelle) + AKZENT_OKT * akzent) * filterhuelle
            + tonfolge * (ton - 48.0) / 12.0
            + lfo_filter * lfo
            + f64::from(self.alter_okt);
        // Obergrenze nie unter 20 Hz: `clamp` darf im Callback nicht in Panik geraten.
        let fc_hoch = if 0.40 * f > 20.0 {
            (0.40 * f).min(18_000.0)
        } else {
            20.0
        };
        let fc = (log_basis + okt).exp2().clamp(20.0, fc_hoch);
        let g = (core::f64::consts::PI * fc / f).tan();
        let gg = g / (1.0 + g);
        let beta = 1.0 / (1.0 + g);
        let k = K_MAX * resonanz;
        let x = EINGANG * vorstufe * mix;
        let x = if rueckfuehrung != 0.0 {
            x + RUECK_PEGEL * rueckfuehrung * saettige(RUECK_DRUCK * f64::from(self.rueck))
        } else {
            x
        };
        let [s1, s2, s3, s4] = self.s.map(f64::from);
        let g2 = gg * gg;
        let g4 = g2 * g2;
        let summe = beta * (g2 * gg * s1 + g2 * s2 + gg * s3 + s4);
        let y4_linear = (g4 * x + summe) / (1.0 + k * g4);
        let ein = x - k * y4_linear;
        let vorher = f64::from(self.ein_alt);
        self.ein_alt = ein as f32;
        let ein = if self.fein {
            saettige_fein(ein, vorher)
        } else {
            saettige(ein)
        };
        let (y1, n1) = glied(ein, s1, gg);
        let (y2, n2) = glied(y1, s2, gg);
        let (y3, n3) = glied(y2, s3, gg);
        let (y4, n4) = glied(y3, s4, gg);
        self.s = [n1 as f32, n2 as f32, n3 as f32, n4 as f32];
        // Steilheit: 12 dB/Okt. greift nach dem zweiten Glied ab. Im Bass verstärken beide Abgriffe gleich
        // (`1/(1 + k)`, jedes Glied hat dort 1), der Ausgleich der Resonanz bleibt darum derselbe.
        let y = if self.steil == 1 { y2 } else { y4 };

        // Verstärker mit Akzent, Dynamik und Ausgleich der Resonanz.
        let pegel = if self.vca_art == 0 {
            huelle
        } else {
            f64::from(self.vca)
        };
        let aus = y
            * (1.0 + bass_halten * k)
            * pegel
            * (1.0 + AKZENT_PEGEL * akzent)
            * f64::from(self.dyn_pegel);

        let aus = if rueckfuehrung != 0.0 {
            // Abgriff vor dem Ausgleich der Resonanz: So hängt die Schleife nicht an „Bass halten“.
            let abgriff = aus / (1.0 + bass_halten * k);
            let tief = f64::from(self.rueck_tief);
            let koeffizient = (core::f64::consts::TAU * RUECK_HOCHPASS_HZ / f).min(1.0);
            let neu = tief + (abgriff - tief) * koeffizient;
            self.rueck_tief = neu as f32;
            self.rueck = (abgriff - neu) as f32;
            aus / (1.0 + RUECK_AUSGLEICH * rueckfuehrung.max(0.0))
        } else {
            (self.rueck, self.rueck_tief) = (0.0, 0.0);
            aus
        };

        // Nach dem ausgegebenen Wert: Hüllkurve, Gate-Rampe, Gleiten, Tonhöhenhüllkurve.
        match self.stufe {
            IM_ANSTIEG => {
                let h = toward(huelle, ANSTIEG_ZIEL, f64::from(self.c_anstieg));
                if h >= 1.0 {
                    self.huelle = 1.0;
                    self.stufe = IM_ABFALL;
                } else {
                    self.huelle = h as f32;
                }
            }
            IM_ABFALL => {
                self.huelle =
                    toward(huelle, f64::from(self.halten), f64::from(self.c_abfall)) as f32;
            }
            IM_AUSKLANG => {
                self.huelle = toward(huelle, 0.0, f64::from(self.c_ausklang)) as f32;
                if self.huelle < HUELLE_NULL {
                    self.huelle = 0.0;
                    self.stufe = RUHE;
                }
            }
            _ => {}
        }
        if self.fh_eigen {
            self.schritt_filterhuelle();
        }
        // Gate-Rampe mit einem Viertel der Glättungszeit: (1 − c)⁴ statt einer eigenen Zahl im Zustand.
        let q = 1.0 - self.c_glatt;
        let q2 = q * q;
        let c_vca = 1.0 - q2 * q2;
        let vca_ziel = if self.gate { 1.0 } else { 0.0 };
        self.vca += (vca_ziel - self.vca) * c_vca;
        if (vca_ziel - self.vca).abs() < 1e-6 {
            self.vca = vca_ziel;
        }
        // Der Akzent folgt seinem Ziel mit derselben Rampe (Pegel und Filter ohne Sprung beim Neuanschlag).
        self.akzent += (self.akzent_ziel - self.akzent) * c_vca;
        if (self.akzent_ziel - self.akzent).abs() < 1e-6 {
            self.akzent = self.akzent_ziel;
        }
        self.dyn_pegel += (self.dyn_pegel_ziel - self.dyn_pegel) * c_vca;
        if (self.dyn_pegel_ziel - self.dyn_pegel).abs() < 1e-6 {
            self.dyn_pegel = self.dyn_pegel_ziel;
        }
        self.ab -= self.ab * self.c_gleiten;
        self.tonhuelle -= self.tonhuelle * self.c_tonzeit;
        self.raeume();
        if !aus.is_finite() {
            // Ein ungültiger Zustand beginnt leer, statt NaN weiterzutragen.
            self.s = [0.0; 4];
            (self.rueck, self.rueck_tief) = (0.0, 0.0);
            (self.fein_alt, self.ein_alt) = (0.0, 0.0);
            return 0.0;
        }
        aus as f32
    }

    /// Die eigene Hüllkurve des Filters einen Frame weiter, mit denselben Stufen wie die der Lautstärke.
    #[inline]
    fn schritt_filterhuelle(&mut self) {
        let h = f64::from(self.fh);
        let [anstieg, abfall, ausklang] = self.fh_c.map(f64::from);
        match self.fh_stufe {
            IM_ANSTIEG => {
                let n = toward(h, ANSTIEG_ZIEL, anstieg);
                if n >= 1.0 {
                    self.fh = 1.0;
                    self.fh_stufe = IM_ABFALL;
                } else {
                    self.fh = n as f32;
                }
            }
            IM_ABFALL => self.fh = toward(h, f64::from(self.fh_halten), abfall) as f32,
            IM_AUSKLANG => {
                self.fh = toward(h, 0.0, ausklang) as f32;
                if self.fh < HUELLE_NULL {
                    self.fh = 0.0;
                    self.fh_stufe = RUHE;
                }
            }
            _ => {}
        }
    }

    /// Setzt kleine Filterzustände, eine kleine Hüllkurve und kleine Tonabstände auf null (Denormals; eine
    /// Hüllkurve mit Halten 0 fiele im Abfall sonst in subnormale Zahlen). Je Frame und je Block dasselbe, darum
    /// blockunabhängig.
    #[inline]
    fn raeume(&mut self) {
        for x in &mut self.s {
            klein_null(x, KLEIN);
        }
        klein_null(&mut self.huelle, KLEIN);
        klein_null(&mut self.fh, KLEIN);
        klein_null(&mut self.ab, TON_NULL);
        klein_null(&mut self.tonhuelle, TON_NULL);
        klein_null(&mut self.fein_alt, KLEIN);
        klein_null(&mut self.ein_alt, KLEIN);
        klein_null(&mut self.rueck, KLEIN);
        klein_null(&mut self.rueck_tief, KLEIN);
    }

    /// Einmal je Block gegen Denormals (dieselbe Säuberung wie je Frame).
    pub fn saeubere(&mut self) {
        self.raeume();
    }

    /// Hüllkurve, Stufe, Gate, Tonhöhe ohne Stimmung, Gate-Rampe und Filterzustände (für die Prüfvektoren).
    #[cfg(test)]
    pub fn sicht(&self) -> (f32, u8, bool, f32, f32, [f32; 4]) {
        (
            self.huelle,
            self.stufe,
            self.gate,
            f32::from(self.ziel) + self.ab,
            self.vca,
            self.s,
        )
    }

    /// Phase des LFO und die eigene Filterhülle (für die Prüfvektoren).
    #[cfg(test)]
    pub fn lfo_und_filterhuelle(&self) -> (f32, f32) {
        (self.lfo_u, self.fh)
    }

    /// Die Tonhöhenhüllkurve in Halbtönen (für die Prüfvektoren).
    #[cfg(test)]
    pub fn tonhuelle(&self) -> f32 {
        self.tonhuelle
    }

    /// Die geglätteten Regler (für die Prüfvektoren).
    #[cfg(test)]
    pub fn geglaettet(&self) -> [f32; 13] {
        self.glatt
    }

    /// Akzent sofort auf seinem Ziel (Kontrolle der Prüfvektoren).
    #[cfg(test)]
    pub fn akzent_sofort(&mut self) {
        self.akzent = self.akzent_ziel;
    }
}
