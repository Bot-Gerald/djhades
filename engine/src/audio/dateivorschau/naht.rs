//! Der Übergang von der klingenden Fassung eines Stücks zur nächsten.
//!
//! Echtzeit: läuft im Callback, die Suche einmal je neuer Fassung.
//!
//! Nach einem Dreh an der Tonhöhe schwingt die neue Fassung anders als die alte. An derselben Stelle übergeblendet löschen sie
//! sich mitunter aus, und jeder Dreh flattert. Darum setzt die neue um höchstens eine Schwingung versetzt ein, dort, wo beide
//! am ähnlichsten laufen.

/// So lang ist die Blende.
const DAUER_MS: usize = 20;
/// So weit neben der klingenden Stelle darf die neue Fassung einsetzen: gut eine Schwingung einer tiefen Männerstimme.
const WEITE_MS: usize = 6;
/// Verglichen wird ein grober Umriss mit so vielen Punkten je Sekunde; Grundton und erste Formanten entscheiden.
const UMRISS_HZ: usize = 12_000;

type Frame = (f32, f32);

#[derive(Debug, Default)]
pub(super) struct Naht {
    /// Leer: Dieser Spieler setzt nichts fort.
    alt: Box<[Frame]>,
    bei: usize,
    umriss_alt: Box<[f32]>,
    umriss_neu: Box<[f32]>,
    /// Frames je Punkt des Umrisses.
    je: usize,
}

/// Skalarprodukt, acht Bahnen nebeneinander.
fn produkt(x: &[f32], y: &[f32]) -> f32 {
    let mut summen = [0.0f32; 8];
    for (x, y) in x.as_chunks::<8>().0.iter().zip(y.as_chunks::<8>().0) {
        for ((s, x), y) in summen.iter_mut().zip(x).zip(y) {
            *s += x * y;
        }
    }
    summen.iter().sum()
}

impl Naht {
    pub(super) fn neu(abtastrate: u32) -> Self {
        let rate = abtastrate as usize;
        let je = (rate / UMRISS_HZ).max(1);
        let punkte = rate * DAUER_MS / 1000 / je;
        let weite = rate * WEITE_MS / 1000 / je;
        Self {
            alt: vec![(0.0, 0.0); punkte * je].into_boxed_slice(),
            bei: punkte * je,
            umriss_alt: vec![0.0; punkte].into_boxed_slice(),
            umriss_neu: vec![0.0; punkte + 2 * weite].into_boxed_slice(),
            je,
        }
    }

    /// Länge der Blende in Frames; null heißt, dieser Spieler setzt nichts fort.
    pub(super) fn frames(&self) -> usize {
        self.alt.len()
    }

    /// Beginnt den Übergang: `alt(n)` ist, was in `n` Frames geklungen hätte, `neu(n)` die neue Fassung `n` Frames neben
    /// derselben Stelle. Heraus kommt der Versatz, mit dem sie einsetzt.
    pub(super) fn beginne(
        &mut self,
        alt: impl Fn(usize) -> Frame,
        neu: impl Fn(isize) -> Frame,
    ) -> isize {
        for (n, frame) in self.alt.iter_mut().enumerate() {
            *frame = alt(n);
        }
        self.bei = 0;
        let je = self.je.max(1);
        let weite = (self.umriss_neu.len() - self.umriss_alt.len()) / 2;
        let links = (weite * je) as isize;
        for (punkt, frames) in self.umriss_alt.iter_mut().zip(self.alt.chunks_exact(je)) {
            *punkt = frames.iter().map(|f| f.0 + f.1).sum();
        }
        for (i, punkt) in self.umriss_neu.iter_mut().enumerate() {
            let ab = (i * je) as isize - links;
            *punkt = (ab..ab + je as isize).map(&neu).map(|f| f.0 + f.1).sum();
        }
        // Die klingende Stelle bleibt, solange keine andere deutlich besser passt; von gleich guten gilt die nähere.
        let mut best = (weite, self.aehnlich(weite));
        for v in 0..=2 * weite {
            let guete = self.aehnlich(v) - 0.03 * v.abs_diff(weite) as f32 / weite.max(1) as f32;
            if guete > best.1 + 0.002 {
                best = (v, guete);
            }
        }
        if best.0 == weite {
            return 0;
        }
        ((best.0 as f32 + self.gipfel(best.0)) * je as f32).round() as isize - links
    }

    /// Wie ähnlich beide Fassungen laufen, wenn der Umriss der neuen `v` Punkte weiter rechts beginnt: −1 bis 1.
    fn aehnlich(&self, v: usize) -> f32 {
        let alt = &self.umriss_alt[..];
        let neu = self.umriss_neu.get(v..v + alt.len()).unwrap_or(&[]);
        produkt(alt, neu) / (produkt(alt, alt) * produkt(neu, neu)).sqrt().max(1e-9)
    }

    /// Der Gipfel der Ähnlichkeit zwischen den Punkten um `v`, als Teil eines Punktes.
    fn gipfel(&self, v: usize) -> f32 {
        if v == 0 {
            return 0.0;
        }
        let (l, m, r) = (self.aehnlich(v - 1), self.aehnlich(v), self.aehnlich(v + 1));
        let krumm = l - 2.0 * m + r;
        if krumm < -1e-6 {
            (0.5 * (l - r) / krumm).clamp(-0.5, 0.5)
        } else {
            0.0
        }
    }

    /// Was in `voraus` Frames klingt, wenn die neue Fassung dort `neu` hat.
    pub(super) fn frame(&self, voraus: usize, neu: Frame) -> Frame {
        let bei = self.bei + voraus;
        let Some(alt) = self.alt.get(bei) else {
            return neu;
        };
        let anteil = (bei + 1) as f32 / self.alt.len() as f32;
        (
            alt.0 + (neu.0 - alt.0) * anteil,
            alt.1 + (neu.1 - alt.1) * anteil,
        )
    }

    pub(super) fn weiter(&mut self) {
        self.bei = (self.bei + 1).min(self.alt.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ton(hz: f32, rate: u32) -> impl Fn(isize) -> Frame {
        move |n| {
            let x = (n as f32 / rate as f32 * hz * std::f32::consts::TAU).sin() * 0.3;
            (x, x)
        }
    }

    /// Der leiseste Moment einer Blende von 220 auf 247 Hz, über viele Stellen der alten Schwingung.
    fn leisester_moment(rate: u32, sucht: bool) -> f32 {
        let (alt, neu) = (ton(220.0, rate), ton(247.0, rate));
        let mut leisester = f32::MAX;
        for ab in (0..rate as isize / 2).step_by(977) {
            let mut naht = Naht::neu(rate);
            let gefunden = naht.beginne(|n| alt(ab + n as isize), |n| neu(ab + n));
            assert!(gefunden.unsigned_abs() <= rate as usize * WEITE_MS / 1000);
            let versatz = if sucht { gefunden } else { 0 };
            let (n, um) = (naht.frames(), naht.frames() / 5);
            let kraft: f32 = (n / 2 - um..n / 2 + um)
                .map(|k| naht.frame(k, neu(ab + versatz + k as isize)).0.powi(2))
                .sum();
            leisester = leisester.min((kraft / (2 * um) as f32).sqrt());
        }
        leisester
    }

    /// Die neue Fassung setzt dort ein, wo beide gleich schwingen: Der Ton bricht im Übergang nicht ein. Kontrolle: An
    /// derselben Stelle übergeblendet verschwindet er mitunter fast ganz.
    #[test]
    fn beim_wechsel_der_tonhoehe_bricht_der_ton_nicht_ein() {
        let voll = 0.3 / std::f32::consts::SQRT_2;
        for rate in [44_100, 48_000, 96_000, 192_000] {
            assert!(leisester_moment(rate, true) > 0.9 * voll, "{rate}");
            assert!(leisester_moment(rate, false) < 0.4 * voll, "{rate}");
        }
    }

    #[test]
    fn dieselbe_fassung_und_stille_bleiben_an_ihrer_stelle() {
        let alt = ton(220.0, 48_000);
        let mut naht = Naht::neu(48_000);
        assert_eq!(naht.beginne(|n| alt(500 + n as isize), |n| alt(500 + n)), 0);
        assert_eq!(naht.beginne(|_| (0.0, 0.0), |_| (0.0, 0.0)), 0);
        assert_eq!(naht.beginne(|_| (0.25, 0.25), |_| (0.25, 0.25)), 0);
    }
}
