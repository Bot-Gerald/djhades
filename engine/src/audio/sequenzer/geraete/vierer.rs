//! Vier Werte nebeneinander: der kleine Rechenkern, mit dem Phlegethon seine bis zu vierzehn Wellen je Ton liest. Auf
//! x86_64 rechnen die SSE2-Befehle, auf ARM die von NEON: Beide gehören dort zur Grundausstattung (keine Abfrage zur
//! Laufzeit) und geben auf jedem Rechner dieselben Bits; sonst dieselbe Rechnung über Felder.
//!
//! Echtzeit-fest: nur Grundrechenarten auf Werten, kein Zeiger, kein Zugriff auf Speicher.

use core::ops::{Add, Mul, Sub};

#[cfg(target_arch = "x86_64")]
use core::arch::x86_64::{
    __m128, __m128i, __m256, _mm_add_epi32, _mm_add_ps, _mm_and_ps, _mm_and_si128, _mm_andnot_ps,
    _mm_castsi128_ps, _mm_cmpeq_ps, _mm_cmpge_ps, _mm_cvtepi32_ps, _mm_cvtsi32_si128,
    _mm_cvttps_epi32, _mm_div_ps, _mm_loadu_ps, _mm_loadu_si128, _mm_max_ps, _mm_min_ps,
    _mm_movehl_ps, _mm_movelh_ps, _mm_movemask_ps, _mm_mul_epu32, _mm_mul_ps, _mm_or_ps,
    _mm_or_si128, _mm_set1_epi32, _mm_set1_epi64x, _mm_set1_ps, _mm_shuffle_ps, _mm_sll_epi32,
    _mm_slli_epi64, _mm_sqrt_ps, _mm_srl_epi32, _mm_srli_epi64, _mm_storeu_ps, _mm_storeu_si128,
    _mm_sub_ps, _mm_unpackhi_ps, _mm_unpacklo_ps, _mm_xor_si128, _mm256_set_m128,
};

/// Vier Gleitkommazahlen.
#[cfg(target_arch = "x86_64")]
#[derive(Clone, Copy)]
pub struct V4(__m128);
/// Vier ganze Zahlen (Phasen als Bitmuster).
#[cfg(target_arch = "x86_64")]
#[derive(Clone, Copy)]
pub struct I4(__m128i);

// SAFETY für alle Blöcke dieser Hälfte: SSE und SSE2 gehören zu jedem x86_64-Prozessor, die Befehle rechnen nur auf
// ihren Werten; geladen und gespeichert wird ausschließlich über Felder der passenden Größe auf dem Stapel oder aus
// einer Referenz auf vier Werte, ohne Ausrichtungszwang (`loadu`, `storeu`).
#[cfg(target_arch = "x86_64")]
impl V4 {
    #[inline(always)]
    pub fn von(x: &[f32; 4]) -> Self {
        Self(unsafe { _mm_loadu_ps(x.as_ptr()) })
    }

    #[inline(always)]
    pub fn gleich(x: f32) -> Self {
        Self(unsafe { _mm_set1_ps(x) })
    }

    #[inline(always)]
    pub fn feld(self) -> [f32; 4] {
        let mut aus = [0.0f32; 4];
        unsafe { _mm_storeu_ps(aus.as_mut_ptr(), self.0) };
        aus
    }

    #[inline(always)]
    pub fn betrag(self) -> Self {
        Self(unsafe { _mm_and_ps(self.0, _mm_castsi128_ps(_mm_set1_epi32(0x7fff_ffff))) })
    }

    /// Auf `±grenze` begrenzt; was keine Zahl ist, bleibt keine (wie `f32::clamp`).
    #[inline(always)]
    pub fn begrenzt(self, grenze: f32) -> Self {
        Self(unsafe {
            _mm_min_ps(
                _mm_set1_ps(grenze),
                _mm_max_ps(_mm_set1_ps(-grenze), self.0),
            )
        })
    }

    /// Eins mit dem Vorzeichen von `x`, wo dessen Betrag `ab` erreicht, sonst der Wert selbst.
    #[inline(always)]
    pub fn eins_ab(self, x: Self, ab: f32) -> Self {
        Self(unsafe {
            let weit = _mm_cmpge_ps(x.betrag().0, _mm_set1_ps(ab));
            let eins = _mm_or_ps(_mm_and_ps(x.0, _mm_set1_ps(-0.0)), _mm_set1_ps(1.0));
            _mm_or_ps(_mm_and_ps(weit, eins), _mm_andnot_ps(weit, self.0))
        })
    }

    /// Ob die ersten beiden Werte gleich sind.
    #[inline(always)]
    pub fn paar_gleich(self, x: Self) -> bool {
        unsafe { _mm_movemask_ps(_mm_cmpeq_ps(self.0, x.0)) & 3 == 3 }
    }

    /// Die nächste ganze Zahl Richtung null; der Betrag bleibt unter 2³¹.
    #[inline(always)]
    pub fn ganz(self) -> I4 {
        I4(unsafe { _mm_cvttps_epi32(self.0) })
    }

    #[inline(always)]
    pub fn durch(self, x: Self) -> Self {
        Self(unsafe { _mm_div_ps(self.0, x.0) })
    }

    #[inline(always)]
    pub fn wurzel(self) -> Self {
        Self(unsafe { _mm_sqrt_ps(self.0) })
    }

    /// `(a₀, a₁, b₀, b₁)`: die unteren Hälften.
    #[inline(always)]
    pub fn unten(a: Self, b: Self) -> Self {
        Self(unsafe { _mm_movelh_ps(a.0, b.0) })
    }

    /// `(a₂, a₃, b₂, b₃)`: die oberen Hälften.
    #[inline(always)]
    pub fn oben(a: Self, b: Self) -> Self {
        Self(unsafe { _mm_movehl_ps(b.0, a.0) })
    }

    /// `(a₂, a₃, b₀, b₁)`: das Ende des einen, der Anfang des anderen.
    #[inline(always)]
    pub fn naht(a: Self, b: Self) -> Self {
        Self(unsafe { _mm_shuffle_ps::<0b01_00_11_10>(a.0, b.0) })
    }

    /// Aus `[a, b]` die Paare `(a₀, b₀, a₁, b₁)` und `(a₂, b₂, a₃, b₃)`: links und rechts abwechselnd.
    #[inline(always)]
    pub fn verschraenkt(a: Self, b: Self) -> [Self; 2] {
        unsafe {
            [
                Self(_mm_unpacklo_ps(a.0, b.0)),
                Self(_mm_unpackhi_ps(a.0, b.0)),
            ]
        }
    }

    /// Beide in einem Register mit acht Werten, `unten` zuerst.
    #[target_feature(enable = "avx2")]
    #[inline]
    pub fn achter(unten: Self, oben: Self) -> __m256 {
        _mm256_set_m128(oben.0, unten.0)
    }

    /// Vertauscht Zeilen und Spalten.
    #[inline(always)]
    pub fn gewendet(z: [Self; 4]) -> [Self; 4] {
        unsafe {
            let (a, b) = (
                _mm_unpacklo_ps(z[0].0, z[1].0),
                _mm_unpackhi_ps(z[0].0, z[1].0),
            );
            let (c, d) = (
                _mm_unpacklo_ps(z[2].0, z[3].0),
                _mm_unpackhi_ps(z[2].0, z[3].0),
            );
            [
                Self(_mm_movelh_ps(a, c)),
                Self(_mm_movehl_ps(c, a)),
                Self(_mm_movelh_ps(b, d)),
                Self(_mm_movehl_ps(d, b)),
            ]
        }
    }
}

/// Zwei Werte in der unteren Hälfte, darüber null.
impl V4 {
    #[inline(always)]
    pub fn paar(a: f32, b: f32) -> Self {
        Self::von(&[a, b, 0.0, 0.0])
    }

    /// Die ersten beiden Werte.
    #[inline(always)]
    pub fn als_paar(self) -> [f32; 2] {
        let [a, b, ..] = self.feld();
        [a, b]
    }
}

#[cfg(target_arch = "x86_64")]
impl I4 {
    #[inline(always)]
    pub fn von(x: &[u32; 4]) -> Self {
        Self(unsafe { _mm_loadu_si128(x.as_ptr().cast()) })
    }

    #[inline(always)]
    pub fn gleich(x: u32) -> Self {
        Self(unsafe { _mm_set1_epi32(x as i32) })
    }

    #[inline(always)]
    pub fn feld(self) -> [u32; 4] {
        let mut aus = [0u32; 4];
        unsafe { _mm_storeu_si128(aus.as_mut_ptr().cast(), self.0) };
        aus
    }

    /// Summe modulo 2³².
    #[inline(always)]
    pub fn plus(self, x: Self) -> Self {
        Self(unsafe { _mm_add_epi32(self.0, x.0) })
    }

    #[inline(always)]
    pub fn links(self, um: u32) -> Self {
        Self(unsafe { _mm_sll_epi32(self.0, _mm_cvtsi32_si128(um as i32)) })
    }

    #[inline(always)]
    pub fn rechts(self, um: u32) -> Self {
        Self(unsafe { _mm_srl_epi32(self.0, _mm_cvtsi32_si128(um as i32)) })
    }

    #[inline(always)]
    pub fn entweder(self, x: Self) -> Self {
        Self(unsafe { _mm_xor_si128(self.0, x.0) })
    }

    /// Mit Vorzeichen gelesen als Gleitkommazahl.
    #[inline(always)]
    pub fn zahl(self) -> V4 {
        V4(unsafe { _mm_cvtepi32_ps(self.0) })
    }

    /// `(self · x) >> 24` je Zahl, das Produkt in 64 Bit, das Ergebnis modulo 2³².
    #[inline(always)]
    pub fn mal_festkomma(self, x: Self) -> Self {
        Self(unsafe {
            let gerade = _mm_srli_epi64::<24>(_mm_mul_epu32(self.0, x.0));
            let ungerade = _mm_srli_epi64::<24>(_mm_mul_epu32(
                _mm_srli_epi64::<32>(self.0),
                _mm_srli_epi64::<32>(x.0),
            ));
            _mm_or_si128(
                _mm_and_si128(gerade, _mm_set1_epi64x(0xffff_ffff)),
                _mm_slli_epi64::<32>(ungerade),
            )
        })
    }
}

#[cfg(target_arch = "x86_64")]
impl Add for V4 {
    type Output = Self;
    #[inline(always)]
    fn add(self, x: Self) -> Self {
        Self(unsafe { _mm_add_ps(self.0, x.0) })
    }
}

#[cfg(target_arch = "x86_64")]
impl Sub for V4 {
    type Output = Self;
    #[inline(always)]
    fn sub(self, x: Self) -> Self {
        Self(unsafe { _mm_sub_ps(self.0, x.0) })
    }
}

#[cfg(target_arch = "x86_64")]
impl Mul for V4 {
    type Output = Self;
    #[inline(always)]
    fn mul(self, x: Self) -> Self {
        Self(unsafe { _mm_mul_ps(self.0, x.0) })
    }
}

#[cfg(target_arch = "aarch64")]
use core::arch::aarch64::{
    float32x4_t, uint32x4_t, vabsq_f32, vaddq_f32, vaddq_u32, vbslq_f32, vceqq_f32, vcgeq_f32,
    vcombine_f32, vcvtq_f32_s32, vcvtq_s32_f32, vdivq_f32, vdupq_n_f32, vdupq_n_s32, vdupq_n_u32,
    veorq_u32, vget_high_f32, vget_low_f32, vget_low_u32, vgetq_lane_u64, vld1q_f32, vld1q_u32,
    vmaxq_f32, vminq_f32, vmull_high_u32, vmull_u32, vmulq_f32, vreinterpretq_f32_f64,
    vreinterpretq_f64_f32, vreinterpretq_s32_u32, vreinterpretq_u32_s32, vreinterpretq_u64_u32,
    vshlq_u32, vshrn_high_n_u64, vshrn_n_u64, vsqrtq_f32, vst1q_f32, vst1q_u32, vsubq_f32,
    vtrn1q_f32, vtrn2q_f32, vzip1q_f32, vzip1q_f64, vzip2q_f32, vzip2q_f64,
};

#[cfg(target_arch = "aarch64")]
#[derive(Clone, Copy)]
pub struct V4(float32x4_t);
#[cfg(target_arch = "aarch64")]
#[derive(Clone, Copy)]
pub struct I4(uint32x4_t);

// SAFETY für alle Blöcke dieser Fassung: NEON gehört zu jedem 64-Bit-ARM, die Befehle rechnen nur auf ihren Werten;
// geladen und gespeichert wird ausschließlich über Felder und Referenzen auf vier Werte, ohne Ausrichtungszwang.
#[cfg(target_arch = "aarch64")]
impl V4 {
    #[inline(always)]
    pub fn von(x: &[f32; 4]) -> Self {
        Self(unsafe { vld1q_f32(x.as_ptr()) })
    }
    #[inline(always)]
    pub fn gleich(x: f32) -> Self {
        Self(unsafe { vdupq_n_f32(x) })
    }
    #[inline(always)]
    pub fn feld(self) -> [f32; 4] {
        let mut aus = [0.0f32; 4];
        unsafe { vst1q_f32(aus.as_mut_ptr(), self.0) };
        aus
    }
    #[inline(always)]
    pub fn betrag(self) -> Self {
        Self(unsafe { vabsq_f32(self.0) })
    }
    #[inline(always)]
    pub fn begrenzt(self, grenze: f32) -> Self {
        // `vminq` und `vmaxq` reichen weiter, was keine Zahl ist.
        Self(unsafe { vminq_f32(vdupq_n_f32(grenze), vmaxq_f32(vdupq_n_f32(-grenze), self.0)) })
    }
    #[inline(always)]
    pub fn eins_ab(self, x: Self, ab: f32) -> Self {
        Self(unsafe {
            let weit = vcgeq_f32(vabsq_f32(x.0), vdupq_n_f32(ab));
            let eins = vbslq_f32(vdupq_n_u32(0x8000_0000), x.0, vdupq_n_f32(1.0));
            vbslq_f32(weit, eins, self.0)
        })
    }
    #[inline(always)]
    pub fn paar_gleich(self, x: Self) -> bool {
        unsafe { vgetq_lane_u64::<0>(vreinterpretq_u64_u32(vceqq_f32(self.0, x.0))) == u64::MAX }
    }
    #[inline(always)]
    pub fn ganz(self) -> I4 {
        I4(unsafe { vreinterpretq_u32_s32(vcvtq_s32_f32(self.0)) })
    }
    #[inline(always)]
    pub fn durch(self, x: Self) -> Self {
        Self(unsafe { vdivq_f32(self.0, x.0) })
    }
    #[inline(always)]
    pub fn wurzel(self) -> Self {
        Self(unsafe { vsqrtq_f32(self.0) })
    }
    #[inline(always)]
    pub fn unten(a: Self, b: Self) -> Self {
        Self(unsafe { vcombine_f32(vget_low_f32(a.0), vget_low_f32(b.0)) })
    }
    #[inline(always)]
    pub fn oben(a: Self, b: Self) -> Self {
        Self(unsafe { vcombine_f32(vget_high_f32(a.0), vget_high_f32(b.0)) })
    }
    #[inline(always)]
    pub fn naht(a: Self, b: Self) -> Self {
        Self(unsafe { vcombine_f32(vget_high_f32(a.0), vget_low_f32(b.0)) })
    }
    #[inline(always)]
    pub fn verschraenkt(a: Self, b: Self) -> [Self; 2] {
        unsafe { [Self(vzip1q_f32(a.0, b.0)), Self(vzip2q_f32(a.0, b.0))] }
    }
    #[inline(always)]
    pub fn gewendet(z: [Self; 4]) -> [Self; 4] {
        unsafe {
            // Erst je zwei Zeilen Wert für Wert verschränkt, dann in Paaren.
            let a = vreinterpretq_f64_f32(vtrn1q_f32(z[0].0, z[1].0));
            let b = vreinterpretq_f64_f32(vtrn2q_f32(z[0].0, z[1].0));
            let c = vreinterpretq_f64_f32(vtrn1q_f32(z[2].0, z[3].0));
            let d = vreinterpretq_f64_f32(vtrn2q_f32(z[2].0, z[3].0));
            [
                Self(vreinterpretq_f32_f64(vzip1q_f64(a, c))),
                Self(vreinterpretq_f32_f64(vzip1q_f64(b, d))),
                Self(vreinterpretq_f32_f64(vzip2q_f64(a, c))),
                Self(vreinterpretq_f32_f64(vzip2q_f64(b, d))),
            ]
        }
    }
}

#[cfg(target_arch = "aarch64")]
impl I4 {
    #[inline(always)]
    pub fn von(x: &[u32; 4]) -> Self {
        Self(unsafe { vld1q_u32(x.as_ptr()) })
    }
    #[inline(always)]
    pub fn gleich(x: u32) -> Self {
        Self(unsafe { vdupq_n_u32(x) })
    }
    #[inline(always)]
    pub fn feld(self) -> [u32; 4] {
        let mut aus = [0u32; 4];
        unsafe { vst1q_u32(aus.as_mut_ptr(), self.0) };
        aus
    }
    #[inline(always)]
    pub fn plus(self, x: Self) -> Self {
        Self(unsafe { vaddq_u32(self.0, x.0) })
    }
    #[inline(always)]
    pub fn links(self, um: u32) -> Self {
        Self(unsafe { vshlq_u32(self.0, vdupq_n_s32(um as i32)) })
    }
    #[inline(always)]
    pub fn rechts(self, um: u32) -> Self {
        // Nach links um eine negative Weite.
        Self(unsafe { vshlq_u32(self.0, vdupq_n_s32(-(um as i32))) })
    }
    #[inline(always)]
    pub fn entweder(self, x: Self) -> Self {
        Self(unsafe { veorq_u32(self.0, x.0) })
    }
    #[inline(always)]
    pub fn zahl(self) -> V4 {
        V4(unsafe { vcvtq_f32_s32(vreinterpretq_s32_u32(self.0)) })
    }
    #[inline(always)]
    pub fn mal_festkomma(self, x: Self) -> Self {
        Self(unsafe {
            let unten = vmull_u32(vget_low_u32(self.0), vget_low_u32(x.0));
            vshrn_high_n_u64::<24>(vshrn_n_u64::<24>(unten), vmull_high_u32(self.0, x.0))
        })
    }
}

#[cfg(target_arch = "aarch64")]
impl Add for V4 {
    type Output = Self;
    #[inline(always)]
    fn add(self, x: Self) -> Self {
        Self(unsafe { vaddq_f32(self.0, x.0) })
    }
}

#[cfg(target_arch = "aarch64")]
impl Sub for V4 {
    type Output = Self;
    #[inline(always)]
    fn sub(self, x: Self) -> Self {
        Self(unsafe { vsubq_f32(self.0, x.0) })
    }
}

#[cfg(target_arch = "aarch64")]
impl Mul for V4 {
    type Output = Self;
    #[inline(always)]
    fn mul(self, x: Self) -> Self {
        Self(unsafe { vmulq_f32(self.0, x.0) })
    }
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
#[derive(Clone, Copy)]
pub struct V4([f32; 4]);
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
#[derive(Clone, Copy)]
pub struct I4([u32; 4]);

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
impl V4 {
    #[inline(always)]
    pub fn von(x: &[f32; 4]) -> Self {
        Self(*x)
    }
    #[inline(always)]
    pub fn gleich(x: f32) -> Self {
        Self([x; 4])
    }
    #[inline(always)]
    pub fn feld(self) -> [f32; 4] {
        self.0
    }
    #[inline(always)]
    pub fn betrag(self) -> Self {
        Self(self.0.map(f32::abs))
    }
    #[inline(always)]
    pub fn begrenzt(self, grenze: f32) -> Self {
        Self(self.0.map(|x| x.clamp(-grenze, grenze)))
    }
    #[inline(always)]
    pub fn eins_ab(self, x: Self, ab: f32) -> Self {
        Self(core::array::from_fn(|i| {
            if x.0[i].abs() >= ab {
                1.0f32.copysign(x.0[i])
            } else {
                self.0[i]
            }
        }))
    }
    #[inline(always)]
    pub fn paar_gleich(self, x: Self) -> bool {
        self.0[0] == x.0[0] && self.0[1] == x.0[1]
    }
    #[inline(always)]
    pub fn ganz(self) -> I4 {
        I4(self.0.map(|x| x as i32 as u32))
    }
    #[inline(always)]
    pub fn durch(self, x: Self) -> Self {
        Self(core::array::from_fn(|i| self.0[i] / x.0[i]))
    }
    #[inline(always)]
    pub fn wurzel(self) -> Self {
        Self(self.0.map(f32::sqrt))
    }
    #[inline(always)]
    pub fn unten(a: Self, b: Self) -> Self {
        Self([a.0[0], a.0[1], b.0[0], b.0[1]])
    }
    #[inline(always)]
    pub fn oben(a: Self, b: Self) -> Self {
        Self([a.0[2], a.0[3], b.0[2], b.0[3]])
    }
    #[inline(always)]
    pub fn naht(a: Self, b: Self) -> Self {
        Self([a.0[2], a.0[3], b.0[0], b.0[1]])
    }
    #[inline(always)]
    pub fn verschraenkt(a: Self, b: Self) -> [Self; 2] {
        let (a, b) = (a.0, b.0);
        [
            Self([a[0], b[0], a[1], b[1]]),
            Self([a[2], b[2], a[3], b[3]]),
        ]
    }
    #[inline(always)]
    pub fn gewendet(z: [Self; 4]) -> [Self; 4] {
        core::array::from_fn(|i| Self(core::array::from_fn(|j| z[j].0[i])))
    }
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
impl I4 {
    #[inline(always)]
    pub fn von(x: &[u32; 4]) -> Self {
        Self(*x)
    }
    #[inline(always)]
    pub fn gleich(x: u32) -> Self {
        Self([x; 4])
    }
    #[inline(always)]
    pub fn feld(self) -> [u32; 4] {
        self.0
    }
    #[inline(always)]
    pub fn plus(self, x: Self) -> Self {
        Self(core::array::from_fn(|i| self.0[i].wrapping_add(x.0[i])))
    }
    #[inline(always)]
    pub fn links(self, um: u32) -> Self {
        Self(self.0.map(|x| x.checked_shl(um).unwrap_or(0)))
    }
    #[inline(always)]
    pub fn rechts(self, um: u32) -> Self {
        Self(self.0.map(|x| x.checked_shr(um).unwrap_or(0)))
    }
    #[inline(always)]
    pub fn entweder(self, x: Self) -> Self {
        Self(core::array::from_fn(|i| self.0[i] ^ x.0[i]))
    }
    #[inline(always)]
    pub fn zahl(self) -> V4 {
        V4(self.0.map(|x| x as i32 as f32))
    }
    #[inline(always)]
    pub fn mal_festkomma(self, x: Self) -> Self {
        Self(core::array::from_fn(|i| {
            ((u64::from(self.0[i]) * u64::from(x.0[i])) >> 24) as u32
        }))
    }
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
impl Add for V4 {
    type Output = Self;
    #[inline(always)]
    fn add(self, x: Self) -> Self {
        Self(core::array::from_fn(|i| self.0[i] + x.0[i]))
    }
}
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
impl Sub for V4 {
    type Output = Self;
    #[inline(always)]
    fn sub(self, x: Self) -> Self {
        Self(core::array::from_fn(|i| self.0[i] - x.0[i]))
    }
}
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
impl Mul for V4 {
    type Output = Self;
    #[inline(always)]
    fn mul(self, x: Self) -> Self {
        Self(core::array::from_fn(|i| self.0[i] * x.0[i]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Jede Rechnung stimmt mit der einzelnen Zahl überein, Bit für Bit.
    #[test]
    fn vier_rechnen_wie_eine() {
        let a = [1.5f32, -2.25, 0.1, 7.0e3];
        let b = [0.3f32, 4.0, -9.5, 1.0e-3];
        let (va, vb) = (V4::von(&a), V4::von(&b));
        for i in 0..4 {
            assert_eq!((va + vb).feld()[i].to_bits(), (a[i] + b[i]).to_bits());
            assert_eq!((va - vb).feld()[i].to_bits(), (a[i] - b[i]).to_bits());
            assert_eq!((va * vb).feld()[i].to_bits(), (a[i] * b[i]).to_bits());
            assert_eq!(va.betrag().feld()[i], a[i].abs());
            assert_eq!(va.ganz().feld()[i], a[i] as i32 as u32);
            assert_eq!(va.begrenzt(1.75).feld()[i], a[i].clamp(-1.75, 1.75));
            let eins = if a[i].abs() >= 1.5 {
                a[i].signum()
            } else {
                b[i]
            };
            assert_eq!(vb.eins_ab(va, 1.5).feld()[i], eins);
        }
        assert!(V4::gleich(f32::NAN).begrenzt(1.0).feld()[0].is_nan());
        assert_eq!(V4::paar(3.0, -4.0).als_paar(), [3.0, -4.0]);
        assert!(va.paar_gleich(V4::von(&[1.5, -2.25, 0.0, 0.0])) && !va.paar_gleich(vb));
        assert!(!V4::paar(1.0, 2.0).paar_gleich(V4::paar(1.0, 3.0)));
        assert!(!V4::paar(1.0, f32::NAN).paar_gleich(V4::paar(1.0, f32::NAN)));
        for i in 0..4 {
            let q = va.betrag().durch(vb).feld()[i];
            assert_eq!(q.to_bits(), (a[i].abs() / b[i]).to_bits());
            assert_eq!(
                va.betrag().wurzel().feld()[i].to_bits(),
                a[i].abs().sqrt().to_bits()
            );
        }
        assert_eq!(V4::unten(va, vb).feld(), [a[0], a[1], b[0], b[1]]);
        assert_eq!(V4::oben(va, vb).feld(), [a[2], a[3], b[2], b[3]]);
        assert_eq!(V4::naht(va, vb).feld(), [a[2], a[3], b[0], b[1]]);
        let [l, r] = V4::verschraenkt(va, vb);
        assert_eq!(l.feld(), [a[0], b[0], a[1], b[1]]);
        assert_eq!(r.feld(), [a[2], b[2], a[3], b[3]]);
        let z: [[f32; 4]; 4] =
            core::array::from_fn(|i| core::array::from_fn(|j| (10 * i + j) as f32));
        let w = V4::gewendet([
            V4::von(&z[0]),
            V4::von(&z[1]),
            V4::von(&z[2]),
            V4::von(&z[3]),
        ]);
        for i in 0..4 {
            assert_eq!(w[i].feld(), [z[0][i], z[1][i], z[2][i], z[3][i]]);
        }

        let p = [0u32, 0x8000_0001, 0xffff_ffff, 123_456_789];
        let q = [16_777_216u32, 134_217_727, 20_000_000, 50_331_648];
        let (ip, iq) = (I4::von(&p), I4::von(&q));
        for i in 0..4 {
            assert_eq!(ip.plus(iq).feld()[i], p[i].wrapping_add(q[i]));
            assert_eq!(ip.links(11).feld()[i], p[i] << 11);
            assert_eq!(ip.rechts(21).feld()[i], p[i] >> 21);
            assert_eq!(ip.entweder(iq).feld()[i], p[i] ^ q[i]);
            assert_eq!(ip.zahl().feld()[i], p[i] as i32 as f32);
            assert_eq!(
                ip.mal_festkomma(iq).feld()[i],
                ((u64::from(p[i]) * u64::from(q[i])) >> 24) as u32
            );
        }
        assert_eq!(V4::gleich(2.5).feld(), [2.5; 4]);
        assert_eq!(I4::gleich(77).feld(), [77; 4]);
    }
}
