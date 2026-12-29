//! Die Fahrten eines Stücks: je Bahn ihre Punkte und wie weit sie gespielt ist.
//!
//! Wie aus Punkten Strecken werden, steht in `append_fahrt_window` (`engine/src/projekt/planung/compiler.rs`): Je Paar benachbarter Punkte
//! fährt der Regler eine Strecke, davor steht er auf dem ersten Wert, dahinter auf dem letzten. Gefahren wird sie in der Fahrtenbank der
//! Engine ([`crate::audio::sequenzer::fahrten`]). Der Pegel hat keine Strecken: An jedem Punkt gilt dessen Wert, und der Glätter der Spur
//! macht daraus eine Kurve; vor dem ersten Punkt gilt der Pegel der Spur.

/// So heißt in einem Auftrag statt eines Reglerplatzes der Pegel der Spur.
pub const PEGEL: u8 = u8::MAX;

/// Wen eine Bahn führt, und wie.
#[derive(Clone, Copy)]
pub struct Ziel {
    pub spur: u8,
    /// Der Platz des Reglers in der Tafel seiner Klangart, oder [`PEGEL`].
    pub platz: u8,
    /// In Oktaven geführt, oder nur in ganzen Stufen.
    pub log: bool,
    pub stufen: bool,
}

/// Eine Bahn: ein Regler einer Spur, oder ihr Pegel.
pub struct Bahn {
    pub ziel: Ziel,
    /// Tick und Wert, aufsteigend.
    punkte: Vec<(u32, f32)>,
    /// Der Punkt, an den der Lauf als Nächstes kommt.
    naechster: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Auftrag {
    /// Der Regler steht auf diesem Wert.
    Steht(f32),
    /// Er fährt von `von` nach `bis`, den Anteil `t0` hat er schon hinter sich; die Strecke endet am Tick `ende`.
    Faehrt {
        von: f32,
        bis: f32,
        t0: f32,
        ende: u32,
    },
    /// Die Bahn hat hier noch nichts zu sagen: Es gilt der Wert der Spur.
    Frei,
}

impl Bahn {
    /// `None` ohne Punkte. Sie werden geordnet; nicht endliche Werte fallen weg.
    pub fn neu(ziel: Ziel, mut punkte: Vec<(u32, f32)>) -> Option<Self> {
        punkte.retain(|p| p.1.is_finite());
        punkte.sort_by_key(|p| p.0);
        (!punkte.is_empty()).then_some(Self {
            ziel,
            punkte,
            naechster: 0,
        })
    }

    /// Wann der nächste Punkt kommt.
    #[inline]
    pub fn naechster_tick(&self) -> Option<u32> {
        self.punkte.get(self.naechster).map(|p| p.0)
    }

    /// Der Lauf steht am nächsten Punkt: was ab hier gilt. `None`, wenn die Strecke davor schon am Ziel ist. Echtzeit.
    pub fn weiter(&mut self) -> Option<Auftrag> {
        let (_, von) = *self.punkte.get(self.naechster)?;
        self.naechster += 1;
        if self.ziel.platz == PEGEL {
            return Some(Auftrag::Steht(von));
        }
        match self.punkte.get(self.naechster) {
            Some(&(ende, bis)) => Some(Auftrag::Faehrt {
                von,
                bis,
                t0: 0.0,
                ende,
            }),
            // Eine Bahn mit einem einzigen Punkt steht immer auf ihm.
            None => (self.punkte.len() == 1).then_some(Auftrag::Steht(von)),
        }
    }

    /// Setzt den Lauf mitten in die Bahn, an `tick`; ein Frame dauert `je_frame` Ticks. `None`, wenn auf diesem Frame ein Punkt liegt; dann
    /// bestimmt gleich [`Self::weiter`], was gilt. Echtzeit: eine Suche.
    pub fn stelle(&mut self, tick: f64, je_frame: f64) -> Option<Auftrag> {
        let vor = |p: &(u32, f32), stelle: f64| f64::from(p.0) < stelle;
        self.naechster = self
            .punkte
            .partition_point(|p| vor(p, tick - 0.5 * je_frame));
        let danach = self.punkte.get(self.naechster);
        if danach.is_some_and(|p| vor(p, tick + 0.5 * je_frame)) {
            return None;
        }
        let davor = self
            .naechster
            .checked_sub(1)
            .and_then(|i| self.punkte.get(i));
        Some(match (davor, danach) {
            (Some(&(ab, von)), Some(&(ende, bis))) if self.ziel.platz != PEGEL => Auftrag::Faehrt {
                von,
                bis,
                t0: ((tick - f64::from(ab)) / f64::from(ende - ab)) as f32,
                ende,
            },
            (Some(&(_, wert)), _) => Auftrag::Steht(wert),
            (None, Some(&(_, wert))) if self.ziel.platz != PEGEL => Auftrag::Steht(wert),
            _ => Auftrag::Frei,
        })
    }

    /// Der Wert des letzten Punkts, an dem der Lauf vorbei ist: der Pegel, der dort gilt.
    pub fn zuletzt(&self) -> Option<f32> {
        self.punkte.get(self.naechster.checked_sub(1)?).map(|p| p.1)
    }
}
