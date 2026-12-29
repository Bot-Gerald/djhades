//! Lesender 4x-True-Peak-Schätzer; verändert kein Audiosample.
//!
//! Die Zahlenparameter stammen aus ITU-R BS.1770-5, Annex 2, S. 18–19:
//! https://www.itu.int/dms_pubrec/itu-r/rec/bs/R-REC-BS.1770-5-202311-I!!PDF-E.pdf
//! Eigene Implementierung: vier FIR-Phasen mit je zwölf Koeffizienten.
//! Gruppenlaufzeit des Messzweigs: 23,5 / 4 = 5,875 Eingangsframes.
//! Vierfache Überabtastung schätzt den Peak; sie ist kein exaktes Maximum
//! der kontinuierlichen Rekonstruktion und kein True-Peak-Limiter.

pub const FAKTOR: usize = 4;
pub const TAPS_PRO_PHASE: usize = 12;
/// Gruppenlaufzeit des Messzweigs in Eingangsframes. Der Messzweig verzoegert
/// kein hoerbares Sample; die Zahl belegen die Proben gegen das erste Moment
/// der FIR-Koeffizienten.
#[cfg(test)]
pub const MESSVERZOEGERUNG_FRAMES: f64 = 5.875;

// Mathematische Filterparameter des Standards, kein übernommener Fremdcode.
const FIR: [[f64; TAPS_PRO_PHASE]; FAKTOR] = [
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

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct TruePeakWerte {
    pub sample_peak: [f64; 2],
    pub true_peak: [f64; 2],
    pub ungueltige_samples: u64,
}

impl TruePeakWerte {
    fn nimm(&mut self, sample: [f64; 2], peak: [f64; 2], ungueltig: u64) {
        for i in 0..2 {
            self.sample_peak[i] = self.sample_peak[i].max(sample[i].abs());
            self.true_peak[i] = self.true_peak[i].max(peak[i]);
        }
        self.ungueltige_samples = self.ungueltige_samples.saturating_add(ungueltig);
    }
}

/// Dieselben Beiwerte je Tap: die vier Phasen, jeder doppelt, einmal je Seite.
#[cfg(target_arch = "x86_64")]
const FIR_JE_TAP: [[f64; 8]; TAPS_PRO_PHASE] = {
    let mut t = [[0.0; 8]; TAPS_PRO_PHASE];
    let mut i = 0;
    while i < 8 * TAPS_PRO_PHASE {
        t[i / 8][i % 8] = FIR[i % 8 / 2][i / 8];
        i += 1;
    }
    t
};

/// Die vier Phasen beider Seiten in einem Durchgang; `verlauf` beginnt beim ältesten Sample. Jede Summe behält die
/// Reihenfolge ihrer Taps und damit ihre Bits (kein FMA).
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn phasen_avx2(verlauf: &[[f64; 2]]) -> [[f64; 2]; 4] {
    use std::arch::x86_64::*;
    let mut summen = [_mm256_setzero_pd(); 2];
    for (x, h) in verlauf.iter().rev().zip(&FIR_JE_TAP) {
        // SAFETY (auch unten): gelesen und geschrieben wird über Felder von zwei und vier Werten, ohne Ausrichtungszwang.
        let x = unsafe { _mm_loadu_pd(x.as_ptr()) };
        let x = _mm256_set_m128d(x, x);
        for (y, h) in summen.iter_mut().zip(h.as_chunks::<4>().0) {
            *y = _mm256_add_pd(*y, _mm256_mul_pd(x, unsafe { _mm256_loadu_pd(h.as_ptr()) }));
        }
    }
    let mut aus = [[0.0; 2]; 4];
    for (ziel, y) in aus
        .as_flattened_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(summen)
    {
        unsafe { _mm256_storeu_pd(ziel.as_mut_ptr(), y) };
    }
    aus
}

/// Dieselben Summen, Phase für Phase.
fn phasen(verlauf: &[[f64; 2]]) -> [[f64; 2]; 4] {
    FIR.map(|phase| {
        let mut y = [0.0_f64; 2];
        for (alt, c) in verlauf.iter().rev().zip(phase) {
            y[0] += alt[0] * c;
            y[1] += alt[1] * c;
        }
        y
    })
}

/// Zwei getrennte Filterzustände, feste Speichergröße, ausschließlich FIR-MACs
/// im Samplepfad. f64 erhält auch oberhalb von f32::MAX einen endlichen Messwert.
#[derive(Debug)]
pub struct TruePeak4x {
    // Gespiegelter Ring: der komplette Verlauf liegt jederzeit zusammenhängend.
    leitung: [[f64; 2]; TAPS_PRO_PHASE * 2],
    schreib: usize,
    block: TruePeakWerte,
    gehalten: TruePeakWerte,
    #[cfg(target_arch = "x86_64")]
    avx2: bool,
}

#[cfg_attr(
    not(target_arch = "x86_64"),
    allow(
        clippy::derivable_impls,
        reason = "nur auf x86_64 fragt der Bau nach AVX2"
    )
)]
impl Default for TruePeak4x {
    fn default() -> Self {
        Self {
            leitung: Default::default(),
            schreib: 0,
            block: TruePeakWerte::default(),
            gehalten: TruePeakWerte::default(),
            #[cfg(target_arch = "x86_64")]
            avx2: std::arch::is_x86_feature_detected!("avx2"),
        }
    }
}

impl TruePeak4x {
    #[inline]
    pub fn schritt(&mut self, links: f32, rechts: f32) -> [f64; 2] {
        let ungueltig = u64::from(!links.is_finite()) + u64::from(!rechts.is_finite());
        let x = [
            if links.is_finite() {
                f64::from(links)
            } else {
                0.0
            },
            if rechts.is_finite() {
                f64::from(rechts)
            } else {
                0.0
            },
        ];
        self.leitung[self.schreib] = x;
        self.leitung[self.schreib + TAPS_PRO_PHASE] = x;
        let verlauf = &self.leitung[self.schreib + 1..self.schreib + 1 + TAPS_PRO_PHASE];
        // Original-Samples sind ebenfalls gültige Punkte der Rekonstruktion.
        // Ihr Maximum verhindert eine Unterablesung des bekannten Sample-Peaks.
        let mut peak = [x[0].abs(), x[1].abs()];
        #[cfg(target_arch = "x86_64")]
        let zwischen = if self.avx2 {
            // SAFETY: `avx2` ist nur wahr, wenn `is_x86_feature_detected!` es beim Bau bestätigt hat.
            unsafe { phasen_avx2(verlauf) }
        } else {
            phasen(verlauf)
        };
        #[cfg(not(target_arch = "x86_64"))]
        let zwischen = phasen(verlauf);
        for y in zwischen {
            peak[0] = peak[0].max(y[0].abs());
            peak[1] = peak[1].max(y[1].abs());
        }
        self.schreib += 1;
        if self.schreib == TAPS_PRO_PHASE {
            self.schreib = 0;
        }
        self.block.nimm(x, peak, ungueltig);
        self.gehalten.nimm(x, peak, ungueltig);
        peak
    }

    /// Ruhezweig: höchstens zwölf Nullframes leeren den kompletten FIR-Schwanz.
    pub fn stille(&mut self, frames: usize) {
        for _ in 0..frames.min(TAPS_PRO_PHASE) {
            self.schritt(0.0, 0.0);
        }
    }

    /// Lesend; mehrere UI-/Exportleser erhalten dasselbe Maximum.
    pub fn auslesen(&self) -> TruePeakWerte {
        self.gehalten
    }

    pub fn blockende(&mut self) -> TruePeakWerte {
        std::mem::take(&mut self.block)
    }

    /// Anzeige quittieren, laufende Rekonstruktion dabei erhalten.
    pub fn quittiere(&mut self) {
        self.gehalten = TruePeakWerte::default();
    }

    /// Eine neue unabhängige Messung beginnt mit leerem Filterzustand.
    /// Im Betrieb entsteht dafür eine neue Stufe; nur die Proben setzen
    /// dieselbe Instanz zurück.
    #[cfg(test)]
    pub fn zuruecksetzen(&mut self) {
        *self = Self::default();
    }

    pub fn ruht(&self) -> bool {
        self.leitung[..TAPS_PRO_PHASE]
            .iter()
            .all(|x| *x == [0.0, 0.0])
    }
}

/// Nur für Proben.
#[cfg(test)]
pub fn messverzoegerung_ms(rate: f64) -> f64 {
    if rate.is_finite() && rate > 0.0 {
        MESSVERZOEGERUNG_FRAMES / rate * 1000.0
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Die Umrechnung in dB steht im Projekt genau einmal.
    use crate::analyze::lautheit::db_aus_linear;
    use std::f64::consts::{PI, TAU};

    fn tone(f: f64, phase: f64, amplitude: f64, rate: f64) -> TruePeakWerte {
        let mut t = TruePeak4x::default();
        let frames = (rate * 0.08) as usize;
        let fade = rate * 0.01;
        for n in 0..frames {
            let env = (n as f64 / fade)
                .min((frames - 1 - n) as f64 / fade)
                .min(1.0);
            let x = amplitude * env * (TAU * f * n as f64 + phase).sin();
            t.schritt(x as f32, -x as f32);
        }
        t.stille(TAPS_PRO_PHASE);
        t.auslesen()
    }

    /// Breite Register ändern kein Bit. Ohne AVX2 gibt es nichts zu vergleichen.
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn breite_register_aendern_kein_bit() {
        if !std::arch::is_x86_feature_detected!("avx2") {
            return;
        }
        let mut z = 1u32;
        for n in 0..2_000 {
            let verlauf: [[f64; 2]; TAPS_PRO_PHASE] = std::array::from_fn(|_| {
                std::array::from_fn(|_| {
                    z ^= z << 13;
                    z ^= z >> 17;
                    z ^= z << 5;
                    f64::from(z as i32) / f64::from(i32::MAX)
                })
            });
            // SAFETY: eben gefragt.
            let breit = unsafe { phasen_avx2(&verlauf) };
            let bits = |y: [[f64; 2]; 4]| y.map(|y| y.map(f64::to_bits));
            assert_eq!(bits(breit), bits(phasen(&verlauf)), "Lauf {n}");
        }
    }

    #[test]
    fn synthetische_ebu_15_bis_19_treffen_die_veroeffentlichten_toleranzen() {
        for rate in [44_100.0, 48_000.0, 96_000.0] {
            for (fall, f, phase, amp, soll) in [
                (15, 0.25, 0.0, 0.50, -6.0),
                (16, 0.25, 45.0, 0.50, -6.0),
                (17, 1.0 / 6.0, 60.0, 0.50, -6.0),
                (18, 0.125, 67.5, 0.50, -6.0),
                (19, 0.25, 45.0, 1.41, 3.0),
            ] {
                let m = tone(f, phase * PI / 180.0, amp, rate);
                let ist = db_aus_linear(m.true_peak[0]);
                println!(
                    "EBU-Parameterfall {fall}, {rate} Hz: {ist:.5} dBTP, Fehler={:.5} dB",
                    ist - soll
                );
                assert!((soll - 0.4..=soll + 0.2).contains(&ist));
                assert_eq!(m.true_peak[0], m.true_peak[1]);
                assert!(m.true_peak[0] >= m.sample_peak[0]);
            }
        }
    }

    #[test]
    fn synthetische_ebu_20_bis_23_pruefen_den_kurzen_peak_in_vier_versatzlagen() {
        // Eigene Synthese nach den veröffentlichten Parameterbeschreibungen: fs/6 bei 0,5,
        // darin eine phasenkontinuierliche Periode fs/4 bei 1. Synthese bei 4fs, eigener
        // langer Blackman-sinc-Antialiasfilter, danach die vier dort bezeichneten
        // Dezimationsphasen.
        const N: usize = 8192;
        const START: usize = 4032; // ganzzahliges Vielfaches der Grundperiode 24
        let hoch: Vec<f64> = (0..N)
            .map(|n| {
                let burst = (START..START + 16).contains(&n);
                let zyklen = if n < START {
                    n as f64 / 24.0
                } else if burst {
                    START as f64 / 24.0 + (n - START) as f64 / 16.0
                } else {
                    START as f64 / 24.0 + 1.0 + (n - START - 16) as f64 / 24.0
                };
                let fade = (n as f64 / 1920.0)
                    .min((N - 1 - n) as f64 / 1920.0)
                    .min(1.0);
                (if burst { 1.0 } else { 0.5 }) * (TAU * zyklen).sin() * fade
            })
            .collect();
        let mut h = [0.0; 513];
        for (n, c) in h.iter_mut().enumerate() {
            let x = n as f64 - 256.0;
            let window = 0.42 - 0.5 * (TAU * n as f64 / 512.0).cos()
                + 0.08 * (2.0 * TAU * n as f64 / 512.0).cos();
            *c = (if x == 0.0 {
                0.25
            } else {
                (0.25 * PI * x).sin() / (PI * x)
            }) * window;
        }
        let norm: f64 = h.iter().sum();
        let tief: Vec<f64> = (0..N)
            .map(|n| {
                h.iter()
                    .enumerate()
                    .filter_map(|(k, c)| {
                        let pos = n as isize + k as isize - 256;
                        if (0..N as isize).contains(&pos) {
                            Some(hoch[pos as usize] * c / norm)
                        } else {
                            None
                        }
                    })
                    .sum()
            })
            .collect();
        for versatz in 0..4 {
            let mut t = TruePeak4x::default();
            for n in (versatz..N).step_by(4) {
                t.schritt(tief[n] as f32, tief[n] as f32);
            }
            t.stille(12);
            let ist = db_aus_linear(t.auslesen().true_peak[0]);
            println!(
                "EBU-Parameterfall {}, 48000 Hz: {ist:.5} dBTP, Soll=0 dBTP",
                20 + versatz
            );
            assert!((-0.4..=0.2).contains(&ist));
        }
    }

    // Exakt bandbegrenzte analytische Funktion: eine Kosinushülle hoch 8 besitzt nur
    // neun Frequenzanteile. Mit dem Träger bleibt alles unter Nyquist.
    fn impulszug(t: f64) -> f64 {
        let env = (0.5 + 0.5 * (TAU * t / 128.0).cos()).powi(8);
        env * ((TAU * 0.20 * t + 0.23).sin() + 0.23 * (TAU * 0.3125 * t).cos())
    }

    #[test]
    fn vier_subsample_burstlagen_stimmen_mit_analytischer_64x_referenz() {
        for phase in [0.0, 0.25, 0.5, 0.75] {
            let mut t = TruePeak4x::default();
            let mut gemessen = 0.0_f64;
            for n in 0..1024 {
                let y = t.schritt(impulszug(n as f64 + phase) as f32, 0.0);
                if n >= 128 {
                    gemessen = gemessen.max(y[0]);
                }
            }
            let referenz = (128 * 64..1000 * 64)
                .map(|n| impulszug(n as f64 / 64.0 + phase).abs())
                .fold(0.0_f64, f64::max);
            let fehler = db_aus_linear(gemessen / referenz);
            println!(
                "Analytischer Burst, Phase {phase}: TP4x={gemessen:.8}, Referenz64x={referenz:.8}, Fehler={fehler:.5} dB"
            );
            assert!((-0.4..=0.2).contains(&fehler));
        }
    }

    #[test]
    fn erkennt_intersample_peak_und_erhaelt_getrennte_stereokanaele() {
        let m = tone(0.25, PI / 4.0, 1.0, 48_000.0);
        assert!(db_aus_linear(m.sample_peak[0]) < -2.99);
        assert!(db_aus_linear(m.true_peak[0]) > -0.2);
        let mut t = TruePeak4x::default();
        for n in 0..1024 {
            let x = (TAU * n as f64 / 4.0 + PI / 4.0).sin() as f32;
            t.schritt(x, x * 0.25);
        }
        let m = t.auslesen();
        assert!((m.true_peak[1] / m.true_peak[0] - 0.25).abs() < 1e-12);
    }

    #[test]
    fn blockgrenzen_reset_tail_und_leser_sind_definiert() {
        let mut a = TruePeak4x::default();
        let mut b = TruePeak4x::default();
        for n in 0..4096 {
            let x = impulszug(n as f64) as f32;
            assert_eq!(a.schritt(x, -x), b.schritt(x, -x));
            if n % 128 == 127 {
                a.blockende();
            }
            if n % 480 == 479 {
                b.blockende();
            }
        }
        assert_eq!(a.auslesen(), b.auslesen());
        assert_eq!(a.auslesen(), a.auslesen());
        assert!(!a.ruht());
        a.stille(480);
        assert!(a.ruht());
        a.quittiere();
        assert_eq!(a.auslesen(), TruePeakWerte::default());
        a.schritt(f32::NAN, f32::INFINITY);
        assert_eq!(a.auslesen().ungueltige_samples, 2);
        a.schritt(f32::MAX, -f32::MAX);
        a.stille(12);
        assert!(a.auslesen().true_peak.iter().all(|x| x.is_finite()));
        a.zuruecksetzen();
        assert_eq!(a.auslesen(), TruePeakWerte::default());
        assert!(a.ruht());
    }

    #[test]
    fn filter_symmetrie_belegt_die_angegebene_messverzoegerung() {
        let taps: Vec<_> = (0..48).map(|i| FIR[i % 4][i / 4]).collect();
        for n in 0..48 {
            assert_eq!(taps[n], taps[47 - n]);
        }
        let sum: f64 = taps.iter().sum();
        let moment: f64 = taps.iter().enumerate().map(|(n, x)| n as f64 * x).sum();
        assert!((moment / sum / 4.0 - MESSVERZOEGERUNG_FRAMES).abs() < 1e-12);
        assert!((messverzoegerung_ms(48_000.0) - 0.1223958333333333).abs() < 1e-12);
    }

    #[test]
    fn gespiegelter_ring_entspricht_der_direkten_faltung_ueber_viele_umlaeufe() {
        let x: Vec<f32> = (0..512)
            .map(|n| ((n * 31 % 97) as f32 - 48.0) / 30.0)
            .collect();
        let mut t = TruePeak4x::default();
        for n in 0..x.len() {
            let mut referenz = f64::from(x[n]).abs();
            for phase in FIR {
                let y: f64 = phase
                    .iter()
                    .enumerate()
                    .map(|(k, c)| if n >= k { f64::from(x[n - k]) * c } else { 0.0 })
                    .sum();
                referenz = referenz.max(y.abs());
            }
            let y = t.schritt(x[n], -x[n]);
            assert!((y[0] - referenz).abs() < 1e-12);
            assert_eq!(y[0], y[1]);
        }
    }
}
