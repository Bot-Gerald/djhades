//! Additive Ergebnisstufen. Unbekannt bleibt null; fertig allein belegt
//! weder eine gespeicherte Datei noch Liveanwendung oder Verifikation.

use serde_json::{Value, json};

pub(crate) fn annotate(job: &mut Value) {
    let berichtet = job.pointer("/ergebnis/ergebnisstufen").is_some();
    let mut stages = job
        .pointer("/ergebnis/ergebnisstufen")
        .cloned()
        .unwrap_or_else(|| {
            json!({
                "angenommen":true, "rechnend":null, "gespeichert":null,
                "angewendet":null, "verifiziert":null
            })
        });
    let observed = job
        .pointer("/zwischenstand/stufe")
        .and_then(Value::as_str)
        .map(str::to_string);
    if observed.as_deref() == Some("angenommen") && stages["rechnend"].is_null() {
        stages["rechnend"] = json!(false);
    }
    if matches!(
        observed.as_deref(),
        Some("rechnend" | "gespeichert" | "angewendet" | "verifiziert")
    ) {
        stages["rechnend"] = json!(true);
    }
    // Ein beendeter Altjob, der keine Stufen kennt, hat keine bekannte Stufe.
    let unbekannt = !berichtet && observed.is_none() && job["status"] != "laeuft";
    let stage = observed.or_else(|| {
        if unbekannt {
            return None;
        }
        [
            "verifiziert",
            "angewendet",
            "gespeichert",
            "rechnend",
            "angenommen",
        ]
        .into_iter()
        .find(|s| stages[*s] == true)
        .map(str::to_string)
    });
    job["ergebnisstufen"] = stages;
    job["stufe"] = json!(stage);
    if let Some(missing) = job.pointer("/ergebnis/fehlenderSchritt").cloned() {
        job["fehlenderSchritt"] = missing;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fertig_beweist_keine_unbekannten_stufen() {
        let mut job = json!({"status":"fertig","ergebnis":{"zahl":2}});
        annotate(&mut job);
        assert_eq!(job["ergebnisstufen"]["gespeichert"], Value::Null);
        assert_eq!(job["ergebnisstufen"]["angewendet"], Value::Null);
        assert_eq!(job["ergebnisstufen"]["verifiziert"], Value::Null);
        // Ein beendeter Altjob ohne beobachtete Stufe hat keine — nicht „angenommen“.
        assert_eq!(job["stufe"], Value::Null);
        let mut laeuft = json!({"status":"laeuft"});
        annotate(&mut laeuft);
        assert_eq!(
            laeuft["stufe"], "angenommen",
            "ein laufender Job ist angenommen"
        );
        let mut beobachtet = json!({"status":"fertig","zwischenstand":{"stufe":"gespeichert"}});
        annotate(&mut beobachtet);
        assert_eq!(beobachtet["stufe"], "gespeichert");
    }

    #[test]
    fn teilfehler_zeigt_datei_und_fehlenden_schritt() {
        let mut job = json!({"status":"unvollstaendig","ergebnis":{"pfad":"fertig.wav",
            "fehlenderSchritt":"Deck laden","ergebnisstufen":{"angenommen":true,"rechnend":true,"gespeichert":true,"angewendet":false,"verifiziert":false}}});
        annotate(&mut job);
        assert_eq!(job["stufe"], "gespeichert");
        assert_eq!(job["fehlenderSchritt"], "Deck laden");
        assert_eq!(job["ergebnis"]["pfad"], "fertig.wav");
    }
}
