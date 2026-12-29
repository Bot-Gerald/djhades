//! Der Agent ändert Noten im offenen Stück, und Strg + Z im Fenster nimmt sie zurück, über die Route.

use super::*;
use serde_json::{Value, json};

const FENSTER: u32 = 820_001;
const AGENT: u32 = 820_002;

async fn json_von(antwort: Response) -> (StatusCode, Value) {
    let lage = antwort.status();
    let bytes = axum::body::to_bytes(antwort.into_body(), usize::MAX)
        .await
        .expect("Rumpf");
    let text = String::from_utf8_lossy(&bytes).into_owned();
    (
        lage,
        serde_json::from_str(&text).unwrap_or(Value::String(text)),
    )
}

/// Vier Kicks in Muster 1.
fn stueck(name: &str) -> Project {
    let mut alle = vec![vec![vec![false; 16]; 4]; 8];
    for schritt in [0, 4, 8, 12] {
        alle[0][0][schritt] = true;
    }
    migration::migrate(
        &json!({"sequenzer":{"stimmen":4,"bpm":120,"musterAlle":alle}}),
        name,
    )
    .expect("Sequenzerprojekt")
}

#[tokio::test]
async fn eine_notenaenderung_des_agenten_liegt_an_strg_z_des_fensters() {
    let name = "GastNoten";
    bearbeitung::vergiss(name);
    let ordner = crate::testordner::Testordner::neu("gast-noten");
    let projekt = stueck(name);
    let muster = projekt.patterns[0].id.0.clone();
    let weg = projekt.patterns[0].notes[1].id.0.clone();
    let revision = anlegen_fuer_test(&ordner, name, &projekt);
    let davor = lies_kanonisch_in(&ordner, name).unwrap().unwrap().projekt;

    let zaehler = geschrieben_stand();
    bearbeitung::teile_fach(name, AGENT, Some(FENSTER));
    let tat = json!({"tat":"notenAendern","ziel":{"muster":muster},"geltung":"quelle","weg":[weg],
        "titel":"  Kick mit Lücke "});
    let antwort = bearbeiten_fuer_test(&ordner, name, &tat, &revision, Some(AGENT));
    let (lage, q) = json_von(antwort).await;
    assert_eq!(lage, StatusCode::OK, "{q}");
    assert_eq!(q["schritt"], "Kick mit Lücke");
    assert_eq!(q["marke"], "Agent: Kick mit Lücke");
    let revision = q["revision"].as_str().unwrap().to_string();

    // Gemeldet wird, wer geschrieben hat.
    let (_, meldungen) = geschrieben_seit(zaehler);
    let meldung = meldungen.iter().find(|m| m.name == name).expect("gemeldet");
    assert_eq!(meldung.sitzung, Some(AGENT));

    let sicht = antwort_lesen_mit_format(
        &ordner,
        name,
        ProjektFormat::Bearbeitung,
        Some(FENSTER),
        None,
    );
    let (_, sicht) = json_von(sicht).await;
    assert_eq!(sicht["rueckgaengig"], 1);
    assert_eq!(sicht["marke"], "Agent: Kick mit Lücke");

    let zurueck = json!({"tat":"rueckgaengig"});
    let antwort = bearbeiten_fuer_test(&ordner, name, &zurueck, &revision, Some(FENSTER));
    let (lage, q) = json_von(antwort).await;
    assert_eq!(lage, StatusCode::OK, "{q}");
    let danach = lies_kanonisch_in(&ordner, name).unwrap().unwrap().projekt;
    assert_eq!(bearbeitung::inhalt(&danach), bearbeitung::inhalt(&davor));
    bearbeitung::teile_fach(name, AGENT, None);
    bearbeitung::vergiss(name);
}

/// Er sagt „nimm das wieder raus“, nachdem er selbst im selben Muster weitergemacht hat: Es geht, sein Ton bleibt, und danach
/// führt jedes Strg + Z weiter zurück. Hat er denselben Ton angefasst, geht es nicht, und trotzdem geht kein Schritt verloren.
#[tokio::test]
async fn der_agent_nimmt_zurueck_und_strg_z_geht_trotzdem_weiter() {
    let name = "GastHeraus";
    bearbeitung::vergiss(name);
    let ordner = crate::testordner::Testordner::neu("gast-heraus");
    let projekt = stueck(name);
    let muster = projekt.patterns[0].id.0.clone();
    let mut revision = anlegen_fuer_test(&ordner, name, &projekt);
    bearbeitung::teile_fach(name, AGENT, Some(FENSTER));
    let anschlaege = || -> Vec<u8> {
        let p = lies_kanonisch_in(&ordner, name).unwrap().unwrap().projekt;
        p.patterns[0].notes.iter().map(|n| n.velocity).collect()
    };
    let anfang = anschlaege();
    let setze = |i: usize, anschlag: u8| {
        let mut note = projekt.patterns[0].notes[i].clone();
        note.velocity = anschlag;
        json!({"tat":"notenAendern","ziel":{"muster":muster},"geltung":"quelle","weg":[],"setzen":[note]})
    };
    let zurueck = json!({"tat":"rueckgaengig"});
    for (wer, tat, soll) in [
        (FENSTER, setze(0, 90), vec![90, 100, 100, 100]),
        (FENSTER, setze(1, 80), vec![90, 80, 100, 100]),
        (AGENT, setze(2, 70), vec![90, 80, 70, 100]),
        (FENSTER, setze(3, 60), vec![90, 80, 70, 60]),
        (AGENT, zurueck.clone(), vec![90, 80, 100, 60]),
        (FENSTER, zurueck.clone(), vec![90, 80, 100, 100]),
        (FENSTER, zurueck.clone(), vec![90, 100, 100, 100]),
        (FENSTER, zurueck.clone(), anfang.clone()),
        // Und jetzt an demselben Ton: Der Agent darf nicht, und beide Schritte liegen noch da.
        (AGENT, setze(2, 70), vec![100, 100, 70, 100]),
        (FENSTER, setze(2, 65), vec![100, 100, 65, 100]),
    ] {
        let antwort = bearbeiten_fuer_test(&ordner, name, &tat, &revision, Some(wer));
        let (lage, q) = json_von(antwort).await;
        assert_eq!(lage, StatusCode::OK, "{tat}: {q}");
        revision = q["revision"].as_str().unwrap().to_string();
        assert_eq!(anschlaege(), soll, "{tat}");
    }
    let antwort = bearbeiten_fuer_test(&ordner, name, &zurueck, &revision, Some(AGENT));
    let (lage, q) = json_von(antwort).await;
    assert_eq!(lage, StatusCode::CONFLICT, "{q}");
    assert_eq!(q["code"], "objectChanged");
    for soll in [vec![100, 100, 70, 100], anfang] {
        let antwort = bearbeiten_fuer_test(&ordner, name, &zurueck, &revision, Some(FENSTER));
        let (lage, q) = json_von(antwort).await;
        assert_eq!(lage, StatusCode::OK, "{q}");
        revision = q["revision"].as_str().unwrap().to_string();
        assert_eq!(anschlaege(), soll);
    }
    bearbeitung::teile_fach(name, AGENT, None);
    bearbeitung::vergiss(name);
}

#[tokio::test]
async fn ein_titel_ist_kurz_und_eine_zeile() {
    let name = "GastTitel";
    bearbeitung::vergiss(name);
    let ordner = crate::testordner::Testordner::neu("gast-titel");
    let projekt = stueck(name);
    let weg = projekt.patterns[0].notes[1].id.0.clone();
    let revision = anlegen_fuer_test(&ordner, name, &projekt);
    for titel in [
        json!(""),
        json!("zwei\nZeilen"),
        json!(7),
        json!("a".repeat(61)),
    ] {
        let tat = json!({"tat":"notenAendern","ziel":{"muster":projekt.patterns[0].id.0},"geltung":"quelle","weg":[weg],
            "titel":titel});
        let antwort = bearbeiten_fuer_test(&ordner, name, &tat, &revision, Some(AGENT));
        assert_eq!(antwort.status(), StatusCode::BAD_REQUEST, "{titel}");
    }
    // Ohne Titel zählt die Engine wie immer.
    let tat = json!({"tat":"notenAendern","ziel":{"muster":projekt.patterns[0].id.0},"geltung":"quelle","weg":[weg]});
    let antwort = bearbeiten_fuer_test(&ordner, name, &tat, &revision, Some(AGENT));
    let (lage, q) = json_von(antwort).await;
    assert_eq!(lage, StatusCode::OK, "{q}");
    assert!(
        q["schritt"].as_str().unwrap().contains("1 Note entfernt"),
        "{q}"
    );
    assert_eq!(q["marke"], q["schritt"], "ohne Fenster ohne „Agent“");
    bearbeitung::vergiss(name);
}

/// `verlaufsfach` kennt `offen` und eine Nummer; anderes wird gesagt, bevor etwas gelesen oder geschrieben ist.
#[tokio::test]
async fn ein_unlesbares_verlaufsfach_wird_abgewiesen() {
    let s = AppState::mit_audio("127.0.0.1:7796", None, None, false).unwrap();
    for (wert, soll) in [
        ("fenster", StatusCode::BAD_REQUEST),
        ("-1", StatusCode::BAD_REQUEST),
        // Kontrolle: Mit gültigem Wert kommt derselbe Aufruf daran vorbei und endet am verbotenen Namen.
        ("offen", StatusCode::NOT_FOUND),
        ("820001", StatusCode::NOT_FOUND),
    ] {
        let anfrage = SichernAnfrage {
            name: "../verboten".to_string(),
            token: s.token.clone(),
            erwartet: Some("neu".to_string()),
            format: Some("bearbeitung".to_string()),
            sitzung: Some(AGENT),
            trocken: None,
            ablage: None,
            vorlage: None,
            aus_live: None,
            verlaufsfach: Some(wert.to_string()),
        };
        let rumpf = json!({"tat":"rueckgaengig"}).to_string();
        let antwort = sichern(State(s.clone()), Query(anfrage), rumpf).await;
        assert_eq!(antwort.status(), soll, "verlaufsfach={wert}");
    }
}

/// Was ein Fenster nachliest, wenn ein anderer geschrieben hat: Sein Stand plus die Änderung ist genau der Stand der Datei,
/// auch über mehrere Schreiben und ein Zurück hinweg.
#[tokio::test]
async fn das_fenster_zieht_mit_der_aenderung_genau_nach() {
    let name = "GastNachlesen";
    bearbeitung::vergiss(name);
    let ordner = crate::testordner::Testordner::neu("gast-nachlesen");
    let projekt = stueck(name);
    let muster = projekt.patterns[0].id.0.clone();
    let mut revision = anlegen_fuer_test(&ordner, name, &projekt);
    let dort = lies_kanonisch_in(&ordner, name).unwrap().unwrap();
    let seit = (dort.projekt.edit_revision, revision.clone());
    let lies =
        |seit: &(u64, String)| antwort_bearbeitung_lesen(&ordner, name, Some(FENSTER), Some(seit));

    // Niemand hat hier je geschrieben: Der Dienst kennt den Weg nicht, und die Antwort sagt nichts dazu.
    let (_, still) = json_von(lies(&seit)).await;
    assert!(still.get("aenderung").is_none(), "{still}");

    let noten = |i: usize| projekt.patterns[0].notes[i].id.0.clone();
    for tat in [
        json!({"tat":"notenAendern","ziel":{"muster":muster},"geltung":"quelle","weg":[noten(1)]}),
        json!({"tat":"notenAendern","ziel":{"muster":muster},"geltung":"quelle","weg":[noten(2)]}),
        json!({"tat":"rueckgaengig"}),
    ] {
        let antwort = bearbeiten_fuer_test(&ordner, name, &tat, &revision, Some(AGENT));
        let (lage, q) = json_von(antwort).await;
        assert_eq!(lage, StatusCode::OK, "{q}");
        revision = q["revision"].as_str().unwrap().to_string();
    }
    let (_, sicht) = json_von(lies(&seit)).await;
    let aenderung = &sicht["aenderung"];
    assert_eq!(aenderung["vorher"], json!(seit.1));
    assert_eq!(aenderung["nachher"], json!(revision));
    let baum = |p: &Project| serde_json::to_value(p).unwrap();
    let jetzt = lies_kanonisch_in(&ordner, name).unwrap().unwrap().projekt;
    let nachgezogen = crate::projekt::aenderung::tests::anwenden(&baum(&dort.projekt), aenderung);
    assert_eq!(nachgezogen, Ok(baum(&jetzt)));
    assert_eq!(
        jetzt.patterns[0].notes.len(),
        3,
        "eine fort, eine wieder da"
    );

    // Schreibt ein anderes Programm hinein, ohne die Nummer zu erhöhen, wird nichts gerechnet.
    let mut fremd = jetzt.clone();
    fremd.patterns[0].notes[0].velocity = 11;
    schreibe_fuer_test(&ordner, name, &fremd, &revision);
    let (_, sicht) = json_von(lies(&seit)).await;
    assert!(sicht.get("aenderung").is_none(), "{sicht}");
    bearbeitung::vergiss(name);
}
