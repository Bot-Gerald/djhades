//! Optionaler eigener 4x-Farbpfad: FIR-Interpolation, Klangformer, FIR-Dezimation.
//! Kein Fremdcode, keine zusätzliche Dependency. Koeffizienten entstehen beim
//! Aufbau aus der sinc-Funktion mit Kaiserfenster; der Samplepfad ist begrenzt.
//! Den Ausgang anschließend durch den gewählten Sample-Peak-Schutz führen:
//! ein Rekonstruktionsfilter kann nach bewusstem Clipping erneut überschwingen.

pub const FAKTOR: usize = 4;
pub const FIR_TAPS: usize = 257;
const EINGANG_TAPS: usize = (FIR_TAPS - 1) / FAKTOR + 1;
/// Beide linearen FIR-Phasen zusammen: 2*128 Hochratenframes / 4.
pub const LATENZ_FRAMES: usize = 64;
/// Vollstaendiger Einschwingbereich beider FIRs bei einem neuen Verlauf.
/// Gruppenlaufzeit und Step-Antwort sind verschiedene Groessen: Erst wenn
/// 65 Eingangsframes den Interpolator und weitere 65 den Dezimator gefuellt
/// haben, ist jeder Tap durch echten Verlauf ersetzt.
#[allow(dead_code)] // Im isolierten Include fehlt nur der Produkt-Umschalter.
pub const EINSCHWING_FRAMES: usize = EINGANG_TAPS + FIR_TAPS.div_ceil(FAKTOR);
const GRENZE: f64 = 0.115;
const KAISER_BETA: f64 = 8.6;

fn i0(x: f64) -> f64 {
    let mut summe = 1.0;
    let mut glied = 1.0;
    for k in 1..32 {
        glied *= x * x / (4.0 * f64::from(k * k));
        summe += glied;
        if glied < summe * 1e-15 {
            break;
        }
    }
    summe
}

fn filter() -> [f64; FIR_TAPS] {
    let mut h = [0.0; FIR_TAPS];
    let mitte = (FIR_TAPS - 1) as f64 / 2.0;
    let norm = i0(KAISER_BETA);
    for (n, wert) in h.iter_mut().enumerate() {
        let x = n as f64 - mitte;
        let sinc = if x == 0.0 {
            2.0 * GRENZE
        } else {
            (2.0 * std::f64::consts::PI * GRENZE * x).sin() / (std::f64::consts::PI * x)
        };
        let r = x / mitte;
        *wert = sinc * i0(KAISER_BETA * (1.0 - r * r).max(0.0).sqrt()) / norm;
    }
    let sum: f64 = h.iter().sum();
    for x in &mut h {
        *x /= sum;
    }
    h
}

/// So viele Teilsummen laufen beim Dezimieren nebeneinander.
const BAHNEN: usize = 8;
/// So viele Gruppen zu [`BAHNEN`] Taps hat der Dezimator; dazu kommt ein Tap für den Wert dieses Frames.
const GRUPPEN: usize = FIR_TAPS / BAHNEN;
/// Der Verlauf des Dezimators ohne den Wert dieses Frames.
const FRUEHER: usize = GRUPPEN * BAHNEN;
// Auf eine Gruppe des Dezimators kommen zwei Taps des Interpolators, einer bleibt übrig.
const _: () = assert!(FRUEHER + 1 == FIR_TAPS && 2 * GRUPPEN + 1 == EINGANG_TAPS);

/// Die Summen beider Faltungen: links und rechts je Phase und je Teilsumme.
type Summen = ([f64; 2 * FAKTOR], [f64; 2 * BAHNEN]);

/// Nebeneinander statt nacheinander: Eine Summe über 257 Taps wartet bei jedem Tap auf die Addition davor. Darum laufen die
/// vier Phasen des Interpolators und acht Teilsummen des Dezimators in einer Schleife: Der Dezimator liest bis auf den letzten
/// Tap nur Werte früherer Frames und braucht das Ergebnis des Interpolators nicht. Jeder Beiwert steht doppelt, einmal je
/// Seite.
#[derive(Debug)]
pub struct Oversampling4x {
    /// Je Tap die Beiwerte der vier Phasen.
    phasen: [[f64; 2 * FAKTOR]; EINGANG_TAPS],
    /// Je Gruppe die Beiwerte des Dezimators, und der seines letzten Taps.
    kern: [[f64; 2 * BAHNEN]; GRUPPEN],
    kern_zuletzt: f64,
    eingang: [[f64; 2]; EINGANG_TAPS * 2],
    ein_pos: usize,
    ausgang: [[f64; 2]; FIR_TAPS * 2],
    aus_pos: usize,
    #[cfg(target_arch = "x86_64")]
    avx2: bool,
}

impl Default for Oversampling4x {
    fn default() -> Self {
        let h = filter();
        Self {
            phasen: std::array::from_fn(|tap| {
                std::array::from_fn(|i| {
                    h.get(i / 2 + FAKTOR * tap).copied().unwrap_or(0.0) * FAKTOR as f64
                })
            }),
            kern: std::array::from_fn(|gruppe| std::array::from_fn(|i| h[BAHNEN * gruppe + i / 2])),
            kern_zuletzt: h[FRUEHER],
            eingang: [[0.0; 2]; EINGANG_TAPS * 2],
            ein_pos: 0,
            ausgang: [[0.0; 2]; FIR_TAPS * 2],
            aus_pos: 0,
            #[cfg(target_arch = "x86_64")]
            avx2: std::arch::is_x86_feature_detected!("avx2"),
        }
    }
}

/// Beide Faltungen eines Frames; `eingang` und `frueher` beginnen beim ältesten Wert. Jede Summe behält ihre Reihenfolge
/// und damit ihre Bits. Der Kern des Dezimators ist spiegelgleich, seine Leserichtung also frei.
#[inline]
fn falte(
    eingang: &[[f64; 2]; EINGANG_TAPS],
    phasen: &[[f64; 2 * FAKTOR]; EINGANG_TAPS],
    frueher: &[[f64; 2]; FRUEHER],
    kern: &[[f64; 2 * BAHNEN]; GRUPPEN],
) -> Summen {
    let mut hoch = [0.0f64; 2 * FAKTOR];
    let mut teile = [0.0f64; 2 * BAHNEN];
    let mut hinauf = |tap: usize| {
        let ([l, r], h) = (eingang[EINGANG_TAPS - 1 - tap], &phasen[tap]);
        for (y, h) in hoch
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(h.as_chunks::<2>().0)
        {
            y[0] += l * h[0];
            y[1] += r * h[1];
        }
    };
    let gruppen = frueher.as_flattened().as_chunks::<{ 2 * BAHNEN }>().0;
    for (g, (x, h)) in gruppen.iter().zip(kern).enumerate() {
        hinauf(2 * g);
        hinauf(2 * g + 1);
        for i in 0..2 * BAHNEN {
            teile[i] += x[i] * h[i];
        }
    }
    hinauf(EINGANG_TAPS - 1);
    (hoch, teile)
}

/// [`falte`] mit vier Werten je Befehl, Zahl für Zahl dieselbe Rechnung (kein FMA).
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn falte_avx2(
    eingang: &[[f64; 2]; EINGANG_TAPS],
    phasen: &[[f64; 2 * FAKTOR]; EINGANG_TAPS],
    frueher: &[[f64; 2]; FRUEHER],
    kern: &[[f64; 2 * BAHNEN]; GRUPPEN],
) -> Summen {
    use std::arch::x86_64::*;
    // SAFETY für alle Zugriffe: geladen und gespeichert wird nur über Referenzen auf genau zwei oder vier Werte, ohne
    // Ausrichtungszwang.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn vier(x: &[f64; 4]) -> __m256d {
        unsafe { _mm256_loadu_pd(x.as_ptr()) }
    }
    #[target_feature(enable = "avx2")]
    #[inline]
    fn hinauf(hoch: &mut [__m256d; 2], x: &[f64; 2], h: &[f64; 2 * FAKTOR]) {
        let x = unsafe { _mm_loadu_pd(x.as_ptr()) };
        let x = _mm256_set_m128d(x, x);
        for (y, h) in hoch.iter_mut().zip(h.as_chunks::<4>().0) {
            *y = _mm256_add_pd(*y, _mm256_mul_pd(x, vier(h)));
        }
    }
    let mut hoch = [_mm256_setzero_pd(); 2];
    let mut teile = [_mm256_setzero_pd(); 4];
    let gruppen = frueher.as_flattened().as_chunks::<{ 2 * BAHNEN }>().0;
    for (g, (x, h)) in gruppen.iter().zip(kern).enumerate() {
        for tap in [2 * g, 2 * g + 1] {
            hinauf(&mut hoch, &eingang[EINGANG_TAPS - 1 - tap], &phasen[tap]);
        }
        for ((t, x), h) in teile
            .iter_mut()
            .zip(x.as_chunks::<4>().0)
            .zip(h.as_chunks::<4>().0)
        {
            *t = _mm256_add_pd(*t, _mm256_mul_pd(vier(x), vier(h)));
        }
    }
    hinauf(&mut hoch, &eingang[0], &phasen[EINGANG_TAPS - 1]);
    let mut aus = ([0.0; 2 * FAKTOR], [0.0; 2 * BAHNEN]);
    for (y, v) in aus.0.as_chunks_mut::<4>().0.iter_mut().zip(hoch) {
        unsafe { _mm256_storeu_pd(y.as_mut_ptr(), v) };
    }
    for (y, v) in aus.1.as_chunks_mut::<4>().0.iter_mut().zip(teile) {
        unsafe { _mm256_storeu_pd(y.as_mut_ptr(), v) };
    }
    aus
}

impl Oversampling4x {
    /// `forme` wird viermal je Eingangsframe aufgerufen.
    #[inline]
    pub fn schritt<F: FnMut(f64, f64) -> (f64, f64)>(
        &mut self,
        links: f32,
        rechts: f32,
        mut forme: F,
    ) -> (f32, f32) {
        self.schritt_alle(links, rechts, |werte| {
            for [l, r] in werte {
                (*l, *r) = forme(*l, *r);
            }
        })
    }

    /// [`Self::schritt`] für einen Klangformer, der die vier Werte eines Frames (je links und rechts) auf einmal nimmt.
    #[inline]
    pub fn schritt_alle<F: FnOnce(&mut [[f64; 2]; FAKTOR])>(
        &mut self,
        links: f32,
        rechts: f32,
        forme: F,
    ) -> (f32, f32) {
        let neu = [links, rechts].map(|x| if x.is_finite() { f64::from(x) } else { 0.0 });
        self.eingang[self.ein_pos] = neu;
        self.eingang[self.ein_pos + EINGANG_TAPS] = neu;
        let (Some(eingang), Some(frueher)) = (
            self.eingang
                .get(self.ein_pos + 1..)
                .and_then(|x| x.first_chunk()),
            self.ausgang
                .get(self.aus_pos + 1..)
                .and_then(|x| x.first_chunk()),
        ) else {
            return (0.0, 0.0);
        };
        #[cfg(target_arch = "x86_64")]
        let (hoch, teile) = if self.avx2 {
            // SAFETY: `avx2` ist nur wahr, wenn `is_x86_feature_detected!` es beim Bau bestätigt hat.
            unsafe { falte_avx2(eingang, &self.phasen, frueher, &self.kern) }
        } else {
            falte(eingang, &self.phasen, frueher, &self.kern)
        };
        #[cfg(not(target_arch = "x86_64"))]
        let (hoch, teile) = falte(eingang, &self.phasen, frueher, &self.kern);
        let mut werte: [[f64; 2]; FAKTOR] =
            std::array::from_fn(|phase| [hoch[2 * phase], hoch[2 * phase + 1]]);
        forme(&mut werte);
        let mut aus = [0.0_f64; 2];
        for (phase, y) in werte.into_iter().enumerate() {
            let y = y.map(|y| if y.is_finite() { y } else { 0.0 });
            self.ausgang[self.aus_pos] = y;
            self.ausgang[self.aus_pos + FIR_TAPS] = y;
            if phase == 0 {
                aus[0] += y[0] * self.kern_zuletzt;
                aus[1] += y[1] * self.kern_zuletzt;
                for t in teile.as_chunks::<2>().0 {
                    aus[0] += t[0];
                    aus[1] += t[1];
                }
            }
            self.aus_pos += 1;
            if self.aus_pos == FIR_TAPS {
                self.aus_pos = 0;
            }
        }
        self.ein_pos += 1;
        if self.ein_pos == EINGANG_TAPS {
            self.ein_pos = 0;
        }
        // Ein fehlerhafter Klangformer kann f64-Ausgaben jenseits von f32
        // liefern. Der anschließende Schutz erhält endliche Eingaben.
        let endlich = |x: f64| {
            if x.is_finite() {
                x.clamp(-f64::from(f32::MAX), f64::from(f32::MAX)) as f32
            } else {
                0.0
            }
        };
        (endlich(aus[0]), endlich(aus[1]))
    }

    pub fn ruht(&self) -> bool {
        self.eingang[..EINGANG_TAPS]
            .iter()
            .all(|x| *x == [0.0, 0.0])
            && self.ausgang[..FIR_TAPS].iter().all(|x| *x == [0.0, 0.0])
    }

    pub fn zuruecksetzen(&mut self) {
        self.eingang.fill([0.0, 0.0]);
        self.ausgang.fill([0.0, 0.0]);
        self.ein_pos = 0;
        self.aus_pos = 0;
    }
}

/// Die gemeldete Latenz rechnet der Steuerpfad aus `OVERSAMPLING_LATENZ_FRAMES`
/// selbst; hier prüfen nur die Proben, dass die Zahl zur gemessenen Impulsantwort
/// passt.
#[cfg(test)]
pub fn latenz_ms(rate: f64) -> f64 {
    if rate.is_finite() && rate > 0.0 {
        LATENZ_FRAMES as f64 / rate * 1000.0
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{PI, TAU};

    fn saturator(x: f64) -> f64 {
        let y = x / 1.5;
        if y <= -1.0 {
            -1.0
        } else if y >= 1.0 {
            1.0
        } else {
            1.5 * (y - y * y * y / 3.0)
        }
    }

    fn amplitude(samples: &[f64], f: f64) -> f64 {
        let mut re = 0.0;
        let mut im = 0.0;
        for (n, x) in samples.iter().enumerate() {
            re += x * (TAU * f * n as f64).cos();
            im += x * (TAU * f * n as f64).sin();
        }
        (re * re + im * im).sqrt() * 2.0 / samples.len() as f64
    }

    #[test]
    fn symmetrisches_filter_hat_einsverstaerkung_und_64_frames_latenz() {
        let h = filter();
        assert!((h.iter().sum::<f64>() - 1.0).abs() < 1e-12);
        for n in 0..FIR_TAPS {
            assert!((h[n] - h[FIR_TAPS - 1 - n]).abs() < 1e-15);
        }
        let mut o = Oversampling4x::default();
        let mut antwort = Vec::new();
        for n in 0..256 {
            antwort.push(
                o.schritt(if n == 0 { 1.0 } else { 0.0 }, 0.0, |l, r| (l, r))
                    .0,
            );
        }
        let maximum = antwort
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
            .unwrap()
            .0;
        assert_eq!(maximum, LATENZ_FRAMES);
        assert!(o.ruht());
        assert!((latenz_ms(48_000.0) - 4.0 / 3.0).abs() < 1e-12);
    }

    #[test]
    fn durchlassbereich_und_sperrbereich_sind_numerisch_dokumentiert() {
        let h = filter();
        for (hz, untere, obere) in [
            (1_000.0, -0.01, 0.01),
            (10_000.0, -0.01, 0.01),
            (20_000.0, -0.12, 0.01),
            (27_000.0, -200.0, -75.0),
        ] {
            let f = hz / 192_000.0;
            let re: f64 = h
                .iter()
                .enumerate()
                .map(|(n, x)| x * (TAU * f * n as f64).cos())
                .sum();
            let im: f64 = h
                .iter()
                .enumerate()
                .map(|(n, x)| x * (TAU * f * n as f64).sin())
                .sum();
            let db = 20.0 * (re * re + im * im).sqrt().log10();
            println!(
                "4x-FIR bei 48 kHz, {hz} Hz: ein Filter {db:.5} dB, linearer Hin-/Rückweg {:.5} dB",
                2.0 * db
            );
            assert!((untere..=obere).contains(&db));
        }
    }

    #[test]
    fn vierfach_reduziert_den_gemessenen_aliasanteil_beider_farbmodi() {
        // 9 kHz bei 48 kHz: dritte Harmonische 27 kHz faltet ohne
        // Antialiasing auf 21 kHz. Beide Frequenzen liegen exakt auf DFT-Bins.
        let f = 3.0 / 16.0;
        for clip in [false, true] {
            let mut o = Oversampling4x::default();
            let mut basis = Vec::with_capacity(8192);
            let mut vierfach = Vec::with_capacity(8192);
            let forme = |x: f64| {
                if clip {
                    (x * 3.0).clamp(-0.891, 0.891)
                } else {
                    saturator(x * 1.5)
                }
            };
            for n in 0..8704 {
                let x = 0.8 * (TAU * f * n as f64 + PI / 7.0).sin();
                let y = o.schritt(x as f32, x as f32, |l, r| (forme(l), forme(r)));
                if n >= 512 {
                    basis.push(forme(x));
                    vierfach.push(f64::from(y.0));
                }
            }
            let alias_f = 7.0 / 16.0;
            let basis_db = 20.0 * (amplitude(&basis, alias_f) / amplitude(&basis, f)).log10();
            let vierfach_db =
                20.0 * (amplitude(&vierfach, alias_f) / amplitude(&vierfach, f)).log10();
            println!(
                "{}: Alias 21 kHz relativ zum Grundton: 1x={basis_db:.2} dBc, 4x={vierfach_db:.2} dBc, Verbesserung={:.2} dB",
                if clip { "Clipper" } else { "Saturator" },
                basis_db - vierfach_db
            );
            assert!(
                basis_db - vierfach_db >= 20.0,
                "die optionale Mehrarbeit braucht einen messbaren Nutzen"
            );
            assert!(
                amplitude(&vierfach, f) > 0.5,
                "Aliasing wird durch Filterung reduziert, nicht durch Stummschalten"
            );
        }
    }

    #[test]
    fn stereo_blockgrenzen_und_reset_erhalten_den_stream() {
        let mut a = Oversampling4x::default();
        let mut b = Oversampling4x::default();
        for n in 0..4096 {
            let x = (0.5 * (TAU * 0.04 * n as f64).sin()) as f32;
            let y = a.schritt(x, -x * 0.25, |l, r| (l, r));
            let z = b.schritt(x, -x * 0.25, |l, r| (l, r));
            assert_eq!(y, z);
            assert!((y.1 + y.0 * 0.25).abs() < 1e-7);
        }
        a.zuruecksetzen();
        assert!(a.ruht());
        for x in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(
                a.schritt(x, x, |_, _| (f64::NAN, f64::INFINITY)),
                (0.0, 0.0)
            );
        }
    }

    /// Nebeneinander gerechnet klingt es wie nacheinander: Interpolation Bit für Bit, die Dezimation auf die letzte Stelle
    /// von f32 genau, denn ihre acht Teilsummen runden in f64 an anderer Stelle. Löscht sich die Summe fast aus, sind es mehr
    /// Stellen eines Werts nahe null, höchstens 2,3e-16. Kontrolle: Ein anderer Klangformer fällt sofort auf.
    #[test]
    fn nebeneinander_gerechnet_klingt_es_wie_nacheinander() {
        let h = filter();
        let mut neu = Oversampling4x::default();
        let (mut ein, mut aus) = (
            vec![[0.0_f64; 2]; EINGANG_TAPS],
            vec![[0.0_f64; 2]; FIR_TAPS],
        );
        let (mut z, mut ungleich) = (1u32, 0);
        for n in 0..20_000 {
            let mut wert = || {
                z ^= z << 13;
                z ^= z >> 17;
                z ^= z << 5;
                (z as f32 / u32::MAX as f32 - 0.5) * 2.4
            };
            let (l, r) = (wert(), wert());
            ein.rotate_right(1);
            ein[0] = [f64::from(l), f64::from(r)];
            let mut soll = [0.0_f64; 2];
            let mut hoch = Vec::new();
            for phase in 0..FAKTOR {
                let mut y = [0.0_f64; 2];
                for (tap, x) in ein.iter().enumerate() {
                    let c = h.get(phase + FAKTOR * tap).copied().unwrap_or(0.0) * FAKTOR as f64;
                    y[0] += x[0] * c;
                    y[1] += x[1] * c;
                }
                hoch.push(y);
                aus.rotate_right(1);
                aus[0] = [saturator(y[0]), saturator(y[1])];
                if phase == 0 {
                    for (x, c) in aus.iter().zip(&h) {
                        soll[0] += x[0] * c;
                        soll[1] += x[1] * c;
                    }
                }
            }
            let mut stelle = 0;
            let y = neu.schritt(l, r, |a, b| {
                assert_eq!(
                    [a.to_bits(), b.to_bits()],
                    hoch[stelle].map(f64::to_bits),
                    "Frame {n}"
                );
                stelle += 1;
                (saturator(a), saturator(b))
            });
            for (a, b) in [(y.0, soll[0] as f32), (y.1, soll[1] as f32)] {
                ungleich += u32::from(a != b);
                assert!(
                    (a - b).abs() <= f32::EPSILON * b.abs(),
                    "Frame {n}: {a} statt {b}"
                );
            }
        }
        assert!(ungleich <= 2, "{ungleich} Werte runden anders");
        let anders = neu.schritt(0.9, 0.9, |a, b| (a * 1.001, b));
        assert_ne!(anders.0.to_bits(), anders.1.to_bits(), "Kontrolle");
    }

    /// Breite Register ändern kein Bit. Ohne AVX2 rechnen beide denselben Weg.
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn breite_register_aendern_kein_bit() {
        let mut breit = Oversampling4x::default();
        let mut schmal = Oversampling4x {
            avx2: false,
            ..Oversampling4x::default()
        };
        let mut z = 1u32;
        for n in 0..10_000 {
            let mut wert = || {
                z ^= z << 13;
                z ^= z >> 17;
                z ^= z << 5;
                (z as f32 / u32::MAX as f32 - 0.5) * 2.4
            };
            let (l, r) = (wert(), wert());
            let [a, b] = [&mut breit, &mut schmal].map(|o| {
                let y = o.schritt(l, r, |a, b| (saturator(a), saturator(b)));
                [y.0.to_bits(), y.1.to_bits()]
            });
            assert_eq!(a, b, "Frame {n}");
        }
    }

    #[test]
    fn polyphasen_ring_stimmt_mit_unabhaengigem_zero_stuffing_und_vollfaltung() {
        let h = filter();
        let x: Vec<f32> = (0..512)
            .map(|n| {
                if n < 160 {
                    ((n * 31 % 97) as f32 - 48.0) / 50.0
                } else {
                    0.0
                }
            })
            .collect();
        let mut nullen = vec![0.0; x.len() * 4];
        for (n, v) in x.iter().enumerate() {
            nullen[n * 4] = f64::from(*v);
        }
        let falte = |input: &[f64]| -> Vec<f64> {
            (0..input.len())
                .map(|n| {
                    h.iter()
                        .enumerate()
                        .filter_map(|(k, c)| if n >= k { Some(input[n - k] * c) } else { None })
                        .sum()
                })
                .collect()
        };
        let geformt: Vec<f64> = falte(&nullen)
            .into_iter()
            .map(|x| (x * 4.0 * 3.0).clamp(-0.891, 0.891))
            .collect();
        let referenz = falte(&geformt);
        let mut o = Oversampling4x::default();
        for (n, &x) in x.iter().enumerate() {
            let y = o.schritt(x, x, |l, r| {
                (
                    (l * 3.0).clamp(-0.891, 0.891),
                    (r * 3.0).clamp(-0.891, 0.891),
                )
            });
            assert!((f64::from(y.0) - referenz[n * 4]).abs() < 1e-6, "Frame {n}");
            assert_eq!(y.0, y.1);
        }
    }
}
