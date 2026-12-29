//! Expliziter Undo-/Redo-Vertrag und Bankzugang über das vorhandene Werkzeug.

use serde_json::{Value, json};

use crate::{Dienst, name_taugt, text_von, url_kodieren, werkzeug_fehler};

impl Dienst {
    pub(super) fn sequenzer_archiv(&self, args: &Value) -> Value {
        let project = text_von(args, "projekt").unwrap_or_default();
        let fail = |text: &str, revision: Option<&str>, status: &str| {
            werkzeug_fehler(text, self.kopf(&project, revision, status))
        };
        if !name_taugt(&project) || project.is_empty() {
            return fail("Einen gültigen Projektnamen wählen", None, "ungueltig");
        }
        let deck = match super::adresse(args) {
            Ok(deck) => deck,
            Err(e) => return fail(&e, None, "ungueltig"),
        };
        // Die fremde Sitzungsnummer wird vor jedem Drahtzugriff abgelehnt.
        if let Some(session) = args.get("sitzung").filter(|v| !v.is_null())
            && session.as_u64() != Some(u64::from(self.sitzung))
        {
            return fail(
                "Der Verlauf gehört ausschließlich dieser MCP-Sitzung",
                None,
                "sitzung_fremd",
            );
        }
        let (mut document, revision) = match self.kanonisch(&project) {
            Ok(read) => read,
            Err(e) => return e,
        };
        // Damit gilt auch bei Verlaufstat oder Bankliste die angegebene Adresse.
        let overview = match super::bank::list(&document, deck.as_deref(), args) {
            Ok(list) => list,
            Err(e) => return fail(&e, Some(&revision), "ungueltig"),
        };
        let action = args["aktion"].as_str().unwrap_or("");
        if action == "bankLesen" {
            return self.werkzeug_ok(&project, Some(&revision), "ok", overview);
        }
        let history = matches!(action, "verlauf" | "rueckgaengig" | "wiederholen");
        let expected = text_von(args, "erwartet");
        if action != "verlauf" && expected.as_deref().is_some_and(|e| e != revision) {
            return fail(
                "Der Projektstand hat sich geändert; nichts geschrieben",
                Some(&revision),
                "konflikt",
            );
        }
        if !history && expected.is_none() {
            return fail(
                "Eine Bankänderung braucht erwartet als Dateirevision",
                Some(&revision),
                "unvollstaendig",
            );
        }
        let path = format!(
            "/projekt?name={}&format={}&sitzung={}&erwartet={}",
            url_kodieren(&project),
            if history { "bearbeitung" } else { "kanonisch" },
            self.sitzung,
            url_kodieren(&revision)
        );
        let response = if action == "verlauf" {
            self.motor.hole(&path)
        } else if history {
            self.motor.setze(&path, &json!({"tat":action}).to_string())
        } else {
            document = match super::bank::change(&document, deck.as_deref(), args) {
                Ok(document) => document,
                Err(e) => return fail(&e, Some(&revision), "ungueltig"),
            };
            if let Some(edit) = document["editRevision"].as_u64() {
                document["editRevision"] = json!(edit.saturating_add(1));
            }
            self.motor.setze(&path, &document.to_string())
        };
        let response = match response {
            Ok(response) => response,
            Err(e) => return self.motor_fehler(&project, &e),
        };
        let mut value = response.wert();
        let new_revision = value["revision"]
            .as_str()
            .or(response.revision.as_deref())
            .map(str::to_string);
        if response.status != 200 {
            return fail(
                &format!(
                    "Kein Schritt ausgeführt (HTTP {}): {}",
                    response.status,
                    response.rumpf.trim()
                ),
                new_revision.as_deref(),
                if response.status == 409 {
                    "konflikt"
                } else {
                    "abgelehnt"
                },
            );
        }
        if new_revision.is_none() {
            return fail(
                "Die Engine hat keine Dateirevision bestätigt; Projekt vor weiterem Schreiben neu lesen",
                None,
                "unbestaetigt",
            );
        }
        if !history {
            value = super::schreib_quittung(
                super::bank::list(&document, deck.as_deref(), &json!({})).unwrap_or(json!({})),
                &value,
            );
        }
        // Datei und laufender Plan haben getrennte Revisionen. Ein Verlaufgriff
        // spielt nichts an und lädt keinen Klang; Aktivierung ist ausdrücklich.
        if action == "verlauf" {
            value["momente"] = json!(self.momente(&project, 40));
        }
        value["liveUnveraendert"] = json!(true);
        value["hinweis"] = json!(
            "Gespeicherter Stand; der laufende Plan bleibt bestehen. Für Wiedergabe ausdrücklich aktivieren oder aktivierenMitKlang wählen."
        );
        let saved_name = value["projekt"].as_str().unwrap_or(&project).to_string();
        self.werkzeug_ok(
            &saved_name,
            new_revision.as_deref(),
            match action {
                "verlauf" => "ok",
                "rueckgaengig" => "zurueckgenommen",
                "wiederholen" => "wiederhergestellt",
                _ => "geschrieben",
            },
            value,
        )
    }
}
