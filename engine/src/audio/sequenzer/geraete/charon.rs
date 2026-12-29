//! Charon (`acidladder`): Oszillator, Leiterfilter, Hauptverlauf mit Akzent und Gleiten.
//!
//! Phase, Filterzustand, `fast` und `lag` bleiben bei einem Neuanschlag derselben Instanz erhalten.
//!
//! Echtzeit-Zone: `Copy`, ohne Haufen. Je Frame ein `exp2` für die Tonhöhe,
//! eines für `fc`, das `tan` der Leiter; `expm1` nur bei Anschlag, Bindung und
//! Reglerwechsel. Die Verläufe des Drive liegen in der Leitung des Platzes.

use super::bausteine::{gleite, riss, toward, toward_faktor, umlauf};
use super::charon_drive::Drive;
use super::trommeln::Werte;
use super::{AKZENT_AB, Innen};
use crate::audio::dsp::{
    Leiter, LeiterKern, ausgleich_diode, einpol_koeffizient, rueckweg_koeffizient,
};

/// Indizes der Tafel `acidladder`.
const WELLE: usize = 0;
const STIMMUNG: usize = 1;
const FILTER_HZ: usize = 2;
const RESONANZ: usize = 3;
const HUELLKURVE: usize = 4;
const ABKLINGEN: usize = 5;
const AKZENT: usize = 6;
const GLEITEN: usize = 7;
const TONFOLGE: usize = 8;
/// Der Drive: `acid.driveDb`, `acid.driveArt`, `acid.driveTon`.
const DRIVE_DB: usize = 9;
const DRIVE_ART: usize = 10;
const DRIVE_TON: usize = 11;
/// Weitere Regler: `acid.accentDecaySeconds`, `acid.ampDecaySeconds`,
/// `acid.overdriveDb`, `acid.kern`, `acid.sweepSpeed`.
const AKZENT_ABKLINGEN: usize = 12;
const LAUT_ABKLINGEN: usize = 13;
const VORSTUFE_DB: usize = 14;
const KERN: usize = 15;
const SOG: usize = 16;
/// `acid.filterweg`: wie tief der Diodenkern den Filter schließt.
const FILTERWEG: usize = 17;
/// `acid.scream`, `acid.attackSeconds`, `acid.bite`, `acid.oscillator`.
const SCHREIEN: usize = 18;
const ANSTIEG: usize = 19;
const BISS: usize = 20;
const WELLENBAU: usize = 21;
/// `acid.velocity`: wie weit ein leiser Schritt leiser und dunkler wird.
const DYNAMIK: usize = 22;
/// `acid.subLevel`: der Unterton.
const UNTERTON: usize = 23;

/// Glättung der sofort wirkenden Regler.
const GLATT_S: f64 = 0.005;
/// Zeitkonstanten der Akzentstufe.
const FAST_S: f64 = 0.001;
const LAG_S: f64 = 0.024;
/// Akzent-Sog `treppe`: 1 µF lädt über Diode und 147 kΩ, entlädt über rund 150 kΩ.
const SOG_LADEN_S: f64 = 0.147;
const SOG_ENTLADEN_S: f64 = 0.150;
/// Verlauf `V` bei offenem und geschlossenem Gate; offen ist es die Vorgabe des Reglers
/// `acid.ampDecaySeconds`.
const V_OFFEN_S: f64 = 3.0;
const V_ZU_S: f64 = 0.012;
/// Ab hier hält `V` bei offenem Gate („gar kein Abfall“).
const V_HALTEN_S: f32 = 30.0;
/// `ln(10)/20`: dB der Vorstufe in den Exponenten.
const DB_LN: f32 = core::f32::consts::LN_10 / 20.0;
/// Unter diesem Wert ist `V` bei geschlossenem Gate null.
const V_NULL: f64 = 1e-6;
/// Unter diesem Betrag sind Hüllkurven null (Denormals, je Frame geprüft,
/// damit kein Blocktakt das Ergebnis ändert).
const KLEIN: f64 = 1e-30;
/// Die Anschlagsrampe von `V`: linear über 2 ms.
const RAMPE_S: f64 = 0.002;
/// Schreien bei voller Menge: Hub der Filterfrequenz in Oktaven bei vollem Ausgang, und der Hochpass davor.
const SCHREI_OKT: f64 = 5.0;
const SCHREI_HOCHPASS_HZ: f64 = 16.0;
/// Entzerrer der feinen Welle `(1 + a)·x[n] − a·x[n−1]` (wie Makaria).
const ENTZERR: f64 = 0.5;
/// Biss bei voller Menge: Die Sättigung im Rückweg der Leiter ist dann viermal so steil.
const BISS_HUB: f32 = 3.0;
/// Frequenzschutz des Oszillators.
const SCHUTZ_AB: f64 = 0.40;
const SCHUTZ_BIS: f64 = 0.45;
/// Kern der Diodenleiter: Anteil des Hubs unter der Basis (die Hüllkurve öffnet um zwei Drittel und schliesst ein
/// Drittel darunter), Akzent in Oktaven je voller Akzentstufe (höchstens eine Oktave statt 2,4) und die Untergrenze
/// der Resonanzreferenz.
const HUELLE_VERSATZ_DIODE: f64 = 0.32;
const AKZENT_OKT_DIODE: f64 = 1.0;
/// Unterste Resonanzreferenz mit vollem Filterweg: rund das unterste gespielte A plus eine Terz. Der Hochpass im Rückweg
/// dreht unter 150 Hz die Phase voraus und nimmt der Rückkopplung Pegel: Tiefer wird die Leiter ruhiger, nicht unruhiger
/// (Test `der_diodenkern_bleibt_bis_60_hz_stabil`).
const FC_MIN_DIODE: f64 = 60.0;
/// Unterste Resonanzreferenz vorhandener Spuren, die `acid.filterweg` nicht tragen.
const FC_MIN_DIODE_KURZ: f64 = 200.0;
/// Hochpässe erster Ordnung vor und hinter der Leiter im Kern der Diodenleiter; sie nehmen den Tiefbass, den die
/// Resonanz unter dem Hochpass im Rückweg anhebt.
const HOCHPASS_EIN_HZ: f64 = 44.486;
const HOCHPASS_AUS_HZ: f64 = 24.167;
/// Tastgrad des Rechtecks: Aus der Säge geformt ist es `−tanh(10^(36,9/20)·saw + 4,37)`; das kippt bei `saw
/// = −0,0624`, also bei `u = 0,4688`.
const TASTGRAD: f64 = 0.4688;

/// Der Unterton liegt immer in der Oktave ab diesem Ton (E1 bis Dis2, 41 bis 78 Hz), gleich, wie hoch die Linie spielt.
const UNTERTON_AB: f64 = 28.0;
/// Spitze des vollen Untertons, an der Säge (±1) gemessen.
const UNTERTON_PEGEL: f32 = 0.9;

/// Um wie viele Oktaven der Unterton unter dem Ton `p` liegt (negativ: darüber). Zwei Cent Spielraum, weil ein gleitender Ton sein
/// Ziel nur von einer Seite erreicht.
#[inline]
fn oktaven_ueber_bass(p: f64) -> i8 {
    ((p - UNTERTON_AB + 0.02) / 12.0).floor().clamp(-2.0, 4.0) as i8
}

/// Die PolyBLEP-Korrektur für einen Sprung der Höhe zwei.
#[inline]
fn korrektur(u: f64, d: f64) -> f64 {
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

/// Sägezahn mit PolyBLEP: `2u − 1 − corr(u, d)`; `saw(0, d) = 0`.
#[inline]
pub(super) fn saege(u: f64, d: f64) -> f64 {
    2.0 * u - 1.0 - korrektur(u, d)
}

/// Rechteck mit PolyBLEP an beiden Flanken: `(±1) + corr(u, d) − corr(frac(u − D), d) − (2D − 1)` mit
/// dem Tastgrad `D` = [`TASTGRAD`]. Ohne Gleichanteil; die geraden Obertöne liegen rund 20 dB unter
/// dem Grundton (H2 −20,2 dB, H4 −20,4 dB).
#[inline]
pub(super) fn rechteck(u: f64, d: f64) -> f64 {
    let roh = if u < TASTGRAD { 1.0 } else { -1.0 };
    let versetzt = umlauf(u - TASTGRAD);
    roh + korrektur(u, d) - korrektur(versetzt, d) - (2.0 * TASTGRAD - 1.0)
}

/// Ein Hochpass erster Ordnung (TPT, `g` aus [`einpol_koeffizient`]) mit dem Speicher `s`. Der Speicher
/// steht als `f32` (das hält Charon klein) und rastet unter 1e-30 auf null.
#[inline]
fn hochpass(s: &mut f32, x: f64, g: f64) -> f64 {
    let z = f64::from(*s);
    let v = (x - z) * g;
    let tief = v + z;
    let neu = tief + v;
    *s = if neu.abs() < 1e-30 { 0.0 } else { neu as f32 };
    x - tief
}

/// Die Sättigung der Vorstufe: `d·x/(1 + (d − 1)·|x|)`. Die Spitze ±1 bleibt (`f(±1) = ±1`),
/// kleine Werte wachsen um `d`; bei `d ≤ 1` (0 dB, die Vorgabe) ist es `x`.
#[inline]
fn saettigen(x: f64, d: f64) -> f64 {
    if d > 1.0 {
        d * x / (1.0 + (d - 1.0) * x.abs())
    } else {
        x
    }
}

/// Die Säge hinter der Vorstufe: erst die naive Welle sättigen, dann die PolyBLEP-Korrektur abziehen.
/// Bei `vorstufe_d ≤ 1` ist es [`saege`] Bit für Bit. Das Rechteck steht auf ±1, die Vorstufe lässt es
/// gleich.
#[inline]
pub(super) fn saege_vorstufe(u: f64, d: f64, vorstufe_d: f64) -> f64 {
    if vorstufe_d > 1.0 {
        saettigen(2.0 * u - 1.0, vorstufe_d) - korrektur(u, d)
    } else {
        saege(u, d)
    }
}

/// Die Welle mit vier geglätteten Frames je Sprung, sonst wie [`saege_vorstufe`] und [`rechteck`].
#[inline]
fn welle_fein(welle: u8, u: f64, d: f64, vorstufe_d: f64) -> f64 {
    let saege = riss(u, d, 1.0, 0.0);
    if welle == 0 {
        let naiv = 2.0 * u - 1.0;
        saettigen(naiv, vorstufe_d) + (saege - naiv)
    } else {
        riss(u, d, 1.0, 1.0 - TASTGRAD) - saege
    }
}

/// Die Frequenz einer MIDI-Tonhöhe bei A = 440 Hz.
#[inline]
fn frequenz(p: f64) -> f64 {
    440.0 * ((p - 69.0) / 12.0).exp2()
}

/// Eine Zeit aus dem Reglerblock in Sekunden, auf 1 µs gerundet.
#[inline]
fn zeit(w: f32) -> f64 {
    (f64::from(w) * 1e6).round() / 1e6
}

/// Der Faktor von `V` bei offenem Gate; ab [`V_HALTEN_S`] hält der Ton.
#[inline]
fn v_offen_faktor(f: f64, w: f32) -> f32 {
    if w >= V_HALTEN_S {
        0.0
    } else {
        toward_faktor(f, zeit(w)) as f32
    }
}

/// Die Vorstufe als Faktor: 0 dB ist genau 1.
#[inline]
fn vorstufe(db: f32) -> f32 {
    (db.max(0.0) * DB_LN).exp()
}

/// Der Kern des Reglers `acid.kern`.
#[inline]
fn kern_von(w: f32) -> LeiterKern {
    if w >= 0.5 {
        LeiterKern::Diode
    } else {
        LeiterKern::Hades
    }
}

/// Der Laufzustand einer Charon-Instanz.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Charon {
    leiter: Leiter,
    /// Phase des Oszillators in `[0, 1)`.
    u: f64,
    /// Tonhöhe und Ziel in Halbtönen (MIDI).
    p: f64,
    ziel: f32,
    e: f64,
    v: f64,
    fast: f64,
    lag: f64,
    /// Schritt der linearen Anschlagsrampe von `V` und verbleibende Frames (2 ms, auch bei 192 kHz
    /// unter 400).
    v_schritt: f64,
    v_rest: u16,
    /// `toward`-Faktoren, die vom Regler abhängen.
    c_gleiten: f64,
    c_abklingen: f64,
    c_akzent_abklingen: f64,
    /// `toward`-Faktoren der Rate; `c_lag` lädt und `c_lag_ent` entlädt den Akzent-Sog
    /// (bei `kurz` gleich), `c_v_offen` folgt dem Lautstärkeabklingen.
    c_glatt: f32,
    c_fast: f32,
    c_lag: f32,
    c_lag_ent: f32,
    c_v_offen: f32,
    c_v_zu: f32,
    /// Geglättete sofort wirkende Regler und ihre Ziele: Stimmung (HT), log2 der
    /// Filterbasis, Resonanz, Hüllkurve (Okt), Akzent, Tonfolge, Vorstufe (Faktor ≥ 1).
    glatt: [f32; 7],
    glatt_ziel: [f32; 7],
    /// Säge 0, Rechteck 1; die neue Welle gilt ab der nächsten Periode.
    welle: u8,
    welle_ziel: u8,
    gate: bool,
    akzent: bool,
    /// Kern der Leiter und Stufe des Akzent-Sogs; beide wechseln beim Anschlag.
    kern: LeiterKern,
    sog: u8,
    /// Ob der Diodenkern den Filter bis [`FC_MIN_DIODE`] schließt; gilt ab dem Anschlag.
    weg_voll: bool,
    /// Ziele, Überblendung und Lesepunkte des Drive; die Verläufe liegen in der Leitung.
    drive: Drive,
    /// Speicher der Hochpässe vor und hinter der Leiter im Kern der Diodenleiter.
    hp_ein: f32,
    hp_aus: f32,
    /// Koeffizienten der Hochpässe vor, in und hinter der Leiter: Sie hängen nur an der Rate.
    g_hp: [f64; 3],
    /// Die letzte Tonhöhe und ihre Frequenz: Solange der Ton steht, bleibt sie.
    ton_alt: f64,
    freq_alt: f64,
    /// Schreien und die Härte des Bisses (1 bis 4), geglättet wie `glatt`, und ihre Ziele.
    mehr: [f32; 2],
    mehr_ziel: [f32; 2],
    /// Letzter Ausgang des Verstärkers ohne Gleichanteil und der Tiefpass davor (Schreien).
    rueck: f32,
    rueck_tief: f32,
    /// Letzter Wert der feinen Welle.
    fein_alt: f32,
    fein: bool,
    fein_lief: bool,
    /// „Anschlag“: Pegel und Hub der Hüllkurve dieses Schritts und ihre Ziele; 1 bei Regler null und ab Anschlag 100.
    staerke: [f32; 2],
    staerke_ziel: [f32; 2],
    /// Unterton: Menge und ihr Ziel, sein letzter Wert und was vom Sprung in eine andere Oktave noch abklingt.
    unter: f32,
    unter_ziel: f32,
    unter_wert: f32,
    unter_rest: f32,
    unter_oktaven: i8,
    /// Umläufe des Oszillators modulo 16: So hängt der Unterton an dessen Phase, auch vier Oktaven tiefer.
    umlauf: u8,
}

impl Charon {
    /// Eine Instanz in Ruhe bei der Rate `fs`.
    pub fn neu(fs: f32) -> Self {
        let f = f64::from(fs.max(1.0));
        let mut c = Self {
            leiter: Leiter::neu(),
            u: 0.0,
            p: 48.0,
            ziel: 48.0,
            e: 0.0,
            v: 0.0,
            fast: 0.0,
            lag: 0.0,
            v_schritt: 0.0,
            v_rest: 0,
            c_gleiten: 1.0,
            c_abklingen: 1.0,
            c_akzent_abklingen: 1.0,
            c_glatt: toward_faktor(f, GLATT_S) as f32,
            c_fast: toward_faktor(f, FAST_S) as f32,
            c_lag: toward_faktor(f, LAG_S) as f32,
            c_lag_ent: toward_faktor(f, LAG_S) as f32,
            c_v_offen: toward_faktor(f, V_OFFEN_S) as f32,
            c_v_zu: toward_faktor(f, V_ZU_S) as f32,
            glatt: [0.0; 7],
            glatt_ziel: [0.0; 7],
            welle: 0,
            welle_ziel: 0,
            gate: false,
            akzent: false,
            kern: LeiterKern::Hades,
            sog: 0,
            weg_voll: false,
            drive: Drive::neu(),
            hp_ein: 0.0,
            hp_aus: 0.0,
            g_hp: [
                einpol_koeffizient(HOCHPASS_EIN_HZ, f),
                rueckweg_koeffizient(f),
                einpol_koeffizient(HOCHPASS_AUS_HZ, f),
            ],
            ton_alt: 48.0,
            freq_alt: frequenz(48.0),
            mehr: [0.0, 1.0],
            mehr_ziel: [0.0, 1.0],
            rueck: 0.0,
            rueck_tief: 0.0,
            fein_alt: 0.0,
            fein: false,
            fein_lief: false,
            staerke: [1.0; 2],
            staerke_ziel: [1.0; 2],
            unter: 0.0,
            unter_ziel: 0.0,
            unter_wert: 0.0,
            unter_rest: 0.0,
            unter_oktaven: 0,
            umlauf: 0,
        };
        c.setze_werte(fs, &super::vorgaben(super::GeraeteStimme::AcidLadder));
        c.glatt = c.glatt_ziel;
        c.welle = c.welle_ziel;
        c
    }

    /// Übernimmt den Reglerblock: sofort wirkende Regler als Ziel der 5-ms-Glättung,
    /// Abklingen, Akzentabklingen und Lautstärkeabklingen für den nächsten Wert von `E`
    /// und `V`, die Welle ab der nächsten Periode; Gleiten liest die nächste Bindung,
    /// Kern und Akzent-Sog der nächste Anschlag. Die Werte sind auf die Tafel begrenzt.
    /// Drei `expm1` je Reglerblock, nie je Frame.
    pub fn setze_werte(&mut self, fs: f32, werte: &Werte) {
        let f = f64::from(fs.max(1.0));
        self.glatt_ziel = [
            werte[STIMMUNG],
            werte[FILTER_HZ].max(1.0).log2(),
            werte[RESONANZ],
            werte[HUELLKURVE],
            werte[AKZENT],
            werte[TONFOLGE],
            vorstufe(werte[VORSTUFE_DB]),
        ];
        self.mehr_ziel = [
            werte[SCHREIEN],
            1.0 + BISS_HUB * werte[BISS].clamp(0.0, 1.0),
        ];
        self.unter_ziel = werte[UNTERTON].clamp(0.0, 1.0);
        self.fein = werte[WELLENBAU] >= 0.5;
        self.welle_ziel = u8::from(werte[WELLE] >= 0.5);
        self.drive
            .setze(werte[DRIVE_DB], werte[DRIVE_ART], werte[DRIVE_TON]);
        let t = f64::from(werte[ABKLINGEN]);
        self.c_abklingen = toward_faktor(f, t);
        self.c_akzent_abklingen = toward_faktor(f, zeit(werte[AKZENT_ABKLINGEN]));
        self.c_v_offen = v_offen_faktor(f, werte[LAUT_ABKLINGEN]);
    }

    /// Kern und Akzent-Sog des Reglerblocks; `expm1` nur, wenn der Sog wechselt.
    fn uebernimm_anschlagwerte(&mut self, fs: f32, werte: &Werte) {
        let kern = kern_von(werte[KERN]);
        if kern != self.kern {
            // Die Hochpässe der Diodenleiter rechnen nur in ihrem Kern: Ein Wechsel beginnt sie leer.
            self.hp_ein = 0.0;
            self.hp_aus = 0.0;
            self.leiter.leere_rueckweg();
        }
        self.kern = kern;
        self.weg_voll = werte[FILTERWEG] >= 0.5;
        let sog = u8::from(werte[SOG] >= 0.5);
        if sog != self.sog {
            self.sog = sog;
            let f = f64::from(fs.max(1.0));
            let (laden, entladen) = if sog == 1 {
                (SOG_LADEN_S, SOG_ENTLADEN_S)
            } else {
                (LAG_S, LAG_S)
            };
            self.c_lag = toward_faktor(f, laden) as f32;
            self.c_lag_ent = toward_faktor(f, entladen) as f32;
        }
    }

    /// Eine neue Instanz beginnt mit den Werten ihrer Spur statt mit den Vorgaben der Tafel.
    pub fn starte_mit(&mut self, fs: f32, werte: &Werte) {
        self.setze_werte(fs, werte);
        self.glatt = self.glatt_ziel;
        self.mehr = self.mehr_ziel;
        self.unter = self.unter_ziel;
        self.welle = self.welle_ziel;
        self.drive.starte();
    }

    /// Wie laut und wie offen ein Schritt mit diesem Anschlag klingt, nach der Kurve von Phlegethon: Ab 100 ist er
    /// voll, darüber sagt der Akzent, was mehr ist. Beginnt der Ton aus der Stille, gilt es sofort.
    fn stelle_staerke(&mut self, velocity: u8, werte: &Werte) {
        let menge = werte[DYNAMIK].clamp(0.0, 1.0);
        let v = (f32::from(velocity.max(1)) * 0.01).min(1.0);
        self.staerke_ziel = [v.powf(1.4 * menge), 1.0 - 0.5 * menge * (1.0 - v)];
        if self.v == 0.0 {
            self.staerke = self.staerke_ziel;
        }
    }

    /// Neuanschlag: `E = 1`, `V` linear in 2 ms (oder in `acid.attackSeconds`) vom alten Wert auf 1, Phase
    /// und Filter bleiben, `p` springt auf das Ziel. Akzent ist ein Anschlag ab [`AKZENT_AB`]; darunter wirkt
    /// der Anschlag nur mit `acid.velocity`.
    pub fn anschlag(&mut self, fs: f32, note: u8, velocity: u8, werte: &Werte) {
        self.setze_werte(fs, werte);
        self.uebernimm_anschlagwerte(fs, werte);
        self.ziel = f32::from(note);
        self.p = f64::from(note);
        self.e = 1.0;
        self.stelle_staerke(velocity, werte);
        if self.v == 0.0 {
            // Aus der Stille beginnt der Unterton in seiner Lage, ohne Rest vom Ton davor.
            self.unter_oktaven = oktaven_ueber_bass(self.p + f64::from(self.glatt[0]));
            self.unter_rest = 0.0;
        }
        let rampe = zeit(werte[ANSTIEG]).max(RAMPE_S);
        let n = (rampe * f64::from(fs.max(1.0)))
            .round()
            .clamp(1.0, f64::from(u16::MAX));
        self.v_schritt = (1.0 - self.v) / n;
        self.v_rest = n as u16;
        self.gate = true;
        self.akzent = velocity >= AKZENT_AB;
        self.drive.anschlag();
    }

    /// Bindung an eine gehaltene Vornote: Gate bleibt offen, neues Ziel, `p` gleitet
    /// vom erreichten Wert mit `acid.slideTauSeconds`, der Hauptverlauf läuft weiter,
    /// das Akzentflag ist neu.
    pub fn binde(&mut self, fs: f32, note: u8, velocity: u8, werte: &Werte) {
        self.setze_werte(fs, werte);
        self.ziel = f32::from(note);
        self.stelle_staerke(velocity, werte);
        self.c_gleiten = toward_faktor(f64::from(fs.max(1.0)), f64::from(werte[GLEITEN]));
        self.gate = true;
        self.akzent = velocity >= AKZENT_AB;
    }

    /// Gate zu: `V` fällt mit 12 ms, `E` klingt ab, Gleiten läuft weiter. Endet das
    /// Gate in der Anschlagsrampe, beginnt der Abfall beim aktuellen Pegel.
    pub fn loslassen(&mut self) {
        self.gate = false;
        self.v_rest = 0;
    }

    /// Ob nichts mehr klingt: Gate zu, `V` auf null und kein Nachlauf im Drive.
    #[inline]
    pub fn ruht(&self) -> bool {
        !self.gate && self.v == 0.0 && !self.drive.laeuft()
    }

    /// Das nächste Sample, danach der Drive. `leitung` ist der vorab angelegte Speicher
    /// des Platzes; ist der Drive aus, wird sie nicht berührt und der Wert ist Bit für Bit
    /// der von [`Self::basis`].
    #[inline]
    pub fn naechstes(&mut self, fs: f32, leitung: &mut [f32]) -> f32 {
        let basis_ruht = !self.gate && self.v == 0.0;
        if basis_ruht && !self.drive.laeuft() {
            return 0.0;
        }
        let (x, unter) = if basis_ruht {
            (0.0, 0.0)
        } else {
            (self.basis(fs), self.unterton())
        };
        let aus = if self.drive.aktiv() {
            // Im Kern der Diodenleiter rechnet der Drive mit Weiche: der Bass läuft trocken vorbei.
            let weiche = self.kern == LeiterKern::Diode;
            self.drive
                .schritt_mit(x, basis_ruht, fs, self.c_glatt, leitung, weiche)
        } else {
            x
        };
        // Ohne Unterton bleibt jedes Bit, auch das Vorzeichen einer Null.
        if unter == 0.0 { aus } else { aus + unter }
    }

    /// Der Unterton dieses Frames. Er hängt an der Phase des Oszillators: Ein freier Sinus löschte in der Lage des Grundtons die Säge
    /// je nach Anschlag aus, statt sie zu stützen. Wechselt die Oktave, springt sein Wert; der Sprung klingt in 5 ms ab.
    #[inline]
    fn unterton(&mut self) -> f32 {
        let weg = self.unter_ziel - self.unter;
        self.unter = if weg.abs() < 1e-6 {
            self.unter_ziel
        } else {
            self.unter + weg * self.c_glatt
        };
        if self.unter == 0.0 {
            return 0.0;
        }
        let oktaven = oktaven_ueber_bass(self.p + f64::from(self.glatt[0]));
        let phase = (f64::from(self.umlauf) + self.u) * 2.0f64.powi(-i32::from(oktaven));
        // Dasselbe Vorzeichen wie der Grundton der Säge `2u − 1`.
        let sinus = -(core::f64::consts::TAU * phase).sin() as f32;
        if oktaven != self.unter_oktaven {
            self.unter_oktaven = oktaven;
            self.unter_rest = self.unter_wert - sinus;
        }
        self.unter_rest -= self.unter_rest * self.c_glatt;
        if self.unter_rest.abs() < 1e-6 {
            self.unter_rest = 0.0;
        }
        self.unter_wert = sinus + self.unter_rest;
        UNTERTON_PEGEL * self.unter * self.unter_wert * self.v as f32 * self.staerke[0]
    }

    /// Oszillator, Leiter und Verstärker für einen Frame.
    #[inline]
    fn basis(&mut self, fs: f32) -> f32 {
        let f = f64::from(fs.max(1.0));
        let cg = self.c_glatt;
        gleite(&mut self.glatt, &self.glatt_ziel, cg);
        gleite(&mut self.mehr, &self.mehr_ziel, cg);
        // Der Anschlag wandert in rund einer Millisekunde: Die Instanz klingt über die Schritte weiter.
        gleite(&mut self.staerke, &self.staerke_ziel, self.c_fast);
        let [schreien, biss] = self.mehr.map(f64::from);
        // Basis, Hüllkurve und Tonfolge liest [`Self::filterfrequenz`] selbst aus `glatt`.
        let [stimmung, _, r, _, akzent_menge, _, vorstufe_d] = self.glatt.map(f64::from);

        // Tonhöhe und Oszillator; die Welle wechselt nur am Periodenanfang.
        let tonhoehe = self.p + stimmung;
        if tonhoehe != self.ton_alt {
            (self.ton_alt, self.freq_alt) = (tonhoehe, frequenz(tonhoehe));
        }
        let freq = self.freq_alt;
        let osz = if freq.is_finite() && freq > 0.0 {
            let d = freq / f;
            let schutz = if freq <= SCHUTZ_AB * f {
                1.0
            } else if freq >= SCHUTZ_BIS * f {
                0.0
            } else {
                let x = (freq - SCHUTZ_AB * f) / ((SCHUTZ_BIS - SCHUTZ_AB) * f);
                0.5 * (1.0 + (core::f64::consts::PI * x).cos())
            };
            // Die Vorstufe sitzt in der Säge vor der PolyBLEP-Korrektur, der Frequenzschutz
            // danach.
            let wert = if schutz > 0.0 {
                let roh = if self.fein {
                    let jetzt = welle_fein(self.welle, self.u, d, vorstufe_d);
                    let vorher = if self.fein_lief {
                        f64::from(self.fein_alt)
                    } else {
                        jetzt
                    };
                    self.fein_alt = jetzt as f32;
                    (1.0 + ENTZERR) * jetzt - ENTZERR * vorher
                } else if self.welle == 0 {
                    saege_vorstufe(self.u, d, vorstufe_d)
                } else {
                    rechteck(self.u, d)
                };
                self.fein_lief = self.fein;
                schutz * roh
            } else {
                0.0
            };
            let weiter = self.u + d;
            self.u = umlauf(weiter);
            if weiter >= 1.0 {
                self.welle = self.welle_ziel;
                self.umlauf = (self.umlauf + 1) % 16;
            }
            wert
        } else {
            0.0
        };

        // Akzentstufe und Filterfrequenz. Der Akzent-Sog lädt mit `c_lag` und entlädt mit
        // `c_lag_ent`; bei `kurz` sind beide gleich.
        let a = if self.gate && self.akzent { 1.0 } else { 0.0 };
        let drive = a * akzent_menge * self.e;
        self.fast = toward(self.fast, drive, f64::from(self.c_fast));
        let c_lag = if drive > self.lag {
            self.c_lag
        } else {
            self.c_lag_ent
        };
        self.lag = toward(self.lag, drive, f64::from(c_lag));
        let w = (1.0 - r) * self.fast + r * self.lag;
        let mut fc = self.filterfrequenz(f, w, tonhoehe);
        if schreien > 0.0 {
            let hub = SCHREI_OKT * schreien * saettigen(f64::from(self.rueck), 2.0);
            fc = (fc * hub.exp2()).max(20.0).min((0.40 * f).min(18_000.0));
        }
        let gain = self.v * (1.0 + 0.55 * self.fast + 0.25 * self.lag) * f64::from(self.staerke[0]);
        let aus = gain
            * match self.kern {
                LeiterKern::Hades => {
                    self.leiter
                        .schritt_kern(osz, fc, r, f, LeiterKern::Hades, biss)
                }
                LeiterKern::Diode => self.diodenkette(osz, fc, r, f, biss),
            };
        if schreien > 0.0 {
            let tief = f64::from(self.rueck_tief);
            let g = (core::f64::consts::TAU * SCHREI_HOCHPASS_HZ / f).min(1.0);
            let neu = tief + (aus - tief) * g;
            let ohne = aus - neu;
            // Was nicht endlich oder zu klein ist, beginnt leer.
            let halten = |x: f64| {
                if x.is_finite() && x.abs() >= KLEIN {
                    x as f32
                } else {
                    0.0
                }
            };
            (self.rueck, self.rueck_tief) = (halten(ohne), halten(neu));
        } else {
            (self.rueck, self.rueck_tief) = (0.0, 0.0);
        }

        // Nach dem ausgegebenen Wert: E, V, Gleiten.
        let c_e = if a > 0.0 {
            self.c_akzent_abklingen
        } else {
            self.c_abklingen
        };
        self.e = toward(self.e, 0.0, c_e);
        if self.v_rest > 0 {
            self.v_rest -= 1;
            self.v = if self.v_rest == 0 {
                1.0
            } else {
                self.v + self.v_schritt
            };
        } else if self.gate {
            // Auch bei offenem Gate rastet V bei V_NULL ein.
            self.v = toward(self.v, 0.0, f64::from(self.c_v_offen));
            if self.v < V_NULL {
                self.v = 0.0;
            }
        } else {
            self.v = toward(self.v, 0.0, f64::from(self.c_v_zu));
            if self.v < V_NULL {
                self.v = 0.0;
            }
        }
        self.p = toward(self.p, f64::from(self.ziel), self.c_gleiten);
        for x in [&mut self.e, &mut self.fast, &mut self.lag] {
            if x.abs() < KLEIN {
                *x = 0.0;
            }
        }
        aus as f32
    }

    /// Die Resonanzreferenz aus Hauptverlauf `E`, Akzentanteil `w` und den geglätteten Reglern (Basis,
    /// Hüllkurve, Tonfolge).
    #[inline]
    fn filterfrequenz(&self, f: f64, w: f64, tonhoehe: f64) -> f64 {
        let log_basis = f64::from(self.glatt[1]);
        let huelle = f64::from(self.glatt[3]) * f64::from(self.staerke[1]);
        let tonfolge = f64::from(self.glatt[5]);
        let (okt, unten) = match self.kern {
            LeiterKern::Hades => (
                huelle * self.e + 2.4 * w + tonfolge * (tonhoehe - 48.0) / 12.0,
                20.0,
            ),
            LeiterKern::Diode => (
                huelle * (self.e - HUELLE_VERSATZ_DIODE)
                    + AKZENT_OKT_DIODE * w
                    + tonfolge * (tonhoehe - 48.0) / 12.0,
                if self.weg_voll {
                    FC_MIN_DIODE
                } else {
                    FC_MIN_DIODE_KURZ
                },
            ),
        };
        // Obergrenze nie unter der Untergrenze: `clamp` darf im Callback nicht in Panik geraten.
        let fc_hoch = if 0.40 * f > unten {
            (0.40 * f).min(18_000.0)
        } else {
            unten
        };
        (log_basis + okt).exp2().clamp(unten, fc_hoch)
    }

    /// Der Weg im Kern der Diodenleiter: Hochpass vor der Leiter, die Leiter mit Hochpass im Rückweg,
    /// Hochpass dahinter und der Pegelausgleich der Resonanz.
    #[inline]
    fn diodenkette(&mut self, x: f64, fc: f64, r: f64, f: f64, biss: f64) -> f64 {
        let [ein, rueckweg, aus] = self.g_hp;
        let a = hochpass(&mut self.hp_ein, x, ein);
        let y = self.leiter.schritt_diode_mit(a, fc, r, f, rueckweg, biss);
        hochpass(&mut self.hp_aus, y, aus) * ausgleich_diode(r)
    }

    /// Innenwerte: Filter und Ton, wie der nächste Frame sie rechnet, Lautstärke und Hauptverlauf.
    pub fn innen(&self, fs: f32) -> Innen {
        Innen {
            filter_hz: self.filter_jetzt(fs) as f32,
            huelle: self.v as f32,
            filterhuelle: self.e as f32,
            ton_hz: frequenz(self.p + f64::from(self.glatt[0])) as f32,
            ..Innen::NICHTS
        }
    }

    /// Die Resonanzreferenz, mit der der nächste Frame ungefähr rechnet: Akzentstufen und Hauptverlauf, wie sie jetzt
    /// stehen, die geglätteten Regler wie in [`Self::basis`].
    pub fn filter_jetzt(&self, fs: f32) -> f64 {
        let r = f64::from(self.glatt[2]);
        let w = (1.0 - r) * self.fast + r * self.lag;
        let tonhoehe = self.p + f64::from(self.glatt[0]);
        self.filterfrequenz(f64::from(fs.max(1.0)), w, tonhoehe)
    }

    /// Hauptverlauf, Gate, Tonhöhe, schnelle Akzentstufe und `V` (für die Prüfvektoren).
    #[cfg(test)]
    pub fn sicht(&self) -> (f64, bool, f64, f64, f64) {
        (self.e, self.gate, self.p, self.fast, self.v)
    }

    /// Die langsame Akzentstufe `lag` (der Akzent-Sog) und der Kern (für die Prüfvektoren).
    #[cfg(test)]
    pub fn sog_sicht(&self) -> (f64, LeiterKern) {
        (self.lag, self.kern)
    }
}
