//! Gemeinsame Kleinteile der Mix-Bausteine: Glätter, Verzögerungsleitung,
//! TPT-Zustandsvariablenfilter, TPT-Einpol, Hadamard 8×8 und der Eintrag der Reglertafeln.
//!
//! Echtzeit-Zone. Allokation gibt es nur in [`beschrieben`] (Steuerpfad, beim Bau eines
//! Bausteins); alles andere rechnet nur. Koeffizienten werden in `f64` gerechnet und als `f32`
//! abgelegt. Denormals per `is_subnormal`, nie FTZ.

use core::f64::consts::PI;
use std::hint::black_box;

/// Ein Regler der Tafel eines Bausteins: Kennung, Bereich, Vorgabe, Einheit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Regler {
    pub kennung: &'static str,
    pub min: f32,
    pub max: f32,
    pub vorgabe: f32,
    pub einheit: &'static str,
}

/// dB nach linear (Steuerpfad oder Kontrolltakt, nicht je Frame).
#[inline]
pub(super) fn db_zu_lin(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// Null statt Denormal.
#[inline]
pub(super) fn entnormt(x: f32) -> f32 {
    if x.is_subnormal() { 0.0 } else { x }
}

/// Null statt Denormal und statt allem, was keine Zahl ist: Ein Filterzustand mit NaN heilt nie von selbst.
#[inline]
fn geheilt(x: f32) -> f32 {
    if x.is_finite() { entnormt(x) } else { 0.0 }
}

/// Ein Puffer, dessen Seiten schon beim Bau beschrieben sind. Steuerpfad.
///
/// Ein frisch genullter Vektor bekommt unberührte Seiten vom System, und der erste Schreibzugriff kostet dort einen
/// Seitenfehler.
pub(super) fn beschrieben<T: Copy>(laenge: usize, leer: T) -> Vec<T> {
    let mut puffer = vec![leer; laenge];
    for x in &mut puffer {
        *black_box(x) = leer;
    }
    puffer
}

/// Einpol-Glätter mit Ziel: `v += (ziel - v) * k`, rastet kurz vor dem Ziel ein.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Glatt {
    wert: f32,
    ziel: f32,
    k: f32,
}

impl Glatt {
    /// `tau_ms` ist die Zeitkonstante; `schritt_frames` sagt, alle wie viele Frames
    /// [`Glatt::naechstes`] gerufen wird (1 = je Frame, 32 = im Kontrolltakt).
    pub(super) fn neu(abtastrate: f32, tau_ms: f32, schritt_frames: u32, start: f32) -> Self {
        let fs = f64::from(abtastrate.max(1.0));
        let tau = f64::from(tau_ms.max(0.0)) * 0.001;
        let k = if tau > 0.0 {
            1.0 - (-f64::from(schritt_frames.max(1)) / (tau * fs)).exp()
        } else {
            1.0
        };
        Self {
            wert: start,
            ziel: start,
            k: k as f32,
        }
    }

    #[inline]
    pub(super) fn setze(&mut self, ziel: f32) {
        if ziel.is_finite() {
            self.ziel = ziel;
        }
    }

    /// Springt auf das Ziel (Leeren, Stille): danach läuft keine Rampe mehr.
    #[inline]
    pub(super) fn einrasten(&mut self) {
        self.wert = self.ziel;
    }

    /// Der Wert nach dem nächsten Schritt.
    #[inline]
    fn danach(&self) -> f32 {
        let d = self.ziel - self.wert;
        if d.abs() <= 1e-6 * self.ziel.abs().max(1.0) {
            self.ziel
        } else {
            self.wert + d * self.k
        }
    }

    #[inline]
    pub(super) fn naechstes(&mut self) -> f32 {
        self.wert = self.danach();
        self.wert
    }

    /// Die nächsten `N` Schritte.
    #[inline(always)]
    pub(super) fn stueck<const N: usize>(&mut self) -> [f32; N] {
        let mut aus = [self.wert; N];
        if !self.ruht() {
            for x in &mut aus {
                *x = self.naechstes();
            }
        }
        aus
    }

    #[inline]
    pub(super) fn wert(&self) -> f32 {
        self.wert
    }

    #[inline]
    pub(super) fn ziel(&self) -> f32 {
        self.ziel
    }

    /// Kein weiterer Schritt ändert noch etwas: Wer ihn auslässt, bekommt Bit für Bit dasselbe.
    #[inline]
    pub(super) fn ruht(&self) -> bool {
        self.danach() == self.wert
    }
}

/// Lagrange 3. Ordnung zwischen `x[1]` (`f = 0`) und `x[2]` (`f = 1`); bei `f = 0` genau `x[1]`.
#[inline(always)]
fn kubisch(f: f32, x: [f32; 4]) -> f32 {
    let fm1 = f - 1.0;
    let fm2 = f - 2.0;
    let fp1 = f + 1.0;
    let h0 = -f * fm1 * fm2 * (1.0 / 6.0);
    let h1 = fp1 * fm1 * fm2 * 0.5;
    let h2 = -fp1 * f * fm2 * 0.5;
    let h3 = fp1 * f * fm1 * (1.0 / 6.0);
    let y = h0 * x[0] + h1 * x[1] + h2 * x[2] + h3 * x[3];
    if f == 0.0 { x[1] } else { y }
}

/// Verzögerungsleitung mit Zweierpotenz-Ring. Der Puffer entsteht beim Bau und wird dort beschrieben.
#[derive(Debug)]
pub(super) struct Leitung {
    puffer: Vec<f32>,
    maske: usize,
    schreib: usize,
}

impl Leitung {
    /// Eine Leitung, die mindestens `max_verzoegerung` Frames zurückreicht. Steuerpfad.
    pub(super) fn neu(max_verzoegerung: usize) -> Self {
        let n = (max_verzoegerung + 8).next_power_of_two().max(16);
        Self {
            puffer: beschrieben(n, 0.0),
            maske: n - 1,
            schreib: 0,
        }
    }

    /// Die größte lesbare Verzögerung in Frames.
    pub(super) fn reichweite(&self) -> usize {
        self.maske - 4
    }

    #[inline]
    pub(super) fn schreibe(&mut self, x: f32) {
        self.puffer[self.schreib & self.maske] = entnormt(x);
        self.schreib = (self.schreib + 1) & self.maske;
    }

    /// `x[n - verz]`, gelesen vor dem Schreiben des laufenden Frames; `verz >= 1`.
    #[inline]
    pub(super) fn lies(&self, verz: usize) -> f32 {
        self.puffer[self.schreib.wrapping_sub(verz) & self.maske]
    }

    /// Für den Frame `i` nach dem Schreibkopf der Wert, der `verz` Frames vor ihm liegt.
    #[inline(always)]
    fn bei(&self, verz: usize, i: usize) -> f32 {
        self.puffer[self.schreib.wrapping_sub(verz).wrapping_add(i) & self.maske]
    }

    /// Bestellt, was derselbe Zugriff im nächsten Stück braucht: Ein Hall liest und schreibt an rund achtzig Stellen zugleich, so
    /// vielen folgt der Vorabruf des Prozessors nicht, und aus dem Hauptspeicher käme jede einzeln. Ein Vorabruf liest und
    /// schreibt nichts Sichtbares.
    #[inline(always)]
    #[cfg_attr(not(target_arch = "x86_64"), allow(unused_variables))]
    fn hole_vorab(&self, ab: usize, n: usize) {
        #[cfg(target_arch = "x86_64")]
        {
            use core::arch::x86_64::{_MM_HINT_T0, _mm_prefetch};
            if n > 1
                && let Some(x) = self.puffer.get((ab + 2 * n - 1) & self.maske)
            {
                // SAFETY: Zeiger auf ein vorhandenes Element; SSE gehört zu jedem x86_64-Prozessor.
                unsafe { _mm_prefetch::<{ _MM_HINT_T0 }>(core::ptr::from_ref(x).cast()) };
            }
        }
    }

    /// [`Self::lies`] für `N` Frames am Stück; alle Werte stehen schon in der Leitung (`verz >= N`).
    #[inline(always)]
    pub(super) fn lies_stueck<const N: usize>(&self, verz: usize) -> [f32; N] {
        let ab = self.schreib.wrapping_sub(verz) & self.maske;
        self.hole_vorab(ab, N);
        match self.puffer.get(ab..).and_then(|p| p.first_chunk::<N>()) {
            Some(am_stueck) => *am_stueck,
            // Das Stück läuft über die Naht des Rings.
            None => core::array::from_fn(|i| self.bei(verz, i)),
        }
    }

    /// [`Self::schreibe`] für `N` Frames am Stück.
    #[inline(always)]
    pub(super) fn schreibe_stueck<const N: usize>(&mut self, x: &[f32; N]) {
        let ab = self.schreib & self.maske;
        self.hole_vorab(ab, N);
        let ziel = self
            .puffer
            .get_mut(ab..)
            .and_then(|p| p.first_chunk_mut::<N>());
        if let Some(ziel) = ziel {
            for (ziel, x) in ziel.iter_mut().zip(x) {
                *ziel = entnormt(*x);
            }
            self.schreib = (ab + N) & self.maske;
        } else {
            for x in x {
                self.schreibe(*x);
            }
        }
    }

    /// Nimmt die letzten `n` geschriebenen Frames zurück; der Aufrufer schreibt sie gleich neu.
    #[inline]
    pub(super) fn zurueck(&mut self, n: usize) {
        self.schreib = self.schreib.wrapping_sub(n) & self.maske;
    }

    /// Gebrochene Verzögerung, linear interpoliert; unter 1 wird 1 gelesen. `N` Frames am Stück, der erste liegt `ab`
    /// Frames nach dem Schreibkopf.
    #[inline(always)]
    pub(super) fn lies_linear<const N: usize>(&self, verz: &[f32; N], ab: usize) -> [f32; N] {
        core::array::from_fn(|i| {
            let verz = verz[i].max(1.0);
            let n = verz as usize;
            let f = verz - n as f32;
            let a = self.bei(n, ab + i);
            if f == 0.0 {
                a
            } else {
                a + (self.bei(n + 1, ab + i) - a) * f
            }
        })
    }

    /// Gebrochene Verzögerung, Lagrange 3. Ordnung über vier Stützstellen; unter 2 wird 2 gelesen. Bei ganzzahliger
    /// Verzögerung genau das gespeicherte Sample.
    #[inline(always)]
    pub(super) fn lies_kubisch<const N: usize>(&self, verz: &[f32; N]) -> [f32; N] {
        let mut ganz = [0i32; N];
        let mut f = [0.0f32; N];
        for i in 0..N {
            let verz = verz[i].max(2.0);
            ganz[i] = verz as i32;
            f[i] = verz - ganz[i] as f32;
        }
        let erste = ganz.first().copied().unwrap_or(2);
        let mut aus = [0.0f32; N];
        if ganz.iter().all(|n| *n == erste) {
            let n = erste as usize;
            let x0 = self.lies_stueck::<N>(n - 1);
            let x1 = self.lies_stueck::<N>(n);
            let x2 = self.lies_stueck::<N>(n + 1);
            let x3 = self.lies_stueck::<N>(n + 2);
            for i in 0..N {
                aus[i] = kubisch(f[i], [x0[i], x1[i], x2[i], x3[i]]);
            }
        } else {
            for i in 0..N {
                let n = ganz[i] as usize;
                let x = [n - 1, n, n + 1, n + 2].map(|n| self.bei(n, i));
                aus[i] = kubisch(f[i], x);
            }
        }
        aus
    }

    /// Zustand null, ohne Allokation. Gerufen wird es von `Clubhall::leeren` (Worker der Stimme) und
    /// `Taktdelay::leeren` (Tests); der Sequenzer ruft beide nicht.
    pub(super) fn leeren(&mut self) {
        self.puffer.fill(0.0);
        self.schreib = 0;
    }
}

/// Koeffizienten eines TPT-Zustandsvariablenfilters 2. Ordnung.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct TptKoeff {
    a1: f32,
    a2: f32,
    a3: f32,
    k: f32,
}

impl TptKoeff {
    /// `fc` wird auf 5 Hz bis `0,49 * Fs` begrenzt, `q` auf mindestens 0,3.
    pub(super) fn neu(abtastrate: f32, fc: f32, q: f32) -> Self {
        let fs = f64::from(abtastrate.max(1.0));
        let f = f64::from(fc).clamp(5.0, 0.49 * fs);
        let g = (PI * f / fs).tan();
        let k = 1.0 / f64::from(q.max(0.3));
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

/// Zustand eines TPT-SVF (ein Kanal).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct TptSvf {
    ic1: f32,
    ic2: f32,
}

impl TptSvf {
    /// Ein Schritt; gibt `(tiefpass, bandpass, hochpass)` zurück.
    #[inline]
    fn schritt(&mut self, k: &TptKoeff, x: f32) -> (f32, f32, f32) {
        let v3 = x - self.ic2;
        let v1 = k.a1 * self.ic1 + k.a2 * v3;
        let v2 = self.ic2 + k.a2 * self.ic1 + k.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        (v2, v1, x - k.k * v1 - v2)
    }

    #[inline]
    pub(super) fn hochpass(&mut self, k: &TptKoeff, x: f32) -> f32 {
        self.schritt(k, x).2
    }

    #[inline]
    pub(super) fn tiefpass(&mut self, k: &TptKoeff, x: f32) -> f32 {
        self.schritt(k, x).0
    }

    pub(super) fn saeubere(&mut self) {
        self.ic1 = geheilt(self.ic1);
        self.ic2 = geheilt(self.ic2);
    }

    pub(super) fn leeren(&mut self) {
        *self = Self::default();
    }

    pub(super) fn still(&self) -> bool {
        self.ic1 == 0.0 && self.ic2 == 0.0
    }
}

/// TPT-Einpol: Tiefpass `y`, Hochpass `x - y`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Einpol {
    s: f32,
}

impl Einpol {
    /// Der Koeffizient `G = g / (1 + g)` mit `g = tan(pi * fc / Fs)`.
    pub(super) fn koeff(abtastrate: f32, fc: f32) -> f32 {
        let fs = f64::from(abtastrate.max(1.0));
        let f = f64::from(fc).clamp(1.0, 0.49 * fs);
        let g = (PI * f / fs).tan();
        (g / (1.0 + g)) as f32
    }

    #[inline]
    pub(super) fn tiefpass(&mut self, gross_g: f32, x: f32) -> f32 {
        let v = (x - self.s) * gross_g;
        let y = v + self.s;
        self.s = y + v;
        y
    }

    #[inline]
    pub(super) fn hochpass(&mut self, gross_g: f32, x: f32) -> f32 {
        x - self.tiefpass(gross_g, x)
    }

    pub(super) fn saeubere(&mut self) {
        self.s = geheilt(self.s);
    }

    #[cfg(test)]
    pub(super) fn leeren(&mut self) {
        self.s = 0.0;
    }
}

/// Schnelle Walsh-Hadamard-Transformation über acht Werte, orthonormal (Faktor 1/√8).
#[inline]
pub(super) fn hadamard8(x: &mut [f32; 8]) {
    *x = hadamard_spalte(*x);
}

/// [`hadamard8`] für `N` Frames am Stück: acht Zeilen, jede Spalte für sich.
#[inline(always)]
pub(super) fn hadamard8_stueck<const N: usize>(x: &mut [[f32; N]; 8]) {
    let [x0, x1, x2, x3, x4, x5, x6, x7] = x;
    for i in 0..N {
        [x0[i], x1[i], x2[i], x3[i], x4[i], x5[i], x6[i], x7[i]] =
            hadamard_spalte([x0[i], x1[i], x2[i], x3[i], x4[i], x5[i], x6[i], x7[i]]);
    }
}

/// Drei Stufen zu vier Schmetterlingen, ohne Schleife: So rechnet der Übersetzer mehrere Spalten nebeneinander.
#[inline(always)]
fn hadamard_spalte([x0, x1, x2, x3, x4, x5, x6, x7]: [f32; 8]) -> [f32; 8] {
    // 1/√8 = (1/√2)/2, exakt in f32.
    const NORM: f32 = core::f32::consts::FRAC_1_SQRT_2 * 0.5;
    let (a0, a1, a2, a3) = (x0 + x1, x0 - x1, x2 + x3, x2 - x3);
    let (a4, a5, a6, a7) = (x4 + x5, x4 - x5, x6 + x7, x6 - x7);
    let (b0, b1, b2, b3) = (a0 + a2, a1 + a3, a0 - a2, a1 - a3);
    let (b4, b5, b6, b7) = (a4 + a6, a5 + a7, a4 - a6, a5 - a7);
    [
        (b0 + b4) * NORM,
        (b1 + b5) * NORM,
        (b2 + b6) * NORM,
        (b3 + b7) * NORM,
        (b0 - b4) * NORM,
        (b1 - b5) * NORM,
        (b2 - b6) * NORM,
        (b3 - b7) * NORM,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ein_kaputter_zustand_heilt_beim_saeubern() {
        let k = TptKoeff::neu(48_000.0, 200.0, 0.7);
        let g = Einpol::koeff(48_000.0, 200.0);
        for krank in [f32::NAN, f32::INFINITY] {
            let (mut f, mut p) = (TptSvf::default(), Einpol::default());
            f.hochpass(&k, krank);
            p.tiefpass(g, krank);
            assert!(
                !f.hochpass(&k, 1.0).is_finite() && !p.tiefpass(g, 1.0).is_finite(),
                "Kontrolle"
            );
            f.saeubere();
            p.saeubere();
            assert_eq!(f.hochpass(&k, 1.0), TptSvf::default().hochpass(&k, 1.0));
            assert_eq!(p.tiefpass(g, 1.0), Einpol::default().tiefpass(g, 1.0));
        }
    }

    /// Jeder Glätter kommt zur Ruhe, auch wo die letzten Schritte weggerundet werden: mit den Zeiten und Werten von
    /// Hall, Echo, Ducker und Summe, bei jeder Rate. Solange er nicht ruht, bewegt ihn der nächste Schritt; ruht er,
    /// ändert kein Schritt mehr ein Bit. Kontrolle: Mindestens einer steht dabei neben seinem Ziel; wer nach dem
    /// Ziel fragte, wartete dort für immer.
    #[test]
    fn jeder_glaetter_kommt_zur_ruhe() {
        let mut daneben = 0;
        for fs in [44_100.0f32, 48_000.0, 96_000.0, 192_000.0] {
            for (tau, takt) in [
                (12.0f32, 1u32),
                (20.0, 1),
                (40.0, 1),
                (30.0, 32),
                (60.0, 32),
            ] {
                for (von, nach) in [
                    (2.0f32, 2.4f32),
                    (1.0, 1_152.0),
                    (200.0, 320.0),
                    (9_000.0, 6_500.0),
                    (0.35, 0.38),
                    (0.0, 0.7),
                    (0.7, 0.0),
                    (8.2, 3.4),
                ] {
                    let mut g = Glatt::neu(fs, tau, takt, von);
                    g.setze(nach);
                    assert!(!g.ruht(), "Kontrolle: {von} nach {nach} ist unterwegs");
                    let grenze = (2.0 * fs) as u32 / takt;
                    let mut schritte = 0;
                    while !g.ruht() {
                        let vorher = g.wert();
                        assert_ne!(g.naechstes().to_bits(), vorher.to_bits());
                        schritte += 1;
                        assert!(
                            schritte < grenze,
                            "{fs} Hz, {tau} ms je {takt}: {von} nach {nach} ruht nie"
                        );
                    }
                    let fest = g.wert();
                    assert_eq!(g.naechstes().to_bits(), fest.to_bits());
                    assert!(
                        (fest - nach).abs() <= 1e-3 * nach.abs().max(1.0),
                        "{fest} statt {nach}"
                    );
                    daneben += u32::from(fest != nach);
                }
            }
        }
        assert!(daneben > 0, "Kontrolle: keiner blieb neben dem Ziel stehen");
    }
}
