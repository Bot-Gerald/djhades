//! Der Lesekern des Probenspielers: kurzer Fenster-Sinc (Kaiser), `P + 1` vorab gerechnete Zeilen, zwischen zwei
//! Nachbarzeilen linear gemischt — dasselbe Verfahren wie `dsp/bank.rs`, aber 16 statt 120 Koeffizienten, 16-Bit-PCM direkt
//! aus der Bank und sechzehn Frames je Ruf. Vier Stufen nach dem Leseschritt, damit Hochstimmen nicht faltet.
//!
//! `Kerntafel::bauen` läuft im Steuerpfad (alloziert, 153 KB bei Stereo). `lies_takt` läuft im Callback: nur Rechnen,
//! jeder Zugriff geprüft; ein Fenster außerhalb der Bank trägt Stille bei.

/// So viele Frames rechnet ein Kontrolltakt.
pub const TAKT: usize = 16;
/// Höchster Leseschritt (+24 Halbtöne): 16 · 4 + 32 Frames Vorgriff bleiben unter den 128 Schutzframes der Bank.
pub const SCHRITT_MAX: f64 = 4.0;

/// (höchster Schritt, Koeffizienten, Grenze in Teilen der Rate, Kaiser-β, Zweierpotenz der Phasen).
const STUFEN: [(f64, usize, f64, f64, u32); 4] = [
    (1.336, 16, 0.46, 9.0, 8),
    (1.70, 24, 0.31, 8.5, 7),
    (2.05, 32, 0.235, 8.5, 7),
    (SCHRITT_MAX, 64, 0.12, 8.5, 7),
];

#[derive(Debug)]
struct Stufe {
    taps: usize,
    bits: u32,
    /// `2^bits + 1` Zeilen; bei Stereo steht jeder Koeffizient doppelt (L R L R), passend zum verschachtelten PCM.
    zeilen: Box<[f32]>,
}

#[derive(Debug)]
pub struct Kerntafel {
    stufen: [Stufe; 4],
    stereo: bool,
    #[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
    avx2: bool,
}

/// Ein Leseauftrag für einen Takt: Stelle und Schritt als 32.32-Festkomma, Verstärkung links/rechts mit Rampe.
#[derive(Debug, Clone, Copy)]
pub struct Auftrag {
    pub stelle: u64,
    pub schritt: u64,
    pub stufe: usize,
    pub g: [f32; 2],
    pub dg: [f32; 2],
}

fn bessel_i0(x: f64) -> f64 {
    let (mut s, mut t, mut k) = (1.0, 1.0, 1.0);
    while t > 1e-15 * s && k < 200.0 {
        t *= (x / (2.0 * k)) * (x / (2.0 * k));
        s += t;
        k += 1.0;
    }
    s
}

impl Stufe {
    fn bauen(taps: usize, grenze: f64, beta: f64, bits: u32, kanaele: usize) -> Self {
        let phasen = 1usize << bits;
        let halb = taps as f64 / 2.0;
        let i0 = bessel_i0(beta);
        let mut zeilen = Vec::with_capacity((phasen + 1) * taps * kanaele);
        for k in 0..=phasen {
            let bruch = k as f64 / phasen as f64;
            let zeile: Vec<f64> = (0..taps)
                .map(|n| {
                    let x = n as f64 - (halb - 1.0) - bruch;
                    let y = 2.0 * grenze * x;
                    let sinc = if y.abs() < 1e-12 {
                        1.0
                    } else {
                        (std::f64::consts::PI * y).sin() / (std::f64::consts::PI * y)
                    };
                    sinc * bessel_i0(beta * (1.0 - (x / halb) * (x / halb)).max(0.0).sqrt()) / i0
                })
                .collect();
            let summe: f64 = zeile.iter().sum();
            for c in zeile {
                for _ in 0..kanaele {
                    zeilen.push((c / summe) as f32);
                }
            }
        }
        Self {
            taps,
            bits,
            zeilen: zeilen.into_boxed_slice(),
        }
    }
}

impl Kerntafel {
    /// Steuerpfad: baut die Zeilen für ein- oder zweikanalige Banken und fragt einmal, ob der Prozessor AVX2 kann.
    pub fn bauen(kanaele: usize) -> Self {
        let k = kanaele.clamp(1, 2);
        #[cfg(target_arch = "x86_64")]
        let avx2 = std::arch::is_x86_feature_detected!("avx2");
        #[cfg(not(target_arch = "x86_64"))]
        let avx2 = false;
        Self {
            stufen: STUFEN.map(|(_, t, g, b, p)| Stufe::bauen(t, g, b, p, k)),
            stereo: k == 2,
            avx2,
        }
    }

    /// Nur Tests: denselben Kern ohne AVX2 rechnen (Beleg der Bitgleichheit).
    #[cfg(test)]
    pub fn ohne_avx2(mut self) -> Self {
        self.avx2 = false;
        self
    }

    /// Callback: die Stufe zum Leseschritt des Zieltons (nicht des Vibratos, sonst wechselte sie im Ton).
    #[inline]
    pub fn stufe(schritt: f64) -> usize {
        STUFEN.iter().position(|s| schritt <= s.0).unwrap_or(3)
    }

    /// Callback: sechzehn Frames lesen und auf `aus` addieren.
    #[inline]
    pub fn lies_takt(&self, pcm: &[i16], a: &Auftrag, aus: &mut [[f32; 2]; TAKT]) {
        self.hole_vorab(pcm, a);
        #[cfg(target_arch = "x86_64")]
        if self.avx2 {
            // SAFETY: `avx2` ist nur wahr, wenn `is_x86_feature_detected!` es beim Bau dieser Tafel bestätigt hat.
            return unsafe { self.waehle_avx2(pcm, a, aus) };
        }
        self.waehle::<false>(pcm, a, aus);
    }

    /// Die Bank ist zu groß für den Zwischenspeicher, und bis zu 36 Leseströme zugleich überfordern den Vorabruf des
    /// Prozessors: Jeder Takt bestellt die Zeilen, die derselbe Leser im nächsten Takt braucht.
    #[inline(always)]
    #[cfg_attr(not(target_arch = "x86_64"), allow(unused_variables))]
    fn hole_vorab(&self, pcm: &[i16], a: &Auftrag) {
        #[cfg(target_arch = "x86_64")]
        {
            let k = 1 + usize::from(self.stereo);
            let mitte =
                (a.stelle.wrapping_add(a.schritt.wrapping_mul(TAKT as u64)) >> 32) as usize * k;
            let zeilen = 1 + (a.schritt >> 32) as usize;
            for z in 0..zeilen.min(4) {
                if let Some(x) = pcm.get(mitte + 16 * k + 32 * z) {
                    // SAFETY: Zeiger auf ein vorhandenes Element; ein Vorabruf liest und schreibt nichts Sichtbares.
                    unsafe {
                        std::arch::x86_64::_mm_prefetch::<{ std::arch::x86_64::_MM_HINT_T0 }>(
                            std::ptr::from_ref(x).cast(),
                        )
                    };
                }
            }
        }
    }

    /// Derselbe Rechenweg acht Werte breit. Reihenfolge und Rundung bleiben gleich (kein FMA), darum bitgleich.
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    fn waehle_avx2(&self, pcm: &[i16], a: &Auftrag, aus: &mut [[f32; 2]; TAKT]) {
        self.waehle::<true>(pcm, a, aus);
    }

    /// `AVX` darf nur [`Self::waehle_avx2`] setzen.
    #[inline(always)]
    fn waehle<const AVX: bool>(&self, pcm: &[i16], a: &Auftrag, aus: &mut [[f32; 2]; TAKT]) {
        let s = &self.stufen[a.stufe.min(3)];
        match (self.stereo, s.taps) {
            (true, 16) => lies::<32, 2, AVX>(s, pcm, a, aus),
            (true, 24) => lies::<48, 2, AVX>(s, pcm, a, aus),
            (true, 32) => lies::<64, 2, AVX>(s, pcm, a, aus),
            (true, _) => lies::<128, 2, AVX>(s, pcm, a, aus),
            (false, 16) => lies::<16, 1, AVX>(s, pcm, a, aus),
            (false, 24) => lies::<24, 1, AVX>(s, pcm, a, aus),
            (false, 32) => lies::<32, 1, AVX>(s, pcm, a, aus),
            (false, _) => lies::<64, 1, AVX>(s, pcm, a, aus),
        }
    }
}

/// Acht Teilsummen in fester Reihenfolge, dann `(0 + 4) + (2 + 6)` und `(1 + 5) + (3 + 7)`; bei Stereo ist das links
/// und rechts. `za` und `zb` sind die beiden Nachbarzeilen, `eta` ihr Mischwert.
#[inline(always)]
fn falte(za: &[f32], zb: &[f32], x: &[i16], eta: f32) -> [f32; 2] {
    let mut t = [0.0f32; 8];
    for ((ca, cb), x) in za
        .as_chunks::<8>()
        .0
        .iter()
        .zip(zb.as_chunks::<8>().0)
        .zip(x.as_chunks::<8>().0)
    {
        for i in 0..8 {
            t[i] += (ca[i] + eta * (cb[i] - ca[i])) * f32::from(x[i]);
        }
    }
    [(t[0] + t[4]) + (t[2] + t[6]), (t[1] + t[5]) + (t[3] + t[7])]
}

/// [`falte`] mit acht Werten je Befehl.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
#[inline]
fn falte_avx2(za: &[f32], zb: &[f32], x: &[i16], eta: f32) -> [f32; 2] {
    use std::arch::x86_64::*;
    let e = _mm256_set1_ps(eta);
    let mut t = _mm256_setzero_ps();
    for ((ca, cb), x) in za
        .as_chunks::<8>()
        .0
        .iter()
        .zip(zb.as_chunks::<8>().0)
        .zip(x.as_chunks::<8>().0)
    {
        // SAFETY: jeder Zeiger kommt aus einem Verweis auf genau acht Werte; `loadu` verlangt keine Ausrichtung.
        let (a, b, x) = unsafe {
            (
                _mm256_loadu_ps(ca.as_ptr()),
                _mm256_loadu_ps(cb.as_ptr()),
                _mm_loadu_si128(x.as_ptr().cast()),
            )
        };
        let c = _mm256_add_ps(a, _mm256_mul_ps(e, _mm256_sub_ps(b, a)));
        t = _mm256_add_ps(
            t,
            _mm256_mul_ps(c, _mm256_cvtepi32_ps(_mm256_cvtepi16_epi32(x))),
        );
    }
    let s = _mm_add_ps(_mm256_castps256_ps128(t), _mm256_extractf128_ps::<1>(t));
    let p = _mm_add_ps(s, _mm_movehl_ps(s, s));
    [_mm_cvtss_f32(p), _mm_cvtss_f32(_mm_shuffle_ps::<1>(p, p))]
}

/// `W` = Koeffizienten mal Kanäle `K`.
#[inline(always)]
fn lies<const W: usize, const K: usize, const AVX: bool>(
    s: &Stufe,
    pcm: &[i16],
    a: &Auftrag,
    aus: &mut [[f32; 2]; TAKT],
) {
    let halb = W / K / 2;
    let (mut stelle, mut g) = (a.stelle, a.g);
    for f in aus.iter_mut() {
        let ganz = (stelle >> 32) as usize;
        let bruch = stelle as u32;
        let zeile = (bruch >> (32 - s.bits)) as usize;
        let eta = (bruch << s.bits) as f32 * (1.0 / 4_294_967_296.0);
        let fenster = (ganz + 1)
            .checked_sub(halb)
            .and_then(|n| pcm.get(n * K..n * K + W));
        if let (Some(x), Some(z)) = (fenster, s.zeilen.get(zeile * W..(zeile + 2) * W)) {
            let (za, zb) = z.split_at(W);
            #[cfg(target_arch = "x86_64")]
            let [l, r] = if AVX {
                // SAFETY: `AVX` setzt nur `waehle_avx2`, und das läuft nur nach bestätigter Erkennung.
                unsafe { falte_avx2(za, zb, x, eta) }
            } else {
                falte(za, zb, x, eta)
            };
            #[cfg(not(target_arch = "x86_64"))]
            let [l, r] = falte(za, zb, x, eta);
            let (l, r) = if K == 2 { (l, r) } else { (l + r, l + r) };
            f[0] += g[0] * l;
            f[1] += g[1] * r;
        }
        g[0] += a.dg[0];
        g[1] += a.dg[1];
        stelle = stelle.wrapping_add(a.schritt);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auftrag(ab: usize, schritt: f64) -> Auftrag {
        Auftrag {
            stelle: (ab as u64) << 32,
            schritt: (schritt * 4_294_967_296.0) as u64,
            stufe: Kerntafel::stufe(schritt),
            g: [1.0; 2],
            dg: [0.0; 2],
        }
    }

    /// Ein Sinus in 16 Bit, `je_frame` Umläufe je Frame, auf allen Kanälen gleich.
    fn sinus(je_frame: f64, kanaele: usize) -> Vec<i16> {
        (0..4_096)
            .flat_map(|n| {
                let y = (std::f64::consts::TAU * je_frame * n as f64).sin() * 20_000.0;
                std::iter::repeat_n(y.round() as i16, kanaele)
            })
            .collect()
    }

    /// Beide Rechenwege geben dieselben Bits: Sonst klänge derselbe Render auf einem anderen Rechner anders.
    #[test]
    fn avx2_und_skalar_sind_bitgleich() {
        let mut zufall = 1u32;
        let mut rauschen = |n: usize| -> Vec<i16> {
            (0..n)
                .map(|_| {
                    zufall = zufall.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (zufall >> 16) as i16
                })
                .collect()
        };
        for kanaele in [1, 2] {
            let pcm = rauschen(4_096 * kanaele);
            let (breit, schmal) = (
                Kerntafel::bauen(kanaele),
                Kerntafel::bauen(kanaele).ohne_avx2(),
            );
            for schritt in [0.7313, 1.5, 1.9, 3.7] {
                let a = Auftrag {
                    stelle: (300 << 32) + 0x1234_5678,
                    g: [0.7, 0.4],
                    dg: [0.001, -0.002],
                    ..auftrag(0, schritt)
                };
                let (mut x, mut y) = ([[0.0f32; 2]; TAKT], [[0.0f32; 2]; TAKT]);
                breit.lies_takt(&pcm, &a, &mut x);
                schmal.lies_takt(&pcm, &a, &mut y);
                assert!(x.iter().flatten().any(|v| v.abs() > 100.0), "Stille");
                let bits = |w: [[f32; 2]; TAKT]| w.map(|f| f.map(f32::to_bits));
                assert_eq!(bits(x), bits(y), "{kanaele} Kanäle, Schritt {schritt}");
            }
        }
    }

    /// Der Kern liest die Stelle, die verlangt ist, mit Verstärkung 1 — in jeder Stufe, mono und stereo.
    #[test]
    fn ein_tiefer_ton_kommt_an_seiner_stelle_heraus() {
        let je_frame = 0.01;
        for kanaele in [1, 2] {
            let (k, pcm) = (Kerntafel::bauen(kanaele), sinus(je_frame, kanaele));
            for schritt in [0.5, 1.0, 1.6, 2.0, 4.0] {
                let mut aus = [[0.0f32; 2]; TAKT];
                k.lies_takt(&pcm, &auftrag(500, schritt), &mut aus);
                // Mono liegt gleich auf beiden Seiten.
                for (n, f) in aus.iter().enumerate() {
                    let ort = 500.0 + n as f64 * schritt;
                    let soll = (std::f64::consts::TAU * je_frame * ort).sin() * 20_000.0;
                    for seite in f {
                        assert!(
                            (f64::from(*seite) - soll).abs() < 200.0,
                            "{kanaele} Kanäle, Schritt {schritt}, Frame {n}: {seite} statt {soll}"
                        );
                    }
                }
            }
        }
    }

    /// Hochgespielt faltet nichts zurück: Was über der halben Rate läge, ist weg. Kontrolle: Mit der ersten Stufe
    /// gelesen kommt derselbe Ton als Spiegel durch.
    #[test]
    fn hochgespielt_faltet_nichts_zurueck() {
        let (k, pcm) = (Kerntafel::bauen(1), sinus(0.42, 1));
        let spitze = |stufe: usize| {
            let mut hoechstens = 0.0f32;
            for takt in 0..20 {
                let mut aus = [[0.0f32; 2]; TAKT];
                let a = Auftrag {
                    stufe,
                    ..auftrag(500 + takt * 2 * TAKT, 2.0)
                };
                k.lies_takt(&pcm, &a, &mut aus);
                hoechstens = aus.iter().fold(hoechstens, |m, f| m.max(f[0].abs()));
            }
            hoechstens / 20_000.0
        };
        assert!(spitze(Kerntafel::stufe(2.0)) < 0.001, "unter -60 dB");
        assert!(spitze(0) > 0.1, "Kontrolle");
    }

    /// Ein Fenster, das aus der Bank ragt, trägt Stille bei und bricht nicht ab.
    #[test]
    fn ausserhalb_der_bank_ist_stille() {
        let (k, pcm) = (Kerntafel::bauen(2), sinus(0.01, 2));
        for ab in [0, 4_095, 100_000, usize::MAX >> 34] {
            let mut aus = [[0.0f32; 2]; TAKT];
            k.lies_takt(&pcm, &auftrag(ab, 4.0), &mut aus);
            assert!(aus.iter().flatten().all(|v| v.is_finite()));
            if ab > 4_000 {
                assert_eq!(aus, [[0.0; 2]; TAKT], "ab {ab}");
            }
        }
    }
}
