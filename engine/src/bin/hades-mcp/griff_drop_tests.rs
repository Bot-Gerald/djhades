//! Der Drop des Agenten gegen eine Engine in Klein: was hinausgeht, in welcher Folge und was die Antwort sagt.

use std::sync::Mutex;

use super::*;
use crate::testhilfe::{Puppenleitung, Puppenmotor, alle_rechte, bild_mit, rufe};

/// Ein Schlag der Puppe: kurz, damit keine Probe auf einen Takt wartet.
const SCHLAG_S: f64 = 0.02;

/// Der Dienst, sein Draht und wann was hinausging.
type Studio = (
    Dienst,
    Arc<Puppenleitung>,
    Arc<Mutex<Vec<(String, Instant)>>>,
);

/// Ein Studio, in dem ein landender Drop drei Schläge vor dem Einschlag steht.
fn studio(lage: f64) -> Studio {
    studio_mit(lage, 3.0 * SCHLAG_S)
}

/// Ein Stück mit drei Mustern, das zweite leer; das erste klingt. Die Engine in Klein führt den Drop im Bericht: `lage` Schläge
/// nach dem Anfang seiner vier Takte, beim Landen `eins_s` Sekunden vor dem Einschlag.
fn studio_mit(lage: f64, eins_s: f64) -> Studio {
    let stueck = json!({
        "id": "p1", "name": "Set", "editRevision": 4,
        "globalSequencer": { "state": { "patternIds": ["m1", "m2", "m3"], "playingPatternId": "m1" } },
        "patterns": [
            { "id": "m1", "name": "Aufbau", "notes": [{}] },
            { "id": "m2", "name": "Leer", "notes": [] },
            { "id": "m3", "name": "Hauptteil", "notes": [{}] }
        ]
    });
    let motor = Arc::new(Puppenmotor::default());
    motor.antwortet_mit_revision("format=kanonisch", 200, &stueck.to_string(), "r1");
    let mut bild = bild_mit(2);
    bild.alter = Duration::ZERO;
    bild.zeitlinien = vec![json!({
        "adresse": 255, "aktiv": true, "spielend": true, "projekt": "Set", "muster": "m1"
    })];
    let leitung = Arc::new(Puppenleitung::neu(bild));
    leitung.antwortet(
        "seqZeitlinieAktivieren",
        json!({ "type": "seqZeitlinie", "aktiv": true, "wartet": true, "restTakte": 0.4 }),
    );
    let uhr = Arc::new(Mutex::new(Vec::new()));
    let mit = Arc::clone(&uhr);
    leitung.wirkt(move |typ, f, bild| {
        mit.lock().unwrap().push((typ.to_string(), Instant::now()));
        let ort = f["ort"].as_str().unwrap_or("studio").to_string();
        let mut d = json!({ "schlaege": lage, "schlagS": SCHLAG_S });
        match typ {
            "griffHalten" => {}
            "griffLoesen" if f["landen"] == true => d["einsS"] = json!(eins_s),
            "griffLoesen" => d = Value::Null,
            _ => return,
        }
        let haelt = if d.is_null() {
            json!([])
        } else {
            json!(["drop"])
        };
        bild.status["griffe"] = json!({ "studio": [], "pult": [], (format!("{ort}Drop")): d });
        bild.status["griffe"][ort] = haelt;
    });
    let dienst = Dienst::neu(motor, leitung.clone(), alle_rechte(), 4711);
    (dienst, leitung, uhr)
}

fn ende(dienst: &Dienst, antwort: &Value) -> Value {
    let id = antwort["jobId"].as_str().expect("Job").to_string();
    for _ in 0..400 {
        let (stand, _) = rufe(dienst, "job_status", json!({ "jobId": id }));
        if stand["status"] != "laeuft" {
            return stand;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("der Job endet nicht");
}

fn arten(leitung: &Puppenleitung) -> Vec<String> {
    leitung.gesendet().into_iter().map(|(typ, _)| typ).collect()
}

/// Gerechnet wird mit der Frist des Kerns: Dieselbe Zahl steht in beiden Quelltexten.
#[test]
fn drop_die_naechste_eins_ist_die_des_kerns() {
    let kern = include_str!("../../audio/dsp/griffe/drop.rs");
    assert!(kern.contains("const FRIST: f64 = 1.0 / 16.0;"));
    for (lage, frueh, eins) in [
        (1.5, 12.0, 16.0),
        (4.0, 12.0, 16.0),
        (4.1, 12.0, 20.0),
        (15.9, FRIST, 16.0),
        (15.95, FRIST, 20.0),
        (16.0, FRIST, 20.0),
    ] {
        assert_eq!(eins_nach(lage, frueh), eins, "{lage} + {frueh}");
    }
}

/// Ohne Muster genügt ein Befehl: Die Engine landet ihn nach seinen Schlägen selbst. Kontrolle: Kein Druck geht ohne Dauer
/// hinaus, auch wenn der Agent keine nennt.
#[test]
fn drop_ohne_muster_traegt_immer_seine_dauer_und_sagt_wann_er_einschlaegt() {
    let (d, leitung, _) = studio(4.0);
    let (r, fehler) = rufe(&d, "griff_halten", json!({ "griff": "drop" }));
    assert!(!fehler, "{r}");
    assert_eq!(r["status"], "spannt");
    assert!(r.get("jobId").is_none(), "{r}");
    let rest = r["einschlagInS"].as_f64().expect("wann er einschlägt");
    assert!(
        (0.1..=0.4).contains(&rest),
        "zwölf Schläge und die Eins: {r}"
    );
    let (typ, f) = &leitung.gesendet()[0];
    assert_eq!(
        (typ.as_str(), &f["schlaege"], &f["start"]),
        ("griffHalten", &json!(12.0), &json!("sofort"))
    );
    // Der Zustand zeigt ihn, solange er steht.
    let (z, _) = rufe(&d, "zustand", json!({ "bereich": "mixer" }));
    assert_eq!(z["griffe"]["studioDrop"]["lage"], "spannt", "{z}");
    let (r, fehler) = rufe(&d, "griff_halten", json!({ "landen": true }));
    assert!(!fehler, "{r}");
    assert_eq!(
        (&r["status"], &r["einschlagInS"]),
        (&json!("landet"), &json!(0.06))
    );
    let (_, f) = leitung.gesendet().pop().unwrap();
    assert_eq!(
        f,
        json!({ "ort": "studio", "griff": "drop", "landen": true })
    );
    let (z, _) = rufe(&d, "zustand", json!({}));
    assert_eq!(z["griffe"]["studioDrop"]["lage"], "landet", "{z}");
}

/// Erst das Muster, dann das Landen. `naechstes` überspringt ein leeres, und die Engine hält länger, als der Job braucht.
#[test]
fn drop_mit_muster_bestellt_es_auf_die_eins_und_landet_danach() {
    let (d, leitung, _) = studio(6.5);
    let (r, fehler) = rufe(
        &d,
        "griff_halten",
        json!({ "griff": "drop", "schlaege": 1, "dannMuster": "nächstes" }),
    );
    assert!(!fehler, "{r}");
    assert_eq!(r["dannMuster"], json!({ "platz": 3, "name": "Hauptteil" }));
    let stand = ende(&d, &r);
    assert_eq!(stand["status"], "fertig", "{stand}");
    assert_eq!(stand["ergebnis"]["gelandet"], true);
    assert!(stand["ergebnis"].get("einschlagInS").is_none(), "{stand}");
    assert_eq!(stand["ergebnis"]["muster"]["muster"], "m3");
    assert_eq!(
        arten(&leitung),
        ["griffHalten", "seqZeitlinieAktivieren", "griffLoesen"]
    );
    let alles = leitung.gesendet();
    assert_eq!(alles[0].1["schlaege"], 1.0 + RESERVE);
    assert_eq!(
        alles[1].1,
        json!({ "projekt": "Set", "abTakt": 0.0, "klangLaden": false, "spielen": true, "muster": "m3",
            "kette": false, "nahtlos": true, "folgen": true, "wechselTakte": 1 })
    );
    assert_eq!(alles[2].1["landen"], true);
}

#[test]
fn drop_wartet_auf_ein_muster_das_erst_eine_eins_spaeter_kommt() {
    let (d, leitung, uhr) = studio(6.5);
    leitung.antwortet(
        "seqZeitlinieAktivieren",
        json!({ "type": "seqZeitlinie", "aktiv": true, "wartet": true, "restTakte": 1.375 }),
    );
    let args = json!({ "griff": "drop", "schlaege": 1, "dannMuster": 3 });
    let (r, _) = rufe(&d, "griff_halten", args);
    assert_eq!(ende(&d, &r)["status"], "fertig");
    let uhr = uhr.lock().unwrap();
    let um = |typ: &str| uhr.iter().find(|(t, _)| t == typ).expect("gesendet").1;
    let gewartet = um("griffLoesen") - um("seqZeitlinieAktivieren");
    assert!(gewartet.as_secs_f64() >= 1.5 * SCHLAG_S, "{gewartet:?}");
}

/// Abbrechen heißt: ohne Stille, ohne Einschlag, und das Muster bleibt. Es geht über den Job wie über `loesen`.
#[test]
fn drop_abbrechen_laesst_los_ohne_zu_landen_und_ohne_das_muster_zu_wechseln() {
    for weg in ["job_abbrechen", "griff_halten"] {
        let (d, leitung, _) = studio(4.0);
        let (r, _) = rufe(
            &d,
            "griff_halten",
            json!({ "griff": "drop", "dannMuster": "Hauptteil" }),
        );
        let args = match weg {
            "griff_halten" => json!({ "griff": "drop", "loesen": true }),
            _ => json!({ "jobId": r["jobId"] }),
        };
        std::thread::sleep(Duration::from_millis(60));
        let (a, fehler) = rufe(&d, weg, args);
        assert!(!fehler, "{a}");
        assert_eq!(ende(&d, &r)["status"], "abgebrochen");
        for _ in 0..100 {
            if arten(&leitung).contains(&"griffLoesen".to_string()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let alles = leitung.gesendet();
        assert!(alles.len() >= 2, "{alles:?}");
        for (typ, f) in &alles[1..] {
            assert_eq!(typ, "griffLoesen", "{weg}: kein Muster geht hinaus");
            assert!(f.get("landen").is_none(), "{weg}: {f}");
        }
    }
}

/// In den letzten Schlägen ist das Muster schon bestellt: Ein Abbruch nimmt auch die Bestellung zurück, zum alten Muster oder zur
/// Kette.
#[test]
fn drop_abbrechen_kurz_vor_dem_einschlag_nimmt_die_bestellung_zurueck() {
    for alt in [Some("m1"), None] {
        let (d, leitung, _) = studio_mit(6.5, 3.0);
        leitung.aendere(|b| b.zeitlinien[0]["muster"] = json!(alt));
        let args = json!({ "griff": "drop", "schlaege": 1, "dannMuster": 3 });
        let (r, _) = rufe(&d, "griff_halten", args);
        let warte_auf = |typ: &str, zahl: usize| {
            for _ in 0..400 {
                let alles = leitung.gesendet();
                let hier: Vec<Value> = alles
                    .into_iter()
                    .filter(|(t, _)| t == typ)
                    .map(|(_, f)| f)
                    .collect();
                if hier.len() >= zahl {
                    return hier[zahl - 1].clone();
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("{typ} kam nicht {zahl} Mal hinaus");
        };
        assert_eq!(warte_auf("griffLoesen", 1)["landen"], true);
        let (a, fehler) = rufe(&d, "job_abbrechen", json!({ "jobId": r["jobId"] }));
        assert!(!fehler, "{a}");
        assert!(warte_auf("griffLoesen", 2).get("landen").is_none());
        let zurueck = warte_auf("seqZeitlinieAktivieren", 2);
        assert_eq!(
            (zurueck["muster"].as_str(), &zurueck["kette"]),
            (alt, &json!(alt.is_none()))
        );
        assert!(zurueck.get("wechselTakte").is_none(), "{zurueck}");
    }
}

/// `landen` holt den Einschlag eines laufenden Jobs vor, samt seinem Muster.
#[test]
fn drop_landen_holt_den_einschlag_des_jobs_vor() {
    let (d, leitung, _) = studio(4.0);
    let args = json!({ "griff": "drop", "schlaege": 28, "dannMuster": 3 });
    let (r, _) = rufe(&d, "griff_halten", args);
    let (z, fehler) = rufe(
        &d,
        "griff_halten",
        json!({ "landen": true, "dannMuster": 1 }),
    );
    assert!(fehler, "{z}");
    assert_eq!(z["status"], "laeuft_schon");
    let (z, fehler) = rufe(&d, "griff_halten", json!({ "landen": true }));
    assert!(!fehler, "{z}");
    assert_eq!(ende(&d, &r)["ergebnis"]["muster"]["platz"], 3);
    assert_eq!(
        arten(&leitung),
        ["griffHalten", "seqZeitlinieAktivieren", "griffLoesen"]
    );
}

/// Drückt jemand auf einen Drop, der schon steht, hält ihn die Engine weiter, auch wenn er gerade landet, und nimmt die neue Dauer
/// nicht an: Er bliebe offen. Kontrolle: Der andere Ort ist frei.
#[test]
fn drop_auf_einen_stehenden_drop_drueckt_der_agent_nicht() {
    let kern = include_str!("../../audio/dsp/griffe.rs");
    assert!(kern.contains("self.drop.halte_weiter("));
    let (d, leitung, _) = studio(4.0);
    leitung.aendere(|b| {
        b.status["griffe"] = json!({ "studio": ["drop"], "pult": [],
            "studioDrop": { "schlaege": 15.2, "schlagS": SCHLAG_S, "einsS": 0.016 } });
    });
    for args in [
        json!({ "griff": "drop" }),
        json!({ "griff": "drop", "dannMuster": 3 }),
    ] {
        let (r, fehler) = rufe(&d, "griff_halten", args);
        assert!(fehler, "{r}");
        assert_eq!(r["status"], "laeuft_schon", "{r}");
    }
    assert!(leitung.gesendet().is_empty());
    let (r, fehler) = rufe(
        &d,
        "griff_halten",
        json!({ "griff": "drop", "ort": "pult" }),
    );
    assert!(!fehler, "{r}");
    assert_eq!(arten(&leitung), ["griffHalten"]);
}

/// Was nicht geht, sagt es und sendet nichts.
#[test]
fn drop_ohne_musik_ohne_drop_oder_mit_fremdem_griff_sendet_nichts() {
    let (d, leitung, _) = studio(4.0);
    for (args, status) in [
        (json!({ "landen": true }), "kein_drop"),
        (json!({ "landen": true, "griff": "bandstopp" }), "ungueltig"),
        (json!({ "landen": true, "loesen": true }), "ungueltig"),
        (
            json!({ "griff": "stottern8", "dannMuster": 2 }),
            "ungueltig",
        ),
        (
            json!({ "griff": "drop", "ort": "pult", "dannMuster": 2 }),
            "ungueltig",
        ),
        (json!({ "griff": "drop", "dannMuster": 0 }), "ungueltig"),
        (
            json!({ "griff": "drop", "dannMuster": 8 }),
            "nicht_gefunden",
        ),
        (
            json!({ "griff": "drop", "dannMuster": "Refrain" }),
            "nicht_gefunden",
        ),
        (json!({ "griff": "Drop" }), "ungueltig"),
        (json!({}), "ungueltig"),
    ] {
        let (r, fehler) = rufe(&d, "griff_halten", args.clone());
        assert!(fehler, "{args}: {r}");
        assert_eq!(r["status"], status, "{args}: {r}");
    }
    leitung.aendere(|b| b.zeitlinien.clear());
    let (r, fehler) = rufe(&d, "griff_halten", json!({ "griff": "drop" }));
    assert!(fehler);
    assert_eq!(r["status"], "laeuft_nicht", "{r}");
    assert!(leitung.gesendet().is_empty(), "{:?}", leitung.gesendet());
}
