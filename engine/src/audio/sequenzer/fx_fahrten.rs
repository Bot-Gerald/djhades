//! Reglerfahrten auf die Effekte einer Sequenzerspur: dieselben Strecken, Kurven und derselbe Kontrolltakt wie auf
//! Gerätereglern ([`super::fahrten`]), nur ein anderes Ziel.
//!
//! Echtzeit-Zone. Eine zweite Bank [`Fahrten`] mit einer festen Zieltafel daneben: Der Platz in der Tafel ist der
//! Reglerindex der Bank. Keine Allokation, kein Lock, kein I/O, keine Panic. Ohne Fahrt kostet ein Frame einen
//! Vergleich ([`FxFahrten::laeuft`]).

use super::fahrten::{FAHRTEN_MAX, Fahrten};

/// Was eine Bahn bewegt: die Spur, den Effekt (`effektfolge::effekt_kurz`) und den Regler
/// (`effektfolge::EFFEKT_LIVE_PARAMETER`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FxZiel {
    pub spur: u8,
    pub effekt: u32,
    pub kennung: u8,
}

const LEER: FxZiel = FxZiel {
    spur: 0,
    effekt: 0,
    kennung: 0,
};

/// Eine Strecke, wie das Planereignis sie nennt (`CallbackData::Fahrt`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct FxStrecke {
    pub log: bool,
    pub kurve: u8,
    pub frames: u32,
    pub von: f32,
    pub bis: f32,
    pub t0: f32,
    pub t1: f32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct FxFahrten {
    bank: Fahrten,
    ziele: [FxZiel; FAHRTEN_MAX],
    belegt: u32,
}

impl FxFahrten {
    pub(crate) const fn neu() -> Self {
        Self {
            bank: Fahrten::neu(),
            ziele: [LEER; FAHRTEN_MAX],
            belegt: 0,
        }
    }

    /// Ob eine Strecke noch fährt; ohne Fahrt der einzige Vergleich je Frame.
    #[inline]
    pub(crate) fn laeuft(&self) -> bool {
        self.bank.laeuft()
    }

    fn platz_von(&self, ziel: FxZiel) -> Option<usize> {
        let mut m = self.belegt;
        while m != 0 {
            let i = m.trailing_zeros() as usize;
            m &= m - 1;
            if self.ziele.get(i) == Some(&ziel) {
                return Some(i);
            }
        }
        None
    }

    /// Startet eine Strecke und nennt den Wert, der ab jetzt gilt. `None`, wenn die Bank voll ist oder die Zahlen
    /// nicht endlich sind.
    pub(crate) fn starte(&mut self, ziel: FxZiel, s: FxStrecke) -> Option<f32> {
        let i = match self.platz_von(ziel) {
            Some(i) => i,
            None => {
                let frei = !self.belegt;
                if frei == 0 {
                    return None;
                }
                frei.trailing_zeros() as usize
            }
        };
        let index = u8::try_from(i).ok()?;
        let maske = self.bank.starte_von(
            ziel.spur, index, s.log, false, s.kurve, s.frames, s.von, s.bis, s.t0, s.t1, 0,
        );
        if maske == 0 {
            return None;
        }
        *self.ziele.get_mut(i)? = ziel;
        self.belegt |= 1 << i;
        self.bank.wert_ueber(ziel.spur, index, 0.0)
    }

    pub(crate) fn gib_frei(&mut self, ziel: FxZiel) -> bool {
        let Some(i) = self.platz_von(ziel) else {
            return false;
        };
        self.belegt &= !(1 << i);
        let _ = self.bank.gib_frei(ziel.spur, i as u8);
        true
    }

    /// Ein Frame: Im Kontrolltakt bekommt jedes geführte Ziel seinen neuen Wert.
    #[inline]
    pub(crate) fn schritt(&mut self, setze: impl FnMut(FxZiel, f32)) {
        if self.bank.schritt() != 0 {
            self.je_ziel(setze);
        }
    }

    /// Der heutige Wert jedes geführten Ziels, auch stehender Strecken (für eine neu eingesetzte Effektfolge).
    pub(crate) fn je_ziel(&self, mut setze: impl FnMut(FxZiel, f32)) {
        let mut m = self.belegt;
        while m != 0 {
            let i = m.trailing_zeros() as usize;
            m &= m - 1;
            if let Some(&ziel) = self.ziele.get(i)
                && let Some(wert) = self.bank.wert_ueber(ziel.spur, i as u8, 0.0)
            {
                setze(ziel, wert);
            }
        }
    }

    /// Räumt die Bank (Stopp, Sprung, Schleifenpunkt) und nennt jedes Ziel, das damit frei wird.
    pub(crate) fn raeume(&mut self, mut frei: impl FnMut(FxZiel)) {
        let mut m = self.belegt;
        while m != 0 {
            let i = m.trailing_zeros() as usize;
            m &= m - 1;
            if let Some(&ziel) = self.ziele.get(i) {
                frei(ziel);
            }
        }
        self.belegt = 0;
        let _ = self.bank.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::planung::FAHRT_LINEAR;

    /// Eine Filterfahrt läuft in Oktaven, endet exakt auf ihrem Ziel und wird wieder frei; dieselbe Spur trägt zwei
    /// Effekte mit demselben Reglernamen getrennt.
    #[test]
    fn fahrt_auf_einen_effekt_laeuft_in_oktaven_und_wird_frei() {
        let mut b = FxFahrten::neu();
        assert!(!b.laeuft());
        let a = FxZiel {
            spur: 3,
            effekt: 11,
            kennung: 4,
        };
        let z = FxZiel { effekt: 12, ..a };
        let strecke = FxStrecke {
            log: true,
            kurve: FAHRT_LINEAR,
            frames: 1280,
            von: 100.0,
            bis: 6400.0,
            t0: 0.0,
            t1: 1.0,
        };
        // Der Start geht durch Logarithmus und Potenz; nur das Ziel steht exakt.
        let von = b.starte(a, strecke).unwrap();
        assert!((von / 100.0 - 1.0).abs() < 1e-5, "Start {von}");
        assert_eq!(
            b.starte(
                z,
                FxStrecke {
                    frames: 0,
                    t0: 1.0,
                    bis: 500.0,
                    ..strecke
                }
            ),
            Some(500.0)
        );
        let mut letzter = [0.0f32; 2];
        let mut mitte = 0.0;
        for frame in 1..=1280 {
            b.schritt(|ziel, wert| letzter[usize::from(ziel.effekt == 12)] = wert);
            if frame == 640 {
                mitte = letzter[0];
            }
        }
        assert!((mitte - 800.0).abs() < 1.0, "Mitte in Oktaven: {mitte}");
        assert_eq!(letzter, [6400.0, 500.0]);
        assert!(!b.laeuft());
        assert!(b.gib_frei(a));
        assert!(!b.gib_frei(a), "Kontrolle: schon frei");
        let mut frei = Vec::new();
        b.raeume(|ziel| frei.push(ziel));
        assert_eq!(frei, [z]);
    }
}
