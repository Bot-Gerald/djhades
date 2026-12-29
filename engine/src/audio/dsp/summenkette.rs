//! Summenkette des Sequenzers: nach dem Send-Rückweg, vor `gain * auto_gain`. Signalweg, stereo
//! gekoppelt:
//!
//! ```text
//! Glue-Kompressor (RMS, Detektor-Hochpass, Parallelmischung)
//!   -> Sättigung (weicher Clipper, 4x überabgetastet im FIR der Engine)
//!   -> Neigung (Tief- und Hochregal)
//!   -> True-Peak-Limiter (1,5 ms Vorlauf, Detektor nach BS.1770, programmabhängiger Release)
//! ```
//! Vertrag der Mix-Bausteine (`neu`, `schritt`, `ruht`, `saeubere`, `leeren`). Vorgabe aus:
//! `schritt` reicht den Eingang bitgleich und ohne Verzögerung durch. Aktiv hat die Kette die feste
//! Latenz [`Summenkette::latenz_frames`] (64 + 72 = 136 Frames bei 48 kHz, 2,83 ms).

use super::mixkern::{Glatt, Regler, db_zu_lin};
use crate::audio::oversampling::LATENZ_FRAMES as OS_LATENZ;
use crate::audio::oversampling::{FAKTOR as OS_FAKTOR, Oversampling4x};

/// Zeitkonstante aller gleitenden Regler, wie die Fader des Sequenzers.
const TAU_REGLER_MS: f32 = 12.0;
/// Überblendzeit zwischen trockenem Weg und Kette, wenn sie im Lauf geschaltet wird.
const WECHSEL_MS: f32 = 20.0;
/// Unter diesem Betrag zählt ein Frame des Eingangs als still (wie Raum und Delay des Mix).
const STILLE: f32 = 1e-7;
/// Alle so viele Frames säubert sich die Kette selbst (blockunabhängig).
const SAUBER_ALLE: usize = 256;
/// ln(10)/20: `10^(-dB/20) = e^(-dB * LN10_20)`.
const LN10_20: f32 = core::f32::consts::LN_10 / 20.0;

/// Ein-Pol-Koeffizient `1 - e^(-1/(tau*fs))` (Giannoulis et al.: alpha = e^(-1/(tau*fs))).
fn koeff(fs: f32, tau_ms: f32) -> f32 {
    let t = tau_ms / 1000.0;
    if !fs.is_finite() || fs <= 0.0 || !t.is_finite() || t <= 0.0 {
        1.0
    } else {
        1.0 - (-1.0 / (t * fs)).exp()
    }
}

fn regler(fs: f32, start: f32) -> Glatt {
    Glatt::neu(fs, TAU_REGLER_MS, 1, start)
}

// ───────────────────────────── 1. Glue-Kompressor ─────────────────────────────

/// Feed-forward-Kompressor mit Detektor in der Pegelebene (dB), weichem Knie, Spitzen- oder
/// RMS-Detektor, Detektor-Hochpass und Parallelmischung. Stereo gekoppelt.
#[derive(Debug, Clone, Copy)]
struct Glue {
    fs: f32,
    hp_b: [f32; 3],
    hp_a: [f32; 2],
    hp_z: [[f32; 2]; 2],
    leistung: f32,
    a_rms: f32,
    rms_modus: bool,
    huelle_db: f32,
    langsam_db: f32,
    a_att: f32,
    a_rel: f32,
    a_att_l: f32,
    a_rel_l: f32,
    auto: bool,
    schwelle: Glatt,
    steigung: Glatt,
    knie: Glatt,
    makeup: Glatt,
    mix: Glatt,
    reduktion_db: f32,
}

impl Glue {
    fn neu(fs: f32) -> Self {
        let mut g = Self {
            fs,
            hp_b: [1.0, 0.0, 0.0],
            hp_a: [0.0, 0.0],
            hp_z: [[0.0; 2]; 2],
            leistung: 0.0,
            a_rms: koeff(fs, 10.0),
            rms_modus: true,
            huelle_db: 0.0,
            langsam_db: 0.0,
            a_att: koeff(fs, 30.0),
            a_rel: koeff(fs, 150.0),
            a_att_l: koeff(fs, 300.0),
            a_rel_l: koeff(fs, 1200.0),
            auto: false,
            schwelle: regler(fs, -18.0),
            steigung: regler(fs, 0.0),
            knie: regler(fs, 6.0),
            makeup: regler(fs, 1.0),
            mix: regler(fs, 1.0),
            reduktion_db: 0.0,
        };
        g.setze_detektor_hp(100.0);
        g
    }

    /// Detektor-Hochpass: RBJ-Cookbook HPF, Q = 1/√2. Nur im Detektorweg.
    fn setze_detektor_hp(&mut self, hz: f32) {
        // Die Obergrenze nie unter der Untergrenze: Bei einer Rate unter 22,3 Hz (der Sequenzer
        // `neu(0.0)` der Tests) geriete `clamp` sonst in Panik.
        let hz = hz.clamp(10.0, (0.45 * self.fs).max(10.0));
        let w0 = 2.0 * core::f32::consts::PI * hz / self.fs;
        let (sn, cs) = w0.sin_cos();
        let alpha = sn / (2.0 * core::f32::consts::FRAC_1_SQRT_2);
        let a0 = 1.0 + alpha;
        self.hp_b = [
            (1.0 + cs) / 2.0 / a0,
            -(1.0 + cs) / a0,
            (1.0 + cs) / 2.0 / a0,
        ];
        self.hp_a = [-2.0 * cs / a0, (1.0 - alpha) / a0];
    }

    #[inline]
    fn hp(&mut self, k: usize, x: f32) -> f32 {
        let y = self.hp_b[0] * x + self.hp_z[k][0];
        self.hp_z[k][0] = self.hp_b[1] * x - self.hp_a[0] * y + self.hp_z[k][1];
        self.hp_z[k][1] = self.hp_b[2] * x - self.hp_a[1] * y;
        y
    }

    #[inline]
    fn schritt(&mut self, l: f32, r: f32) -> (f32, f32) {
        // Die Glue ist der Eingang der Kette, und ihr Eingang bleibt endlich (wie in `hall.rs`). Nicht Endliches
        // zählt als Stille; für jeden endlichen Eingang ändert sich kein Bit.
        let l = if l.is_finite() { l } else { 0.0 };
        let r = if r.is_finite() { r } else { 0.0 };
        let (dl, dr) = (self.hp(0, l), self.hp(1, r));
        // Stereo gekoppelt: ein Detektor, ein Gain für beide Seiten.
        let pegel = if self.rms_modus {
            self.leistung += (0.5 * (dl * dl + dr * dr) - self.leistung) * self.a_rms;
            if self.leistung < 1e-20 {
                self.leistung = 0.0;
            }
            self.leistung.sqrt()
        } else {
            dl.abs().max(dr.abs())
        };
        let (t, s, w) = (
            self.schwelle.naechstes(),
            self.steigung.naechstes(),
            self.knie.naechstes(),
        );
        // Kennlinie mit weichem Knie (Giannoulis et al., Gl. 4), als Reduktion x_G - y_G in dB.
        let soll = if pegel > 1e-9 && s > 0.0 {
            let ueber = 20.0 * pegel.log10() - t;
            if 2.0 * ueber < -w {
                0.0
            } else if 2.0 * ueber.abs() <= w {
                s * (ueber + 0.5 * w) * (ueber + 0.5 * w) / (2.0 * w)
            } else {
                s * ueber
            }
        } else {
            0.0
        };
        // Glättung der Reduktion (smooth branching): Attack beim Zufassen, Release beim Lösen.
        let a = if soll > self.huelle_db {
            self.a_att
        } else {
            self.a_rel
        };
        self.huelle_db += (soll - self.huelle_db) * a;
        if self.huelle_db < 1e-7 {
            self.huelle_db = 0.0;
        }
        let mut wirksam = self.huelle_db;
        if self.auto {
            let a = if self.huelle_db > self.langsam_db {
                self.a_att_l
            } else {
                self.a_rel_l
            };
            self.langsam_db += (self.huelle_db - self.langsam_db) * a;
            if self.langsam_db < 1e-7 {
                self.langsam_db = 0.0;
            }
            wirksam = wirksam.max(self.langsam_db);
        } else {
            self.langsam_db = 0.0;
        }
        self.reduktion_db = wirksam;
        let (makeup, mix) = (self.makeup.naechstes(), self.mix.naechstes());
        if wirksam == 0.0 && makeup == 1.0 {
            return (l, r);
        }
        // Eine Exponentialfunktion je Frame, nur unter Reduktion oder Makeup.
        let gain = (-wirksam * LN10_20).exp() * makeup;
        (l + mix * (l * gain - l), r + mix * (r * gain - r))
    }

    fn ruht(&self) -> bool {
        self.huelle_db == 0.0
            && self.langsam_db == 0.0
            && self.leistung == 0.0
            && self.hp_z == [[0.0; 2]; 2]
            && self.schwelle.ruht()
            && self.steigung.ruht()
            && self.knie.ruht()
            && self.makeup.ruht()
            && self.mix.ruht()
    }

    fn saeubere(&mut self) {
        for z in self.hp_z.iter_mut().flatten() {
            if z.is_subnormal() || z.abs() < 1e-30 {
                *z = 0.0;
            }
        }
    }

    fn leeren(&mut self) {
        self.hp_z = [[0.0; 2]; 2];
        self.leistung = 0.0;
        self.huelle_db = 0.0;
        self.langsam_db = 0.0;
        self.reduktion_db = 0.0;
        for g in [
            &mut self.schwelle,
            &mut self.steigung,
            &mut self.knie,
            &mut self.makeup,
            &mut self.mix,
        ] {
            g.einrasten();
        }
    }
}

// ───────────────────────────── 2. Sättigung ─────────────────────────────

/// `f(x) = x` für |x| <= t; sonst `sgn(x) * (t + (1-t) * u / sqrt(1 + u^2))`, `u = (|x|-t)/(1-t)`. Am
/// Knie sind f, f' und f'' stetig (`u/sqrt(1+u^2) = u - u^3/2 + ...`), die Decke wird nie erreicht.
/// Ausgewählt wird erst am Ende: So rechnet der Übersetzer mehrere Werte nebeneinander.
#[inline(always)]
fn kennlinie(x: f64, t: f64) -> f64 {
    let a = x.abs();
    let breite = 1.0 - t;
    let u = (a - t) / breite;
    let y = t + breite * u / (1.0 + u * u).sqrt();
    if a <= t { x } else { y.copysign(x) }
}

/// Drive und [`kennlinie`] für die vier Werte eines Frames. Liegt keiner über dem Knie, bleibt es beim Drive.
#[inline(always)]
fn forme(werte: &mut [[f64; 2]; OS_FAKTOR], drive: f64, t: f64) {
    let werte = werte.as_flattened_mut();
    let mut darueber = false;
    for x in werte.iter_mut() {
        *x *= drive;
        darueber |= x.abs() > t;
    }
    if darueber {
        for x in werte {
            *x = kennlinie(*x, t);
        }
    }
}

/// Weicher Clipper im 4x-FIR der Engine: Drive, Knie, Ausgleich.
#[derive(Debug)]
struct Saettigung {
    os: Oversampling4x,
    drive: Glatt,
    knie: Glatt,
    ausgleich: Glatt,
}

impl Saettigung {
    fn neu(fs: f32) -> Self {
        Self {
            os: Oversampling4x::default(),
            drive: regler(fs, 1.0),
            knie: regler(fs, 0.5),
            ausgleich: regler(fs, 1.0),
        }
    }

    #[inline]
    fn schritt(&mut self, l: f32, r: f32) -> (f32, f32) {
        let d = f64::from(self.drive.naechstes());
        let t = f64::from(self.knie.naechstes());
        let g = self.ausgleich.naechstes();
        let (a, b) = self.os.schritt_alle(l, r, |werte| forme(werte, d, t));
        (a * g, b * g)
    }

    fn ruht(&self) -> bool {
        self.os.ruht() && self.drive.ruht() && self.knie.ruht() && self.ausgleich.ruht()
    }

    fn leeren(&mut self) {
        self.os.zuruecksetzen();
        for g in [&mut self.drive, &mut self.knie, &mut self.ausgleich] {
            g.einrasten();
        }
    }
}

// ───────────────────────────── 3. Neigung (zwei Regale) ─────────────────────────────

/// Ein Biquad in transponierter Direktform II, Zustand in f64, beide Kanäle.
#[derive(Debug, Clone, Copy)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [[f64; 2]; 2],
}

impl Biquad {
    const NEUTRAL: Self = Self {
        b: [1.0, 0.0, 0.0],
        a: [0.0, 0.0],
        z: [[0.0; 2]; 2],
    };

    #[inline]
    fn schritt(&mut self, k: usize, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[k][0];
        self.z[k][0] = self.b[1] * x - self.a[0] * y + self.z[k][1];
        self.z[k][1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// RBJ: lowShelf / highShelf mit S = 1, `A = 10^(dB/40)`, `w0 = 2 pi f0/fs`,
/// `alpha = sin(w0)/2 * sqrt((A + 1/A)(1/S - 1) + 2)`. Bei 0 dB exakt neutral.
fn regal(fs: f64, hz: f64, db: f64, hoch: bool) -> ([f64; 3], [f64; 2]) {
    if db == 0.0 {
        return ([1.0, 0.0, 0.0], [0.0, 0.0]);
    }
    let a = 10f64.powf(db / 40.0);
    let w0 = 2.0 * core::f64::consts::PI * hz.clamp(10.0, (0.45 * fs).max(10.0)) / fs;
    let (sn, cs) = w0.sin_cos();
    let alpha = sn / 2.0 * core::f64::consts::SQRT_2; // S = 1
    let k = 2.0 * a.sqrt() * alpha;
    // v = +1 fürs Tiefregal, -1 fürs Hochregal: dieselben Formeln mit gespiegeltem Kosinus.
    let v = if hoch { -1.0 } else { 1.0 };
    let b0 = a * ((a + 1.0) - v * (a - 1.0) * cs + k);
    let b1 = v * 2.0 * a * ((a - 1.0) - v * (a + 1.0) * cs);
    let b2 = a * ((a + 1.0) - v * (a - 1.0) * cs - k);
    let a0 = (a + 1.0) + v * (a - 1.0) * cs + k;
    let a1 = -v * 2.0 * ((a - 1.0) + v * (a + 1.0) * cs);
    let a2 = (a + 1.0) + v * (a - 1.0) * cs - k;
    ([b0 / a0, b1 / a0, b2 / a0], [a1 / a0, a2 / a0])
}

/// Tief- und Hochregal für die Feinbalance der Summe. Frequenz und Pegel gleiten im Kontrolltakt
/// (alle 16 Frames, eigener Zähler).
#[derive(Debug, Clone, Copy)]
struct Neigung {
    fs: f64,
    tief: Biquad,
    hoch: Biquad,
    /// tiefHz, tiefDb, hochHz, hochDb
    ziel: [f64; 4],
    ist: [f64; 4],
    takt: usize,
    a_takt: f64,
}

impl Neigung {
    const TAKT: usize = 16;

    fn neu(fs: f32) -> Self {
        let start = [90.0, 0.0, 9_000.0, 0.0];
        Self {
            fs: f64::from(fs),
            tief: Biquad::NEUTRAL,
            hoch: Biquad::NEUTRAL,
            ziel: start,
            ist: start,
            takt: 0,
            a_takt: f64::from(koeff(fs / Self::TAKT as f32, 20.0)),
        }
    }

    fn fuehre(&mut self) {
        if self.ist == self.ziel {
            return;
        }
        for (ist, ziel) in self.ist.iter_mut().zip(self.ziel) {
            *ist += (ziel - *ist) * self.a_takt;
            if (ziel - *ist).abs() < 1e-4 {
                *ist = ziel;
            }
        }
        let (b, a) = regal(self.fs, self.ist[0], self.ist[1], false);
        self.tief.b = b;
        self.tief.a = a;
        let (b, a) = regal(self.fs, self.ist[2], self.ist[3], true);
        self.hoch.b = b;
        self.hoch.a = a;
    }

    #[inline]
    fn schritt(&mut self, l: f32, r: f32) -> (f32, f32) {
        if self.takt == 0 {
            self.fuehre();
        }
        self.takt = (self.takt + 1) % Self::TAKT;
        let yl = self.hoch.schritt(0, self.tief.schritt(0, f64::from(l)));
        let yr = self.hoch.schritt(1, self.tief.schritt(1, f64::from(r)));
        (yl as f32, yr as f32)
    }

    fn ruht(&self) -> bool {
        self.ist == self.ziel && self.tief.z == [[0.0; 2]; 2] && self.hoch.z == [[0.0; 2]; 2]
    }

    fn saeubere(&mut self) {
        for z in self
            .tief
            .z
            .iter_mut()
            .chain(self.hoch.z.iter_mut())
            .flatten()
        {
            if z.is_subnormal() || z.abs() < 1e-30 {
                *z = 0.0;
            }
        }
    }

    fn leeren(&mut self) {
        self.tief.z = [[0.0; 2]; 2];
        self.hoch.z = [[0.0; 2]; 2];
        self.ist = self.ziel;
        self.takt = 0;
        let (b, a) = regal(self.fs, self.ist[0], self.ist[1], false);
        self.tief.b = b;
        self.tief.a = a;
        let (b, a) = regal(self.fs, self.ist[2], self.ist[3], true);
        self.hoch.b = b;
        self.hoch.a = a;
    }
}

// ───────────────────────────── 4. True-Peak-Limiter ─────────────────────────────

const TP_TAPS: usize = 12;
/// Interpolationsphasen des True-Peak-Messers: ITU-R BS.1770-5, Annex 2 (dieselben Zahlen wie
/// `audio/truepeak.rs`). In f64 notiert wie dort; der Detektor rechnet mit der f32-Kopie aus `neu`.
const TP_FIR: [[f64; TP_TAPS]; 4] = [
    [
        0.001708984375,
        0.010986328125,
        -0.0196533203125,
        0.033203125,
        -0.0594482421875,
        0.1373291015625,
        0.97216796875,
        -0.102294921875,
        0.047607421875,
        -0.026611328125,
        0.014892578125,
        -0.00830078125,
    ],
    [
        -0.0291748046875,
        0.029296875,
        -0.0517578125,
        0.089111328125,
        -0.16650390625,
        0.465087890625,
        0.77978515625,
        -0.2003173828125,
        0.1015625,
        -0.0582275390625,
        0.0330810546875,
        -0.0189208984375,
    ],
    [
        -0.0189208984375,
        0.0330810546875,
        -0.0582275390625,
        0.1015625,
        -0.2003173828125,
        0.77978515625,
        0.465087890625,
        -0.16650390625,
        0.089111328125,
        -0.0517578125,
        0.029296875,
        -0.0291748046875,
    ],
    [
        -0.00830078125,
        0.014892578125,
        -0.026611328125,
        0.047607421875,
        -0.102294921875,
        0.97216796875,
        0.1373291015625,
        -0.0594482421875,
        0.033203125,
        -0.0196533203125,
        0.010986328125,
        0.001708984375,
    ],
];
/// Größte Verzögerungsleitung: 1,5 ms bei 192 kHz (wie `master.rs`).
const MAX_VORLAUF: usize = 288;
/// Gruppenlaufzeit des Detektors (5,875 Frames) aufgerundet: so viel später sieht er eine Spitze
/// zwischen zwei Samples.
const DET_FRAMES: usize = 6;
const VORLAUF_MS: f32 = 1.5;
const DQ_PLATZ: usize = MAX_VORLAUF + 4;
/// Kleinster Gain (-60 dB): hält die laufenden Summen exakt (f32-Raster in f64).
const GAIN_MIN: f32 = 1.0 / 1024.0;
/// Innere Marge unter der Decke in dB.
const TP_MARGE_DB: f32 = -0.5;

/// Fassung 2: der feine Detektor. Acht Phasen lassen bei einem Sinus von 0,45 fs höchstens `1 - cos(pi *
/// 0,45 / 8)` = 0,14 dB zwischen zwei Stützstellen; bei 0,25 fs 0,04 dB.
const FEIN_PHASEN: usize = 8;
/// Taps je Phase. Kaiser-gefenstertes Sinc mit Grenze bei fs/2: flach bis rund 0,45 fs; darüber fällt der Kern ab
/// (Übergang rund 0,094 fs breit), und ein Tonstoss bei 0,47 fs wird bis 0,7 dB unterlesen.
const FEIN_TAPS: usize = 32;
const FEIN_BETA: f64 = 4.55;
/// Gruppenlaufzeit des feinen Detektors: Die gesuchte Stelle liegt zwischen den Taps `FEIN_TAPS/2 - 1` und
/// `FEIN_TAPS/2`, also höchstens so viele Frames hinter dem neuesten Sample.
const FEIN_DET_FRAMES: usize = FEIN_TAPS / 2;
/// Innere Marge des feinen Detektors in dB.
const FEIN_MARGE_DB: f32 = -0.15;

/// Modifizierte Besselfunktion erster Art, Ordnung 0 (Reihe), für das Kaiser-Fenster. Nur in `neu`.
fn bessel_i0(x: f64) -> f64 {
    let mut summe = 1.0;
    let mut glied = 1.0;
    let halb = x / 2.0;
    for k in 1..64 {
        glied *= (halb / k as f64) * (halb / k as f64);
        summe += glied;
        if glied < summe * 1e-17 {
            break;
        }
    }
    summe
}

/// Der feine Kern: je Phase `p` (Bruchteil `p / FEIN_PHASEN`, p = 1..P-1) ein gefenstertes Sinc über `FEIN_TAPS`
/// Samples, auf Gleichanteil 1 normiert. Ältestes Sample zuerst. Steuerpfad (in [`TpLimiter::neu`]).
fn fein_kern() -> [[f32; FEIN_TAPS]; FEIN_PHASEN - 1] {
    let halb = FEIN_TAPS as f64 / 2.0;
    let mitte = halb - 1.0;
    let norm = bessel_i0(FEIN_BETA);
    core::array::from_fn(|p| {
        let mu = (p + 1) as f64 / FEIN_PHASEN as f64;
        let mut c = [0.0f64; FEIN_TAPS];
        for (t, wert) in c.iter_mut().enumerate() {
            let x = t as f64 - mitte - mu;
            let sinc = if x == 0.0 {
                1.0
            } else {
                (core::f64::consts::PI * x).sin() / (core::f64::consts::PI * x)
            };
            let w = (x / halb).clamp(-1.0, 1.0);
            *wert = sinc * bessel_i0(FEIN_BETA * (1.0 - w * w).sqrt()) / norm;
        }
        let summe: f64 = c.iter().sum();
        core::array::from_fn(|t| (c[t] / summe) as f32)
    })
}

/// Längen der zwei gleitenden Mittel zum Vorlauf `d` und zur Laufzeit `det` des Detektors (M1 + M2 - 1 = d - det).
fn glaettung(d: usize, det: usize) -> (usize, usize) {
    let m = d.saturating_sub(det).max(2);
    let m1 = (m / 2).max(1);
    (m1, m + 1 - m1)
}

/// Der größte Betrag aller Zwischenphasen beider Seiten; `verlauf` beginnt beim ältesten Sample. Jede Phase summiert in der
/// Reihenfolge der Taps: dieselben Bits wie einzeln gerechnet.
#[inline]
fn hoechste_phase(verlauf: &[[f32; 2]], kern: &[[f32; FEIN_PHASEN]; FEIN_TAPS]) -> f32 {
    let (mut yl, mut yr) = ([0.0f32; FEIN_PHASEN], [0.0f32; FEIN_PHASEN]);
    for (x, je_phase) in verlauf.iter().zip(kern) {
        for ((l, r), &c) in yl.iter_mut().zip(&mut yr).zip(je_phase) {
            *l += x[0] * c;
            *r += x[1] * c;
        }
    }
    let mut hoch = [0.0f32; FEIN_PHASEN];
    for ((h, l), r) in hoch.iter_mut().zip(&yl).zip(&yr) {
        *h = l.abs().max(r.abs());
    }
    let [a, b, c, d, e, f, g, h] = hoch;
    (a.max(b)).max(c.max(d)).max((e.max(f)).max(g.max(h)))
}

/// [`hoechste_phase`] mit acht Phasen je Befehl, Zahl für Zahl dieselbe Rechnung (kein FMA).
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn hoechste_phase_avx2(verlauf: &[[f32; 2]], kern: &[[f32; FEIN_PHASEN]; FEIN_TAPS]) -> f32 {
    use std::arch::x86_64::*;
    let mut y = [_mm256_setzero_ps(); 2];
    for (x, je_phase) in verlauf.iter().zip(kern) {
        // SAFETY: Referenz auf genau acht Werte, ohne Ausrichtungszwang.
        let c = unsafe { _mm256_loadu_ps(je_phase.as_ptr()) };
        for (y, x) in y.iter_mut().zip(x) {
            *y = _mm256_add_ps(*y, _mm256_mul_ps(_mm256_set1_ps(*x), c));
        }
    }
    // Der zweite Wert gilt, wenn einer keine Zahl ist; so bleibt der Größte wie bei `f32::max` eine.
    let ohne_vorzeichen = _mm256_castsi256_ps(_mm256_set1_epi32(0x7fff_ffff));
    let mut hoch = _mm256_setzero_ps();
    for y in y {
        hoch = _mm256_max_ps(_mm256_and_ps(y, ohne_vorzeichen), hoch);
    }
    let vier = _mm_max_ps(
        _mm256_castps256_ps128(hoch),
        _mm256_extractf128_ps::<1>(hoch),
    );
    let zwei = _mm_max_ps(vier, _mm_movehl_ps(vier, vier));
    _mm_cvtss_f32(_mm_max_ss(zwei, _mm_shuffle_ps::<1>(zwei, zwei)))
}

/// Look-ahead-Limiter auf den True Peak: Der Detektor rechnet die vier Interpolationsphasen
/// nach BS.1770 und begrenzt deren Maximum (samt der Samples selbst). Gain-Verlauf:
/// Release-Hülle (programmabhängig) -> gleitendes Minimum über den Vorlauf -> zwei gleitende Mittel.
/// Der Gain ist garantiert unten, bevor die Spitze die Verzögerungsleitung verlässt, und er läuft
/// glatt (S-Rampe) statt linear zu knicken.
#[derive(Debug)]
struct TpLimiter {
    fir: [[f32; TP_TAPS]; 4],
    leitung: [[f32; 2]; MAX_VORLAUF],
    d: usize,
    schreib: usize,
    verlauf: [[f32; 2]; TP_TAPS * 2],
    vpos: usize,
    dq_wert: [f32; DQ_PLATZ],
    dq_zeit: [u64; DQ_PLATZ],
    dq_anfang: usize,
    dq_anzahl: usize,
    zeit: u64,
    fenster: u64,
    b1: [f32; MAX_VORLAUF],
    b1_pos: usize,
    m1: usize,
    s1: f64,
    b2: [f64; MAX_VORLAUF],
    b2_pos: usize,
    m2: usize,
    s2: f64,
    g_schnell: f32,
    g_langsam: f32,
    a_rel_s: f32,
    a_att_l: f32,
    a_rel_l: f32,
    auto: bool,
    schub: Glatt,
    decke: Glatt,
    marge: f32,
    fs: f32,
    gain: f32,
    /// Fassung 2: der feine Detektor statt der vier Phasen nach BS.1770. Aus per Vorgabe; dann rechnet keine der
    /// folgenden Zeilen, und die Kette ist Bit für Bit die von Fassung 1.
    fein: bool,
    /// Je Tap die Beiwerte aller Phasen, die letzte Bahn leer: So laufen die Summen nebeneinander.
    fir_fein: [[f32; FEIN_PHASEN]; FEIN_TAPS],
    verlauf_fein: [[f32; 2]; FEIN_TAPS * 2],
    vpos_fein: usize,
    #[cfg(target_arch = "x86_64")]
    avx2: bool,
}

impl TpLimiter {
    fn neu(fs: f32) -> Self {
        let d = if fs.is_finite() && fs > 0.0 {
            ((fs * VORLAUF_MS / 1000.0).round() as usize).clamp(DET_FRAMES + 4, MAX_VORLAUF)
        } else {
            DET_FRAMES + 4
        };
        let (m1, m2) = glaettung(d, DET_FRAMES);
        let mut limiter = Self {
            fir: core::array::from_fn(|p| core::array::from_fn(|t| TP_FIR[p][t] as f32)),
            leitung: [[0.0; 2]; MAX_VORLAUF],
            d,
            schreib: 0,
            verlauf: [[0.0; 2]; TP_TAPS * 2],
            vpos: 0,
            dq_wert: [1.0; DQ_PLATZ],
            dq_zeit: [0; DQ_PLATZ],
            dq_anfang: 0,
            dq_anzahl: 0,
            zeit: 0,
            fenster: (d + 2) as u64,
            b1: [1.0; MAX_VORLAUF],
            b1_pos: 0,
            m1,
            s1: 0.0,
            b2: [0.0; MAX_VORLAUF],
            b2_pos: 0,
            m2,
            s2: 0.0,
            g_schnell: 1.0,
            g_langsam: 1.0,
            a_rel_s: koeff(fs, 60.0),
            a_att_l: koeff(fs, 150.0),
            a_rel_l: koeff(fs, 900.0),
            auto: true,
            schub: regler(fs, 1.0),
            decke: regler(fs, db_zu_lin(-1.0)),
            marge: db_zu_lin(TP_MARGE_DB),
            fs,
            gain: 1.0,
            fein: false,
            fir_fein: {
                let kern = fein_kern();
                core::array::from_fn(|t| {
                    core::array::from_fn(|p| kern.get(p).map_or(0.0, |k| k[t]))
                })
            },
            verlauf_fein: [[0.0; 2]; FEIN_TAPS * 2],
            vpos_fein: 0,
            #[cfg(target_arch = "x86_64")]
            avx2: std::arch::is_x86_feature_detected!("avx2"),
        };
        limiter.zustand_null();
        limiter
    }

    /// Fassung 2 an oder aus: Detektor, Marge und Glättung wechseln. Der Detektorverlauf und der Gain beginnen
    /// neu; die Verzögerungsleitung bleibt (kein Loch im Signal). Gleicher Wert: nichts.
    fn setze_fein(&mut self, fein: bool) {
        if fein == self.fein {
            return;
        }
        self.fein = fein;
        let (m1, m2) = glaettung(self.d, if fein { FEIN_DET_FRAMES } else { DET_FRAMES });
        self.m1 = m1;
        self.m2 = m2;
        self.marge = db_zu_lin(if fein { FEIN_MARGE_DB } else { TP_MARGE_DB });
        self.detektor_und_gain_null();
    }

    /// Signal- und Gainzustand auf „kein Eingriff“, ohne Allokation und ohne Stapelkopie.
    fn zustand_null(&mut self) {
        self.leitung.fill([0.0; 2]);
        self.schreib = 0;
        self.detektor_und_gain_null();
    }

    /// Detektorverlauf und Gainweg auf „kein Eingriff“; die Verzögerungsleitung bleibt.
    fn detektor_und_gain_null(&mut self) {
        self.verlauf.fill([0.0; 2]);
        self.vpos = 0;
        self.verlauf_fein.fill([0.0; 2]);
        self.vpos_fein = 0;
        self.dq_wert.fill(1.0);
        self.dq_zeit.fill(0);
        self.dq_anfang = 0;
        self.dq_anzahl = 0;
        self.zeit = 0;
        self.b1.fill(1.0);
        self.b1_pos = 0;
        self.s1 = self.m1 as f64;
        self.b2.fill(0.0);
        for x in self.b2.iter_mut().take(self.m2) {
            *x = self.m1 as f64;
        }
        self.b2_pos = 0;
        self.s2 = (self.m1 * self.m2) as f64;
        self.g_schnell = 1.0;
        self.g_langsam = 1.0;
        self.gain = 1.0;
    }

    /// Größter Betrag der Rekonstruktion um das neueste Sample (Samples und vier Phasen).
    #[inline]
    fn truepeak(&mut self, l: f32, r: f32) -> f32 {
        self.verlauf[self.vpos] = [l, r];
        self.verlauf[self.vpos + TP_TAPS] = [l, r];
        let v = &self.verlauf[self.vpos + 1..self.vpos + 1 + TP_TAPS];
        let mut p = l.abs().max(r.abs());
        for phase in &self.fir {
            let (mut yl, mut yr) = (0.0f32, 0.0f32);
            for (x, &c) in v.iter().rev().zip(phase) {
                yl += x[0] * c;
                yr += x[1] * c;
            }
            p = p.max(yl.abs()).max(yr.abs());
        }
        self.vpos += 1;
        if self.vpos == TP_TAPS {
            self.vpos = 0;
        }
        p
    }

    /// Fassung 2: wie [`Self::truepeak`], mit dem feinen Kern (sieben Zwischenphasen zu 32 Taps).
    #[inline]
    fn truepeak_fein(&mut self, l: f32, r: f32) -> f32 {
        self.verlauf_fein[self.vpos_fein] = [l, r];
        self.verlauf_fein[self.vpos_fein + FEIN_TAPS] = [l, r];
        let v = &self.verlauf_fein[self.vpos_fein + 1..self.vpos_fein + 1 + FEIN_TAPS];
        let samples = l.abs().max(r.abs());
        #[cfg(target_arch = "x86_64")]
        let zwischen = if self.avx2 {
            // SAFETY: `avx2` ist nur wahr, wenn `is_x86_feature_detected!` es beim Bau bestätigt hat.
            unsafe { hoechste_phase_avx2(v, &self.fir_fein) }
        } else {
            hoechste_phase(v, &self.fir_fein)
        };
        #[cfg(not(target_arch = "x86_64"))]
        let zwischen = hoechste_phase(v, &self.fir_fein);
        let p = samples.max(zwischen);
        self.vpos_fein += 1;
        if self.vpos_fein == FEIN_TAPS {
            self.vpos_fein = 0;
        }
        p
    }

    /// Gleitendes Minimum über `fenster` Frames (monotone Schlange, fester Platz).
    #[inline]
    fn minimum(&mut self, g: f32) -> f32 {
        while self.dq_anzahl > 0
            && self.zeit.wrapping_sub(self.dq_zeit[self.dq_anfang]) >= self.fenster
        {
            self.dq_anfang = (self.dq_anfang + 1) % DQ_PLATZ;
            self.dq_anzahl -= 1;
        }
        while self.dq_anzahl > 0 {
            let hinten = (self.dq_anfang + self.dq_anzahl - 1) % DQ_PLATZ;
            if self.dq_wert[hinten] < g {
                break;
            }
            self.dq_anzahl -= 1;
        }
        let hinten = (self.dq_anfang + self.dq_anzahl) % DQ_PLATZ;
        self.dq_wert[hinten] = g;
        self.dq_zeit[hinten] = self.zeit;
        self.dq_anzahl += 1;
        self.zeit = self.zeit.wrapping_add(1);
        self.dq_wert[self.dq_anfang]
    }

    /// Die schnelle und die träge Hülle nach einem Frame, der den Gewinn `soll` verlangt: sofort hinunter, exponentiell
    /// zurück; die träge trägt die Dauerlast (programmabhängig), damit der schnelle Anteil klein bleibt.
    #[inline]
    fn huellen_danach(&self, soll: f32) -> (f32, f32) {
        let mut schnell = soll.min(self.g_schnell + (1.0 - self.g_schnell) * self.a_rel_s);
        if 1.0 - schnell < 1e-6 {
            schnell = if soll == 1.0 {
                1.0
            } else {
                schnell.max(soll.min(1.0))
            };
        }
        if !self.auto {
            return (schnell, 1.0);
        }
        let a = if schnell < self.g_langsam {
            self.a_att_l
        } else {
            self.a_rel_l
        };
        let mut langsam = self.g_langsam + (schnell - self.g_langsam) * a;
        if 1.0 - langsam < 1e-6 && schnell == 1.0 {
            langsam = 1.0;
        }
        (schnell, langsam)
    }

    /// Der Gewinn, den die beiden Hüllen verlangen.
    #[inline]
    fn verlangt(&self) -> f32 {
        self.g_schnell.min(self.g_langsam).clamp(GAIN_MIN, 1.0)
    }

    #[inline]
    fn schritt(&mut self, l: f32, r: f32) -> (f32, f32) {
        let schub = self.schub.naechstes();
        let l = if l.is_finite() { l * schub } else { 0.0 };
        let r = if r.is_finite() { r * schub } else { 0.0 };
        let alt = self.leitung[self.schreib];
        self.leitung[self.schreib] = [l, r];
        self.schreib += 1;
        if self.schreib >= self.d {
            self.schreib = 0;
        }
        let spitze = if self.fein {
            self.truepeak_fein(l, r)
        } else {
            self.truepeak(l, r)
        };
        let decke = self.decke.naechstes();
        let grenze = decke * self.marge;
        let soll = if spitze > grenze {
            (grenze / spitze).max(GAIN_MIN)
        } else {
            1.0
        };
        (self.g_schnell, self.g_langsam) = self.huellen_danach(soll);
        let g = self.minimum(self.verlangt());
        // Zwei gleitende Mittel; die Summen sind exakt (f32-Raster in f64), also driftfrei.
        self.s1 += f64::from(g) - f64::from(self.b1[self.b1_pos]);
        self.b1[self.b1_pos] = g;
        self.b1_pos += 1;
        if self.b1_pos >= self.m1 {
            self.b1_pos = 0;
        }
        self.s2 += self.s1 - self.b2[self.b2_pos];
        self.b2[self.b2_pos] = self.s1;
        self.b2_pos += 1;
        if self.b2_pos >= self.m2 {
            self.b2_pos = 0;
        }
        let gain = (self.s2 / (self.m1 * self.m2) as f64) as f32;
        self.gain = gain;
        // Netz: Die Samples selbst liegen nie über der Decke.
        (
            (alt[0] * gain).clamp(-decke, decke),
            (alt[1] * gain).clamp(-decke, decke),
        )
    }

    /// Ein weiterer stiller Frame änderte nichts mehr. Nach einem Zugriff heißt das nicht „der Gewinn ist eins“: Der letzte
    /// Rest des Rückwegs wird weggerundet, bei einer trägen Hülle bis zu zwei Tausendstel darunter.
    fn ruht(&self) -> bool {
        self.huellen_danach(1.0) == (self.g_schnell, self.g_langsam)
            && self.gain == self.verlangt()
            && self.schub.ruht()
            && self.decke.ruht()
            && self.leitung[..self.d].iter().all(|x| *x == [0.0, 0.0])
            && self.verlauf[..TP_TAPS].iter().all(|x| *x == [0.0, 0.0])
            && (!self.fein
                || self.verlauf_fein[..FEIN_TAPS]
                    .iter()
                    .all(|x| *x == [0.0, 0.0]))
    }

    fn leeren(&mut self) {
        self.zustand_null();
        self.schub.einrasten();
        self.decke.einrasten();
    }
}

// ───────────────────────────── Die Kette ─────────────────────────────

/// Die Reglertafel der Summenkette (21 Regler). Schalter: `glue.auto`, `glue.detector` (0 Spitze,
/// 1 RMS) und `limit.auto` gelten ab 0,5 als an.
pub const SUMME_REGLER: [Regler; 21] = [
    Regler {
        kennung: "glue.thresholdDb",
        min: -60.0,
        max: 0.0,
        vorgabe: -18.0,
        einheit: "dB",
    },
    Regler {
        kennung: "glue.ratio",
        min: 1.0,
        max: 20.0,
        vorgabe: 1.0,
        einheit: ":1",
    },
    Regler {
        kennung: "glue.kneeDb",
        min: 0.01,
        max: 24.0,
        vorgabe: 6.0,
        einheit: "dB",
    },
    Regler {
        kennung: "glue.attackMs",
        min: 0.1,
        max: 30.0,
        vorgabe: 30.0,
        einheit: "ms",
    },
    Regler {
        kennung: "glue.releaseMs",
        min: 50.0,
        max: 600.0,
        vorgabe: 150.0,
        einheit: "ms",
    },
    Regler {
        kennung: "glue.auto",
        min: 0.0,
        max: 1.0,
        vorgabe: 0.0,
        einheit: "",
    },
    Regler {
        kennung: "glue.detector",
        min: 0.0,
        max: 1.0,
        vorgabe: 1.0,
        einheit: "",
    },
    Regler {
        kennung: "glue.detectorHpHz",
        min: 10.0,
        max: 500.0,
        vorgabe: 100.0,
        einheit: "Hz",
    },
    Regler {
        kennung: "glue.makeupDb",
        min: -12.0,
        max: 18.0,
        vorgabe: 0.0,
        einheit: "dB",
    },
    Regler {
        kennung: "glue.mix",
        min: 0.0,
        max: 1.0,
        vorgabe: 1.0,
        einheit: "",
    },
    Regler {
        kennung: "sat.driveDb",
        min: 0.0,
        max: 18.0,
        vorgabe: 0.0,
        einheit: "dB",
    },
    Regler {
        kennung: "sat.knee",
        min: 0.0,
        max: 0.95,
        vorgabe: 0.5,
        einheit: "",
    },
    Regler {
        kennung: "sat.trimDb",
        min: -18.0,
        max: 6.0,
        vorgabe: 0.0,
        einheit: "dB",
    },
    Regler {
        kennung: "tilt.lowHz",
        min: 40.0,
        max: 400.0,
        vorgabe: 90.0,
        einheit: "Hz",
    },
    Regler {
        kennung: "tilt.lowDb",
        min: -6.0,
        max: 6.0,
        vorgabe: 0.0,
        einheit: "dB",
    },
    Regler {
        kennung: "tilt.highHz",
        min: 2_000.0,
        max: 16_000.0,
        vorgabe: 9_000.0,
        einheit: "Hz",
    },
    Regler {
        kennung: "tilt.highDb",
        min: -6.0,
        max: 6.0,
        vorgabe: 0.0,
        einheit: "dB",
    },
    Regler {
        kennung: "limit.boostDb",
        min: 0.0,
        max: 18.0,
        vorgabe: 0.0,
        einheit: "dB",
    },
    Regler {
        kennung: "limit.ceilingDbtp",
        min: -6.0,
        max: -0.1,
        vorgabe: -1.0,
        einheit: "dBTP",
    },
    Regler {
        kennung: "limit.releaseMs",
        min: 10.0,
        max: 300.0,
        vorgabe: 60.0,
        einheit: "ms",
    },
    Regler {
        kennung: "limit.auto",
        min: 0.0,
        max: 1.0,
        vorgabe: 1.0,
        einheit: "",
    },
];

/// Preset „Club sauber“ (Profil progpsy): Glue 1–2 dB, wenig Sättigung, Limiter 7 dB Schub.
/// Für house denselben Satz mit `limit.boostDb` 3,5.
pub const SUMME_SAUBER: [(&str, f32); 21] = [
    ("glue.thresholdDb", -16.0),
    ("glue.ratio", 2.0),
    ("glue.kneeDb", 6.0),
    ("glue.attackMs", 30.0),
    ("glue.releaseMs", 150.0),
    ("glue.auto", 1.0),
    ("glue.detector", 1.0),
    ("glue.detectorHpHz", 100.0),
    ("glue.makeupDb", 1.5),
    ("glue.mix", 1.0),
    ("sat.driveDb", 5.0),
    ("sat.knee", 0.6),
    ("sat.trimDb", 0.0),
    ("tilt.lowHz", 90.0),
    ("tilt.lowDb", 0.0),
    ("tilt.highHz", 9_000.0),
    ("tilt.highDb", 1.0),
    ("limit.boostDb", 7.0),
    ("limit.ceilingDbtp", -1.0),
    ("limit.releaseMs", 60.0),
    ("limit.auto", 1.0),
];
/// Preset „Laut und dicht“ (mainstage): Parallelglue 70 %, mehr Sättigung.
pub const SUMME_DICHT: [(&str, f32); 21] = [
    ("glue.thresholdDb", -20.0),
    ("glue.ratio", 3.0),
    ("glue.kneeDb", 8.0),
    ("glue.attackMs", 20.0),
    ("glue.releaseMs", 120.0),
    ("glue.auto", 1.0),
    ("glue.detector", 1.0),
    ("glue.detectorHpHz", 110.0),
    ("glue.makeupDb", 3.0),
    ("glue.mix", 0.7),
    ("sat.driveDb", 8.0),
    ("sat.knee", 0.5),
    ("sat.trimDb", 0.0),
    ("tilt.lowHz", 90.0),
    ("tilt.lowDb", 0.5),
    ("tilt.highHz", 9_000.0),
    ("tilt.highDb", 1.5),
    ("limit.boostDb", 4.0),
    ("limit.ceilingDbtp", -1.0),
    ("limit.releaseMs", 50.0),
    ("limit.auto", 1.0),
];
/// Preset „Hart“ (hardtechno): Sättigung trägt, Limiter arbeitet 5 dB.
pub const SUMME_HART: [(&str, f32); 21] = [
    ("glue.thresholdDb", -18.0),
    ("glue.ratio", 3.0),
    ("glue.kneeDb", 4.0),
    ("glue.attackMs", 15.0),
    ("glue.releaseMs", 120.0),
    ("glue.auto", 1.0),
    ("glue.detector", 1.0),
    ("glue.detectorHpHz", 120.0),
    ("glue.makeupDb", 3.0),
    ("glue.mix", 0.6),
    ("sat.driveDb", 10.0),
    ("sat.knee", 0.7),
    ("sat.trimDb", 0.0),
    ("tilt.lowHz", 80.0),
    ("tilt.lowDb", 1.0),
    ("tilt.highHz", 8_000.0),
    ("tilt.highDb", 1.5),
    ("limit.boostDb", 5.0),
    ("limit.ceilingDbtp", -1.0),
    ("limit.releaseMs", 40.0),
    ("limit.auto", 1.0),
];

/// Die Summenkette. `aktiv == false` (Vorgabe) reicht den Eingang bitgleich und ohne Verzögerung durch.
#[derive(Debug)]
pub struct Summenkette {
    glue: Glue,
    saettigung: Saettigung,
    neigung: Neigung,
    limiter: TpLimiter,
    /// Die Kette rechnet: an, im Vorlauf oder in einer Überblendung.
    aktiv: bool,
    /// Der Zustand, auf den die Überblendung gerade zuläuft. Gleich [`Self::an_wunsch`], außer während eines
    /// Fassungswechsels: Dann blendet die Kette erst aus (`an == false`), wechselt den Detektor und blendet wieder ein.
    an: bool,
    /// Der von außen gewünschte Zustand (`setze_aktiv`).
    an_wunsch: bool,
    fein_soll: Option<bool>,
    /// Einschalten im Lauf: So viele Frames rechnet die Kette noch warm (ihre Latenz), während der trockene Weg
    /// allein klingt; danach beginnt die Überblendung.
    vorlauf: u32,
    /// Laufende Überblendung zwischen trockenem Weg und Kette: Restframes, 0 heisst keine.
    blende: u32,
    /// Länge der Überblendung in Frames ([`WECHSEL_MS`]).
    blende_n: u32,
    /// Seit so vielen Frames ist der Eingang still (sättigt; eine frische Kette hat nie Ton gehört).
    stille: u32,
    sauber: usize,
}

impl Summenkette {
    /// Aus, mit den Vorgaben der Tafel.
    pub fn neu(abtastrate: f32) -> Self {
        Self {
            glue: Glue::neu(abtastrate),
            saettigung: Saettigung::neu(abtastrate),
            neigung: Neigung::neu(abtastrate),
            limiter: TpLimiter::neu(abtastrate),
            aktiv: false,
            an: false,
            an_wunsch: false,
            fein_soll: None,
            vorlauf: 0,
            blende: 0,
            blende_n: (abtastrate.max(1.0) * WECHSEL_MS * 0.001).round().max(1.0) as u32,
            stille: u32::MAX,
            sauber: 0,
        }
    }

    /// Die Fassung der Summe. Den Grundpegel vor die Kette setzt der Sequenzer selbst (`busse_schliessen`).
    /// Andere Werte gelten als 1.
    pub fn setze_fassung(&mut self, fassung: u8) {
        let fein = fassung == 2;
        self.fein_soll = (fein != self.limiter.fein).then_some(fein);
        self.steuere();
    }

    /// Die wirksame Fassung, 1 oder 2. Während eines laufenden Wechsels noch die alte: Sie wechselt nur, wenn die
    /// Kette nicht klingt.
    #[inline]
    pub fn fassung(&self) -> u8 {
        if self.limiter.fein { 2 } else { 1 }
    }

    /// Führt Wunsch und wartende Fassung zusammen: Fassung tauschen, wenn die Kette nicht klingt; sonst erst
    /// ausblenden. Steuerpfad und Callback (aus `schritt` am Ende einer Ausblendung); nur Zuweisungen und das Leeren
    /// fester Felder.
    fn steuere(&mut self) {
        if let Some(fein) = self.fein_soll
            && self.ruht()
        {
            self.limiter.setze_fein(fein);
            self.fein_soll = None;
        }
        self.schalte(self.an_wunsch && self.fein_soll.is_none());
        if let Some(fein) = self.fein_soll
            && !self.aktiv
        {
            self.limiter.setze_fein(fein);
            self.fein_soll = None;
            self.schalte(self.an_wunsch);
        }
    }

    /// Einschalten rechnet die Kette erst über ihre Latenz warm, während der trockene Weg klingt, und blendet dann in
    /// [`WECHSEL_MS`] mit einer S-Kurve vom trockenen Weg auf sie über; Ausschalten blendet zurück und leert die Kette
    /// danach. Während der Überblendung liegen beide Wege um die Latenz versetzt übereinander (kurz ein Kammfilter,
    /// kein Sprung). Ein Gegenbefehl während der Überblendung kehrt sie von ihrem Gewicht aus um.
    pub fn setze_aktiv(&mut self, an: bool) {
        self.an_wunsch = an;
        self.steuere();
    }

    /// Die Überblendung zwischen trockenem Weg und Kette auf `an` hin (der Körper von [`Self::setze_aktiv`]).
    fn schalte(&mut self, an: bool) {
        if an == self.an {
            return;
        }
        self.an = an;
        if an {
            if self.aktiv {
                self.blende = self.blende_n - self.blende;
            } else {
                self.leeren_innen();
                if self.stille < self.latenz() {
                    self.vorlauf = self.latenz();
                    self.blende = self.blende_n;
                }
            }
        } else if self.vorlauf > 0 || self.kette_ruht() {
            // Noch im Vorlauf klingt allein der trockene Weg; eine ruhende Kette klingt nicht: sofort aus.
            self.leeren_innen();
        } else {
            self.blende = self.blende_n - self.blende;
            if self.blende == 0 {
                self.leeren_innen();
            }
        }
    }

    /// Verzögerung der aktiven Kette in Frames: 4x-FIR und Vorlauf des Limiters.
    fn latenz(&self) -> u32 {
        (OS_LATENZ + self.limiter.d) as u32
    }

    /// Alle vier Stufen ohne Zustand und ohne Rampe.
    fn kette_ruht(&self) -> bool {
        self.glue.ruht() && self.saettigung.ruht() && self.neigung.ruht() && self.limiter.ruht()
    }

    /// Um so viele Frames klingt die Summe gerade später als ihr Eingang: 4x-FIR (64) und Vorlauf des Limiters (1,5 ms). Null,
    /// solange die Kette aus ist oder erst warm rechnet. Danach richtet sich ein Deck, das am Stück hängt; der Offline-Render
    /// gleicht sie nicht aus.
    #[inline]
    pub fn latenz_frames(&self) -> usize {
        if self.aktiv && self.vorlauf == 0 {
            self.latenz() as usize
        } else {
            0
        }
    }

    /// Stellt einen Regler der [`SUMME_REGLER`]-Tafel. `false` bei unbekannter Kennung oder ohne
    /// Wert. Echtzeitfest, aber mit `sin`/`powf` bei Hochpass und Regalen: einmal je Reglerwechsel.
    pub fn setze(&mut self, kennung: &str, wert: f32) -> bool {
        if !wert.is_finite() {
            return false;
        }
        let g = &mut self.glue;
        match kennung {
            "glue.thresholdDb" => g.schwelle.setze(wert.clamp(-60.0, 0.0)),
            "glue.ratio" => g.steigung.setze(1.0 - 1.0 / wert.clamp(1.0, 20.0)),
            "glue.kneeDb" => g.knie.setze(wert.clamp(0.01, 24.0)),
            "glue.attackMs" => g.a_att = koeff(g.fs, wert.clamp(0.1, 30.0)),
            "glue.releaseMs" => g.a_rel = koeff(g.fs, wert.clamp(50.0, 600.0)),
            "glue.auto" => g.auto = wert >= 0.5,
            "glue.detector" => {
                g.rms_modus = wert >= 0.5;
                // Die Leistung zieht nur der Effektivwert nach. Stehen gelassen hielte sie die Kette für immer wach.
                if !g.rms_modus {
                    g.leistung = 0.0;
                }
            }
            "glue.detectorHpHz" => g.setze_detektor_hp(wert.clamp(10.0, 500.0)),
            "glue.makeupDb" => g.makeup.setze(db_zu_lin(wert.clamp(-12.0, 18.0))),
            "glue.mix" => g.mix.setze(wert.clamp(0.0, 1.0)),
            "sat.driveDb" => self
                .saettigung
                .drive
                .setze(db_zu_lin(wert.clamp(0.0, 18.0))),
            "sat.knee" => self.saettigung.knie.setze(wert.clamp(0.0, 0.95)),
            "sat.trimDb" => self
                .saettigung
                .ausgleich
                .setze(db_zu_lin(wert.clamp(-18.0, 6.0))),
            "tilt.lowHz" => self.neigung.ziel[0] = f64::from(wert.clamp(40.0, 400.0)),
            "tilt.lowDb" => self.neigung.ziel[1] = f64::from(wert.clamp(-6.0, 6.0)),
            "tilt.highHz" => self.neigung.ziel[2] = f64::from(wert.clamp(2_000.0, 16_000.0)),
            "tilt.highDb" => self.neigung.ziel[3] = f64::from(wert.clamp(-6.0, 6.0)),
            "limit.boostDb" => self.limiter.schub.setze(db_zu_lin(wert.clamp(0.0, 18.0))),
            "limit.ceilingDbtp" => self.limiter.decke.setze(db_zu_lin(wert.clamp(-6.0, -0.1))),
            "limit.releaseMs" => {
                self.limiter.a_rel_s = koeff(self.limiter.fs, wert.clamp(10.0, 300.0))
            }
            "limit.auto" => self.limiter.auto = wert >= 0.5,
            _ => return false,
        }
        true
    }

    /// Legt ein Preset an (gleitet, wenn die Kette läuft). Gibt die Zahl unbekannter Kennungen.
    pub fn preset(&mut self, werte: &[(&str, f32)]) -> usize {
        werte.iter().filter(|(k, w)| !self.setze(k, *w)).count()
    }

    /// Ein Frame der Sequenzersumme.
    #[inline]
    pub fn schritt(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        // Ob der Eingang still ist, zählt immer mit: Danach entscheidet `setze_aktiv`, ob es sofort schalten darf.
        if links.abs() < STILLE && rechts.abs() < STILLE {
            self.stille = self.stille.saturating_add(1);
        } else {
            self.stille = 0;
        }
        if !self.aktiv {
            return (links, rechts);
        }
        let (l, r) = self.glue.schritt(links, rechts);
        let (l, r) = self.saettigung.schritt(l, r);
        let (l, r) = self.neigung.schritt(l, r);
        let aus = self.limiter.schritt(l, r);
        self.sauber += 1;
        if self.sauber >= SAUBER_ALLE {
            self.sauber = 0;
            self.saeubere();
        }
        if self.vorlauf > 0 {
            self.vorlauf -= 1;
            return (links, rechts);
        }
        if self.blende == 0 {
            return aus;
        }
        // S-Kurve über die Überblendung; `w` ist das Gewicht der Kette.
        let p = 1.0 - self.blende as f32 / self.blende_n as f32;
        let s = p * p * (3.0 - 2.0 * p);
        let w = if self.an { s } else { 1.0 - s };
        self.blende -= 1;
        if self.blende == 0 && !self.an {
            self.leeren_innen();
            // Ende der Ausblendung eines Fassungswechsels: Fassung tauschen, warm rechnen, wieder einblenden.
            if self.fein_soll.is_some() {
                self.steuere();
            }
        }
        (links + (aus.0 - links) * w, rechts + (aus.1 - rechts) * w)
    }

    /// Aus, oder aktiv ohne Zustand, ohne Rampe und ohne laufenden Wechsel.
    pub fn ruht(&self) -> bool {
        !self.aktiv || (self.vorlauf == 0 && self.blende == 0 && self.kette_ruht())
    }

    /// Die Kette säubert sich alle 256 Frames selbst; der Aufruf je Block ist erlaubt und billig.
    pub fn saeubere(&mut self) {
        self.glue.saeubere();
        self.neigung.saeubere();
    }

    /// Zustand null, Rampen am Ziel, ohne Allokation. Ein laufender Wechsel ist danach vollzogen, auch ein wartender
    /// Fassungswechsel. Nur Tests: Die Engine leert die Kette ausschließlich über die Überblendung (`leeren_innen`).
    #[cfg(test)]
    pub fn leeren(&mut self) {
        if let Some(fein) = self.fein_soll.take() {
            self.limiter.setze_fein(fein);
        }
        self.an = self.an_wunsch;
        self.leeren_innen();
    }

    /// `leeren` ohne den Fassungswechsel: Die Überblendung leert hiermit mitten in einem Wechsel.
    fn leeren_innen(&mut self) {
        self.glue.leeren();
        self.saettigung.leeren();
        self.neigung.leeren();
        self.limiter.leeren();
        self.sauber = 0;
        self.vorlauf = 0;
        self.blende = 0;
        self.aktiv = self.an;
    }

    /// Messabgriff: Reduktion des Glue in dB (>= 0) und Gain des Limiters (1 = kein Eingriff).
    #[allow(
        dead_code,
        reason = "Abgriff nur für Tests; keine Anzeige liest die Reduktion"
    )]
    pub fn abgriff(&self) -> (f32, f32) {
        (self.glue.reduktion_db, self.limiter.gain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Wer den Kleber mitten im Ton vom Effektivwert auf die Spitze stellt, hält die Engine danach nicht wach: Nach einer
    /// Minute Stille ruht die Kette. Kontrolle: Direkt nach dem Ton ruht sie nicht.
    #[test]
    fn auch_mit_spitzendetektor_kommt_die_kette_zur_ruhe() {
        const RATE: u32 = 48_000;
        let mut kette = Summenkette::neu(RATE as f32);
        kette.setze_aktiv(true);
        kette.setze("glue.detector", 1.0);
        for n in 0..RATE {
            let x = 0.5 * (n as f32 * 0.03).sin();
            kette.schritt(x, x);
        }
        assert!(!kette.ruht());
        kette.setze("glue.detector", 0.0);
        for n in 0..60 * RATE {
            kette.schritt(0.0, 0.0);
            if n % 512 == 0 {
                kette.saeubere();
                if kette.ruht() {
                    return;
                }
            }
        }
        panic!("nach einer Minute Stille rechnet die Kette noch");
    }

    /// Der feine Detektor gibt nebeneinander dieselben Bits wie Phase für Phase: Jede Phase summiert in derselben
    /// Reihenfolge wie einzeln. Kontrolle: Um einen Tap verschoben stimmt fast kein Frame mehr.
    #[test]
    fn der_feine_detektor_gibt_nebeneinander_dieselben_bits() {
        let kern = fein_kern();
        let mut limiter = TpLimiter::neu(48_000.0);
        let mut verlauf = vec![[0.0f32; 2]; FEIN_TAPS];
        let (mut z, mut anders) = (1u32, 0);
        for n in 0..5_000 {
            let mut wert = || {
                z ^= z << 13;
                z ^= z >> 17;
                z ^= z << 5;
                (z as f32 / u32::MAX as f32 - 0.5) * 3.0
            };
            let (l, r) = (wert(), wert());
            verlauf.rotate_left(1);
            verlauf[FEIN_TAPS - 1] = [l, r];
            let spitze = |versatz: usize| {
                kern.iter().fold(l.abs().max(r.abs()), |p, phase| {
                    let (mut yl, mut yr) = (0.0f32, 0.0f32);
                    for (t, x) in verlauf.iter().enumerate() {
                        let c = phase[(t + versatz) % FEIN_TAPS];
                        yl += x[0] * c;
                        yr += x[1] * c;
                    }
                    p.max(yl.abs()).max(yr.abs())
                })
            };
            let ist = limiter.truepeak_fein(l, r);
            assert_eq!(ist.to_bits(), spitze(0).to_bits(), "Frame {n}");
            let v = &limiter.verlauf_fein[limiter.vpos_fein..][..FEIN_TAPS];
            let schmal = hoechste_phase(v, &limiter.fir_fein).max(l.abs().max(r.abs()));
            assert_eq!(schmal.to_bits(), ist.to_bits(), "Frame {n}, ohne AVX2");
            anders += u32::from(ist.to_bits() != spitze(1).to_bits());
        }
        assert!(anders > 1_000, "Kontrolle: {anders}");
    }
}
