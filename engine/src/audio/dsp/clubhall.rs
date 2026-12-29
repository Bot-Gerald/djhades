//! Clubhall: dichter Stereo-Hall für den Send-Betrieb. Er ist der Raum des Effektpaars im Sequenzer; `hall.rs` dient dem
//! Pult und älteren Projekten.
//!
//! Echtzeit-Zone. Alle Puffer entstehen in [`Clubhall::neu`] und werden dort beschrieben;
//! [`Clubhall::schritt`] alloziert nicht, sperrt nicht, schreibt nichts nach außen und kann nicht
//! in Panik geraten (jeder Pufferzugriff ist maskiert). Koeffizienten im Kontrolltakt (32 Frames).

use super::mixkern::{
    Glatt, Leitung, Regler, TptKoeff, TptSvf, db_zu_lin, entnormt, hadamard8_stueck,
};

/// Kanäle in Diffusor und Netz.
const KANAELE: usize = 8;
/// Diffusionsstufen.
const STUFEN: usize = 4;
/// Alle wie viele Frames Koeffizienten nachgezogen werden.
const TAKT: u32 = 32;
/// So viele Frames rechnet der Hall höchstens voraus; ein Teiler von [`TAKT`], damit kein Vorrat über den Kontrolltakt
/// reicht. Jede Leitung des Netzes ist auch bei kleinster Größe und Rate länger.
const VORRAT: usize = 16;
/// ln(1000): von 1 auf -60 dB.
const LN_TAUSEND: f64 = 6.907_755_278_982_137;
/// Butterworth-Güte der Vorfilter und des Seitenkanal-Hochpasses.
const Q_BUTTER: f32 = core::f32::consts::FRAC_1_SQRT_2;
/// Grundlängen der acht Leitungen in Millisekunden bei Größe 1. Summe 1209,2 ms.
const FDN_MS: [f64; KANAELE] = [101.3, 109.7, 127.9, 139.1, 163.3, 170.9, 191.3, 205.7];
/// Der Verzögerungsbereich jeder Diffusionsstufe in Millisekunden bei Größe 1.
const DIFFUSION_MS: [f64; STUFEN] = [43.9, 23.3, 11.9, 6.1];
/// Kanaltausch je Diffusionsstufe.
const TAUSCH: [[usize; KANAELE]; STUFEN] = [
    [1, 2, 3, 4, 5, 6, 7, 0],
    [3, 0, 5, 2, 7, 4, 1, 6],
    [2, 5, 0, 7, 4, 1, 6, 3],
    [5, 6, 7, 0, 1, 2, 3, 4],
];
/// Vorzeichen je Diffusionsstufe.
const VORZEICHEN: [[f32; KANAELE]; STUFEN] = [
    [1.0, -1.0, 1.0, 1.0, -1.0, 1.0, -1.0, -1.0],
    [-1.0, 1.0, 1.0, -1.0, 1.0, -1.0, -1.0, 1.0],
    [1.0, 1.0, -1.0, -1.0, -1.0, 1.0, 1.0, -1.0],
    [-1.0, -1.0, 1.0, 1.0, 1.0, -1.0, 1.0, -1.0],
];
/// Umlaufraten der Modulation je Leitung in Hertz (zueinander unrund).
const MOD_HZ: [f64; KANAELE] = [0.31, 0.37, 0.43, 0.53, 0.61, 0.71, 0.83, 0.97];
/// Größter Hub der Modulation in Millisekunden (bei `hall.mod = 1`).
const MOD_HUB_MS: f64 = 0.8;
/// Ecke des Bassregals der Dämpfung in Hertz.
const BASS_ECKE_HZ: f64 = 220.0;
/// Bezugszeit des Pegelausgleichs in Sekunden.
const T_BEZUG: f64 = 2.0;
/// Wie lange eine Größenänderung gleitet, in Millisekunden.
const GLEIT_MS: f64 = 300.0;
/// Größte Vorverzögerung in Millisekunden.
const MAX_PREDELAY_MS: f32 = 250.0;
/// Grenzen der Größe.
const GROESSE_MIN: f32 = 0.25;
const GROESSE_MAX: f32 = 1.5;
/// Zwischenabgriffe: An diesen Anteilen ihrer Länge wird jede Leitung zusätzlich abgehört. Ohne sie
/// klafft zwischen dem ersten Diffusionsbündel (85 ms) und dem ersten Umlauf (ab 103 ms) eine
/// Lücke.
const ABGRIFF_A: [f32; KANAELE] = [0.31, 0.37, 0.29, 0.35, 0.33, 0.27, 0.39, 0.30];
const ABGRIFF_B: [f32; KANAELE] = [0.67, 0.61, 0.71, 0.63, 0.69, 0.73, 0.65, 0.59];
/// Unter dieser Grenze ist der Seitenkanal gedämpft (Hochpass 12 dB/Okt): Bass mono. Monoverlust bei
/// gleichem Eingang links und rechts: 63 Hz -0,18 dB, 125 Hz -0,87 dB, darüber rund -3 dB (unkorreliert,
/// gewollt).
const BASS_MONO_HZ: f32 = 150.0;
/// Unter diesem Betrag gilt Ein- oder Ausgang als still.
const STILLE_SCHWELLE: f32 = 1e-7;

/// Die Reglertafel (Kennung, Bereich, Vorgabe, Einheit). `setze` begrenzt auf denselben Bereich.
pub const HALL_REGLER: [Regler; 12] = [
    Regler {
        kennung: "hall.decaySeconds",
        min: 0.2,
        max: 12.0,
        vorgabe: 1.6,
        einheit: "s",
    },
    Regler {
        kennung: "hall.predelayMs",
        min: 0.0,
        max: 250.0,
        vorgabe: 20.0,
        einheit: "ms",
    },
    Regler {
        kennung: "hall.size",
        min: 0.25,
        max: 1.5,
        vorgabe: 1.0,
        einheit: "",
    },
    Regler {
        kennung: "hall.bassMult",
        min: 0.3,
        max: 1.5,
        vorgabe: 0.8,
        einheit: "x",
    },
    Regler {
        kennung: "hall.highMult",
        min: 0.1,
        max: 1.0,
        vorgabe: 0.45,
        einheit: "x",
    },
    Regler {
        kennung: "hall.dampHz",
        min: 1_000.0,
        max: 16_000.0,
        vorgabe: 5_500.0,
        einheit: "Hz",
    },
    Regler {
        kennung: "hall.lowCutHz",
        min: 20.0,
        max: 1_000.0,
        vorgabe: 250.0,
        einheit: "Hz",
    },
    Regler {
        kennung: "hall.highCutHz",
        min: 1_000.0,
        max: 20_000.0,
        vorgabe: 9_000.0,
        einheit: "Hz",
    },
    Regler {
        kennung: "hall.mod",
        min: 0.0,
        max: 1.0,
        vorgabe: 0.35,
        einheit: "",
    },
    Regler {
        kennung: "hall.width",
        min: 0.0,
        max: 1.5,
        vorgabe: 1.0,
        einheit: "",
    },
    Regler {
        kennung: "hall.earlyLevel",
        min: 0.0,
        max: 2.0,
        vorgabe: 0.7,
        einheit: "x",
    },
    Regler {
        kennung: "hall.levelDb",
        min: -60.0,
        max: 6.0,
        vorgabe: 0.0,
        einheit: "dB",
    },
];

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

#[inline]
fn s_kurve(p: f32) -> f32 {
    p * p * (3.0 - 2.0 * p)
}

/// Zeilen und Spalten vertauscht.
#[inline(always)]
fn quer<const A: usize, const B: usize>(x: &[[f32; B]; A]) -> [[f32; A]; B] {
    let mut aus = [[0.0f32; A]; B];
    for (i, zeile) in aus.iter_mut().enumerate() {
        for (y, x) in zeile.iter_mut().zip(x) {
            *y = x[i];
        }
    }
    aus
}

/// Was Netz und Regler von Frame zu Frame mitnehmen.
#[derive(Debug, Clone, Copy)]
struct Lauf {
    predelay: Glatt,
    modtiefe: Glatt,
    breite: Glatt,
    pegel: Glatt,
    frueh: Glatt,
    tp_tief: [f32; KANAELE],
    tp_hoch: [f32; KANAELE],
    seite: TptSvf,
    lfo: [f32; KANAELE],
}

/// Der Stereo-Hall.
#[derive(Debug)]
pub struct Clubhall {
    fs: f32,
    // Regler im Kontrolltakt
    decay: Glatt,
    bass_x: Glatt,
    hoch_x: Glatt,
    daempf_hz: Glatt,
    lowcut_hz: Glatt,
    highcut_hz: Glatt,
    /// Der Stand hinter dem Vorrat und der davor, zu dem [`Clubhall::auf_den_frame`] zurückkehrt.
    lauf: Lauf,
    davor: Lauf,
    /// Eingänge, die noch vor den Vorfiltern liegen (`gespielt` Stück), und die gerechneten Ausgänge.
    ein: [[f32; 2]; VORRAT],
    aus: [[f32; 2]; VORRAT],
    gerechnet: usize,
    gespielt: usize,
    #[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
    avx2: bool,
    groesse_ziel: f32,
    /// Der Kontrolltakt am Ende des Vorrats.
    takt: u32,
    koeff_faellig: bool,
    // Vorfilter
    k_low: TptKoeff,
    k_high: TptKoeff,
    low: [TptSvf; 2],
    high: [TptSvf; 2],
    // Predelay
    vor: [Leitung; 2],
    // Diffusor
    diff: [[Leitung; KANAELE]; STUFEN],
    diff_grund: [[f32; KANAELE]; STUFEN],
    diff_alt: [[f32; KANAELE]; STUFEN],
    diff_neu: [[f32; KANAELE]; STUFEN],
    // Netz
    fdn: [Leitung; KANAELE],
    fdn_grund: [f32; KANAELE],
    fdn_alt: [f32; KANAELE],
    fdn_neu: [f32; KANAELE],
    gleit_p: f32,
    gleit_schritt: f32,
    gleitet: bool,
    g_m: [f32; KANAELE],
    g_t: [f32; KANAELE],
    g_h: [f32; KANAELE],
    /// Gewichte der Zwischenabgriffe: der Abfall bis zu ihrer Stelle.
    w_a: [f32; KANAELE],
    w_b: [f32; KANAELE],
    k_seite: TptKoeff,
    a_tief: f32,
    a_hoch: f32,
    lfo_schritt: [f32; KANAELE],
    hub_frames: f32,
    ein_gewinn: f32,
    stille: u32,
    stille_grenze: u32,
}

impl Clubhall {
    /// Ein Hall mit den Vorgaben der Reglertafel, still. Steuerpfad (alloziert).
    pub fn neu(abtastrate: f32) -> Self {
        let fs = abtastrate.max(8_000.0);
        let fsd = f64::from(fs);
        // Grundlängen: Leitungen auf Primzahlen, Diffusor aus einem festen Zahlenstrom.
        let fdn_grund: [f32; KANAELE] = core::array::from_fn(|k| {
            naechste_primzahl((FDN_MS[k] * 0.001 * fsd).round() as usize) as f32
        });
        let mut saat: u32 = 0x1F2E_3D4C;
        let mut diff_grund = [[1.0f32; KANAELE]; STUFEN];
        for (s, zeile) in diff_grund.iter_mut().enumerate() {
            for (k, wert) in zeile.iter_mut().enumerate() {
                saat = saat.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let r = f64::from(saat >> 8) / 16_777_216.0;
                let ms = DIFFUSION_MS[s] * (k as f64 + r) / KANAELE as f64;
                *wert = (ms * 0.001 * fsd).round().max(1.0) as f32;
            }
        }
        let hub_frames = (MOD_HUB_MS * 0.001 * fsd) as f32;
        let gmax = f64::from(GROESSE_MAX);
        let diff: [[Leitung; KANAELE]; STUFEN] = core::array::from_fn(|s| {
            core::array::from_fn(|k| {
                Leitung::neu((f64::from(diff_grund[s][k]) * gmax) as usize + 4 + VORRAT)
            })
        });
        let fdn: [Leitung; KANAELE] = core::array::from_fn(|k| {
            Leitung::neu(
                (f64::from(fdn_grund[k]) * gmax) as usize + hub_frames as usize + 8 + VORRAT,
            )
        });
        let vor_frames = (f64::from(MAX_PREDELAY_MS) * 0.001 * fsd) as usize + 4;
        let vor = [Leitung::neu(vor_frames), Leitung::neu(vor_frames)];
        let mut gesamt = (f64::from(MAX_PREDELAY_MS) * 0.001 * fsd) as u32;
        for zeile in &diff_grund {
            let laengste = zeile.iter().fold(0.0f32, |m, v| m.max(*v));
            gesamt += (f64::from(laengste) * gmax) as u32;
        }
        gesamt += (f64::from(fdn_grund[KANAELE - 1]) * gmax) as u32 + hub_frames as u32;
        let lfo_schritt: [f32; KANAELE] = core::array::from_fn(|k| (MOD_HZ[k] / fsd) as f32);
        let v = |i: usize| HALL_REGLER[i].vorgabe;
        let lauf = Lauf {
            predelay: Glatt::neu(fs, 40.0, 1, (v(1) * 0.001 * fs).max(1.0)),
            modtiefe: Glatt::neu(fs, 40.0, 1, v(8)),
            breite: Glatt::neu(fs, 20.0, 1, v(9)),
            pegel: Glatt::neu(fs, 20.0, 1, db_zu_lin(v(11))),
            frueh: Glatt::neu(fs, 20.0, 1, v(10)),
            tp_tief: [0.0; KANAELE],
            tp_hoch: [0.0; KANAELE],
            seite: TptSvf::default(),
            lfo: Self::lfo_start(),
        };
        #[cfg(target_arch = "x86_64")]
        let avx2 = std::arch::is_x86_feature_detected!("avx2");
        #[cfg(not(target_arch = "x86_64"))]
        let avx2 = false;
        let mut hall = Self {
            fs,
            decay: Glatt::neu(fs, 60.0, TAKT, v(0)),
            bass_x: Glatt::neu(fs, 60.0, TAKT, v(3)),
            hoch_x: Glatt::neu(fs, 60.0, TAKT, v(4)),
            daempf_hz: Glatt::neu(fs, 60.0, TAKT, v(5)),
            lowcut_hz: Glatt::neu(fs, 60.0, TAKT, v(6)),
            highcut_hz: Glatt::neu(fs, 60.0, TAKT, v(7)),
            lauf,
            davor: lauf,
            ein: [[0.0; 2]; VORRAT],
            aus: [[0.0; 2]; VORRAT],
            gerechnet: 0,
            gespielt: 0,
            avx2,
            groesse_ziel: v(2),
            takt: 0,
            koeff_faellig: true,
            k_low: TptKoeff::neu(fs, v(6), Q_BUTTER),
            k_high: TptKoeff::neu(fs, v(7), Q_BUTTER),
            low: [TptSvf::default(); 2],
            high: [TptSvf::default(); 2],
            vor,
            diff,
            diff_grund,
            diff_alt: diff_grund,
            diff_neu: diff_grund,
            fdn,
            fdn_grund,
            fdn_alt: fdn_grund,
            fdn_neu: fdn_grund,
            gleit_p: 1.0,
            gleit_schritt: (1.0 / (GLEIT_MS * 0.001 * fsd)) as f32,
            gleitet: false,
            g_m: [0.0; KANAELE],
            g_t: [0.0; KANAELE],
            g_h: [0.0; KANAELE],
            w_a: [0.0; KANAELE],
            w_b: [0.0; KANAELE],
            k_seite: TptKoeff::neu(fs, BASS_MONO_HZ, Q_BUTTER),
            a_tief: 0.0,
            a_hoch: 0.0,
            lfo_schritt,
            hub_frames,
            ein_gewinn: 1.0,
            stille: u32::MAX / 2,
            stille_grenze: gesamt * 2,
        };
        hall.rechne_koeffizienten();
        hall
    }

    fn lfo_start() -> [f32; KANAELE] {
        core::array::from_fn(|k| k as f32 / KANAELE as f32)
    }

    /// Stellt einen Regler der [`HALL_REGLER`]-Tafel. `false`: unbekannte Kennung oder kein Wert.
    /// Echtzeitfest (kein Haufen); Zeiten und Frequenzen gleiten.
    pub fn setze(&mut self, kennung: &str, wert: f32) -> bool {
        if !wert.is_finite() {
            return false;
        }
        match kennung {
            "hall.decaySeconds" => self.decay.setze(wert.clamp(0.2, 12.0)),
            "hall.predelayMs" => self.stelle(
                |l| &mut l.predelay,
                (wert.clamp(0.0, MAX_PREDELAY_MS) * 0.001 * self.fs).max(1.0),
            ),
            "hall.size" => self.setze_groesse(wert),
            "hall.bassMult" => self.bass_x.setze(wert.clamp(0.3, 1.5)),
            "hall.highMult" => self.hoch_x.setze(wert.clamp(0.1, 1.0)),
            "hall.dampHz" => self.daempf_hz.setze(wert.clamp(1_000.0, 16_000.0)),
            "hall.lowCutHz" => self.lowcut_hz.setze(wert.clamp(20.0, 1_000.0)),
            "hall.highCutHz" => self.highcut_hz.setze(wert.clamp(1_000.0, 20_000.0)),
            "hall.mod" => self.stelle(|l| &mut l.modtiefe, wert.clamp(0.0, 1.0)),
            "hall.width" => self.stelle(|l| &mut l.breite, wert.clamp(0.0, 1.5)),
            "hall.earlyLevel" => self.stelle(|l| &mut l.frueh, wert.clamp(0.0, 2.0)),
            "hall.levelDb" => self.stelle(
                |l| &mut l.pegel,
                if wert <= -60.0 {
                    0.0
                } else {
                    db_zu_lin(wert.min(6.0))
                },
            ),
            _ => return false,
        }
        self.koeff_faellig = true;
        true
    }

    /// Stellt einen Regler, der je Frame gleitet; er wirkt ab dem laufenden Frame.
    fn stelle(&mut self, regler: fn(&mut Lauf) -> &mut Glatt, ziel: f32) {
        if regler(&mut self.lauf).ziel() != ziel {
            self.auf_den_frame();
            regler(&mut self.lauf).setze(ziel);
        }
    }

    #[allow(
        clippy::needless_range_loop,
        reason = "vier gleich lange Längenfelder je Stufe und Leitung"
    )]
    fn setze_groesse(&mut self, wert: f32) {
        let ziel = wert.clamp(GROESSE_MIN, GROESSE_MAX);
        if ziel == self.groesse_ziel {
            return;
        }
        self.auf_den_frame();
        let w = s_kurve(self.gleit_p.min(1.0));
        for s in 0..STUFEN {
            for k in 0..KANAELE {
                let jetzt = self.diff_alt[s][k] + (self.diff_neu[s][k] - self.diff_alt[s][k]) * w;
                self.diff_alt[s][k] = jetzt;
                self.diff_neu[s][k] = (self.diff_grund[s][k] * ziel).round().max(1.0);
            }
        }
        for k in 0..KANAELE {
            let jetzt = self.fdn_alt[k] + (self.fdn_neu[k] - self.fdn_alt[k]) * w;
            self.fdn_alt[k] = jetzt;
            self.fdn_neu[k] = (self.fdn_grund[k] * ziel).round().max(8.0);
        }
        self.groesse_ziel = ziel;
        if self.still() {
            // Aus der Stille: keine Fahne, die verstimmt werden könnte.
            self.diff_alt = self.diff_neu;
            self.fdn_alt = self.fdn_neu;
            self.gleit_p = 1.0;
            self.gleitet = false;
        } else {
            self.gleit_p = 0.0;
            self.gleitet = true;
        }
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

    fn rechne_koeffizienten(&mut self) {
        let fs = f64::from(self.fs);
        let t60 = f64::from(self.decay.wert()).max(0.05);
        let t_tief = t60 * f64::from(self.bass_x.wert());
        let t_hoch = t60 * f64::from(self.hoch_x.wert());
        self.k_low = TptKoeff::neu(self.fs, self.lowcut_hz.wert(), Q_BUTTER);
        self.k_high = TptKoeff::neu(self.fs, self.highcut_hz.wert(), Q_BUTTER);
        self.a_tief = (1.0 - (-2.0 * core::f64::consts::PI * BASS_ECKE_HZ / fs).exp()) as f32;
        self.a_hoch = (1.0
            - (-2.0 * core::f64::consts::PI * f64::from(self.daempf_hz.wert()) / fs).exp())
            as f32;
        let w = s_kurve(self.gleit_p.min(1.0));
        for k in 0..KANAELE {
            let tau = f64::from(self.fdn_laenge(k, w)) / fs;
            self.g_m[k] = (-LN_TAUSEND * tau / t60).exp() as f32;
            self.g_t[k] = (-LN_TAUSEND * tau / t_tief).exp() as f32;
            self.g_h[k] = (-LN_TAUSEND * tau / t_hoch).exp() as f32;
            self.w_a[k] = (-LN_TAUSEND * tau * f64::from(ABGRIFF_A[k]) / t60).exp() as f32;
            self.w_b[k] = (-LN_TAUSEND * tau * f64::from(ABGRIFF_B[k]) / t60).exp() as f32;
        }
        self.ein_gewinn = (T_BEZUG / t60).powf(0.25).clamp(0.5, 2.0) as f32;
    }

    #[inline]
    fn kontrolle(&mut self) {
        let bewegt = !(self.decay.ruht()
            && self.bass_x.ruht()
            && self.hoch_x.ruht()
            && self.daempf_hz.ruht()
            && self.lowcut_hz.ruht()
            && self.highcut_hz.ruht());
        if bewegt {
            self.decay.naechstes();
            self.bass_x.naechstes();
            self.hoch_x.naechstes();
            self.daempf_hz.naechstes();
            self.lowcut_hz.naechstes();
            self.highcut_hz.naechstes();
        }
        if bewegt || self.koeff_faellig || self.gleitet {
            self.rechne_koeffizienten();
            self.koeff_faellig = false;
        }
    }

    /// Ein Frame: Eingang (Send-Summe) hinein, 100 % nasser Hall heraus.
    #[inline]
    pub fn schritt(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        self.schritt_im_vorrat(links, rechts, VORRAT)
    }

    /// [`Self::schritt`] mit höchstens `vorrat` Frames im Voraus.
    #[inline]
    fn schritt_im_vorrat(&mut self, links: f32, rechts: f32, vorrat: usize) -> (f32, f32) {
        // Der Eingang ist der einzige Weg in Vorfilter, Diffusion und Netz — er bleibt endlich (wie in
        // `hall.rs`). Ein nicht endlicher Eingang zählt als Stille; für jeden endlichen ändert sich kein Bit.
        let links = if links.is_finite() { links } else { 0.0 };
        let rechts = if rechts.is_finite() { rechts } else { 0.0 };
        if self.gespielt >= self.gerechnet {
            self.fuelle(vorrat);
        }
        let stelle = self.gespielt % VORRAT;
        let [aus_l, aus_r] = self.aus[stelle];
        self.ein[stelle] = [links, rechts];
        self.gespielt += 1;
        if links.abs() < STILLE_SCHWELLE
            && rechts.abs() < STILLE_SCHWELLE
            && aus_l.abs() < STILLE_SCHWELLE
            && aus_r.abs() < STILLE_SCHWELLE
        {
            self.stille = self.stille.saturating_add(1);
        } else {
            self.stille = 0;
        }
        (aus_l, aus_r)
    }

    /// Schickt die liegenden Eingänge durch die Vorfilter in die Vorverzögerung und rechnet den nächsten Vorrat.
    fn fuelle(&mut self, vorrat: usize) {
        let gewinn = self.ein_gewinn;
        for ein in self.ein.iter().take(self.gespielt) {
            for (c, x) in ein.iter().enumerate() {
                let hp = self.low[c].hochpass(&self.k_low, x * gewinn);
                self.vor[c].schreibe(self.high[c].tiefpass(&self.k_high, hp));
            }
        }
        self.gespielt = 0;
        if self.takt == 0 {
            self.kontrolle();
        }
        let vor = &self.lauf.predelay;
        let am_stueck = vorrat >= VORRAT
            && !self.gleitet
            && (self.takt as usize).is_multiple_of(VORRAT)
            && vor.wert().min(vor.ziel()) >= VORRAT as f32;
        if am_stueck {
            self.davor = self.lauf;
            self.rechne_vorrat();
            self.gerechnet = VORRAT;
        } else {
            self.rechne::<1>(0);
            self.gerechnet = 1;
        }
        self.takt = (self.takt + self.gerechnet as u32) % TAKT;
    }

    /// Verwirft, was über den laufenden Frame hinaus gerechnet ist: zurück auf den Stand davor und die gespielten Frames
    /// noch einmal. Was hier neu entsteht, sind dieselben Werte.
    fn auf_den_frame(&mut self) {
        if self.gespielt >= self.gerechnet {
            return;
        }
        self.lauf = self.davor;
        for leitung in self.diff.iter_mut().flatten().chain(&mut self.fdn) {
            leitung.zurueck(self.gerechnet);
        }
        for i in 0..self.gespielt {
            self.rechne::<1>(i);
        }
        self.takt = (self.takt + TAKT - (self.gerechnet - self.gespielt) as u32) % TAKT;
        self.gerechnet = self.gespielt;
    }

    #[cfg(target_arch = "x86_64")]
    #[inline]
    fn rechne_vorrat(&mut self) {
        if self.avx2 {
            // SAFETY: `avx2` ist nur wahr, wenn `is_x86_feature_detected!` es beim Bau bestätigt hat.
            unsafe { self.rechne_vorrat_avx2() }
        } else {
            self.rechne::<VORRAT>(0);
        }
    }

    #[cfg(not(target_arch = "x86_64"))]
    #[inline]
    fn rechne_vorrat(&mut self) {
        self.rechne::<VORRAT>(0);
    }

    /// Dieselbe Rechnung mit breiteren Registern; zusammengezogen wird nichts, also gibt sie dieselben Bits.
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    fn rechne_vorrat_avx2(&mut self) {
        self.rechne::<VORRAT>(0);
    }

    /// `N` Frames des Halls ab dem Frame `ab` nach dem letzten Eingang in der Vorverzögerung. Je Leitung stehen die Frames
    /// nebeneinander; was von Frame zu Frame weiterläuft (LFO, Dämpfung), geht Frame für Frame über alle Leitungen.
    #[inline(always)]
    #[allow(
        clippy::needless_range_loop,
        reason = "Leitung, Länge, Dämpfung und Abgriffe teilen den Kanalindex"
    )]
    fn rechne<const N: usize>(&mut self, ab: usize) {
        let mut lauf = self.lauf;
        let verz: [f32; N] = lauf.predelay.stueck();
        let ein = [
            self.vor[0].lies_linear(&verz, ab),
            self.vor[1].lies_linear(&verz, ab),
        ];
        // Gleiten der Größe, nur Frame für Frame
        let w = if N == 1 && self.gleitet {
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
        let gleitet = N == 1 && self.gleitet;
        // Auf acht Kanäle
        let mut x = [[0.0f32; N]; KANAELE];
        for (k, x) in x.iter_mut().enumerate() {
            let vz = if (k / 2) % 2 == 0 { 0.5 } else { -0.5 };
            for (x, ein) in x.iter_mut().zip(&ein[k % 2]) {
                *x = ein * vz;
            }
        }
        // Diffusion: erst schreiben, dann `N` Frames weiter hinten lesen, so darf eine Leitung kürzer sein als das Stück.
        for s in 0..STUFEN {
            let mut v = [[0.0f32; N]; KANAELE];
            for k in 0..KANAELE {
                let leitung = &mut self.diff[s][k];
                if gleitet {
                    let l = self.diff_alt[s][k] + (self.diff_neu[s][k] - self.diff_alt[s][k]) * w;
                    v[k] = leitung.lies_linear(&[l; N], 0);
                    leitung.schreibe_stueck(&x[k]);
                } else {
                    leitung.schreibe_stueck(&x[k]);
                    v[k] = leitung.lies_stueck(self.diff_neu[s][k] as usize + N);
                }
            }
            for k in 0..KANAELE {
                let vz = VORZEICHEN[s][k];
                for (x, v) in x[k].iter_mut().zip(&v[TAUSCH[s][k]]) {
                    *x = v * vz;
                }
            }
            hadamard8_stueck(&mut x);
        }
        // Netz: lesen
        let hub = lauf.modtiefe.stueck::<N>().map(|m| m * self.hub_frames);
        let laenge: [f32; KANAELE] = core::array::from_fn(|k| self.fdn_laenge(k, w));
        let mut y = [[0.0f32; N]; KANAELE];
        if !gleitet && hub.iter().all(|h| *h == 0.0) {
            for k in 0..KANAELE {
                y[k] = self.fdn[k].lies_stueck(laenge[k] as usize);
            }
        } else {
            let mut lage = [laenge; N];
            for (lage, hub) in lage.iter_mut().zip(hub) {
                if !gleitet && hub == 0.0 {
                    continue;
                }
                for k in 0..KANAELE {
                    let p = lauf.lfo[k] + self.lfo_schritt[k];
                    let p = if p >= 1.0 { p - 1.0 } else { p };
                    lauf.lfo[k] = p;
                    // Dreieck zur Parabel geformt: sinusähnlich ohne `sin` je Frame.
                    let u = 2.0 * p - 1.0;
                    let sinus = 4.0 * u * (1.0 - u.abs());
                    lage[k] = (laenge[k] + hub * sinus).max(4.0);
                }
            }
            let lage = quer(&lage);
            for k in 0..KANAELE {
                y[k] = self.fdn[k].lies_kubisch(&lage[k]);
            }
        }
        // Dämpfen und mischen
        let y = quer(&y);
        let mut d = [[0.0f32; KANAELE]; N];
        let mehr_tief: [f32; KANAELE] = core::array::from_fn(|k| self.g_t[k] - self.g_m[k]);
        let mehr_hoch: [f32; KANAELE] = core::array::from_fn(|k| self.g_h[k] - self.g_m[k]);
        for (d, y) in d.iter_mut().zip(&y) {
            for k in 0..KANAELE {
                let y = y[k];
                lauf.tp_tief[k] += self.a_tief * (y - lauf.tp_tief[k]);
                lauf.tp_hoch[k] += self.a_hoch * (y - lauf.tp_hoch[k]);
                d[k] = self.g_m[k] * y
                    + mehr_tief[k] * lauf.tp_tief[k]
                    + mehr_hoch[k] * (y - lauf.tp_hoch[k]);
            }
        }
        let mut d = quer(&d);
        hadamard8_stueck(&mut d);
        // Abgriffe und zurückschreiben
        let frueh: [f32; N] = lauf.frueh.stueck();
        let mut l = [0.0f32; N];
        let mut r = [0.0f32; N];
        for k in 0..KANAELE {
            // Zwischenabgriffe (vor dem Schreiben gelesen), kreuzweise auf die Gegenseite
            let (a, b) = (laenge[k] * ABGRIFF_A[k], laenge[k] * ABGRIFF_B[k]);
            let leitung = &mut self.fdn[k];
            let (za, zb): ([f32; N], [f32; N]) = if gleitet {
                (
                    leitung.lies_linear(&[a; N], 0),
                    leitung.lies_linear(&[b; N], 0),
                )
            } else {
                (
                    leitung.lies_stueck((a as usize).max(1)),
                    leitung.lies_stueck((b as usize).max(1)),
                )
            };
            let mut zurueck = [0.0f32; N];
            for i in 0..N {
                zurueck[i] = x[k][i] + d[k][i];
            }
            leitung.schreibe_stueck(&zurueck);
            let vz = if (k / 2) % 2 == 0 { 1.0 } else { -1.0 };
            let (w_a, w_b) = (self.w_a[k], self.w_b[k]);
            // Hauptabgriff und erster Zwischenabgriff auf die eigene Seite, der zweite auf die
            // Gegenseite: drei unabhängige Beiträge je Leitung, keiner steht in beiden Kanälen.
            let mut eigen = [0.0f32; N];
            let mut gegen = [0.0f32; N];
            for i in 0..N {
                eigen[i] = (frueh[i] * x[k][i] + d[k][i]) * vz - za[i] * w_a * vz;
                gegen[i] = zb[i] * w_b * vz;
            }
            for i in 0..N {
                if k % 2 == 0 {
                    l[i] += eigen[i];
                    r[i] += gegen[i];
                } else {
                    r[i] += eigen[i];
                    l[i] -= gegen[i];
                }
            }
        }
        // Bass mono, Breite und Pegel
        let breite: [f32; N] = lauf.breite.stueck();
        let pegel: [f32; N] = lauf.pegel.stueck();
        for (i, aus) in self.aus.iter_mut().skip(ab).take(N).enumerate() {
            let pegel = pegel[i] * 0.5;
            let m = 0.5 * (l[i] + r[i]);
            let s = lauf.seite.hochpass(&self.k_seite, 0.5 * (l[i] - r[i])) * breite[i];
            *aus = [(m + s) * pegel, (m - s) * pegel];
        }
        self.lauf = lauf;
    }

    /// Einmal je Block: Zustände von Denormals säubern (die Leitungen säubern beim Schreiben).
    pub fn saeubere(&mut self) {
        for c in 0..2 {
            self.low[c].saeubere();
            self.high[c].saeubere();
        }
        let lauf = &mut self.lauf;
        lauf.seite.saeubere();
        for (t, h) in lauf.tp_tief.iter_mut().zip(&mut lauf.tp_hoch) {
            *t = entnormt(*t);
            *h = entnormt(*h);
        }
    }

    /// Lange genug Stille hinein und heraus, dass alle Leitungen durchgelaufen sind.
    fn still(&self) -> bool {
        self.stille > self.stille_grenze
    }

    /// Ausgeklungen und keine Rampe läuft: Der Aufrufer darf den Hall überspringen.
    pub fn ruht(&self) -> bool {
        self.still()
            && !self.gleitet
            && self.lauf.predelay.ruht()
            && self.lauf.modtiefe.ruht()
            && self.lauf.breite.ruht()
            && self.lauf.pegel.ruht()
            && self.lauf.frueh.ruht()
            && self.decay.ruht()
            && self.bass_x.ruht()
            && self.hoch_x.ruht()
            && self.daempf_hz.ruht()
            && self.lowcut_hz.ruht()
            && self.highcut_hz.ruht()
    }

    /// Zustand null, Rampen am Ziel, ohne Allokation (Vertrag: Danach `ruht` der Raum). Gerufen vom
    /// Worker der Stimme, der den Sog je Silbe neu anrechnet (`analyze::stimme::effekte`). Der
    /// Sequenzer leert Raum, Delay und Kurve nicht — ihre Fahne klingt nach Stopp aus wie die des
    /// Effektpaars.
    pub fn leeren(&mut self) {
        for leitung in self.vor.iter_mut().chain(self.fdn.iter_mut()) {
            leitung.leeren();
        }
        for leitung in self.diff.iter_mut().flatten() {
            leitung.leeren();
        }
        for f in self.low.iter_mut().chain(self.high.iter_mut()) {
            f.leeren();
        }
        self.lauf.seite.leeren();
        self.lauf.tp_tief = [0.0; KANAELE];
        self.lauf.tp_hoch = [0.0; KANAELE];
        self.lauf.lfo = Self::lfo_start();
        self.gerechnet = 0;
        self.gespielt = 0;
        self.diff_alt = self.diff_neu;
        self.fdn_alt = self.fdn_neu;
        self.gleit_p = 1.0;
        self.gleitet = false;
        for g in [
            &mut self.decay,
            &mut self.bass_x,
            &mut self.hoch_x,
            &mut self.daempf_hz,
            &mut self.lowcut_hz,
            &mut self.highcut_hz,
            &mut self.lauf.predelay,
            &mut self.lauf.modtiefe,
            &mut self.lauf.breite,
            &mut self.lauf.pegel,
            &mut self.lauf.frueh,
        ] {
            g.einrasten();
        }
        self.takt = 0;
        self.koeff_faellig = true;
        self.stille = u32::MAX / 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Im Vorrat gerechnet klingt der Hall wie Frame für Frame, Bit für Bit: bei jeder Rate, mit Vorverzögerungen unter und
    /// über einem Vorrat, einer Größe, die gleitet, und Reglern, die mitten im Vorrat springen. Kontrolle: Der eine rechnet
    /// dabei wirklich im Vorrat, und wer einen Regler einen Frame später stellt, klingt anders.
    #[test]
    fn im_vorrat_klingt_es_wie_frame_fuer_frame() {
        const GRIFFE: [(&str, f32); 12] = [
            ("hall.width", 0.4),
            ("hall.levelDb", -7.0),
            ("hall.mod", 0.0),
            ("hall.predelayMs", 0.1),
            ("hall.size", 0.6),
            ("hall.earlyLevel", 1.3),
            ("hall.predelayMs", 43.0),
            ("hall.mod", 0.8),
            ("hall.decaySeconds", 4.0),
            ("hall.highCutHz", 3_000.0),
            ("hall.size", 1.4),
            ("hall.width", 1.2),
        ];
        for fs in [44_100.0f32, 48_000.0, 96_000.0] {
            let [mut vorrat, mut einzeln, mut spaeter] = [(); 3].map(|()| Clubhall::neu(fs));
            let (mut z, mut im_vorrat, mut anders) = (1u32, 0, 0);
            for n in 0..70_000usize {
                let griff =
                    |n: usize| (n % 4_999 == 4_000).then(|| GRIFFE[n / 4_999 % GRIFFE.len()]);
                if let Some((kennung, wert)) = griff(n) {
                    assert!(vorrat.setze(kennung, wert) && einzeln.setze(kennung, wert));
                }
                if let Some((kennung, wert)) = n.checked_sub(1).and_then(griff) {
                    assert!(spaeter.setze(kennung, wert));
                }
                // Kein Vielfaches des Vorrats: Gesäubert wird auch mitten darin.
                if n % 441 == 0 {
                    for hall in [&mut vorrat, &mut einzeln, &mut spaeter] {
                        hall.saeubere();
                    }
                }
                // Ein Stoß Rauschen je Viertelsekunde, dazwischen klingt der Hall aus.
                let laut = if n % 12_000 < 3_000 { 1.0 } else { 0.0 };
                let mut wert = || {
                    z ^= z << 13;
                    z ^= z >> 17;
                    z ^= z << 5;
                    (z as f32 / u32::MAX as f32 - 0.5) * laut
                };
                let (l, r) = (wert(), wert());
                let ist = vorrat.schritt(l, r);
                let soll = einzeln.schritt_im_vorrat(l, r, 1);
                assert_eq!(
                    [ist.0.to_bits(), ist.1.to_bits()],
                    [soll.0.to_bits(), soll.1.to_bits()],
                    "{fs} Hz, Frame {n}: {ist:?} statt {soll:?}"
                );
                assert_eq!(einzeln.gerechnet, 1);
                im_vorrat += u32::from(vorrat.gerechnet == VORRAT);
                anders += u32::from(spaeter.schritt(l, r) != ist);
            }
            assert!(
                im_vorrat > 10_000 && anders > 1_000,
                "Kontrolle: {im_vorrat}, {anders}"
            );
        }
    }
}
