//! Der Deckplan für Agenten: mehrere Quellen fest auf Decks, jede Übertragung
//! einzeln freigegeben, ein gemeinsamer Start an der Geräte-Uhr.
use crate::{Dienst, Recht};
use serde_json::{Value, json};

pub fn recht(args: &Value) -> Recht {
    match args["aktion"].as_str() {
        Some("planen" | "lesen" | "startLesen") => Recht::Lesen,
        _ => Recht::Spielen,
    }
}

pub fn schema() -> Value {
    json!({"type":"object","additionalProperties":false,"required":["aktion"],"properties":{
        "aktion":{"enum":["planen","lesen","ausfuehren","abbrechen","verwerfen","starten","startLesen"]},
        "zeilen":{"type":"array","minItems":1,"maxItems":16,"description":"planen: je Zeile key, deck und GENAU EINE Quelle. source = Datei (id, revision, path, origin, bpm, rate, fromFrame, toFrame exklusiv, beats). projekt = gespeichertes Projekt (projekt, revision aus sequenzer_uebergeben aktion quelle, vonTick, bisTick auf ganzen Schlägen, origin; optional seqDeck, musterId, trackIds, projektId, modus momentaufnahme|projekt-binden|fest-rendern).",
            "items":{"type":"object","required":["key","deck"],"additionalProperties":false,"properties":{
                "key":{"type":"string"},"deck":{"type":"string","enum":crate::live::DECKS},
                "source":{"type":"object"},"projekt":{"type":"object"}}}},
        "planId":{"type":"integer","minimum":1},
        "freigaben":{"type":"array","items":{"type":"string"},"description":"ausfuehren: Zeilenkennungen, die übertragen werden; nur auf leere Decks. Belegte nur über ueberschreiben deckplanErsetzen."},
        "keys":{"type":"array","items":{"type":"string"},"minItems":2,"description":"starten: Zeilen, die gemeinsam ab ihrem Loopanfang starten"}
    }})
}

/// Ergänzt `ueberschreiben` um `deckplanErsetzen` (wie `effektfolge`).
pub(crate) fn ergaenze_schutz(name: &str, eintrag: &mut Value) {
    if name != "ueberschreiben" {
        return;
    }
    if let Some(aktionen) = eintrag
        .pointer_mut("/inputSchema/properties/aktion/enum")
        .and_then(Value::as_array_mut)
    {
        aktionen.push(json!("deckplanErsetzen"));
    }
    if let Some(p) = eintrag
        .pointer_mut("/inputSchema/properties")
        .and_then(Value::as_object_mut)
    {
        p.insert("planId".into(), json!({"type":"integer","minimum":1}));
        p.insert(
            "freigaben".into(),
            json!({"type":"array","items":{"type":"string"},"description":"deckplanErsetzen: Zeilen des geplanten Deckplans, deren belegtes, gestopptes Deck ersetzt wird"}),
        );
    }
}

fn plan_id(args: &Value) -> Option<u64> {
    args["planId"]
        .as_u64()
        .filter(|id| *id > 0 && *id <= u64::from(u32::MAX))
}

fn texte(args: &Value, feld: &str) -> Option<Vec<String>> {
    args[feld].as_array().and_then(|a| {
        a.iter()
            .map(|v| {
                v.as_str()
                    .filter(|s| !s.is_empty() && s.len() <= 80)
                    .map(String::from)
            })
            .collect()
    })
}

impl Dienst {
    pub(crate) fn deckplan(&self, args: &Value) -> Value {
        let Some(objekt) = args.as_object() else {
            return self.live_fehler("Deckplan erwartet ein Objekt", "ungueltig");
        };
        let aktion = args["aktion"].as_str().unwrap_or("");
        let erlaubt: &[&str] = match aktion {
            "planen" => &["aktion", "zeilen"],
            "lesen" | "abbrechen" | "verwerfen" => &["aktion", "planId"],
            "ausfuehren" => &["aktion", "planId", "freigaben"],
            "starten" => &["aktion", "planId", "keys"],
            "startLesen" => &["aktion"],
            _ => return self.live_fehler("Unbekannte Deckplanaktion", "ungueltig"),
        };
        if objekt.keys().any(|k| !erlaubt.contains(&k.as_str())) {
            return self.live_fehler("Unbekanntes Feld der Deckplanaktion", "ungueltig");
        }
        if aktion == "planen" {
            let Some(zeilen) = args["zeilen"].as_array() else {
                return self.live_fehler("planen braucht zeilen", "ungueltig");
            };
            if zeilen
                .iter()
                .any(|z| z["projekt"]["modus"] == "fest-rendern")
                && !self.rechte.hat(Recht::Exportieren)
            {
                return self.live_fehler(
                    "Eine Projektzeile mit fest-rendern braucht zusätzlich das Recht exportieren",
                    "recht_fehlt",
                );
            }
            return self.deckplan_ruf("/deckplan", Some(json!({"rows": zeilen})), "geplant");
        }
        if aktion == "startLesen" {
            return self.deckplan_ruf("/deckplan/start", None, "ok");
        }
        let Some(id) = plan_id(args) else {
            return self.live_fehler("planId fehlt oder ist ungültig", "ungueltig");
        };
        match aktion {
            "lesen" => self.deckplan_ruf(&format!("/deckplan?planId={id}"), None, "ok"),
            "abbrechen" => {
                self.deckplan_ruf("/deckplan/abbrechen", Some(json!({"planId": id})), "ok")
            }
            "verwerfen" => {
                self.deckplan_ruf("/deckplan/verwerfen", Some(json!({"planId": id})), "ok")
            }
            "ausfuehren" => {
                let Some(freigaben) = texte(args, "freigaben") else {
                    return self.live_fehler(
                        "ausfuehren braucht freigaben: die Zeilenkennungen, die übertragen werden",
                        "ungueltig",
                    );
                };
                // Ein Plan kann von einer anderen Sitzung stammen. Das Recht
                // für fest-rendern gilt auch beim Ausführen, nicht nur beim Planen.
                let plan = match self.deckplan_lesen(id) {
                    Ok(plan) => plan,
                    Err(fehler) => return fehler,
                };
                if self.deckplan_exportrecht_fehlt(&plan, &freigaben) {
                    return self.live_fehler(
                        "Eine Projektzeile mit fest-rendern braucht zusätzlich das Recht exportieren",
                        "recht_fehlt",
                    );
                }
                let approvals: Vec<Value> = freigaben
                    .iter()
                    .map(|key| json!({"key": key, "replace": false}))
                    .collect();
                self.deckplan_ruf(
                    "/deckplan/ausfuehren",
                    Some(json!({"planId": id, "approvals": approvals})),
                    "laeuft",
                )
            }
            "starten" => {
                let Some(keys) = texte(args, "keys").filter(|k| k.len() >= 2) else {
                    return self.live_fehler(
                        "starten braucht mindestens zwei Zeilenkennungen in keys",
                        "ungueltig",
                    );
                };
                self.deckplan_ruf(
                    "/deckplan/start",
                    Some(json!({"planId": id, "keys": keys})),
                    "eingereiht",
                )
            }
            _ => self.live_fehler("Unbekannte Deckplanaktion", "ungueltig"),
        }
    }

    /// `ueberschreiben` mit `deckplanErsetzen`: Freigabe MIT Ersatz.
    pub(crate) fn deckplan_ersetzen(&self, args: &Value) -> Value {
        let (Some(id), Some(freigaben)) = (plan_id(args), texte(args, "freigaben")) else {
            return self.live_fehler(
                "deckplanErsetzen braucht planId und freigaben (Zeilenkennungen)",
                "ungueltig",
            );
        };
        let vorher = match self.deckplan_lesen(id) {
            Ok(plan) => plan,
            Err(fehler) => return fehler,
        };
        if self.deckplan_exportrecht_fehlt(&vorher, &freigaben) {
            return self.live_fehler(
                "Eine Projektzeile mit fest-rendern braucht zusätzlich das Recht exportieren",
                "recht_fehlt",
            );
        }
        let ersetzt: Vec<Value> = vorher["rows"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| r["key"].as_str().is_some_and(|k| freigaben.iter().any(|f| f == k)))
            .map(|r| json!({"key":r["key"],"deck":r["deck"],"vorher":r["target"]["path"],"spielte":r["target"]["running"]}))
            .collect();
        let approvals: Vec<Value> = freigaben
            .iter()
            .map(|key| json!({"key": key, "replace": true}))
            .collect();
        let mut antwort = self.deckplan_ruf(
            "/deckplan/ausfuehren",
            Some(json!({"planId": id, "approvals": approvals})),
            "laeuft",
        );
        if let Some(s) = antwort["structuredContent"].as_object_mut() {
            s.insert("ersetzt".into(), json!(ersetzt));
        }
        antwort
    }

    fn deckplan_exportrecht_fehlt(&self, plan: &Value, freigaben: &[String]) -> bool {
        !self.rechte.hat(Recht::Exportieren)
            && plan["rows"].as_array().is_some_and(|rows| {
                rows.iter().any(|row| {
                    row["projekt"]["modus"] == "fest-rendern"
                        && row["key"]
                            .as_str()
                            .is_some_and(|k| freigaben.iter().any(|f| f == k))
                })
            })
    }

    fn deckplan_lesen(&self, id: u64) -> Result<Value, Value> {
        match self.motor.hole(&format!("/deckplan?planId={id}")) {
            Ok(a) if (200..300).contains(&a.status) => Ok(a.wert()),
            Ok(a) => Err(crate::werkzeug_fehler(
                &format!("Deckplan nicht lesbar: {}", a.rumpf.trim()),
                self.mit_kopf("", None, "abgelehnt", a.wert()),
            )),
            Err(e) => Err(self.motor_fehler("", &e)),
        }
    }

    fn deckplan_ruf(&self, pfad: &str, rumpf: Option<Value>, status: &str) -> Value {
        let antwort = match &rumpf {
            Some(r) => self.motor.setze(pfad, &r.to_string()),
            None => self.motor.hole(pfad),
        };
        let antwort = match antwort {
            Ok(a) => a,
            Err(e) => return self.motor_fehler("", &e),
        };
        let wert = antwort.wert();
        if !(200..300).contains(&antwort.status) {
            let satz = wert["message"].as_str().unwrap_or(antwort.rumpf.trim());
            return crate::werkzeug_fehler(
                &format!("Deckplan abgelehnt: {satz}"),
                self.mit_kopf("", None, "abgelehnt", json!({"antwort": wert})),
            );
        }
        let phase = wert["phase"].as_str().unwrap_or(status).to_string();
        self.werkzeug_ok("", None, &phase, wert)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testhilfe::{Puppenmotor, dienst_mit, rufe};
    use std::sync::Arc;

    #[test]
    fn deckplan_rechte_lesen_planen_spielen_fuer_alles_andere() {
        assert_eq!(recht(&json!({"aktion":"planen"})), Recht::Lesen);
        assert_eq!(recht(&json!({"aktion":"lesen"})), Recht::Lesen);
        assert_eq!(recht(&json!({"aktion":"startLesen"})), Recht::Lesen);
        for a in ["ausfuehren", "abbrechen", "verwerfen", "starten"] {
            assert_eq!(recht(&json!({"aktion":a})), Recht::Spielen, "{a}");
        }
    }

    #[test]
    fn deckplan_planen_ausfuehren_starten_und_ersetzen_nur_ueber_ueberschreiben() {
        let plan = json!({"planId":3,"phase":"geplant","rows":[{"key":"b","deck":"b","target":{"path":"alt.wav","running":false}}]});
        // Die Puppe sucht Pfadteile ungeordnet: je Motor nur Teile, die sich nicht überlappen.
        let planer = Arc::new(Puppenmotor::default());
        planer.antwortet("/deckplan", 200, &plan.to_string());
        let d = dienst_mit(
            Arc::clone(&planer),
            crate::Rechte::vorgabe().mit(Recht::Spielen),
        );
        let (r, fehler) = rufe(
            &d,
            "deckplan",
            json!({"aktion":"planen","zeilen":[{"key":"b","deck":"b","projekt":{"projekt":"Set","revision":"r","vonTick":0,"bisTick":3840,"origin":"Takt 1"}}]}),
        );
        assert!(!fehler, "{r}");
        assert_eq!(r["planId"], 3);
        assert_eq!(planer.rufzahl("PUT"), 1);

        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet("planId=3", 200, &plan.to_string());
        motor.antwortet(
            "/deckplan/ausfuehren",
            202,
            &json!({"planId":3,"phase":"laeuft"}).to_string(),
        );
        motor.antwortet(
            "/deckplan/start",
            202,
            &json!({"request":1,"phase":"eingereiht"}).to_string(),
        );
        let d = dienst_mit(
            Arc::clone(&motor),
            crate::Rechte::vorgabe().mit(Recht::Spielen),
        );
        let (r, fehler) = rufe(
            &d,
            "deckplan",
            json!({"aktion":"ausfuehren","planId":3,"freigaben":["b"]}),
        );
        assert!(!fehler, "{r}");
        assert_eq!(r["status"], "laeuft");
        // Ein Ersatzwunsch ist kein Feld von ausfuehren.
        let (_, fehler) = rufe(
            &d,
            "deckplan",
            json!({"aktion":"ausfuehren","planId":3,"freigaben":["b"],"ersetzen":true}),
        );
        assert!(fehler);
        let (_, fehler) = rufe(
            &d,
            "deckplan",
            json!({"aktion":"starten","planId":3,"keys":["b"]}),
        );
        assert!(fehler, "ein Gruppenstart braucht zwei Zeilen");
        let (r, fehler) = rufe(
            &d,
            "deckplan",
            json!({"aktion":"starten","planId":3,"keys":["b","c"]}),
        );
        assert!(!fehler, "{r}");
        let mut a =
            d.deckplan_ersetzen(&json!({"aktion":"deckplanErsetzen","planId":3,"freigaben":["b"]}));
        assert_eq!(a["isError"], false, "{a}");
        assert_eq!(a["structuredContent"]["ersetzt"][0]["vorher"], "alt.wav");
        let ersatz = motor
            .rufe
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|(m, p, _)| m == "PUT" && p.contains("/deckplan/ausfuehren"))
            .map(|(_, _, r)| r.clone())
            .unwrap();
        assert!(ersatz.contains("\"replace\":true"), "{ersatz}");
        a = d.deckplan(&json!({"aktion":"verwerfen"}));
        assert_eq!(a["isError"], true);
    }

    #[test]
    fn deckplan_fest_rendern_braucht_exportieren() {
        let motor = Arc::new(Puppenmotor::default());
        let d = dienst_mit(
            Arc::clone(&motor),
            crate::Rechte::vorgabe().mit(Recht::Spielen),
        );
        let (_, fehler) = rufe(
            &d,
            "deckplan",
            json!({"aktion":"planen","zeilen":[{"key":"b","deck":"b","projekt":{"modus":"fest-rendern"}}]}),
        );
        assert!(fehler);
        assert_eq!(motor.rufzahl("PUT"), 0);
    }

    #[test]
    fn fremder_deckplan_braucht_exportrecht_beim_ausfuehren_und_ersetzen() {
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet(
            "planId=8",
            200,
            &json!({"rows":[
                {"key":"fest","projekt":{"modus":"fest-rendern"}},
                {"key":"loop","projekt":{"modus":"momentaufnahme"}}
            ]})
            .to_string(),
        );
        motor.antwortet("/deckplan/ausfuehren", 202, "{\"phase\":\"laeuft\"}");
        let rechte = crate::Rechte::vorgabe().mit(Recht::Spielen);
        let d = dienst_mit(Arc::clone(&motor), rechte);
        for (werkzeug, aktion) in [
            ("deckplan", "ausfuehren"),
            ("ueberschreiben", "deckplanErsetzen"),
        ] {
            let (r, fehler) = rufe(
                &d,
                werkzeug,
                json!({"aktion":aktion,"planId":8,"freigaben":["fest"]}),
            );
            assert!(fehler, "{r}");
            assert_eq!(
                motor.rufzahl("PUT"),
                0,
                "fehlendes Exportrecht verhindert das Schreiben"
            );
        }
        let (_, fehler) = rufe(
            &d,
            "deckplan",
            json!({"aktion":"ausfuehren","planId":8,"freigaben":["loop"]}),
        );
        assert!(
            !fehler,
            "nicht freigegebene Exportzeilen brauchen kein Exportrecht"
        );
        let mit_export = dienst_mit(Arc::clone(&motor), rechte.mit(Recht::Exportieren));
        let (_, fehler) = rufe(
            &mit_export,
            "deckplan",
            json!({"aktion":"ausfuehren","planId":8,"freigaben":["fest"]}),
        );
        assert!(!fehler, "mit Exportrecht wird die feste Fassung ausgeführt");
        assert_eq!(motor.rufzahl("PUT"), 2);
    }
}
