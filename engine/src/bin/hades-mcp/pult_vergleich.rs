//! Gezielte Bedienung der bestätigten Vergleichssicht eines UI-Fensters.

use crate::{
    Dienst,
    live::{Antwort, deck_arg},
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

impl Dienst {
    fn vergleich_lesen(&self) -> Result<Value, Value> {
        match self.sende_erwartet(
            "vergleichLesen",
            json!({}),
            &["vergleichSitzungen", "error"],
            Duration::from_secs(1),
        ) {
            Ok(Antwort::Ok(e)) => Ok(e),
            Ok(Antwort::Absage { satz, .. }) => Err(self.live_fehler(&satz, "abgelehnt")),
            Err(e) => Err(self.leitung_fehler(&e)),
        }
    }

    pub(crate) fn pult_vergleich_lesen(&self) -> Value {
        match self.vergleich_lesen() {
            Ok(e) => self.werkzeug_ok("", None, "ok", json!({"sitzungen": e["sitzungen"]})),
            Err(e) => e,
        }
    }

    pub(crate) fn pult_vergleich_setzen(&self, args: &Value) -> Value {
        let felder = match plane(args) {
            Ok(f) => f,
            Err(satz) => return self.live_fehler(&satz, "ungueltig"),
        };
        let zielsitzung = felder["sitzung"].as_u64();
        let annahme = match self.sende_erwartet(
            "vergleichSetzen",
            felder,
            &["vergleichAnnahme", "error"],
            Duration::from_secs(1),
        ) {
            Ok(Antwort::Ok(e)) => e,
            Ok(Antwort::Absage { satz, .. }) => return self.live_fehler(&satz, "abgelehnt"),
            Err(e) => return self.leitung_fehler(&e),
        };
        if annahme["sitzung"].as_u64() != zielsitzung
            || annahme["angenommen"] != true
            || annahme["angewendet"] != false
        {
            return self.live_fehler(
                "Engine bestätigt nicht die angefragte Vergleichsannahme",
                "protokollfehler",
            );
        }
        let Some(nr) = annahme["auftrag"].as_u64().filter(|nr| *nr > 0) else {
            return self.live_fehler(
                "Engine nennt keinen korrelierten Vergleichsauftrag",
                "protokollfehler",
            );
        };
        let sitzung = annahme["sitzung"].as_u64();
        let bis = Instant::now() + Duration::from_millis(3_500);
        while Instant::now() < bis {
            let e = match self.vergleich_lesen() {
                Ok(e) => e,
                Err(e) => return e,
            };
            let s = e["sitzungen"]
                .as_array()
                .and_then(|ss| ss.iter().find(|s| s["sitzung"].as_u64() == sitzung));
            let Some(s) = s else {
                return self.live_fehler(
                    "Ziel-Fenster hat die Verbindung beendet; keine UI-Bestätigung",
                    "sitzungBeendet",
                );
            };
            if s["zuletzt"]["auftrag"].as_u64() == Some(nr) {
                if s["zuletzt"]["angewendet"] == true {
                    return self.werkzeug_ok(
                        "",
                        None,
                        "ok",
                        json!({"angenommen": true, "angewendet": true, "auftrag": nr, "sicht": s}),
                    );
                }
                return crate::werkzeug_fehler(
                    "Vergleich angenommen, aber vom Ziel-Fenster nicht bestätigt",
                    self.mit_kopf(
                        "",
                        None,
                        "nichtAngewendet",
                        json!({"angenommen": true, "angewendet": false, "auftrag": nr, "sicht": s}),
                    ),
                );
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        crate::werkzeug_fehler(
            "Vergleich angenommen; Bestätigung des Ziel-Fensters fehlt",
            self.mit_kopf(
                "",
                None,
                "bestaetigungFehlt",
                json!({"angenommen": true, "angewendet": false, "auftrag": nr, "sitzung": sitzung}),
            ),
        )
    }
}

fn plane(args: &Value) -> Result<Value, String> {
    let objekt = args.as_object().ok_or("Vergleich erwartet ein Objekt")?;
    crate::pult_mixer::nur_felder(
        objekt,
        &["aktion", "deck", "sitzung", "vergleich", "erwartet"],
        "deck_steuern Vergleich",
    )?;
    let (deck, _) = deck_arg(args, "deck")?;
    let sitzung = args["sitzung"]
        .as_u64()
        .filter(|s| *s > 0 && *s <= u32::MAX as u64)
        .ok_or("sitzung muss eine lebende UI-Sitzung aus zustand bereich vergleich nennen")?;
    let erwartet = args["erwartet"]
        .as_u64()
        .filter(|s| *s > 0 && *s <= 9_007_199_254_740_991)
        .ok_or("erwartet muss die gelesene Vergleichsrevision nennen")?;
    let vergleich = match args.get("vergleich") {
        Some(Value::Null) => Value::Null,
        Some(_) => {
            let (v, _) = deck_arg(args, "vergleich")?;
            if v == deck {
                return Err("Vergleich braucht ein anderes Deck".into());
            }
            json!(v)
        }
        None => return Err("vergleich muss ein Deck oder ausdrücklich null nennen".into()),
    };
    Ok(json!({"deck": deck, "sitzung": sitzung, "erwartet": erwartet, "vergleich": vergleich}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testhilfe::{Puppenleitung, alle_rechte, bild_mit, dienst_mit_leitung, rufe};
    use std::sync::Arc;
    #[test]
    fn vergleich_plan_braucht_explizite_sitzung_revision_und_wahl() {
        let a =
            json!({"aktion":"vergleich", "deck":"a", "sitzung":7, "erwartet":1, "vergleich":"b"});
        assert_eq!(
            plane(&a).unwrap(),
            json!({"deck":"a", "sitzung":7, "erwartet":1, "vergleich":"b"})
        );
        for feld in ["sitzung", "erwartet", "vergleich"] {
            let mut kaputt = a.clone();
            kaputt.as_object_mut().unwrap().remove(feld);
            assert!(plane(&kaputt).is_err());
        }
        let mut aus = a.clone();
        aus["vergleich"] = Value::Null;
        assert!(plane(&aus).unwrap()["vergleich"].is_null());
        aus["vergleich"] = json!("a");
        assert!(plane(&aus).is_err());
    }

    #[test]
    fn mcp_vergleich_wartet_auf_genau_seine_ui_bestaetigung_ohne_trackpflicht() {
        let l = Arc::new(Puppenleitung::neu(bild_mit(2)));
        l.antwortet("vergleichSetzen", json!({"type":"vergleichAnnahme", "sitzung":7, "auftrag":42, "angenommen":true, "angewendet":false}));
        l.antwortet_nacheinander("vergleichLesen", vec![
            json!({"type":"vergleichSitzungen", "sitzungen":[{"sitzung":7,"revision":1,"zuletzt":{"auftrag":41,"angewendet":true}}]}),
            json!({"type":"vergleichSitzungen", "sitzungen":[{"sitzung":7,"revision":2,"zuletzt":{"auftrag":42,"angewendet":true}}]}),
        ]);
        let d = dienst_mit_leitung(Arc::clone(&l), alle_rechte());
        let (a, fehler) = rufe(
            &d,
            "deck_steuern",
            json!({"aktion":"vergleich","deck":"a","vergleich":"b","sitzung":7,"erwartet":1}),
        );
        assert!(!fehler, "{a}");
        assert_eq!(a["angewendet"], true);
        assert_eq!(a["auftrag"], 42);
        assert_eq!(
            l.gesendet()
                .iter()
                .map(|(t, _)| t.as_str())
                .collect::<Vec<_>>(),
            ["vergleichSetzen", "vergleichLesen", "vergleichLesen"]
        );
    }

    #[test]
    fn mcp_vergleich_annahme_mit_ui_absage_ist_kein_erfolg() {
        let l = Arc::new(Puppenleitung::neu(bild_mit(2)));
        l.antwortet("vergleichSetzen", json!({"type":"vergleichAnnahme", "sitzung":7, "auftrag":42, "angenommen":true, "angewendet":false}));
        l.antwortet("vergleichLesen", json!({"type":"vergleichSitzungen", "sitzungen":[{"sitzung":7,"revision":2,"zuletzt":{"auftrag":42,"status":"uiAbgelehnt","angewendet":false}}]}));
        let d = dienst_mit_leitung(l, alle_rechte());
        let (a, fehler) = rufe(
            &d,
            "deck_steuern",
            json!({"aktion":"vergleich","deck":"a","vergleich":"b","sitzung":7,"erwartet":1}),
        );
        assert!(fehler);
        assert_eq!(a["angenommen"], true);
        assert_eq!(a["angewendet"], false);
    }

    #[test]
    fn mcp_vergleich_lesen_meldet_nur_die_frische_leitungssicht() {
        let l = Arc::new(Puppenleitung::neu(bild_mit(2)));
        l.antwortet(
            "vergleichLesen",
            json!({"type":"vergleichSitzungen", "sitzungen":[{"sitzung":7,"revision":2}]}),
        );
        let d = dienst_mit_leitung(Arc::clone(&l), alle_rechte());
        let (a, fehler) = rufe(&d, "zustand", json!({"bereich":"vergleich"}));
        assert!(!fehler, "{a}");
        assert_eq!(a["sitzungen"][0]["sitzung"], 7);
        assert_eq!(l.gesendet(), vec![("vergleichLesen".into(), json!({}))]);
    }
}
