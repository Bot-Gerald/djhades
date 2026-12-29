//! Kennzeichnung der MCP-Messantworten.

use serde_json::{Value, json};

pub(crate) fn is_tool(name: &str) -> bool {
    matches!(
        name,
        "hoeren"
            | "datei_untersuchen"
            | "deck_verlauf"
            | "einsaetze"
            | "noten_aus_audio"
            | "spektrum"
            | "stelle_genau"
            | "dateien_vergleichen"
            | "analyse_starten"
            | "bibliothek_analyse"
    )
}

pub(crate) fn contains_measurements(name: &str) -> bool {
    matches!(
        name,
        "beat_spielen" | "beat_rendern" | "schnitt_export" | "quellen_trennen"
    )
}

pub(crate) fn label_note(wert: &mut Value) {
    if let Some(objekt) = wert.as_object_mut() {
        objekt.insert(
            "messhinweis".into(),
            json!("Messung, kein Hörurteil und keine Hörabnahme."),
        );
        objekt.insert("hoerurteil".into(), json!(false));
    }
}

fn label(wert: &mut Value) {
    if let Some(objekt) = wert.as_object_mut() {
        objekt.insert("aussageart".into(), json!("Messung"));
        objekt.insert("hoerurteil".into(), json!(false));
    }
}

pub(crate) fn annotate_response(name: &str, mut antwort: Value) -> Value {
    if (is_tool(name) || contains_measurements(name)) && antwort["isError"] == false {
        if is_tool(name) {
            label(&mut antwort["structuredContent"]);
        } else {
            label_note(&mut antwort["structuredContent"]);
        }
        // Text und strukturierte Antwort bleiben identisch.
        antwort["content"][0]["text"] = json!(antwort["structuredContent"].to_string());
    }
    antwort
}

pub(crate) fn annotate_job(art: &str, wert: &mut Value) {
    if matches!(
        art,
        "analyse" | "untersuchung" | "noten" | "vergleich" | "stapelanalyse"
    ) {
        label(wert);
        label(&mut wert["ergebnis"]);
    }
    if matches!(art, "beatRendern" | "export" | "trennung") {
        label_note(wert);
        label_note(&mut wert["ergebnis"]);
    }
    // Export-/Trennantworten enthalten neben Dateien auch Messwerte.
    for feld in ["lautheit", "messung"] {
        if let Some(messung) = wert["ergebnis"].get_mut(feld) {
            label(messung);
        }
    }
}
