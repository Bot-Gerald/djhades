//! Gesang formen gegen eine Engine in Klein: was sie gefragt wird, worauf die Züge liegen und was die Antwort nennt.

use std::sync::{Arc, Mutex};

use super::*;
use crate::http::{Antwort, Motor, MotorErgebnis, MotorFehler};
use crate::klangdaten::Rohantwort;
use crate::schloss;
use crate::testhilfe::{alle_rechte, dienst_mit_motor, rufe};

const LIED: &str = "C:/Gesang/lied.wav";
const GEFORMT: &str = "C:/d/lied-stimme-0123456789abcdef.wav";
/// Drei Silben, in Sekunden ab dem Bereich: ein A mit zehn Cent zu viel, ein C, ein E mit zwanzig.
const GESANG: [(f64, f64, f64); 3] = [(0.5, 0.9, 57.1), (1.0, 1.5, 60.0), (1.6, 2.0, 64.2)];

/// Jeder Auftrag als Weg und Einstellung. Was gesungen wird, folgt den Zügen und der Tonhöhe; der Tonfang tut hier nichts.
#[derive(Default)]
struct Engine {
    auftraege: Mutex<Vec<(String, Value)>>,
    gerufen: Mutex<Vec<String>>,
    zettel: Value,
    haengt: bool,
}

impl Engine {
    fn bericht(&self, nr: usize) -> Value {
        if self.haengt {
            return json!({ "auftrag": nr, "phase": "rechnet", "anteil": 0.5 });
        }
        let (pfad, wahl) = schloss(&self.auftraege)[nr - 1].clone();
        let fertig = pfad.contains("umfang=fertig");
        let leer = Vec::new();
        let zuege = wahl["zuege"].as_array().unwrap_or(&leer);
        let nachher = |i: usize| {
            let t = i as f64 * 0.02;
            let ton = GESANG.iter().find(|(a, b, _)| (*a..*b).contains(&t));
            let in_zug = |z: &&Value| z["vonS"].as_f64() <= Some(t) && Some(t) < z["bisS"].as_f64();
            let zug = zuege.iter().find(in_zug);
            ton.map_or(0.0, |(_, _, ton)| {
                ton + zug.map_or(0.0, |z| z["toene"].as_f64().unwrap())
                    + wahl["tonhoehe"].as_f64().unwrap_or(0.0)
            })
        };
        let linie: Vec<f64> = if fertig {
            (0..125).map(nachher).collect()
        } else {
            Vec::new()
        };
        let toene: Vec<Value> = GESANG
            .iter()
            .map(|(a, b, ton)| json!({ "vonS": a, "bisS": b, "ton": ton }))
            .collect();
        json!({
            "auftrag": nr, "phase": "fertig", "anteil": 1.0,
            "ergebnis": {
                "quelle": fertig.then_some(GEFORMT), "fensterS": 2.5,
                "material": { "originalPfad": LIED },
                "befund": { "grundton": 9, "skala": "moll", "tonartErkannt": true, "toene": toene,
                    "linie": { "schrittS": 0.02, "nachher": linie } }
            }
        })
    }
}

fn ok(rumpf: Value) -> MotorErgebnis {
    Ok(Antwort {
        status: 200,
        rumpf: rumpf.to_string(),
        ..Default::default()
    })
}

impl Motor for Engine {
    fn hole(&self, pfad: &str) -> MotorErgebnis {
        schloss(&self.gerufen).push(pfad.to_string());
        let (weg, frage) = pfad.split_once('?').unwrap_or((pfad, ""));
        ok(match weg {
            "/stimme-katalog" => json!({
                "vorgaben": { "tonfang": 0.0, "tonhoehe": 0.0, "breite": 0.800000011920929, "grundton": null, "skala": null },
                "presets": [{ "kennung": "fein", "werte": { "tonfang": 0.45 } }]
            }),
            "/stimme-stand" => json!({ "stand": self.zettel }),
            "/stimme-formen" => self.bericht(frage.trim_start_matches("auftrag=").parse().unwrap()),
            sonst => panic!("{sonst}"),
        })
    }
    fn setze(&self, _: &str, _: &str) -> MotorErgebnis {
        unreachable!("Die Stimme schreibt in kein Projekt")
    }
    fn sende_post(&self, pfad: &str) -> Result<Rohantwort, MotorFehler> {
        schloss(&self.gerufen).push(pfad.to_string());
        let schein =
            json!({ "analyseSchluessel": "0123456789abcdef0123456789abcdef", "angenommen": true });
        Ok(Rohantwort {
            status: 200,
            bytes: schein.to_string().into_bytes(),
        })
    }
    fn sende_post_rumpf(&self, pfad: &str, rumpf: &str) -> MotorErgebnis {
        let mut auftraege = schloss(&self.auftraege);
        auftraege.push((pfad.to_string(), serde_json::from_str(rumpf).unwrap()));
        Ok(Antwort {
            status: 202,
            rumpf: json!({ "auftrag": auftraege.len() }).to_string(),
            ..Default::default()
        })
    }
}

/// Ruft die Aktion und wartet auf das Ende ihres Jobs: (Auskunft, Aufträge).
fn forme_mit(engine: Engine, mut args: Value) -> (Value, Vec<(String, Value)>) {
    let engine = Arc::new(engine);
    let d = dienst_mit_motor(engine.clone(), alle_rechte());
    args["aktion"] = json!("stimme");
    let (r, fehler) = rufe(&d, "schnitt_material", args);
    assert!(!fehler, "{r}");
    for _ in 0..400 {
        let (stand, _) = rufe(&d, "job_status", json!({ "jobId": r["jobId"] }));
        if stand["status"] != "laeuft" {
            let auftraege = schloss(&engine.auftraege).clone();
            return (stand, auftraege);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("der Job endet nicht");
}

/// Die Kennungen, Leitern und Grenzen sind die der Engine, am Quelltext gehalten.
#[test]
fn stimme_kennt_presets_leitern_und_grenzen_der_engine() {
    let quelle = include_str!("../../analyze/stimme/presets.rs");
    let kennungen: Vec<&str> = quelle
        .split(" p(\"")
        .skip(1)
        .filter_map(|t| t.split('"').next())
        .collect();
    assert_eq!(kennungen, PRESETS);
    let wahl = include_str!("../../analyze/stimme/wahl.rs");
    assert!(wahl.contains(&format!("pub harmonien: [Harmonie; {HARMONIEN}],")));
    let enum_skala = wahl.split("pub enum Skala {").nth(1).unwrap();
    let skalen: Vec<String> = enum_skala
        .split('}')
        .next()
        .unwrap()
        .split(',')
        .map(|z| z.replace("#[default]", "").trim().to_lowercase())
        .filter(|z| !z.is_empty())
        .collect();
    assert_eq!(skalen, SKALEN);
    let zug = include_str!("../../analyze/stimme/zug.rs");
    assert!(zug.contains(&format!("const ZUEGE_MAX: usize = {ZUEGE_MAX};")));
    assert!(zug.contains(&format!("const HALBTOENE_MAX: f32 = {HALBTOENE_MAX:.1};")));
}

#[test]
fn stimme_nennt_silben_mit_ton_anfang_und_laenge_ohne_eine_datei_zu_schreiben() {
    let args = json!({ "pfad": LIED, "vonS": 10, "nurLesen": true });
    let (stand, auftraege) = forme_mit(Engine::default(), args);
    assert_eq!(stand["status"], "fertig", "{stand}");
    let e = &stand["ergebnis"];
    assert_eq!(
        (&e["datei"], &e["tonart"]),
        (&Value::Null, &json!("A moll"))
    );
    assert_eq!(
        e["silben"][0],
        json!({ "nr": 1, "beiS": 10.5, "dauerS": 0.4, "gesungen": "A3 +10 ct" })
    );
    assert_eq!(e["silbenGesamt"], 3);
    let wege: Vec<&str> = auftraege.iter().map(|a| a.0.as_str()).collect();
    assert_eq!(
        wege,
        ["/stimme-formen?pfad=C%3A%2FGesang%2Flied.wav&vonS=10&umfang=lesen&tonartFrei=true"]
    );
}

/// Der Zug liegt auf den Grenzen, die die Engine nennt, und zählt vom gesungenen Ton: Die Tonhöhe der ganzen Zeile kommt noch darauf.
#[test]
fn stimme_zieht_silben_auf_den_ton_den_der_agent_nennt() {
    let args = json!({ "pfad": LIED, "werte": { "tonhoehe": 1 },
        "silben": [{ "nr": 2, "ton": "E4" }, { "beiS": 0.7, "um": 2 }] });
    let (stand, auftraege) = forme_mit(Engine::default(), args);
    assert_eq!(auftraege.len(), 2);
    assert!(auftraege[0].0.contains("umfang=lesen"));
    assert!(auftraege[1].0.contains("umfang=fertig"));
    assert_eq!(
        auftraege[1].1["zuege"],
        json!([{ "vonS": 0.5, "bisS": 0.9, "toene": 2.0 }, { "vonS": 1.0, "bisS": 1.5, "toene": 3.0 }])
    );
    let e = &stand["ergebnis"];
    assert_eq!(e["datei"], GEFORMT);
    assert_eq!(e["einstellung"], json!({ "tonhoehe": 1 }));
    let silbe = &e["silben"][1];
    assert_eq!(
        (&silbe["gesungen"], &silbe["klingt"], &silbe["gezogen"]),
        (&json!("C4"), &json!("E4"), &json!(true))
    );
    assert_eq!(e["silben"][0]["klingt"], "C4 +10 ct");
    assert!(e["silben"][2].get("gezogen").is_none());
}

/// „Zieh die dritte Silbe aufs D“: Ohne Oktave ist das nächste gemeint, gezählt von dem, was klingt.
#[test]
fn stimme_ein_ton_ohne_oktave_ist_der_naechste() {
    for (klasse, bei, ton) in [(2, 64.2, 62.0), (2, 69.0, 74.0), (11, 60.0, 59.0)] {
        assert_eq!(naechster(klasse, bei), ton, "{klasse} bei {bei}");
    }
    // Die Zeile klingt eine Oktave tiefer, diese Silbe also bei E3: Gemeint ist D3.
    let args =
        json!({ "pfad": LIED, "werte": { "tonhoehe": -12 }, "silben": [{ "nr": 3, "ton": "d" }] });
    let (stand, auftraege) = forme_mit(Engine::default(), args);
    assert_eq!(auftraege[1].1["zuege"][0]["toene"], -2.2);
    assert_eq!(stand["ergebnis"]["silben"][2]["klingt"], "D3");
}

/// Eine geformte Datei wird aus ihrem Original weitergeformt, mit allem, was daran eingestellt und gezogen ist.
#[test]
fn stimme_formt_vom_original_weiter_und_behaelt_die_gezogenen_silben() {
    let zettel = json!({ "original": LIED, "vonS": 10.0, "bisS": 12.5, "tonartFrei": true,
        "wahl": { "tonfang": 0.800000011920929, "grundton": 9, "skala": "moll",
            "zuege": [{ "vonS": 1.0, "bisS": 1.5, "toene": 2.0 }] } });
    let mit = |silben: Value| {
        let engine = Engine {
            zettel: zettel.clone(),
            ..Default::default()
        };
        forme_mit(engine, json!({ "pfad": GEFORMT, "silben": silben }))
    };
    let (stand, auftraege) = mit(json!([{ "nr": 3, "um": -1 }]));
    let (weg, wahl) = &auftraege[1];
    assert_eq!(
        weg,
        "/stimme-formen?pfad=C%3A%2FGesang%2Flied.wav&vonS=10&umfang=fertig&bisS=12.5&tonartFrei=true"
    );
    assert_eq!(
        wahl["grundton"],
        Value::Null,
        "die Tonart hatte niemand gewählt"
    );
    // Mit Tonfang steht auch die gezogene Silbe rein: vom E einen Halbton tiefer, nicht von 20 Cent darüber.
    assert_eq!(
        wahl["zuege"],
        json!([{ "vonS": 1.0, "bisS": 1.5, "toene": 2.0 }, { "vonS": 1.6, "bisS": 2.0, "toene": -1.2 }])
    );
    let e = &stand["ergebnis"];
    assert_eq!(e["weitergeformt"], true);
    assert_eq!(e["einstellung"], json!({ "tonfang": 0.8 }));
    assert_eq!(e["silben"][2]["klingt"], "Dis4");
    // „Die zweite doch einen Halbton tiefer“: von dem Ton, auf dem sie steht, nicht von dem, den sie sang.
    let (stand, auftraege) = mit(json!([{ "nr": 2, "um": -1 }]));
    assert_eq!(
        auftraege[1].1["zuege"],
        json!([{ "vonS": 1.0, "bisS": 1.5, "toene": 1.0 }])
    );
    assert_eq!(stand["ergebnis"]["silben"][1]["klingt"], "Cis4");
    // Zurück heißt: wie ohne die Hand.
    let (_, auftraege) = mit(json!([{ "nr": 2, "zurueck": true }]));
    assert!(auftraege[1].1.get("zuege").is_none(), "{:?}", auftraege[1]);
}

/// Ein Preset stellt die Regler, nicht die Tonart.
#[test]
fn stimme_preset_und_tonart() {
    let args = json!({ "pfad": LIED, "preset": "fein", "grundton": "Fis", "skala": "dur" });
    let (stand, auftraege) = forme_mit(Engine::default(), args);
    assert_eq!(
        stand["ergebnis"]["einstellung"],
        json!({ "tonfang": 0.45, "grundton": "Fis", "skala": "dur" })
    );
    let (weg, wahl) = &auftraege[0];
    assert!(weg.ends_with("umfang=fertig"), "{weg}");
    assert_eq!(
        *wahl,
        json!({ "tonfang": 0.45, "grundton": 6, "skala": "dur" })
    );
}

/// „Bring sie auf A moll“: Grundton und Leiter allein bewegen keinen Ton. Das steht dabei, sonst hört der Benutzer
/// vergeblich hin.
#[test]
fn stimme_sagt_wenn_eine_tonart_nichts_bewegt() {
    let hinweis = |werte: Value| {
        let args = json!({ "pfad": LIED, "grundton": "A", "skala": "moll", "werte": werte });
        let (stand, _) = forme_mit(Engine::default(), args);
        stand["ergebnis"]["hinweis"].clone()
    };
    let text = hinweis(json!({}));
    assert!(
        text.as_str().is_some_and(|t| t.contains("tonfang")),
        "{text}"
    );
    assert!(hinweis(json!({ "tonfang": 1 })).is_null());
    assert!(hinweis(json!({ "harmonien": [{ "stufen": 2 }] })).is_null());
}

/// Die Engine nimmt nur eine volle Liste aus vier Harmonien; der Agent nennt die, die klingen sollen, und liest nur die.
#[test]
fn stimme_fuellt_die_harmonien_auf() {
    let args = json!({ "pfad": LIED, "werte": { "harmonien": [{ "stufen": 2, "pegelDb": -6 }] } });
    let (stand, auftraege) = forme_mit(Engine::default(), args);
    assert_eq!(
        auftraege[0].1["harmonien"],
        json!([{ "stufen": 2, "pegelDb": -6 }, { "stufen": 0 }, { "stufen": 0 }, { "stufen": 0 }])
    );
    assert_eq!(
        stand["ergebnis"]["einstellung"],
        json!({ "harmonien": [{ "stufen": 2, "pegelDb": -6 }] })
    );
}

#[test]
fn stimme_unklares_geht_nicht_hinaus() {
    let engine = Arc::new(Engine::default());
    let d = dienst_mit_motor(engine.clone(), alle_rechte());
    for mehr in [
        json!({ "silben": [{ "nr": 0, "um": 1 }] }),
        json!({ "silben": [{ "nr": 1 }] }),
        json!({ "silben": [{ "nr": 1, "beiS": 2, "um": 1 }] }),
        json!({ "silben": [{ "nr": 1, "um": 1, "ton": "C4" }] }),
        json!({ "silben": [{ "nr": 1, "um": 30 }] }),
        json!({ "silben": [{ "nr": 1, "ton": "B3" }] }),
        json!({ "silben": [{ "nr": 1, "ton": "B" }] }),
        json!({ "silben": [{ "nr": 1, "ton": "C200000000" }] }),
        json!({ "silben": { "nr": 1 } }),
        json!({ "grundton": "B" }),
        json!({ "grundton": 9 }),
        json!({ "skala": "blues" }),
        json!({ "preset": "engel" }),
        json!({ "vonS": -1 }),
        json!({ "vonS": 3, "bisS": 3 }),
        json!({ "werte": 3 }),
        json!({ "werte": { "harmonien": 2 } }),
        json!({ "werte": { "harmonien": [{}, {}, {}, {}, {}] } }),
    ] {
        let mut args = json!({ "aktion": "stimme", "pfad": LIED });
        for (k, w) in mehr.as_object().unwrap() {
            args[k] = w.clone();
        }
        let (r, fehler) = rufe(&d, "schnitt_material", args);
        assert!(fehler, "{mehr}: {r}");
        assert_eq!(r["status"], "ungueltig", "{mehr}: {r}");
    }
    assert!(schloss(&engine.gerufen).is_empty());
    assert!(schloss(&engine.auftraege).is_empty());
    // Erst die Aufnahme sagt, dass es die Silbe nicht gibt.
    for (silbe, satz) in [
        (
            json!({ "nr": 9, "um": 1 }),
            "Silbe 9 gibt es nicht; es sind 3.",
        ),
        (json!({ "beiS": 0.1, "um": 1 }), "singt niemand"),
        (json!({ "nr": 1, "ton": "A6" }), "zwei Oktaven"),
    ] {
        let (stand, auftraege) = forme_mit(
            Engine::default(),
            json!({ "pfad": LIED, "silben": [silbe] }),
        );
        assert_eq!(stand["status"], "gescheitert");
        assert!(stand["grund"].as_str().unwrap().contains(satz), "{stand}");
        assert_eq!(auftraege.len(), 1, "geformt wurde nichts");
    }
}

#[test]
fn stimme_abbrechen_erreicht_die_engine() {
    let engine = Arc::new(Engine {
        haengt: true,
        ..Default::default()
    });
    let d = dienst_mit_motor(engine.clone(), alle_rechte());
    let (r, _) = rufe(
        &d,
        "schnitt_material",
        json!({ "aktion": "stimme", "pfad": LIED }),
    );
    let gerufen = |was: &str| {
        for _ in 0..400 {
            if schloss(&engine.gerufen).iter().any(|g| g == was) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    };
    assert!(gerufen("/stimme-formen?auftrag=1"));
    let (z, fehler) = rufe(&d, "job_abbrechen", json!({ "jobId": r["jobId"] }));
    assert!(!fehler, "{z}");
    assert_eq!(z["status"], "abgebrochen");
    assert!(gerufen("/stimme-abbrechen?auftrag=1"));
}
