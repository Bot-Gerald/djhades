use super::bank;
use crate::Recht;
use crate::testhilfe::{
    Puppenleitung, Puppenmotor, alle_rechte, bild_mit, dienst_mit, rechte_ohne, rufe,
};
use serde_json::{Value, json};
use std::sync::Arc;

/// Ein Dienst mit Motor und Leitung: Die Puppenleitung schreibt mit, was live
/// gesendet würde. „Ohne Liveauftrag“ ist damit gemessen, nicht nur die Selbstauskunft
/// `liveUnveraendert` der Antwort.
fn dienst_mit_leitung_und_motor(motor: &Arc<Puppenmotor>) -> (crate::Dienst, Arc<Puppenleitung>) {
    let leitung = Arc::new(Puppenleitung::neu(bild_mit(2)));
    let dienst = crate::Dienst::neu(motor.clone(), leitung.clone(), alle_rechte(), 4711);
    (dienst, leitung)
}

fn project() -> Value {
    json!({"editRevision":1,"globalSequencer":{"id":"global","trackIds":["bass"],
        "state":{"patternIds":["p0","p1"],"selectedPatternId":"p0","playingPatternId":"p0"}},
        "patterns":[{"id":"p0","ownerId":"global","name":"Quelle","length":{"tick":3840,"subTick":0},
            "groove":{"swing":0.6},"automationIds":["a0"],"notes":[{"id":"n0","trackId":"bass","pitch":36}]},
            {"id":"p1","ownerId":"global","name":"Ziel","notes":[],"automationIds":["a1"]}],
        "automation":[{"id":"a0","targetId":"bass","points":[{"id":"point0","value":0.3}]},
            {"id":"a1","targetId":"bass","points":[]}],
        "tracks":[{"id":"bass","content":{"kind":"instrument"}}]})
}

#[test]
fn mcp_bank_schreibt_ueber_cas_und_gibt_lesbare_metadaten_zurueck() {
    let motor = Arc::new(Puppenmotor::default());
    let original = project();
    motor.antwortet_mit_revision("format=kanonisch", 200, &original.to_string(), "r1");
    let (d, leitung) = dienst_mit_leitung_und_motor(&motor);
    let (answer, error) = rufe(
        &d,
        "sequenzer_projekt",
        json!({"aktion":"bankSichern", "projekt":"Set", "muster":"p0", "name":"Referenz", "erwartet":"r1"}),
    );
    assert!(!error, "{answer}");
    assert_eq!(answer["musterbank"][0]["name"], "Referenz");
    assert_eq!(answer["liveUnveraendert"], true);
    assert!(
        leitung.gesendet().is_empty(),
        "kein Liveauftrag: {:?}",
        leitung.gesendet()
    );
    let calls = motor.rufe.lock().unwrap();
    let puts: Vec<_> = calls
        .iter()
        .filter(|(method, _, _)| method == "PUT")
        .collect();
    assert_eq!(puts.len(), 1);
    assert!(puts[0].1.contains("erwartet=r1") && puts[0].1.contains("sitzung=4711"));
    let body: Value = serde_json::from_str(&puts[0].2).unwrap();
    assert_eq!(body["patterns"], original["patterns"]);
    assert_eq!(body["globalSequencer"], original["globalSequencer"]);
    assert_eq!(
        body["extensions"]["seqPatternBank"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn bank_mehr_als_acht_fassungen_suche_und_favorit_ohne_slotverlust() {
    let mut p = project();
    let original = p.clone();
    for n in 0..12 {
        p = bank::change(
            &p,
            None,
            &json!({"aktion":"bankSichern","muster":"p0","name":format!("Fassung {n}")}),
        )
        .unwrap();
    }
    let all = bank::list(&p, None, &json!({})).unwrap();
    assert_eq!(all["musterbank"].as_array().unwrap().len(), 12);
    let id = all["musterbank"][0]["id"].clone();
    p = bank::change(
        &p,
        None,
        &json!({"aktion":"bankFavorit","bankId":id,"favorit":true}),
    )
    .unwrap();
    let saved = p["extensions"]["seqPatternBank"][0].clone();
    p = bank::change(
        &p,
        None,
        &json!({"aktion":"bankSichern","muster":"p0","name":"Fassung 0"}),
    )
    .unwrap();
    assert_eq!(p["extensions"]["seqPatternBank"][0], saved);
    assert_eq!(
        bank::list(&p, None, &json!({"nurFavoriten":true})).unwrap()["musterbank"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        bank::list(&p, None, &json!({"suche":"FASSUNG 11"})).unwrap()["musterbank"][0]["name"],
        "Fassung 11"
    );
    assert_eq!(p["patterns"], original["patterns"]);
    assert_eq!(p["globalSequencer"], original["globalSequencer"]);
}

#[test]
fn mcp_bank_liest_den_altort_und_schreibt_getrennt_vom_kanalzug() {
    let mut p = bank::change(
        &project(),
        None,
        &json!({"aktion":"bankSichern","muster":"p0","name":"Altbank"}),
    )
    .unwrap();
    let saved = p["extensions"]
        .as_object_mut()
        .unwrap()
        .remove("seqPatternBank")
        .unwrap();
    p["extensions"]["seqArbeitsplatz"] = json!({"kanalzug":{"seqFader":0.75},"musterbank":saved});
    let id = bank::list(&p, None, &json!({})).unwrap()["musterbank"][0]["id"].clone();
    let changed = bank::change(
        &p,
        None,
        &json!({"aktion":"bankFavorit","bankId":id,"favorit":true}),
    )
    .unwrap();
    assert_eq!(
        changed["extensions"]["seqArbeitsplatz"],
        json!({"kanalzug":{"seqFader":0.75}})
    );
    assert_eq!(
        changed["extensions"]["seqPatternBank"][0]["name"],
        "Altbank"
    );
    assert_eq!(changed["extensions"]["seqPatternBank"][0]["favorite"], true);
    assert_eq!(changed["patterns"], p["patterns"]);
}

#[test]
fn bank_laden_hat_neue_noten_und_automations_ids_und_erhaelt_favorit() {
    let p = bank::change(
        &project(),
        None,
        &json!({"aktion":"bankSichern","muster":"p0","name":"Lang"}),
    )
    .unwrap();
    let id = bank::list(&p, None, &json!({})).unwrap()["musterbank"][0]["id"].clone();
    let loaded = bank::change(
        &p,
        None,
        &json!({"aktion":"bankLaden","muster":"p1","bankId":id}),
    )
    .unwrap();
    assert_eq!(loaded["patterns"][0], p["patterns"][0]);
    assert_eq!(loaded["patterns"][1]["length"], p["patterns"][0]["length"]);
    assert_eq!(loaded["patterns"][1]["groove"], p["patterns"][0]["groove"]);
    assert_ne!(loaded["patterns"][1]["notes"][0]["id"], "n0");
    assert_eq!(loaded["automation"].as_array().unwrap().len(), 2);
    assert_ne!(loaded["patterns"][1]["automationIds"][0], "a0");
    assert_eq!(loaded["extensions"], p["extensions"]);
    assert_eq!(loaded["globalSequencer"], p["globalSequencer"]);
    let mut protected = p.clone();
    protected["extensions"]["favoriteProtection"] = json!({"patternIds":["p1"]});
    assert!(
        bank::change(
            &protected,
            None,
            &json!({"aktion":"bankLaden","muster":"p1","bankId":id})
        )
        .unwrap_err()
        .contains("geschützt")
    );
    assert!(
        bank::change(
            &p,
            Some("b"),
            &json!({"aktion":"bankLaden","muster":"p1","bankId":id})
        )
        .is_err()
    );
}

/// Die Bank nimmt den eigenen Klang des Musters und den Schleifenvermerk mit.
#[test]
fn bankfassung_traegt_klang_je_muster_und_fahrtschleifen() {
    let satz =
        |hz: f64| json!({"geraete":{"g":{"spuren":{"bass":{"werte":{"filter.baseHz":hz}}}}}});
    let mut p = project();
    p["extensions"] = json!({
        "musterKlang":{"version":1,"muster":{"p0":satz(190.0),"p1":satz(900.0)}},
        "fahrtschleifen":{"a0":960,"a1":1920}});
    let lade = |p: &Value, id: &Value| {
        bank::change(
            p,
            None,
            &json!({"aktion":"bankLaden","muster":"p1","bankId":id}),
        )
        .unwrap()
    };
    let p = bank::change(
        &p,
        None,
        &json!({"aktion":"bankSichern","muster":"p0","name":"Warm"}),
    )
    .unwrap();
    let eintrag = p["extensions"]["seqPatternBank"][0].clone();
    assert_eq!(eintrag["musterKlang"], satz(190.0));
    assert_eq!(eintrag["fahrtschleifen"], json!({"a0":960}));
    let geladen = lade(&p, &eintrag["id"]);
    assert_eq!(
        geladen["extensions"]["musterKlang"]["muster"],
        json!({"p0":satz(190.0),"p1":satz(190.0)})
    );
    let bahn = geladen["patterns"][1]["automationIds"][0].as_str().unwrap();
    let mut schleifen = json!({"a0":960});
    schleifen[bahn] = json!(960);
    assert_eq!(geladen["extensions"]["fahrtschleifen"], schleifen);
    // Der gemeinsame Klang ist eine ausdrueckliche Angabe; ein Eintrag ohne das Feld ist aelter und laesst den Klang.
    let mut gemeinsam = p.clone();
    gemeinsam["extensions"]["seqPatternBank"][0]["musterKlang"] = Value::Null;
    assert_eq!(
        lade(&gemeinsam, &eintrag["id"])["extensions"]["musterKlang"]["muster"],
        json!({"p0":satz(190.0)})
    );
    let mut alt = p.clone();
    alt["extensions"]["seqPatternBank"][0]
        .as_object_mut()
        .unwrap()
        .remove("musterKlang");
    assert_eq!(
        lade(&alt, &eintrag["id"])["extensions"]["musterKlang"],
        p["extensions"]["musterKlang"]
    );
}

#[test]
fn mcp_verlauf_und_redo_sind_explizit_revidiert_sitzungseigen_und_ohne_liveauftrag() {
    let motor = Arc::new(Puppenmotor::default());
    motor.antwortet_mit_revision("format=kanonisch", 200, &project().to_string(), "r1");
    let (d, leitung) = dienst_mit_leitung_und_motor(&motor);
    for (action, status) in [
        ("verlauf", "ok"),
        ("rueckgaengig", "zurueckgenommen"),
        ("wiederholen", "wiederhergestellt"),
    ] {
        motor.antwortet(
            "format=bearbeitung",
            200,
            &json!({"revision":"r2","rueckgaengig":2,"wiederholen":1,
            "verlauf":[{"nr":1,"marke":"Note gesetzt","art":"noten","zustand":"gilt"}]})
            .to_string(),
        );
        let (answer, error) = rufe(
            &d,
            "sequenzer_projekt",
            json!({"aktion":action,"projekt":"Set","erwartet":"r1"}),
        );
        assert!(!error, "{answer}");
        assert_eq!(answer["revision"], "r2");
        assert_eq!(answer["status"], status);
        assert_eq!(answer["liveUnveraendert"], true);
        assert_eq!(answer["verlauf"][0]["marke"], "Note gesetzt");
    }
    let calls = motor.rufe.lock().unwrap();
    let puts: Vec<_> = calls.iter().filter(|(m, _, _)| m == "PUT").collect();
    assert_eq!(puts.len(), 2);
    for (_, path, _) in &puts {
        assert!(path.contains("sitzung=4711") && path.contains("erwartet=r1"));
    }
    assert_eq!(
        serde_json::from_str::<Value>(&puts[1].2).unwrap()["tat"],
        "wiederholen"
    );
    assert!(
        leitung.gesendet().is_empty(),
        "Verlauf, Zurück und Vor schicken nichts live: {:?}",
        leitung.gesendet()
    );
}

#[test]
fn mcp_archiv_absagen_rechte_fremde_sitzung_cas_und_unbestaetigter_schritt() {
    let motor = Arc::new(Puppenmotor::default());
    let d = dienst_mit(Arc::clone(&motor), rechte_ohne(Recht::Bearbeiten));
    for action in [
        "bankSichern",
        "bankLaden",
        "bankFavorit",
        "rueckgaengig",
        "wiederholen",
    ] {
        assert!(
            rufe(
                &d,
                "sequenzer_projekt",
                json!({"aktion":action,"projekt":"Set"})
            )
            .1
        );
    }
    assert_eq!(motor.rufzahl("GET"), 0);
    let d = dienst_mit(Arc::clone(&motor), alle_rechte());
    assert!(
        rufe(
            &d,
            "sequenzer_projekt",
            json!({"aktion":"wiederholen","projekt":"Set","sitzung":42})
        )
        .1
    );
    assert_eq!(motor.rufzahl("GET"), 0);
    motor.antwortet_mit_revision("format=kanonisch", 200, &project().to_string(), "r1");
    let (answer, error) = rufe(
        &d,
        "sequenzer_projekt",
        json!({"aktion":"wiederholen","projekt":"Set","erwartet":"alt"}),
    );
    assert!(error);
    assert_eq!(answer["status"], "konflikt");
    assert_eq!(motor.rufzahl("PUT"), 0);
    motor.antwortet(
        "format=bearbeitung",
        409,
        r#"{"revision":"r3","code":"objectChanged"}"#,
    );
    let (answer, error) = rufe(
        &d,
        "sequenzer_projekt",
        json!({"aktion":"wiederholen","projekt":"Set"}),
    );
    assert!(error);
    assert_eq!(answer["status"], "konflikt");
    assert_eq!(answer["revision"], "r3");
    motor.antwortet("format=bearbeitung", 200, "{}");
    let (answer, error) = rufe(
        &d,
        "sequenzer_projekt",
        json!({"aktion":"wiederholen","projekt":"Set"}),
    );
    assert!(error);
    assert_eq!(answer["status"], "unbestaetigt");
}
