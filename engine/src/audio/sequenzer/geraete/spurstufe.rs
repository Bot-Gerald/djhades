//! Die Stufe hinter der Stimmensumme einer Spur: ein Aufruf je Spur und Frame statt einer je Ton.
//!
//! Die Formantbank eines Chors und der Verstärker einer Gitarre gehören zum Instrument, aber nicht zum einzelnen
//! Ton: Je Ton gerechnet kosteten sie das Vielfache, und eine Kennlinie hinter der Summe klingt anders als viele
//! Kennlinien davor. Eine Klangart belegt die Stufe ihrer Spur mit [`super::Merkmale::spurstufe`].
//!
//! Die Stelle: hinter Klang, Instanzen und Clip der Spur, vor Kanalzug, Effektfolge, Pan und Sends. Live ruft sie
//! die Mischschleife (`Sequenzer`), offline der Zwilling (`mustervorhoeren`, auf dem Spurbus vor dem kanonischen
//! Kanal) — dieselbe Funktion auf denselben Werten in derselben Reihenfolge.

use super::GERAET_PARAM_MAX;

/// So viele Werte hält der Speicher einer Stufe (16 KiB je Spur).
pub const STUFE_WERTE: usize = 4096;
/// So lange klingt eine Stufe weich aus, der der Klang genommen wird (Sekunden).
const BLENDE_S: f32 = 0.008;

/// Welche Stufe eine Klangart hinter der Stimmensumme ihrer Spur belegt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SpurstufenArt {
    /// Keine: die Summe geht unverändert in den Kanalzug.
    #[default]
    Keine,
    /// Nur Tests: Resonanz mit Kennlinie und kurzem Echo ([`super::probemodell::Probestufe`]).
    #[cfg(test)]
    Probe,
}

impl SpurstufenArt {
    /// Stimmeneinheiten der Stufe im Livebudget, solange sie rechnet ([`super::gewicht_aus_ns`]). Der Stimmenklau
    /// nimmt sie nie: Sie endet mit ihrer Spur.
    pub const fn gewicht(self) -> u8 {
        match self {
            Self::Keine => 0,
            #[cfg(test)]
            Self::Probe => super::probemodell::STUFE_GEWICHT,
        }
    }
}

/// Das laufende Modell einer Stufe.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Stufenmodell {
    Keins,
    #[cfg(test)]
    Probe(super::probemodell::Probestufe),
}

/// Die Stufe einer Spur mit ihrem Speicher.
#[derive(Debug, Clone)]
pub struct Spurstufe {
    art: SpurstufenArt,
    modell: Stufenmodell,
    /// Der zuletzt ausgegebene Wert je Seite: der Haltewert der Blende, wenn der Klang der Spur wechselt.
    letzter: (f32, f32),
    /// Haltewert und Rest der Blende (1 bis 0) einer abgelösten Stufe.
    rest: (f32, f32),
    rampe: f32,
    schritt: f32,
    speicher: [f32; STUFE_WERTE],
}

impl Spurstufe {
    /// Eine unbelegte Stufe. Im Steuerpfad angelegt.
    pub fn leer(abtastrate: f32) -> Self {
        Self {
            art: SpurstufenArt::Keine,
            modell: Stufenmodell::Keins,
            letzter: (0.0, 0.0),
            rest: (0.0, 0.0),
            rampe: 0.0,
            schritt: Self::blendschritt(abtastrate),
            speicher: [0.0; STUFE_WERTE],
        }
    }

    fn blendschritt(abtastrate: f32) -> f32 {
        1.0 / (BLENDE_S * abtastrate.max(1.0)).max(1.0)
    }

    /// Weich an beiden Enden, wie die Blende einer abgegebenen Stimme.
    #[inline]
    fn weich(rampe: f32) -> f32 {
        rampe * rampe * (3.0 - 2.0 * rampe)
    }

    /// Welche Stufe diese Spur trägt.
    #[inline]
    pub fn art(&self) -> SpurstufenArt {
        self.art
    }

    /// Ob es hier nichts mehr zu rechnen gibt: keine Klangart und keine Blende.
    #[inline]
    pub fn frei(&self) -> bool {
        self.art == SpurstufenArt::Keine && self.rampe <= 0.0
    }

    /// Belegt die Stufe für eine Klangart, mit den Reglern der Spur. `davor` ist der letzte Wert der Spur vor der
    /// Stufe. Der Speicher beginnt leer: höchstens 16 KiB, nur beim Wechsel.
    pub fn belege(
        &mut self,
        art: SpurstufenArt,
        abtastrate: f32,
        werte: &[f32; GERAET_PARAM_MAX],
        davor: (f32, f32),
    ) {
        if self.art == art {
            return;
        }
        let gehoert = if self.art == SpurstufenArt::Keine {
            davor
        } else {
            self.letzter
        };
        let blende = Self::weich(self.rampe);
        self.rest = (
            self.rest.0 * blende + gehoert.0,
            self.rest.1 * blende + gehoert.1,
        );
        self.rampe = if self.rest.0 == 0.0 && self.rest.1 == 0.0 {
            0.0
        } else {
            1.0
        };
        self.letzter = (0.0, 0.0);
        self.schritt = Self::blendschritt(abtastrate);
        self.art = art;
        self.modell = match art {
            SpurstufenArt::Keine => Stufenmodell::Keins,
            #[cfg(test)]
            SpurstufenArt::Probe => {
                self.speicher.fill(0.0);
                Stufenmodell::Probe(super::probemodell::Probestufe::neu(abtastrate, werte))
            }
        };
        let _ = werte;
    }

    /// Gibt der Stufe die Reglerzeile ihrer Spur samt Fahrten — auf demselben Weg, auf dem sie auch die Töne
    /// bekommen (`Sequenzer::gib_zeile_an_instanzen` und der Anschlag). Das Modell glättet selbst.
    #[inline]
    pub fn setze_werte(&mut self, werte: &[f32; GERAET_PARAM_MAX]) {
        match &mut self.modell {
            Stufenmodell::Keins => {
                let _ = werte;
            }
            #[cfg(test)]
            Stufenmodell::Probe(p) => p.setze_werte(werte),
        }
    }

    /// Ein Frame hinter der Stimmensumme. Eine ruhende Stufe ohne Eingang gibt den Eingang unverändert zurück.
    #[inline]
    pub fn schritt(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        let (mut l, mut r) = match &mut self.modell {
            Stufenmodell::Keins => (links, rechts),
            #[cfg(test)]
            Stufenmodell::Probe(p) => {
                let aus = p.schritt(links, rechts, &mut self.speicher);
                self.letzter = aus;
                aus
            }
        };
        if self.rampe > 0.0 {
            let blende = Self::weich(self.rampe);
            l += self.rest.0 * blende;
            r += self.rest.1 * blende;
            self.rampe = (self.rampe - self.schritt).max(0.0);
        }
        (l, r)
    }

    fn modell_ruht(&self) -> bool {
        match &self.modell {
            Stufenmodell::Keins => true,
            #[cfg(test)]
            Stufenmodell::Probe(p) => p.ruht(),
        }
    }

    /// Ob die Stufe ohne Eingang nichts mehr ausgibt.
    #[inline]
    pub fn ruht(&self) -> bool {
        self.rampe <= 0.0 && self.modell_ruht()
    }

    /// Einmal je Block gegen Denormals.
    pub fn saeubere(&mut self) {
        match &mut self.modell {
            Stufenmodell::Keins => {}
            #[cfg(test)]
            Stufenmodell::Probe(p) => p.saeubere(),
        }
    }
}
