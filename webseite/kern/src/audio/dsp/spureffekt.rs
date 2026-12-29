//! Was der Clubfilter von `engine/src/audio/dsp/spureffekt.rs` braucht: die Schnittstelle und zwei kleine Zähler. Das Original bindet
//! alle Spureffekte ein; hier gibt es nur diesen einen, darum stehen die drei Teile für sich, Zeile für Zeile wie dort.

pub(crate) trait Spureffekt: Send {
    fn parameter(&mut self, name: &str, wert: f64);
    fn schritt(&mut self, links: f32, rechts: f32) -> (f32, f32);
    fn ruht(&self) -> bool;
    fn steht(&self) -> bool {
        false
    }
    fn tempo(&mut self, _bpm: f64) {}
    fn lauf_beginnt(&mut self) {}
    fn lauf_endet(&mut self) {}
    fn schlaglage(&mut self, _schlaege: f64) {}
    fn jetzt(&self) -> f32 {
        f32::NAN
    }
}

/// Die Lage im Takt am nächsten Frame.
#[derive(Debug, Clone, Copy)]
pub(super) struct Taktlage {
    schlaege: f64,
    je_frame: f64,
    rate: f64,
}

impl Taktlage {
    pub(super) fn neu(rate: f32, bpm: f64) -> Self {
        let mut s = Self {
            schlaege: 0.0,
            je_frame: 2.0 / f64::from(rate),
            rate: f64::from(rate),
        };
        s.tempo(bpm);
        s
    }

    pub(super) fn tempo(&mut self, bpm: f64) {
        if bpm.is_finite() && bpm > 0.0 {
            self.je_frame = bpm / 60.0 / self.rate;
        }
    }

    pub(super) fn beginne(&mut self) {
        self.schlaege = 0.0;
    }

    /// Wahr nach einem Sprung. Kleine Abweichungen (Rundung) bleiben unberührt.
    pub(super) fn setze(&mut self, schlaege: f64) -> bool {
        let springt =
            schlaege.is_finite() && (schlaege - self.schlaege).abs() > 0.5 * self.je_frame;
        if springt {
            self.schlaege = schlaege;
        }
        springt
    }

    #[inline(always)]
    pub(super) fn weiter(&mut self) {
        self.schlaege += self.je_frame;
    }

    /// Wie weit ein Umlauf von `dauer` Schlägen ist, in 2³² Teilen.
    pub(super) fn umlauf(&self, dauer: f64) -> u32 {
        let u = self.schlaege / dauer;
        ((u - u.floor()) * 4_294_967_296.0) as u32
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Rampe {
    pub(super) wert: f32,
    pub(super) schritt: f32,
    ziel: f32,
}

impl Rampe {
    #[inline]
    pub(super) fn nach(&mut self, ziel: f32, anteil: f32, sofort: bool) {
        self.wert = if sofort { ziel } else { self.ziel };
        self.schritt = (ziel - self.wert) * anteil;
        self.ziel = ziel;
    }

    #[inline]
    pub(super) fn halte(&mut self) {
        self.wert = self.ziel;
        self.schritt = 0.0;
    }
}
