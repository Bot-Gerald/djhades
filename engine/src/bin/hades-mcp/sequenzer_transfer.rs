//! Ein Transfervertrag für Quelle, Auswahl, Bereich und tatsächliche Deckquelle.
use crate::http::url_kodieren;
use crate::{Dienst, Recht};
use serde_json::{Value, json};

pub fn recht(args: &Value) -> Recht {
    match args["aktion"].as_str() {
        Some("quelle" | "status" | "loopLesen") => Recht::Lesen,
        _ => Recht::Spielen,
    }
}
pub fn schema() -> Value {
    json!({"type":"object","additionalProperties":false,"required":["aktion"],"properties":{
        "aktion":{"enum":["quelle","starten","status","abbrechen","loopLesen","loopSetzen"]},
        "projekt":{"type":"string","description":"Nur bei quelle: gespeicherte Quelle; ohne Namen der tatsächliche Live-Stand."},
        "seqDeck":{"type":"string","enum":crate::live::DECKS},
        "operationId":{"type":"string"},"deck":{"type":"string","enum":crate::live::DECKS},
        "quelle":{"type":"object","additionalProperties":false,"required":["revision"],"properties":{
            "projekt":{"type":["string","null"]},"projektId":{"type":["string","null"]},"revision":{"type":"string"},
            "seqDeck":{"anyOf":[{"type":"string","enum":crate::live::DECKS},{"type":"null"}]},"musterId":{"type":["string","null"]}}},
        "auswahl":{"type":"object","additionalProperties":false,"properties":{
            "trackIds":{"type":"array","items":{"type":"string"}},"noteIds":{"type":"array","items":{"type":"string"}}}},
        "bereich":{"type":"object","additionalProperties":false,"required":["vonTick","bisTick"],"properties":{
            "vonTick":{"type":"integer","minimum":0},"bisTick":{"type":"integer","minimum":1}}},
        "modus":{"enum":["live-verbinden","momentaufnahme","fest-rendern","projekt-binden"],
            "description":"Live folgt dem Quelltransport und greift ganze Stimmen vor gemeinsamem Send-FX ab. Momentaufnahme ist ein unabhängiger exakter Audioloop. Fest rendern ist eine feste WAV mit unabhängigem Decktransport. Projekt binden hält die gespeicherte Quelle samt Revision als kontrolliert erneuerbare Audiofassung; kein automatischer Ersatz."},
        "abgriff":{"enum":["nach-spurkanal-vor-master","nach-spurkanal-vor-sendfx"]},
        "ziel":{"type":"object","additionalProperties":false,"required":["deck"],"properties":{
            "deck":{"type":"string","enum":crate::live::DECKS},"erwarteteGeneration":{"type":"integer","minimum":0}}},
        "konfliktregel":{"enum":["nur-wenn-leer","ersetzen-wenn-gestoppt"],"description":"Vorgabe nur-wenn-leer. ersetzen-wenn-gestoppt ausschließlich über ueberschreiben/sequenzerQuelleErsetzen mit auftrag: dieser Transferauftrag."},
        "quelleVersion":{"type":"integer","minimum":0},"vonFrame":{"type":"integer","minimum":0},"bisFrame":{"type":"integer","minimum":1}
    }})
}
impl Dienst {
    pub(crate) fn sequenzer_transfer(&self, args: &Value) -> Value {
        self.sequenzer_transfer_mit(args, false)
    }

    pub(crate) fn sequenzer_quelle_ersetzen(&self, args: &Value) -> Value {
        if args.as_object().is_none_or(|o| {
            o.keys()
                .any(|k| !["aktion", "auftrag"].contains(&k.as_str()))
        }) || args["auftrag"]["aktion"] != "starten"
            || args["auftrag"]["konfliktregel"] != "ersetzen-wenn-gestoppt"
        {
            return self.live_fehler("sequenzerQuelleErsetzen braucht auftrag: den Transferauftrag mit aktion starten und konfliktregel ersetzen-wenn-gestoppt", "ungueltig");
        }
        self.sequenzer_transfer_mit(&args["auftrag"], true)
    }

    fn sequenzer_transfer_mit(&self, args: &Value, replacement: bool) -> Value {
        let Some(object) = args.as_object() else {
            return self.live_fehler("Transfer erwartet ein Objekt", "ungueltig");
        };
        let action = args["aktion"].as_str().unwrap_or("");
        let allowed: &[&str] = match action {
            "quelle" => &["aktion", "projekt", "seqDeck"],
            "status" => &["aktion", "operationId", "deck"],
            "abbrechen" => &["aktion", "operationId"],
            "starten" => &[
                "aktion",
                "quelle",
                "auswahl",
                "bereich",
                "modus",
                "abgriff",
                "ziel",
                "konfliktregel",
            ],
            "loopLesen" => &["aktion", "deck"],
            "loopSetzen" => &["aktion", "deck", "quelleVersion", "vonFrame", "bisFrame"],
            _ => return self.live_fehler("Unbekannte Transferaktion", "ungueltig"),
        };
        if object.keys().any(|k| !allowed.contains(&k.as_str())) {
            return self.live_fehler("Unbekanntes Feld der Transferaktion", "ungueltig");
        }
        if action == "starten" && args["konfliktregel"] == "ersetzen-wenn-gestoppt" && !replacement
        {
            return self.live_fehler("Eine geladene Deckquelle zu ersetzen braucht ueberschreiben (aktion sequenzerQuelleErsetzen, auftrag: derselbe Transferauftrag). Geschrieben wurde nichts.", "ueberschreiben_noetig");
        }
        if action == "starten"
            && args["modus"] == "fest-rendern"
            && !self.rechte.hat(Recht::Exportieren)
        {
            return self.live_fehler(
                "Fest rendern braucht zusätzlich das Recht exportieren",
                "recht_fehlt",
            );
        }
        if matches!(action, "loopLesen" | "loopSetzen") {
            return self.transfer_loop(args, action == "loopSetzen");
        }
        let mut path = "/seq-transfer".to_string();
        let answer = if action == "starten" {
            let mut request = args.clone();
            request
                .as_object_mut()
                .expect("Objekt geprüft")
                .remove("aktion");
            self.motor.setze(&path, &request.to_string())
        } else {
            let mut fields = Vec::new();
            for key in ["projekt", "seqDeck", "operationId", "deck"] {
                if let Some(value) = args.get(key) {
                    let Some(value) = value.as_str().filter(|s| !s.is_empty() && s.len() <= 256)
                    else {
                        return self.live_fehler(
                            "Abfragefeld muss eine nichtleere Zeichenkette sein",
                            "ungueltig",
                        );
                    };
                    fields.push(format!("{key}={}", url_kodieren(value)));
                }
            }
            if action == "status" && fields.len() != 1
                || action == "abbrechen" && args["operationId"].as_str().is_none()
            {
                return self.live_fehler(
                    "Status braucht genau operationId oder deck; Abbrechen braucht operationId",
                    "ungueltig",
                );
            }
            if action == "abbrechen" {
                path.push_str("/abbrechen");
            }
            path.push('?');
            path.push_str(&fields.join("&"));
            if action == "abbrechen" {
                match self.motor.sende_post(&path) {
                    Ok(a) => Ok(crate::http::Antwort {
                        status: a.status,
                        rumpf: String::from_utf8_lossy(&a.bytes).into_owned(),
                        ..Default::default()
                    }),
                    Err(e) => Err(e),
                }
            } else {
                self.motor.hole(&path)
            }
        };
        let answer = match answer {
            Ok(a) => a,
            Err(e) => return self.motor_fehler("", &e),
        };
        let value = answer.wert();
        if !(200..300).contains(&answer.status) {
            return crate::werkzeug_fehler(
                &format!("Transfer abgelehnt: {}", answer.rumpf.trim()),
                self.mit_kopf("", None, "abgelehnt", value),
            );
        }
        if value["status"] == "gescheitert" {
            return crate::werkzeug_fehler(
                "Transfer nicht abschließend bestätigt; Ergebnis nennt den fehlgeschlagenen Schritt und eine bereits übergebene Quelle. Eine Übergabedatei, die kein Deck übernommen hat, ist entfernt (dateiEntfernt).",
                self.mit_kopf("", None, "gescheitert", value),
            );
        }
        let status = value["status"].as_str().unwrap_or("ok").to_string();
        self.werkzeug_ok("", None, &status, value)
    }
    fn transfer_loop(&self, args: &Value, set: bool) -> Value {
        let Some(deck) = args["deck"]
            .as_str()
            .filter(|d| crate::live::DECKS.contains(d))
        else {
            return self.live_fehler("Deck ist a bis p", "ungueltig");
        };
        if set {
            if ["quelleVersion", "vonFrame", "bisFrame"]
                .iter()
                .any(|k| args[*k].as_u64().is_none())
            {
                return self.live_fehler("Loop braucht quelleVersion, vonFrame und bisFrame als ganze nichtnegative Zahlen","ungueltig");
            }
            match self.sende_erwartet("setLoopFrames",json!({"deck":deck,"quelleVersion":args["quelleVersion"],"vonFrame":args["vonFrame"],"bisFrame":args["bisFrame"]}),&["ok","error"],std::time::Duration::from_secs(5)) {
                Ok(crate::live::Antwort::Ok(_))=>{},
                Ok(crate::live::Antwort::Absage{satz,..})=>return self.live_fehler(&satz,"abgelehnt"),
                Err(e)=>return self.leitung_fehler(&e),
            }
        }
        let bild = match self.leitung_bild() {
            Ok(b) => b,
            Err(e) => return e,
        };
        let index = crate::live::DECKS
            .iter()
            .position(|d| *d == deck)
            .expect("Deck geprüft");
        let d = &bild.status["decks"][index];
        if d["loopVonFrame"].as_u64().is_none() || d["loopBisFrame"].as_u64().is_none() {
            return self.live_fehler("Engine meldet keine exakten Loopframes", "unbekannt");
        }
        self.werkzeug_ok("",None,if set {"angenommen"} else {"ok"},json!({"deck":deck,"loopAn":d["loopAn"],
            "loopVonFrame":d["loopVonFrame"],"loopBisFrame":d["loopBisFrame"],"abtastrate":d["trackRate"],
            "nahtSanft":d["loopNahtSanft"],"transferQuelle":d["transferQuelle"],
            "hinweis":if set {"Ringannahme; loopLesen liest die tatsächlich angewendeten Callbackframes zurück"} else {"Tatsächlicher Callbackzustand; Endframe exklusiv"}}))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::testhilfe::{Puppenmotor, dienst_mit, rufe};
    use std::sync::Arc;

    #[test]
    fn deckquelle_ersetzen_geht_nur_ueber_das_nachfragewerkzeug() {
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet(
            "/seq-transfer",
            202,
            r#"{"operationId":"ersatz","status":"angenommen"}"#,
        );
        let request = json!({"aktion":"starten","modus":"momentaufnahme","konfliktregel":"ersetzen-wenn-gestoppt","ziel":{"deck":"b","erwarteteGeneration":7}});
        for rights in [
            crate::Rechte::vorgabe().mit(Recht::Spielen),
            crate::testhilfe::alle_rechte(),
        ] {
            let service = dienst_mit(motor.clone(), rights);
            let (result, error) = rufe(&service, "sequenzer_uebergeben", request.clone());
            assert!(error, "{result}");
            assert_eq!(result["status"], "ueberschreiben_noetig");
            assert_eq!(motor.rufzahl("PUT"), 0);
        }
        let protected = json!({"aktion":"sequenzerQuelleErsetzen","auftrag":request});
        let service = dienst_mit(motor.clone(), crate::Rechte::vorgabe().mit(Recht::Spielen));
        assert!(rufe(&service, "ueberschreiben", protected.clone()).1);
        assert_eq!(motor.rufzahl("PUT"), 0, "bearbeiten fehlt");
        let service = dienst_mit(motor.clone(), crate::testhilfe::alle_rechte());
        let (result, error) = rufe(&service, "ueberschreiben", protected);
        assert!(!error, "{result}");
        assert_eq!(result["operationId"], "ersatz");
        let calls = motor.rufe.lock().unwrap();
        let puts: Vec<_> = calls.iter().filter(|(m, _, _)| m == "PUT").collect();
        assert_eq!(puts.len(), 1);
        let sent: Value = serde_json::from_str(&puts[0].2).unwrap();
        assert_eq!(sent["konfliktregel"], "ersetzen-wenn-gestoppt");
        assert_eq!(sent["ziel"]["erwarteteGeneration"], 7);
        assert!(sent.get("aktion").is_none());
        let mut bad = request.clone();
        bad["fremd"] = json!(true);
        drop(calls);
        assert!(
            rufe(
                &service,
                "ueberschreiben",
                json!({"aktion":"sequenzerQuelleErsetzen","auftrag":bad})
            )
            .1
        );
        assert_eq!(motor.rufzahl("PUT"), 1);
    }
    #[test]
    fn operation_id_und_tatsaechliche_deckquelle_kommen_von_der_engine() {
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet(
            "/seq-transfer",
            202,
            &json!({"operationId":"op1","status":"angenommen"}).to_string(),
        );
        let d = dienst_mit(
            Arc::clone(&motor),
            crate::Rechte::vorgabe().mit(Recht::Spielen),
        );
        let (r, error) = rufe(
            &d,
            "sequenzer_uebergeben",
            json!({"aktion":"starten","modus":"momentaufnahme"}),
        );
        assert!(!error, "{r}");
        assert_eq!(r["operationId"], "op1");
        assert_eq!(r["status"], "angenommen");
        assert_eq!(motor.rufzahl("PUT"), 1);
        motor.antwortet("/seq-transfer",200,&json!({"operationId":"op1","status":"angewendet","ergebnis":{"deck":"b","frames":14400000,"quelle":{"revision":"r1"}}}).to_string());
        let (r, error) = rufe(
            &d,
            "sequenzer_uebergeben",
            json!({"aktion":"status","operationId":"op1"}),
        );
        assert!(!error);
        assert_eq!(r["ergebnis"]["quelle"]["revision"], "r1");
    }
    #[test]
    fn lesende_aktionen_brauchen_kein_spielrecht() {
        assert_eq!(recht(&json!({"aktion":"quelle"})), Recht::Lesen);
        assert_eq!(recht(&json!({"aktion":"status"})), Recht::Lesen);
        assert_eq!(recht(&json!({"aktion":"starten"})), Recht::Spielen);
    }
}
