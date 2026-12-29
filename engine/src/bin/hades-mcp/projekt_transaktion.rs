//! Kompakter Operationsauftrag: Die Engine besitzt Plan, CAS und Undo.
//! Ein Drahtfehler nach PUT wird nie durch automatisches Wiederholen verdeckt.

use crate::{Dienst, Jobstand, schloss, text_von, url_kodieren, werkzeug_fehler};
use serde_json::{Value, json};
use std::sync::Arc;

pub fn schema() -> Value {
    let id = json!({"type":"string", "minLength":1, "maxLength":200});
    let tick = json!({"type":"integer", "minimum":0, "maximum":9_007_199_254_740_991i64});
    let instrument = json!({"type":"object", "additionalProperties":false,
        "properties":{
            "name":{"type":"string"}, "sampleSourceId":{"type":["string","null"]},
            "rootNote":{"type":"integer","minimum":0,"maximum":127},
            "voiceMode":{"enum":["poly","monoRetrigger","legato"]},
            "noteMode":{"enum":["gate","oneShot"]}, "voiceLimit":{"type":"integer","minimum":1},
            "glideMs":{"type":"number","minimum":0}, "chokeGroup":{"type":"integer","minimum":0,"maximum":255},
            "parameters":{"type":"object"}
        }, "required":["name","sampleSourceId","rootNote","voiceMode","noteMode","voiceLimit","glideMs","chokeGroup","parameters"]});
    let operation = |action: &str, mut fields: Value, required: &[&str]| {
        fields["aktion"] = json!({"const":action});
        let mut required: Vec<Value> = required.iter().map(|s| json!(s)).collect();
        required.push(json!("aktion"));
        json!({"type":"object","additionalProperties":false,"properties":fields,"required":required})
    };
    json!({"type":"object", "additionalProperties":false,
        "properties":{
            "projekt":{"type":"string"}, "erwartet":{"type":"string","description":"Dateirevision des gelesenen Projekts"},
            "titel":{"type":"string","minLength":1,"maxLength":200,"description":"Ein Undo-Titel fuer den gesamten Auftrag"},
            "trocken":{"type":"boolean","default":false,"description":"Plant denselben Auftrag samt Diff und Undo-Budget ohne zu schreiben"},
            "operationen":{"type":"array","minItems":1,"maxItems":64,"items":{"oneOf":[
                operation("spurAnlegen",json!({"besitzer":id,"id":id,"name":id,"instrument":instrument}), &["besitzer","id","name","instrument"]),
                operation("spurKopieren",json!({"spur":id,"id":id,"name":id}), &["spur","id","name"]),
                operation("notenVerschieben",json!({"muster":id,"spur":id,"vonTick":tick,"bisTick":tick,"versatzTicks":{"type":"integer"},"halbtoene":{"type":"integer","minimum":-127,"maximum":127}}), &["muster","vonTick","bisTick","versatzTicks"]),
                operation("bereichDuplizieren",json!({"muster":id,"spur":id,"vonTick":tick,"bisTick":tick,"zielTick":tick}), &["muster","vonTick","bisTick","zielTick"]),
                operation("klangAendern",json!({"spur":id,"instrument":instrument}), &["spur","instrument"]),
                operation("varianteErstellen",json!({"muster":id,"name":id}), &["muster","name"]),
                operation("klangAbzweigen",json!({"muster":id}), &["muster"]),
                operation("musterKlang",json!({"muster":id,"an":{"type":"boolean"},"aus":{"type":"boolean"},"von":id,"geraet":id}), &["muster"]),
                operation("musterKopieren",json!({"quelle":id,"ziel":id,"modus":{"enum":["nurNoten","vollstaendig"]}}), &["quelle","ziel","modus"]),
                operation("bewerten",json!({"muster":id,"bewertung":{"type":"integer","minimum":0,"maximum":5},"art":{"enum":["variant","probe","final"]}}), &["bewertung"])
            ]},"description":"In Reihenfolge auf privater Kopie. Bereich: Noteneinsaetze [vonTick,bisTick), 960 Ticks/Viertel. spurKopieren: Instrument, Kanal und Noten aller eigenen Muster; verweigert Clips/zusaetzliche Routen/Effekte/Automation. varianteErstellen: eigenes Muster mit Automation, gemeinsame Instrumente. klangAbzweigen: eigene Spuren/Effekte/Automation fuer ein Muster. musterKlang (Klang je Muster): genau eines von an (Kopie des Grundklangs der Geraete), aus (Grundklang gilt wieder) oder von (wirksamer Klang eines anderen Musters), optional nur ein geraet; Geraetespuren bleiben geteilt, kein Stimmenbedarf. musterKopieren ersetzt ziel; vollstaendig uebernimmt Groove, eigene Automation und gemeinsame Klangbindung; nurNoten behaelt Zielklang/Groove/Automation. bewerten: Ordnungsmarkierung 0..5 fuer muster oder Projekt (art); kein Nutzerhoerurteil. Kein Livewechsel."}
        }, "required":["projekt","erwartet","titel","operationen"]})
}

fn update(jobs: &crate::Jobtafel, id: &str, stage: &str, result: Option<Value>) {
    if let Some(job) = schloss(jobs).get_mut(id) {
        let intermediate = job.zwischen.get_or_insert_with(|| json!({}));
        intermediate["stufe"] = json!(stage);
        if let Some(result) = result {
            job.ergebnis = Some(result);
        }
    }
}

/// Woran ein Auftrag nach dem Schreiben erkannt wird.
pub(crate) struct Pruefung {
    pub sitzung: u32,
    pub titel: String,
    pub erwartet: String,
}

/// Was die Bearbeitungssicht dieser Sitzung über den Auftrag sagt: neue Revision und oberste
/// Marke gleich dem Titel heißt gespeichert; die alte Revision heißt nicht gespeichert. Ist das
/// Projekt im Studio offen, liegt der Schritt dort und heißt „Agent: <Titel>“.
fn ausgang(motor: &dyn crate::http::Motor, project: &str, p: &Pruefung) -> Option<(bool, Value)> {
    let r = motor
        .hole(&format!(
            "/projekt?name={}&format=bearbeitung&sitzung={}",
            url_kodieren(project),
            p.sitzung
        ))
        .ok()
        .filter(|r| r.status == 200)?;
    let v = r.wert();
    let revision = v["revision"].as_str()?;
    if revision == p.erwartet {
        return Some((false, v));
    }
    let marke = v["marke"].as_str()?;
    let marke = marke
        .strip_prefix(crate::studio_werkzeug::AGENT)
        .unwrap_or(marke);
    (marke == p.titel).then_some((true, v))
}

fn execute(
    motor: &dyn crate::http::Motor,
    path: &str,
    body: &str,
    project: &str,
    jobs: &crate::Jobtafel,
    id: &str,
    pruefung: &Pruefung,
) {
    update(jobs, id, "rechnend", None);
    let reply = motor.setze(path, body);
    let (status, reason, result) = match reply {
        // Der Ausgang wird nicht geraten und nicht blind wiederholt, sondern an der
        // Bearbeitungssicht dieser Sitzung geklärt, soweit sie es eindeutig sagt.
        Err(crate::http::MotorFehler::Weg(reason) | crate::http::MotorFehler::Marke(reason)) => {
            match ausgang(motor, project, pruefung) {
                Some((true, sicht)) => (
                    "fertig",
                    None,
                    json!({"projekt":project,"revision":sicht["revision"],"ausgangGeklaert":"gespeichert",
                        "verifikation":"Nach dem Drahtabriss gelesen: neue Revision, oberste Marke dieser Sitzung ist der Auftragstitel",
                        "ergebnisstufen":{"angenommen":true,"rechnend":true,"gespeichert":true,"angewendet":false,"verifiziert":true}}),
                ),
                Some((false, _)) => (
                    "gescheitert",
                    Some(format!(
                        "{reason} Die Revision ist unverändert: nicht gespeichert."
                    )),
                    json!({"projekt":project,"ausgangGeklaert":"nichtGespeichert",
                        "ergebnisstufen":{"angenommen":true,"rechnend":true,"gespeichert":false,"angewendet":false,"verifiziert":true}}),
                ),
                None => (
                    "unvollstaendig",
                    Some(reason),
                    json!({
                        "projekt":project,"ausgangUngewiss":true,"fehlenderSchritt":"Projektstand neu lesen; PUT nicht blind wiederholen",
                        "ergebnisstufen":{"angenommen":true,"rechnend":true,"gespeichert":null,"angewendet":false,"verifiziert":false}
                    }),
                ),
            }
        }
        Ok(reply) if reply.status != 200 => (
            "gescheitert",
            Some(format!("Engine lehnt Auftrag ab (HTTP {})", reply.status)),
            reply.wert(),
        ),
        Ok(reply)
            if !reply.wert().is_object()
                || reply.wert()["revision"].as_str().is_none()
                || !["gespeichert", "geplant", "unveraendert"]
                    .iter()
                    .any(|s| reply.wert()["status"] == *s) =>
        {
            (
                "unvollstaendig",
                Some("Enginequittung ist unvollstaendig; Schreibausgang ungewiss".into()),
                json!({"antwort":reply.wert(),"ausgangUngewiss":true,"fehlenderSchritt":"Projektstand neu lesen; PUT nicht blind wiederholen"}),
            )
        }
        Ok(reply) => {
            let mut result = reply.wert();
            if result["trocken"] == true || result["status"] == "unveraendert" {
                result["ergebnisstufen"] = json!({"angenommen":true,"rechnend":true,"gespeichert":false,"angewendet":false,"verifiziert":false});
                ("fertig", None, result)
            } else {
                result["ergebnisstufen"] = json!({"angenommen":true,"rechnend":true,"gespeichert":true,"angewendet":false,"verifiziert":false});
                update(jobs, id, "gespeichert", Some(result.clone()));
                // Die kleine Bearbeitungssicht traegt die Dateirevision; kein zweiter Megabyte-GET
                // und kein behaupteter Klang-/Livebeleg. Gelesen wird mit der Sitzung: Ihre
                // oberste Marke muss der Titel sein.
                let geschrieben = result["revision"].as_str().map(str::to_owned);
                if ausgang(motor, project, pruefung).is_some_and(|(ja, sicht)| {
                    ja && sicht["revision"].as_str() == geschrieben.as_deref()
                }) {
                    result["ergebnisstufen"]["verifiziert"] = json!(true);
                    result["verifikation"] =
                        json!("Dateirevision erneut gelesen; keine Audio- oder Livepruefung");
                    update(jobs, id, "verifiziert", None);
                    ("fertig", None, result)
                } else {
                    result["fehlenderSchritt"] =
                        json!("Gespeicherte Dateirevision erneut lesen und vergleichen");
                    ("unvollstaendig", Some("Gespeichert, anschliessende Revisionspruefung fehlt oder trifft einen neueren Stand".into()), result)
                }
            }
        }
    };
    if let Some(job) = schloss(jobs).get_mut(id) {
        if result["trocken"] == true || result["status"] == "unveraendert" {
            job.zwischen.get_or_insert_with(|| json!({}))["stufe"] = result["status"].clone();
        }
        job.status = status;
        job.grund = reason;
        job.ergebnis = Some(result);
        job.fortschritt = Some(1.0);
    }
}

impl Dienst {
    pub(crate) fn projekt_transaktion(&self, args: &Value) -> Value {
        let invalid = |reason: &str| werkzeug_fehler(reason, self.kopf("", None, "ungueltig"));
        let (Some(project), Some(expected), Some(title)) = (
            text_von(args, "projekt"),
            text_von(args, "erwartet"),
            text_von(args, "titel"),
        ) else {
            return invalid("projekt_transaktion braucht projekt, erwartet und titel");
        };
        if args.as_object().is_none_or(|o| {
            o.keys().any(|k| {
                !["projekt", "erwartet", "titel", "trocken", "operationen"].contains(&k.as_str())
            })
        }) || args.get("trocken").is_some_and(|v| !v.is_boolean())
            || args["operationen"]
                .as_array()
                .is_none_or(|ops| ops.is_empty() || ops.len() > 64)
        {
            return invalid(
                "1 bis 64 Operationen, boolesches trocken und nur bekannte Felder erforderlich",
            );
        }
        let body = json!({"tat":"projektTransaktion","titel":title,"trocken":args["trocken"].as_bool().unwrap_or(false),"operationen":args["operationen"]}).to_string();
        if body.len() > 1024 * 1024 {
            return invalid(
                "Operationsauftrag groesser als 1 MiB; Bereiche statt einzelner Noten senden",
            );
        }
        let path = format!(
            "/projekt?name={}&format=bearbeitung&erwartet={}&sitzung={}",
            url_kodieren(&project),
            url_kodieren(&expected),
            self.sitzung
        );
        let id = format!(
            "{}-transaktion-{}",
            self.sitzungs_id,
            self.naechste_nummer()
        );
        let mut job = Jobstand::neu("projektTransaktion", &project);
        job.zwischen = Some(json!({"stufe":"angenommen","titel":title,"abbrechbar":false}));
        schloss(&self.jobs).insert(id.clone(), job);
        let jobs = Arc::clone(&self.jobs);
        let motor = Arc::clone(&self.motor);
        let job_id = id.clone();
        let target = project.clone();
        let pruefung = Pruefung {
            sitzung: self.sitzung,
            titel: title.clone(),
            erwartet: expected.clone(),
        };
        // Der Job läuft unter der Diagnosekennung des Rufs.
        let diagnose = crate::http::diagnose_kennung();
        if let Err(error) = std::thread::Builder::new().name(id.clone()).spawn(move || {
            crate::http::diagnose_mit(diagnose, || {
                execute(
                    motor.as_ref(),
                    &path,
                    &body,
                    &target,
                    &jobs,
                    &job_id,
                    &pruefung,
                )
            })
        }) {
            schloss(&self.jobs).remove(&id);
            return invalid(&format!("Arbeitsfaden konnte nicht starten: {error}"));
        }
        self.werkzeug_ok(&project, Some(&expected), "angenommen", json!({"jobId":id,"stufe":"angenommen","abbrechbar":false,"hinweis":"Atomarer Schreibauftrag; Ergebnis ueber job_status, kein automatischer Wiederholungsversuch"}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testhilfe::{Puppenmotor, alle_rechte, dienst_mit, rechte_ohne, rufe};
    use crate::{Jobtafel, Recht};
    use std::collections::HashMap;
    use std::sync::Mutex;

    fn jobs() -> Jobtafel {
        Arc::new(Mutex::new(HashMap::from([(
            "tx".into(),
            Jobstand::neu("projektTransaktion", "Gross"),
        )])))
    }

    fn pruefung() -> Pruefung {
        Pruefung {
            sitzung: 4711,
            titel: "Test".into(),
            erwartet: "r1".into(),
        }
    }

    fn successful() -> Puppenmotor {
        let motor = Puppenmotor::default();
        motor.antwortet(
            "erwartet=r1",
            200,
            r#"{"status":"gespeichert","revision":"r2","trocken":false,"diff":[{"noten":1200}]}"#,
        );
        motor.antwortet(
            "name=Gross&format=bearbeitung",
            200,
            r#"{"revision":"r2","marke":"Test"}"#,
        );
        motor
    }

    #[test]
    fn kompakter_put_und_kleine_revisionspruefung_ohne_vollobjekt() {
        let motor = successful();
        let jobs = jobs();
        execute(
            &motor,
            "/projekt?format=bearbeitung&erwartet=r1",
            "{}",
            "Gross",
            &jobs,
            "tx",
            &pruefung(),
        );
        let job = schloss(&jobs)["tx"].wert("tx");
        assert_eq!(job["status"], "fertig");
        assert_eq!(job["ergebnisstufen"]["gespeichert"], true);
        assert_eq!(job["ergebnisstufen"]["verifiziert"], true);
        assert_eq!(job["ergebnisstufen"]["angewendet"], false);
        assert_eq!(motor.rufzahl("PUT"), 1);
        assert_eq!(motor.rufzahl("GET"), 1);
        assert!(
            !motor
                .rufe
                .lock()
                .unwrap()
                .iter()
                .any(|(_, p, _)| p.contains("kanonisch"))
        );
    }

    #[test]
    fn gespeichert_aber_verifikation_fehlgeschlagen_behaelt_diff_und_revision() {
        let motor = successful();
        motor.antwortet("name=Gross&format=bearbeitung", 503, "belegt");
        let jobs = jobs();
        execute(
            &motor,
            "/projekt?format=bearbeitung&erwartet=r1",
            "{}",
            "Gross",
            &jobs,
            "tx",
            &pruefung(),
        );
        let job = schloss(&jobs)["tx"].wert("tx");
        assert_eq!(job["status"], "unvollstaendig");
        assert_eq!(job["ergebnis"]["revision"], "r2");
        assert_eq!(job["ergebnis"]["diff"][0]["noten"], 1200);
        assert_eq!(job["ergebnisstufen"]["gespeichert"], true);
        assert_eq!(job["ergebnisstufen"]["verifiziert"], false);
        assert!(job["fehlenderSchritt"].is_string());
        assert_eq!(motor.rufzahl("PUT"), 1, "kein blindes Wiederholen");
    }

    #[test]
    fn trockener_auftrag_schreibt_und_verifiziert_nicht() {
        let motor = Puppenmotor::default();
        motor.antwortet(
            "/projekt?",
            200,
            r#"{"status":"geplant","revision":"r1","trocken":true,"diff":[]}"#,
        );
        let jobs = jobs();
        execute(
            &motor,
            "/projekt?format=bearbeitung&erwartet=r1",
            "{}",
            "Gross",
            &jobs,
            "tx",
            &pruefung(),
        );
        let job = schloss(&jobs)["tx"].wert("tx");
        assert_eq!(job["status"], "fertig");
        assert_eq!(job["stufe"], "geplant");
        assert_eq!(job["ergebnisstufen"]["gespeichert"], false);
        assert_eq!(motor.rufzahl("GET"), 0);
    }

    #[test]
    fn unvollstaendige_quittung_ist_keine_speicherbestaetigung() {
        let motor = Puppenmotor::default();
        motor.antwortet("/projekt?", 200, "{}");
        let jobs = jobs();
        execute(
            &motor,
            "/projekt?format=bearbeitung&erwartet=r1",
            "{}",
            "Gross",
            &jobs,
            "tx",
            &pruefung(),
        );
        let job = schloss(&jobs)["tx"].wert("tx");
        assert_eq!(job["status"], "unvollstaendig");
        assert_eq!(job["ergebnisstufen"]["gespeichert"], Value::Null);
        assert_eq!(motor.rufzahl("PUT"), 1);
    }

    #[test]
    fn fehlendes_bearbeiten_und_falsche_felder_erreichen_keine_engine() {
        let motor = Arc::new(Puppenmotor::default());
        let readonly = dienst_mit(Arc::clone(&motor), rechte_ohne(Recht::Bearbeiten));
        let (_, error) = rufe(&readonly, "projekt_transaktion", json!({}));
        assert!(error);
        let full = dienst_mit(Arc::clone(&motor), alle_rechte());
        let (_, error) = rufe(
            &full,
            "projekt_transaktion",
            json!({"projekt":"Gross","erwartet":"r1","titel":"Test","trocken":"ja","operationen":[{}]}),
        );
        assert!(error);
        assert_eq!(motor.rufzahl("PUT"), 0);
    }

    #[test]
    fn drahtabriss_nach_put_wird_nicht_wiederholt_oder_als_gespeichert_bestaetigt() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        struct LostMotor {
            puts: AtomicUsize,
        }
        impl crate::http::Motor for LostMotor {
            // Nachsehen ist erlaubt — ohne Verbindung sagt es nichts, und dann bleibt es ungewiss.
            fn hole(&self, _: &str) -> crate::http::MotorErgebnis {
                Err(crate::http::MotorFehler::Weg("weiterhin getrennt".into()))
            }
            fn setze(&self, _: &str, _: &str) -> crate::http::MotorErgebnis {
                self.puts.fetch_add(1, Ordering::Relaxed);
                Err(crate::http::MotorFehler::Weg(
                    "Draht nach Auftrag getrennt".into(),
                ))
            }
        }
        let motor = LostMotor {
            puts: AtomicUsize::new(0),
        };
        let jobs = jobs();
        execute(
            &motor,
            "/projekt?format=bearbeitung&erwartet=r1",
            "{}",
            "Gross",
            &jobs,
            "tx",
            &pruefung(),
        );
        let job = schloss(&jobs)["tx"].wert("tx");
        assert_eq!(job["status"], "unvollstaendig");
        assert_eq!(job["ergebnis"]["ausgangUngewiss"], true);
        assert_eq!(job["ergebnisstufen"]["gespeichert"], Value::Null);
        assert!(
            job["fehlenderSchritt"]
                .as_str()
                .unwrap()
                .contains("nicht blind wiederholen")
        );
        assert_eq!(motor.puts.load(Ordering::Relaxed), 1);
    }

    /// Reißt der Draht nach dem PUT, klärt die Bearbeitungssicht dieser Sitzung den Ausgang —
    /// neue Revision mit dem Titel als oberster Marke: gespeichert; alte Revision: nicht
    /// gespeichert; fremde Marke: weiter ungewiss. Nie ein zweites PUT.
    #[test]
    fn drahtabriss_wird_an_marke_und_revision_der_eigenen_sitzung_geklaert() {
        struct Abriss(Puppenmotor);
        impl crate::http::Motor for Abriss {
            fn hole(&self, p: &str) -> crate::http::MotorErgebnis {
                self.0.hole(p)
            }
            fn setze(&self, p: &str, r: &str) -> crate::http::MotorErgebnis {
                let _ = self.0.setze(p, r);
                Err(crate::http::MotorFehler::Weg(
                    "Draht nach Auftrag getrennt.".into(),
                ))
            }
        }
        for (sicht, status, geklaert) in [
            (
                r#"{"revision":"r2","marke":"Test"}"#,
                "fertig",
                Some("gespeichert"),
            ),
            // Im Studio offen: Der Schritt liegt im Verlauf des Fensters.
            (
                r#"{"revision":"r2","marke":"Agent: Test"}"#,
                "fertig",
                Some("gespeichert"),
            ),
            (
                r#"{"revision":"r1","marke":"Anderes"}"#,
                "gescheitert",
                Some("nichtGespeichert"),
            ),
            (
                r#"{"revision":"r3","marke":"Fremder Schritt"}"#,
                "unvollstaendig",
                None,
            ),
        ] {
            let motor = Abriss(Puppenmotor::default());
            motor
                .0
                .antwortet("format=bearbeitung&sitzung=4711", 200, sicht);
            let jobs = jobs();
            execute(
                &motor,
                "/projekt?format=bearbeitung&erwartet=r1",
                "{}",
                "Gross",
                &jobs,
                "tx",
                &pruefung(),
            );
            let job = schloss(&jobs)["tx"].wert("tx");
            assert_eq!(job["status"], status, "{sicht}");
            assert_eq!(
                job["ergebnis"]["ausgangGeklaert"].as_str(),
                geklaert,
                "{sicht}"
            );
            assert_eq!(motor.0.rufzahl("PUT"), 1, "kein zweites PUT");
            assert!(
                motor
                    .0
                    .rufe
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|(m, p, _)| m == "GET" && p.contains("sitzung=4711")),
                "die eigene Sitzung wird gefragt"
            );
        }
    }

    #[test]
    fn laufender_atomauftrag_wird_nicht_als_abgebrochen_bestaetigt() {
        let motor = Arc::new(Puppenmotor::default());
        let dienst = dienst_mit(motor, alle_rechte());
        schloss(&dienst.jobs).insert("tx".into(), Jobstand::neu("projektTransaktion", "Gross"));
        let (reply, error) = rufe(&dienst, "job_abbrechen", json!({"jobId":"tx"}));
        assert!(error, "{reply}");
        assert_eq!(schloss(&dienst.jobs)["tx"].status, "laeuft");
    }
}
