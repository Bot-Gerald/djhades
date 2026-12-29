//! Die Abgriffe der Referenzaufnahme.
//!
//! Der [`Rekorder`] hängt unter `cfg(test)` am Produktions-Mixer und schreibt die
//! Zwischenwerte der Mischschleife mit — dieselben Zahlen, die im Betrieb
//! weitergerechnet werden, nicht eine zweite Rechnung daneben. Im Betrieb gibt es
//! weder das Feld im Mixer noch einen der Aufrufe: Alles in `engine.rs`, was hierher
//! führt, steht hinter `#[cfg(test)]`.

use crate::deck::MAX_KANAELE;

/// Ein Stereoframe: `[links, rechts]`.
pub(crate) type Frame = [f32; 2];

/// Die Stellen im Signalweg, an denen die Mischschleife einen Wert herausgibt.
///
/// Reihenfolge = Reihenfolge im Signalweg. Bei den ersten beiden gibt es einen
/// Wert je Kanal, bei den übrigen einen je Frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Abgriffstelle {
    /// Kanalzug hinter Trim, Isolator und Filter, vor dem Insert-Slot.
    /// Bei umgangenem Insert ist das zugleich der PFL-Abgriff.
    VorKanalfx,
    /// Kanalzug hinter Fader und Crossfader.
    NachFader,
    /// Ausgang des Schnitt-Abspielkopfs, vor der Summe.
    SchnittAusgang,
    /// Die Summe aller Quellen samt Effekt-Return, vor Summenregler und
    /// Ausgangsstufe — zugleich der Booth-Abgriff.
    VorMaster,
    /// Hinter dem Summenregler, vor der Ausgangsstufe (Limiter, Farbmodi).
    NachSummenregler,
    /// Hinter der Ausgangsstufe: genau das, was in den Gerätepuffer geht.
    NachMaster,
}

impl Abgriffstelle {
    /// Alle Stellen in Signalreihenfolge.
    pub(crate) const ALLE: [Abgriffstelle; 6] = [
        Self::VorKanalfx,
        Self::NachFader,
        Self::SchnittAusgang,
        Self::VorMaster,
        Self::NachSummenregler,
        Self::NachMaster,
    ];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::VorKanalfx => "vor_kanalfx",
            Self::NachFader => "nach_fader",
            Self::SchnittAusgang => "schnitt_ausgang",
            Self::VorMaster => "vor_master",
            Self::NachSummenregler => "nach_summenregler",
            Self::NachMaster => "nach_master",
        }
    }
}

/// Schreibt die Abgriffe eines Laufs mit.
///
/// Alle Spuren sind gleich lang — ein Eintrag je gerechnetem Frame. Läuft die
/// Ruhe-Abkürzung des Mixers (nichts klingt, nichts rampt), rechnet er nicht und gibt
/// Nullen aus.
#[derive(Debug, Default)]
pub(crate) struct Rekorder {
    vor_kanalfx: Vec<Vec<Frame>>,
    nach_fader: Vec<Vec<Frame>>,
    schnitt_ausgang: Vec<Frame>,
    vor_master: Vec<Frame>,
    nach_summenregler: Vec<Frame>,
    nach_master: Vec<Frame>,
    ruhe_frames: u64,
}

impl Rekorder {
    /// Legt Spuren für `kanaele` Kanäle an und reserviert `frames` Frames je Spur.
    pub(crate) fn neu(kanaele: usize, frames: usize) -> Self {
        let kanaele = kanaele.min(MAX_KANAELE);
        let spur = || Vec::with_capacity(frames);
        Self {
            vor_kanalfx: (0..kanaele).map(|_| spur()).collect(),
            nach_fader: (0..kanaele).map(|_| spur()).collect(),
            schnitt_ausgang: spur(),
            vor_master: spur(),
            nach_summenregler: spur(),
            nach_master: spur(),
            ruhe_frames: 0,
        }
    }

    /// Nimmt einen Wert auf. Kanalspuren, die es nicht gibt, bleiben unberührt.
    ///
    /// `NachMaster` ist der letzte Abgriff eines Frames und schließt ihn damit ab:
    /// [`Rekorder::frames`] zählt ihn.
    #[inline]
    pub(crate) fn nimm(&mut self, stelle: Abgriffstelle, kanal: usize, l: f32, r: f32) {
        let frame = [l, r];
        match stelle {
            Abgriffstelle::VorKanalfx => {
                if let Some(spur) = self.vor_kanalfx.get_mut(kanal) {
                    spur.push(frame);
                }
            }
            Abgriffstelle::NachFader => {
                if let Some(spur) = self.nach_fader.get_mut(kanal) {
                    spur.push(frame);
                }
            }
            Abgriffstelle::SchnittAusgang => self.schnitt_ausgang.push(frame),
            Abgriffstelle::VorMaster => self.vor_master.push(frame),
            Abgriffstelle::NachSummenregler => self.nach_summenregler.push(frame),
            Abgriffstelle::NachMaster => self.nach_master.push(frame),
        }
    }

    /// Die Ruhe-Abkürzung hat `frames` Nullframes ausgegeben: überall dasselbe eintragen.
    pub(crate) fn ruhe(&mut self, frames: usize) {
        let nullen = std::iter::repeat_n([0.0f32; 2], frames);
        for spur in self
            .vor_kanalfx
            .iter_mut()
            .chain(self.nach_fader.iter_mut())
        {
            spur.extend(nullen.clone());
        }
        for spur in [
            &mut self.schnitt_ausgang,
            &mut self.vor_master,
            &mut self.nach_summenregler,
            &mut self.nach_master,
        ] {
            spur.extend(nullen.clone());
        }
        self.ruhe_frames += frames as u64;
    }

    pub(crate) fn frames(&self) -> usize {
        self.nach_master.len()
    }

    /// Wie viele Frames die Ruhe-Abkürzung ausgegeben hat, ohne zu rechnen.
    pub(crate) fn ruhe_frames(&self) -> u64 {
        self.ruhe_frames
    }

    /// Die Spur eines Kanals an `VorKanalfx` oder `NachFader`.
    ///
    /// Panikt bei einer anderen Stelle oder einem Kanal, der nicht aufgenommen wird —
    /// das ist ein Fehler im Test, kein Messwert.
    pub(crate) fn kanal(&self, stelle: Abgriffstelle, kanal: usize) -> &[Frame] {
        let spuren = match stelle {
            Abgriffstelle::VorKanalfx => &self.vor_kanalfx,
            Abgriffstelle::NachFader => &self.nach_fader,
            andere => panic!("{} ist kein Kanalabgriff", andere.name()),
        };
        spuren
            .get(kanal)
            .unwrap_or_else(|| panic!("Kanal {kanal} wird nicht aufgenommen"))
    }

    /// Die Spur eines Summenabgriffs (`SchnittAusgang` bis `NachMaster`).
    pub(crate) fn summe(&self, stelle: Abgriffstelle) -> &[Frame] {
        match stelle {
            Abgriffstelle::SchnittAusgang => &self.schnitt_ausgang,
            Abgriffstelle::VorMaster => &self.vor_master,
            Abgriffstelle::NachSummenregler => &self.nach_summenregler,
            Abgriffstelle::NachMaster => &self.nach_master,
            andere => panic!("{} ist ein Kanalabgriff", andere.name()),
        }
    }

    /// Prüft, dass alle Spuren gleich lang sind. Sonst stimmt etwas mit dem Haken nicht
    /// (oder die Kanalzahl hat sich mitten in der Aufnahme geändert).
    pub(crate) fn pruefe_laengen(&self) -> Result<(), String> {
        let soll = self.frames();
        let mut falsch = Vec::new();
        for (name, spur) in [
            ("schnitt_ausgang", &self.schnitt_ausgang),
            ("vor_master", &self.vor_master),
            ("nach_summenregler", &self.nach_summenregler),
        ] {
            if spur.len() != soll {
                falsch.push(format!("{name}: {} statt {soll}", spur.len()));
            }
        }
        for (name, spuren) in [
            ("vor_kanalfx", &self.vor_kanalfx),
            ("nach_fader", &self.nach_fader),
        ] {
            for (kanal, spur) in spuren.iter().enumerate() {
                if spur.len() != soll {
                    falsch.push(format!("{name}[{kanal}]: {} statt {soll}", spur.len()));
                }
            }
        }
        if falsch.is_empty() {
            Ok(())
        } else {
            Err(falsch.join("; "))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn die_namen_sind_die_aus_plus_eine_ergaenzung() {
        let namen: Vec<_> = Abgriffstelle::ALLE.iter().map(|s| s.name()).collect();
        assert_eq!(
            namen,
            [
                "vor_kanalfx",
                "nach_fader",
                "schnitt_ausgang",
                "vor_master",
                "nach_summenregler",
                "nach_master",
            ]
        );
    }

    #[test]
    fn ein_frame_ist_erst_mit_nach_master_gezaehlt_und_alle_spuren_bleiben_gleich_lang() {
        let mut r = Rekorder::neu(2, 4);
        for n in 0..3 {
            let x = n as f32;
            for kanal in 0..2 {
                r.nimm(Abgriffstelle::VorKanalfx, kanal, x, -x);
                r.nimm(Abgriffstelle::NachFader, kanal, x, -x);
            }
            r.nimm(Abgriffstelle::SchnittAusgang, 0, 0.0, 0.0);
            r.nimm(Abgriffstelle::VorMaster, 0, x, -x);
            r.nimm(Abgriffstelle::NachSummenregler, 0, x, -x);
            r.nimm(Abgriffstelle::NachMaster, 0, x, -x);
        }
        assert_eq!(r.frames(), 3);
        assert!(r.pruefe_laengen().is_ok());
        r.ruhe(5);
        assert_eq!(r.frames(), 8);
        assert_eq!(r.ruhe_frames(), 5);
        assert!(r.pruefe_laengen().is_ok());
        assert_eq!(r.kanal(Abgriffstelle::VorKanalfx, 1)[2], [2.0, -2.0]);
        assert_eq!(r.kanal(Abgriffstelle::VorKanalfx, 1)[3], [0.0, 0.0]);
    }

    /// Kontrolle zur Längenprüfung: Sie muss eine zu kurze Spur auch finden.
    #[test]
    fn die_laengenpruefung_findet_eine_zu_kurze_spur() {
        let mut r = Rekorder::neu(1, 4);
        r.nimm(Abgriffstelle::NachMaster, 0, 0.0, 0.0);
        let klage = r.pruefe_laengen().expect_err("eine Spur fehlt");
        assert!(klage.contains("vor_master"), "{klage}");
        assert!(klage.contains("vor_kanalfx[0]"), "{klage}");
    }

    #[test]
    fn ein_nicht_aufgenommener_kanal_wird_still_uebergangen() {
        let mut r = Rekorder::neu(1, 4);
        r.nimm(Abgriffstelle::VorKanalfx, 5, 1.0, 1.0);
        assert!(r.kanal(Abgriffstelle::VorKanalfx, 0).is_empty());
    }
}
