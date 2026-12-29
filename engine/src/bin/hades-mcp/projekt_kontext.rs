//! Ein rein lesender Ruf für Datei, UI, laufenden Plan und Live-Klang.

use crate::{Dienst, text_von, url_kodieren, werkzeug_fehler};
use serde_json::{Value, json};

pub fn schema() -> Value {
    json!({"type":"object","additionalProperties":false,"properties":{
        "projekt":{"type":"string","description":"Optionaler Quellname; ohne Namen gilt die Livebindung"},
        "seqDeck":{"type":"string","enum":["global","a","b","c","d","e","f","g","h","i","j","k","l","m","n","o","p"]}
    }})
}

impl Dienst {
    pub(crate) fn projekt_kontext(&self, args: &Value) -> Value {
        let projekt = text_von(args, "projekt").unwrap_or_default();
        let seq = text_von(args, "seqDeck").unwrap_or_else(|| "global".into());
        if (!projekt.is_empty() && !crate::name_taugt(&projekt))
            || (seq != "global" && !crate::live::DECKS.contains(&seq.as_str()))
        {
            return werkzeug_fehler(
                "Projektname oder Sequenzeradresse ungültig",
                self.kopf(&projekt, None, "ungueltig"),
            );
        }
        let mut pfad = format!("/seq-kontext?seqDeck={}", url_kodieren(&seq));
        if !projekt.is_empty() {
            pfad.push_str(&format!("&projekt={}", url_kodieren(&projekt)));
        }
        let antwort = match self.motor.hole(&pfad) {
            Ok(a) => a,
            Err(e) => return self.motor_fehler(&projekt, &e),
        };
        if antwort.status != 200 {
            return werkzeug_fehler(
                &format!("Kontext nicht lesbar: {}", antwort.rumpf.trim()),
                self.kopf(&projekt, None, "abgelehnt"),
            );
        }
        let wert = antwort.wert();
        if wert["schema"] != "hades-projekt-kontext-v1" {
            return werkzeug_fehler(
                "Engine liefert keinen Projektkontext",
                self.kopf(&projekt, None, "unbekannt"),
            );
        }
        self.werkzeug_ok(
            &projekt,
            wert["quelle"]["revision"].as_str(),
            if wert["stabil"] == true {
                "ok"
            } else {
                "kontextGeaendert"
            },
            wert.clone(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Rechte;
    use crate::testhilfe::{Puppenmotor, dienst_mit, rufe};
    use std::sync::Arc;

    #[test]
    fn kontext_liest_genau_einen_engine_schnappschuss_ohne_schreibrecht() {
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet("/seq-kontext", 200, &json!({"schema":"hades-projekt-kontext-v1","stabil":true,
            "quelle":{"revision":"r7"},"ui":[{"muster":"m2","spur":"bass"}],"live":{"bindung":{"muster":"m1"}},"uiStatus":"abweichung"}).to_string());
        let d = dienst_mit(Arc::clone(&motor), Rechte::vorgabe());
        let (r, fehler) = rufe(
            &d,
            "projekt_kontext",
            json!({"projekt":"Set","seqDeck":"b"}),
        );
        assert!(!fehler, "{r}");
        assert_eq!(r["uiStatus"], "abweichung");
        assert_eq!(r["ui"][0]["spur"], "bass");
        assert_eq!(motor.rufzahl("GET"), 1);
        assert_eq!(motor.rufzahl("PUT"), 0);
    }

    /// Was die Oberfläche über Sperre, Arbeitsbereich und Ladezustand meldet, erreicht den
    /// Agenten unverändert — er muss es nicht aus Bildern erraten.
    #[test]
    fn kontext_zeigt_sperrgrund_arbeitsbereich_und_ladezustand() {
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet(
            "/seq-kontext",
            200,
            &json!({"schema":"hades-projekt-kontext-v1","stabil":true,
            "quelle":{"revision":"r7"},"ui":[{"sitzung":3,"sichtbar":true,"sperrgrund":"ohneAudio",
            "arbeitsbereich":"sequenzer","ladezustand":"bereit"}],"uiStatus":"gleich"})
            .to_string(),
        );
        let d = dienst_mit(Arc::clone(&motor), Rechte::vorgabe());
        let (r, fehler) = rufe(&d, "projekt_kontext", json!({}));
        assert!(!fehler, "{r}");
        assert_eq!(r["ui"][0]["sperrgrund"], "ohneAudio");
        assert_eq!(r["ui"][0]["arbeitsbereich"], "sequenzer");
        assert_eq!(r["ui"][0]["ladezustand"], "bereit");
        let beschreibung = d.tools_list()["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["name"] == "projekt_kontext")
            .unwrap()["description"]
            .clone();
        assert!(beschreibung.as_str().unwrap().contains("sperrgrund"));
    }
}
