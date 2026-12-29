//! Rückgängig überlebt das Neuladen: unter welcher Nummer ein Verlauf heute liegt.
//!
//! Der Verlauf liegt je Projekt und Sitzung, und die Sitzungsnummer entsteht mit jeder Verbindung neu. Ein Fenster nennt
//! beim Verbinden darum auch seine Kennung (`fenster=` an `/ws`, `ui/js/fenster-kennung.js`), die ein Neuladen übersteht.
//! Kommt sie mit einer neuen Nummer wieder, ziehen alle Fächer der alten mit um.
//!
//! Genau eine Stelle folgt einer überholten Nummer: [`Tafel::fach`].

use super::chronik::Chronik;
use super::{History, Key, tafel};
use std::collections::HashMap;

/// Alle Verläufe und wem sie gehören, unter einem Schloss.
#[derive(Default)]
pub(super) struct Tafel {
    pub(super) faecher: HashMap<Key, History>,
    /// Jedes Schreiben aller Sitzungen. Sie gehört keinem Fenster und geht mit keinem.
    pub(super) chronik: Chronik,
    fenster: HashMap<String, u32>,
    /// Überholte Sitzung → die, unter der ihre Fächer heute liegen. Immer nur ein Schritt weit, auch nach dem dritten
    /// Neuladen: Zieht ein Fach weiter, ziehen die Einträge mit, die auf es zeigen.
    pub(super) nachfolger: HashMap<u32, u32>,
    /// Je Sitzung, an welchem Projekt ihre Schritte in das Fach welches Fensters gehen ([`super::geteilt`]).
    pub(super) gaeste: HashMap<u32, HashMap<String, u32>>,
    pub(super) gesehen: HashMap<String, String>,
}

impl Tafel {
    /// Unter welcher Nummer die Fächer dieser Sitzung heute liegen.
    pub(super) fn heute(&self, sitzung: u32) -> u32 {
        self.nachfolger.get(&sitzung).copied().unwrap_or(sitzung)
    }

    /// Das Fach, in das diese Sitzung schreibt: ihres, wie es heute heißt, oder das des Fensters, bei dem sie zu Gast ist.
    pub(super) fn fach(&self, name: &str, sitzung: Option<u32>) -> Key {
        let wessen = sitzung.map(|s| self.heute(self.bei(name, s).unwrap_or(s)));
        (name.to_string(), wessen)
    }

    /// Das Fenster `kennung` ist jetzt unter `neu` verbunden. `true`: Die Engine kannte es, und seine Fächer liegen dort.
    ///
    /// Ob die alte Verbindung schon zu ist, spielt keine Rolle: Nach F5 kommt die neue oft an, bevor das Ende der alten
    /// bemerkt ist.
    fn uebernimm(&mut self, kennung: &str, neu: u32) -> bool {
        let Some(alt) = self.fenster.insert(kennung.to_string(), neu) else {
            return false;
        };
        for ziel in self.nachfolger.values_mut().filter(|ziel| **ziel == alt) {
            *ziel = neu;
        }
        self.nachfolger.insert(alt, neu);
        let projekte: Vec<String> = self
            .faecher
            .keys()
            .filter(|(_, sitzung)| *sitzung == Some(alt))
            .map(|(name, _)| name.clone())
            .collect();
        for name in projekte {
            if let Some(verlauf) = self.faecher.remove(&(name.clone(), Some(alt))) {
                self.faecher.insert((name, Some(neu)), verlauf);
            }
        }
        true
    }

    /// Wirft die Fächer einer Sitzung weg und mit ihnen alles, was auf sie zeigt.
    pub(super) fn vergiss(&mut self, sitzung: u32) -> usize {
        let mut verworfen = 0;
        self.faecher.retain(|(_, wessen), verlauf| {
            let weg = *wessen == Some(sitzung);
            if weg {
                verworfen += verlauf.undo.len() + verlauf.redo.len();
            }
            !weg
        });
        self.fenster.retain(|_, zuletzt| *zuletzt != sitzung);
        self.gaeste_vergessen(sitzung);
        self.nachfolger.retain(|_, ziel| *ziel != sitzung);
        verworfen
    }

    fn verfalle(&mut self, kennung: &str, sitzung: u32) -> Option<usize> {
        (self.fenster.get(kennung) == Some(&sitzung)).then(|| self.vergiss(sitzung))
    }
}

/// Eine Kennung, wie die Oberfläche sie zieht: kurz und ohne Sonderzeichen. Jede andere gilt als keine.
pub(crate) fn kennung_gilt(kennung: &str) -> bool {
    (1..=64).contains(&kennung.len())
        && kennung
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Ein Fenster verbindet sich: Sein Verlauf liegt ab jetzt unter `neu`. Siehe [`Tafel::uebernimm`].
pub(crate) fn verbinde(kennung: &str, neu: u32) -> bool {
    tafel().uebernimm(kennung, neu)
}

/// Die Frist eines geschlossenen Fensters ist um. Siehe [`Tafel::verfalle`].
pub(crate) fn verfalle(kennung: &str, sitzung: u32) -> Option<usize> {
    tafel().verfalle(kennung, sitzung)
}

/// Unter welcher Nummer das Fach dieser Sitzung heute liegt, für die Tests.
#[cfg(test)]
pub(crate) fn heutige_sitzung(sitzung: u32) -> u32 {
    tafel().heute(sitzung)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tafel_mit(sitzung: u32, projekte: &[&str]) -> Tafel {
        let mut tafel = Tafel::default();
        for name in projekte {
            let fach = tafel.fach(name, Some(sitzung));
            tafel.faecher.insert(fach, History::default());
        }
        tafel
    }

    fn liegt(tafel: &Tafel, name: &str, sitzung: u32) -> bool {
        tafel
            .faecher
            .contains_key(&(name.to_string(), Some(sitzung)))
    }

    /// F5: Alle Fächer des Fensters ziehen um, und die alte Nummer zeigt auf das neue Fach.
    #[test]
    fn dasselbe_fenster_nimmt_alle_faecher_mit() {
        let mut tafel = tafel_mit(5, &["Nacht", "Tag"]);
        assert!(!tafel.uebernimm("fenster-a", 5), "zum ersten Mal da");
        assert!(tafel.uebernimm("fenster-a", 9), "die Engine kennt es");
        for name in ["Nacht", "Tag"] {
            assert!(liegt(&tafel, name, 9) && !liegt(&tafel, name, 5));
            assert_eq!(
                tafel.fach(name, Some(5)),
                (name.to_string(), Some(9)),
                "wer noch die alte Nummer nennt, landet im neuen Fach"
            );
        }
        assert_eq!(
            tafel.fach("Nacht", None),
            ("Nacht".to_string(), None),
            "das sitzungslose Fach folgt niemandem"
        );
    }

    /// Dreimal F5: Jede frühere Nummer zeigt auf das letzte Fach, und jeder Eintrag bleibt einen Schritt weit.
    #[test]
    fn eine_kette_zeigt_immer_auf_das_letzte_fach() {
        let mut tafel = tafel_mit(1, &["Nacht"]);
        for neu in [1, 2, 3, 4] {
            tafel.uebernimm("fenster-a", neu);
        }
        assert!(liegt(&tafel, "Nacht", 4));
        for alt in [1, 2, 3, 4] {
            assert_eq!(tafel.heute(alt), 4, "von {alt}");
        }
        // Und mit dem Fach geht alles, was auf es zeigt.
        tafel.vergiss(4);
        assert!(
            tafel.faecher.is_empty() && tafel.fenster.is_empty() && tafel.nachfolger.is_empty()
        );
        assert_eq!(tafel.heute(1), 1);
    }

    /// Zwei Fenster behalten jedes seinen Verlauf; ein Neuladen des einen rührt das andere nicht an.
    #[test]
    fn ein_zweites_fenster_behaelt_seinen_eigenen_verlauf() {
        let mut tafel = tafel_mit(5, &["Nacht"]);
        tafel.uebernimm("fenster-a", 5);
        tafel.uebernimm("fenster-b", 6);
        let fach = tafel.fach("Nacht", Some(6));
        tafel.faecher.insert(fach, History::default());
        tafel.uebernimm("fenster-a", 7);
        assert!(liegt(&tafel, "Nacht", 7) && liegt(&tafel, "Nacht", 6));
        assert_eq!(tafel.heute(6), 6);
        tafel.vergiss(7);
        assert!(liegt(&tafel, "Nacht", 6), "das andere bleibt");
        assert_eq!(tafel.fenster.len(), 1);
    }

    /// Kommt das Fenster vor dem Ablauf wieder, tut die Frist der alten Verbindung nichts mehr.
    #[test]
    fn die_frist_trifft_nur_ein_fenster_das_nicht_wiederkam() {
        let mut tafel = tafel_mit(5, &["Nacht"]);
        tafel.uebernimm("fenster-a", 5);
        tafel.uebernimm("fenster-a", 6);
        assert_eq!(tafel.verfalle("fenster-a", 5), None);
        assert!(liegt(&tafel, "Nacht", 6), "der Verlauf lebt weiter");
        assert_eq!(tafel.verfalle("fenster-a", 6), Some(0));
        assert!(tafel.faecher.is_empty() && tafel.nachfolger.is_empty());
        assert_eq!(
            tafel.verfalle("fenster-a", 6),
            None,
            "zweimal schadet nicht"
        );
    }

    #[test]
    fn eine_kennung_ist_kurz_und_ohne_sonderzeichen() {
        assert!(kennung_gilt("3f2a6c1e-8a55-4d0e-9d5b-0c9f1f6f7a10"));
        assert!(kennung_gilt(&"a".repeat(64)));
        for keine in ["", " ", "a b", "a/b", "ä", &"a".repeat(65)] {
            assert!(!kennung_gilt(keine), "{keine:?}");
        }
    }
}
