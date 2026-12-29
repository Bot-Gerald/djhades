//! State-Variable-Filter nach Simper/Zavalishin (TPT/ZDF).
//!
//! Echtzeit-Zone.
//!
//! Die eine Filter-Primitive des Projekts. Aus demselben Kern kommen Tiefpass,
//! Hochpass, Bandpass, Notch, Glocke und Kuhschwanz — über nichts als drei
//! Mischfaktoren am Ausgang.

/// Untere Grenze der Eckfrequenz.
const MIN_FC_HZ: f32 = 10.0;

/// Obere Grenze als Anteil der Abtastrate.
///
/// Pflicht, keine Vorsicht: `g = tan(π·fc/fs)` läuft bei `fc → fs/2` gegen
/// unendlich. Bei `0,49·fs` ist `g` schon 31,8, bei `0,499·fs` bereits 318.
const MAX_FC_ANTEIL: f32 = 0.49;

/// Butterworth-Güte: der flachste Durchlassbereich ohne Überhöhung.
pub const Q_BUTTERWORTH: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// Die Koeffizienten eines Filters. Werden im Steuer-Pfad gerechnet, nicht
/// je Sample — `tan` im Callback wäre Verschwendung.
#[derive(Debug, Clone, Copy)]
pub struct SvfKoeffizienten {
    a1: f32,
    a2: f32,
    a3: f32,
    m0: f32,
    m1: f32,
    m2: f32,
}

impl SvfKoeffizienten {
    /// Gemeinsamer Kern: aus `g`, `k` und der Ausgangsmischung.
    #[inline]
    fn kern(g: f32, k: f32, m0: f32, m1: f32, m2: f32) -> Self {
        let a1 = 1.0 / (1.0 + g * (g + k));
        Self {
            a1,
            a2: g * a1,
            a3: g * g * a1,
            m0,
            m1,
            m2,
        }
    }

    /// Der Weg zu `ziel` in `n` gleichen Schritten, für [`Self::geh`]. Beide müssen dieselbe Filterart sein.
    #[inline]
    pub fn schritt_nach(&self, ziel: &Self, n: f32) -> [f32; 3] {
        [
            (ziel.a1 - self.a1) / n,
            (ziel.a2 - self.a2) / n,
            (ziel.a3 - self.a3) / n,
        ]
    }

    /// Ein Schritt auf diesem Weg: Der Filter wandert gerade statt in Stufen. Echtzeit-fest: drei Additionen.
    #[inline(always)]
    pub fn geh(&mut self, schritt: &[f32; 3]) {
        self.a1 += schritt[0];
        self.a2 += schritt[1];
        self.a3 += schritt[2];
    }

    pub fn tiefpass(fs: f32, fc: f32, q: f32) -> Self {
        Self::kern(g_aus(fs, fc), 1.0 / guete(q), 0.0, 0.0, 1.0)
    }

    pub fn hochpass(fs: f32, fc: f32, q: f32) -> Self {
        let k = 1.0 / guete(q);
        Self::kern(g_aus(fs, fc), k, 1.0, -k, -1.0)
    }

    pub fn bandpass(fs: f32, fc: f32, q: f32) -> Self {
        Self::kern(g_aus(fs, fc), 1.0 / guete(q), 0.0, 1.0, 0.0)
    }

    /// Bandpass mit Einheitsverstärkung am Gipfel.
    ///
    /// Derselbe Kern, nur ein anderer Mischfaktor: `m1 = k = 1/Q` statt 1.
    /// [`SvfKoeffizienten::bandpass`] verstärkt am Gipfel um genau `Q` — bei Q = 4
    /// wären das +12 dB, und ein Kanalfilter, der beim Aufdrehen der Resonanz lauter
    /// wird, treibt den Master ins Klemmen.
    pub fn bandpass_normiert(fs: f32, fc: f32, q: f32) -> Self {
        let k = 1.0 / guete(q);
        Self::kern(g_aus(fs, fc), k, 0.0, k, 0.0)
    }

    /// Glocke: hebt oder senkt um `db` an der Mittenfrequenz, weit daneben ändert sie nichts.
    pub fn glocke(fs: f32, fc: f32, q: f32, db: f32) -> Self {
        let a = 10.0f32.powf(db / 40.0);
        let k = 1.0 / (guete(q) * a);
        Self::kern(g_aus(fs, fc), k, 1.0, k * (a * a - 1.0), 0.0)
    }

    /// Kuhschwanz oben: `db` weit über der Eckfrequenz, die Hälfte davon an ihr, darunter nichts.
    pub fn kuhschwanz_hoch(fs: f32, fc: f32, q: f32, db: f32) -> Self {
        let a = 10.0f32.powf(db / 40.0);
        let k = 1.0 / guete(q);
        Self::kern(
            g_aus(fs, fc) * a.sqrt(),
            k,
            a * a,
            k * (1.0 - a) * a,
            1.0 - a * a,
        )
    }

    /// Allpass: lässt jede Frequenz mit gleichem Pegel durch und dreht nur
    /// die Phase.
    ///
    /// Klingt nach nichts und ist trotzdem nötig: Im Drei-Band-Crossover durchläuft das
    /// untere Band nur eine Weiche, die beiden oberen zwei.
    pub fn allpass(fs: f32, fc: f32, q: f32) -> Self {
        let k = 1.0 / guete(q);
        Self::kern(g_aus(fs, fc), k, 1.0, -2.0 * k, 0.0)
    }
}

// `g_aus` ist die einzige Stelle im Haus, an der `tan` steht. Ein Zaehler darauf
// macht die Zusicherung "ein ruhender Filter rechnet keine Koeffizienten"
// pruefbar; eine Zeitmessung koennte das nicht, sie haengt an der Maschine.
#[cfg(test)]
thread_local! {
    pub(crate) static TAN_RUFE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Setzt den Zaehler dieses Threads zurueck.
#[cfg(test)]
pub(crate) fn tan_rufe_nullen() {
    TAN_RUFE.with(|c| c.set(0));
}

#[cfg(test)]
pub(crate) fn tan_rufe() -> u32 {
    TAN_RUFE.with(|c| c.get())
}

/// `g = tan(π·fc/fs)`, mit erzwungener Begrenzung der Eckfrequenz.
#[inline]
fn g_aus(fs: f32, fc: f32) -> f32 {
    #[cfg(test)]
    TAN_RUFE.with(|c| c.set(c.get() + 1));
    let fs = if fs.is_finite() && fs > 0.0 {
        fs
    } else {
        48_000.0
    };
    let fc = if fc.is_finite() { fc } else { MIN_FC_HZ };
    // Die Nyquist-Grenze bindet immer, die Mindestfrequenz gibt nach. `f32::clamp` panikt, wenn `min > max` — und
    // `MIN_FC_HZ` liegt über `0,49 · fs`, sobald die Abtastrate unter 20,41 Hz fällt.
    let hoch = MAX_FC_ANTEIL * fs;
    let tief = MIN_FC_HZ.min(hoch);
    let fc = fc.clamp(tief, hoch);
    (std::f32::consts::PI * fc / fs).tan()
}

/// Hält die Güte im sinnvollen Bereich. `q = 0` wäre eine Division durch null.
#[inline]
fn guete(q: f32) -> f32 {
    if q.is_finite() {
        q.clamp(0.05, 40.0)
    } else {
        Q_BUTTERWORTH
    }
}

/// Der Filterzustand.
#[derive(Debug, Clone, Copy, Default)]
pub struct Svf {
    ic1eq: f32,
    ic2eq: f32,
}

impl Svf {
    pub fn neu() -> Self {
        Self::default()
    }

    /// Ein Sample. Fünf Multiplikationen, sechs Additionen, kein Sprung.
    #[inline(always)]
    pub fn schritt(&mut self, v0: f32, c: &SvfKoeffizienten) -> f32 {
        let v3 = v0 - self.ic2eq;
        let v1 = c.a1 * self.ic1eq + c.a2 * v3;
        let v2 = self.ic2eq + c.a2 * self.ic1eq + c.a3 * v3;
        self.ic1eq = 2.0 * v1 - self.ic1eq;
        self.ic2eq = 2.0 * v2 - self.ic2eq;
        c.m0 * v0 + c.m1 * v1 + c.m2 * v2
    }

    /// Zwei voneinander getrennte Kanalzustaende, dieselbe Rechenfolge je Kanal.
    #[inline(always)]
    pub fn schritt_stereo(
        links: &mut Self,
        rechts: &mut Self,
        x_l: f32,
        x_r: f32,
        c_l: &SvfKoeffizienten,
        c_r: &SvfKoeffizienten,
    ) -> (f32, f32) {
        let v3_l = x_l - links.ic2eq;
        let v3_r = x_r - rechts.ic2eq;
        let v1_l = c_l.a1 * links.ic1eq + c_l.a2 * v3_l;
        let v1_r = c_r.a1 * rechts.ic1eq + c_r.a2 * v3_r;
        let v2_l = links.ic2eq + c_l.a2 * links.ic1eq + c_l.a3 * v3_l;
        let v2_r = rechts.ic2eq + c_r.a2 * rechts.ic1eq + c_r.a3 * v3_r;
        links.ic1eq = 2.0 * v1_l - links.ic1eq;
        rechts.ic1eq = 2.0 * v1_r - rechts.ic1eq;
        links.ic2eq = 2.0 * v2_l - links.ic2eq;
        rechts.ic2eq = 2.0 * v2_r - rechts.ic2eq;
        (
            c_l.m0 * x_l + c_l.m1 * v1_l + c_l.m2 * v2_l,
            c_r.m0 * x_r + c_r.m1 * v1_r + c_r.m2 * v2_r,
        )
    }

    /// Vier unabhaengige Filter; jede Lane behaelt ihre skalare f32-Reihenfolge.
    /// LP/HP und L/R der Weiche werden gemeinsam gerechnet, ohne Zustandsteilung.
    #[cfg(test)]
    #[inline(always)]
    pub(crate) fn schritt_vier(
        z: [&mut Self; 4],
        x: [f32; 4],
        c: [&SvfKoeffizienten; 4],
    ) -> [f32; 4] {
        #[cfg(target_arch = "x86_64")]
        {
            use std::arch::x86_64::{
                _mm_add_ps, _mm_mul_ps, _mm_set1_ps, _mm_setr_ps, _mm_storeu_ps, _mm_sub_ps,
            };
            // SAFETY: SSE gehoert zur x86_64-Basis. setr liest feste Werte;
            // storeu schreibt genau vier Werte in lokale Viererarrays.
            // Keine Zeiger auf Filterzustaende, keine Ausrichtungsvoraussetzung,
            // keine FMA, keine horizontale Operation und kein MXCSR-Eingriff.
            unsafe {
                let v0 = _mm_setr_ps(x[0], x[1], x[2], x[3]);
                let i1 = _mm_setr_ps(z[0].ic1eq, z[1].ic1eq, z[2].ic1eq, z[3].ic1eq);
                let i2 = _mm_setr_ps(z[0].ic2eq, z[1].ic2eq, z[2].ic2eq, z[3].ic2eq);
                let a1 = _mm_setr_ps(c[0].a1, c[1].a1, c[2].a1, c[3].a1);
                let a2 = _mm_setr_ps(c[0].a2, c[1].a2, c[2].a2, c[3].a2);
                let a3 = _mm_setr_ps(c[0].a3, c[1].a3, c[2].a3, c[3].a3);
                let m0 = _mm_setr_ps(c[0].m0, c[1].m0, c[2].m0, c[3].m0);
                let m1 = _mm_setr_ps(c[0].m1, c[1].m1, c[2].m1, c[3].m1);
                let m2 = _mm_setr_ps(c[0].m2, c[1].m2, c[2].m2, c[3].m2);
                let v3 = _mm_sub_ps(v0, i2);
                let v1 = _mm_add_ps(_mm_mul_ps(a1, i1), _mm_mul_ps(a2, v3));
                let v2 = _mm_add_ps(_mm_add_ps(i2, _mm_mul_ps(a2, i1)), _mm_mul_ps(a3, v3));
                let two = _mm_set1_ps(2.0);
                let next1 = _mm_sub_ps(_mm_mul_ps(two, v1), i1);
                let next2 = _mm_sub_ps(_mm_mul_ps(two, v2), i2);
                let y = _mm_add_ps(
                    _mm_add_ps(_mm_mul_ps(m0, v0), _mm_mul_ps(m1, v1)),
                    _mm_mul_ps(m2, v2),
                );
                let mut n1 = [0.0; 4];
                let mut n2 = [0.0; 4];
                let mut result = [0.0; 4];
                _mm_storeu_ps(n1.as_mut_ptr(), next1);
                _mm_storeu_ps(n2.as_mut_ptr(), next2);
                _mm_storeu_ps(result.as_mut_ptr(), y);
                for (i, state) in z.into_iter().enumerate() {
                    state.ic1eq = n1[i];
                    state.ic2eq = n2[i];
                }
                result
            }
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            let [a, b, d, e] = z;
            [
                a.schritt(x[0], c[0]),
                b.schritt(x[1], c[1]),
                d.schritt(x[2], c[2]),
                e.schritt(x[3], c[3]),
            ]
        }
    }

    /// Die Schwelle liegt bei −120 dBFS. Darunter ist der Rest weit unter dem
    /// Rauschen jeder Soundkarte, und das Rendern darf abgekürzt werden.
    #[inline]
    pub fn ist_still(&self) -> bool {
        self.ic1eq.abs() < 1e-6 && self.ic2eq.abs() < 1e-6
    }

    /// Nötig beim Wechsel der Filterart: Ein Hochpass, der die Zustände eines
    /// Tiefpasses erbt, gibt für einige Millisekunden Unsinn aus.
    #[inline]
    pub fn zuruecksetzen(&mut self) {
        self.ic1eq = 0.0;
        self.ic2eq = 0.0;
    }

    /// Ausgeklungenes und Unsinn auf null; wahr, wenn der Filter danach in Ruhe ist.
    #[inline]
    pub(super) fn raeume(&mut self) -> bool {
        let mut z = [[self.ic1eq, self.ic2eq]];
        let leer = super::bewegung::raeume(&mut z);
        [[self.ic1eq, self.ic2eq]] = z;
        leer
    }

    /// Einmal je Block: räumt Denormals und hängengebliebene NaN/Inf weg.
    #[inline]
    pub fn saeubere(&mut self) {
        if !self.ic1eq.is_finite() || self.ic1eq.abs() < 1e-30 {
            self.ic1eq = 0.0;
        }
        if !self.ic2eq.is_finite() || self.ic2eq.abs() < 1e-30 {
            self.ic2eq = 0.0;
        }
    }
}

/// Zwei Filter nebeneinander im Speicher: `[A.ic1, A.ic2, B.ic1, B.ic2]` — für die Weichen des Isolators
/// das Paar aus Tiefpass (A) und Hochpass (B) derselben Stufe. Liegen Tiefpass und Hochpass
///
/// einer Stufe nebeneinander, genügen je Kanal eine Ladung für die Zustände und drei für die
/// Koeffizienten ([`KoeffPaar`]).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SvfPaar {
    z: [f32; 4],
}

/// Die Koeffizienten zweier Filter A und B, je Größe nebeneinander: `[a1A, a1B, a2A, a2B, a3A, a3B,
/// m0A, m0B, m1A, m1B, m2A, m2B]`. Im Steuerpfad gebaut, wie [`SvfKoeffizienten`] selbst.
#[derive(Debug, Clone, Copy)]
pub(crate) struct KoeffPaar {
    k: [f32; 12],
}

impl KoeffPaar {
    /// Legt die Koeffizienten von `a` und `b` nebeneinander. Keine Rechnung — nur Umordnen.
    pub(crate) fn aus(a: &SvfKoeffizienten, b: &SvfKoeffizienten) -> Self {
        Self {
            k: [
                a.a1, b.a1, a.a2, b.a2, a.a3, b.a3, a.m0, b.m0, a.m1, b.m1, a.m2, b.m2,
            ],
        }
    }
}

impl SvfPaar {
    /// Ein Sample durch Filter `I` des Paares (0 = A, 1 = B) — dieselbe Rechenfolge wie [`Svf::schritt`].
    #[inline(always)]
    fn schritt_einzeln<const I: usize>(&mut self, v0: f32, k: &KoeffPaar) -> f32 {
        let ic1eq = self.z[2 * I];
        let ic2eq = self.z[2 * I + 1];
        let (a1, a2, a3) = (k.k[I], k.k[2 + I], k.k[4 + I]);
        let (m0, m1, m2) = (k.k[6 + I], k.k[8 + I], k.k[10 + I]);
        let v3 = v0 - ic2eq;
        let v1 = a1 * ic1eq + a2 * v3;
        let v2 = ic2eq + a2 * ic1eq + a3 * v3;
        self.z[2 * I] = 2.0 * v1 - ic1eq;
        self.z[2 * I + 1] = 2.0 * v2 - ic2eq;
        m0 * v0 + m1 * v1 + m2 * v2
    }

    /// Ein Sample durch Filter A (der Tiefpass einer Weichenstufe).
    #[inline(always)]
    pub(crate) fn schritt_a(&mut self, v0: f32, k: &KoeffPaar) -> f32 {
        self.schritt_einzeln::<0>(v0, k)
    }

    /// Ein Sample durch Filter B (der Hochpass einer Weichenstufe).
    #[inline(always)]
    pub(crate) fn schritt_b(&mut self, v0: f32, k: &KoeffPaar) -> f32 {
        self.schritt_einzeln::<1>(v0, k)
    }

    /// Zwei Paare, links und rechts, in einem SSE-Schritt. Lanes `(LA, LB, RA, RB)`: `x` und das Ergebnis
    /// stehen in dieser Ordnung. Jede Lane rechnet genau [`Svf::schritt`] — dieselben Operationen in derselben
    /// Reihenfolge, keine FMA, keine horizontale Operation, kein MXCSR-Eingriff.
    #[inline(always)]
    pub(crate) fn schritt_stereo(
        l: &mut Self,
        r: &mut Self,
        kl: &KoeffPaar,
        kr: &KoeffPaar,
        x: [f32; 4],
    ) -> [f32; 4] {
        #[cfg(target_arch = "x86_64")]
        {
            use std::arch::x86_64::{
                _mm_add_ps, _mm_loadu_ps, _mm_movehl_ps, _mm_movelh_ps, _mm_mul_ps, _mm_set1_ps,
                _mm_shuffle_ps, _mm_storeu_ps, _mm_sub_ps, _mm_unpackhi_ps, _mm_unpacklo_ps,
            };
            // SAFETY: SSE gehoert zur x86_64-Basis. Jede Ladung liest genau vier f32 aus einem Feld von vier
            // (`z`, `x`) oder zwoelf (`k`, Versatz 0, 4, 8) Werten; jede Speicherung schreibt genau vier in ein
            // Feld von vier. Unausgerichtet (`loadu`/`storeu`), also ohne Ausrichtungsvoraussetzung.
            unsafe {
                let v0 = _mm_loadu_ps(x.as_ptr());
                let zl = _mm_loadu_ps(l.z.as_ptr());
                let zr = _mm_loadu_ps(r.z.as_ptr());
                // [LA.ic1, LB.ic1, RA.ic1, RB.ic1] und [LA.ic2, LB.ic2, RA.ic2, RB.ic2].
                let i1 = _mm_shuffle_ps::<0b10_00_10_00>(zl, zr);
                let i2 = _mm_shuffle_ps::<0b11_01_11_01>(zl, zr);
                let kl0 = _mm_loadu_ps(kl.k.as_ptr());
                let kr0 = _mm_loadu_ps(kr.k.as_ptr());
                let kl1 = _mm_loadu_ps(kl.k.as_ptr().add(4));
                let kr1 = _mm_loadu_ps(kr.k.as_ptr().add(4));
                let kl2 = _mm_loadu_ps(kl.k.as_ptr().add(8));
                let kr2 = _mm_loadu_ps(kr.k.as_ptr().add(8));
                // movelh(a, b) = [a0, a1, b0, b1], movehl(a, b) = [b2, b3, a2, a3].
                let a1 = _mm_movelh_ps(kl0, kr0);
                let a2 = _mm_movehl_ps(kr0, kl0);
                let a3 = _mm_movelh_ps(kl1, kr1);
                let m0 = _mm_movehl_ps(kr1, kl1);
                let m1 = _mm_movelh_ps(kl2, kr2);
                let m2 = _mm_movehl_ps(kr2, kl2);
                let v3 = _mm_sub_ps(v0, i2);
                let v1 = _mm_add_ps(_mm_mul_ps(a1, i1), _mm_mul_ps(a2, v3));
                let v2 = _mm_add_ps(_mm_add_ps(i2, _mm_mul_ps(a2, i1)), _mm_mul_ps(a3, v3));
                let two = _mm_set1_ps(2.0);
                let next1 = _mm_sub_ps(_mm_mul_ps(two, v1), i1);
                let next2 = _mm_sub_ps(_mm_mul_ps(two, v2), i2);
                let y = _mm_add_ps(
                    _mm_add_ps(_mm_mul_ps(m0, v0), _mm_mul_ps(m1, v1)),
                    _mm_mul_ps(m2, v2),
                );
                // unpacklo(n1, n2) = [n1_0, n2_0, n1_1, n2_1] ist das linke Paar, unpackhi das rechte.
                _mm_storeu_ps(l.z.as_mut_ptr(), _mm_unpacklo_ps(next1, next2));
                _mm_storeu_ps(r.z.as_mut_ptr(), _mm_unpackhi_ps(next1, next2));
                let mut aus = [0.0f32; 4];
                _mm_storeu_ps(aus.as_mut_ptr(), y);
                aus
            }
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            [
                l.schritt_a(x[0], kl),
                l.schritt_b(x[1], kl),
                r.schritt_a(x[2], kr),
                r.schritt_b(x[3], kr),
            ]
        }
    }

    #[inline]
    pub(crate) fn ist_still(&self) -> bool {
        self.z.iter().all(|v| v.abs() < 1e-6)
    }

    /// Einmal je Block: räumt Denormals und hängengebliebene NaN/Inf weg — wie [`Svf::saeubere`], je Wert.
    #[inline]
    pub(crate) fn saeubere(&mut self) {
        for v in &mut self.z {
            if !v.is_finite() || v.abs() < 1e-30 {
                *v = 0.0;
            }
        }
    }

    /// Die vier Zustandswerte — nur für die Tests, die sie Bit für Bit mit einzelnen Filtern vergleichen.
    #[cfg(test)]
    pub(crate) fn werte(&self) -> [f32; 4] {
        self.z
    }
}

/// Vier Filter in Registern über einen ganzen Block: dieselben Lanes wie [`SvfPaar::schritt_stereo`] — `(LA, LB,
/// RA, RB)` —, aber Zustand und Koeffizienten werden einmal je Block geladen und am Ende zurückgeschrieben, statt
/// je Frame zwölf Werte einzusammeln und vier zu verteilen. Die Rechnung je Lane ist Zeile für Zeile die von
/// [`Svf::schritt`]: dieselben Operationen in derselben Reihenfolge, keine FMA, keine horizontale Operation, kein
/// MXCSR-Eingriff — also bitgleich (Test `isolator_block_ist_bitgleich_zum_stereoschritt`, `dsp/eq.rs`).
///
/// Für den Allpass des Isolators (ein Filter je Kanal) trägt dieselbe Gruppe die Lanes `(L, –, R, –)`: Die Lanes 1 und
/// 3 stehen auf null, bekommen null hinein und bleiben null ([`Lanes4::allpass`]).
#[cfg(target_arch = "x86_64")]
#[derive(Clone, Copy)]
pub(crate) struct Lanes4 {
    i1: std::arch::x86_64::__m128,
    i2: std::arch::x86_64::__m128,
    a1: std::arch::x86_64::__m128,
    a2: std::arch::x86_64::__m128,
    a3: std::arch::x86_64::__m128,
    m0: std::arch::x86_64::__m128,
    m1: std::arch::x86_64::__m128,
    m2: std::arch::x86_64::__m128,
}

#[cfg(target_arch = "x86_64")]
impl Lanes4 {
    /// Lädt zwei Paare (links, rechts) mit ihren Koeffizienten — dieselben Umordnungen wie [`SvfPaar::schritt_stereo`].
    #[inline(always)]
    pub(crate) fn paar(l: &SvfPaar, r: &SvfPaar, kl: &KoeffPaar, kr: &KoeffPaar) -> Self {
        use std::arch::x86_64::{_mm_loadu_ps, _mm_movehl_ps, _mm_movelh_ps, _mm_shuffle_ps};
        // SAFETY: SSE gehoert zur x86_64-Basis. Jede Ladung liest genau vier f32 aus einem Feld von vier (`z`) oder
        // zwoelf (`k`, Versatz 0, 4, 8) Werten; unausgerichtet (`loadu`), also ohne Ausrichtungsvoraussetzung.
        unsafe {
            let zl = _mm_loadu_ps(l.z.as_ptr());
            let zr = _mm_loadu_ps(r.z.as_ptr());
            let kl0 = _mm_loadu_ps(kl.k.as_ptr());
            let kr0 = _mm_loadu_ps(kr.k.as_ptr());
            let kl1 = _mm_loadu_ps(kl.k.as_ptr().add(4));
            let kr1 = _mm_loadu_ps(kr.k.as_ptr().add(4));
            let kl2 = _mm_loadu_ps(kl.k.as_ptr().add(8));
            let kr2 = _mm_loadu_ps(kr.k.as_ptr().add(8));
            Self {
                i1: _mm_shuffle_ps::<0b10_00_10_00>(zl, zr),
                i2: _mm_shuffle_ps::<0b11_01_11_01>(zl, zr),
                a1: _mm_movelh_ps(kl0, kr0),
                a2: _mm_movehl_ps(kr0, kl0),
                a3: _mm_movelh_ps(kl1, kr1),
                m0: _mm_movehl_ps(kr1, kl1),
                m1: _mm_movelh_ps(kl2, kr2),
                m2: _mm_movehl_ps(kr2, kl2),
            }
        }
    }

    /// Schreibt die Zustände zweier Paare zurück — dieselbe Ordnung wie [`SvfPaar::schritt_stereo`].
    #[inline(always)]
    pub(crate) fn paar_zurueck(&self, l: &mut SvfPaar, r: &mut SvfPaar) {
        use std::arch::x86_64::{_mm_storeu_ps, _mm_unpackhi_ps, _mm_unpacklo_ps};
        // SAFETY: Jede Speicherung schreibt genau vier f32 in ein Feld von vier; unausgerichtet (`storeu`).
        unsafe {
            _mm_storeu_ps(l.z.as_mut_ptr(), _mm_unpacklo_ps(self.i1, self.i2));
            _mm_storeu_ps(r.z.as_mut_ptr(), _mm_unpackhi_ps(self.i1, self.i2));
        }
    }

    /// Lädt zwei einzelne Filter (links, rechts) in die Lanes 0 und 2; die Lanes 1 und 3 stehen auf null und haben die
    /// Koeffizienten ihres Nachbarn (endlich, also bleibt eine Null dort eine Null).
    #[inline(always)]
    pub(crate) fn allpass(l: &Svf, r: &Svf, cl: &SvfKoeffizienten, cr: &SvfKoeffizienten) -> Self {
        use std::arch::x86_64::_mm_setr_ps;
        let paar = |a: f32, b: f32| -> std::arch::x86_64::__m128 {
            // SAFETY: SSE gehoert zur x86_64-Basis; `setr` liest nur die zwei Zahlen.
            unsafe { _mm_setr_ps(a, a, b, b) }
        };
        // SAFETY: wie oben.
        let (i1, i2) = unsafe {
            (
                _mm_setr_ps(l.ic1eq, 0.0, r.ic1eq, 0.0),
                _mm_setr_ps(l.ic2eq, 0.0, r.ic2eq, 0.0),
            )
        };
        Self {
            i1,
            i2,
            a1: paar(cl.a1, cr.a1),
            a2: paar(cl.a2, cr.a2),
            a3: paar(cl.a3, cr.a3),
            m0: paar(cl.m0, cr.m0),
            m1: paar(cl.m1, cr.m1),
            m2: paar(cl.m2, cr.m2),
        }
    }

    /// Schreibt die Lanes 0 und 2 zurück in die zwei einzelnen Filter.
    #[inline(always)]
    pub(crate) fn allpass_zurueck(&self, l: &mut Svf, r: &mut Svf) {
        use std::arch::x86_64::_mm_storeu_ps;
        let mut i1 = [0.0f32; 4];
        let mut i2 = [0.0f32; 4];
        // SAFETY: Jede Speicherung schreibt genau vier f32 in ein lokales Feld von vier.
        unsafe {
            _mm_storeu_ps(i1.as_mut_ptr(), self.i1);
            _mm_storeu_ps(i2.as_mut_ptr(), self.i2);
        }
        l.ic1eq = i1[0];
        l.ic2eq = i2[0];
        r.ic1eq = i1[2];
        r.ic2eq = i2[2];
    }

    /// Ein Frame durch alle vier Lanes: Zeile für Zeile [`Svf::schritt`].
    #[inline(always)]
    pub(crate) fn schritt(&mut self, v0: std::arch::x86_64::__m128) -> std::arch::x86_64::__m128 {
        use std::arch::x86_64::{_mm_add_ps, _mm_mul_ps, _mm_set1_ps, _mm_sub_ps};
        // SAFETY: SSE gehoert zur x86_64-Basis; nur Registerrechnung, kein Speicherzugriff.
        unsafe {
            let v3 = _mm_sub_ps(v0, self.i2);
            let v1 = _mm_add_ps(_mm_mul_ps(self.a1, self.i1), _mm_mul_ps(self.a2, v3));
            let v2 = _mm_add_ps(
                _mm_add_ps(self.i2, _mm_mul_ps(self.a2, self.i1)),
                _mm_mul_ps(self.a3, v3),
            );
            let two = _mm_set1_ps(2.0);
            self.i1 = _mm_sub_ps(_mm_mul_ps(two, v1), self.i1);
            self.i2 = _mm_sub_ps(_mm_mul_ps(two, v2), self.i2);
            _mm_add_ps(
                _mm_add_ps(_mm_mul_ps(self.m0, v0), _mm_mul_ps(self.m1, v1)),
                _mm_mul_ps(self.m2, v2),
            )
        }
    }
}

/// Die zwei Zustandswerte eines Filters — nur für die Tests, die Paare mit einzelnen Filtern vergleichen.
#[cfg(test)]
impl Svf {
    pub(crate) fn werte(&self) -> [f32; 2] {
        [self.ic1eq, self.ic2eq]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f32 = 44_100.0;

    /// Misst die Verstärkung bei einer Frequenz, in Dezibel.
    ///
    /// Speist einen Sinus ein, lässt den Filter einschwingen und nimmt danach
    /// die Spitze. Das ist die Magnitude — ohne Umweg über eine FFT.
    fn magnitude_db(c: &SvfKoeffizienten, hz: f32) -> f32 {
        let mut f = Svf::neu();
        let perioden_samples = FS / hz;
        // Mindestens 50 Perioden einschwingen, aber nicht weniger als 20000
        // Samples — bei tiefen Frequenzen braucht es lange.
        let einschwingen = ((perioden_samples * 50.0) as usize).max(20_000);
        let messen = ((perioden_samples * 20.0) as usize).max(2_000);

        let mut phase = 0.0f32;
        let schritt = std::f32::consts::TAU * hz / FS;
        for _ in 0..einschwingen {
            let _ = f.schritt(phase.sin(), c);
            phase += schritt;
        }
        let mut spitze = 0.0f32;
        for _ in 0..messen {
            let y = f.schritt(phase.sin(), c);
            spitze = spitze.max(y.abs());
            phase += schritt;
        }
        20.0 * spitze.log10()
    }

    #[test]
    fn tiefpass_trifft_die_lehrbuchkurve() {
        // Referenzwerte für LPF fc=1000 Hz, Q=0,7071, fs=44100 Hz. Sie stammen aus der
        // Nachrechnung gegen den RBJ-Biquad — beide haben dieselbe Magnitude, und genau
        // das wird hier geprüft.
        let c = SvfKoeffizienten::tiefpass(FS, 1000.0, Q_BUTTERWORTH);
        for (hz, soll, toleranz) in [
            (100.0, -0.0004, 0.02),
            (1000.0, -3.0103, 0.05),
            (5000.0, -28.6925, 0.2),
        ] {
            let ist = magnitude_db(&c, hz);
            assert!(
                (ist - soll).abs() < toleranz,
                "bei {hz} Hz: {ist:.4} dB statt {soll:.4} dB"
            );
        }
    }

    #[test]
    fn hochpass_ist_das_spiegelbild() {
        let c = SvfKoeffizienten::hochpass(FS, 1000.0, Q_BUTTERWORTH);
        // Bei der Eckfrequenz ebenfalls −3,01 dB.
        let bei_fc = magnitude_db(&c, 1000.0);
        assert!((bei_fc + 3.0103).abs() < 0.05, "bei fc: {bei_fc:.4} dB");
        // Weit darunter muss kräftig gedämpft werden.
        let tief = magnitude_db(&c, 100.0);
        assert!(tief < -35.0, "bei 100 Hz nur {tief:.2} dB");
    }

    #[test]
    fn bandpass_hat_seinen_gipfel_bei_der_eckfrequenz() {
        let c = SvfKoeffizienten::bandpass(FS, 1000.0, 2.0);
        let mitte = magnitude_db(&c, 1000.0);
        let unten = magnitude_db(&c, 250.0);
        let oben = magnitude_db(&c, 4000.0);
        assert!(mitte > unten + 12.0, "Mitte {mitte:.2}, unten {unten:.2}");
        assert!(mitte > oben + 12.0, "Mitte {mitte:.2}, oben {oben:.2}");
    }

    #[test]
    fn bandpass_normiert_steht_am_gipfel_auf_null_db() {
        // Der ganze Grund für die zweite Bandpass-Funktion: Der Gipfel darf nicht mit der
        // Güte wachsen. `bandpass` täte genau das — bei Q = 4 um +12 dB —, und das ist für
        // einen Kanalfilter falsch.
        for q in [Q_BUTTERWORTH, 2.0, 4.0] {
            let c = SvfKoeffizienten::bandpass_normiert(FS, 1000.0, q);
            let gipfel = magnitude_db(&c, 1000.0);
            assert!(
                gipfel.abs() < 0.1,
                "bei Q={q}: Gipfel {gipfel:.3} dB statt 0"
            );
        }
        // Kontrolle an `bandpass`: Dort wächst der Gipfel mit der Güte.
        let alt = magnitude_db(&SvfKoeffizienten::bandpass(FS, 1000.0, 4.0), 1000.0);
        assert!(
            alt > 11.0,
            "bandpass sollte um Q anheben, misst aber {alt:.2} dB"
        );
    }

    #[test]
    fn allpass_laesst_den_pegel_in_ruhe() {
        // Die eine Eigenschaft, auf die es ankommt: überall 0 dB.
        let c = SvfKoeffizienten::allpass(FS, 1000.0, Q_BUTTERWORTH);
        for hz in [100.0, 500.0, 1000.0, 3000.0, 8000.0] {
            let db = magnitude_db(&c, hz);
            assert!(db.abs() < 0.1, "bei {hz} Hz: {db:.4} dB statt 0");
        }
    }

    #[test]
    fn glocke_und_kuhschwanz_heben_und_senken_wo_sie_sollen() {
        for db in [-9.0f32, 4.0] {
            let c = SvfKoeffizienten::glocke(FS, 900.0, 0.5, db);
            assert!((magnitude_db(&c, 900.0) - db).abs() < 0.05);
            assert!(magnitude_db(&c, 20.0).abs() < 0.1);
            let c = SvfKoeffizienten::kuhschwanz_hoch(FS, 2_000.0, 0.6, db);
            for (hz, soll) in [(60.0, 0.0), (2_000.0, db / 2.0), (15_000.0, db)] {
                let ist = magnitude_db(&c, hz);
                assert!((ist - soll).abs() < 0.2, "{db} dB bei {hz} Hz: {ist}");
            }
        }
    }

    #[test]
    fn eckfrequenz_wird_hart_begrenzt() {
        // Ohne die Begrenzung liefe g gegen unendlich und der Filter explodierte.
        for fc in [0.0, -100.0, FS, FS * 10.0, f32::NAN, f32::INFINITY] {
            let c = SvfKoeffizienten::tiefpass(FS, fc, Q_BUTTERWORTH);
            let mut f = Svf::neu();
            let mut groesster = 0.0f32;
            for i in 0..2000 {
                let y = f.schritt(if i == 0 { 1.0 } else { 0.0 }, &c);
                assert!(y.is_finite(), "bei fc={fc}: Ausgabe {y}");
                groesster = groesster.max(y.abs());
            }
            assert!(groesster < 100.0, "bei fc={fc}: Ausschlag {groesster}");
        }
    }

    #[test]
    fn unsinnige_guete_entgleist_nicht() {
        for q in [0.0, -1.0, f32::NAN, 1e9] {
            let c = SvfKoeffizienten::bandpass(FS, 1000.0, q);
            let mut f = Svf::neu();
            for i in 0..2000 {
                let y = f.schritt(if i == 0 { 1.0 } else { 0.0 }, &c);
                assert!(y.is_finite(), "bei q={q}: {y}");
            }
        }
    }

    #[test]
    fn impulsantwort_klingt_aus_und_wird_nicht_subnormal() {
        let c = SvfKoeffizienten::tiefpass(FS, 200.0, Q_BUTTERWORTH);
        let mut f = Svf::neu();
        let _ = f.schritt(1.0, &c);
        for _ in 0..200_000 {
            let _ = f.schritt(0.0, &c);
        }
        f.saeubere();
        // Nach dem Säubern darf nichts Subnormales übrig sein.
        let mut y = 0.0f32;
        for _ in 0..100 {
            y = f.schritt(0.0, &c);
        }
        assert!(!y.is_subnormal(), "subnormale Ausgabe {y:e}");
        assert!(y.abs() < 1e-6, "nicht ausgeklungen: {y:e}");
    }

    #[test]
    fn saeubern_faengt_auch_nan_ab() {
        let c = SvfKoeffizienten::tiefpass(FS, 1000.0, Q_BUTTERWORTH);
        let mut f = Svf::neu();
        // Ein NaN im Eingang würde den Zustand dauerhaft vergiften.
        let _ = f.schritt(f32::NAN, &c);
        f.saeubere();
        let y = f.schritt(1.0, &c);
        assert!(y.is_finite(), "Zustand blieb vergiftet: {y}");
    }

    #[test]
    fn stereo_svf_bleibt_bitgleich_mit_getrennten_koeffizienten_und_sonderwerten() {
        fn gleiche_bits(a: f32, b: f32) {
            if a.is_nan() {
                assert!(b.is_nan());
            } else {
                assert_eq!(a.to_bits(), b.to_bits());
            }
        }
        let mut kanalvertauschung_erkannt = false;
        for rate in [8_000.0, 44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let koeffizienten = [
                SvfKoeffizienten::tiefpass(rate, 80.0, Q_BUTTERWORTH),
                SvfKoeffizienten::hochpass(rate, 1_700.0, 2.0),
                SvfKoeffizienten::bandpass(rate, 400.0, 4.0),
                SvfKoeffizienten::bandpass_normiert(rate, 3_000.0, 0.8),
                SvfKoeffizienten::allpass(rate, 2_500.0, Q_BUTTERWORTH),
            ];
            for (idx, c_l) in koeffizienten.iter().enumerate() {
                let c_r = &koeffizienten[(idx + 2) % koeffizienten.len()];
                let mut alt_l = Svf {
                    ic1eq: 0.125,
                    ic2eq: -0.25,
                };
                let mut alt_r = Svf {
                    ic1eq: -0.375,
                    ic2eq: 0.0625,
                };
                let mut neu_l = alt_l;
                let mut neu_r = alt_r;
                for n in 0..5_000 {
                    let x_l = match n % 257 {
                        0 => 0.0,
                        1 => -0.0,
                        2 => f32::from_bits(1),
                        3 => -f32::from_bits(1),
                        4 => f32::INFINITY,
                        5 => f32::NEG_INFINITY,
                        6 => f32::NAN,
                        _ => (n as f32 * 0.043).sin() * 0.5,
                    };
                    let x_r = (n as f32 * 0.071).cos() * -0.3;
                    let a = (alt_l.schritt(x_l, c_l), alt_r.schritt(x_r, c_r));
                    let b = Svf::schritt_stereo(&mut neu_l, &mut neu_r, x_l, x_r, c_l, c_r);
                    gleiche_bits(a.0, b.0);
                    gleiche_bits(a.1, b.1);
                    gleiche_bits(alt_l.ic1eq, neu_l.ic1eq);
                    gleiche_bits(alt_l.ic2eq, neu_l.ic2eq);
                    gleiche_bits(alt_r.ic1eq, neu_r.ic1eq);
                    gleiche_bits(alt_r.ic2eq, neu_r.ic2eq);
                    kanalvertauschung_erkannt |=
                        a.0.is_finite() && a.1.is_finite() && a.0.to_bits() != b.1.to_bits();
                    if n % 128 == 0 {
                        alt_l.saeubere();
                        alt_r.saeubere();
                        neu_l.saeubere();
                        neu_r.saeubere();
                    }
                }
            }
        }
        assert!(
            kanalvertauschung_erkannt,
            "Ein geteilter oder vertauschter Kanal darf nicht bestehen"
        );
    }

    #[test]
    fn vier_svf_lanes_behalten_ausgabe_und_integratorbits() {
        fn bits(a: f32, b: f32) {
            if a.is_nan() {
                assert!(b.is_nan());
            } else {
                assert_eq!(a.to_bits(), b.to_bits());
            }
        }
        let mut unterschiedliche_lanes = false;
        for rate in [8_000.0, 44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut alt = std::array::from_fn::<_, 4, _>(|i| Svf {
                ic1eq: (i as f32 + 1.0) * 0.03125,
                ic2eq: -(i as f32 + 1.0) * 0.0625,
            });
            let mut neu = alt;
            let mut finite_verglichen = [0usize; 2];
            // Ganze endliche Strecke vor und nach dem Koeffizientenwechsel.
            // Sonderwerte unten verwenden ausschliesslich frische Zustaende.
            for n in 0..4_096 {
                let fc = if n < 2_048 { 250.0 } else { 470.0 };
                let c = [
                    SvfKoeffizienten::tiefpass(rate, fc, Q_BUTTERWORTH),
                    SvfKoeffizienten::tiefpass(rate, 120.0, Q_BUTTERWORTH),
                    SvfKoeffizienten::hochpass(rate, fc, Q_BUTTERWORTH),
                    SvfKoeffizienten::hochpass(rate, 2_500.0, 2.0),
                ];
                let mut x = std::array::from_fn(|i| {
                    ((n * (i + 3) % 251) as f32 - 125.0) / (300.0 + i as f32)
                });
                x[n % 4] = match n % 257 {
                    0 => 0.0,
                    1 => -0.0,
                    2 => f32::from_bits(1),
                    3 => -f32::from_bits(1),
                    _ => x[n % 4],
                };
                let expected: [f32; 4] = std::array::from_fn(|i| alt[i].schritt(x[i], &c[i]));
                let [a, b, d, e] = &mut neu;
                let actual = Svf::schritt_vier([a, b, d, e], x, [&c[0], &c[1], &c[2], &c[3]]);
                for i in 0..4 {
                    assert!(expected[i].is_finite() && actual[i].is_finite());
                    assert!(alt[i].ic1eq.is_finite() && neu[i].ic1eq.is_finite());
                    assert!(alt[i].ic2eq.is_finite() && neu[i].ic2eq.is_finite());
                    bits(expected[i], actual[i]);
                    bits(alt[i].ic1eq, neu[i].ic1eq);
                    bits(alt[i].ic2eq, neu[i].ic2eq);
                    if i > 0 {
                        unterschiedliche_lanes |= expected[i].to_bits() != actual[0].to_bits();
                    }
                }
                finite_verglichen[usize::from(n >= 2_048)] += 1;
                if n % 128 == 0 {
                    for state in alt.iter_mut().chain(neu.iter_mut()) {
                        state.saeubere();
                    }
                }
            }
            assert_eq!(finite_verglichen, [2_048, 2_048]);
            let c = [
                SvfKoeffizienten::tiefpass(rate, 80.0, Q_BUTTERWORTH),
                SvfKoeffizienten::hochpass(rate, 1_700.0, 2.0),
                SvfKoeffizienten::bandpass(rate, 400.0, 4.0),
                SvfKoeffizienten::allpass(rate, 2_500.0, Q_BUTTERWORTH),
            ];
            for lane in 0..4 {
                for special in [f32::INFINITY, f32::NEG_INFINITY, f32::NAN] {
                    let mut alt = [Svf::neu(); 4];
                    let mut neu = alt;
                    let mut x = [0.125, -0.25, 0.375, -0.5];
                    x[lane] = special;
                    let expected: [f32; 4] = std::array::from_fn(|i| alt[i].schritt(x[i], &c[i]));
                    let [a, b, d, e] = &mut neu;
                    let actual = Svf::schritt_vier([a, b, d, e], x, [&c[0], &c[1], &c[2], &c[3]]);
                    for i in 0..4 {
                        bits(expected[i], actual[i]);
                        bits(alt[i].ic1eq, neu[i].ic1eq);
                        bits(alt[i].ic2eq, neu[i].ic2eq);
                        if i != lane {
                            assert!(actual[i].is_finite());
                        }
                        alt[i].saeubere();
                        neu[i].saeubere();
                    }
                    // Saeubern muss jede Lane wieder endlich fortsetzen lassen.
                    let expected: [f32; 4] = std::array::from_fn(|i| alt[i].schritt(0.25, &c[i]));
                    let [a, b, d, e] = &mut neu;
                    let actual =
                        Svf::schritt_vier([a, b, d, e], [0.25; 4], [&c[0], &c[1], &c[2], &c[3]]);
                    for i in 0..4 {
                        assert!(expected[i].is_finite() && actual[i].is_finite());
                        bits(expected[i], actual[i]);
                        bits(alt[i].ic1eq, neu[i].ic1eq);
                        bits(alt[i].ic2eq, neu[i].ic2eq);
                    }
                }
            }
        }
        assert!(
            unterschiedliche_lanes,
            "Lanevertauschung muss sichtbar sein"
        );
    }

    #[test]
    fn gleichanteil_kommt_durch_den_tiefpass_ungedaempft() {
        let c = SvfKoeffizienten::tiefpass(FS, 1000.0, Q_BUTTERWORTH);
        let mut f = Svf::neu();
        let mut y = 0.0;
        for _ in 0..50_000 {
            y = f.schritt(1.0, &c);
        }
        assert!((y - 1.0).abs() < 1e-3, "Gleichanteil kam als {y} an");
    }

    fn g_aus_alt(fs: f32, fc: f32) -> f32 {
        let fs = if fs.is_finite() && fs > 0.0 {
            fs
        } else {
            48_000.0
        };
        let fc = if fc.is_finite() { fc } else { MIN_FC_HZ };
        let fc = fc.clamp(MIN_FC_HZ, MAX_FC_ANTEIL * fs);
        (std::f32::consts::PI * fc / fs).tan()
    }

    /// `f32::clamp` panikt laut Rust-Quelle, wenn `min > max` — und `MIN_FC_HZ` (10 Hz) liegt über `0,49 · fs`, sobald die
    /// Abtastrate unter 20,41 Hz fällt. Ein Panic im Callback ist Stille; die Koeffizienten werden auch im Callback
    /// gerechnet, wenn ein Sweep gleitet.
    #[test]
    fn g_aus_panikt_bei_winzigen_abtastraten_nicht() {
        assert!(
            std::panic::catch_unwind(|| g_aus_alt(10.0, 1000.0)).is_err(),
            "die Kontrolle löst keine Panik aus, der Test misst nichts"
        );
        for fs in [
            f32::MIN_POSITIVE,
            1e-30,
            0.001,
            1.0,
            10.0,
            20.0,
            20.4,
            20.408,
            20.41,
            25.0,
        ] {
            for fc in [0.0, 5.0, 10.0, 100.0, 1_000.0, f32::NAN, f32::INFINITY] {
                let g = g_aus(fs, fc);
                assert!(
                    g.is_finite() && g > 0.0,
                    "fs={fs}, fc={fc}: g={g} (die Nyquist-Grenze muss binden)"
                );
            }
            // Und die Koeffizienten, die daraus entstehen, sind brauchbar.
            let c = SvfKoeffizienten::tiefpass(fs, 1_000.0, Q_BUTTERWORTH);
            assert!(
                [c.a1, c.a2, c.a3].iter().all(|k| k.is_finite()),
                "fs={fs}: Koeffizienten {c:?}"
            );
        }
    }

    /// Für jede reale Rate begrenzt sie wie ein `clamp`, Bit für Bit — bei jeder Eckfrequenz, auch den unsinnigen.
    #[test]
    fn g_aus_aendert_fuer_reale_raten_kein_bit() {
        let raten = [
            8_000.0f32, 11_025.0, 16_000.0, 22_050.0, 32_000.0, 44_100.0, 48_000.0, 88_200.0,
            96_000.0, 176_400.0, 192_000.0, 352_800.0, 384_000.0,
        ];
        let mut geprueft = 0;
        for fs in raten {
            for fc in [
                -1.0,
                0.0,
                1.0,
                MIN_FC_HZ,
                10.5,
                20.0,
                100.0,
                440.0,
                1_000.0,
                5_000.0,
                20_000.0,
                MAX_FC_ANTEIL * fs,
                0.5 * fs,
                fs,
                1e9,
                f32::NAN,
                f32::INFINITY,
                f32::NEG_INFINITY,
            ] {
                assert_eq!(
                    g_aus(fs, fc).to_bits(),
                    g_aus_alt(fs, fc).to_bits(),
                    "fs={fs}, fc={fc}"
                );
                geprueft += 1;
            }
        }
        assert_eq!(geprueft, 13 * 18);
        for fs in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            for fc in [100.0, 1_000.0] {
                assert_eq!(
                    g_aus(fs, fc).to_bits(),
                    g_aus_alt(fs, fc).to_bits(),
                    "fs={fs}, fc={fc}"
                );
            }
        }
    }

    /// Ob zwei Werte Bit für Bit gleich sind; NaN gilt als gleich, wenn beide NaN sind.
    fn gleich(a: f32, b: f32) -> bool {
        (a.is_nan() && b.is_nan()) || a.to_bits() == b.to_bits()
    }

    #[test]
    fn svf_paar_rechnet_bitgleich_wie_einzelne_filter() {
        let mut verglichen = 0usize;
        for rate in [8_000.0, 44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut einzeln = std::array::from_fn::<_, 4, _>(|i| Svf {
                ic1eq: (i as f32 + 1.0) * 0.03125,
                ic2eq: -(i as f32 + 1.0) * 0.0625,
            });
            let mut l = SvfPaar {
                z: [
                    einzeln[0].ic1eq,
                    einzeln[0].ic2eq,
                    einzeln[1].ic1eq,
                    einzeln[1].ic2eq,
                ],
            };
            let mut r = SvfPaar {
                z: [
                    einzeln[2].ic1eq,
                    einzeln[2].ic2eq,
                    einzeln[3].ic1eq,
                    einzeln[3].ic2eq,
                ],
            };
            // Ein zweites Paar fuer den Einzelweg (Mono-Isolator), aus demselben Anfang.
            let mut l_mono = l;
            let mut r_mono = r;
            for n in 0..4_096 {
                let (fc_l, fc_r) = if n < 2_048 {
                    (250.0, 250.0)
                } else {
                    (470.0, 330.0)
                };
                let c = [
                    SvfKoeffizienten::tiefpass(rate, fc_l, Q_BUTTERWORTH),
                    SvfKoeffizienten::hochpass(rate, fc_l, Q_BUTTERWORTH),
                    SvfKoeffizienten::tiefpass(rate, fc_r, 2.0),
                    SvfKoeffizienten::allpass(rate, 2_500.0, Q_BUTTERWORTH),
                ];
                let kl = KoeffPaar::aus(&c[0], &c[1]);
                let kr = KoeffPaar::aus(&c[2], &c[3]);
                let mut x: [f32; 4] = std::array::from_fn(|i| {
                    ((n * (i + 3) % 251) as f32 - 125.0) / (300.0 + i as f32)
                });
                x[n % 4] = match n % 257 {
                    0 => 0.0,
                    1 => -0.0,
                    2 => f32::from_bits(1),
                    3 => -f32::from_bits(1),
                    _ => x[n % 4],
                };
                let erwartet: [f32; 4] = std::array::from_fn(|i| einzeln[i].schritt(x[i], &c[i]));
                let simd = SvfPaar::schritt_stereo(&mut l, &mut r, &kl, &kr, x);
                let mono = [
                    l_mono.schritt_a(x[0], &kl),
                    l_mono.schritt_b(x[1], &kl),
                    r_mono.schritt_a(x[2], &kr),
                    r_mono.schritt_b(x[3], &kr),
                ];
                for i in 0..4 {
                    assert!(gleich(erwartet[i], simd[i]), "n={n} Lane {i}: SSE-Ausgang");
                    assert!(
                        gleich(erwartet[i], mono[i]),
                        "n={n} Lane {i}: Einzelausgang"
                    );
                }
                let zustand = [l.werte(), r.werte(), l_mono.werte(), r_mono.werte()];
                for (paar, werte) in zustand.iter().enumerate() {
                    let basis = (paar % 2) * 2;
                    for j in 0..2 {
                        let ref_werte = einzeln[basis + j].werte();
                        assert!(gleich(ref_werte[0], werte[2 * j]), "n={n} Paar {paar}: ic1");
                        assert!(
                            gleich(ref_werte[1], werte[2 * j + 1]),
                            "n={n} Paar {paar}: ic2"
                        );
                    }
                }
                verglichen += 1;
                if n % 128 == 0 {
                    for f in &mut einzeln {
                        f.saeubere();
                    }
                    for p in [&mut l, &mut r, &mut l_mono, &mut r_mono] {
                        p.saeubere();
                    }
                }
                assert_eq!(
                    l.ist_still() && r.ist_still(),
                    einzeln.iter().all(Svf::ist_still),
                    "n={n}: ist_still"
                );
            }
        }
        assert_eq!(verglichen, 5 * 4_096);

        // Sonderwerte je Lane aus frischen Zuständen, danach säubern und endlich weiter.
        let c = [
            SvfKoeffizienten::tiefpass(48_000.0, 80.0, Q_BUTTERWORTH),
            SvfKoeffizienten::hochpass(48_000.0, 80.0, Q_BUTTERWORTH),
            SvfKoeffizienten::tiefpass(48_000.0, 2_500.0, Q_BUTTERWORTH),
            SvfKoeffizienten::hochpass(48_000.0, 2_500.0, Q_BUTTERWORTH),
        ];
        let kl = KoeffPaar::aus(&c[0], &c[1]);
        let kr = KoeffPaar::aus(&c[2], &c[3]);
        for lane in 0..4 {
            for special in [f32::INFINITY, f32::NEG_INFINITY, f32::NAN] {
                let mut einzeln = [Svf::neu(); 4];
                let (mut l, mut r) = (SvfPaar::default(), SvfPaar::default());
                let mut x = [0.125, -0.25, 0.375, -0.5];
                x[lane] = special;
                let erwartet: [f32; 4] = std::array::from_fn(|i| einzeln[i].schritt(x[i], &c[i]));
                let simd = SvfPaar::schritt_stereo(&mut l, &mut r, &kl, &kr, x);
                for i in 0..4 {
                    assert!(gleich(erwartet[i], simd[i]), "Sonderwert Lane {lane}/{i}");
                }
                for f in &mut einzeln {
                    f.saeubere();
                }
                l.saeubere();
                r.saeubere();
                let erwartet: [f32; 4] = std::array::from_fn(|i| einzeln[i].schritt(0.25, &c[i]));
                let simd = SvfPaar::schritt_stereo(&mut l, &mut r, &kl, &kr, [0.25; 4]);
                for i in 0..4 {
                    assert!(simd[i].is_finite());
                    assert!(
                        gleich(erwartet[i], simd[i]),
                        "nach Saeubern Lane {lane}/{i}"
                    );
                }
            }
        }
    }

    /// Die Kontrolle zum Vergleich oben: Er findet einen Unterschied von einem ULP, und ein Paar, dessen
    /// Koeffizienten vertauscht sind (A und B gekreuzt), rechnet sichtbar anders. Hielte `gleich` alles für gleich,
    /// bestünde der Test oben auch mit falschen Lanes.
    #[test]
    fn svf_paar_vergleich_findet_ein_ulp_und_vertauschte_lanes() {
        let a = 0.3f32;
        assert!(gleich(a, a));
        assert!(!gleich(a, f32::from_bits(a.to_bits() + 1)));
        assert!(gleich(f32::NAN, f32::NAN));
        assert!(!gleich(0.0, -0.0));
        let tp = SvfKoeffizienten::tiefpass(48_000.0, 250.0, Q_BUTTERWORTH);
        let hp = SvfKoeffizienten::hochpass(48_000.0, 250.0, Q_BUTTERWORTH);
        let richtig = KoeffPaar::aus(&tp, &hp);
        let gekreuzt = KoeffPaar::aus(&hp, &tp);
        let (mut l1, mut r1) = (SvfPaar::default(), SvfPaar::default());
        let (mut l2, mut r2) = (SvfPaar::default(), SvfPaar::default());
        let mut abweichend = 0;
        for n in 0..256 {
            let x = [(n as f32 * 0.37).sin(); 4];
            let y1 = SvfPaar::schritt_stereo(&mut l1, &mut r1, &richtig, &richtig, x);
            let y2 = SvfPaar::schritt_stereo(&mut l2, &mut r2, &gekreuzt, &gekreuzt, x);
            abweichend += (0..4).filter(|&i| !gleich(y1[i], y2[i])).count();
        }
        assert!(
            abweichend > 900,
            "gekreuzte Lanes muessen auffallen: {abweichend}"
        );
    }
}
