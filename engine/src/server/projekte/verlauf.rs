//! Ein Schritt zurück oder vor an `PUT /projekt?…&format=bearbeitung`.
//!
//! Lesen, Rechnen und Schreiben unter einem Schloss, wie bei den Gerätetaten.
//!
//! Die Quittung trägt, was sich geändert hat (`aenderung`, [`crate::projekt::aenderung`]): Die Oberfläche kennt den
//! neuen Stand damit, ohne das ganze Projekt zu lesen. Geplant wird wie nach jedem Schreiben vom Folger, nahtlos.
//!
//! Ein Schritt, der nie mehr geht, wird verworfen — und nur er.

use super::*;
use crate::projekt::{aenderung, seq_freeze};

/// Was der Schritt nicht tun kann, in dem Wort der Absage.
fn tunwort(richtung: bearbeitung::Direction) -> &'static str {
    match richtung {
        bearbeitung::Direction::Undo => "zurücknehmen",
        bearbeitung::Direction::Redo => "wiederholen",
    }
}

/// Wirft den Schritt weg und sagt es. Ein Fehler der Platte ist kein solcher Grund. Der Schritt eines Gasts im Verlauf eines
/// Fensters bleibt liegen (`Plan::bleibt`).
fn schritt_verwerfen(
    name: &str,
    richtung: bearbeitung::Direction,
    plan: &bearbeitung::Plan,
    grund: &str,
) -> Response {
    bearbeitung::verwerfe_geplanten(name, plan);
    let schritt = &plan.label;
    bearbeitung_absage(&bearbeitung::EditError {
        code: bearbeitung::EditErrorCode::ObjectChanged,
        message: format!(
            "„{schritt}“ geht nicht mehr {}: {grund}. {}",
            match richtung {
                bearbeitung::Direction::Undo => "zurück",
                bearbeitung::Direction::Redo => "vor",
            },
            if plan.bleibt {
                "Er bleibt im Verlauf."
            } else {
                "Der Schritt entfällt."
            }
        ),
        expected_revision: None,
        current_revision: None,
    })
}

/// Fährt den Schritt. Der Eintrag im Verlauf wandert erst nach dem Schreiben.
pub(super) fn fahren(
    ordner: &Path,
    name: &str,
    richtung: bearbeitung::Direction,
    erwartet: &str,
    sitzung: Option<u32>,
) -> Response {
    let beginn = std::time::Instant::now();
    let ms = |bis: std::time::Duration| u64::try_from(bis.as_millis()).unwrap_or(u64::MAX);
    let Some(ziel) = datei_in(ordner, name) else {
        return nichts();
    };
    let nicht_ladbar = |grund: String| {
        (
            platten_status(&grund, StatusCode::UNPROCESSABLE_ENTITY),
            format!("Projekt nicht kanonisch ladbar: {grund}"),
        )
            .into_response()
    };
    let schloss = schloss_fuer(&ziel);
    let wache = schloss.lock().unwrap_or_else(|e| e.into_inner());
    let prozess_schloss = match ablage::acquire_project_lock(&ziel) {
        Ok(schloss) => schloss,
        Err(grund) => return nicht_ladbar(grund),
    };
    let stand = match lies_gesperrt(&ziel) {
        Ok(Some(stand)) => stand,
        Ok(None) => return nichts(),
        Err(grund) => return nicht_ladbar(grund),
    };
    // Hat eine andere Sitzung eines davon verändert, ist das ein Konflikt (409, `objectChanged`)
    // — und der Schritt, der sich nie mehr bewegen lässt, wird verworfen, damit er nicht jeden
    // weiteren Griff an derselben Stelle scheitern lässt. Den eines Gasts behält der Verlauf des
    // Fensters.
    let plan = match bearbeitung::plan(name, sitzung, richtung, &stand.revision, &stand.modell) {
        Ok(plan) => plan,
        Err(fehler) => {
            if fehler.code == bearbeitung::EditErrorCode::ObjectChanged {
                let verworfen = bearbeitung::verwerfe(name, sitzung, richtung);
                info!(
                    name,
                    ?verworfen,
                    tat = richtung.wort(),
                    "Schritt nicht gefahren - ein Objekt wurde veraendert"
                );
            }
            return bearbeitung_absage(&fehler);
        }
    };
    if stand.revision != erwartet {
        info!(name, revision = %stand.revision, "Bearbeitung nicht gefahren - Konflikt");
        return wahl_tat::konflikt_ohne_inhalt(Some(&stand.revision));
    }
    let mut projekt = Project::clone(&stand.modell);
    if let Err(fehler) = bearbeitung::apply(&mut projekt, &plan.operations) {
        // Verloren ist damit nur dieser Schritt: Die übrigen und die der anderen Sitzungen prüfen ihre Objekte selbst.
        info!(name, grund = %fehler.message, "Schritt verworfen - sein Ort fehlt");
        let grund = "Was dabei geändert wurde, gibt es nicht mehr";
        return schritt_verwerfen(name, richtung, &plan, grund);
    }
    // Die Musterwahl gehört keinem Schritt.
    bearbeitung::wahl_heilen(&mut projekt);
    // Ein eingefrorenes Muster schützt seine Teile auch vor Zurück und Vor — mit
    // einer Absage dieses Wegs statt der des Plattennetzes in `ablage`.
    if seq_freeze::hat_freeze(&projekt)
        && let Err(grund) = seq_freeze::schreiben_erlaubt(&stand.modell, &projekt)
    {
        return bearbeitung_absage(&bearbeitung::EditError {
            code: bearbeitung::EditErrorCode::NotApplicable,
            message: format!(
                "Der Schritt „{}“ lässt sich nicht {}: {grund}. Nichts ist geschrieben.",
                plan.label,
                tunwort(richtung)
            ),
            expected_revision: None,
            current_revision: None,
        });
    }
    // Vor der Platte wird gefragt, ob das Ergebnis gilt.
    if let Err(grund) = projekt.validate() {
        warn!(name, schritt = %plan.label, %grund, "Schritt verworfen - das Ergebnis waere ungueltig");
        let grund = "Seither baut etwas anderes darauf auf";
        return schritt_verwerfen(name, richtung, &plan, grund);
    }
    // Undo ist eine neue, höhere Revision — kein Zurückspulen des Zählers.
    projekt.edit_revision = projekt.edit_revision.saturating_add(1);
    let gerechnet = beginn.elapsed();
    // Der neue Stand geht dabei in den Lesespeicher: Der Folger plant ihn, ohne die Datei zu lesen.
    let geschrieben = schreibe_kanonisch_gesperrt(ordner, name, &ziel, &projekt, Some(&stand));
    drop(prozess_schloss);
    drop(wache);
    let revision = match geschrieben {
        Ok(revision) => revision,
        Err(SchreibFehler::Konflikt { revision, .. }) => {
            return wahl_tat::konflikt_ohne_inhalt(revision.as_deref());
        }
        Err(SchreibFehler::Variante(write)) => return favoriten::response(*write, sitzung),
        Err(SchreibFehler::NameVerboten) => return nichts(),
        Err(SchreibFehler::Platte(grund)) => {
            error!(name, %grund, "Bearbeitung nicht geschrieben");
            return (
                platten_status(&grund, StatusCode::INTERNAL_SERVER_ERROR),
                grund,
            )
                .into_response();
        }
    };
    let nummern = bearbeitung::Nummern::von(&stand.modell, &projekt);
    let plan = bearbeitung::nachgemessen(plan, richtung, &stand.modell, &projekt);
    let verlauf = bearbeitung::vollzogen(name, sitzung, richtung, &revision, nummern, &plan);
    let geschrieben_nach = beginn.elapsed();
    // `save_locked` gleicht die Schemaversion beim Schreiben an den Inhalt an; die Änderung nennt, was in der Datei steht.
    projekt.schema_version = projekt.noetige_schema_version();
    // Lässt sie sich nicht darstellen, fehlt sie, und die Oberfläche liest den ganzen Stand.
    let geaendert = aenderung::als_json(&stand.modell, &projekt, &stand.revision, &revision)
        .inspect_err(|grund| warn!(name, %grund, "Zurueck/Vor ohne Aenderung in der Quittung"))
        .ok();
    let edit_revision = projekt.edit_revision;
    // Als `kanonisch` gemeldet, nicht als eigenes Format: Es *ist* ein kanonisches
    // Schreiben, und jede Oberfläche, die auf `projektGeschrieben` hört, soll danach
    // dasselbe tun wie nach jedem anderen.
    melde_geschrieben(name, "kanonisch", &revision, sitzung);
    info!(
        name,
        tat = richtung.wort(),
        %revision,
        rechnen_ms = ms(gerechnet),
        schreiben_ms = ms(geschrieben_nach - gerechnet),
        aenderung_bytes = geaendert.as_ref().map_or(0, String::len),
        gesamt_ms = ms(beginn.elapsed()),
        "Bearbeitung gefahren"
    );
    let mut rumpf = bearbeitung_verlauf(&verlauf);
    rumpf["revision"] = serde_json::Value::String(revision.clone());
    rumpf["tat"] = serde_json::Value::String(richtung.wort().into());
    rumpf["schritt"] = serde_json::Value::String(plan.label);
    let rumpf = match geaendert {
        Some(roh) => mit_rohfeld(rumpf.to_string(), "aenderung", &roh),
        None => rumpf.to_string(),
    };
    mit_edit_revision(json_bearbeitung(rumpf, &revision), edit_revision)
}

/// Die Quittung einer Schreibtat als Text, mit der Änderung von `alt` nach `neu`: Wer genau auf `vorher` steht,
/// rechnet den neuen Stand und liest das Projekt nicht. Lässt sie sich nicht darstellen, fehlt sie.
pub(super) fn quittung(
    rumpf: &serde_json::Value,
    alt: &Project,
    neu: &Project,
    vorher: &str,
    nachher: &str,
) -> String {
    match aenderung::als_json(alt, neu, vorher, nachher) {
        Ok(roh) => mit_rohfeld(rumpf.to_string(), "aenderung", &roh),
        Err(grund) => {
            warn!(%grund, "Schreibquittung ohne Aenderung");
            rumpf.to_string()
        }
    }
}

/// Hängt ein fertiges JSON-Feld an ein nicht leeres JSON-Objekt. Der Umweg über einen Baum sortierte die Schlüssel der
/// gelieferten Noten (siehe Kopf von [`crate::projekt::aenderung`]).
pub(super) fn mit_rohfeld(mut objekt: String, name: &str, roh: &str) -> String {
    debug_assert!(objekt.ends_with('}') && objekt.len() > 2);
    objekt.pop();
    objekt.push_str(&format!(",\"{name}\":{roh}}}"));
    objekt
}

#[cfg(test)]
#[path = "verlauf_tests.rs"]
mod tests;
