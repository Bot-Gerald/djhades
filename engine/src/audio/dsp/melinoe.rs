//! Melinoe: Raum und Glanz, der Rückweg D des Sequenzers.
//!
//! Echtzeit-Zone. Alle Puffer entstehen in [`Melinoe::neu`] und werden dort beschrieben; `schritt`, `setze` und
//! `saeubere` allozieren nicht, sperren nicht, schreiben nichts nach außen und haben keinen Panikpfad (Ringindizes per
//! Maske und `get`, Tafelzugriffe per `get`). Die Leitungen säubern beim Schreiben, alle anderen Zustände der
//! Kontrolltakt alle 8 Frames.

use super::mixkern::{Regler, beschrieben, hadamard8};

use core::f64::consts::PI as PI64;

// ------------------------------------------------------------------------------------------------ Konstanten

/// Kanäle in Diffusor und Netz.
const KANAELE: usize = 8;
/// Diffusionsstufen.
const STUFEN: usize = 4;
/// Die Kanäle, deren Rückkopplung der Shimmer verschiebt (die Hälfte des Netzes).
const SCHIMMER_KANAELE: usize = 4;
/// Kontrolltakt: Ducking-Ziel und Denormal-Säuberung alle 8 Frames, Koeffizienten alle 32.
const TAKT_KLEIN: u32 = 8;
const TAKT_GROSS: u32 = 32;
/// Schwelle der Denormal-Säuberung (−300 dBFS); siehe Modulkopf.
const DENORMAL_SCHWELLE: f32 = 1.0e-15;
/// ln(1000): von 1 auf −60 dB.
const LN_TAUSEND: f64 = 6.907_755_278_982_137;
/// Grundlängen der acht Leitungen in ms bei Größe 1 (wie der Clubhall; auf Primzahlen gerundet).
const FDN_MS: [f64; KANAELE] = [101.3, 109.7, 127.9, 139.1, 163.3, 170.9, 191.3, 205.7];
/// Verzögerungsbereich jeder Diffusionsstufe in ms bei Größe 1 (wie der Clubhall).
const DIFFUSION_MS: [f64; STUFEN] = [43.9, 23.3, 11.9, 6.1];
/// Kanaltausch und Vorzeichen je Diffusionsstufe (wie der Clubhall).
const TAUSCH: [[usize; KANAELE]; STUFEN] = [
    [1, 2, 3, 4, 5, 6, 7, 0],
    [3, 0, 5, 2, 7, 4, 1, 6],
    [2, 5, 0, 7, 4, 1, 6, 3],
    [5, 6, 7, 0, 1, 2, 3, 4],
];
const VORZEICHEN: [[f32; KANAELE]; STUFEN] = [
    [1.0, -1.0, 1.0, 1.0, -1.0, 1.0, -1.0, -1.0],
    [-1.0, 1.0, 1.0, -1.0, 1.0, -1.0, -1.0, 1.0],
    [1.0, 1.0, -1.0, -1.0, -1.0, 1.0, 1.0, -1.0],
    [-1.0, -1.0, 1.0, 1.0, 1.0, -1.0, 1.0, -1.0],
];
/// Umlaufraten der Modulation je Leitung in Hz: langsamer als im Clubhall (weite Fahne, wenig Leiern).
const MOD_HZ: [f64; KANAELE] = [0.23, 0.29, 0.31, 0.37, 0.41, 0.47, 0.53, 0.59];
/// Größter Hub der Modulation in ms (bei Modulation 1).
const MOD_HUB_MS: f64 = 2.0;
/// Zwischenabgriffe je Leitung (Anteile ihrer Länge, wie der Clubhall).
const ABGRIFF_A: [f32; KANAELE] = [0.31, 0.37, 0.29, 0.35, 0.33, 0.27, 0.39, 0.30];
const ABGRIFF_B: [f32; KANAELE] = [0.67, 0.61, 0.71, 0.63, 0.69, 0.73, 0.65, 0.59];
/// Grenzen der Größe.
const GROESSE_MIN: f32 = 0.5;
const GROESSE_MAX: f32 = 2.0;
const GLEIT_S: f64 = 0.300;
/// Größte Vorverzögerung in ms.
const PREDELAY_MAX_MS: f32 = 500.0;
/// Höhendämpfung: Ecke und Anteil der Fahne, den die Höhen über ihr halten.
const DAEMPF_HZ: f64 = 6_000.0;
const HOCH_ANTEIL: f64 = 0.5;
/// Pegel des Diffusorabgriffs (frühe Dichte).
const FRUEH: f32 = 0.5;
/// Bezugszeit des Eingangsausgleichs: längere Fahnen bekommen weniger Eingang, `(T/T60)^¼`.
const T_BEZUG: f64 = 4.0;
/// Fensterlänge (Korn) des Tonhöhenschiebers in ms: Kornrate (r − 1)/Korn, bei der Oktave 14,3 Hz.
const KORN_MS: f64 = 70.0;
/// Zufälliger Versatz je Korn (0 bis 15 ms, gezogen am Sprung des Kopfes, wo sein Gewicht null ist).
const KORN_VERSATZ_MS: f64 = 15.0;
/// Grenze des Schiebe-Tiefpasses als Anteil der Abtastrate: das Doppelte bleibt unter 0,45·fs.
const SCHIEBE_TP_ANTEIL: f64 = 0.225;
const SCHIMMER_RESERVE: f64 = 0.9;
/// Hochpass hinter dem Schieber: Unter 150 Hz lesen beide Köpfe fast dasselbe wie der Hauptkopf (korreliert), dort
/// darf nichts dazukommen, sonst überstiege der Schleifengewinn eins.
const SCHIMMER_HP_HZ: f64 = 150.0;
/// Butterworth 4. Ordnung als zwei SVF-Stufen.
const BW4_Q: [f64; 2] = [0.541_196_100_146_197, 1.306_562_964_876_376_5];
/// Güte der Butterworth-Filter 2. Ordnung.
const BUTTER_Q: f64 = core::f64::consts::FRAC_1_SQRT_2;
/// Unter dieser Frequenz ist die Seite gesperrt (vier Hochpässe, 48 dB/Okt.): Bass mono.
const SEITE_HP_HZ: f64 = 200.0;
/// Funkeln: Band des Erregers, Hüllkurve, Boden der Pegelführung, Nachhochpass, Gewinn.
const FUNKEL_HP_HZ: f64 = 3_500.0;
const FUNKEL_TP_ANTEIL: f64 = 0.225;
const FUNKEL_NACH_HP_HZ: f64 = 5_000.0;
/// Rückfall des Spitzenhalters (länger als eine Periode der tiefsten Erregerfrequenz, 0,29 ms).
const FUNKEL_HUELLE_MS: f64 = 10.0;
const FUNKEL_BODEN: f32 = 1.0e-4;
const FUNKEL_GEWINN: f32 = 3.0;
/// Ducking: Hüllkurve des Schlüssels und die Kennlinie (unter −40 dBFS nichts, ab −16 dBFS die ganze Tiefe).
const DUCK_ANSTIEG_MS: f64 = 10.0;
const DUCK_RUECKFALL_MS: f64 = 250.0;
const DUCK_UNTEN_DB: f32 = -40.0;
const DUCK_OBEN_DB: f32 = -16.0;
/// Ausgangsgewinn des nassen Anteils (wie der Clubhall).
const AUS_GEWINN: f32 = 0.5;
/// Eingänge werden auf ±64 (+36 dBFS) begrenzt: Kein endlicher Wert läuft im Netz über.
const EIN_GRENZE: f32 = 64.0;
/// Unter diesem Betrag gilt Ein- oder Ausgang als still.
const STILLE_SCHWELLE: f32 = 1.0e-7;
/// Rampen: kürzeste, längste, Vorgabe nach einer Pause, Abstand, ab dem ein Wert als neuer Griff gilt.
const RAMPE_MIN_S: f32 = 0.005;
const RAMPE_MAX_S: f32 = 0.050;
const RAMPE_VORGABE_S: f32 = 0.030;
const RAMPE_GRIFF_S: f32 = 0.080;

// ------------------------------------------------------------------------------------------------ Regler

const GROESSE: usize = 0;
const FAHNE: usize = 1;
const SCHIMMER: usize = 2;
const INTERVALL: usize = 3;
const FUNKELN: usize = 4;
const MODULATION: usize = 5;
const PREDELAY: usize = 6;
const LOW_CUT: usize = 7;
const HIGH_CUT: usize = 8;
const FREEZE: usize = 9;
const DUCK: usize = 10;
const BREITE: usize = 11;
const PEGEL: usize = 12;
const REGLER_ZAHL: usize = 13;

/// Die Reglertafel (Kennung, Bereich, Vorgabe, Einheit). `setze` begrenzt auf denselben Bereich. Der Pegel ist der
/// dreizehnte Regler: Jeder Return trägt einen (`hall.levelDb`, `delay.levelDb`).
pub const MELINOE_REGLER: [Regler; REGLER_ZAHL] = [
    Regler {
        kennung: "melinoe.size",
        min: 0.5,
        max: 2.0,
        vorgabe: 1.2,
        einheit: "",
    },
    Regler {
        kennung: "melinoe.decaySeconds",
        min: 2.0,
        max: 30.0,
        vorgabe: 8.0,
        einheit: "s",
    },
    Regler {
        kennung: "melinoe.shimmer",
        min: 0.0,
        max: 1.0,
        vorgabe: 0.3,
        einheit: "",
    },
    Regler {
        kennung: "melinoe.intervalSemitones",
        min: 1.0,
        max: 12.0,
        vorgabe: 12.0,
        einheit: "HT",
    },
    Regler {
        kennung: "melinoe.sparkle",
        min: 0.0,
        max: 1.0,
        vorgabe: 0.3,
        einheit: "",
    },
    Regler {
        kennung: "melinoe.mod",
        min: 0.0,
        max: 1.0,
        vorgabe: 0.5,
        einheit: "",
    },
    Regler {
        kennung: "melinoe.predelayMs",
        min: 0.0,
        max: 500.0,
        vorgabe: 30.0,
        einheit: "ms",
    },
    Regler {
        kennung: "melinoe.lowCutHz",
        min: 20.0,
        max: 1_000.0,
        vorgabe: 180.0,
        einheit: "Hz",
    },
    Regler {
        kennung: "melinoe.highCutHz",
        min: 1_000.0,
        max: 20_000.0,
        vorgabe: 12_000.0,
        einheit: "Hz",
    },
    Regler {
        kennung: "melinoe.freeze",
        min: 0.0,
        max: 1.0,
        vorgabe: 0.0,
        einheit: "",
    },
    Regler {
        kennung: "melinoe.duckDb",
        min: 0.0,
        max: 24.0,
        vorgabe: 0.0,
        einheit: "dB",
    },
    Regler {
        kennung: "melinoe.width",
        min: 0.0,
        max: 2.0,
        vorgabe: 1.2,
        einheit: "",
    },
    Regler {
        kennung: "melinoe.levelDb",
        min: -60.0,
        max: 6.0,
        vorgabe: 0.0,
        einheit: "dB",
    },
];

/// In welchem Maß ein Regler gleitet: Oktaven (Frequenzen, Fahne), sonst in seiner Einheit.
#[inline]
fn in_mass(index: usize, v: f32) -> f32 {
    match index {
        FAHNE | LOW_CUT | HIGH_CUT => v.max(1.0e-3).log2(),
        _ => v,
    }
}

#[inline]
fn aus_mass(index: usize, v: f32) -> f32 {
    match index {
        FAHNE | LOW_CUT | HIGH_CUT => v.exp2(),
        _ => v,
    }
}

/// Ob ein Regler Koeffizienten des Kontrolltakts trägt.
#[inline]
fn traegt_koeffizienten(index: usize) -> bool {
    matches!(
        index,
        FAHNE | SCHIMMER | INTERVALL | LOW_CUT | HIGH_CUT | FREEZE
    )
}

// ------------------------------------------------------------------------------------------------ Bausteine

#[inline]
fn flush(x: &mut f32, schwelle: f32) {
    if x.abs() < schwelle {
        *x = 0.0;
    }
}

#[inline]
fn s_kurve(p: f32) -> f32 {
    p * p * (3.0 - 2.0 * p)
}

/// Pegel aus dB: −60 dB ist aus (exakt 0); unter −54 dB läuft er linear auf 0 aus, damit das Ende einer Rampe
/// keine Stufe ist (wie der Körper der Verzerrerkette).
#[inline]
fn pegel_lin(db: f32) -> f32 {
    if db <= -60.0 {
        return 0.0;
    }
    let g = 10f32.powf(db / 20.0);
    if db < -54.0 { g * (db + 60.0) / 6.0 } else { g }
}

fn ist_prim(n: usize) -> bool {
    if n < 2 {
        return false;
    }
    let mut d = 2;
    while d * d <= n {
        if n.is_multiple_of(d) {
            return false;
        }
        d += 1;
    }
    true
}

fn naechste_primzahl(mut n: usize) -> usize {
    while !ist_prim(n) {
        n += 1;
    }
    n
}

/// Verzögerungsleitung mit Zweierpotenz-Ring. Der Puffer entsteht beim Bau und wird dort beschrieben. Beim Schreiben
/// wird alles unter der Denormal-Schwelle null: Kein gespeicherter Wert liegt zwischen 0 und 1e-15.
#[derive(Debug)]
struct Leitung {
    puffer: Vec<f32>,
    maske: usize,
    schreib: usize,
}

impl Leitung {
    /// Steuerpfad: eine Leitung, die mindestens `max_verzoegerung` Frames zurückreicht.
    fn neu(max_verzoegerung: usize) -> Self {
        let n = (max_verzoegerung + 8).next_power_of_two().max(16);
        Self {
            puffer: beschrieben(n, 0.0),
            maske: n - 1,
            schreib: 0,
        }
    }

    #[inline]
    fn schreibe(&mut self, x: f32) {
        let x = if x.abs() < DENORMAL_SCHWELLE { 0.0 } else { x };
        if let Some(platz) = self.puffer.get_mut(self.schreib & self.maske) {
            *platz = x;
        }
        self.schreib = (self.schreib + 1) & self.maske;
    }

    /// `x[n − verz]`, gelesen vor dem Schreiben des laufenden Frames; `verz >= 1`.
    #[inline]
    fn lies(&self, verz: usize) -> f32 {
        self.puffer
            .get(self.schreib.wrapping_sub(verz) & self.maske)
            .copied()
            .unwrap_or(0.0)
    }

    /// Gebrochene Verzögerung, linear interpoliert; unter 1 wird 1 gelesen.
    #[inline]
    fn lies_linear(&self, verz: f32) -> f32 {
        let verz = verz.max(1.0);
        let n = verz as usize;
        let f = verz - n as f32;
        let a = self.lies(n);
        if f == 0.0 {
            return a;
        }
        a + (self.lies(n + 1) - a) * f
    }

    /// Lagrange 3. Ordnung über vier Stützstellen (n − 1 … n + 2); `n >= 2`, `f` in [0, 1).
    #[inline]
    fn lagrange(&self, n: usize, f: f32) -> f32 {
        if f == 0.0 {
            return self.lies(n);
        }
        let x0 = self.lies(n - 1);
        let x1 = self.lies(n);
        let x2 = self.lies(n + 1);
        let x3 = self.lies(n + 2);
        let fm1 = f - 1.0;
        let fm2 = f - 2.0;
        let fp1 = f + 1.0;
        let h0 = -f * fm1 * fm2 * (1.0 / 6.0);
        let h1 = fp1 * fm1 * fm2 * 0.5;
        let h2 = -fp1 * f * fm2 * 0.5;
        let h3 = fp1 * f * fm1 * (1.0 / 6.0);
        h0 * x0 + h1 * x1 + h2 * x2 + h3 * x3
    }

    /// Gebrochene Verzögerung (f32), kubisch; unter 2 wird 2 gelesen.
    #[inline]
    fn lies_kubisch(&self, verz: f32) -> f32 {
        let verz = verz.max(2.0);
        let n = verz as usize;
        self.lagrange(n, verz - n as f32)
    }

    /// Gebrochene Verzögerung in f64 (Leseköpfe des Schiebers: Die Rate bleibt über Stunden genau), kubisch.
    #[inline]
    fn lies_kubisch64(&self, verz: f64) -> f32 {
        let verz = verz.max(2.0);
        let n = verz as usize;
        self.lagrange(n, (verz - n as f64) as f32)
    }

    /// Notanker ohne Allokation: alles null.
    fn nullen(&mut self) {
        self.puffer.fill(0.0);
        self.schreib = 0;
    }
}

/// Koeffizienten eines TPT-Zustandsvariablenfilters (Simper; Formeln wie `mixkern::TptKoeff`).
#[derive(Debug, Clone, Copy, Default)]
struct SvfKoeff {
    a1: f32,
    a2: f32,
    a3: f32,
    k: f32,
}

impl SvfKoeff {
    fn neu(fs: f64, fc: f64, q: f64) -> Self {
        let f = fc.clamp(5.0, 0.49 * fs);
        let g = (PI64 * f / fs).tan();
        let k = 1.0 / q.max(0.3);
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        Self {
            a1: a1 as f32,
            a2: a2 as f32,
            a3: a3 as f32,
            k: k as f32,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Svf {
    ic1: f32,
    ic2: f32,
}

impl Svf {
    /// Ein Schritt: (Tiefpass, Bandpass, Hochpass). Ein Eingang unter der Schwelle zählt als null.
    #[inline]
    fn schritt(&mut self, k: &SvfKoeff, x: f32) -> (f32, f32, f32) {
        let x = if x.abs() < DENORMAL_SCHWELLE { 0.0 } else { x };
        let v3 = x - self.ic2;
        let v1 = k.a1 * self.ic1 + k.a2 * v3;
        let v2 = self.ic2 + k.a2 * self.ic1 + k.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        (v2, v1, x - k.k * v1 - v2)
    }

    #[inline]
    fn tiefpass(&mut self, k: &SvfKoeff, x: f32) -> f32 {
        self.schritt(k, x).0
    }

    #[inline]
    fn hochpass(&mut self, k: &SvfKoeff, x: f32) -> f32 {
        self.schritt(k, x).2
    }

    #[inline]
    fn flush(&mut self, schwelle: f32) {
        flush(&mut self.ic1, schwelle);
        flush(&mut self.ic2, schwelle);
    }

    fn endlich(&self) -> bool {
        self.ic1.is_finite() && self.ic2.is_finite()
    }
}

/// Eine lineare Rampe im Hörmaß des Reglers (wie die Verzerrerkette).
#[derive(Debug, Clone, Copy)]
struct Rampe {
    wert: f32,
    ziel: f32,
    schritt: f32,
    rest: u32,
    zuletzt: u64,
    /// Der Abstand davor (Frames): Die Rampe dauert anderthalbmal so lange wie der grössere der beiden letzten.
    abstand: u64,
}

impl Rampe {
    fn bei(v: f32) -> Self {
        Self {
            wert: v,
            ziel: v,
            schritt: 0.0,
            rest: 0,
            zuletzt: u64::MAX,
            abstand: 0,
        }
    }

    #[inline]
    fn weiter(&mut self) -> bool {
        if self.rest == 0 {
            return false;
        }
        self.rest -= 1;
        self.wert = if self.rest == 0 {
            self.ziel
        } else {
            self.wert + self.schritt
        };
        true
    }
}

/// Das Fenster der Leseköpfe: S-Kurve über dem Dreieck. Bei p = 0 null, bei ½ eins; `fenster(p) + fenster(p ± ½) = 1`
/// exakt, weil die S-Kurve punktsymmetrisch ist (S(1 − t) = 1 − S(t)).
#[inline]
fn fenster(p: f64) -> f32 {
    let t = (1.0 - (2.0 * p - 1.0).abs()) as f32;
    s_kurve(t)
}

/// Der Tonhöhenschieber: zwei Leseköpfe in der Leitung zwischen `basis + versatz + korn` und `basis + versatz`, deren
/// Verzögerung je Frame um (r − 1) fällt (Frequenz × r), um eine halbe Periode versetzt und mit Fenstern überblendet,
/// die sich zu eins ergänzen. `p` ist die Phase in [0, 1), `versatz` der Zufallsversatz je Kopf.
#[inline]
fn schieber(leitung: &Leitung, basis: f64, p: f64, korn: f64, versatz: &[f64; 2]) -> f32 {
    let p2 = if p >= 0.5 { p - 0.5 } else { p + 0.5 };
    let w1 = fenster(p);
    let a = leitung.lies_kubisch64(basis + versatz[0] + korn * (1.0 - p));
    let b = leitung.lies_kubisch64(basis + versatz[1] + korn * (1.0 - p2));
    b + w1 * (a - b)
}

/// Neue Zufallsversätze an den Sprüngen: Kopf 1 springt, wenn die Phase umläuft, Kopf 2, wenn sie ½ überschreitet;
/// dort ist das Gewicht des springenden Kopfes null, der Wechsel also klickfrei.
#[inline]
fn versatz_an_spruengen(alt: f64, neu: f64, versatz: &mut [f64; 2], zufall: &mut u32, spanne: f64) {
    if neu < alt {
        versatz[0] = ziehe(zufall) * spanne;
    }
    if alt < 0.5 && neu >= 0.5 {
        versatz[1] = ziehe(zufall) * spanne;
    }
}

/// Gleichverteilt in [0, 1) (xorshift32, feste Saat: live gleich Render, blockweise gleich am Stück).
#[inline]
fn ziehe(z: &mut u32) -> f64 {
    *z ^= *z << 13;
    *z ^= *z >> 17;
    *z ^= *z << 5;
    f64::from(*z >> 8) / 16_777_216.0
}

// ------------------------------------------------------------------------------------------------ Melinoe

/// Der Raum: FDN-Hall mit langer Fahne, Shimmer, Funkeln, Freeze, Ducking und Breite.
#[derive(Debug)]
pub struct Melinoe {
    fs: f32,
    fs64: f64,
    frame: u64,
    takt: u32,
    rampen: [Rampe; REGLER_ZAHL],
    bewegt: bool,
    koeff_faellig: bool,
    rampe_min: u64,
    rampe_max: u64,
    rampe_vorgabe: u64,
    rampe_griff: u64,
    // je Frame abgeleitet
    freeze: f32,
    schimmer: f32,
    funkeln: f32,
    hub: f32,
    breite: f32,
    predelay: f32,
    predelay_ganz: bool,
    pegel: f32,
    duck_tiefe: f32,
    // Größe und Längen
    groesse_ziel: f32,
    diff_grund: [[f32; KANAELE]; STUFEN],
    diff_alt: [[f32; KANAELE]; STUFEN],
    diff_neu: [[f32; KANAELE]; STUFEN],
    fdn_grund: [f32; KANAELE],
    fdn_alt: [f32; KANAELE],
    fdn_neu: [f32; KANAELE],
    gleit_p: f32,
    gleit_schritt: f32,
    gleitet: bool,
    // Koeffizienten
    k_low: SvfKoeff,
    k_high: SvfKoeff,
    k_schiebe: [SvfKoeff; 2],
    k_seite: SvfKoeff,
    k_funkel_hp: SvfKoeff,
    k_funkel_tp: SvfKoeff,
    k_funkel_nach: SvfKoeff,
    a_hoch: f32,
    a_funkel: f32,
    duck_an: f32,
    duck_ab: f32,
    g_m: [f32; KANAELE],
    g_h: [f32; KANAELE],
    /// Gewicht der geschobenen Köpfe je Shimmer-Kanal (aus der Energiereserve der Fahne).
    sigma: [f32; SCHIMMER_KANAELE],
    k_schimmer_hp: SvfKoeff,
    w_a: [f32; KANAELE],
    w_b: [f32; KANAELE],
    ein_gewinn: f32,
    korn: f64,
    dp: f64,
    versatz_spanne: f64,
    hub_max: f32,
    // Zustände
    low: [Svf; 2],
    high: [Svf; 2],
    vor: [Leitung; 2],
    diff: [[Leitung; KANAELE]; STUFEN],
    fdn: [Leitung; KANAELE],
    tp_hoch: [f32; KANAELE],
    schiebe_tp: [[Svf; 2]; SCHIMMER_KANAELE],
    schimmer_hp: [Svf; SCHIMMER_KANAELE],
    schimmer_laeuft: bool,
    phase: f64,
    versatz: [[f64; 2]; SCHIMMER_KANAELE],
    zufall: u32,
    lfo: [f32; KANAELE],
    lfo_schritt: [f32; KANAELE],
    funkel_hp: [Svf; 2],
    funkel_tp: [Svf; 2],
    funkel_nach: [Svf; 2],
    funkel_huelle: [f32; 2],
    funkel_laeuft: bool,
    seite: [Svf; 4],
    duck_huelle: f32,
    duck_gewinn: f32,
    duck_ziel: f32,
    duck_schritt: f32,
    stille: u32,
    stille_grenze: u32,
    kaputt: bool,
}

impl Melinoe {
    /// Ein Raum mit den Vorgaben der Reglertafel, still. Steuerpfad (alloziert und beschreibt alle Puffer).
    pub fn neu(abtastrate: f32) -> Self {
        // Nach oben begrenzt, damit kein unsinniger Wert die Puffergrößen überlaufen lässt.
        let fs = if abtastrate.is_finite() {
            abtastrate.clamp(8_000.0, 384_000.0)
        } else {
            48_000.0
        };
        let fs64 = f64::from(fs);
        let fdn_grund: [f32; KANAELE] = core::array::from_fn(|k| {
            naechste_primzahl((FDN_MS[k] * 0.001 * fs64).round() as usize) as f32
        });
        // Diffusor aus demselben Zahlenstrom wie der Clubhall.
        let mut saat: u32 = 0x1F2E_3D4C;
        let mut diff_grund = [[1.0f32; KANAELE]; STUFEN];
        for (s, zeile) in diff_grund.iter_mut().enumerate() {
            for (k, wert) in zeile.iter_mut().enumerate() {
                saat = saat.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let r = f64::from(saat >> 8) / 16_777_216.0;
                let ms = DIFFUSION_MS[s] * (k as f64 + r) / KANAELE as f64;
                *wert = (ms * 0.001 * fs64).round().max(1.0) as f32;
            }
        }
        let hub_max = (MOD_HUB_MS * 0.001 * fs64) as f32;
        let korn = KORN_MS * 0.001 * fs64;
        let versatz_spanne = KORN_VERSATZ_MS * 0.001 * fs64;
        let gmax = f64::from(GROESSE_MAX);
        let diff: [[Leitung; KANAELE]; STUFEN] = core::array::from_fn(|s| {
            core::array::from_fn(|k| {
                Leitung::neu((f64::from(diff_grund[s][k]) * gmax) as usize + 4)
            })
        });
        let fdn: [Leitung; KANAELE] = core::array::from_fn(|k| {
            let schieber = if k < SCHIMMER_KANAELE {
                (korn + versatz_spanne) as usize + 3
            } else {
                0
            };
            Leitung::neu(
                (f64::from(fdn_grund[k]) * gmax) as usize + hub_max as usize + schieber + 8,
            )
        });
        let vor_frames = (f64::from(PREDELAY_MAX_MS) * 0.001 * fs64) as usize + 4;
        let vor = [Leitung::neu(vor_frames), Leitung::neu(vor_frames)];
        let mut gesamt = vor_frames as u32;
        for zeile in &diff_grund {
            gesamt += (f64::from(zeile.iter().fold(0.0f32, |m, v| m.max(*v))) * gmax) as u32;
        }
        gesamt += (f64::from(fdn_grund[KANAELE - 1]) * gmax) as u32
            + hub_max as u32
            + (korn + versatz_spanne) as u32;
        let s = |sek: f32| (sek * fs) as u64;
        let rampen: [Rampe; REGLER_ZAHL] =
            core::array::from_fn(|i| Rampe::bei(in_mass(i, MELINOE_REGLER[i].vorgabe)));
        let groesse = MELINOE_REGLER[GROESSE].vorgabe;
        let fdn_neu: [f32; KANAELE] =
            core::array::from_fn(|k| (fdn_grund[k] * groesse).round().max(8.0));
        let diff_neu: [[f32; KANAELE]; STUFEN] = core::array::from_fn(|st| {
            core::array::from_fn(|k| (diff_grund[st][k] * groesse).round().max(1.0))
        });
        let einpol = |hz: f64| (1.0 - (-2.0 * PI64 * hz / fs64).exp()) as f32;
        let folger = |ms: f64| (1.0 - (-1.0 / (ms * 0.001 * fs64)).exp()) as f32;
        let mut m = Self {
            fs,
            fs64,
            frame: 0,
            takt: 0,
            rampen,
            bewegt: false,
            koeff_faellig: true,
            rampe_min: s(RAMPE_MIN_S),
            rampe_max: s(RAMPE_MAX_S),
            rampe_vorgabe: s(RAMPE_VORGABE_S),
            rampe_griff: s(RAMPE_GRIFF_S),
            freeze: 0.0,
            schimmer: 0.0,
            funkeln: 0.0,
            hub: 0.0,
            breite: 1.0,
            predelay: 1.0,
            predelay_ganz: true,
            pegel: AUS_GEWINN,
            duck_tiefe: 0.0,
            groesse_ziel: groesse,
            diff_grund,
            diff_alt: diff_neu,
            diff_neu,
            fdn_grund,
            fdn_alt: fdn_neu,
            fdn_neu,
            gleit_p: 1.0,
            gleit_schritt: (1.0 / (GLEIT_S * fs64)) as f32,
            gleitet: false,
            k_low: SvfKoeff::default(),
            k_high: SvfKoeff::default(),
            k_schiebe: [
                SvfKoeff::neu(fs64, SCHIEBE_TP_ANTEIL * fs64, BW4_Q[0]),
                SvfKoeff::neu(fs64, SCHIEBE_TP_ANTEIL * fs64, BW4_Q[1]),
            ],
            k_seite: SvfKoeff::neu(fs64, SEITE_HP_HZ, BUTTER_Q),
            k_funkel_hp: SvfKoeff::neu(fs64, FUNKEL_HP_HZ, BUTTER_Q),
            k_funkel_tp: SvfKoeff::neu(fs64, FUNKEL_TP_ANTEIL * fs64, BUTTER_Q),
            k_funkel_nach: SvfKoeff::neu(fs64, FUNKEL_NACH_HP_HZ, BUTTER_Q),
            a_hoch: einpol(DAEMPF_HZ),
            a_funkel: (-1.0 / (FUNKEL_HUELLE_MS * 0.001 * fs64)).exp() as f32,
            duck_an: folger(DUCK_ANSTIEG_MS),
            duck_ab: folger(DUCK_RUECKFALL_MS),
            g_m: [0.0; KANAELE],
            g_h: [0.0; KANAELE],
            sigma: [0.0; SCHIMMER_KANAELE],
            k_schimmer_hp: SvfKoeff::neu(fs64, SCHIMMER_HP_HZ, BUTTER_Q),
            w_a: [0.0; KANAELE],
            w_b: [0.0; KANAELE],
            ein_gewinn: 1.0,
            korn,
            dp: 0.0,
            versatz_spanne,
            hub_max,
            low: [Svf::default(); 2],
            high: [Svf::default(); 2],
            vor,
            diff,
            fdn,
            tp_hoch: [0.0; KANAELE],
            schiebe_tp: [[Svf::default(); 2]; SCHIMMER_KANAELE],
            schimmer_hp: [Svf::default(); SCHIMMER_KANAELE],
            schimmer_laeuft: false,
            phase: 0.0,
            versatz: [[0.0; 2]; SCHIMMER_KANAELE],
            zufall: 0x6D2B_79F5,
            lfo: core::array::from_fn(|k| k as f32 / KANAELE as f32),
            lfo_schritt: core::array::from_fn(|k| (MOD_HZ[k] / fs64) as f32),
            funkel_hp: [Svf::default(); 2],
            funkel_tp: [Svf::default(); 2],
            funkel_nach: [Svf::default(); 2],
            funkel_huelle: [0.0; 2],
            funkel_laeuft: false,
            seite: [Svf::default(); 4],
            duck_huelle: 0.0,
            duck_gewinn: 1.0,
            duck_ziel: 1.0,
            duck_schritt: 0.0,
            stille: u32::MAX / 2,
            stille_grenze: gesamt.saturating_mul(2),
            kaputt: false,
        };
        m.abgeleitet();
        m.rechne_koeffizienten();
        m
    }

    /// Stellt einen Regler der [`MELINOE_REGLER`]-Tafel. `false`: unbekannte Kennung oder kein Wert. Echtzeitfest.
    pub fn setze(&mut self, kennung: &str, wert: f32) -> bool {
        let Some(index) = MELINOE_REGLER.iter().position(|r| r.kennung == kennung) else {
            return false;
        };
        if !wert.is_finite() {
            return false;
        }
        self.setze_index(index, wert);
        true
    }

    /// Ein Regler nach Index: begrenzt, als Rampe angefahren (Dauer nach dem Abstand der Werte), aus der Stille sofort.
    fn setze_index(&mut self, index: usize, wert: f32) {
        let Some(info) = MELINOE_REGLER.get(index) else {
            return;
        };
        let v = wert.clamp(info.min, info.max);
        if index == GROESSE {
            self.setze_groesse(v);
            return;
        }
        let ziel = in_mass(index, v);
        let frame = self.frame;
        let (min, max, vorgabe, griff) = (
            self.rampe_min,
            self.rampe_max,
            self.rampe_vorgabe,
            self.rampe_griff,
        );
        let still = self.still();
        let Some(r) = self.rampen.get_mut(index) else {
            return;
        };
        let abstand = if r.zuletzt == u64::MAX {
            u64::MAX
        } else {
            frame.wrapping_sub(r.zuletzt)
        };
        r.zuletzt = frame;
        let vorher = r.abstand;
        if abstand > 0 {
            r.abstand = if abstand <= griff { abstand } else { vorgabe };
        }
        if ziel == r.ziel {
            return;
        }
        if still {
            // Aus der Stille: kein Ausklang, der eine Rampe hören könnte.
            r.ziel = ziel;
            r.wert = ziel;
            r.rest = 0;
            r.schritt = 0.0;
        } else {
            let dauer = if abstand <= griff {
                (abstand.max(vorher) * 3 / 2).max(min).min(max)
            } else {
                vorgabe
            }
            .max(1);
            r.ziel = ziel;
            r.rest = dauer as u32;
            r.schritt = (ziel - r.wert) / dauer as f32;
        }
        self.bewegt = true;
        if traegt_koeffizienten(index) {
            self.koeff_faellig = true;
        }
    }

    /// Größe: Leitungslängen gleiten in 300 ms als S-Kurve auf ganzzahlige Ziele (wie der Clubhall).
    fn setze_groesse(&mut self, wert: f32) {
        let ziel = wert.clamp(GROESSE_MIN, GROESSE_MAX);
        if ziel == self.groesse_ziel {
            return;
        }
        let w = s_kurve(self.gleit_p.min(1.0));
        for (s, (alt, neu)) in self
            .diff_alt
            .iter_mut()
            .zip(self.diff_neu.iter_mut())
            .enumerate()
        {
            for k in 0..KANAELE {
                alt[k] += (neu[k] - alt[k]) * w;
                neu[k] = (self.diff_grund[s][k] * ziel).round().max(1.0);
            }
        }
        for k in 0..KANAELE {
            self.fdn_alt[k] += (self.fdn_neu[k] - self.fdn_alt[k]) * w;
            self.fdn_neu[k] = (self.fdn_grund[k] * ziel).round().max(8.0);
        }
        self.groesse_ziel = ziel;
        if self.still() {
            self.diff_alt = self.diff_neu;
            self.fdn_alt = self.fdn_neu;
            self.gleit_p = 1.0;
            self.gleitet = false;
        } else {
            self.gleit_p = 0.0;
            self.gleitet = true;
        }
        self.koeff_faellig = true;
    }

    /// Die laufende Länge der Leitung `k` in Frames.
    #[inline]
    fn fdn_laenge(&self, k: usize, w: f32) -> f32 {
        if self.gleitet {
            self.fdn_alt[k] + (self.fdn_neu[k] - self.fdn_alt[k]) * w
        } else {
            self.fdn_neu[k]
        }
    }

    #[inline]
    fn wert(&self, index: usize) -> f32 {
        aus_mass(index, self.rampen[index].wert)
    }

    /// Was je Frame aus den Rampen folgt (nur während sich etwas bewegt).
    fn abgeleitet(&mut self) {
        self.freeze = self.wert(FREEZE).clamp(0.0, 1.0);
        self.schimmer = self.wert(SCHIMMER).clamp(0.0, 1.0);
        self.funkeln = self.wert(FUNKELN).max(0.0);
        self.hub = self.wert(MODULATION).max(0.0) * self.hub_max;
        self.breite = self.wert(BREITE);
        let vor = (self.wert(PREDELAY) * 0.001 * self.fs).max(1.0);
        self.predelay = vor;
        self.predelay_ganz = vor == vor.floor();
        self.pegel = pegel_lin(self.wert(PEGEL)) * AUS_GEWINN;
        self.duck_tiefe = self.wert(DUCK).max(0.0);
    }

    fn rechne_koeffizienten(&mut self) {
        let fs = self.fs64;
        let t60 = f64::from(self.wert(FAHNE)).max(0.5);
        let t_hoch = t60 * HOCH_ANTEIL;
        let f = f64::from(self.freeze);
        let w = s_kurve(self.gleit_p.min(1.0));
        let s = f64::from(self.schimmer);
        for k in 0..KANAELE {
            let tau = f64::from(self.fdn_laenge(k, w)) / fs;
            let gm = (-LN_TAUSEND * tau / t60).exp();
            let gh = (-LN_TAUSEND * tau / t_hoch).exp();
            let gm = gm + f * (1.0 - gm);
            self.g_m[k] = gm as f32;
            self.g_h[k] = (gh + f * (1.0 - gh)) as f32;
            self.w_a[k] = (-LN_TAUSEND * tau * f64::from(ABGRIFF_A[k]) / t60).exp() as f32;
            self.w_b[k] = (-LN_TAUSEND * tau * f64::from(ABGRIFF_B[k]) / t60).exp() as f32;
            // Energiereserve: g²·(1 + σ²) ≤ g² + 0,81·(1 − g²) < 1 für unkorrelierte Köpfe. Freeze (g → 1) nimmt
            // den Shimmer von selbst weg.
            if let Some(sigma) = self.sigma.get_mut(k) {
                *sigma = (s * SCHIMMER_RESERVE * (1.0 / (gm * gm) - 1.0).max(0.0).sqrt()) as f32;
            }
        }
        self.ein_gewinn = (T_BEZUG / t60).powf(0.25).clamp(0.5, 2.0) as f32;
        self.k_low = SvfKoeff::neu(fs, f64::from(self.wert(LOW_CUT)), BUTTER_Q);
        self.k_high = SvfKoeff::neu(fs, f64::from(self.wert(HIGH_CUT)), BUTTER_Q);
        let halbtoene = f64::from(self.wert(INTERVALL));
        let r = (halbtoene / 12.0).exp2();
        self.dp = (r - 1.0) / self.korn;
    }

    /// Je Frame: Rampen weiter, abgeleitete Werte, Kontrolltakt (Ducking, Säuberung, Koeffizienten).
    #[inline]
    fn steuern(&mut self) {
        self.frame = self.frame.wrapping_add(1);
        if self.bewegt {
            let mut irgendeine = false;
            let mut koeff = false;
            for (i, r) in self.rampen.iter_mut().enumerate() {
                if r.weiter() {
                    irgendeine = true;
                    koeff |= traegt_koeffizienten(i);
                }
            }
            self.abgeleitet();
            if koeff || !irgendeine {
                self.koeff_faellig = true;
            }
            self.bewegt = irgendeine;
        }
        if self.takt.is_multiple_of(TAKT_KLEIN) {
            self.duck_takt();
            self.saeubere_zustaende();
        }
        if self.takt == 0 && (self.koeff_faellig || self.gleitet) {
            self.rechne_koeffizienten();
            self.koeff_faellig = false;
        }
        self.takt = (self.takt + 1) % TAKT_GROSS;
    }

    /// Kleiner Takt: das Ziel des Duckings aus der Hüllkurve des Schlüssels.
    #[inline]
    fn duck_takt(&mut self) {
        self.duck_gewinn = self.duck_ziel;
        let ziel = if self.duck_tiefe > 0.0 {
            let pegel_db = 20.0 * self.duck_huelle.max(1.0e-9).log10();
            let anteil =
                ((pegel_db - DUCK_UNTEN_DB) / (DUCK_OBEN_DB - DUCK_UNTEN_DB)).clamp(0.0, 1.0);
            10f32.powf(-self.duck_tiefe * anteil / 20.0)
        } else {
            1.0
        };
        self.duck_ziel = ziel;
        self.duck_schritt = (ziel - self.duck_gewinn) / TAKT_KLEIN as f32;
    }

    /// Kleiner Takt: Zustände unter der Schwelle werden null (an festen Frames, unabhängig von der Blockgröße).
    #[inline]
    fn saeubere_zustaende(&mut self) {
        let s = DENORMAL_SCHWELLE;
        for f in self.low.iter_mut().chain(self.high.iter_mut()) {
            f.flush(s);
        }
        for f in self
            .schiebe_tp
            .iter_mut()
            .flatten()
            .chain(self.schimmer_hp.iter_mut())
        {
            f.flush(s);
        }
        for f in self
            .funkel_hp
            .iter_mut()
            .chain(self.funkel_tp.iter_mut())
            .chain(self.funkel_nach.iter_mut())
        {
            f.flush(s);
        }
        for f in &mut self.seite {
            f.flush(s);
        }
        for t in &mut self.tp_hoch {
            flush(t, s);
        }
        for h in &mut self.funkel_huelle {
            flush(h, s);
        }
        flush(&mut self.duck_huelle, s);
    }

    #[inline]
    fn saeubere_eingang(x: f32) -> f32 {
        if !x.is_finite() || x.abs() < DENORMAL_SCHWELLE {
            0.0
        } else {
            x.clamp(-EIN_GRENZE, EIN_GRENZE)
        }
    }

    /// Ein Frame: Send-Summe (`links`, `rechts`) und Schlüssel des Duckings (das trockene Signal) hinein, 100 % nasser
    /// Raum heraus.
    #[inline]
    #[allow(
        clippy::needless_range_loop,
        reason = "Leitung, Länge, Dämpfung und Abgriffe teilen den Kanalindex"
    )]
    pub fn schritt(
        &mut self,
        links: f32,
        rechts: f32,
        schluessel_l: f32,
        schluessel_r: f32,
    ) -> (f32, f32) {
        self.steuern();
        let (l, r) = (
            Self::saeubere_eingang(links),
            Self::saeubere_eingang(rechts),
        );
        let (kl, kr) = (
            Self::saeubere_eingang(schluessel_l),
            Self::saeubere_eingang(schluessel_r),
        );
        // Hüllkurve des Schlüssels (Spitzenfolger)
        let e = kl.abs().max(kr.abs());
        let a = if e > self.duck_huelle {
            self.duck_an
        } else {
            self.duck_ab
        };
        self.duck_huelle += a * (e - self.duck_huelle);
        self.duck_gewinn += self.duck_schritt;
        // Eingang: Freeze schließt ihn, Vorfilter, Predelay
        let g_ein = self.ein_gewinn * (1.0 - self.freeze);
        let mut ein = [l * g_ein, r * g_ein];
        for c in 0..2 {
            let hp = self.low[c].hochpass(&self.k_low, ein[c]);
            let tp = self.high[c].tiefpass(&self.k_high, hp);
            let aus = if self.predelay_ganz {
                self.vor[c].lies(self.predelay as usize)
            } else {
                self.vor[c].lies_linear(self.predelay)
            };
            self.vor[c].schreibe(tp);
            ein[c] = aus;
        }
        // Gleiten der Größe
        let w = if self.gleitet {
            self.gleit_p += self.gleit_schritt;
            if self.gleit_p >= 1.0 {
                self.gleit_p = 1.0;
                self.gleitet = false;
                self.diff_alt = self.diff_neu;
                self.fdn_alt = self.fdn_neu;
                self.koeff_faellig = true;
            }
            s_kurve(self.gleit_p)
        } else {
            1.0
        };
        // Auf acht Kanäle, Diffusion
        let mut x = [0.0f32; KANAELE];
        for (k, v) in x.iter_mut().enumerate() {
            let vz = if (k / 2) % 2 == 0 { 0.5 } else { -0.5 };
            *v = ein[k % 2] * vz;
        }
        for s in 0..STUFEN {
            let mut v = [0.0f32; KANAELE];
            for k in 0..KANAELE {
                v[k] = if self.gleitet {
                    let len = self.diff_alt[s][k] + (self.diff_neu[s][k] - self.diff_alt[s][k]) * w;
                    self.diff[s][k].lies_linear(len)
                } else {
                    self.diff[s][k].lies(self.diff_neu[s][k] as usize)
                };
                self.diff[s][k].schreibe(x[k]);
            }
            for k in 0..KANAELE {
                x[k] = v[TAUSCH[s][k]] * VORZEICHEN[s][k];
            }
            hadamard8(&mut x);
        }
        // Netz: lesen (mit Shimmer), dämpfen, mischen
        let p_alt = self.phase;
        let mut p = p_alt + self.dp;
        if p >= 1.0 {
            p -= 1.0;
        }
        self.phase = p;
        let hub = self.hub;
        let schimmer = self.sigma.iter().any(|s| *s > 0.0);
        if !schimmer && self.schimmer_laeuft {
            // Aus: Hochpass null, damit ein neuer Shimmer ohne alten Rest beginnt.
            self.schimmer_hp = [Svf::default(); SCHIMMER_KANAELE];
            self.schimmer_laeuft = false;
        }
        let mut d = [0.0f32; KANAELE];
        for k in 0..KANAELE {
            let len = self.fdn_laenge(k, w);
            let haupt = if hub == 0.0 && !self.gleitet {
                self.fdn[k].lies(self.fdn_neu[k] as usize)
            } else {
                let mut q = self.lfo[k] + self.lfo_schritt[k];
                if q >= 1.0 {
                    q -= 1.0;
                }
                self.lfo[k] = q;
                // Dreieck zur Parabel geformt: sinusähnlich ohne `sin` je Frame (wie der Clubhall).
                let u = 2.0 * q - 1.0;
                let sinus = 4.0 * u * (1.0 - u.abs());
                self.fdn[k].lies_kubisch(len + hub * sinus)
            };
            let y = if k < SCHIMMER_KANAELE && schimmer {
                let versatz_k = 0.125 * k as f64;
                let pk = p + versatz_k;
                let pk = if pk >= 1.0 { pk - 1.0 } else { pk };
                let pk_alt = p_alt + versatz_k;
                let pk_alt = if pk_alt >= 1.0 { pk_alt - 1.0 } else { pk_alt };
                versatz_an_spruengen(
                    pk_alt,
                    pk,
                    &mut self.versatz[k],
                    &mut self.zufall,
                    self.versatz_spanne,
                );
                let geschoben = schieber(
                    &self.fdn[k],
                    f64::from(len),
                    pk,
                    self.korn,
                    &self.versatz[k],
                );
                let geschoben = self.schimmer_hp[k].hochpass(&self.k_schimmer_hp, geschoben);
                self.schimmer_laeuft = true;
                haupt + self.sigma[k] * geschoben
            } else {
                haupt
            };
            let y = if y.abs() < DENORMAL_SCHWELLE { 0.0 } else { y };
            self.tp_hoch[k] += self.a_hoch * (y - self.tp_hoch[k]);
            d[k] = self.g_m[k] * self.tp_hoch[k] + self.g_h[k] * (y - self.tp_hoch[k]);
        }
        hadamard8(&mut d);
        // Abgriffe, Schreiben (Kanäle 0–3 bandbegrenzt für den Schieber)
        let mut l_aus = 0.0f32;
        let mut r_aus = 0.0f32;
        for k in 0..KANAELE {
            let len = self.fdn_laenge(k, w);
            let (za, zb) = if self.gleitet {
                (
                    self.fdn[k].lies_linear(len * ABGRIFF_A[k]),
                    self.fdn[k].lies_linear(len * ABGRIFF_B[k]),
                )
            } else {
                (
                    self.fdn[k].lies(((len * ABGRIFF_A[k]) as usize).max(1)),
                    self.fdn[k].lies(((len * ABGRIFF_B[k]) as usize).max(1)),
                )
            };
            let mut schreib = x[k] + d[k];
            if k < SCHIMMER_KANAELE {
                let t1 = self.schiebe_tp[k][0].tiefpass(&self.k_schiebe[0], schreib);
                let t2 = self.schiebe_tp[k][1].tiefpass(&self.k_schiebe[1], t1);
                // Im Freeze wird nicht geschoben: Der Tiefpass tritt zurück, die Schleife bleibt verlustfrei.
                schreib = t2 + self.freeze * (schreib - t2);
            }
            // Sicherung, keine Klangstufe: Die Energiereserve des Shimmers gilt für unkorrelierte Köpfe.
            self.fdn[k].schreibe(schreib.clamp(-EIN_GRENZE, EIN_GRENZE));
            let vz = if (k / 2) % 2 == 0 { 1.0 } else { -1.0 };
            let eigen = (FRUEH * x[k] + d[k]) * vz - za * self.w_a[k] * vz;
            let quer = zb * self.w_b[k] * vz;
            if k % 2 == 0 {
                l_aus += eigen;
                r_aus += quer;
            } else {
                r_aus += eigen;
                l_aus -= quer;
            }
        }
        let still_innen = l_aus.abs() < STILLE_SCHWELLE && r_aus.abs() < STILLE_SCHWELLE;
        // Funkeln: Hochband quadriert und pegelgeführt (Oktave darüber), Nachhochpass, dazu
        if self.funkeln > 0.0 {
            let mut o = [l_aus, r_aus];
            for c in 0..2 {
                let b = self.funkel_hp[c].hochpass(&self.k_funkel_hp, o[c]);
                let e = self.funkel_tp[c].tiefpass(&self.k_funkel_tp, b);
                // Das Quadrat eines Werts unter 1e-19 wäre subnormal.
                let e = if e.abs() < DENORMAL_SCHWELLE { 0.0 } else { e };
                // Spitzenhalter mit sofortigem Anstieg.
                let h = (self.funkel_huelle[c] * self.a_funkel).max(e.abs());
                self.funkel_huelle[c] = h;
                let q = e * e / (h + FUNKEL_BODEN);
                let h = self.funkel_nach[c].hochpass(&self.k_funkel_nach, q);
                o[c] += self.funkeln * FUNKEL_GEWINN * h;
            }
            l_aus = o[0];
            r_aus = o[1];
            self.funkel_laeuft = true;
        } else if self.funkel_laeuft {
            // Aus: Zustand null, damit ein neues Funkeln ohne alten Rest beginnt.
            self.funkel_hp = [Svf::default(); 2];
            self.funkel_tp = [Svf::default(); 2];
            self.funkel_nach = [Svf::default(); 2];
            self.funkel_huelle = [0.0; 2];
            self.funkel_laeuft = false;
        }
        // Ducking und Pegel vor der Breite: Ihre Amplitudenmodulation (der Folger rippelt mit den Differenztönen eines
        // Akkords) setzt Seitenbänder.
        let g = self.duck_gewinn * self.pegel;
        let m = 0.5 * (l_aus + r_aus) * g;
        let mut s = 0.5 * (l_aus - r_aus) * g;
        for f in &mut self.seite {
            s = f.hochpass(&self.k_seite, s);
        }
        s *= self.breite;
        // Was hinausgeht, ist null oder mindestens 1e-15: Der Return-Hochpass dahinter ist rekursiv.
        let aus_l = m + s;
        let aus_r = m - s;
        let aus_l = if aus_l.abs() < DENORMAL_SCHWELLE {
            0.0
        } else {
            aus_l
        };
        let aus_r = if aus_r.abs() < DENORMAL_SCHWELLE {
            0.0
        } else {
            aus_r
        };
        if l.abs() < STILLE_SCHWELLE && r.abs() < STILLE_SCHWELLE && still_innen {
            self.stille = self.stille.saturating_add(1);
        } else {
            self.stille = 0;
        }
        if aus_l.is_finite() && aus_r.is_finite() {
            (aus_l, aus_r)
        } else {
            // Kann bei gesäubertem Eingang nicht entstehen; dann still statt NaN in der Summe, `saeubere` leert.
            self.kaputt = true;
            (0.0, 0.0)
        }
    }

    /// Einmal je Block: Denormals räumt schon der Kontrolltakt; hier nur der Notanker gegen nicht Endliches.
    pub fn saeubere(&mut self) {
        let endlich = self.low.iter().chain(self.high.iter()).all(Svf::endlich)
            && self
                .schiebe_tp
                .iter()
                .flatten()
                .chain(self.schimmer_hp.iter())
                .all(Svf::endlich)
            && self.seite.iter().all(Svf::endlich)
            && self.tp_hoch.iter().all(|t| t.is_finite())
            && self.duck_huelle.is_finite();
        if self.kaputt || !endlich {
            self.notfall_leeren();
        }
    }

    /// Alles null ohne Allokation (nur nach einem nicht endlichen Zustand). Füllt alle Leitungen (1,3 MB bei 48 kHz)
    /// in einem Block: Dieser eine Block kann seine Frist reißen; bei gesäubertem Eingang und der Klemme vor dem
    /// Schreiben ist der Fall nicht erreichbar.
    fn notfall_leeren(&mut self) {
        for l in self.vor.iter_mut().chain(self.fdn.iter_mut()) {
            l.nullen();
        }
        for l in self.diff.iter_mut().flatten() {
            l.nullen();
        }
        self.low = [Svf::default(); 2];
        self.high = [Svf::default(); 2];
        self.schiebe_tp = [[Svf::default(); 2]; SCHIMMER_KANAELE];
        self.schimmer_hp = [Svf::default(); SCHIMMER_KANAELE];
        self.seite = [Svf::default(); 4];
        self.funkel_hp = [Svf::default(); 2];
        self.funkel_tp = [Svf::default(); 2];
        self.funkel_nach = [Svf::default(); 2];
        self.funkel_huelle = [0.0; 2];
        self.tp_hoch = [0.0; KANAELE];
        self.duck_huelle = 0.0;
        self.kaputt = false;
    }

    /// Lange genug Stille hinein und im Netz, dass alle Leitungen durchgelaufen sind.
    fn still(&self) -> bool {
        self.stille > self.stille_grenze
    }

    /// Ausgeklungen und keine Rampe läuft: Der Aufrufer darf den Raum überspringen.
    pub fn ruht(&self) -> bool {
        self.still() && !self.bewegt && !self.gleitet && self.duck_schritt == 0.0
    }
}
