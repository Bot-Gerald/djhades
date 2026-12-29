//! Ein Verlauf für zwei: Was ein Agent an einem offenen Stück ändert, nimmt Strg + Z in dem Fenster zurück, in dem es offen
//! ist.
//!
//! Jede Sitzung hat ihr eigenes Fach.
//!
//! Keiner nimmt dem anderen etwas weg. Geht es nicht, bleibt der Schritt liegen. Für den Gast sieht der Verlauf aus wie
//! sein eigener.

use super::{Direction, Entry, HistoryStats, Key, Tafel, tafel};
use std::sync::Arc;

/// Damit beginnt der Satz eines Schritts, den ein Gast getan hat: Er steht so an Zurück und in der Liste des Fensters.
pub(crate) const AGENT: &str = "Agent: ";

/// Ab jetzt gehen die Schritte der Sitzung `gast` an diesem Projekt in das Fach von `fenster`; `None`: wieder in ihr eigenes.
pub(crate) fn teile_fach(name: &str, gast: u32, fenster: Option<u32>) {
    let mut tafel = tafel();
    match fenster.filter(|fenster| *fenster != gast) {
        Some(fenster) => {
            let bei = tafel.gaeste.entry(gast).or_default();
            bei.insert(name.to_string(), fenster);
        }
        None => {
            if let Some(bei) = tafel.gaeste.get_mut(&gast) {
                bei.remove(name);
            }
        }
    }
}

/// Der Satz, wie er im Verlauf steht.
pub(super) fn satz(marke: String, gast: Option<u32>) -> String {
    match gast {
        Some(_) => format!("{AGENT}{marke}"),
        None => marke,
    }
}

impl Tafel {
    /// Bei welchem Fenster diese Sitzung an diesem Projekt zu Gast ist.
    pub(super) fn bei(&self, name: &str, sitzung: u32) -> Option<u32> {
        self.gaeste.get(&sitzung)?.get(name).copied()
    }

    /// `sitzung`, wenn sie hier Gast ist: Damit sind ihre Schritte gezeichnet.
    pub(super) fn gast(&self, name: &str, sitzung: Option<u32>) -> Option<u32> {
        sitzung.filter(|s| self.bei(name, *s).is_some())
    }

    /// Das eigene Fach eines Gasts.
    fn eigenes_fach(&self, name: &str, gast: u32) -> Key {
        (name.to_string(), Some(self.heute(gast)))
    }

    /// Wo der Schritt liegt, den diese Sitzung als Nächstes bewegt: das Fach und die Stelle in seinem Stapel.
    ///
    /// Ein Fenster bewegt den obersten. Ein Gast den obersten, den er selbst getan hat; hat er dort keinen, gilt sein eigenes
    /// Fach.
    pub(super) fn stelle(
        &self,
        name: &str,
        sitzung: Option<u32>,
        richtung: Direction,
    ) -> Option<(Key, usize)> {
        let oberster = |fach: Key| {
            let anzahl = self.faecher.get(&fach)?.stapel(richtung).len();
            Some((fach, anzahl.checked_sub(1)?))
        };
        let fach = self.fach(name, sitzung);
        let Some(gast) = self.gast(name, sitzung) else {
            return oberster(fach);
        };
        let seiner = self.faecher.get(&fach).and_then(|verlauf| {
            verlauf
                .stapel(richtung)
                .iter()
                .rposition(|schritt| schritt.gast == Some(gast))
        });
        match seiner {
            Some(stelle) => Some((fach, stelle)),
            None => oberster(self.eigenes_fach(name, gast)),
        }
    }

    /// Der Stand des Verlaufs, wie diese Sitzung ihn sieht: ein Fenster alles in seinem Fach, ein Gast nur seine Schritte.
    pub(super) fn stats(&self, name: &str, sitzung: Option<u32>) -> HistoryStats {
        let stand = |fach: &Key, gast: Option<u32>| {
            let verlauf = self.faecher.get(fach)?;
            Some(verlauf.stats_von(gast))
        };
        let fach = self.fach(name, sitzung);
        let gast = self.gast(name, sitzung);
        let hier = stand(&fach, gast);
        let da = |s: &HistoryStats| s.undo_groups + s.redo_groups > 0;
        gast.filter(|_| !hier.as_ref().is_some_and(da))
            .and_then(|gast| stand(&self.eigenes_fach(name, gast), None))
            .or(hier)
            .unwrap_or_else(HistoryStats::leer)
    }

    /// Nimmt genau diesen Schritt von seinem Stapel und legt `als` auf den anderen desselben Fachs. `false`: Er liegt in
    /// keinem mehr.
    ///
    /// Gesucht wird der Schritt selbst, nicht der oberste.
    pub(super) fn bewege(
        &mut self,
        name: &str,
        schritt: &Arc<Entry>,
        als: &Arc<Entry>,
        richtung: Direction,
    ) -> bool {
        self.faecher
            .iter_mut()
            .filter(|((projekt, _), _)| projekt == name)
            .any(|(_, verlauf)| verlauf.bewege(schritt, als, richtung))
    }

    /// Eine Sitzung ist fort: Sie ist nirgends mehr Gast, und niemand mehr bei ihr. Vor dem Ende ihrer Nachfolge zu rufen.
    pub(super) fn gaeste_vergessen(&mut self, sitzung: u32) {
        self.gaeste.remove(&sitzung);
        let nachfolger = &self.nachfolger;
        for bei in self.gaeste.values_mut() {
            bei.retain(|_, fenster| {
                nachfolger.get(fenster).copied().unwrap_or(*fenster) != sitzung
            });
        }
        self.gaeste.retain(|_, bei| !bei.is_empty());
    }
}

#[cfg(test)]
#[path = "geteilt_tests.rs"]
mod tests;
