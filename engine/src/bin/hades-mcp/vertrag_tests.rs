use std::sync::Arc;

use serde_json::{Value, json};

use crate::testhilfe::{
    Puppenleitung, Puppenmotor, alle_rechte, bild_mit, dienst_mit, dienst_mit_leitung, rechte_ohne,
    rufe,
};
use crate::{Dienst, Jobstand, Recht, Rechte, measurement, werkzeug_ergebnis, werkzeug_fehler};

fn katalog(dienst: &Dienst, name: &str) -> Value {
    dienst.tools_list()["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["name"] == name)
        .unwrap()
        .clone()
}

fn bibliothek(rechte: Rechte) -> (Dienst, Arc<Puppenleitung>) {
    let leitung = Arc::new(Puppenleitung::neu(bild_mit(2)));
    leitung.antwortet("libList", crate::pult_bibliothek::tests::bib_ereignis());
    (dienst_mit_leitung(Arc::clone(&leitung), rechte), leitung)
}

#[test]
fn mcp_vertrag_blaettern_bleibt_lesend_bis_fuer_alle_ausdruecklich_wahr_ist() {
    let (dienst, leitung) = bibliothek(alle_rechte());
    for args in [
        json!({}),
        json!({ "fuerAlle": false }),
        json!({ "fuerAlle": true }),
    ] {
        let (antwort, fehler) = rufe(&dienst, "bibliothek_blaettern", args.clone());
        assert!(!fehler, "{antwort}");
        let fuer_alle = args["fuerAlle"] == true;
        assert_eq!(antwort["fuerAlle"], fuer_alle);
        assert_eq!(leitung.gesendet().last().unwrap().1["nurLesen"], !fuer_alle);
    }
    let w = katalog(&dienst, "bibliothek_blaettern");
    assert_eq!(w["inputSchema"]["properties"]["fuerAlle"]["default"], false);
    let text = w["description"].as_str().unwrap();
    assert!(text.contains("zusätzlich bearbeiten"));
    assert!(text.contains("nicht umsortiert"));
    assert!(!text.contains("gekuerzt"));
}

#[test]
fn mcp_vertrag_gemeinsame_sortierung_braucht_bearbeiten() {
    let (dienst, leitung) = bibliothek(rechte_ohne(Recht::Bearbeiten));
    let (antwort, fehler) = rufe(&dienst, "bibliothek_blaettern", json!({ "fuerAlle": true }));
    assert!(fehler);
    assert_eq!(antwort["status"], "recht_fehlt");
    assert_eq!(antwort["recht"], "bearbeiten");
    assert!(leitung.gesendet().is_empty());
    let (_, fehler) = rufe(&dienst, "bibliothek_blaettern", json!({}));
    assert!(!fehler);
}

#[test]
fn mcp_vertrag_sortierschalter_ist_strikt_boolesch() {
    let (dienst, leitung) = bibliothek(alle_rechte());
    for wert in [json!(null), json!(1), json!("true"), json!({})] {
        let (antwort, fehler) = rufe(&dienst, "bibliothek_blaettern", json!({ "fuerAlle": wert }));
        assert!(fehler);
        assert_eq!(antwort["status"], "ungueltig");
    }
    assert!(leitung.gesendet().is_empty());
}

#[test]
fn mcp_vertrag_beobachter_kann_die_sortierung_auch_mit_zu_vielen_rechten_nicht_setzen() {
    let (mut dienst, leitung) = bibliothek(alle_rechte());
    dienst.beobachter = true;
    let w = katalog(&dienst, "bibliothek_blaettern");
    assert!(w["inputSchema"]["properties"].get("fuerAlle").is_none());
    let (antwort, fehler) = rufe(&dienst, "bibliothek_blaettern", json!({ "fuerAlle": true }));
    assert!(fehler);
    assert_eq!(antwort["status"], "beobachter_lesend");
    assert!(leitung.gesendet().is_empty());
}

#[test]
fn mcp_vertrag_schnitt_beschreibt_instanz_taten_und_bietet_ihre_felder_an() {
    let (dienst, _) = bibliothek(alle_rechte());
    let w = katalog(&dienst, "schnitt_bearbeiten");
    let text = w["description"].as_str().unwrap();
    let felder = &w["inputSchema"]["properties"];
    for tat in [
        "entkoppeln",
        "verschieben",
        "patternAblegen",
        "patternTeilen",
        "wiederholen",
        "abschnittTrimmen",
    ] {
        assert!(text.contains(tat), "{tat}");
        assert!(
            felder["tat"]["enum"]
                .as_array()
                .unwrap()
                .contains(&json!(tat)),
            "{tat}"
        );
        assert!(felder["tat"]["description"].as_str().unwrap().contains(tat));
    }
    for tat in [
        "clipLoeschen",
        "spurLoeschen",
        "markeLoeschen",
        "effektEntfernen",
        "automationEntfernen",
        "zeitEntfernen",
    ] {
        assert!(text.contains(tat), "{tat}");
        assert!(
            !felder["tat"]["enum"]
                .as_array()
                .unwrap()
                .contains(&json!(tat)),
            "{tat}"
        );
    }
    assert_eq!(felder["pfad"]["oneOf"][1]["type"], "array");
    assert_eq!(
        felder["pfad"]["oneOf"][1]["items"]["required"],
        json!(["clip", "wiederholung"])
    );
    assert_eq!(felder["spur"]["type"], json!(["integer", "string"]));
    assert_eq!(felder["muster"]["type"], "string");
    assert_eq!(felder["atTakt"]["type"], "number");
    assert_eq!(felder["schleife"]["default"], true);
    assert_eq!(felder["unabhaengig"]["default"], false);
}

#[test]
fn mcp_vertrag_trennung_nennt_framegrenze_originalbereich_und_fortsetzung() {
    let (dienst, _) = bibliothek(alle_rechte());
    let w = katalog(&dienst, "quellen_trennen");
    let text = w["description"].as_str().unwrap();
    for wort in [
        "2 880 000 Frames",
        "60 s bei 48 kHz",
        "30 s bei 96 kHz",
        "hinter 90 s",
        "material",
        "bereichMaxS",
        "weiterAbS",
        "vollstaendig",
    ] {
        assert!(text.contains(wort), "{wort}");
    }
    assert!(!text.contains("ersten 90 s"));
    for feld in ["vonS", "bisS"] {
        assert_eq!(w["inputSchema"]["properties"][feld]["type"], "number");
    }
}

#[test]
fn mcp_vertrag_beat_spielen_nennt_die_blockade_und_fehlenden_abbruch() {
    let (dienst, _) = bibliothek(alle_rechte());
    let w = katalog(&dienst, "beat_spielen");
    let text = w["description"].as_str().unwrap();
    for wort in [
        "höchstens 15 s",
        "blockiert",
        "zustand",
        "job_abbrechen",
        "kein MCP-Abbruch",
    ] {
        assert!(text.contains(wort), "{wort}");
    }
}

#[test]
fn mcp_vertrag_ueberschreiben_zaehlt_alle_vertragsaktionen_und_nennt_jede() {
    let (dienst, _) = bibliothek(alle_rechte());
    let w = katalog(&dienst, "ueberschreiben");
    let aktionen = w["inputSchema"]["properties"]["aktion"]["enum"]
        .as_array()
        .unwrap();
    assert_eq!(aktionen.len(), 49);
    let text = w["description"].as_str().unwrap();
    assert!(text.contains("49 Aktionen"));
    for aktion in aktionen {
        assert!(text.contains(aktion.as_str().unwrap()), "{aktion}");
    }
    assert!(include_str!("../../../../docs/AGENT.de.md").contains("hat 49 Aktionen"));
}

#[test]
fn mcp_vertrag_messbeschreibungen_geben_kein_hoerurteil_ab() {
    let (mut dienst, _) = bibliothek(alle_rechte());
    for beobachter in [false, true] {
        dienst.beobachter = beobachter;
        for w in dienst.tools_list()["tools"].as_array().unwrap() {
            let name = w["name"].as_str().unwrap();
            if measurement::is_tool(name) || measurement::contains_measurements(name) {
                let text = w["description"].as_str().unwrap();
                assert!(text.contains("Messung"));
                assert!(text.contains("kein Hörurteil"));
                for urteil in ["perfekt", "sauber", "klingt gut"] {
                    assert!(!text.contains(urteil), "{w}");
                }
            }
        }
    }
}

#[test]
fn mcp_vertrag_hoeren_antwortet_mit_messkennzeichnung_auch_ohne_messwerte() {
    let motor = Arc::new(Puppenmotor::default());
    motor.antwortet("/ohr", 200, r#"{"hoert":false}"#);
    let dienst = dienst_mit(motor, Rechte::vorgabe());
    let (antwort, fehler) = rufe(&dienst, "hoeren", json!({}));
    assert!(!fehler, "{antwort}");
    assert_eq!(antwort["aussageart"], "Messung");
    assert_eq!(antwort["hoerurteil"], false);
    assert_eq!(antwort["hoert"], false);
}

#[test]
fn mcp_vertrag_messkennzeichnung_erhaelt_werte_und_kennzeichnet_keinen_fehler_als_messung() {
    let roh = json!({ "status": "ok", "spitzeDbfs": -6.0, "lautheit": null });
    let antwort = measurement::annotate_response("stelle_genau", werkzeug_ergebnis(roh.clone()));
    let text: Value =
        serde_json::from_str(antwort["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(text, antwort["structuredContent"]);
    assert_eq!(text["spitzeDbfs"], -6.0);
    assert_eq!(text["lautheit"], Value::Null);
    assert_eq!(text["hoerurteil"], false);
    let fehler = werkzeug_fehler("Keine Messwerte", json!({ "status": "engine_weg" }));
    assert_eq!(
        measurement::annotate_response("hoeren", fehler.clone()),
        fehler
    );
    let transport = werkzeug_ergebnis(roh);
    assert_eq!(
        measurement::annotate_response("deck_steuern", transport.clone()),
        transport
    );
    let status = measurement::annotate_response("beat_spielen", transport);
    assert!(
        status["structuredContent"]["messhinweis"]
            .as_str()
            .unwrap()
            .contains("Messung")
    );
    assert!(status["structuredContent"].get("aussageart").is_none());
}

/// Eine Kennung mit Pfadzeichen geht nie hinaus, und ein direkter Ruf ohne JSON-RPC hat keine
/// Kennung.
#[test]
fn mcp_diagnose_kennung_steht_im_kopf_und_verlauf_liest_den_ablauf() {
    let motor = Arc::new(Puppenmotor::default());
    motor.antwortet(
        "/diagnose?id=",
        200,
        r#"{"id":"M-9-1","eintraege":[{"methode":"GET","route":"/ohr","status":200,"dauerMs":3}]}"#,
    );
    let dienst = dienst_mit(Arc::clone(&motor), Rechte::vorgabe());
    let ruf = |args: &str| -> Value {
        let zeile = dienst
            .behandle(&format!(
                r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"verlauf","arguments":{args}}}}}"#
            ))
            .unwrap();
        serde_json::from_str::<Value>(&zeile).unwrap()["result"]["structuredContent"].clone()
    };
    let erst = ruf(r#"{"diagnose":"M-9-1"}"#);
    let zweit = ruf(r#"{"diagnose":"M-9-1"}"#);
    let (a, b) = (
        erst["diagnoseId"].as_str().unwrap_or_default(),
        zweit["diagnoseId"].as_str().unwrap_or_default(),
    );
    assert!(
        a.starts_with("M-") && b.starts_with("M-") && a != b,
        "{erst} {zweit}"
    );
    assert_eq!(erst["diagnose"]["eintraege"][0]["route"], "/ohr", "{erst}");
    assert!(
        motor
            .rufe
            .lock()
            .unwrap()
            .iter()
            .any(|(_, pfad, _)| pfad.contains("/diagnose?id=M-9-1"))
    );
    let vorher = motor.rufzahl("GET");
    let falsch = ruf(r#"{"diagnose":"../token"}"#);
    assert_eq!(falsch["status"], "ungueltig", "{falsch}");
    assert_eq!(motor.rufzahl("GET"), vorher, "nichts ging hinaus");
    let (direkt, fehler) = rufe(&dienst, "verlauf", json!({ "diagnose": "M-9-1" }));
    assert!(!fehler, "{direkt}");
    assert!(direkt.get("diagnoseId").is_none(), "{direkt}");
}

#[test]
fn mcp_vertrag_messjobs_behalten_die_kennzeichnung_bis_zum_ergebnis() {
    for art in [
        "analyse",
        "untersuchung",
        "noten",
        "vergleich",
        "stapelanalyse",
    ] {
        let mut job = Jobstand::neu(art, "eigene Messung");
        assert_eq!(job.wert("job-1")["aussageart"], "Messung");
        assert!(job.wert("job-1")["ergebnis"].is_null());
        job.status = "fertig";
        job.ergebnis = Some(json!({ "spitzeDbfs": -1.0 }));
        let wert = job.wert("job-1");
        assert_eq!(wert["ergebnis"]["aussageart"], "Messung");
        assert_eq!(wert["ergebnis"]["hoerurteil"], false);
        assert_eq!(wert["ergebnis"]["spitzeDbfs"], -1.0);
    }
    let job = Jobstand::neu("uebergang", "Fader");
    assert!(job.wert("job-2").get("aussageart").is_none());
    let mut job = Jobstand::neu("beatRendern", "Datei");
    job.ergebnis = Some(json!({ "pfad": "beat.wav", "lautheit": { "integriertLufs": -18.0 } }));
    let wert = job.wert("job-3");
    assert_eq!(wert["ergebnis"]["pfad"], "beat.wav");
    assert_eq!(wert["ergebnis"]["lautheit"]["aussageart"], "Messung");
    assert_eq!(wert["ergebnis"]["hoerurteil"], false);
}
