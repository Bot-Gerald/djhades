//! Jedes Schreiben eines Stücks in seiner Reihenfolge, damit es sich auf einen früheren Moment zurückstellen lässt.
//!
//! Ein Moment ist eine Nummer. Jedes Schreiben zählt die Bearbeitungsnummer hoch (`editRevision`), auch ein Zurück. Mit
//! einer Uhrzeit ginge das nur ungefähr.
//!
//! Fehlt ein Schreiben in der Kette, gibt es eine Absage und keinen halben Stand.

use super::{
    EditError, EditErrorCode, Entry, Recorded, VERLAUF_BUDGET_BYTES, apply, art, difference, merke,
    tafel, traegt, unberuehrt, vergiss, wahl_heilen,
};
use crate::projekt::Project;
use std::collections::VecDeque;
use std::sync::Arc;

/// So viele Schreiben merkt sie sich höchstens, über alle Projekte. Ihr Gewicht begrenzt [`VERLAUF_BUDGET_BYTES`].
const EINTRAEGE_MAX: usize = 4096;

/// Die Bearbeitungsnummer (`editRevision`) eines Projekts vor und nach einem Schreiben.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Nummern {
    pub(crate) vor: u64,
    pub(crate) nach: u64,
}

impl Nummern {
    pub(crate) fn von(alt: &Project, neu: &Project) -> Self {
        Self {
            vor: alt.edit_revision,
            nach: neu.edit_revision,
        }
    }
}

type Bewegt = (Arc<Entry>, bool);

#[derive(Debug)]
enum Was {
    /// Ohne Schritt änderte das Schreiben nichts, das zum Stand gehört (eine Musterwahl).
    Geschrieben {
        nummern: Nummern,
        schritt: Option<Bewegt>,
    },
    /// Hier endet jeder Weg zurück: Diese Änderung lässt sich nicht umkehren.
    Bruch,
}

#[derive(Debug)]
struct Eintrag {
    projekt: String,
    was: Was,
}

impl Eintrag {
    fn bytes(&self) -> usize {
        match &self.was {
            Was::Geschrieben {
                schritt: Some((schritt, _)),
                ..
            } => schritt.bytes,
            _ => 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Luecke {
    Bruch,
    Fremd,
    ZuWeit,
}

impl Luecke {
    fn absage(self) -> EditError {
        nicht_zurueck(match self {
            Self::Bruch => "danach kam eine Änderung, die sich nicht zurückrechnen lässt",
            Self::Fremd => "danach schrieb ein anderes Programm in dieses Stück",
            Self::ZuWeit => "er liegt zu weit zurück",
        })
    }
}

fn nicht_zurueck(grund: &str) -> EditError {
    EditError::neu(
        EditErrorCode::NotApplicable,
        format!("Dieser Takt lässt sich nicht zurückholen: {grund}."),
    )
}

/// Alle Schreiben aller Projekte, das älteste zuerst.
#[derive(Debug, Default)]
pub(super) struct Chronik {
    eintraege: VecDeque<Eintrag>,
    bytes: usize,
}

impl Chronik {
    /// Wohin ein Schreiben gehört — fast immer ans Ende.
    ///
    /// Zwei Sitzungen kommen erst hierher, wenn die Datei wieder frei ist. Dann ordnen die Nummern.
    fn stelle_fuer(&self, projekt: &str, neu: Nummern) -> usize {
        let mut stelle = self.eintraege.len();
        let eigene = self.eintraege.iter().enumerate().rev();
        for (i, e) in eigene.filter(|(_, e)| e.projekt == projekt) {
            match &e.was {
                Was::Geschrieben { nummern: n, .. } if n.nach > neu.nach && n.nach != neu.vor => {
                    stelle = i;
                }
                _ => break,
            }
        }
        stelle
    }

    /// Merkt ein Schreiben.
    pub(super) fn schreibe(&mut self, projekt: &str, nummern: Nummern, schritt: Option<Bewegt>) {
        let stelle = self.stelle_fuer(projekt, nummern);
        let eintrag = Eintrag {
            projekt: projekt.to_string(),
            was: Was::Geschrieben { nummern, schritt },
        };
        self.bytes += eintrag.bytes();
        self.eintraege.insert(stelle, eintrag);
        self.begrenze();
    }

    /// Merkt eine Änderung, hinter die es kein Zurück gibt. Zwei hintereinander sind eine.
    pub(super) fn bruch(&mut self, projekt: &str) {
        let letzter = self.eintraege.iter().rev().find(|e| e.projekt == projekt);
        if letzter.is_some_and(|e| matches!(e.was, Was::Bruch)) {
            return;
        }
        self.eintraege.push_back(Eintrag {
            projekt: projekt.to_string(),
            was: Was::Bruch,
        });
        self.begrenze();
    }

    fn begrenze(&mut self) {
        while self.eintraege.len() > EINTRAEGE_MAX
            || (self.bytes > VERLAUF_BUDGET_BYTES && self.eintraege.len() > 1)
        {
            let Some(alt) = self.eintraege.pop_front() else {
                break;
            };
            self.bytes = self.bytes.saturating_sub(alt.bytes());
        }
    }

    /// Der Weg vom Stand `heute` zurück zum Stand `ziel`, der jüngste Schritt zuerst.
    fn rueckweg(&self, projekt: &str, ziel: u64, heute: u64) -> Result<Vec<Bewegt>, Luecke> {
        let mut schritte = Vec::new();
        let mut steht_auf = heute;
        for e in self.eintraege.iter().rev().filter(|e| e.projekt == projekt) {
            if steht_auf == ziel {
                break;
            }
            let Was::Geschrieben { nummern, schritt } = &e.was else {
                return Err(Luecke::Bruch);
            };
            if nummern.nach != steht_auf {
                return Err(Luecke::Fremd);
            }
            schritte.extend(schritt.clone());
            steht_auf = nummern.vor;
        }
        if steht_auf == ziel {
            Ok(schritte)
        } else {
            Err(Luecke::ZuWeit)
        }
    }

    /// Die Nummer, auf der das Projekt nach dem jüngsten Eintrag steht.
    #[cfg(test)]
    pub(super) fn steht_auf(&self, projekt: &str) -> Option<u64> {
        let e = self.eintraege.iter().rev().find(|e| e.projekt == projekt)?;
        match &e.was {
            Was::Geschrieben { nummern, .. } => Some(nummern.nach),
            Was::Bruch => None,
        }
    }
}

/// Der Stand des Projekts bei der Nummer `nummer`, gerechnet aus `heute`.
/// Geschrieben wird nichts.
pub(crate) fn stand_zu(
    name: &str,
    nummer: u64,
    heute: &Project,
) -> Result<(Project, usize), EditError> {
    let schritte = tafel()
        .chronik
        .rueckweg(name, nummer, heute.edit_revision)
        .map_err(Luecke::absage)?;
    Ok((zurueckrechnen(heute, &schritte)?, schritte.len()))
}

/// Der Stand, auf dem ein Fenster sitzt, das noch die Nummer `nummer` zeigt: Zwischen ihm und `heute` liegt genau, was ihm
/// fehlt.
pub(crate) fn stand_dort(
    name: &str,
    nummer: u64,
    heute: &Project,
    revision: &str,
) -> Option<Project> {
    if tafel().gesehen.get(name).map(String::as_str) != Some(revision) {
        return None;
    }
    let (mut dort, _) = stand_zu(name, nummer, heute).ok()?;
    dort.edit_revision = nummer;
    Some(dort)
}

/// Läuft die Schritte rückwärts, den jüngsten zuerst.
///
/// Vor jedem wird gefragt, ob der Stand ihn trägt (`traegt`), und zwar Note für Note in ihrer Folge (`unberuehrt`): Die Kette
/// der Nummern sagt, dass nichts fehlt, das hier sagt, dass auch der Inhalt stimmt.
fn zurueckrechnen(heute: &Project, schritte: &[Bewegt]) -> Result<Project, EditError> {
    let mut stand = heute.clone();
    for (schritt, zurueckgenommen) in schritte {
        let (hin, zurueck) = if *zurueckgenommen {
            (&schritt.backward, &schritt.forward)
        } else {
            (&schritt.forward, &schritt.backward)
        };
        let absage = |grund: &str| {
            nicht_zurueck(&format!("„{}“ geht nicht zurück ({grund})", schritt.label))
        };
        traegt(&stand, hin).map_err(|abweichend| absage(&abweichend))?;
        if !unberuehrt(&stand, hin) {
            return Err(absage("die Noten stehen anders da"));
        }
        apply(&mut stand, zurueck).map_err(|fehler| absage(&fehler.message))?;
    }
    wahl_heilen(&mut stand);
    Ok(stand)
}

/// Merkt einen geholten Stand.
///
/// Liegt oben schon einer, löst der neue ihn ab, statt sich auf ihn zu legen: Wie oft man auch von Takt zu Takt springt,
/// ein Zurück führt ins Jetzt.
///
/// Die Musterwahl gehört hier zum Schritt.
pub(crate) fn merke_geholten_stand(
    name: &str,
    sitzung: Option<u32>,
    alt: &Project,
    neu: &Project,
    revision: &str,
    titel: &str,
) -> Recorded {
    let sprung = match difference(alt, neu) {
        Ok(sprung) => sprung,
        Err(grund) => {
            let verworfen = vergiss(name);
            return Recorded::Unbekannt { verworfen, grund };
        }
    };
    let davor = {
        let tafel = tafel();
        tafel
            .faecher
            .get(&tafel.fach(name, sitzung))
            .filter(|verlauf| verlauf.geholt == Some(alt.edit_revision))
            .and_then(|verlauf| verlauf.undo.back().cloned())
            // Den Sprung eines anderen löst keiner ab: Er bleibt dessen eigener Schritt.
            .filter(|davor| davor.gast == tafel.gast(name, sitzung))
    };
    let nummern = Nummern::von(alt, neu);
    let gemerkt = merke(name, sitzung, nummern, sprung, revision, Some(titel));
    if !matches!(gemerkt, Recorded::Gemerkt(_)) {
        return gemerkt;
    }
    // Der ganze Weg vom Jetzt hierher, statt der zwei Schritte über den Stand dazwischen.
    let ganzer_weg = davor.and_then(|davor| {
        let mut jetzt = alt.clone();
        apply(&mut jetzt, &davor.backward).ok()?;
        difference(&jetzt, neu).ok()
    });
    let mut wache = tafel();
    let tafel = &mut *wache;
    let fach = tafel.fach(name, sitzung);
    let Some(verlauf) = tafel.faecher.get_mut(&fach) else {
        return gemerkt;
    };
    verlauf.geholt = Some(neu.edit_revision);
    if let Some(weg) = ganzer_weg {
        let sprung = verlauf.undo.back().cloned();
        verlauf.undo.truncate(verlauf.undo.len().saturating_sub(2));
        if weg.forward.is_empty() {
            // Der Sprung führte genau ins Jetzt zurück: Es gibt nichts mehr zurückzunehmen.
            verlauf.geholt = None;
        } else {
            let art = art(&weg);
            let (marke, gast) =
                sprung.map_or((titel.to_string(), None), |s| (s.label.clone(), s.gast));
            let schritt = Entry::gemessen(marke, art, weg.forward, weg.backward);
            verlauf.undo.push_back(Arc::new(schritt.von_gast(gast)));
        }
    }
    Recorded::Gemerkt(tafel.stats(name, sitzung))
}

#[cfg(test)]
#[path = "chronik_tests.rs"]
mod tests;
