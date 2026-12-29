//! Sinus-Oszillator.
//!
//! Echtzeit-Zone.

use std::f64::consts::TAU;

/// Ein Sinus mit gleitender Phase.
///
/// Die Phase läuft in `f64` von 0 bis 1. `f32` würde hier über Minuten
/// hörbar wegdriften, weil sich der Rundungsfehler jedes Inkrements aufsummiert;
/// `f64` kostet nichts und erspart das.
#[derive(Debug, Clone)]
pub struct Sinus {
    /// Aktuelle Phase im Bereich 0.0 bis 1.0.
    phase: f64,
    /// Phasenfortschritt pro Sample.
    inkrement: f64,
    abtastrate: f64,
}

impl Sinus {
    /// Neuer Oszillator, Phase bei null.
    pub fn neu(abtastrate: f32, frequenz_hz: f32) -> Self {
        let mut s = Self {
            phase: 0.0,
            inkrement: 0.0,
            abtastrate: f64::from(abtastrate.max(1.0)),
        };
        s.setze_frequenz(frequenz_hz);
        s
    }

    /// Setzt die Frequenz. Werte werden auf einen hörbaren, gutartigen Bereich begrenzt
    /// — auch damit niemals durch Null geteilt oder über Nyquist hinaus gerechnet wird.
    pub fn setze_frequenz(&mut self, hz: f32) {
        let nyquist = self.abtastrate * 0.5;
        let sicher = f64::from(hz).clamp(0.0, nyquist * 0.95);
        self.inkrement = sicher / self.abtastrate;
    }

    /// Nächstes Sample im Bereich -1.0 bis 1.0.
    #[inline]
    pub fn naechstes(&mut self) -> f32 {
        let wert = (self.phase * TAU).sin() as f32;
        self.phase += self.inkrement;
        // Kein `%`: eine Subtraktion reicht, weil das Inkrement immer < 1 ist.
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        wert
    }

    /// Setzt die Phase auf null. Nur beim Start benutzen — mitten im Ton erzeugt ein
    /// Phasensprung einen Knack.
    pub fn phase_zuruecksetzen(&mut self) {
        self.phase = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    #[test]
    fn beginnt_bei_null_und_steigt() {
        let mut o = Sinus::neu(SR, 1_000.0);
        assert!(o.naechstes().abs() < 1e-6, "erstes Sample muss 0 sein");
        assert!(o.naechstes() > 0.0, "danach muss es steigen");
    }

    #[test]
    fn bleibt_im_wertebereich() {
        let mut o = Sinus::neu(SR, 997.0);
        for _ in 0..200_000 {
            let s = o.naechstes();
            assert!((-1.0..=1.0).contains(&s), "Sample ausserhalb -1..1: {s}");
        }
    }

    #[test]
    fn trifft_die_frequenz() {
        // Nulldurchgänge zählen: bei 1000 Hz sind es 2 pro Periode,
        // in einer Sekunde also rund 2000.
        let mut o = Sinus::neu(SR, 1_000.0);
        let mut vorher = o.naechstes();
        let mut durchgaenge = 0;
        for _ in 0..(SR as usize - 1) {
            let jetzt = o.naechstes();
            if (vorher < 0.0) != (jetzt < 0.0) {
                durchgaenge += 1;
            }
            vorher = jetzt;
        }
        assert!(
            (1990..=2010).contains(&durchgaenge),
            "erwartet ~2000 Nulldurchgänge, gezählt {durchgaenge}"
        );
    }

    #[test]
    fn frequenz_wird_unter_nyquist_gehalten() {
        // Weit über Nyquist angefordert: darf nicht aliasen oder explodieren.
        let mut o = Sinus::neu(SR, 500_000.0);
        for _ in 0..1000 {
            assert!(o.naechstes().is_finite());
        }
    }

    #[test]
    fn negative_frequenz_wird_zu_stille() {
        let mut o = Sinus::neu(SR, -100.0);
        for _ in 0..100 {
            assert_eq!(o.naechstes(), 0.0);
        }
    }
}
