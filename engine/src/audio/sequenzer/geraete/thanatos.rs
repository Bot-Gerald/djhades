//! Thanatos: die hybride Trommelmaschine.
//!
//! Sieben Klangmodelle in einer Datei.
//!
//! Der Drive belegt die ersten [`DRUCK_PLATZ`] Werte der Leitung des
//! Stimmenplatzes, der Raum des Clap liegt dahinter, das Grollen (ohne Drive) ab
//! dem Anfang.
//!
//! Keine fremden Aufnahmen.

use core::f64::consts::PI;
use std::sync::OnceLock;

use super::Innen;
use super::bausteine::huelle_aus_rest;
use super::charon_drive::{Drive, PLATZ};
use super::tonkurve::{Tonkurve, Zeichnung};

/// So viele Werte am Anfang der Leitung belegt der Drive (Verläufe und Filterzustände).
pub const DRUCK_PLATZ: usize = PLATZ;

/// So viele Reglerplätze trägt eine Zeile (gleich `GERAET_PARAM_MAX`).
pub const PARAM_MAX: usize = super::GERAET_PARAM_MAX;
/// Werte einer Spur in der Reihenfolge der Reglertafel, schon begrenzt.
pub type Werte = [f32; PARAM_MAX];
/// Ab diesem rohen Anschlag gilt der Akzent (gleich `AKZENT_AB`).
pub const AKZENT_AB: u8 = 120;
/// Die Rate, in der die Tafeln stehen.
pub const TAFEL_RATE: f64 = 32_000.0;

/// ln(1000): von 1 auf −60 dB.
const LN_TAUSEND: f64 = 6.907_755_278_982_137;
const ZWEI_HOCH_32: f32 = 4_294_967_296.0;
const PI_F32: f32 = core::f32::consts::PI;

// ---------------------------------------------------------------------------
// Kleine Bausteine
// ---------------------------------------------------------------------------

/// Abklingfaktor je Frame für `t60` Sekunden bis −60 dB.
#[inline]
fn abkling(fs: f64, t60: f64) -> f32 {
    if t60 <= 0.0 || fs <= 0.0 {
        return 0.0;
    }
    (-LN_TAUSEND / (fs * t60)).exp() as f32
}

/// `exp(−1/(Fs·τ))`: Faktor je Frame für die Zeitkonstante `tau` in Sekunden.
#[inline]
fn zeitfaktor(fs: f64, tau: f64) -> f32 {
    if tau <= 0.0 || fs <= 0.0 {
        return 0.0;
    }
    (-1.0 / (fs * tau)).exp() as f32
}

/// 2^(Halbtöne/12).
#[inline]
fn halbton(ht: f32) -> f32 {
    (ht / 12.0).exp2()
}

/// Ein Reglerwert, begrenzt; nicht Endliches wird die Vorgabe.
#[inline]
fn wert(w: &Werte, index: usize, min: f32, max: f32, vorgabe: f32) -> f32 {
    match w.get(index) {
        Some(x) if x.is_finite() => x.clamp(min, max),
        _ => vorgabe,
    }
}

#[inline]
fn entnorm(x: &mut f32) {
    if x.is_subnormal() {
        *x = 0.0;
    }
}

/// Schlagpegel und Akzentanteil aus rohem Anschlag und Akzentregler:
/// `g = (v/127)^1,4 · (0,78 + 0,22·a)`, `a` = Regler ab [`AKZENT_AB`], sonst 0
/// (dieselbe Kurve wie Kerberos). Der zweite Wert ist `a`: Thanatos ändert
/// damit zusätzlich den Klang (Attack, Schnalz, Teppich), nicht nur den Pegel.
#[inline]
pub fn anschlag_pegel(velocity: u8, akzent_regler: f32) -> (f32, f32) {
    let v = f32::from(velocity.min(127)) / 127.0;
    let a = if velocity >= AKZENT_AB && akzent_regler.is_finite() {
        akzent_regler.clamp(0.0, 1.0)
    } else {
        0.0
    };
    (v.powf(1.4) * (0.78 + 0.22 * a), a)
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Leben {
    rest: u32,
    rampe: u32,
}

impl Leben {
    fn frames(fs: f32, frames: u32) -> Self {
        let rampe = ((0.001 * fs).round() as u32).max(1);
        Self {
            rest: frames.saturating_add(rampe),
            rampe,
        }
    }

    fn sekunden(fs: f32, sekunden: f32) -> Self {
        Self::frames(
            fs,
            (f64::from(sekunden.max(0.0)) * f64::from(fs)).round() as u32,
        )
    }

    #[inline]
    fn lebt(&self) -> bool {
        self.rest > 0
    }

    #[inline]
    fn faktor(&self) -> f32 {
        if self.rest >= self.rampe {
            1.0
        } else {
            self.rest as f32 / self.rampe as f32
        }
    }

    #[inline]
    fn schritt(&mut self) {
        self.rest = self.rest.saturating_sub(1);
    }

    /// Der Stand eines Abfalls mit dem Faktor `r`, 1 beim Anschlag ([`huelle_aus_rest`]).
    fn huelle(&self, r: f32) -> f32 {
        huelle_aus_rest(self.rest.saturating_sub(self.rampe), r)
    }

    /// Eine neue Abklingzeit im Ausklang, wie `bausteine::Lebenszeit::dehne_hinter`: Die Zeit bis zur Endrampe
    /// streckt sich um `faktor`, ausser den ersten `fest` Frames (Halten, Einsaetze vor der Fahne).
    fn dehne_hinter(&mut self, fest: u32, faktor: f32) {
        if !(faktor.is_finite() && faktor > 0.0) || self.rest <= self.rampe {
            return;
        }
        let vor = self.rest - self.rampe;
        let fest = fest.min(vor);
        let frei = (f64::from(vor - fest) * f64::from(faktor)).round();
        let frei = frei.clamp(1.0, f64::from(u32::MAX / 2)) as u32;
        self.rest = fest.saturating_add(frei).saturating_add(self.rampe);
    }
}

/// Rauschen nach xorshift32, `w` in [−1, 1), Zustand nie 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Rauschen {
    s: u32,
}

impl Default for Rauschen {
    fn default() -> Self {
        Self { s: 1 }
    }
}

impl Rauschen {
    fn neu(saat: u32) -> Self {
        Self { s: saat.max(1) }
    }

    #[inline]
    fn roh(&mut self) -> u32 {
        let mut s = self.s;
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        self.s = s;
        s
    }

    #[inline]
    fn naechstes(&mut self) -> f32 {
        (2.0 * (f64::from(self.roh()) / 4_294_967_296.0) - 1.0) as f32
    }

    /// Gleichverteilt in [0, 1).
    #[inline]
    fn gleich(&mut self) -> f64 {
        f64::from(self.roh()) / 4_294_967_296.0
    }
}

/// Welcher Filter nach dem Audio-EQ-Cookbook (R. Bristow-Johnson).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Art {
    Tiefpass,
    Hochpass,
    /// Bandpass mit 0 dB in der Mitte.
    Bandpass,
    /// Glocke (Peaking EQ) mit `db` Anhebung.
    Glocke,
}

/// Normierte Koeffizienten `[b0, b1, b2, a1, a2]`.
fn rbj(art: Art, fs: f64, fc: f64, q: f64, db: f64) -> [f64; 5] {
    // Obergrenze nie unter der Untergrenze (Rate unter 21,3 Hz): sonst Panik in `clamp`.
    let fc = fc.clamp(10.0, (0.47 * fs).max(10.0));
    let q = q.clamp(0.3, 20.0);
    let w = 2.0 * PI * fc / fs;
    let (s, c) = w.sin_cos();
    let alpha = s / (2.0 * q);
    let (b0, b1, b2, a0, a1, a2) = match art {
        Art::Tiefpass => {
            let b = (1.0 - c) / 2.0;
            (b, 2.0 * b, b, 1.0 + alpha, -2.0 * c, 1.0 - alpha)
        }
        Art::Hochpass => {
            let b = (1.0 + c) / 2.0;
            (b, -2.0 * b, b, 1.0 + alpha, -2.0 * c, 1.0 - alpha)
        }
        Art::Bandpass => (alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * c, 1.0 - alpha),
        Art::Glocke => {
            let a = 10f64.powf(db / 40.0);
            (
                1.0 + alpha * a,
                -2.0 * c,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * c,
                1.0 - alpha / a,
            )
        }
    };
    [b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0]
}

/// Biquad in transponierter Form II.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn neu(art: Art, fs: f32, fc: f32, q: f32) -> Self {
        let mut f = Self::default();
        f.stelle(art, fs, fc, q);
        f
    }

    /// Neue Koeffizienten, der Zustand bleibt (für gebundene Schläge).
    fn stelle(&mut self, art: Art, fs: f32, fc: f32, q: f32) {
        let k = rbj(art, f64::from(fs), f64::from(fc), f64::from(q), 0.0);
        self.b0 = k[0] as f32;
        self.b1 = k[1] as f32;
        self.b2 = k[2] as f32;
        self.a1 = k[3] as f32;
        self.a2 = k[4] as f32;
    }

    #[inline]
    fn naechstes(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }

    fn saeubere(&mut self) {
        entnorm(&mut self.z1);
        entnorm(&mut self.z2);
    }
}

/// Ein gedämpfter Sinus als gedrehter Zeiger: `im` ist der Ausgang, Start in
/// Sinusphase (stetig ab 0).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Zeiger {
    re: f32,
    im: f32,
    c: f32,
    s: f32,
}

impl Zeiger {
    fn neu(fs: f32, hz: f32, t60: f32, hoehe: f32) -> Self {
        let mut z = Self {
            re: hoehe,
            im: 0.0,
            c: 0.0,
            s: 0.0,
        };
        z.neue_zeit(fs, hz, t60);
        z
    }

    /// Frequenz und Abklingzeit des Drehschritts; der Ausschlag bleibt.
    fn neue_zeit(&mut self, fs: f32, hz: f32, t60: f32) {
        let fsd = f64::from(fs);
        let r = f64::from(abkling(fsd, f64::from(t60)));
        let w = 2.0 * PI * f64::from(hz).min(0.45 * fsd) / fsd;
        let (s, c) = w.sin_cos();
        self.c = (r * c) as f32;
        self.s = (r * s) as f32;
    }

    #[inline]
    fn naechstes(&mut self) -> f32 {
        let aus = self.im;
        let re = self.re * self.c - self.im * self.s;
        self.im = self.re * self.s + self.im * self.c;
        self.re = re;
        aus
    }

    fn saeubere(&mut self) {
        entnorm(&mut self.re);
        entnorm(&mut self.im);
    }
}

// ---------------------------------------------------------------------------
// Druck: Charons Drive als Baustein
// ---------------------------------------------------------------------------

/// Der Ton-Tiefpass des Drive steht offen (der Drive klemmt ihn auf 0,45·Fs);
/// die Farbe der Kick ist ein eigener Tiefpass hinter dem Drive.
const DRUCK_TON_HZ: f32 = 24_000.0;

/// Die Druckstufe der Fellstimmen: Charons Drive, vierfach überabgetastet
/// (Polyphasen-FIR, 65 Taps), Kennlinie 0 weich `tanh`, 1 hart, 2 asymmetrisch,
/// Ausgleich und feste Latenz von 16 Frames. Der Zustand liegt in den ersten
/// [`DRUCK_PLATZ`] Werten der Leitung. Druck 0 rechnet nichts und gibt den Wert
/// unverändert weiter (keine Latenz); über die ersten 3 dB wächst der Weg aus der
/// Umgehung (wie in Charon).
#[derive(Debug, Clone, Copy, PartialEq)]
struct DruckWeg {
    drive: Drive,
    c_glatt: f32,
}

impl Default for DruckWeg {
    fn default() -> Self {
        Self {
            drive: Drive::neu(),
            c_glatt: 1.0,
        }
    }
}

impl DruckWeg {
    /// Regler am Anschlag. `frisch`: neue Instanz, der Drive steht sofort auf
    /// seinem Ziel; sonst gleitet er in 5 ms dorthin und eine neue Kennlinie
    /// blendet über (Charons Regeln).
    fn stelle(&mut self, fs: f32, db: f32, art: f32, frisch: bool) {
        self.c_glatt = (1.0 - (-1.0 / (0.005 * f64::from(fs.max(1.0)))).exp()) as f32;
        self.drive.setze(db, art, DRUCK_TON_HZ);
        if frisch {
            self.drive.starte();
        } else {
            self.drive.anschlag();
        }
    }

    /// Ob im Drive noch etwas nachklingt (Latenz und Filter, höchstens rund 1 ms).
    #[inline]
    fn laeuft(&self) -> bool {
        self.drive.laeuft()
    }

    /// Ein Frame. `ruht`: die Stimme selbst schweigt (nur der Nachlauf läuft).
    #[inline]
    fn schritt(&mut self, x: f32, ruht: bool, fs: f32, leitung: &mut [f32]) -> f32 {
        if !self.drive.aktiv() {
            return x;
        }
        self.drive.schritt(x, ruht, fs, self.c_glatt, leitung)
    }
}

/// Zwei einpolige Tiefpässe hintereinander (12 dB/Oktave), für „Farbe“.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Farbe {
    k: f32,
    z1: f32,
    z2: f32,
    an: bool,
}

impl Farbe {
    fn stelle(&mut self, fs: f32, hz: f32, offen_ab: f32) {
        self.an = hz < offen_ab;
        if self.an {
            self.k = (1.0 - (-2.0 * PI * f64::from(hz) / f64::from(fs)).exp()) as f32;
        }
    }

    #[inline]
    fn naechstes(&mut self, x: f32) -> f32 {
        if !self.an {
            return x;
        }
        self.z1 += self.k * (x - self.z1);
        self.z2 += self.k * (self.z1 - self.z2);
        self.z2
    }

    fn saeubere(&mut self) {
        entnorm(&mut self.z1);
        entnorm(&mut self.z2);
    }
}

// ---------------------------------------------------------------------------
// Kick
// ---------------------------------------------------------------------------

/// Reglerplätze der Kick (`vcokick`).
pub mod kick {
    pub const AKZENT: usize = 0;
    pub const TON: usize = 1;
    pub const TIEFE: usize = 2;
    pub const FAHRT_MS: usize = 3;
    pub const SCHNALZ: usize = 4;
    pub const SCHNALZ_MS: usize = 5;
    pub const KURVE: usize = 6;
    pub const HALT_MS: usize = 7;
    pub const ABKLINGEN: usize = 8;
    pub const ATTACK: usize = 9;
    pub const ATTACK_TON: usize = 10;
    pub const FORM: usize = 11;
    pub const DRUCK: usize = 12;
    pub const DRUCK_ART: usize = 13;
    pub const NOTE_FOLGT: usize = 14;
    pub const FARBE: usize = 15;
    pub const HOCHPASS: usize = 16;
    pub const ZEICHNEN: usize = 17;
    /// Zeit und Höhe der Punkte 2 bis 4, Bogen der vier Abschnitte ([`super::Tonkurve`]).
    pub const ZEIT: [usize; 3] = [18, 19, 20];
    pub const HOEHE: [usize; 3] = [21, 22, 23];
    pub const BOGEN: [usize; 4] = [24, 25, 26, 27];
}

/// Grösste Tonfahrt beider Stufen zusammen in Halbtönen (ohne Akzent).
pub const KICK_FAHRT_MAX_HT: f32 = 48.0;
/// Rest `ε` der Fahrtkurve. `s(t) = max(e^(−t/τ) − ε, 0)/(1 − ε)` erreicht nach
/// `ln(1/ε)·τ` genau null.
const FAHRT_REST: f32 = 0.02;
/// `ln(1/ε)`: Dauer einer Stufe in Zeitkonstanten.
const FAHRT_ZEITEN: f64 = 3.912_023_005_428_146;

/// Der Grundton der Kick: mit „folgt Note“ die Tonklasse der Note in der Oktave um
/// den Regler „Ton“ (`[Ton/√2, Ton·√2)`), sonst der Regler selbst. Nur am Anschlag
/// (ein `exp2`, ein `log2`).
pub fn kick_grundton(note: u8, ton_hz: f32, folgt_note: bool) -> f32 {
    if !folgt_note {
        return ton_hz;
    }
    let f = 440.0 * ((f64::from(note) - 69.0) / 12.0).exp2();
    let lage = f64::from(ton_hz.max(10.0)) * core::f64::consts::FRAC_1_SQRT_2;
    let oktaven = (f / lage).log2().floor();
    (f * (-oktaven).exp2()) as f32
}

/// Die Kick: Dreieck-VCO → Sinusformer → Hüllkurve, Attack daneben, Druck
/// (Charons Drive), Farbe, Hochpass.
///
/// Tonhöhe aus zwei Stufen, Fahrt (Tiefe `T₁`, Dauer „Fahrt“) und Schnalz (`T₂`, Dauer
/// „Schnalz“), je `s(t) = max(e^(−t/τ) − ε, 0)/(1 − ε)` mit `τ = Dauer/ln(1/ε)`: Kurve
/// 0 `f = Ton·(1 + A₁·s₁ + A₂·s₂)` (Hz-exponentiell), Kurve 1 `f = Ton·2^((T₁·s₁ +
/// T₂·s₂)/12)` (Oktav-exponentiell), dazwischen gemischt, `A₁ = 2^(T₁/12) − 1`, `A₂ =
/// 2^((T₁+T₂)/12) − 2^(T₁/12)`. Beide Formen beginnen bei `Ton·2^((T₁+T₂)/12)` und
/// stehen nach der Fahrtdauer genau auf dem Grundton.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Kick {
    phase: u32,
    grund: f32,
    a1: f32,
    a2: f32,
    t1: f32,
    t2: f32,
    e1: f32,
    e2: f32,
    q1: f32,
    q2: f32,
    kurve: f32,
    form: f32,
    fs: f32,
    fs_inv: f32,
    f_max: f32,
    e: f32,
    r: f32,
    halt: u32,
    leben: Leben,
    // Entklick: der Rest des vorigen Schlags, in 3 ms ausgeblendet.
    letzter: f32,
    rest: f32,
    rest_w: f32,
    rest_dw: f32,
    // Attack
    bp: Biquad,
    ke: f32,
    kr: f32,
    puls: f32,
    klick_g: f32,
    klick_rest: u32,
    rauschen: Rauschen,
    druck: DruckWeg,
    farbe: Farbe,
    hp: Biquad,
    fahrt_aktiv: bool,
    zeichnung: Tonkurve,
    /// Abklingen und Farbe (Hz), wie sie gerade gelten.
    t60: f32,
    farbe_hz: f32,
    /// Ziel des Farbkoeffizienten nach einer Änderung im Ausklang und der Gleitfaktor dorthin (5 ms): Ein Sprung
    /// knickte die Steigung der beiden Tiefpässe. Ohne Änderung ist das Ziel der Koeffizient selbst.
    farbe_k_ziel: f32,
    farbe_gleiten: f32,
}

/// Ab dieser Farbe ist der Tiefpass der Kick aus.
const KICK_FARBE_OFFEN: f32 = 17_500.0;

impl Kick {
    /// Ein Schlag. Auf einer klingenden Instanz beginnt der Oszillator neu, der
    /// alte Ausschlag blendet in 3 ms aus (kein Knack), Filter und Druck laufen
    /// durch. `note` zählt nur mit „folgt Note“.
    pub fn anschlag(&mut self, fs: f32, note: u8, velocity: u8, w: &Werte, saat: u32) {
        let fs = fs.max(1.0);
        let fsd = f64::from(fs);
        let (g, akz) = anschlag_pegel(velocity, wert(w, kick::AKZENT, 0.0, 1.0, 1.0));
        let lief = self.lebt();
        self.rest = if self.leben.lebt() { self.letzter } else { 0.0 };
        self.rest_w = if self.rest != 0.0 { 1.0 } else { 0.0 };
        self.rest_dw = 1.0 / (0.003 * fs).max(1.0);
        self.fs = fs;
        self.fs_inv = 1.0 / fs;
        self.f_max = 0.45 * fs;
        let folgt = wert(w, kick::NOTE_FOLGT, 0.0, 1.0, 0.0) >= 0.5;
        self.grund =
            kick_grundton(note, wert(w, kick::TON, 20.0, 200.0, 49.0), folgt).min(self.f_max);
        let t1 = wert(w, kick::TIEFE, 0.0, KICK_FAHRT_MAX_HT, 24.0);
        let t2 = wert(w, kick::SCHNALZ, 0.0, 24.0, 12.0).min(KICK_FAHRT_MAX_HT - t1) + 2.0 * akz;
        let norm = 1.0 / (1.0 - FAHRT_REST);
        self.t1 = t1 * norm;
        self.t2 = t2 * norm;
        self.a1 = (halbton(t1) - 1.0) * norm;
        self.a2 = (halbton(t1 + t2) - halbton(t1)) * norm;
        self.e1 = 1.0;
        self.e2 = 1.0;
        let fahrt_s = 0.001 * f64::from(wert(w, kick::FAHRT_MS, 5.0, 300.0, 18.0));
        let schnalz_s = 0.001 * f64::from(wert(w, kick::SCHNALZ_MS, 0.5, 40.0, 6.0));
        self.q1 = zeitfaktor(fsd, fahrt_s / FAHRT_ZEITEN);
        self.q2 = zeitfaktor(fsd, schnalz_s / FAHRT_ZEITEN);
        self.kurve = wert(w, kick::KURVE, 0.0, 1.0, 0.5);
        self.form = 1.0 + 3.0 * wert(w, kick::FORM, 0.0, 1.0, 0.15);
        self.fahrt_aktiv = t1 + t2 > 0.0;
        self.zeichnung = Tonkurve::default();
        if wert(w, kick::ZEICHNEN, 0.0, 1.0, 0.0) >= 0.5 {
            let punkte = |plaetze: [usize; 3], min, max| plaetze.map(|i| wert(w, i, min, max, 0.0));
            self.zeichnung = Tonkurve::neu(
                fsd,
                &Zeichnung {
                    start: t1 + t2,
                    dauer_s: fahrt_s.max(schnalz_s),
                    zeit: punkte(kick::ZEIT, 0.0, 1.0),
                    hoehe: punkte(kick::HOEHE, -12.0, KICK_FAHRT_MAX_HT),
                    bogen: kick::BOGEN.map(|i| wert(w, i, -1.0, 1.0, 0.0)),
                },
            );
            // Hinter der Zeichnung steht der Grundton: Die zwei Stufen sind schon ausgelaufen.
            self.e1 = 0.0;
            self.e2 = 0.0;
            self.fahrt_aktiv = false;
        }
        self.phase = 1 << 30;
        let halt_s = 0.001 * wert(w, kick::HALT_MS, 0.0, 200.0, 25.0);
        self.halt = (halt_s * fs).round() as u32;
        let t60 = wert(w, kick::ABKLINGEN, 0.03, 6.0, 0.42);
        self.e = g;
        self.r = abkling(fsd, f64::from(t60));
        self.leben = Leben::sekunden(fs, halt_s + 1.5 * t60);
        self.t60 = t60;
        // Attack: ein Impuls und ein Rauschstoß durch denselben Bandpass.
        let attack = wert(w, kick::ATTACK, 0.0, 1.0, 0.5) * (1.0 + 0.6 * akz);
        self.klick_g = 0.9 * g * attack;
        if self.klick_g > 0.0 {
            let ton = wert(w, kick::ATTACK_TON, 300.0, 12_000.0, 3500.0);
            if lief {
                self.bp.stelle(Art::Bandpass, fs, ton, 0.7);
            } else {
                self.bp = Biquad::neu(Art::Bandpass, fs, ton, 0.7);
            }
            self.ke = 1.0;
            self.kr = abkling(fsd, 0.012);
            self.puls = 3.0 * fs / 48_000.0;
            self.klick_rest = (0.020 * fs) as u32;
            self.rauschen = Rauschen::neu(saat);
        } else {
            self.klick_rest = 0;
        }
        if !lief {
            self.druck = DruckWeg::default();
            self.farbe = Farbe::default();
            self.hp = Biquad::default();
        }
        self.druck.stelle(
            fs,
            wert(w, kick::DRUCK, 0.0, 36.0, 6.0),
            wert(w, kick::DRUCK_ART, 0.0, 2.0, 0.0),
            !lief,
        );
        let farbe_hz = wert(w, kick::FARBE, 200.0, 20_000.0, 9000.0);
        self.farbe.stelle(fs, farbe_hz, KICK_FARBE_OFFEN);
        self.farbe_hz = farbe_hz;
        self.farbe_k_ziel = self.farbe.k;
        self.hp.stelle(
            Art::Hochpass,
            fs,
            wert(w, kick::HOCHPASS, 10.0, 120.0, 30.0),
            0.707,
        );
    }

    /// Die momentane Frequenz des Oszillators in Hz (für die Prüfvektoren).
    #[inline]
    pub fn frequenz(&self) -> f32 {
        if self.zeichnung.laeuft() {
            return (self.grund * self.zeichnung.faktor(self.kurve)).min(self.f_max);
        }
        let s1 = (self.e1 - FAHRT_REST).max(0.0);
        let s2 = (self.e2 - FAHRT_REST).max(0.0);
        let mut f = self.grund * (1.0 + self.a1 * s1 + self.a2 * s2);
        if self.fahrt_aktiv && self.kurve > 0.0 {
            let ht = self.t1 * s1 + self.t2 * s2;
            f += self.kurve * (self.grund * (ht * (1.0 / 12.0)).exp2() - f);
        }
        f.min(self.f_max)
    }

    /// Innenwerte.
    pub fn innen(&self) -> Innen {
        Innen {
            huelle: self.leben.huelle(self.r),
            ton_hz: self.frequenz(),
            ..Innen::NICHTS
        }
    }

    /// Ob die Kick klingt oder ihr Druck noch nachläuft.
    #[inline]
    pub fn lebt(&self) -> bool {
        self.leben.lebt() || self.druck.laeuft()
    }

    /// Live-Werte im Ausklang: Abklingen und Farbe wirken auf den klingenden Schlag, gerechnet wie beim Anschlag;
    /// das Halten bleibt, nur die Zeit danach streckt sich. Die Farbe nur, solange ihr Tiefpass an ist und an bleibt
    /// (Ein- oder Ausschalten im Ausklang wäre ein Sprung). Ton, Fahrten, Attack und Druck bleiben am Anschlag.
    pub fn setze_werte(&mut self, fs: f32, w: &Werte) {
        let fs = fs.max(1.0);
        if self.leben.lebt() {
            let t60 = wert(w, kick::ABKLINGEN, 0.03, 6.0, 0.42);
            if t60 != self.t60 && self.t60 > 0.0 {
                self.r = abkling(f64::from(fs), f64::from(t60));
                self.leben.dehne_hinter(self.halt, t60 / self.t60);
                self.t60 = t60;
            }
        }
        let hz = wert(w, kick::FARBE, 200.0, 20_000.0, 9000.0);
        if hz != self.farbe_hz && self.farbe.an && hz < KICK_FARBE_OFFEN {
            // Der neue Koeffizient wird das Ziel; `naechstes_mit` gleitet in 5 ms dorthin.
            let mut ziel = self.farbe;
            ziel.stelle(fs, hz, KICK_FARBE_OFFEN);
            self.farbe_k_ziel = ziel.k;
            self.farbe_gleiten = -(-1.0 / (f64::from(fs) * 0.005)).exp_m1() as f32;
            self.farbe_hz = hz;
        }
    }

    /// Das nächste Sample. `leitung` ist der Speicher des Stimmenplatzes (der
    /// Drive belegt ihren Anfang); ist sie zu kurz, bleibt der Druck aus.
    #[inline]
    pub fn naechstes_mit(&mut self, leitung: &mut [f32]) -> f32 {
        if !self.lebt() {
            return 0.0;
        }
        let klingt = self.leben.lebt();
        let mut x = 0.0f32;
        if klingt {
            let f = self.frequenz();
            if self.zeichnung.laeuft() {
                self.zeichnung.schritt();
            } else if self.fahrt_aktiv {
                if self.e1 > FAHRT_REST {
                    self.e1 *= self.q1;
                }
                if self.e2 > FAHRT_REST {
                    self.e2 *= self.q2;
                }
                if self.e1 <= FAHRT_REST && self.e2 <= FAHRT_REST {
                    self.fahrt_aktiv = false;
                }
            }
            let p = self.phase as f32 * (1.0 / ZWEI_HOCH_32);
            let dreieck = 1.0 - 4.0 * (p - 0.5).abs();
            let u = (dreieck * self.form).clamp(-1.0, 1.0);
            let osz = (core::f32::consts::FRAC_PI_2 * u).sin();
            self.phase = self
                .phase
                .wrapping_add((f * self.fs_inv * ZWEI_HOCH_32) as u32);
            let mut koerper = osz * self.e;
            if self.halt > 0 {
                self.halt -= 1;
            } else {
                self.e *= self.r;
            }
            if self.rest_w > 0.0 {
                koerper += self.rest * (0.5 + 0.5 * (PI_F32 * (1.0 - self.rest_w)).cos());
                self.rest_w -= self.rest_dw;
            }
            self.letzter = koerper;
            x = koerper;
            if self.klick_rest > 0 {
                let anregung = self.rauschen.naechstes() * self.ke + self.puls;
                self.puls = 0.0;
                self.ke *= self.kr;
                x += self.klick_g * self.bp.naechstes(anregung);
                self.klick_rest -= 1;
            }
            x *= self.leben.faktor();
            self.leben.schritt();
        }
        let x = self.druck.schritt(x, !klingt, self.fs, leitung);
        // Die Farbe gleitet nach einer Änderung im Ausklang; ohne Änderung ein Vergleich. Sie rastet ein, sobald ein
        // Schritt in f32 nichts mehr ändert oder sie auf 1e-4 am Ziel ist.
        if self.farbe.k != self.farbe_k_ziel {
            let neu = self.farbe.k + (self.farbe_k_ziel - self.farbe.k) * self.farbe_gleiten;
            let fertig = neu == self.farbe.k
                || (self.farbe_k_ziel - neu).abs() <= 1e-4 * self.farbe_k_ziel.abs();
            self.farbe.k = if fertig { self.farbe_k_ziel } else { neu };
        }
        let x = self.farbe.naechstes(x);
        let aus = self.hp.naechstes(x);
        if aus.is_finite() {
            aus
        } else {
            *self = Self::default();
            0.0
        }
    }

    pub fn saeubere(&mut self) {
        self.bp.saeubere();
        self.farbe.saeubere();
        self.hp.saeubere();
        entnorm(&mut self.e);
        entnorm(&mut self.ke);
    }
}

// ---------------------------------------------------------------------------
// Snare
// ---------------------------------------------------------------------------

/// Reglerplätze der Snare (`vcosnare`).
pub mod snare {
    pub const AKZENT: usize = 0;
    pub const STIMMUNG: usize = 1;
    pub const TON: usize = 2;
    pub const TEPPICH: usize = 3;
    pub const KOERPER: usize = 4;
    pub const NACHLAUF: usize = 5;
    pub const BEUGUNG: usize = 6;
    pub const DRUCK: usize = 7;
}

/// Grundfrequenzen der beiden Snare-Oszillatoren bei Stimmung 0.
const SNARE_HZ: [f32; 2] = [185.0, 335.0];

/// Die Snare: zwei Sinus-VCOs mit Beugung (rund 20 ms), Rauschen durch einen
/// Tiefpass („Ton“), danach ein Hochpass-Weg mit langem und ein direkter Weg
/// mit kurzem Abklingen, zuletzt Druck und ein Hochpass bei 110 Hz.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Snare {
    p1: u32,
    p2: u32,
    f1: f32,
    f2: f32,
    beug: f32,
    be: f32,
    bq: f32,
    fs: f32,
    fs_inv: f32,
    e1: f32,
    r1: f32,
    e2: f32,
    r2: f32,
    tp: Biquad,
    hp: Biquad,
    ea: f32,
    ra: f32,
    eb: f32,
    rb: f32,
    rauschen: Rauschen,
    druck: DruckWeg,
    aus_hp: Biquad,
    leben: Leben,
    /// Koerper und Nachlauf, wie sie gerade gelten.
    koerper: f32,
    nachlauf: f32,
}

impl Snare {
    pub fn neu(fs: f32, w: &Werte, velocity: u8, saat: u32) -> Self {
        let fs = fs.max(1.0);
        let fsd = f64::from(fs);
        let (g, akz) = anschlag_pegel(velocity, wert(w, snare::AKZENT, 0.0, 1.0, 1.0));
        let s = halbton(wert(w, snare::STIMMUNG, -24.0, 24.0, 0.0));
        let ton = wert(w, snare::TON, 0.0, 1.0, 0.5);
        let teppich = (wert(w, snare::TEPPICH, 0.0, 1.0, 0.6) * (1.0 + 0.25 * akz)).min(1.25);
        let koerper = wert(w, snare::KOERPER, 0.2, 4.0, 1.0);
        let nachlauf = wert(w, snare::NACHLAUF, 0.2, 4.0, 1.0);
        let beugung = wert(w, snare::BEUGUNG, 0.0, 36.0, 7.0);
        let t_a = 0.24 * nachlauf;
        let t_b = 0.075 * nachlauf;
        let t_1 = 0.17 * koerper;
        let t_2 = 0.095 * koerper;
        let laengste = t_a.max(t_b).max(t_1).max(t_2);
        let mut z = Self {
            p1: 0,
            p2: 0,
            f1: SNARE_HZ[0] * s,
            f2: SNARE_HZ[1] * s,
            beug: halbton(beugung) - 1.0,
            be: 1.0,
            bq: zeitfaktor(fsd, 0.007),
            fs,
            fs_inv: 1.0 / fs,
            e1: g * 0.80,
            r1: abkling(fsd, f64::from(t_1)),
            e2: g * (0.30 + 0.30 * ton),
            r2: abkling(fsd, f64::from(t_2)),
            // Ton 0 → 4 kHz, Ton 1 → 13 kHz.
            tp: Biquad::neu(Art::Tiefpass, fs, 4000.0 * 3.25f32.powf(ton), 0.6),
            hp: Biquad::neu(Art::Hochpass, fs, 1800.0, 0.7),
            ea: g * teppich * 1.45,
            ra: abkling(fsd, f64::from(t_a)),
            eb: g * teppich * 0.95,
            rb: abkling(fsd, f64::from(t_b)),
            rauschen: Rauschen::neu(saat),
            druck: DruckWeg::default(),
            aus_hp: Biquad::neu(Art::Hochpass, fs, 110.0, 0.707),
            leben: Leben::sekunden(fs, 1.5 * laengste),
            koerper,
            nachlauf,
        };
        z.druck
            .stelle(fs, wert(w, snare::DRUCK, 0.0, 30.0, 3.0), 0.0, true);
        z
    }

    /// Innenwerte: der längere von Körper und Teppich, der tiefere Ton mit seiner Beugung.
    pub fn innen(&self) -> Innen {
        Innen {
            huelle: self.leben.huelle(self.r1.max(self.ra)),
            ton_hz: self.f1 * (1.0 + self.beug * self.be),
            ..Innen::NICHTS
        }
    }

    #[inline]
    pub fn lebt(&self) -> bool {
        self.leben.lebt() || self.druck.laeuft()
    }

    /// Live-Werte im Ausklang: Koerper und Nachlauf stellen die vier Abklingzeiten des klingenden Schlags,
    /// gerechnet wie beim Anschlag; die Lebenszeit folgt der laengsten. Echtzeit-fest: vier `exp`.
    pub fn setze_werte(&mut self, w: &Werte) {
        if !self.leben.lebt() {
            return;
        }
        let koerper = wert(w, snare::KOERPER, 0.2, 4.0, 1.0);
        let nachlauf = wert(w, snare::NACHLAUF, 0.2, 4.0, 1.0);
        if koerper == self.koerper && nachlauf == self.nachlauf {
            return;
        }
        let laengste = |k: f32, n: f32| (0.24 * n).max(0.075 * n).max(0.17 * k).max(0.095 * k);
        let alt = laengste(self.koerper, self.nachlauf);
        let fsd = f64::from(self.fs);
        self.r1 = abkling(fsd, f64::from(0.17 * koerper));
        self.r2 = abkling(fsd, f64::from(0.095 * koerper));
        self.ra = abkling(fsd, f64::from(0.24 * nachlauf));
        self.rb = abkling(fsd, f64::from(0.075 * nachlauf));
        if alt > 0.0 {
            self.leben
                .dehne_hinter(0, laengste(koerper, nachlauf) / alt);
        }
        self.koerper = koerper;
        self.nachlauf = nachlauf;
    }

    /// Das nächste Sample; der Drive belegt den Anfang der `leitung`.
    #[inline]
    pub fn naechstes_mit(&mut self, leitung: &mut [f32]) -> f32 {
        if !self.leben.lebt() {
            if self.druck.laeuft() {
                let x = self.druck.schritt(0.0, true, self.fs, leitung);
                return self.aus_hp.naechstes(x);
            }
            return 0.0;
        }
        let beugung = 1.0 + self.beug * self.be;
        self.be *= self.bq;
        let k = self.fs_inv * ZWEI_HOCH_32;
        let a = (self.p1 as f32 * (2.0 * PI_F32 / ZWEI_HOCH_32)).sin() * self.e1;
        let b = (self.p2 as f32 * (2.0 * PI_F32 / ZWEI_HOCH_32)).sin() * self.e2;
        self.p1 = self.p1.wrapping_add((self.f1 * beugung * k) as u32);
        self.p2 = self.p2.wrapping_add((self.f2 * beugung * k) as u32);
        self.e1 *= self.r1;
        self.e2 *= self.r2;
        let n = self.tp.naechstes(self.rauschen.naechstes());
        let weg_a = self.hp.naechstes(n) * self.ea;
        let weg_b = n * self.eb;
        self.ea *= self.ra;
        self.eb *= self.rb;
        let x = (a + b + weg_a + weg_b) * self.leben.faktor();
        self.leben.schritt();
        let x = self.druck.schritt(x, false, self.fs, leitung);
        self.aus_hp.naechstes(x)
    }

    pub fn saeubere(&mut self) {
        self.tp.saeubere();
        self.hp.saeubere();
        self.aus_hp.saeubere();
        entnorm(&mut self.e1);
        entnorm(&mut self.e2);
        entnorm(&mut self.ea);
        entnorm(&mut self.eb);
        entnorm(&mut self.be);
    }
}

// ---------------------------------------------------------------------------
// Tom
// ---------------------------------------------------------------------------

/// Reglerplätze der Toms (`vcotom`).
pub mod tom {
    pub const AKZENT: usize = 0;
    pub const TON: usize = 1;
    pub const ABKLINGEN: usize = 2;
    pub const FAHRT: usize = 3;
    pub const ATTACK: usize = 4;
    pub const DRUCK: usize = 5;
}

/// Ein Tom: Sinus-VCO mit Tonfahrt (τ 28 ms), ein zweiter Teilton bei 1,5 · f
/// (kürzer, leiser), Rauschattacke durch einen Tiefpass bei 3 kHz, Druck.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Tom {
    p1: u32,
    p2: u32,
    f: f32,
    fahrt: f32,
    fe: f32,
    fq: f32,
    fs: f32,
    fs_inv: f32,
    e1: f32,
    r1: f32,
    e2: f32,
    r2: f32,
    tp: Biquad,
    ea: f32,
    ra: f32,
    attack_rest: u32,
    rauschen: Rauschen,
    druck: DruckWeg,
    aus_hp: Biquad,
    leben: Leben,
    /// Der Abklingregler, wie er gerade gilt.
    d: f32,
}

impl Tom {
    pub fn neu(fs: f32, w: &Werte, velocity: u8, saat: u32) -> Self {
        let fs = fs.max(1.0);
        let fsd = f64::from(fs);
        let (g, akz) = anschlag_pegel(velocity, wert(w, tom::AKZENT, 0.0, 1.0, 1.0));
        let f = wert(w, tom::TON, 40.0, 800.0, 125.0);
        let d = wert(w, tom::ABKLINGEN, 0.1, 6.0, 1.0);
        let fahrt = wert(w, tom::FAHRT, 0.0, 36.0, 7.0) + akz;
        let attack = wert(w, tom::ATTACK, 0.0, 1.0, 0.4) * (1.0 + 0.5 * akz);
        // Höhere Toms klingen kürzer.
        let t60 = 0.50 * d * (125.0 / f).powf(0.25);
        let mut z = Self {
            p1: 0,
            p2: 0,
            f,
            fahrt: halbton(fahrt) - 1.0,
            fe: 1.0,
            fq: zeitfaktor(fsd, 0.028),
            fs,
            fs_inv: 1.0 / fs,
            e1: g * 0.9,
            r1: abkling(fsd, f64::from(t60)),
            e2: g * 0.22,
            r2: abkling(fsd, f64::from(0.35 * t60)),
            tp: Biquad::neu(Art::Tiefpass, fs, 3000.0, 0.7),
            ea: g * 0.55 * attack,
            ra: abkling(fsd, 0.018),
            attack_rest: if attack > 0.0 { (0.030 * fs) as u32 } else { 0 },
            rauschen: Rauschen::neu(saat),
            druck: DruckWeg::default(),
            aus_hp: Biquad::neu(Art::Hochpass, fs, (0.5 * f).max(30.0), 0.707),
            leben: Leben::sekunden(fs, 1.5 * t60),
            d,
        };
        z.druck
            .stelle(fs, wert(w, tom::DRUCK, 0.0, 30.0, 0.0), 0.0, true);
        z
    }

    /// Innenwerte.
    pub fn innen(&self) -> Innen {
        Innen {
            huelle: self.leben.huelle(self.r1),
            ton_hz: self.f * (1.0 + self.fahrt * self.fe),
            ..Innen::NICHTS
        }
    }

    #[inline]
    pub fn lebt(&self) -> bool {
        self.leben.lebt() || self.druck.laeuft()
    }

    /// Live-Werte im Ausklang: Das Abklingen wirkt auf beide Teiltöne des klingenden Schlags, mit dem Ton des
    /// Anschlags gerechnet wie dort. Echtzeit-fest.
    pub fn setze_werte(&mut self, w: &Werte) {
        if !self.leben.lebt() {
            return;
        }
        let d = wert(w, tom::ABKLINGEN, 0.1, 6.0, 1.0);
        if d == self.d || self.d.is_nan() || self.d <= 0.0 {
            return;
        }
        let fsd = f64::from(self.fs);
        let t60 = 0.50 * d * (125.0 / self.f).powf(0.25);
        self.r1 = abkling(fsd, f64::from(t60));
        self.r2 = abkling(fsd, f64::from(0.35 * t60));
        self.leben.dehne_hinter(0, d / self.d);
        self.d = d;
    }

    /// Das nächste Sample; der Drive belegt den Anfang der `leitung`.
    #[inline]
    pub fn naechstes_mit(&mut self, leitung: &mut [f32]) -> f32 {
        if !self.leben.lebt() {
            if self.druck.laeuft() {
                let x = self.druck.schritt(0.0, true, self.fs, leitung);
                return self.aus_hp.naechstes(x);
            }
            return 0.0;
        }
        let fahrt = 1.0 + self.fahrt * self.fe;
        self.fe *= self.fq;
        let k = self.fs_inv * ZWEI_HOCH_32;
        let a = (self.p1 as f32 * (2.0 * PI_F32 / ZWEI_HOCH_32)).sin() * self.e1;
        let b = (self.p2 as f32 * (2.0 * PI_F32 / ZWEI_HOCH_32)).sin() * self.e2;
        self.p1 = self.p1.wrapping_add((self.f * fahrt * k) as u32);
        self.p2 = self.p2.wrapping_add((1.5 * self.f * fahrt * k) as u32);
        self.e1 *= self.r1;
        self.e2 *= self.r2;
        let mut x = a + b;
        if self.attack_rest > 0 {
            x += self.tp.naechstes(self.rauschen.naechstes()) * self.ea;
            self.ea *= self.ra;
            self.attack_rest -= 1;
        }
        let x = x * self.leben.faktor();
        self.leben.schritt();
        let x = self.druck.schritt(x, false, self.fs, leitung);
        self.aus_hp.naechstes(x)
    }

    pub fn saeubere(&mut self) {
        self.tp.saeubere();
        self.aus_hp.saeubere();
        entnorm(&mut self.e1);
        entnorm(&mut self.e2);
        entnorm(&mut self.ea);
        entnorm(&mut self.fe);
    }
}

// ---------------------------------------------------------------------------
// Rim
// ---------------------------------------------------------------------------

/// Reglerplätze des Rim (`threerim`).
pub mod rim {
    pub const AKZENT: usize = 0;
    pub const STIMMUNG: usize = 1;
    pub const ABKLINGEN: usize = 2;
    pub const DRUCK: usize = 3;
}

/// Ausgangspegel hinter dem Drive (+7 dB): Der Ausgleich des Drive hält den
/// Effektivwert eines Sinus mit Spitze 0,5. So reichen die Presetpegel nach
/// Lautheit bis 0 dB. Linear, nach jeder Kennlinie.
const RIM_AUSGANG: f32 = 2.238_721;
/// Ausgangspegel des Clap hinter dem Drive (+4 dB), aus demselben Grund; der Raum
/// bekommt den lauteren trockenen Clap.
const CLAP_AUSGANG: f32 = 1.584_893;
/// Ausgangspegel des Blechs (+3 dB): Die Tafeln stehen auf −1 dBFS Spitze, der
/// Hochpass und die kurze Hülle der geschlossenen Hat nehmen den Rest.
const BLECH_AUSGANG: f32 = 1.412_538;

const RIM_TEILE: [(f32, f32, f32); 3] = [
    (220.0, 0.55, 0.060),
    (500.0, 1.0, 0.045),
    (1000.0, 0.75, 0.030),
];

/// Der Rim: drei gedämpfte Sinusschwinger, übersteuert, Hochpass bei 300 Hz, kurze
/// VCA-Hülle.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rim {
    teile: [Zeiger; 3],
    fs: f32,
    e: f32,
    r: f32,
    druck: DruckWeg,
    hp: Biquad,
    leben: Leben,
    /// Abklingregler und Stimmfaktor des Anschlags.
    d: f32,
    stimm: f32,
}

impl Rim {
    pub fn neu(fs: f32, w: &Werte, velocity: u8) -> Self {
        let fs = fs.max(1.0);
        let (g, akz) = anschlag_pegel(velocity, wert(w, rim::AKZENT, 0.0, 1.0, 1.0));
        let s = halbton(wert(w, rim::STIMMUNG, -24.0, 24.0, 0.0));
        let d = wert(w, rim::ABKLINGEN, 0.2, 4.0, 1.0);
        let mut teile = [Zeiger::default(); 3];
        for (ziel, (hz, pegel, t60)) in teile.iter_mut().zip(RIM_TEILE) {
            *ziel = Zeiger::neu(fs, hz * s, t60 * d, pegel);
        }
        let t60 = 0.075 * d;
        let mut z = Self {
            teile,
            fs,
            e: g,
            r: abkling(f64::from(fs), f64::from(t60)),
            druck: DruckWeg::default(),
            hp: Biquad::neu(Art::Hochpass, fs, 300.0 * s.min(2.0), 0.707),
            leben: Leben::sekunden(fs, 1.5 * t60),
            d,
            stimm: s,
        };
        z.druck.stelle(
            fs,
            wert(w, rim::DRUCK, 0.0, 30.0, 10.0) + 3.0 * akz,
            0.0,
            true,
        );
        z
    }

    /// Innenwerte; der Ton ist der tiefste der drei Schwinger.
    pub fn innen(&self) -> Innen {
        Innen {
            huelle: self.leben.huelle(self.r),
            ton_hz: RIM_TEILE[0].0 * self.stimm,
            ..Innen::NICHTS
        }
    }

    #[inline]
    pub fn lebt(&self) -> bool {
        self.leben.lebt()
    }

    /// Live-Werte im Ausklang: Das Abklingen wirkt auf die drei Schwinger und die Hülle des klingenden Schlags; die
    /// Stimmung bleibt die des Anschlags. Echtzeit-fest.
    pub fn setze_werte(&mut self, w: &Werte) {
        if !self.leben.lebt() {
            return;
        }
        let d = wert(w, rim::ABKLINGEN, 0.2, 4.0, 1.0);
        if d == self.d || self.d.is_nan() || self.d <= 0.0 {
            return;
        }
        for (z, (hz, _, t60)) in self.teile.iter_mut().zip(RIM_TEILE) {
            z.neue_zeit(self.fs, hz * self.stimm, t60 * d);
        }
        let t60 = 0.075 * d;
        self.r = abkling(f64::from(self.fs), f64::from(t60));
        self.leben.dehne_hinter(0, d / self.d);
        self.d = d;
    }

    /// Das nächste Sample; der Drive belegt den Anfang der `leitung`.
    #[inline]
    pub fn naechstes_mit(&mut self, leitung: &mut [f32]) -> f32 {
        if !self.leben.lebt() {
            return 0.0;
        }
        let mut x = 0.0f32;
        for t in &mut self.teile {
            x += t.naechstes();
        }
        // Die Schwinger werden vor der VCA übersteuert: Der Klang bleibt über
        // das Abklingen der Hülle gleich hart.
        let x = self.druck.schritt(0.6 * x, false, self.fs, leitung);
        let aus = self.hp.naechstes(x) * self.e * self.leben.faktor() * RIM_AUSGANG;
        self.e *= self.r;
        self.leben.schritt();
        aus
    }

    pub fn saeubere(&mut self) {
        for t in &mut self.teile {
            t.saeubere();
        }
        self.hp.saeubere();
        entnorm(&mut self.e);
    }
}

// ---------------------------------------------------------------------------
// Raum: Mono-Hall auf einem geliehenen Speicher (der Leitung des Stimmenplatzes)
// ---------------------------------------------------------------------------

/// So viele Werte am Anfang der Leitung trägt der Kopf des Raums (Längen,
/// Zeiger, Koeffizienten, Dämpferzustände).
pub const RAUM_KOPF: usize = 64;
const KAEMME: usize = 6;
const ALLPAESSE: usize = 4;
/// Kammlängen bei 44,1 kHz (die ersten sechs von Freeverb, Jezar/public domain;
/// dort acht) und die Allpasslängen; mit der Rechenrate skaliert.
const KAMM_44K1: [f64; KAEMME] = [1116.0, 1188.0, 1277.0, 1356.0, 1422.0, 1491.0];
const ALLPASS_44K1: [f64; ALLPAESSE] = [556.0, 441.0, 341.0, 225.0];

const RK_OK: usize = 0;
const RK_VOR_LEN: usize = 1;
const RK_VOR_IDX: usize = 2;
const RK_VOR_OFF: usize = 3;
const RK_KAMM_LEN: usize = 4;
const RK_KAMM_IDX: usize = 10;
const RK_KAMM_OFF: usize = 16;
const RK_KAMM_G: usize = 22;
const RK_KAMM_Z: usize = 28;
const RK_AP_LEN: usize = 34;
const RK_AP_IDX: usize = 38;
const RK_AP_OFF: usize = 42;
const RK_DAMP: usize = 46;
const RK_HP_K: usize = 47;
const RK_HP_Z: usize = 48;
const RK_MARKE: f32 = 909.0;

#[derive(Debug, Clone, Copy, PartialEq)]
struct RaumWerte {
    t60: f32,
    daempf_hz: f32,
    vorlauf_s: f32,
    tief_hz: f32,
}

fn raum_laengen(rate: f64, vorlauf_s: f64) -> (usize, [usize; KAEMME], [usize; ALLPAESSE]) {
    let skala = rate / 44_100.0;
    let vor = ((vorlauf_s * rate).round() as usize).max(1);
    let mut k = [0usize; KAEMME];
    for (ziel, l) in k.iter_mut().zip(KAMM_44K1) {
        *ziel = ((l * skala).round() as usize).max(4);
    }
    let mut a = [0usize; ALLPAESSE];
    for (ziel, l) in a.iter_mut().zip(ALLPASS_44K1) {
        *ziel = ((l * skala).round() as usize).max(2);
    }
    (vor, k, a)
}

/// Wie viele Werte der Leitung ein Raum bei der Rechenrate `rate` belegt.
pub fn raum_bedarf(rate: f64, vorlauf_s: f64) -> usize {
    let (vor, k, a) = raum_laengen(rate, vorlauf_s);
    RAUM_KOPF + vor + k.iter().sum::<usize>() + a.iter().sum::<usize>()
}

/// Wie viele Werte am Anfang der Leitung eines Stimmenplatzes Clap und Grollen bei der Rate `fs` höchstens belegen:
/// der Clap hinter dem Drive mit dem längsten Vorlauf ([`CLAP_VORLAUF_MAX_MS`]) bei seiner Rechenrate, das Grollen mit
/// dem längsten Versatz ([`GROLLEN_VERSATZ_MAX_S`]). So viel beschreibt der Pool vorab: Sonst berührte der erste Clap
/// mit Raum bzw. das erste Grollen auf einem Platz bis zu zwölf frische Seiten im Callback. 44,1 kHz: 13 197 Werte, 48
/// und 96 kHz: 14 342; höchstens 14 927 (Rechenrate 50 kHz).
pub fn leitung_bedarf(fs: f32) -> usize {
    let fs = fs.max(1.0);
    let rate = |hoechstens: f32| f64::from(fs) / f64::from(raum_teiler(fs, hoechstens).max(1));
    let clap =
        DRUCK_PLATZ + raum_bedarf(rate(CLAP_RAUM_RATE), f64::from(0.001 * CLAP_VORLAUF_MAX_MS));
    let grollen = raum_bedarf(rate(GROLLEN_RATE), f64::from(GROLLEN_VERSATZ_MAX_S));
    clap.max(grollen)
}

/// Richtet den Raum in `l` ein. `leeren` nullt Kopf und Puffer (frische Instanz:
/// die Leitung kann Reste einer anderen Stimme tragen); sonst bleiben Puffer und
/// Zeiger, nur die Koeffizienten wechseln. Ändert sich der Vorlauf, wird ebenfalls
/// geleert (die Aufteilung verschiebt sich).
fn raum_einrichten(l: &mut [f32], rate: f64, w: &RaumWerte, leeren: bool) -> bool {
    let (vor, kaemme, allpaesse) = raum_laengen(rate, f64::from(w.vorlauf_s));
    let bedarf = RAUM_KOPF + vor + kaemme.iter().sum::<usize>() + allpaesse.iter().sum::<usize>();
    let Some(teil) = l.get_mut(..bedarf) else {
        return false;
    };
    let frisch = leeren
        || teil.first().copied() != Some(RK_MARKE)
        || teil.get(RK_VOR_LEN).copied() != Some(vor as f32);
    if frisch {
        teil.fill(0.0);
    }
    let Some((kopf, _)) = teil.split_first_chunk_mut::<RAUM_KOPF>() else {
        return false;
    };
    kopf[RK_OK] = RK_MARKE;
    kopf[RK_VOR_LEN] = vor as f32;
    kopf[RK_VOR_OFF] = 0.0;
    let mut off = vor;
    for k in 0..KAEMME {
        kopf[RK_KAMM_LEN + k] = kaemme[k] as f32;
        kopf[RK_KAMM_OFF + k] = off as f32;
        off += kaemme[k];
        let g = 10f64.powf(-3.0 * kaemme[k] as f64 / (rate * f64::from(w.t60.max(0.05))));
        kopf[RK_KAMM_G + k] = g.min(0.999) as f32;
    }
    for a in 0..ALLPAESSE {
        kopf[RK_AP_LEN + a] = allpaesse[a] as f32;
        kopf[RK_AP_OFF + a] = off as f32;
        off += allpaesse[a];
    }
    let daempf = f64::from(w.daempf_hz).clamp(50.0, 0.45 * rate);
    kopf[RK_DAMP] = (-2.0 * PI * daempf / rate).exp() as f32;
    kopf[RK_HP_K] = if w.tief_hz > 0.0 {
        (1.0 - (-2.0 * PI * f64::from(w.tief_hz) / rate).exp()) as f32
    } else {
        0.0
    };
    true
}

/// Ein Wert der Rechenrate durch den Raum: Hochpass, Vorlauf, sechs Kämme mit
/// Tiefpass in der Schleife (nebeneinander), vier Allpässe (hintereinander,
/// g = 0,5). Echtzeit-fest: jeder Zugriff geprüft, keine Panik; ist die
/// Leitung nicht eingerichtet, kommt 0.
#[inline]
fn raum_schritt(l: &mut [f32], x: f32) -> f32 {
    let Some((kopf, daten)) = l.split_first_chunk_mut::<RAUM_KOPF>() else {
        return 0.0;
    };
    if kopf[RK_OK] != RK_MARKE {
        return 0.0;
    }
    let mut v = x;
    let hk = kopf[RK_HP_K];
    if hk > 0.0 {
        let mut z = kopf[RK_HP_Z] + hk * (x - kopf[RK_HP_Z]);
        entnorm(&mut z);
        kopf[RK_HP_Z] = z;
        v = x - z;
    }
    {
        let len = kopf[RK_VOR_LEN] as usize;
        let off = kopf[RK_VOR_OFF] as usize;
        let idx = kopf[RK_VOR_IDX] as usize;
        let Some(platz) = daten.get_mut(off..off + len).and_then(|b| b.get_mut(idx)) else {
            return 0.0;
        };
        core::mem::swap(platz, &mut v);
        kopf[RK_VOR_IDX] = if idx + 1 >= len {
            0.0
        } else {
            (idx + 1) as f32
        };
    }
    let daempf = kopf[RK_DAMP];
    let mut summe = 0.0f32;
    for k in 0..KAEMME {
        let len = kopf[RK_KAMM_LEN + k] as usize;
        let off = kopf[RK_KAMM_OFF + k] as usize;
        let idx = kopf[RK_KAMM_IDX + k] as usize;
        let Some(platz) = daten.get_mut(off..off + len).and_then(|b| b.get_mut(idx)) else {
            return 0.0;
        };
        let y = *platz;
        let mut z = y + daempf * (kopf[RK_KAMM_Z + k] - y);
        entnorm(&mut z);
        kopf[RK_KAMM_Z + k] = z;
        *platz = v + z * kopf[RK_KAMM_G + k];
        summe += y;
        kopf[RK_KAMM_IDX + k] = if idx + 1 >= len {
            0.0
        } else {
            (idx + 1) as f32
        };
    }
    let mut y = summe * (1.0 / KAEMME as f32);
    for a in 0..ALLPAESSE {
        let len = kopf[RK_AP_LEN + a] as usize;
        let off = kopf[RK_AP_OFF + a] as usize;
        let idx = kopf[RK_AP_IDX + a] as usize;
        let Some(platz) = daten.get_mut(off..off + len).and_then(|b| b.get_mut(idx)) else {
            return 0.0;
        };
        let b = *platz;
        let mut aus = b - 0.5 * y;
        entnorm(&mut aus);
        *platz = y + 0.5 * aus;
        y = aus;
        kopf[RK_AP_IDX + a] = if idx + 1 >= len {
            0.0
        } else {
            (idx + 1) as f32
        };
    }
    y
}

/// Der Teiler der Rechenrate eines Raums: so, dass `fs / teiler` höchstens
/// `hoechstens` Hz beträgt (1, 2, 4, 8, 16).
fn raum_teiler(fs: f32, hoechstens: f32) -> u8 {
    let mut t = 1u8;
    while t < 16 && fs / f32::from(t) > hoechstens {
        t *= 2;
    }
    t
}

// ---------------------------------------------------------------------------
// Clap
// ---------------------------------------------------------------------------

/// Reglerplätze des Clap (`roomclap`).
pub mod clap {
    pub const AKZENT: usize = 0;
    pub const BREITE: usize = 1;
    pub const FAHNE: usize = 2;
    pub const STIMMUNG: usize = 3;
    pub const TON: usize = 4;
    pub const BISS: usize = 5;
    pub const DRUCK: usize = 6;
    pub const RAUM: usize = 7;
    pub const RAUM_T60: usize = 8;
    pub const RAUM_VORLAUF_MS: usize = 9;
    pub const RAUM_DAEMPFUNG: usize = 10;
    pub const RAUM_HOCHPASS: usize = 11;
}

/// Abstand der Einsätze bei Breite 1.
const CLAP_ABSTAND_S: f32 = 0.0105;
/// Abklingen eines Sägezahn-Stoßes und des Hauptstoßes.
const CLAP_STOSS_T60: f32 = 0.022;
const CLAP_HAUPT_T60: f32 = 0.085;
/// Anteil der Fahne.
const CLAP_FAHNE: f32 = 0.32;
/// Der Raum rechnet höchstens mit dieser Rate (darüber halbiert).
const CLAP_RAUM_RATE: f32 = 50_000.0;
/// Der längste Vorlauf des Clap-Raums in ms (Reglergrenze; bestimmt mit [`leitung_bedarf`] die Vorab-Länge).
const CLAP_VORLAUF_MAX_MS: f32 = 80.0;

/// Der Clap: Rauschen durch einen Bandpass und einen Biss-Hochpass, darauf
/// eine Dreifach-Sägezahn-Hülle (drei Stöße im Abstand von 10,5 ms · Breite,
/// jeder beginnt neu), ein Hauptstoß und die Fahne; Druck; auf Wunsch ein
/// Raum in der Leitung des Stimmenplatzes. Bindet: Ein neuer Schlag
/// beginnt die Stöße neu, der Raum klingt weiter.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Clap {
    bp: Biquad,
    biss: Biquad,
    biss_g: f32,
    rauschen: Rauschen,
    stoss: f32,
    r_stoss: f32,
    haupt: f32,
    r_haupt: f32,
    fahne: f32,
    r_fahne: f32,
    einsatz: [u32; 4],
    alter: u32,
    g: f32,
    druck: DruckWeg,
    hp: Biquad,
    leben: Leben,
    // Raum
    raum_menge: f32,
    raum_rest: u32,
    raum_t60: f32,
    raum_daempf: f32,
    raum_vor: f32,
    raum_tief: f32,
    raum_akk: f32,
    raum_alt: f32,
    raum_neu: f32,
    fs: f32,
    raum_teiler: u8,
    raum_takt: u8,
    raum_frisch: bool,
    raum_stellen: bool,
    /// Die Abklingzeit der Fahne, wie sie gerade gilt.
    fahne_t60: f32,
}

impl Clap {
    pub fn anschlag(&mut self, fs: f32, w: &Werte, velocity: u8, saat: u32) {
        let fs = fs.max(1.0);
        let fsd = f64::from(fs);
        let (g, akz) = anschlag_pegel(velocity, wert(w, clap::AKZENT, 0.0, 1.0, 1.0));
        let lief = self.lebt();
        let breite = wert(w, clap::BREITE, 0.3, 3.0, 1.0);
        let fahne_t60 = wert(w, clap::FAHNE, 0.03, 2.0, 0.25);
        let s = halbton(wert(w, clap::STIMMUNG, -24.0, 24.0, 0.0));
        let ton = wert(w, clap::TON, 300.0, 5000.0, 1150.0) * s;
        let biss = wert(w, clap::BISS, 0.0, 1.0, 0.35);
        if lief {
            self.bp.stelle(Art::Bandpass, fs, ton, 1.6);
            self.biss.stelle(Art::Hochpass, fs, 2.45 * ton, 0.7);
        } else {
            self.bp = Biquad::neu(Art::Bandpass, fs, ton, 1.6);
            self.biss = Biquad::neu(Art::Hochpass, fs, 2.45 * ton, 0.7);
            self.hp = Biquad::neu(Art::Hochpass, fs, 280.0, 0.707);
            self.druck = DruckWeg::default();
            self.raum_frisch = true;
            self.raum_akk = 0.0;
            self.raum_alt = 0.0;
            self.raum_neu = 0.0;
            self.raum_takt = 0;
        }
        self.biss_g = 0.5 * biss;
        self.rauschen = Rauschen::neu(saat);
        // Jeder Schlag streut seine Abstände um ±0,6 ms (aus der Saat): Zwei
        // Claps hintereinander sind nicht dieselbe Aufnahme.
        let mut streu = Rauschen::neu(saat ^ 0x9E37_79B9);
        let mut zeit = 0.0f64;
        self.einsatz[0] = 0;
        for ziel in self.einsatz.iter_mut().skip(1) {
            zeit += f64::from(CLAP_ABSTAND_S * breite / s.clamp(0.5, 2.0))
                + 0.0006 * f64::from(streu.naechstes());
            *ziel = (zeit.max(0.001) * fsd).round() as u32;
        }
        self.alter = 0;
        self.stoss = 0.0;
        self.haupt = 0.0;
        self.fahne = 0.0;
        self.r_stoss = abkling(fsd, f64::from(CLAP_STOSS_T60));
        self.r_haupt = abkling(fsd, f64::from(CLAP_HAUPT_T60 * (1.0 + 0.3 * akz)));
        self.r_fahne = abkling(fsd, f64::from(fahne_t60));
        self.fahne_t60 = fahne_t60;
        self.g = g;
        self.druck
            .stelle(fs, wert(w, clap::DRUCK, 0.0, 30.0, 3.0), 0.0, !lief);
        let letzter = f64::from(self.einsatz[3]) / fsd;
        let laengste = f64::from(CLAP_HAUPT_T60.max(fahne_t60));
        self.leben = Leben::sekunden(fs, (letzter + 1.5 * laengste) as f32);
        // Raum
        self.fs = fs;
        self.raum_menge = wert(w, clap::RAUM, 0.0, 1.0, 0.0);
        if self.raum_menge > 0.0 {
            self.raum_t60 = wert(w, clap::RAUM_T60, 0.1, 6.0, 1.2);
            self.raum_vor = 0.001 * wert(w, clap::RAUM_VORLAUF_MS, 0.0, CLAP_VORLAUF_MAX_MS, 18.0);
            self.raum_daempf = wert(w, clap::RAUM_DAEMPFUNG, 500.0, 16_000.0, 6000.0);
            self.raum_tief = wert(w, clap::RAUM_HOCHPASS, 0.0, 2000.0, 450.0);
            self.raum_teiler = raum_teiler(fs, CLAP_RAUM_RATE);
            self.raum_stellen = true;
            self.raum_rest = ((letzter + f64::from(self.raum_vor) + 1.5 * f64::from(self.raum_t60))
                * fsd) as u32;
        } else if !lief {
            self.raum_rest = 0;
        }
    }

    /// Innenwerte: die Summe aus Stössen, Hauptschlag und Fahne.
    pub fn innen(&self) -> Innen {
        Innen {
            huelle: self.stoss + self.haupt + self.fahne,
            ..Innen::NICHTS
        }
    }

    #[inline]
    pub fn lebt(&self) -> bool {
        self.leben.lebt() || self.raum_rest > 0
    }

    /// Live-Werte im Ausklang: Die Fahne klingt ab jetzt mit der neuen Zeit ab. Breite, Ton, Biss und Raum
    /// bleiben am Anschlag. Echtzeit-fest.
    pub fn setze_werte(&mut self, w: &Werte) {
        if !self.leben.lebt() {
            return;
        }
        let neu = wert(w, clap::FAHNE, 0.03, 2.0, 0.25);
        if neu == self.fahne_t60 || self.fahne_t60.is_nan() || self.fahne_t60 <= 0.0 {
            return;
        }
        self.r_fahne = abkling(f64::from(self.fs.max(1.0)), f64::from(neu));
        let faktor = CLAP_HAUPT_T60.max(neu) / CLAP_HAUPT_T60.max(self.fahne_t60);
        self.leben
            .dehne_hinter(self.einsatz[3].saturating_sub(self.alter), faktor);
        self.fahne_t60 = neu;
    }

    /// Das nächste Sample. `leitung` ist der vorab angelegte Speicher des
    /// Stimmenplatzes; ist sie zu kurz, bleibt der Raum aus.
    #[inline]
    pub fn naechstes_mit(&mut self, leitung: &mut [f32]) -> f32 {
        let (vorn, leitung) = leitung.split_at_mut(DRUCK_PLATZ.min(leitung.len()));
        let mut trocken = 0.0f32;
        if self.leben.lebt() {
            for (k, e) in self.einsatz.iter().enumerate() {
                if *e == self.alter {
                    if k < 3 {
                        // Sägezahn: Jeder Stoß beginnt bei 1, der vorige endet.
                        self.stoss = 1.0 - 0.12 * k as f32;
                    } else {
                        self.stoss = 0.0;
                        self.haupt = 1.0;
                        self.fahne = CLAP_FAHNE;
                    }
                }
            }
            let huelle = self.stoss + self.haupt + self.fahne;
            let n = self.rauschen.naechstes();
            let klang = self.bp.naechstes(n) + self.biss_g * self.biss.naechstes(n);
            let x = self
                .druck
                .schritt(1.9 * self.g * klang * huelle, false, self.fs, vorn);
            trocken = self.hp.naechstes(x) * self.leben.faktor() * CLAP_AUSGANG;
            self.stoss *= self.r_stoss;
            self.haupt *= self.r_haupt;
            self.fahne *= self.r_fahne;
            self.alter = self.alter.saturating_add(1);
            self.leben.schritt();
        }
        if self.raum_rest == 0 {
            return trocken;
        }
        if self.raum_stellen || self.raum_frisch {
            let rate = f64::from(self.fs) / f64::from(self.raum_teiler.max(1));
            let werte = RaumWerte {
                t60: self.raum_t60,
                daempf_hz: self.raum_daempf,
                vorlauf_s: self.raum_vor,
                tief_hz: self.raum_tief,
            };
            if !raum_einrichten(leitung, rate, &werte, self.raum_frisch) {
                self.raum_rest = 0;
                self.raum_menge = 0.0;
                return trocken;
            }
            self.raum_frisch = false;
            self.raum_stellen = false;
        }
        let teiler = self.raum_teiler.max(1);
        self.raum_akk += trocken;
        self.raum_takt += 1;
        if self.raum_takt >= teiler {
            self.raum_takt = 0;
            self.raum_alt = self.raum_neu;
            self.raum_neu = raum_schritt(leitung, self.raum_akk / f32::from(teiler));
            self.raum_akk = 0.0;
        }
        let lage = f32::from(self.raum_takt) / f32::from(teiler);
        let nass = self.raum_alt + (self.raum_neu - self.raum_alt) * lage;
        // Die letzten 5 ms des Raums blenden aus (bei −90 dB der Fahne).
        let ende = (0.005 * self.fs) as u32;
        let blende = if self.raum_rest < ende {
            self.raum_rest as f32 / ende.max(1) as f32
        } else {
            1.0
        };
        self.raum_rest -= 1;
        trocken + 2.4 * self.raum_menge * nass * blende
    }

    pub fn saeubere(&mut self) {
        self.bp.saeubere();
        self.biss.saeubere();
        self.hp.saeubere();
        entnorm(&mut self.stoss);
        entnorm(&mut self.haupt);
        entnorm(&mut self.fahne);
        entnorm(&mut self.raum_akk);
        entnorm(&mut self.raum_alt);
        entnorm(&mut self.raum_neu);
    }
}

// ---------------------------------------------------------------------------
// Grollen (Rumble): die Hallfahne der Kick als eigene Rolle
// ---------------------------------------------------------------------------

/// Reglerplätze des Grollens (`rumble`).
pub mod grollen {
    pub const AKZENT: usize = 0;
    pub const TON: usize = 1;
    pub const LAENGE: usize = 2;
    pub const TIEFPASS: usize = 3;
    pub const DRUCK: usize = 4;
    pub const PUMPEN: usize = 5;
    pub const RUECKKEHR: usize = 6;
    pub const VERSATZ: usize = 7;
}

/// Der Hall des Grollens rechnet höchstens mit dieser Rate (bei 48 kHz also Fs/4).
const GROLLEN_RATE: f32 = 12_500.0;
/// Der längste Versatz des Grollens in s (Reglergrenze; bestimmt mit [`leitung_bedarf`] die Vorab-Länge).
const GROLLEN_VERSATZ_MAX_S: f32 = 0.25;

/// Das Grollen: ein Sinusstoß auf dem Grundton der Kick (ohne Attack) → Hall,
/// ganz nass, bei einem Viertel der Abtastrate in der Leitung → Tiefpass →
/// weiche Sättigung → Pumpen ab dem eigenen Anschlag
/// `p(t) = 1 − Tiefe·exp(−3t/Rückkehr)` → Hochpass 25 Hz. Bindet immer: Ein
/// neuer Schlag regt den laufenden Hall an und drückt ihn weg, statt ihn
/// abzuschneiden. Ohne Detektor und ohne Latenz: Der Anschlag ist bekannt.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Grollen {
    phase: u32,
    grund: f32,
    a1: f32,
    e1: f32,
    q1: f32,
    fs_inv: f32,
    ae: f32,
    ar: f32,
    anregung_rest: u32,
    aa_k: f32,
    aa1: f32,
    aa2: f32,
    akk: f32,
    alt: f32,
    neu: f32,
    tp: Biquad,
    d: f32,
    norm: f32,
    duck: f32,
    duck_e: f32,
    duck_q: f32,
    duck_k: f32,
    tiefe: f32,
    g: f32,
    hp: Biquad,
    rest: u32,
    t60: f32,
    vor: f32,
    fs: f32,
    teiler: u8,
    takt: u8,
    frisch: bool,
    stellen: bool,
}

impl Grollen {
    pub fn anschlag(&mut self, fs: f32, w: &Werte, velocity: u8) {
        let fs = fs.max(1.0);
        let fsd = f64::from(fs);
        let (g, _) = anschlag_pegel(velocity, wert(w, grollen::AKZENT, 0.0, 1.0, 1.0));
        let lief = self.rest > 0;
        self.fs = fs;
        self.fs_inv = 1.0 / fs;
        self.teiler = raum_teiler(fs, GROLLEN_RATE);
        let rate = fs / f32::from(self.teiler);
        if !lief {
            self.frisch = true;
            self.akk = 0.0;
            self.alt = 0.0;
            self.neu = 0.0;
            self.aa1 = 0.0;
            self.aa2 = 0.0;
            self.takt = 0;
            self.duck = 1.0;
            self.tp = Biquad::default();
            self.hp = Biquad::neu(Art::Hochpass, fs, 25.0, 0.707);
        }
        self.grund = wert(w, grollen::TON, 20.0, 200.0, 49.0);
        self.a1 = 1.0;
        self.e1 = 1.0;
        self.q1 = zeitfaktor(fsd, 0.030);
        self.phase = 0;
        self.ae = g;
        self.ar = abkling(fsd, 0.090);
        self.anregung_rest = (0.135 * fs) as u32;
        self.aa_k = (1.0 - (-2.0 * PI * 450.0 / fsd).exp()) as f32;
        self.t60 = wert(w, grollen::LAENGE, 0.2, 10.0, 1.6);
        self.vor = wert(w, grollen::VERSATZ, 0.0, GROLLEN_VERSATZ_MAX_S, 0.0);
        self.tp.stelle(
            Art::Tiefpass,
            rate,
            wert(w, grollen::TIEFPASS, 30.0, 600.0, 110.0),
            1.0,
        );
        let d = 10f32.powf(wert(w, grollen::DRUCK, 0.0, 30.0, 4.0) / 20.0);
        self.d = d;
        self.norm = (1.0 + d * d).sqrt() / d;
        self.tiefe = wert(w, grollen::PUMPEN, 0.0, 1.0, 0.9);
        let rueckkehr = wert(w, grollen::RUECKKEHR, 0.02, 2.0, 0.22);
        self.duck_e = self.tiefe;
        self.duck_q = zeitfaktor(fsd, f64::from(rueckkehr) / 3.0);
        self.duck_k = (1.0 - (-1.0 / (0.0015 * fsd)).exp()) as f32;
        self.g = g;
        self.stellen = true;
        self.rest = ((f64::from(self.vor) + 0.135 + 1.5 * f64::from(self.t60)) * fsd) as u32;
    }

    /// Innenwerte: das Pumpen und, solange es angeregt wird, der fallende Ton.
    pub fn innen(&self) -> Innen {
        let fahrt = if self.anregung_rest > 0 {
            self.a1 * self.e1
        } else {
            0.0
        };
        Innen {
            huelle: self.duck,
            ton_hz: self.grund * (1.0 + fahrt),
            ..Innen::NICHTS
        }
    }

    #[inline]
    pub fn lebt(&self) -> bool {
        self.rest > 0
    }

    #[inline]
    pub fn pumpen(&self) -> f32 {
        self.duck
    }

    #[inline]
    pub fn naechstes_mit(&mut self, leitung: &mut [f32]) -> f32 {
        if self.rest == 0 {
            return 0.0;
        }
        let teiler = self.teiler.max(1);
        if self.stellen || self.frisch {
            let rate = f64::from(self.fs) / f64::from(teiler);
            let werte = RaumWerte {
                t60: self.t60,
                daempf_hz: 1600.0,
                vorlauf_s: self.vor,
                tief_hz: 0.0,
            };
            if !raum_einrichten(leitung, rate, &werte, self.frisch) {
                self.rest = 0;
                return 0.0;
            }
            self.frisch = false;
            self.stellen = false;
        }
        let mut x = 0.0f32;
        if self.anregung_rest > 0 {
            let f = self.grund * (1.0 + self.a1 * self.e1);
            self.e1 *= self.q1;
            x = (self.phase as f32 * (2.0 * PI_F32 / ZWEI_HOCH_32)).sin() * self.ae;
            self.phase = self
                .phase
                .wrapping_add((f * self.fs_inv * ZWEI_HOCH_32) as u32);
            self.ae *= self.ar;
            self.anregung_rest -= 1;
        }
        // Tiefpass vor dem Dezimieren (zweimal einpolig bei 450 Hz), dann Mittel.
        self.aa1 += self.aa_k * (x - self.aa1);
        self.aa2 += self.aa_k * (self.aa1 - self.aa2);
        self.akk += self.aa2;
        self.takt += 1;
        if self.takt >= teiler {
            self.takt = 0;
            let hall = raum_schritt(leitung, self.akk / f32::from(teiler));
            self.akk = 0.0;
            let tief = self.tp.naechstes(hall) * self.d * 6.0;
            self.alt = self.neu;
            self.neu = tief / (1.0 + tief * tief).sqrt() * self.norm;
        }
        let lage = f32::from(self.takt) / f32::from(teiler);
        let fahne = self.alt + (self.neu - self.alt) * lage;
        // Pumpen: Ziel 1 − Tiefe·e^(−3t/Rückkehr), über 1,5 ms geglättet.
        let ziel = 1.0 - self.duck_e;
        self.duck_e *= self.duck_q;
        self.duck += self.duck_k * (ziel - self.duck);
        let ende = (0.005 * self.fs) as u32;
        let blende = if self.rest < ende {
            self.rest as f32 / ende.max(1) as f32
        } else {
            1.0
        };
        self.rest -= 1;
        self.hp.naechstes(fahne * self.duck * self.g) * blende
    }

    pub fn saeubere(&mut self) {
        self.tp.saeubere();
        self.hp.saeubere();
        entnorm(&mut self.aa1);
        entnorm(&mut self.aa2);
        entnorm(&mut self.akk);
        entnorm(&mut self.alt);
        entnorm(&mut self.neu);
        entnorm(&mut self.ae);
        entnorm(&mut self.e1);
        entnorm(&mut self.duck_e);
    }
}

// ---------------------------------------------------------------------------
// Tafeln: die selbst erzeugten „Aufnahmen“ der Hats und Becken (Steuerpfad)
// ---------------------------------------------------------------------------

/// Eine Tafel bei [`TAFEL_RATE`]: `daten[0]` ist ein Vorlaufwert,
/// `daten[1..=ende]` der Inhalt, dahinter drei Werte vom Anfang der Schleife
/// (für die Interpolation über die Naht).
pub struct Tafel {
    daten: Box<[f32]>,
    ende: usize,
    schleife: usize,
}

impl core::fmt::Debug for Tafel {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Tafel")
            .field("ende", &self.ende)
            .field("schleife", &self.schleife)
            .finish_non_exhaustive()
    }
}

impl PartialEq for Tafel {
    fn eq(&self, other: &Self) -> bool {
        core::ptr::eq(self, other)
    }
}

impl Tafel {
    /// Der Inhalt ohne Ränder (für Prüfsummen und Messungen).
    pub fn inhalt(&self) -> &[f32] {
        self.daten.get(1..=self.ende).unwrap_or(&[])
    }

    /// Länge der Schleife am Ende in Werten.
    pub fn schleife(&self) -> usize {
        self.schleife
    }
}

/// Die vier Tafeln von Thanatos.
#[derive(Debug)]
pub struct Tafeln {
    pub hat_zu: Tafel,
    pub hat_offen: Tafel,
    pub crash: Tafel,
    pub ride: Tafel,
}

/// Welche Tafel ein [`Blech`] liest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tafelwahl {
    HatZu,
    HatOffen,
    Crash,
    Ride,
}

impl Tafeln {
    pub fn waehle(&'static self, wahl: Tafelwahl) -> &'static Tafel {
        match wahl {
            Tafelwahl::HatZu => &self.hat_zu,
            Tafelwahl::HatOffen => &self.hat_offen,
            Tafelwahl::Crash => &self.crash,
            Tafelwahl::Ride => &self.ride,
        }
    }
}

static TAFELN: OnceLock<Tafeln> = OnceLock::new();

/// Die Tafeln, beim ersten Ruf gerechnet. Nur im Steuerpfad: sperrt, alloziert rund
/// 0,6 MB und rechnet einmal je Prozess. Unabhängig von der Abtastrate; der
/// Callback liest sie als `&'static`.
pub fn tafeln() -> &'static Tafeln {
    TAFELN.get_or_init(|| Tafeln {
        hat_zu: baue(&REZEPT_HAT_ZU),
        hat_offen: baue(&REZEPT_HAT_OFFEN),
        crash: baue(&REZEPT_CRASH),
        ride: baue(&REZEPT_RIDE),
    })
}

/// Das Rezept einer Tafel. Alle Zeiten in Sekunden, Frequenzen in Hz.
struct Rezept {
    sekunden: f64,
    saat: u32,
    /// Wolke: Anzahl Modenpaare, Bereich, ob log-verteilt (sonst gleichmäßig in Hz).
    moden: usize,
    f_lo: f64,
    f_hi: f64,
    log_verteilt: bool,
    t60_1k: f64,
    beta: f64,
    moden_pegel: f64,
    /// Neigung der Modenpegel in dB je Oktave (bezogen auf 4 kHz).
    neigung_db: f64,
    /// Größter Abstand eines Modenpaars in Hz (Schwebung).
    paar_hz: f64,
    /// Hervorgehobene Einzeltöne.
    spitzen: &'static [(f64, f64, f64)],
    zisch_hp: f64,
    zisch_glocke: (f64, f64),
    zisch_t60: f64,
    zisch_pegel: f64,
    rasseln: f64,
    koerper: (f64, f64),
    koerper_t60: f64,
    koerper_pegel: f64,
    /// Stick: Dauer, Pegel, Mitte des Bandpasses.
    stick_t60: f64,
    stick_pegel: f64,
    stick_hz: f64,
    /// Aufbau der Höhen nach dem Anschlag (Zeitkonstante).
    anstieg: f64,
    hp_hz: f64,
    tp_hz: f64,
    /// Anteil der Vorkompression (1 = Pegel ganz eingeebnet).
    kompression: f64,
}

const REZEPT_HAT_ZU: Rezept = Rezept {
    sekunden: 0.40,
    saat: 0x0909_0001,
    moden: 90,
    f_lo: 3200.0,
    f_hi: 14_000.0,
    log_verteilt: false,
    t60_1k: 1.7,
    beta: 0.55,
    moden_pegel: 0.085,
    neigung_db: 2.5,
    paar_hz: 28.0,
    spitzen: &[
        (5390.0, 0.20, 0.50),
        (7310.0, 0.28, 0.45),
        (8870.0, 0.30, 0.42),
        (10_570.0, 0.24, 0.40),
        (12_880.0, 0.16, 0.36),
    ],
    zisch_hp: 6200.0,
    zisch_glocke: (9500.0, 4.0),
    zisch_t60: 0.55,
    zisch_pegel: 1.0,
    rasseln: 0.0,
    koerper: (4300.0, 1.2),
    koerper_t60: 0.30,
    koerper_pegel: 0.30,
    stick_t60: 0.004,
    stick_pegel: 2.2,
    stick_hz: 6500.0,
    anstieg: 0.0004,
    hp_hz: 3900.0,
    tp_hz: 14_400.0,
    kompression: 1.0,
};

const REZEPT_HAT_OFFEN: Rezept = Rezept {
    sekunden: 1.00,
    saat: 0x0909_0002,
    moden: 130,
    f_lo: 2500.0,
    f_hi: 14_000.0,
    log_verteilt: false,
    t60_1k: 4.5,
    beta: 0.5,
    moden_pegel: 0.085,
    neigung_db: 2.0,
    paar_hz: 34.0,
    spitzen: &[
        (3940.0, 0.16, 1.4),
        (5390.0, 0.22, 1.3),
        (7310.0, 0.28, 1.2),
        (8870.0, 0.30, 1.1),
        (10_570.0, 0.22, 1.0),
        (12_880.0, 0.14, 0.9),
    ],
    zisch_hp: 5200.0,
    zisch_glocke: (8800.0, 3.0),
    zisch_t60: 1.5,
    zisch_pegel: 1.0,
    rasseln: 0.35,
    koerper: (3500.0, 0.9),
    koerper_t60: 1.2,
    koerper_pegel: 0.40,
    stick_t60: 0.005,
    stick_pegel: 1.8,
    stick_hz: 5500.0,
    anstieg: 0.002,
    hp_hz: 2700.0,
    tp_hz: 14_400.0,
    kompression: 1.0,
};

const REZEPT_CRASH: Rezept = Rezept {
    sekunden: 1.60,
    saat: 0x0909_0003,
    moden: 190,
    f_lo: 430.0,
    f_hi: 13_500.0,
    log_verteilt: true,
    t60_1k: 6.0,
    beta: 0.6,
    moden_pegel: 0.075,
    neigung_db: 0.0,
    paar_hz: 14.0,
    spitzen: &[
        (523.0, 0.16, 4.5),
        (787.0, 0.15, 4.0),
        (1130.0, 0.15, 3.6),
        (1570.0, 0.13, 3.2),
        (2240.0, 0.13, 2.8),
        (3170.0, 0.11, 2.4),
    ],
    zisch_hp: 4300.0,
    zisch_glocke: (7500.0, 2.0),
    zisch_t60: 1.8,
    zisch_pegel: 1.0,
    rasseln: 0.15,
    koerper: (2100.0, 0.6),
    koerper_t60: 2.6,
    koerper_pegel: 0.75,
    stick_t60: 0.006,
    stick_pegel: 1.4,
    stick_hz: 3200.0,
    anstieg: 0.006,
    hp_hz: 380.0,
    tp_hz: 14_400.0,
    kompression: 0.9,
};

const REZEPT_RIDE: Rezept = Rezept {
    sekunden: 1.20,
    saat: 0x0909_0004,
    moden: 110,
    f_lo: 1500.0,
    f_hi: 13_800.0,
    log_verteilt: true,
    t60_1k: 4.5,
    beta: 0.55,
    moden_pegel: 0.060,
    neigung_db: 1.0,
    paar_hz: 9.0,
    spitzen: &[
        (1284.0, 0.16, 2.6),
        (2153.0, 0.24, 2.4),
        (3271.0, 0.42, 2.2),
        (4418.0, 0.38, 2.0),
        (5683.0, 0.46, 1.9),
        (7049.0, 0.32, 1.7),
        (8611.0, 0.26, 1.5),
        (10_390.0, 0.18, 1.3),
    ],
    zisch_hp: 5000.0,
    zisch_glocke: (8000.0, 2.0),
    zisch_t60: 1.6,
    zisch_pegel: 0.55,
    rasseln: 0.0,
    koerper: (3000.0, 0.8),
    koerper_t60: 1.4,
    koerper_pegel: 0.25,
    stick_t60: 0.003,
    stick_pegel: 2.4,
    stick_hz: 5200.0,
    anstieg: 0.0005,
    hp_hz: 950.0,
    tp_hz: 14_400.0,
    kompression: 0.9,
};

/// Länge der Schleife am Tafelende und ihrer Kreuzblende (Werte bei 32 kHz).
const SCHLEIFE: usize = 6400;
const BLENDE: usize = 1600;

/// Biquad in `f64` für den Tafelbau.
struct Bq {
    k: [f64; 5],
    z1: f64,
    z2: f64,
}

impl Bq {
    fn neu(art: Art, fc: f64, q: f64, db: f64) -> Self {
        Self {
            k: rbj(art, TAFEL_RATE, fc, q, db),
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn naechstes(&mut self, x: f64) -> f64 {
        let y = self.k[0] * x + self.z1;
        self.z1 = self.k[1] * x - self.k[3] * y + self.z2;
        self.z2 = self.k[2] * x - self.k[4] * y;
        y
    }

    fn filtere(&mut self, x: &mut [f64]) {
        for v in x.iter_mut() {
            *v = self.naechstes(*v);
        }
    }
}

/// Addiert einen gedämpften Sinus mit weichem Aufbau zu `x`.
fn addiere_modus(x: &mut [f64], hz: f64, t60: f64, hoehe: f64, phase: f64, anstieg: f64) {
    let fs = TAFEL_RATE;
    if hz <= 0.0 || hz >= 0.47 * fs || hoehe == 0.0 {
        return;
    }
    let r = (-LN_TAUSEND / (fs * t60.max(0.01))).exp();
    let (s, c) = (2.0 * PI * hz / fs).sin_cos();
    let (mut re, mut im) = (hoehe * phase.cos(), hoehe * phase.sin());
    let k_an = if anstieg > 0.0 {
        (-1.0 / (fs * anstieg)).exp()
    } else {
        0.0
    };
    let mut an = 1.0f64;
    for v in x.iter_mut() {
        *v += im * (1.0 - an);
        let neu = (re * c - im * s) * r;
        im = (re * s + im * c) * r;
        re = neu;
        an *= k_an;
    }
}

/// Rechnet eine Tafel aus ihrem Rezept. Steuerpfad (alloziert, rechnet
/// Millionen Werte). Deterministisch: feste Saat, feste Reihenfolge.
fn baue(r: &Rezept) -> Tafel {
    let fs = TAFEL_RATE;
    let n = (r.sekunden * fs) as usize;
    let mut x = vec![0.0f64; n];
    let mut z = Rauschen::neu(r.saat);
    // 1. Wolke aus Modenpaaren: Ein rundes Becken trägt fast jede Mode doppelt,
    //    die beiden schweben gegeneinander (das Schimmern).
    for m in 0..r.moden {
        let u = (m as f64 + z.gleich()) / r.moden as f64;
        let hz = if r.log_verteilt {
            r.f_lo * (r.f_hi / r.f_lo).powf(u)
        } else {
            r.f_lo + (r.f_hi - r.f_lo) * u
        };
        let t60 = r.t60_1k * (hz / 1000.0).powf(-r.beta) * (0.7 + 0.6 * z.gleich());
        let neigung = 10f64.powf(r.neigung_db * (hz / 4000.0).log2() / 20.0);
        let pegel = r.moden_pegel * neigung * (0.35 + 0.65 * z.gleich());
        let abstand = r.paar_hz * (0.15 + 0.85 * z.gleich());
        let anstieg = if hz > 2000.0 { r.anstieg } else { 0.0 };
        let p1 = 2.0 * PI * z.gleich();
        let p2 = 2.0 * PI * z.gleich();
        let zweite = 0.5 + 0.5 * z.gleich();
        addiere_modus(&mut x, hz - 0.5 * abstand, t60, pegel, p1, anstieg);
        addiere_modus(
            &mut x,
            hz + 0.5 * abstand,
            t60 * 0.93,
            pegel * zweite,
            p2,
            anstieg,
        );
    }
    // 2. Einzeltöne (die „pfeifenden“ Spitzen, bei der Ride der Ping), je als Paar.
    for &(hz, pegel, t60) in r.spitzen {
        let p1 = 2.0 * PI * z.gleich();
        let p2 = 2.0 * PI * z.gleich();
        let abstand = 3.0 + 9.0 * z.gleich();
        addiere_modus(&mut x, hz, t60, pegel, p1, 0.0);
        addiere_modus(&mut x, hz + abstand, t60 * 0.9, 0.6 * pegel, p2, 0.0);
    }
    // 3. Zisch: Rauschen, Hochpass 24 dB/Oktave, Glocke, Aufbau, Abklingen, Rasseln.
    {
        let mut h1 = Bq::neu(Art::Hochpass, r.zisch_hp, 0.541, 0.0);
        let mut h2 = Bq::neu(Art::Hochpass, r.zisch_hp, 1.307, 0.0);
        let mut gl = Bq::neu(Art::Glocke, r.zisch_glocke.0, 1.2, r.zisch_glocke.1);
        let mut lf = Bq::neu(Art::Tiefpass, 70.0, 0.7, 0.0);
        let q = (-LN_TAUSEND / (fs * r.zisch_t60)).exp();
        let k_an = if r.anstieg > 0.0 {
            (-1.0 / (fs * r.anstieg)).exp()
        } else {
            0.0
        };
        let (mut e, mut an) = (r.zisch_pegel * 0.5, 1.0f64);
        for v in x.iter_mut() {
            let w = 2.0 * z.gleich() - 1.0;
            // Langsames Rauschen (unter 70 Hz), rund ±1: Die offenen Becken
            // schlagen aneinander, der Zisch atmet unregelmäßig.
            let langsam = (lf.naechstes(2.0 * z.gleich() - 1.0) * 14.0).clamp(-1.0, 1.0);
            let y = gl.naechstes(h2.naechstes(h1.naechstes(w)));
            *v += y * e * (1.0 - an) * (1.0 + r.rasseln * langsam);
            e *= q;
            an *= k_an;
        }
    }
    // 4. Körperrauschen: ein breites Band in den Mitten.
    if r.koerper_pegel > 0.0 {
        let mut bp = Bq::neu(Art::Bandpass, r.koerper.0, r.koerper.1, 0.0);
        let q = (-LN_TAUSEND / (fs * r.koerper_t60)).exp();
        let mut e = r.koerper_pegel * 0.5;
        for v in x.iter_mut() {
            *v += bp.naechstes(2.0 * z.gleich() - 1.0) * e;
            e *= q;
        }
    }
    // 5. Stick: ein kurzer Rauschstoß durch einen Bandpass.
    if r.stick_pegel > 0.0 {
        let mut bp = Bq::neu(Art::Bandpass, r.stick_hz, 0.8, 0.0);
        let q = (-LN_TAUSEND / (fs * r.stick_t60)).exp();
        let mut e = r.stick_pegel * 0.5;
        let dauer = ((6.0 * r.stick_t60 * fs) as usize).min(n);
        for v in x.iter_mut().take(dauer) {
            *v += bp.naechstes(2.0 * z.gleich() - 1.0) * e;
            e *= q;
        }
    }
    // 6. Gesamtfilter: Hochpass 24 dB/Oktave, Tiefpass 24 dB/Oktave (Butterworth).
    Bq::neu(Art::Hochpass, r.hp_hz, 0.541, 0.0).filtere(&mut x);
    Bq::neu(Art::Hochpass, r.hp_hz, 1.307, 0.0).filtere(&mut x);
    Bq::neu(Art::Tiefpass, r.tp_hz, 0.541, 0.0).filtere(&mut x);
    Bq::neu(Art::Tiefpass, r.tp_hz, 1.307, 0.0).filtere(&mut x);
    // 7. Vorkompression: Die Pegelhülle (Effektivwert, 8 ms, vor und zurück
    //    geglättet) wird herausgerechnet; die ersten 10 ms behalten ihre Kontur.
    {
        let k = 1.0 - (-1.0 / (fs * 0.008)).exp();
        let mut h = vec![0.0f64; n];
        let mut m = 0.0f64;
        for (ziel, v) in h.iter_mut().zip(x.iter()) {
            m += k * (v * v - m);
            *ziel = m;
        }
        m = h.last().copied().unwrap_or(0.0);
        for ziel in h.iter_mut().rev() {
            m += k * (*ziel - m);
            *ziel = m.max(0.0).sqrt();
        }
        let anfang = ((0.010 * fs) as usize).min(n.saturating_sub(1));
        let bezug = h.get(anfang).copied().unwrap_or(1.0).max(1e-9);
        for (i, v) in x.iter_mut().enumerate() {
            let hier = h.get(i.max(anfang)).copied().unwrap_or(bezug);
            let gewinn = (bezug / hier.max(bezug * 1e-3)).powf(r.kompression);
            *v *= gewinn;
        }
    }
    // 8. Schleife am Ende: Die letzten Blende Werte gehen in den Vorlauf des
    //    Schleifenanfangs über (gleiche Leistung), dann schließt die Naht.
    let schleife = SCHLEIFE.min(n / 2);
    let blende = BLENDE.min(schleife / 2);
    if n > schleife + blende {
        for i in 0..blende {
            let w = (i as f64 + 0.5) / blende as f64;
            let (ein, aus) = ((0.5 * PI * w).sin(), (0.5 * PI * w).cos());
            let ziel = n - blende + i;
            let quelle = n - schleife - blende + i;
            x[ziel] = x[ziel] * aus + x[quelle] * ein;
        }
    }
    // 9. Spitze auf 0,89 (−1 dBFS), Ränder anfügen.
    let spitze = x.iter().fold(0.0f64, |m, v| m.max(v.abs())).max(1e-12);
    let faktor = 0.89 / spitze;
    let mut daten = Vec::with_capacity(n + 4);
    daten.push(0.0f32);
    daten.extend(x.iter().map(|v| (v * faktor) as f32));
    let naht = n - schleife;
    for i in 0..3 {
        daten.push(x.get(naht + i).map_or(0.0, |v| (v * faktor) as f32));
    }
    Tafel {
        daten: daten.into_boxed_slice(),
        ende: n,
        schleife,
    }
}

// ---------------------------------------------------------------------------
// Blech: Hats, Crash und Ride als Lesekopf über eine Tafel
// ---------------------------------------------------------------------------

/// Reglerplätze von Hat (`tablehat`) und Becken (`tablecymbal`).
pub mod blech {
    pub const AKZENT: usize = 0;
    pub const BLECH: usize = 1;
    pub const ABKLINGEN: usize = 2;
    pub const RASTER: usize = 3;
    pub const TAFEL: usize = 4;
    pub const HOCHPASS: usize = 5;
    pub const HALT_MS: usize = 6;
}

/// Hat, Crash oder Ride: ein Lesekopf über eine Tafel (Catmull-Rom zwischen vier
/// Werten), Schritt `32 000 · 2^(Blech/12) / Fs`, dahinter Hochpass und die
/// Hüllkurve des „VCA“ (Halt, dann exponentiell). „Raster“ rundet die Stützwerte
/// auf 6 Bit (64 Stufen) und mischt den nächsten Stützwert unverschliffen bei.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Blech {
    tafel: Option<&'static Tafel>,
    pos: f64,
    schritt: f64,
    e: f32,
    r: f32,
    halt: u32,
    raster: f32,
    tp: [Biquad; 3],
    hp: Biquad,
    leben: Leben,
    wuerg: f32,
    wuerg_d: f32,
    t60: f32,
    akz_faktor: f32,
}

impl Blech {
    /// Ein Schlag auf die Tafel `wahl`.
    pub fn neu(fs: f32, w: &Werte, velocity: u8, tafeln: &'static Tafeln, wahl: Tafelwahl) -> Self {
        let fs = fs.max(1.0);
        let (g, akz) = anschlag_pegel(velocity, wert(w, blech::AKZENT, 0.0, 1.0, 1.0));
        let stimmung = wert(w, blech::BLECH, -24.0, 24.0, 0.0);
        let t60 = wert(w, blech::ABKLINGEN, 0.01, 8.0, 0.3) * (1.0 + 0.15 * akz);
        let halt_s = 0.001 * wert(w, blech::HALT_MS, 0.0, 500.0, 0.0);
        let hp_vorgabe = match wahl {
            Tafelwahl::HatZu => 5200.0,
            Tafelwahl::HatOffen => 4200.0,
            Tafelwahl::Crash => 500.0,
            Tafelwahl::Ride => 1100.0,
        };
        // Bandgrenze hinter dem Lesekopf: 0,45 · 32 kHz · 2^(Blech/12), höchstens 0,45 ·
        // Fs.
        let grenze = (0.45 * TAFEL_RATE as f32 * halbton(stimmung)).min(0.45 * fs);
        let tp = [
            Biquad::neu(Art::Tiefpass, fs, grenze, 0.517_6),
            Biquad::neu(Art::Tiefpass, fs, grenze, core::f32::consts::FRAC_1_SQRT_2),
            Biquad::neu(Art::Tiefpass, fs, grenze, 1.931_9),
        ];
        Self {
            tafel: Some(tafeln.waehle(wahl)),
            tp,
            pos: 0.0,
            schritt: TAFEL_RATE * f64::from(halbton(stimmung)) / f64::from(fs),
            e: g,
            r: abkling(f64::from(fs), f64::from(t60)),
            halt: (halt_s * fs).round() as u32,
            raster: wert(w, blech::RASTER, 0.0, 1.0, 0.2),
            hp: Biquad::neu(
                Art::Hochpass,
                fs,
                wert(w, blech::HOCHPASS, 100.0, 14_000.0, hp_vorgabe),
                0.707,
            ),
            leben: Leben::sekunden(fs, halt_s + 1.5 * t60),
            wuerg: 1.0,
            wuerg_d: 0.0,
            t60,
            akz_faktor: 1.0 + 0.15 * akz,
        }
    }

    /// Die Hat-Tafel aus dem Reglerplatz „Tafel“ (0 geschlossen, 1 offen).
    pub fn hat(fs: f32, w: &Werte, velocity: u8, tafeln: &'static Tafeln) -> Self {
        let wahl = if wert(w, blech::TAFEL, 0.0, 1.0, 0.0) >= 0.5 {
            Tafelwahl::HatOffen
        } else {
            Tafelwahl::HatZu
        };
        Self::neu(fs, w, velocity, tafeln, wahl)
    }

    /// Die Becken-Tafel aus dem Reglerplatz „Tafel“ (0 Crash, 1 Ride).
    pub fn becken(fs: f32, w: &Werte, velocity: u8, tafeln: &'static Tafeln) -> Self {
        let wahl = if wert(w, blech::TAFEL, 0.0, 1.0, 0.0) >= 0.5 {
            Tafelwahl::Ride
        } else {
            Tafelwahl::Crash
        };
        Self::neu(fs, w, velocity, tafeln, wahl)
    }

    /// Würgt die Stimme in 2 ms ab (Kosinus): die offene Hat, wenn die
    /// geschlossene schlägt.
    pub fn abwuergen(&mut self, fs: f32) {
        if self.wuerg_d == 0.0 {
            self.wuerg_d = 1.0 / (0.002 * fs.max(1.0)).max(1.0);
        }
    }

    /// Innenwerte, mit dem Würgen einer gewürgten Hat.
    pub fn innen(&self) -> Innen {
        let wuerg = if self.wuerg_d > 0.0 {
            0.5 - 0.5 * (PI_F32 * self.wuerg).cos()
        } else {
            1.0
        };
        Innen {
            huelle: self.leben.huelle(self.r) * wuerg,
            ..Innen::NICHTS
        }
    }

    #[inline]
    pub fn lebt(&self) -> bool {
        self.leben.lebt()
    }

    /// Live-Werte im Ausklang: Das Abklingen wirkt auf den klingenden Schlag (mit dem Akzent des Anschlags); das
    /// Halten bleibt, nur die Zeit danach streckt sich. Blech, Raster, Tafel und Hochpass bleiben am Anschlag.
    /// Echtzeit-fest.
    pub fn setze_werte(&mut self, fs: f32, w: &Werte) {
        if !self.leben.lebt() {
            return;
        }
        let t60 = wert(w, blech::ABKLINGEN, 0.01, 8.0, 0.3) * self.akz_faktor;
        if t60 == self.t60 || self.t60.is_nan() || self.t60 <= 0.0 {
            return;
        }
        self.r = abkling(f64::from(fs.max(1.0)), f64::from(t60));
        self.leben.dehne_hinter(self.halt, t60 / self.t60);
        self.t60 = t60;
    }

    #[inline]
    pub fn naechstes(&mut self) -> f32 {
        if !self.leben.lebt() {
            return 0.0;
        }
        let Some(tafel) = self.tafel else {
            self.leben = Leben::default();
            return 0.0;
        };
        let i = self.pos as usize;
        let lage = (self.pos - i as f64) as f32;
        let Some(&[ym, y0, y1, y2]) = tafel.daten.get(i..i + 4).and_then(|s| s.first_chunk::<4>())
        else {
            self.leben = Leben::default();
            return 0.0;
        };
        let (ym, y0, y1, y2) = if self.raster > 0.0 {
            let q = |v: f32| v + self.raster * ((v * 31.0).round() * (1.0 / 31.0) - v);
            (q(ym), q(y0), q(y1), q(y2))
        } else {
            (ym, y0, y1, y2)
        };
        let c1 = 0.5 * (y1 - ym);
        let c2 = ym - 2.5 * y0 + 2.0 * y1 - 0.5 * y2;
        let c3 = 0.5 * (y2 - ym) + 1.5 * (y0 - y1);
        let glatt = ((c3 * lage + c2) * lage + c1) * lage + y0;
        let stufe = if lage < 0.5 { y0 } else { y1 };
        let x = glatt + 0.5 * self.raster * (stufe - glatt);
        self.pos += self.schritt;
        if self.pos >= tafel.ende as f64 {
            self.pos -= tafel.schleife as f64;
            if self.pos < 0.0 || self.pos >= tafel.ende as f64 {
                self.pos = 0.0;
            }
        }
        let mut y = x;
        for f in &mut self.tp {
            y = f.naechstes(y);
        }
        let mut aus = self.hp.naechstes(y) * self.e * self.leben.faktor() * BLECH_AUSGANG;
        if self.halt > 0 {
            self.halt -= 1;
        } else {
            self.e *= self.r;
        }
        if self.wuerg_d > 0.0 {
            aus *= 0.5 - 0.5 * (PI_F32 * self.wuerg).cos();
            self.wuerg -= self.wuerg_d;
            if self.wuerg <= 0.0 {
                self.leben = Leben::default();
                return aus;
            }
        }
        self.leben.schritt();
        aus
    }

    pub fn saeubere(&mut self) {
        for f in &mut self.tp {
            f.saeubere();
        }
        self.hp.saeubere();
        entnorm(&mut self.e);
    }
}

/// Name und Größe jedes Klangzustands in Bytes.
pub fn groessen() -> [(&'static str, usize); 7] {
    [
        ("Kick", core::mem::size_of::<Kick>()),
        ("Grollen", core::mem::size_of::<Grollen>()),
        ("Snare", core::mem::size_of::<Snare>()),
        ("Tom", core::mem::size_of::<Tom>()),
        ("Rim", core::mem::size_of::<Rim>()),
        ("Clap", core::mem::size_of::<Clap>()),
        ("Blech", core::mem::size_of::<Blech>()),
    ]
}
