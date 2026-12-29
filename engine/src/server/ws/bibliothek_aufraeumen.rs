//! `libClean`: zählen, wegnehmen, zurückholen. Die Regeln stehen in `bibliothek/aufraeumen.rs`; hier stehen Schloss,
//! Speichern und Antwort.

use std::collections::HashSet;

use tracing::info;

use super::{bibliothek_antwort, speichere_bibliothek};
use crate::bibliothek::aufraeumen;
use crate::server::protocol::{BibliothekAufraeumen, Event};
use crate::server::state::AppState;

pub(super) fn beantworte(state: &AppState, id: u32, aktion: BibliothekAufraeumen) -> Event {
    // Nachgesehen wird auf einer Kopie: Ein Laufwerk, das nicht antwortet, hält so nur diese Antwort auf.
    let stand = state.mit_bibliothek(|b| b.clone());
    let sage = |meldung: String, schwer: bool| {
        bibliothek_antwort(state, id, "", None, Some(meldung), schwer)
    };
    let gesichert = |meldung: String| match speichere_bibliothek(state) {
        // Der Speicherfehler verdrängt die Erfolgsmeldung.
        Some(fehler) => sage(fehler, true),
        None => sage(meldung, false),
    };
    match aktion {
        BibliothekAufraeumen::Zaehlen => {
            let fehlend = aufraeumen::sieh_nach(&stand);
            let frueher = aufraeumen::beiseite(&stand).ok().flatten();
            Event::LibAufraeumen {
                id,
                ohne_angaben: fehlend.ohne_angaben.len(),
                mit_angaben: fehlend.mit_angaben.len(),
                fern: fehlend.fern,
                zurueck: frueher.map_or(0, |alt| aufraeumen::fuege_ein(&mut stand.clone(), alt)),
            }
        }
        BibliothekAufraeumen::Zurueckholen => {
            let alt = match aufraeumen::beiseite(&stand) {
                Ok(Some(alt)) => alt,
                Ok(None) => return sage("Es gibt nichts zurückzuholen".into(), false),
                Err(grund) => return sage(grund, true),
            };
            let zahl = state.mit_bibliothek(|b| aufraeumen::fuege_ein(b, alt));
            info!(zurueck = zahl, "Aufgeraeumte Titel zurueckgeholt");
            gesichert(format!("{zahl} Titel zurückgeholt"))
        }
        BibliothekAufraeumen::Alle | BibliothekAufraeumen::OhneAngaben => {
            let fehlend = aufraeumen::sieh_nach(&stand);
            let bleiben: usize = fehlend.fern.values().sum();
            let zusatz = if bleiben > 0 {
                format!("; {bleiben} bleiben, ihr Laufwerk oder Ordner fehlt gerade")
            } else {
                String::new()
            };
            let mut weg: HashSet<String> = fehlend.ohne_angaben.into_iter().collect();
            if aktion == BibliothekAufraeumen::Alle {
                weg.extend(fehlend.mit_angaben);
            }
            if weg.is_empty() {
                return sage(format!("Kein Titel zu entfernen{zusatz}"), false);
            }
            // Der Stand von jetzt, nicht der von vor der Prüfung. Der Rückweg brächte sonst den alten Titel.
            let jetzt = state.mit_bibliothek(|b| b.clone());
            if let Err(grund) = aufraeumen::lege_beiseite(&jetzt, &weg) {
                return sage(format!("Nichts entfernt: {grund}"), true);
            }
            let zahl = state.mit_bibliothek(|b| aufraeumen::nimm_heraus(b, &weg));
            info!(entfernt = zahl, bleiben, "Bibliothek aufgeraeumt");
            gesichert(format!("{zahl} Titel ohne Datei entfernt{zusatz}"))
        }
    }
}
