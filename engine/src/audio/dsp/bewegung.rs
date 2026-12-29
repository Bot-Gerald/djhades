//! Bewegung: Chorus, Ensemble, Phaser, Flanger und Schweben als ein Vollsignal-Insert der Effektfolge — in der
//! Oberfläche „Bewegung“, im Projekt `movement`. Er mischt selbst (wie die Verzerrerkette).
//!
//! Am Anfang des Signalwegs steht eine Weiche bei 120 Hz (Linkwitz-Riley 4. Ordnung; tief + hoch = Allpass).

use core::f32::consts::{FRAC_1_SQRT_2, PI, SQRT_2};
use std::sync::OnceLock;

use super::Glaetter;
use super::mixkern::beschrieben;
use crate::projekt::effekt_parameter::{BewegungsEffektModus, BewegungsEffektParameter};

/// Unter dieser Frequenz bewegt sich nichts.
const TRENN_HZ: f32 = 120.0;
/// Kontrolltakt der Koeffizienten, der Säuberung und der Ruheprüfung.
const KONTROLLTAKT: u32 = 16;
/// Was leiser in eine Leitung ginge (−180 dB), ist Stille.
pub(super) const WINZIG: f32 = 1.0e-9;
/// Unter diesem Betrag gilt ein Filterzustand als ausgeklungen (weit über den subnormalen Zahlen).
const RUHE: f32 = 1.0e-12;
/// Kein Audiosignal ist so gross; darüber (und bei NaN) gilt der Eingang als Stille.
pub(super) const GROSS: f32 = 1.0e6;
/// Zeitkonstante der Regler.
const TAU_MS: f32 = 12.0;
/// Tiefe und Breite verschieben Laufzeiten; langsamer gleitend bleibt ihr Tonhöhenhub klein.
const TAU_LAUFZEIT_MS: f32 = 45.0;

/// Chorus: mittlere Verzögerung und Hub, dazu das Verhältnis der zweiten zur ersten Schwingung (0,863 zu 0,513 Hz).
const CHORUS_MITTE_S: f32 = 0.003_505;
const CHORUS_HUB_S: f32 = 0.001_845;
const CHORUS_ZWEITE: f64 = 0.863 / 0.513;
/// Ensemble: Mitte, langsamer und schneller Hub, Verhältnis der schnellen zur langsamen Schwingung (6,57 zu 0,75 Hz).
const ENSEMBLE_MITTE_S: f32 = 0.004_6;
const ENSEMBLE_HUB_S: f32 = 0.003_0;
const ENSEMBLE_HUB_SCHNELL_S: f32 = 0.000_30;
const ENSEMBLE_SCHNELL: f64 = 6.57 / 0.75;
/// Schneller schwingt die zweite Schwingung nie: Darüber wird aus dem Vibrato eine Rauheit.
const ZWEITE_MAX_HZ: f64 = 8.0;
/// Flanger: So weit steht das Trockene hinten, und so nah kommt die Nassleitung an den Eingang.
const FLANGER_NULL_S: f32 = 0.002;
const FLANGER_MIN_FRAMES: f32 = 5.0;
/// Phaser: Mitte der Fahrt und Oktaven nach jeder Seite.
const PHASER_MITTE_HZ: f32 = 1_000.0;
const PHASER_OKTAVEN: f32 = 2.0;
/// Die meisten Stufen des Phasers.
const STUFEN_MAX: usize = 12;
/// Grösste Rückkopplung bei „Farbe“ ±1.
const RUECKKOPPLUNG_MAX: f32 = 0.88;
/// Der Anteil der Dreiecksflanke, über den die Spitze rund wird.
const RUNDUNG: f32 = 0.3;

// ------------------------------------------------------------------------------------------------ Interpolation

pub(super) const TAPS: usize = 8;
pub(super) const PHASEN: usize = 256;
pub(super) type Stuetzen = [f32; TAPS];

/// Die Stützgewichte je 1/256 Frame: kleinster quadratischer Fehler gegen die ideale Verzögerung im Band bis
/// 0,34 · Abtastrate (16,3 kHz bei 48 kHz), gewichtet wie Musik (nach oben fallend, Ecke 2,5 kHz) und mit der Summe 1
/// als Nebenbedingung. Einmal je Prozess im Steuerpfad gerechnet (wenige Millisekunden).
#[allow(
    clippy::needless_range_loop,
    reason = "Dreiecksmatrizen: Zeile und Spalte laufen gemeinsam"
)]
pub(super) fn kern() -> &'static [Stuetzen; PHASEN + 1] {
    static KERN: OnceLock<Box<[Stuetzen; PHASEN + 1]>> = OnceLock::new();
    KERN.get_or_init(|| {
        const PUNKTE: usize = 128;
        const BAND: f64 = 0.34;
        const ECKE: f64 = 2_500.0 / 48_000.0;
        let punkt = |i: usize| {
            let f = BAND * (i as f64 + 0.5) / PUNKTE as f64;
            let fall = 1.0 + (f / ECKE).powi(2);
            (2.0 * std::f64::consts::PI * f, 1.0 / (fall * fall))
        };
        let s = |x: f64| -> f64 { (0..PUNKTE).map(punkt).map(|(w, g)| g * (w * x).cos()).sum() };
        // Normalgleichungen (für jede Stelle dieselbe Matrix), Cholesky.
        let mut l = [[0.0f64; TAPS]; TAPS];
        for i in 0..TAPS {
            for j in 0..=i {
                let mut summe = s(i as f64 - j as f64) + if i == j { 1.0e-11 } else { 0.0 };
                for k in 0..j {
                    summe -= l[i][k] * l[j][k];
                }
                l[i][j] = if i == j {
                    summe.sqrt()
                } else {
                    summe / l[j][j]
                };
            }
        }
        let loese = |rechts: [f64; TAPS]| {
            let mut c = rechts;
            for i in 0..TAPS {
                for k in 0..i {
                    c[i] -= l[i][k] * c[k];
                }
                c[i] /= l[i][i];
            }
            for i in (0..TAPS).rev() {
                for k in i + 1..TAPS {
                    c[i] -= l[k][i] * c[k];
                }
                c[i] /= l[i][i];
            }
            c
        };
        let eins = loese([1.0; TAPS]);
        let gewicht: f64 = eins.iter().sum();
        let mut tafel = Box::new([[0.0f32; TAPS]; PHASEN + 1]);
        for (p, zeile) in tafel.iter_mut().enumerate() {
            // Die gesuchte Stelle liegt `bruch` vor Stütze 4.
            let ort = 4.0 - p as f64 / PHASEN as f64;
            let c = loese(std::array::from_fn(|i| s(i as f64 - ort)));
            let rest = (1.0 - c.iter().sum::<f64>()) / gewicht;
            for (ziel, (wert, e)) in zeile.iter_mut().zip(c.iter().zip(eins)) {
                *ziel = (wert + rest * e) as f32;
            }
        }
        tafel
    })
}

/// Zwei Seiten, je ein Ring. Die ersten [`TAPS`] Plätze stehen hinten noch einmal, damit jedes Fenster am Stück liegt.
#[derive(Debug)]
struct Leitung {
    ring: [Box<[f32]>; 2],
    maske: usize,
    /// Der nächste Schreibplatz.
    kopf: usize,
}

impl Leitung {
    fn neu(frames: usize) -> Self {
        let laenge = (frames + 2 * TAPS).next_power_of_two();
        let ring = || beschrieben(laenge + TAPS, 0.0f32).into_boxed_slice();
        Self {
            ring: [ring(), ring()],
            maske: laenge - 1,
            kopf: 0,
        }
    }

    #[inline]
    fn schreibe(&mut self, x: [f32; 2]) {
        let platz = self.kopf & self.maske;
        for (ring, wert) in self.ring.iter_mut().zip(x) {
            if let Some(z) = ring.get_mut(platz) {
                *z = wert;
            }
            if platz < TAPS
                && let Some(z) = ring.get_mut(self.maske + 1 + platz)
            {
                *z = wert;
            }
        }
        self.kopf = (platz + 1) & self.maske;
    }

    /// Der Wert `verzug` Frames hinter dem zuletzt geschriebenen (mindestens 3).
    #[inline]
    #[allow(
        clippy::needless_range_loop,
        reason = "vier Spuren über drei gleich lange Felder"
    )]
    fn lies(&self, kern: &[Stuetzen; PHASEN + 1], seite: usize, verzug: f32) -> f32 {
        let ganz = verzug as usize;
        let stelle = (verzug - ganz as f32) * PHASEN as f32;
        let p = (stelle as usize).min(PHASEN - 1);
        let t = stelle - p as f32;
        let anfang = self.kopf.wrapping_sub(ganz + 5) & self.maske;
        let fenster = self
            .ring
            .get(seite)
            .and_then(|r| r.get(anfang..anfang + TAPS))
            .and_then(|f| <&[f32; TAPS]>::try_from(f).ok());
        let (Some(x), Some(a), Some(b)) = (fenster, kern.get(p), kern.get(p + 1)) else {
            return 0.0;
        };
        let mut s = [0.0f32; 4];
        for i in 0..4 {
            s[i] = (a[i] + t * (b[i] - a[i])) * x[i]
                + (a[i + 4] + t * (b[i + 4] - a[i + 4])) * x[i + 4];
        }
        (s[0] + s[2]) + (s[1] + s[3])
    }
}

// ------------------------------------------------------------------------------------------------ Schwingungen

const VIERTEL: u32 = 1 << 30;
const JE_HALBE: f32 = 1.0 / 2_147_483_648.0;

/// Dreieck mit runden Spitzen: beginnt bei 0, steigt, stetig samt Steigung, Scheitel ±1.
#[inline]
fn dreieck(phase: u32) -> f32 {
    let s = phase.wrapping_sub(VIERTEL) as i32 as f32 * JE_HALBE;
    let t = 1.0 - 2.0 * s.abs();
    let a = t.abs();
    let ueber = a - (1.0 - RUNDUNG);
    let rund = if ueber > 0.0 {
        a - ueber * ueber * (0.5 / RUNDUNG)
    } else {
        a
    };
    (rund * (1.0 / (1.0 - 0.5 * RUNDUNG))).copysign(t)
}

/// `sin(2π u)` für `|u| ≤ ¼` (Fehler unter 4·10⁻⁶).
#[inline]
fn sinus_viertel(u: f32) -> f32 {
    let z = u * u;
    u * (6.283_185_5 + z * (-41.341_7 + z * (81.605_25 + z * (-76.705_86 + z * 42.058_69))))
}

/// `sin(2π · phase)`.
#[inline]
pub(super) fn sinus(phase: u32) -> f32 {
    let u = phase as i32 as f32 * (0.5 * JE_HALBE);
    sinus_viertel(if u > 0.25 {
        0.5 - u
    } else if u < -0.25 {
        -0.5 - u
    } else {
        u
    })
}

/// Die Form des Schwebens, −1 (laut) bis 1 (leise), am Beginn der Periode am lautesten. `farbe` 0: Sinus; über 0 wird
/// sie zur Stufe mit weichen Kanten; unter 0 fällt sie langsam und kommt schnell zurück (gezupft).
#[inline]
fn schwebeform(phase: u32, farbe: f32) -> f32 {
    if farbe >= 0.0 {
        let s = -sinus(phase.wrapping_add(VIERTEL));
        let k = 12.0 * farbe * farbe;
        s * (1.0 + k) / (1.0 + k * s.abs())
    } else {
        let u = phase as f32 * (0.5 * JE_HALBE);
        // Der Anteil des Anstiegs: die Hälfte beim Sinus, vier Hundertstel ganz links.
        let auf = 0.5 + 0.46 * farbe;
        let v = if u < 1.0 - auf {
            0.5 * u / (1.0 - auf)
        } else {
            0.5 + 0.5 * (u - (1.0 - auf)) / auf
        };
        // −cos(2π v), v in 0…1.
        let w = v - 0.5;
        sinus_viertel(0.25 - w.abs())
    }
}

// ------------------------------------------------------------------------------------------------ Filter

/// Butterworth 2. Ordnung als zustandsvariables Filter (trapezförmig integriert).
#[derive(Debug, Clone, Copy)]
pub(super) struct Zweipol {
    a1: f32,
    a2: f32,
    a3: f32,
}

impl Zweipol {
    pub(super) fn neu(rate: f32, hz: f32) -> Self {
        let g = (PI * (hz / rate).clamp(1.0e-5, 0.47)).tan();
        let a1 = 1.0 / (1.0 + g * (g + SQRT_2));
        Self {
            a1,
            a2: g * a1,
            a3: g * g * a1,
        }
    }

    /// Band- und Tiefpassausgang je Seite.
    #[inline(always)]
    #[allow(
        clippy::needless_range_loop,
        reason = "beide Seiten über gleich lange Felder"
    )]
    pub(super) fn schritt(&self, z: &mut [[f32; 2]; 2], x: [f32; 2]) -> ([f32; 2], [f32; 2]) {
        let mut band = [0.0; 2];
        let mut tief = [0.0; 2];
        for c in 0..2 {
            let v3 = x[c] - z[1][c];
            let v1 = self.a1 * z[0][c] + self.a2 * v3;
            let v2 = z[1][c] + self.a2 * z[0][c] + self.a3 * v3;
            z[0][c] = 2.0 * v1 - z[0][c];
            z[1][c] = 2.0 * v2 - z[1][c];
            band[c] = v1;
            tief[c] = v2;
        }
        (band, tief)
    }
}

/// Ausgeklungene (und nicht endliche) Zustände auf null; wahr, wenn danach alle null sind.
#[inline]
pub(super) fn raeume<const B: usize>(zustaende: &mut [[f32; B]]) -> bool {
    let mut leer = true;
    for z in zustaende.iter_mut().flatten() {
        // Verneint verglichen fällt auch NaN hierher.
        if !(z.abs() >= RUHE && z.abs() < GROSS) {
            *z = 0.0;
        } else {
            leer = false;
        }
    }
    leer
}

/// Ein Wert für die Leitung: Stille und Unsinn werden null.
#[inline]
pub(super) fn rein(x: f32) -> f32 {
    if x.abs() > WINZIG && x.abs() < GROSS {
        x
    } else {
        0.0
    }
}

/// Bändigt die Rückkopplung des Flangers: bis ±1 Bit für Bit der Eingang, darüber weich gegen ±2.
#[inline]
fn zaehme(x: f32) -> f32 {
    let a = x.abs();
    if a <= 1.0 {
        x
    } else {
        let t = a - 1.0;
        (1.0 + t / (1.0 + t)).copysign(x)
    }
}

// ------------------------------------------------------------------------------------------------ Der Effekt

/// Der Effekt einer Spur. Rund 3 KB Zustand samt Ringen, gebaut im Steuerpfad.
#[derive(Debug)]
pub(crate) struct Bewegung {
    art: BewegungsEffektModus,
    stufen: usize,
    rate: f32,
    kern: &'static [Stuetzen; PHASEN + 1],

    // Schwingung
    bpm: f64,
    rate_hz: f64,
    rate_schlaege: f64,
    phase: [u32; 2],
    schritt: [u32; 2],
    /// Verhältnis der zweiten Schwingung zur ersten.
    zweite: f64,
    /// Was von einer Verschiebung der Taktlage noch nachzuziehen ist (klingt weich aus).
    versatz: [i32; 2],

    // Regler
    tiefe: Glaetter,
    breite: Glaetter,
    farbe: Glaetter,
    trocken: Glaetter,
    nass: Glaetter,

    // Weiche
    weiche: Zweipol,
    weiche_z: [[[f32; 2]; 2]; 2],

    // Leitungen
    leitung: Leitung,
    /// Nur der Flanger: tief und hoch je Seite, um [`FLANGER_NULL_S`] verzögert.
    trocken_ring: Box<[[f32; 4]]>,
    trocken_kopf: usize,
    mitte: f32,
    hub: f32,
    hub_schnell: f32,
    /// Tiefpass im Nassweg (Chorus, Ensemble); „Farbe“ stellt ihn.
    ton: Zweipol,
    ton_z: [[f32; 2]; 2],
    /// Der Versatz der rechten Seite des Ensembles als Drehung (Kosinus, Sinus).
    drehung: [f32; 2],
    /// Für welche Farbe und Breite Ton, Rückkopplung und Drehung stehen.
    farbe_gestellt: f32,
    breite_gestellt: f32,

    // Phaser
    allpass: [[f32; 2]; STUFEN_MAX],
    g: [f32; 2],
    g_schritt: [f32; 2],

    // Rückkopplung und ihr Pegelausgleich (Phaser, Flanger)
    rueck: f32,
    ausgleich: f32,

    takt: u32,
    still: usize,
    leer: bool,
}

impl Bewegung {
    /// Legt alles an (die einzige Stelle mit Allokation). `mischung` ist der Mix des Effekts, `bpm` das Tempo.
    pub(crate) fn neu(rate: u32, bpm: f64, mischung: f64, p: &BewegungsEffektParameter) -> Self {
        let fs = (rate as f32).max(8_000.0);
        let (mitte, hub, schnell, zweite) = match p.mode {
            BewegungsEffektModus::Ensemble => (
                ENSEMBLE_MITTE_S * fs,
                ENSEMBLE_HUB_S * fs,
                ENSEMBLE_HUB_SCHNELL_S * fs,
                ENSEMBLE_SCHNELL,
            ),
            BewegungsEffektModus::Flanger => {
                let null = (FLANGER_NULL_S * fs).round();
                (null, null - FLANGER_MIN_FRAMES, 0.0, 1.0)
            }
            _ => (CHORUS_MITTE_S * fs, CHORUS_HUB_S * fs, 0.0, CHORUS_ZWEITE),
        };
        let hat_leitung = !matches!(
            p.mode,
            BewegungsEffektModus::Phaser | BewegungsEffektModus::Tremolo
        );
        let frames = if hat_leitung {
            (mitte + hub + schnell).ceil() as usize + TAPS
        } else {
            0
        };
        let trocken_ring = if p.mode == BewegungsEffektModus::Flanger {
            vec![[0.0f32; 4]; (mitte as usize).max(1)].into_boxed_slice()
        } else {
            Box::default()
        };
        let farbe = p.color.clamp(-1.0, 1.0) as f32;
        let breite = p.width.clamp(0.0, 1.0) as f32;
        let mut s = Self {
            art: p.mode,
            stufen: usize::from(p.stages).clamp(1, STUFEN_MAX),
            rate: fs,
            kern: kern(),
            bpm: bpm.clamp(20.0, 300.0),
            // Als f32 gerundet, wie ein Live-Wert ankommt: Beide Wege führen zur selben Schrittweite.
            rate_hz: f64::from(p.rate_hz as f32),
            rate_schlaege: f64::from(p.rate_beats as f32),
            phase: [0; 2],
            schritt: [0; 2],
            zweite,
            versatz: [0; 2],
            tiefe: Glaetter::neu(fs, TAU_LAUFZEIT_MS, p.depth.clamp(0.0, 1.0) as f32),
            breite: Glaetter::neu(fs, TAU_LAUFZEIT_MS, breite),
            farbe: Glaetter::neu(fs, TAU_MS, farbe),
            trocken: Glaetter::neu(fs, TAU_MS, 1.0),
            nass: Glaetter::neu(fs, TAU_MS, 0.0),
            weiche: Zweipol::neu(fs, TRENN_HZ),
            weiche_z: [[[0.0; 2]; 2]; 2],
            leitung: Leitung::neu(frames),
            trocken_ring,
            trocken_kopf: 0,
            mitte,
            hub,
            hub_schnell: schnell,
            ton: Zweipol::neu(fs, tonhoehe(farbe)),
            ton_z: [[0.0; 2]; 2],
            drehung: [1.0, 0.0],
            farbe_gestellt: farbe,
            breite_gestellt: breite,
            allpass: [[0.0; 2]; STUFEN_MAX],
            g: [0.0; 2],
            g_schritt: [0.0; 2],
            rueck: 0.0,
            ausgleich: 1.0,
            takt: 0,
            still: usize::MAX / 2,
            leer: true,
        };
        s.stelle_mischung(mischung.clamp(0.0, 1.0) as f32);
        s.stelle_farbe(farbe);
        s.stelle_breite(breite);
        s.stelle_rate();
        for c in 0..2 {
            s.g[c] = s.phaser_g(c, s.phase[0]);
        }
        s
    }

    // ---------------------------------------------------------------------------------------- Regler

    /// Ein Ziel: in Ruhe sofort (es klingt nichts), sonst gleitend.
    #[inline]
    fn setze(g: &mut Glaetter, leer: bool, wert: f32) {
        if leer {
            g.setze_sofort(wert);
        } else {
            g.setze_ziel(wert);
        }
    }

    /// Ein Wert nach seinem Schlüssel im Projekt (`Effect.parameters`; `mix` ist `Effect.mix`). Fremde Schlüssel und
    /// nicht endliche Werte ändern nichts. Im Callback erlaubt.
    pub(crate) fn parameter(&mut self, name: &str, wert: f64) {
        if !wert.is_finite() {
            return;
        }
        let wert = f64::from(wert as f32);
        let leer = self.leer;
        match name {
            "mix" => self.stelle_mischung(wert.clamp(0.0, 1.0) as f32),
            "rateHz" if self.rate_hz.to_bits() != wert.to_bits() => {
                self.rate_hz = wert;
                self.stelle_rate();
            }
            "rateBeats" if self.rate_schlaege.to_bits() != wert.to_bits() => {
                self.rate_schlaege = wert;
                self.stelle_rate();
            }
            "depth" => Self::setze(&mut self.tiefe, leer, wert.clamp(0.0, 1.0) as f32),
            "width" => {
                Self::setze(&mut self.breite, leer, wert.clamp(0.0, 1.0) as f32);
                if leer {
                    self.stelle_breite(self.breite.wert());
                }
            }
            "color" => {
                Self::setze(&mut self.farbe, leer, wert.clamp(-1.0, 1.0) as f32);
                if leer {
                    self.stelle_farbe(self.farbe.wert());
                }
            }
            _ => {}
        }
    }

    /// Die Mischung mit gleicher Leistung; Schweben ist ein Pegel und mischt linear.
    fn stelle_mischung(&mut self, m: f32) {
        let (trocken, nass) = if self.art == BewegungsEffektModus::Tremolo {
            (1.0 - m, m)
        } else {
            (sinus_viertel(0.25 * (1.0 - m)), sinus_viertel(0.25 * m))
        };
        Self::setze(&mut self.trocken, self.leer, trocken);
        Self::setze(&mut self.nass, self.leer, nass);
    }

    /// Das Tempo: stellt die Rate, wenn sie im Takt läuft.
    pub(crate) fn tempo(&mut self, bpm: f64) {
        if bpm.is_finite() && bpm > 0.0 {
            self.bpm = bpm.clamp(20.0, 300.0);
            self.stelle_rate();
        }
    }

    fn im_takt(&self) -> bool {
        self.rate_schlaege > 0.0
    }

    fn stelle_rate(&mut self) {
        let hz = if self.im_takt() {
            self.bpm / 60.0 / self.rate_schlaege.max(0.0625)
        } else {
            self.rate_hz
        };
        let hz = hz.clamp(0.0, 40.0);
        let je_frame = |hz: f64| (hz / f64::from(self.rate) * 4_294_967_296.0) as u32;
        self.schritt = [
            je_frame(hz),
            je_frame((hz * self.zweite).min(ZWEITE_MAX_HZ)),
        ];
    }

    /// Ein neuer Lauf des Stücks beginnt: Eine frei laufende Schwingung fängt vorn an, wie im Render — zweimal Start
    /// ergibt zweimal denselben Klang. Klingt noch etwas aus, wird sie weich dorthin gezogen. Im Callback erlaubt.
    pub(crate) fn lauf_beginnt(&mut self) {
        for (phase, versatz) in self.phase.iter_mut().zip(&mut self.versatz) {
            *versatz = if self.leer {
                0
            } else {
                versatz.wrapping_add(*phase as i32)
            };
            *phase = 0;
        }
    }

    /// Die Lage im Takt (nur, solange die Rate im Takt läuft). In Ruhe gilt sie sofort; klingt der Effekt, wird
    /// die Abweichung weich nachgezogen (rund 0,2 s), damit nichts springt. Kleine Abweichungen — Rundung zwischen
    /// zwei Blöcken — bleiben unberührt.
    pub(crate) fn schlaglage(&mut self, schlaege: f64) {
        if !self.im_takt() || !schlaege.is_finite() {
            return;
        }
        let umlaeufe = schlaege / self.rate_schlaege.max(0.0625);
        // Die schnelle Schwingung des Ensembles hat keine Lage im Takt.
        let zahl = if self.art == BewegungsEffektModus::Ensemble {
            1
        } else {
            2
        };
        for (i, faktor) in [1.0, self.zweite].into_iter().enumerate().take(zahl) {
            let u = umlaeufe * faktor;
            let soll = ((u - u.floor()) * 4_294_967_296.0) as u32;
            let ab = self.phase[i].wrapping_sub(soll) as i32;
            if self.leer {
                self.phase[i] = soll;
                self.versatz[i] = 0;
            } else if ab.unsigned_abs() > (1 << 21) {
                self.phase[i] = soll;
                self.versatz[i] = self.versatz[i].wrapping_add(ab);
            }
        }
    }

    fn stelle_farbe(&mut self, farbe: f32) {
        self.farbe_gestellt = farbe;
        match self.art {
            BewegungsEffektModus::Chorus | BewegungsEffektModus::Ensemble => {
                self.ton = Zweipol::neu(self.rate, tonhoehe(farbe));
            }
            BewegungsEffektModus::Phaser | BewegungsEffektModus::Flanger => {
                self.stelle_rueckkopplung(farbe)
            }
            BewegungsEffektModus::Tremolo => {}
        }
    }

    /// Die Rückkopplung und der Faktor, der ihre mittlere Leistung wieder auf eins bringt.
    #[inline]
    fn stelle_rueckkopplung(&mut self, farbe: f32) {
        let rueck = RUECKKOPPLUNG_MAX * farbe;
        if rueck != self.rueck {
            self.rueck = rueck;
            self.ausgleich = (1.0 - rueck * rueck).sqrt();
        }
    }

    /// Der Versatz der rechten Seite. Beim Ensemble folgt er der Breite je Frame: Im Kontrolltakt spränge die Laufzeit
    /// der rechten Leitungen um bis zu einen Frame.
    #[inline]
    fn stelle_breite(&mut self, breite: f32) {
        self.breite_gestellt = breite;
        if self.art == BewegungsEffektModus::Ensemble {
            // Bis 60°: Danach wiederholt sich das Dreigespann.
            let u = breite * (1.0 / 6.0);
            self.drehung = [sinus_viertel(0.25 - u), sinus_viertel(u)];
        }
    }

    // ---------------------------------------------------------------------------------------- Kontrolltakt

    /// `tan(π f / Rate)` der Allpässe einer Seite bei `phase`.
    fn phaser_g(&self, seite: usize, phase: u32) -> f32 {
        let versatz = if seite == 0 {
            0
        } else {
            (self.breite.wert() * 2_147_483_648.0) as u32
        };
        let s = dreieck(phase.wrapping_add(versatz));
        let hz = PHASER_MITTE_HZ * (PHASER_OKTAVEN * self.tiefe.wert() * s).exp2();
        (PI * (hz / self.rate).min(0.45)).tan()
    }

    fn kontrolle(&mut self) {
        // Bis der letzte Wert steht: Danach sind die Koeffizienten die eines frisch gebauten Effekts.
        let farbe = self.farbe.wert();
        if farbe != self.farbe_gestellt {
            self.stelle_farbe(farbe);
        }
        if self.art == BewegungsEffektModus::Phaser {
            let nachher = self
                .lage(0)
                .wrapping_add(self.schritt[0].wrapping_mul(KONTROLLTAKT));
            for c in 0..2 {
                self.g[c] += self.g_schritt[c] * KONTROLLTAKT as f32;
                self.g_schritt[c] =
                    (self.phaser_g(c, nachher) - self.g[c]) * (1.0 / KONTROLLTAKT as f32);
            }
        }
        let mut leer = true;
        for z in &mut self.weiche_z {
            leer &= raeume(z);
        }
        leer &= raeume(&mut self.ton_z);
        leer &= raeume(&mut self.allpass);
        self.leer = leer
            && self.still > self.leitung.maske
            && [
                &self.tiefe,
                &self.breite,
                &self.farbe,
                &self.trocken,
                &self.nass,
            ]
            .iter()
            .all(|g| g.fest().is_some());
    }

    /// Wo die erste Schwingung in ihrem Umlauf steht, 0 bis 1. Einmal je Block.
    pub(crate) fn umlauf(&self) -> f32 {
        self.lage(0) as f32 * (0.5 * JE_HALBE)
    }

    /// Die Phase samt dem, was noch nachgezogen wird.
    #[inline]
    fn lage(&self, i: usize) -> u32 {
        self.phase[i].wrapping_add(self.versatz[i] as u32)
    }

    #[inline]
    fn weiter(&mut self) {
        for i in 0..2 {
            self.phase[i] = self.phase[i].wrapping_add(self.schritt[i]);
            let v = self.versatz[i];
            if v != 0 {
                self.versatz[i] = if v.unsigned_abs() < (1 << 13) {
                    0
                } else {
                    v - (v >> 13)
                };
            }
        }
    }

    // ---------------------------------------------------------------------------------------- Der Frame

    /// Ein Frame, trocken hinein, gemischt heraus.
    #[inline]
    pub(crate) fn schritt(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        if self.leer {
            if links == 0.0 && rechts == 0.0 {
                // Frei steht die Schwingung in der Ruhe, im Takt läuft sie mit.
                if self.im_takt() {
                    self.weiter();
                }
                return (0.0, 0.0);
            }
            self.leer = false;
            self.takt = 0;
            // Der Phaser beginnt dort, wo die Schwingung steht.
            if self.art == BewegungsEffektModus::Phaser {
                let phase = self.lage(0);
                for c in 0..2 {
                    self.g[c] = self.phaser_g(c, phase);
                    self.g_schritt[c] = 0.0;
                }
            }
        }
        if self.takt == 0 {
            self.kontrolle();
            self.leer = self.leer && links == 0.0 && rechts == 0.0;
            if self.leer {
                if self.im_takt() {
                    self.weiter();
                }
                return (0.0, 0.0);
            }
            self.takt = KONTROLLTAKT;
        }
        self.takt -= 1;

        let x = [
            if links.abs() < GROSS { links } else { 0.0 },
            if rechts.abs() < GROSS { rechts } else { 0.0 },
        ];
        // Die Weiche: Allpass aus dem ersten Filter, das Tiefe aus beiden, das Hohe ist die Differenz.
        let (band, tief1) = self.weiche.schritt(&mut self.weiche_z[0], x);
        let (_, tief) = self.weiche.schritt(&mut self.weiche_z[1], tief1);
        let hoch = [
            x[0] - 2.0 * SQRT_2 * band[0] - tief[0],
            x[1] - 2.0 * SQRT_2 * band[1] - tief[1],
        ];
        let tiefe = self.tiefe.naechstes();
        let breite = self.breite.naechstes();
        if breite != self.breite_gestellt {
            self.stelle_breite(breite);
        }
        let farbe = self.farbe.naechstes();
        let trocken = self.trocken.naechstes();
        let nass = self.nass.naechstes();
        let versatz = (breite * 2_147_483_648.0) as u32;
        let aus = match self.art {
            BewegungsEffektModus::Chorus => {
                let w = self.chorus(hoch, tiefe, versatz);
                [
                    tief[0] + trocken * hoch[0] + nass * w[0],
                    tief[1] + trocken * hoch[1] + nass * w[1],
                ]
            }
            BewegungsEffektModus::Ensemble => {
                let w = self.ensemble(hoch, tiefe);
                [
                    tief[0] + trocken * hoch[0] + nass * w[0],
                    tief[1] + trocken * hoch[1] + nass * w[1],
                ]
            }
            BewegungsEffektModus::Phaser => {
                self.stelle_rueckkopplung(farbe);
                let w = self.phaser(hoch);
                [
                    tief[0] + trocken * hoch[0] + nass * w[0],
                    tief[1] + trocken * hoch[1] + nass * w[1],
                ]
            }
            BewegungsEffektModus::Flanger => {
                self.stelle_rueckkopplung(farbe);
                let (alt, w) = self.flanger(tief, hoch, tiefe, versatz);
                [
                    alt[0] + trocken * alt[2] + nass * w[0],
                    alt[1] + trocken * alt[3] + nass * w[1],
                ]
            }
            BewegungsEffektModus::Tremolo => {
                self.zaehle_stille(hoch);
                let g = [0, versatz].map(|v| {
                    let s = schwebeform(self.lage(0).wrapping_add(v), farbe);
                    schwebepegel(tiefe * s)
                });
                [
                    tief[0] + hoch[0] * (trocken + nass * g[0]),
                    tief[1] + hoch[1] * (trocken + nass * g[1]),
                ]
            }
        };
        self.weiter();
        (aus[0], aus[1])
    }

    /// Zählt die Frames ohne Eingang (Schwelle [`WINZIG`]).
    #[inline]
    fn zaehle_stille(&mut self, x: [f32; 2]) {
        self.still = if rein(x[0]) == 0.0 && rein(x[1]) == 0.0 {
            self.still.saturating_add(1)
        } else {
            0
        };
    }

    #[inline]
    fn in_die_leitung(&mut self, x: [f32; 2]) {
        let x = [rein(x[0]), rein(x[1])];
        self.still = if x == [0.0; 2] {
            self.still.saturating_add(1)
        } else {
            0
        };
        self.leitung.schreibe(x);
    }

    #[inline]
    fn chorus(&mut self, x: [f32; 2], tiefe: f32, versatz: u32) -> [f32; 2] {
        self.in_die_leitung(x);
        let hub = self.hub * tiefe;
        let eins = self.lage(0);
        let mut w = [0.0; 2];
        for (c, ziel) in w.iter_mut().enumerate() {
            let phase = eins.wrapping_add(if c == 0 { 0 } else { versatz });
            *ziel = self
                .leitung
                .lies(self.kern, c, self.mitte + hub * dreieck(phase));
        }
        if self.stufen == 3 {
            // I + II: die zweite Leitung in Gegenrichtung zur ersten.
            let zwei = self.lage(1).wrapping_add(2 * VIERTEL);
            for (c, ziel) in w.iter_mut().enumerate() {
                let phase = zwei.wrapping_add(if c == 0 { 0 } else { versatz });
                let v = self
                    .leitung
                    .lies(self.kern, c, self.mitte + hub * dreieck(phase));
                *ziel = (*ziel + v) * FRAC_1_SQRT_2;
            }
        }
        self.ton.schritt(&mut self.ton_z, w).1
    }

    #[inline]
    fn ensemble(&mut self, x: [f32; 2], tiefe: f32) -> [f32; 2] {
        self.in_die_leitung(x);
        let langsam = [
            sinus(self.lage(0)),
            sinus(self.lage(0).wrapping_add(VIERTEL)),
        ];
        let schnell = [
            sinus(self.lage(1)),
            sinus(self.lage(1).wrapping_add(VIERTEL)),
        ];
        let (hub, hub_schnell) = (self.hub * tiefe, self.hub_schnell * tiefe);
        let [dc, ds] = self.drehung;
        let mut w = [0.0; 2];
        for (c, ziel) in w.iter_mut().enumerate() {
            // Sinus und Kosinus dieser Seite; die Leitungen bei 0°, 120° und 240° folgen durch Drehung.
            let (a, b) = if c == 0 {
                (langsam, schnell)
            } else {
                (
                    [
                        langsam[0] * dc + langsam[1] * ds,
                        langsam[1] * dc - langsam[0] * ds,
                    ],
                    [
                        schnell[0] * dc + schnell[1] * ds,
                        schnell[1] * dc - schnell[0] * ds,
                    ],
                )
            };
            let h = 0.866_025_4;
            let fahrt = |s: [f32; 2]| [s[0], -0.5 * s[0] + h * s[1], -0.5 * s[0] - h * s[1]];
            let (l, s) = (fahrt(a), fahrt(b));
            let mut summe = 0.0;
            for k in 0..3 {
                summe +=
                    self.leitung
                        .lies(self.kern, c, self.mitte + hub * l[k] + hub_schnell * s[k]);
            }
            *ziel = summe * 0.577_350_26;
        }
        self.ton.schritt(&mut self.ton_z, w).1
    }

    #[inline]
    #[allow(
        clippy::needless_range_loop,
        reason = "beide Seiten über gleich lange Felder"
    )]
    fn phaser(&mut self, x: [f32; 2]) -> [f32; 2] {
        self.zaehle_stille(x);
        let schritt = (KONTROLLTAKT - 1 - self.takt) as f32;
        let mut w = [0.0; 2];
        for c in 0..2 {
            let g = self.g[c] + self.g_schritt[c] * schritt;
            let teil = 1.0 / (1.0 + g);
            let (allpass, zwei, k) = ((g - 1.0) * teil, 2.0 * teil, g * teil);
            // Erst die Kette bei Eingang null (S) und ihr Durchgriff (G), dann die Rückkopplung aufgelöst.
            let (mut s, mut durch) = (0.0, 1.0);
            for z in self.allpass.iter().take(self.stufen) {
                s = s * allpass + z[c] * zwei;
                durch *= allpass;
            }
            let mut y = (x[c] + self.rueck * s) / (1.0 - self.rueck * durch);
            for z in self.allpass.iter_mut().take(self.stufen) {
                let v = (y - z[c]) * k;
                let tief = v + z[c];
                z[c] = tief + v;
                y = 2.0 * tief - y;
            }
            w[c] = y * self.ausgleich;
        }
        w
    }

    /// Der verzögerte trockene Frame (tief links, tief rechts, hoch links, hoch rechts) und die Nassleitung.
    #[inline]
    fn flanger(
        &mut self,
        tief: [f32; 2],
        hoch: [f32; 2],
        tiefe: f32,
        versatz: u32,
    ) -> ([f32; 4], [f32; 2]) {
        let phase = self.lage(0);
        let mut w = [0.0; 2];
        for (c, ziel) in w.iter_mut().enumerate() {
            let s = dreieck(phase.wrapping_add(if c == 0 { 0 } else { versatz }));
            // Um null herum langsamer: Dort laufen die Kerben am weitesten.
            let fahrt = s * (0.35 + 0.65 * s.abs());
            // Gelesen wird vor dem Schreiben, darum ein Frame weniger.
            *ziel = self
                .leitung
                .lies(self.kern, c, self.mitte + self.hub * tiefe * fahrt - 1.0);
        }
        self.in_die_leitung([
            hoch[0] + self.rueck * zaehme(w[0]),
            hoch[1] + self.rueck * zaehme(w[1]),
        ]);
        let neu = [rein(tief[0]), rein(tief[1]), rein(hoch[0]), rein(hoch[1])];
        let alt = match self.trocken_ring.get_mut(self.trocken_kopf) {
            Some(platz) => core::mem::replace(platz, neu),
            None => neu,
        };
        self.trocken_kopf += 1;
        if self.trocken_kopf >= self.trocken_ring.len() {
            self.trocken_kopf = 0;
        }
        (alt, [w[0] * self.ausgleich, w[1] * self.ausgleich])
    }

    /// Ausgeklungen: Stille hinein gibt exakt null, und kein Regler gleitet mehr.
    pub(crate) fn ruht(&self) -> bool {
        self.leer
    }
}

/// Die Grenzfrequenz des Nasswegs zur „Farbe“: 3 kHz (dunkel) über 12 kHz (Mitte) bis 20 kHz (hell).
fn tonhoehe(farbe: f32) -> f32 {
    if farbe <= 0.0 {
        12_000.0 * (2.0 * farbe).exp2()
    } else {
        12_000.0 * (0.737 * farbe).exp2()
    }
}

/// `√2 · cos(π/4 · (1 + s))`: gleiche Leistung im Mittel, Mitte 1, Scheitel √2 (laut, s = −1) und 0 (leise, s = 1).
#[inline]
fn schwebepegel(s: f32) -> f32 {
    // = cos(π/4 · s) − sin(π/4 · s), beide aus dem Viertelbogen (π/4 ist ein Achtel des Kreises).
    let u = 0.125 * s;
    sinus_viertel(0.25 - u.abs()) - sinus_viertel(u)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::haufenzaehler;
    use crate::projekt::effekt_parameter::BewegungsEffektModus as Art;

    const FS: u32 = 48_000;
    const ARTEN: [(Art, u8); 7] = [
        (Art::Chorus, 1),
        (Art::Chorus, 2),
        (Art::Chorus, 3),
        (Art::Ensemble, 2),
        (Art::Phaser, 8),
        (Art::Flanger, 2),
        (Art::Tremolo, 2),
    ];

    fn werte(mode: Art, stages: u8) -> BewegungsEffektParameter {
        BewegungsEffektParameter {
            mode,
            stages,
            rate_hz: 0.863,
            rate_beats: 0.0,
            depth: 1.0,
            width: 1.0,
            color: 0.3,
        }
    }

    fn neu(mode: Art, stages: u8, mix: f64) -> Bewegung {
        Bewegung::neu(FS, 128.0, mix, &werte(mode, stages))
    }

    /// Drei Sägen, die in Stössen klingen: 0,2 s Ton, 0,55 s Stille.
    fn stoesse(i: usize) -> f32 {
        if i % 36_000 >= 9_600 {
            return 0.0;
        }
        let t = i as f32 / FS as f32;
        [110.0, 220.7, 331.3]
            .iter()
            .map(|f| 0.15 * (2.0 * ((t * f) % 1.0) - 1.0))
            .sum()
    }

    /// 3 kHz, weit über der Weiche.
    fn stoerton(i: usize) -> f32 {
        0.5 * (2.0 * PI * (i % 16) as f32 / 16.0).sin()
    }

    fn effektivwert(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    fn db(x: f32) -> f32 {
        20.0 * x.max(1.0e-9).log10()
    }

    /// Live gleich Render: Der Sequenzer überspringt eine ruhende Spur, der Render rechnet jeden Frame. Beide
    /// klingen Bit für Bit gleich, und nach jedem Stoss steht der Ausgang auf exakt null, ohne subnormale Reste.
    /// Kontrolle: Eine andere Tiefe klingt anders — der Vergleich sieht Unterschiede.
    #[test]
    fn uebersprungene_ruhe_und_jeder_frame_klingen_bitgleich_und_enden_in_null() {
        for (mode, stages) in ARTEN {
            let mut render = neu(mode, stages, 0.7);
            let mut live = neu(mode, stages, 0.7);
            let mut anders = neu(mode, stages, 0.7);
            anders.parameter("depth", 0.4);
            let (mut stand_still, mut unterschied) = (0usize, 0.0f32);
            for i in 0..144_000 {
                let x = stoesse(i);
                let a = render.schritt(x, 0.8 * x);
                let b = if live.ruht() && x == 0.0 {
                    stand_still += 1;
                    (0.0, 0.0)
                } else {
                    live.schritt(x, 0.8 * x)
                };
                assert_eq!(
                    (a.0.to_bits(), a.1.to_bits()),
                    (b.0.to_bits(), b.1.to_bits()),
                    "{mode:?} {stages}: Frame {i}"
                );
                for v in [a.0, a.1] {
                    assert!(!v.is_subnormal(), "{mode:?} {stages}: Frame {i}");
                }
                unterschied = unterschied.max((anders.schritt(x, 0.8 * x).0 - a.0).abs());
            }
            assert!(
                stand_still > 20_000,
                "{mode:?} {stages}: ruht {stand_still} Frames"
            );
            assert!(
                render.ruht(),
                "{mode:?} {stages}: nach der letzten Pause in Ruhe"
            );
            assert!(
                unterschied > 1.0e-3,
                "{mode:?} {stages}: Kontrolle {unterschied}"
            );
        }
    }

    /// Die Tiefen bewegen sich nicht: 50 Hz aus der Mitte bleiben in der Mitte (Seite unter −30 dB) und auf ihrem
    /// Pegel (±0,6 dB), ganz nass und ganz breit. Kontrolle: 1 kHz geht bei jeder Art in die Breite.
    #[test]
    fn die_tiefen_bleiben_mono_und_auf_ihrem_pegel() {
        let messe = |mode, stages, hz: f32| {
            let mut b = neu(mode, stages, if mode == Art::Tremolo { 1.0 } else { 0.5 });
            let (mut mitte, mut seite) = (vec![], vec![]);
            for i in 0..120_000 {
                let x = 0.4 * (2.0 * PI * hz * i as f32 / FS as f32).sin();
                let (l, r) = b.schritt(x, x);
                if i >= 24_000 {
                    mitte.push(0.5 * (l + r));
                    seite.push(0.5 * (l - r));
                }
            }
            (
                db(effektivwert(&mitte) / (0.4 * FRAC_1_SQRT_2)),
                db(effektivwert(&seite) / effektivwert(&mitte)),
            )
        };
        for (mode, stages) in ARTEN {
            let (pegel, breite) = messe(mode, stages, 50.0);
            assert!(
                pegel.abs() < 0.6,
                "{mode:?} {stages}: 50 Hz bei {pegel:.2} dB"
            );
            assert!(
                breite < -30.0,
                "{mode:?} {stages}: 50 Hz Seite {breite:.1} dB"
            );
            let (_, breite) = messe(mode, stages, 1_000.0);
            assert!(
                breite > -20.0,
                "{mode:?} {stages}: 1 kHz Seite {breite:.1} dB"
            );
        }
    }

    /// Die Höhen flattern nicht: 12 kHz ganz nass durch den hellsten Chorus schwanken je 5 ms um weniger als 0,1 dB,
    /// während die Leitung über alle Bruchteile eines Frames fährt. Kontrolle: dieselbe Leitung mit der
    /// geradlinigen Näherung schwankt um mehrere dB.
    #[test]
    fn die_hoehen_flattern_nicht_mit_der_schwingung() {
        let mut p = werte(Art::Chorus, 2);
        p.color = 1.0;
        let mut b = Bewegung::neu(FS, 128.0, 1.0, &p);
        let mut leitung = vec![0.0f32; 1 << 10];
        let (mut fein, mut grob) = ((f32::MAX, 0.0f32), (f32::MAX, 0.0f32));
        let (mut puffer, mut puffer_grob) = (vec![], vec![]);
        for i in 0..96_000usize {
            let x = 0.4 * (2.0 * PI * 0.25 * i as f32).sin();
            leitung[i & 1023] = x;
            let (l, _) = b.schritt(x, x);
            let ort = 200.0 + 40.0 * (i as f32 / 9_600.0).sin();
            let (ganz, bruch) = (ort as usize, ort.fract());
            let lies = |k: usize| leitung[(i + 1024 - k) & 1023];
            if i < 9_600 {
                continue;
            }
            puffer.push(l);
            puffer_grob.push(lies(ganz) * (1.0 - bruch) + lies(ganz + 1) * bruch);
            if puffer.len() == 240 {
                for (weite, p) in [(&mut fein, &mut puffer), (&mut grob, &mut puffer_grob)] {
                    let pegel = db(effektivwert(p));
                    *weite = (weite.0.min(pegel), weite.1.max(pegel));
                    if weite.1 == 0.0 {
                        weite.1 = pegel;
                    }
                    p.clear();
                }
            }
        }
        let spanne = |w: (f32, f32)| w.1 - w.0;
        assert!(spanne(fein) < 0.1, "fein {:.3} dB", spanne(fein));
        assert!(spanne(grob) > 1.5, "Kontrolle {:.3} dB", spanne(grob));
    }

    /// Ein Umlauf im Takt: Schweben mit einem Umlauf je Schlag ist auf jedem Schlag am lautesten, auch wenn das
    /// Stück mitten im Takt einsteigt. Eine verschobene Lage wird nachgezogen, nicht gesprungen. Kontrolle: Frei
    /// in Hz hört der Effekt nicht auf die Lage.
    #[test]
    fn im_takt_liegt_die_lauteste_stelle_auf_dem_schlag() {
        let mut p = werte(Art::Tremolo, 2);
        (p.rate_beats, p.width, p.color) = (1.0, 0.0, 0.0);
        let je_frame = 120.0 / 60.0 / f64::from(FS);
        // Die Mitte des lautesten Fensters (1/50 Schlag) im zweiten Schlag nach dem Einstieg.
        let lauteste = |p: &BewegungsEffektParameter, start: f64| {
            let mut b = Bewegung::neu(FS, 120.0, 1.0, p);
            b.schlaglage(start);
            let aus: Vec<f32> = (0..48_000)
                .map(|i| b.schritt(stoerton(i), stoerton(i)).0)
                .collect();
            let fenster = 480usize;
            let laut = (24_000 / fenster..aus.len() / fenster)
                .max_by(|&a, &b| {
                    let pegel = |k: usize| effektivwert(&aus[k * fenster..(k + 1) * fenster]);
                    pegel(a).total_cmp(&pegel(b))
                })
                .unwrap();
            start + ((laut * fenster + fenster / 2) as f64) * je_frame
        };
        for start in [0.0, 0.3, 2.75] {
            let ort = lauteste(&p, start);
            let neben = (ort - ort.round()).abs();
            assert!(
                neben < 0.03,
                "Start {start}: lauteste Stelle bei Schlag {ort:.3}"
            );
        }
        p.rate_beats = 0.0;
        p.rate_hz = 2.0;
        let (a, b) = (lauteste(&p, 0.0), lauteste(&p, 0.3) - 0.3);
        assert!(
            (a - b).abs() < 1.0e-6,
            "Kontrolle: frei zählt die Lage nicht ({a}, {b})"
        );
    }

    /// Ein neuer Lauf beginnt vorn: Nach `lauf_beginnt` klingt eine freie Schwingung wie frisch gebaut.
    /// Kontrolle: ohne ihn klingt der zweite Lauf anders.
    #[test]
    fn ein_neuer_lauf_klingt_wie_der_erste() {
        for (mode, stages) in ARTEN {
            let lauf = |b: &mut Bewegung| -> Vec<u32> {
                (0..9_600)
                    .map(|i| b.schritt(stoesse(i), stoesse(i)).0.to_bits())
                    .collect()
            };
            let mut b = neu(mode, stages, 0.5);
            let erster = lauf(&mut b);
            for _ in 0..96_000 {
                b.schritt(0.0, 0.0);
            }
            assert!(b.ruht(), "{mode:?}");
            let phase = b.phase;
            let ohne = lauf(&mut b);
            assert_ne!(erster, ohne, "Kontrolle {mode:?}: Phase {phase:?}");
            for _ in 0..96_000 {
                b.schritt(0.0, 0.0);
            }
            b.lauf_beginnt();
            assert_eq!(erster, lauf(&mut b), "{mode:?} {stages}");
        }
    }

    /// Kein Unsinn bleibt hängen, kein Haufen im Callback: NaN, Unendlich und Riesen am Eingang geben endliche
    /// Ausgänge, danach klingt der Effekt weiter; Schritt, Regler, Tempo und Lage rufen den Haufen nicht.
    /// Kontrolle: Der Zähler sieht den Bau.
    #[test]
    fn unsinn_am_eingang_bleibt_endlich_und_der_callback_ruft_den_haufen_nicht() {
        for (mode, stages) in ARTEN {
            haufenzaehler::nullen();
            let mut b = neu(mode, stages, 0.5);
            if !matches!(mode, Art::Phaser | Art::Tremolo) {
                assert!(haufenzaehler::rufe() > 0, "Kontrolle {mode:?}");
            }
            for i in 0..4_800 {
                b.schritt(stoesse(i), stoesse(i));
            }
            haufenzaehler::nullen();
            for (i, x) in [
                f32::NAN,
                f32::INFINITY,
                f32::NEG_INFINITY,
                1.0e30,
                f32::MIN_POSITIVE,
            ]
            .into_iter()
            .cycle()
            .take(2_000)
            .enumerate()
            {
                let (l, r) = b.schritt(x, -x);
                assert!(
                    l.is_finite() && r.is_finite(),
                    "{mode:?} {stages}: Frame {i}"
                );
                if i % 100 == 0 {
                    b.parameter("depth", (i % 7) as f64 / 7.0);
                    b.parameter("color", (i % 5) as f64 / 2.5 - 1.0);
                    b.parameter("rateBeats", (i % 3) as f64);
                    b.tempo(100.0 + (i % 50) as f64);
                    b.schlaglage(i as f64 / 3.0);
                    b.lauf_beginnt();
                }
            }
            let mut laut = 0.0f32;
            for i in 0..9_600 {
                let (l, r) = b.schritt(stoesse(i), stoesse(i));
                assert!(l.is_finite() && r.is_finite() && l.abs() < 8.0, "{mode:?}");
                laut = laut.max(l.abs());
            }
            assert_eq!(
                (haufenzaehler::rufe(), haufenzaehler::freigegeben()),
                (0, 0),
                "{mode:?} {stages}"
            );
            assert!(laut > 0.05, "{mode:?} {stages}: klingt danach ({laut})");
        }
    }

    /// Regler springen nicht: Ein Sprung an einem Regler mitten im Ton macht die zweite Differenz des Ausgangs
    /// höchstens 1,3-mal so gross wie die ruhigen Läufe vor und nach dem Sprung. Kontrolle: Eine harte Stufe im
    /// Ausgang fällt weit auf.
    #[test]
    fn ein_reglersprung_knackt_nicht() {
        let ton = |i: usize| 0.3 * (2.0 * PI * 330.0 * i as f32 / FS as f32).sin();
        let groesste = |spur: &[f32]| {
            spur.windows(3)
                .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs())
                .fold(0.0f32, f32::max)
        };
        for (mode, stages) in ARTEN {
            for (name, wert) in [
                ("mix", 1.0),
                ("depth", 0.1),
                ("width", 0.0),
                ("color", -0.6),
            ] {
                let lauf = |sprung: usize| -> Vec<f32> {
                    let mut b = neu(mode, stages, 0.2);
                    (0..19_200)
                        .map(|i| {
                            if i == sprung {
                                b.parameter(name, wert);
                            }
                            b.schritt(ton(i), ton(i)).1
                        })
                        .collect()
                };
                let (ruhig, danach, bewegt) = (lauf(usize::MAX), lauf(0), lauf(9_600));
                let grenze = 1.3 * groesste(&ruhig[4_800..]).max(groesste(&danach[4_800..]));
                let ist = groesste(&bewegt[9_500..]);
                assert!(
                    ist <= grenze,
                    "{mode:?} {stages} {name}: {ist} gegen {grenze}"
                );
                if name == "mix" && mode == Art::Chorus {
                    let hart: Vec<f32> = (0..200)
                        .map(|i| {
                            if i < 100 {
                                ruhig[9_500 + i]
                            } else {
                                ruhig[9_500 + i] + 0.2
                            }
                        })
                        .collect();
                    assert!(groesste(&hart) > 3.0 * grenze, "Kontrolle {mode:?}");
                }
            }
        }
    }
}
