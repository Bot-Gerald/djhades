use super::*;
use crate::Rechte;
use crate::testhilfe::{Puppenmotor, alle_rechte, dienst_mit, rufe};
use std::sync::Arc;

const KATALOG: &str = include_str!("../../../../../proben/geraete/katalog.json");
const KERBEROS: &str = "geraet:0000aaaa";
const CHARON: &str = "geraet:0000bbbb";

fn note(id: &str, spur: &str, tick: i64, laenge: i64, tonhoehe: i64, staerke: i64) -> Value {
    json!({"id":id,"trackId":spur,"start":{"tick":tick},"duration":{"tick":laenge},"pitch":tonhoehe,
        "velocity":staerke,"releaseVelocity":64,"mode":"gate","ratchet":1,"originalStart":null})
}

fn instrument(id: &str, name: &str, klang: &str, modus: &str) -> Value {
    json!({"id":id,"name":name,"channel":{"gainDb":-6.0},"content":{"kind":"instrument",
        "instrument":{"name":klang,"noteMode":modus,"parameters":{"drum.accentAmount":1.0}}}})
}

/// Kerberos mit Kick und Hat geschlossen, Charon; ein Takt mit einer freien
/// Kicknote, zwei Hats in einem Schritt und Charon mit Halten und Gleiten.
fn projekt() -> Value {
    json!({
        "name": "Set", "editRevision": 3,
        "globalSequencer": {"id":"seq","trackIds":["tk","th","tb"],
            "state":{"patternIds":["p1"],"selectedPatternId":"p1"}},
        "tracks": [instrument("tk","Kick","drumkick","oneShot"), instrument("th","Hat geschlossen","drumhat","oneShot"),
            instrument("tb","Charon","acidladder","gate")],
        "extensions": {"beatgeraete": {"version":1,"liste":[
            {"id":KERBEROS,"art":"analogdrums","name":"Kerberos","besitzer":"global",
             "rollen":[{"rolle":"kick","spur":"tk"},{"rolle":"hatClosed","spur":"th"}],
             "preset":{"quelle":"werk","kennung":"kerberos-grund","geaendert":false}},
            {"id":CHARON,"art":"acidbass","name":"Charon","besitzer":"global",
             "rollen":[{"rolle":"bass","spur":"tb"}],
             "preset":{"quelle":"werk","kennung":"charon-grund","geaendert":false}}]}},
        "patterns": [{"id":"p1","name":"Muster 1","ownerId":"seq","length":{"tick":3840},"notes":[
            note("k1","tk",0,240,36,127), note("k2","tk",960,240,36,100), note("k3","tk",1920,240,36,100),
            note("k4","tk",2880,240,36,100), note("kfrei","tk",100,240,36,90),
            note("h1","th",720,240,36,100), note("h2","th",720,120,36,80),
            note("c1","tb",0,360,41,127), note("c2","tb",480,300,53,100), note("c3","tb",720,120,44,100)
        ]}]
    })
}

fn motor_mit(dokument: &Value, revision: &str) -> Arc<Puppenmotor> {
    let motor = Arc::new(Puppenmotor::default());
    motor.antwortet("/beatgeraete", 200, KATALOG);
    motor.antwortet_mit_revision("format=kanonisch", 200, &dokument.to_string(), revision);
    motor.antwortet(
        "format=bearbeitung",
        200,
        r#"{"revision":"r2","bearbeitung":"gemerkt","rueckgaengig":1,"schritt":"Noten geaendert"}"#,
    );
    motor
}

/// Der letzte geschriebene Rumpf an `format=bearbeitung`.
fn letzte_tat(motor: &Puppenmotor) -> Value {
    let rufe = motor.rufe.lock().unwrap();
    let (_, _, rumpf) = rufe
        .iter()
        .rev()
        .find(|(m, p, _)| m == "PUT" && p.contains("format=bearbeitung"))
        .expect("eine Tat");
    serde_json::from_str(rumpf).unwrap()
}

/// Was die Engine mit `notenAendern` täte: `weg` heraus, `setzen` hinein.
fn wende_an(dokument: &mut Value, tat: &Value) {
    assert_eq!(tat["tat"], "notenAendern");
    assert_eq!(tat["geltung"], "quelle");
    let noten = dokument["patterns"][0]["notes"].as_array_mut().unwrap();
    let weg: Vec<&str> = tat["weg"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    noten.retain(|n| !weg.contains(&n["id"].as_str().unwrap()));
    noten.extend(tat["setzen"].as_array().unwrap().iter().cloned());
}

fn geraet<'a>(antwort: &'a Value, id: &str) -> &'a Value {
    antwort["geraete"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["id"] == id)
        .unwrap()
}

#[test]
fn lesen_zeigt_trommel_und_charon_als_schrittzeilen() {
    let d = dienst_mit(motor_mit(&projekt(), "r1"), Rechte::vorgabe());
    let (r, fehler) = rufe(&d, "beatgeraet", json!({"aktion":"lesen","projekt":"Set"}));
    assert!(!fehler, "{r}");
    assert_eq!(r["revision"], "r1");
    assert_eq!(r["muster"]["schritte"], 16);
    let k = geraet(&r, KERBEROS);
    assert_eq!(k["zeilen"]["kick"], "X...x...x...x...");
    assert_eq!(k["zeilen"]["hatClosed"], "...#............");
    assert_eq!(k["rollen"][0]["frei"], 1, "die Kick bei Tick 100 ist frei");
    assert_eq!(k["rollen"][1]["frei"], 2, "zwei Hats in einem Schritt");
    assert!(k["hinweisFrei"].is_string());
    let c = geraet(&r, CHARON);
    assert_eq!(c["zeilen"]["ton"], "F2 - F3 Gis2 . . . . . . . . . . . .");
    assert_eq!(c["zeilen"]["akzent"], "X...............");
    assert_eq!(c["zeilen"]["gleiten"], "..x.............");
}

#[test]
fn schrittzeilen_lesen_schreiben_lesen_gleich() {
    let mut dokument = projekt();
    let motor = motor_mit(&dokument, "r1");
    let d = dienst_mit(Arc::clone(&motor), alle_rechte());
    let (gelesen, _) = rufe(&d, "beatgeraet", json!({"aktion":"lesen","projekt":"Set"}));
    // Dieselben Zeilen zurück: nichts zu schreiben.
    for id in [KERBEROS, CHARON] {
        let (r, fehler) = rufe(
            &d,
            "beatgeraet",
            json!({"aktion":"schritte","projekt":"Set","erwartet":"r1","geraet":id,
                "zeilen":geraet(&gelesen, id)["zeilen"]}),
        );
        assert!(!fehler, "{r}");
        assert_eq!(r["status"], "unveraendert");
    }
    assert_eq!(motor.rufzahl("PUT"), 0);

    // Trommel: neue Zeilen, # bleibt stehen.
    let trommel = json!({"kick":"X...x...x...xx.X","hatClosed":"x..# x... x... x..."});
    let (r, fehler) = rufe(
        &d,
        "beatgeraet",
        json!({"aktion":"schritte","projekt":"Set","erwartet":"r1","geraet":KERBEROS,"zeilen":trommel}),
    );
    assert!(!fehler, "{r}");
    assert_eq!(r["status"], "geschrieben");
    assert_eq!(motor.rufzahl("PUT"), 1, "eine Tat für beide Rollen");
    wende_an(&mut dokument, &letzte_tat(&motor));

    let charon = json!({"ton":"F2 F2 F3 - Gis2 F2 C3 Dis2 F2 . Dis3 C3 F2 Gis2 C2 F2",
        "akzent":"X....X..X....X..","gleiten":".x...x....x...x."});
    motor.antwortet_mit_revision("format=kanonisch", 200, &dokument.to_string(), "r2");
    let (r, fehler) = rufe(
        &d,
        "beatgeraet",
        json!({"aktion":"schritte","projekt":"Set","erwartet":"r2","geraet":CHARON,"zeilen":charon}),
    );
    assert!(!fehler, "{r}");
    let tat = letzte_tat(&motor);
    let laengen: Vec<i64> = tat["setzen"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["duration"]["tick"].as_i64().unwrap())
        .collect();
    // Gleiten 240 + 60, Halten 240 + 120, sonst das Gate 120.
    assert_eq!(&laengen[..4], &[120, 300, 360, 120]);
    wende_an(&mut dokument, &tat);

    motor.antwortet_mit_revision("format=kanonisch", 200, &dokument.to_string(), "r3");
    let (wieder, fehler) = rufe(&d, "beatgeraet", json!({"aktion":"lesen","projekt":"Set"}));
    assert!(!fehler, "{wieder}");
    let k = geraet(&wieder, KERBEROS);
    assert_eq!(k["zeilen"]["kick"], "X...x...x...xx.X");
    assert_eq!(k["zeilen"]["hatClosed"], "x..#x...x...x...");
    assert_eq!(k["rollen"][0]["frei"], 1, "die freie Kick bleibt");
    assert_eq!(geraet(&wieder, CHARON)["zeilen"], charon);
    // Und noch einmal geschrieben ist es dasselbe: nichts zu tun.
    let puts = motor.rufzahl("PUT");
    let (r, _) = rufe(
        &d,
        "beatgeraet",
        json!({"aktion":"schritte","projekt":"Set","erwartet":"r3","geraet":CHARON,"zeilen":charon}),
    );
    assert_eq!(r["status"], "unveraendert");
    assert_eq!(motor.rufzahl("PUT"), puts);
}

#[test]
fn charonregeln_weisen_mit_satz_ab_und_schreiben_nichts() {
    let motor = motor_mit(&projekt(), "r1");
    let d = dienst_mit(Arc::clone(&motor), alle_rechte());
    let leer = ". . . . . . . . . . . . . . .";
    for (ton, gleiten, wort) in [
        (format!("{leer} F2"), "...............x", "Musterende"),
        (format!("F2 {leer}"), "x...............", "Pause"),
        (format!("- {leer}"), "................", "hält nur"),
        (format!("C5 {leer}"), "................", "C1 bis C4"),
        (format!("Fes2 {leer}"), "................", "kein Tonname"),
        (". . F2".to_string(), "................", "Schritte"),
    ] {
        let (r, fehler) = rufe(
            &d,
            "beatgeraet",
            json!({"aktion":"schritte","projekt":"Set","erwartet":"r1","geraet":CHARON,
                "zeilen":{"ton":ton,"gleiten":gleiten}}),
        );
        assert!(fehler, "{ton}: {r}");
        let text = rufe_text(
            &d,
            json!({"aktion":"schritte","projekt":"Set","erwartet":"r1","geraet":CHARON,
            "zeilen":{"ton":ton,"gleiten":gleiten}}),
        );
        assert!(text.contains(wort), "{ton}: {text}");
    }
    assert_eq!(motor.rufzahl("PUT"), 0);
}

fn rufe_text(d: &Dienst, args: Value) -> String {
    crate::testhilfe::rufe_text(d, "beatgeraet", args)
}

#[test]
fn tonnamen_hin_und_zurueck() {
    for t in 24..=60 {
        assert_eq!(tonhoehe_aus(&tonname(t)), Some(t), "{}", tonname(t));
    }
    assert_eq!(tonname(36), "C2");
    assert_eq!(tonname(44), "Gis2");
    assert_eq!(tonhoehe_aus("gis2"), Some(44));
}

#[test]
fn entfernen_samt_spuren_nur_ueber_ueberschreiben() {
    let motor = motor_mit(&projekt(), "r1");
    let d = dienst_mit(Arc::clone(&motor), alle_rechte());
    for args in [
        json!({"aktion":"entfernen","projekt":"Set","erwartet":"r1","geraet":CHARON}),
        json!({"aktion":"entfernen","projekt":"Set","erwartet":"r1","geraet":CHARON,"spurenBehalten":false}),
    ] {
        let (r, fehler) = rufe(&d, "beatgeraet", args);
        assert!(fehler, "{r}");
        assert_eq!(r["status"], "ueberschreiben_noetig");
    }
    assert_eq!(motor.rufzahl("PUT"), 0, "abgewiesen, nichts geschrieben");
    // Kontrolle: mit Spuren behalten geht es hier.
    let (r, fehler) = rufe(
        &d,
        "beatgeraet",
        json!({"aktion":"entfernen","projekt":"Set","erwartet":"r1","geraet":CHARON,"spurenBehalten":true}),
    );
    assert!(!fehler, "{r}");
    assert_eq!(letzte_tat(&motor)["spurenBehalten"], true);
    let (r, fehler) = rufe(
        &d,
        "ueberschreiben",
        json!({"aktion":"beatgeraetEntfernen","projekt":"Set","erwartet":"r1","geraet":CHARON}),
    );
    assert!(!fehler, "{r}");
    let tat = letzte_tat(&motor);
    assert_eq!(tat["tat"], "geraetEntfernen");
    assert_eq!(tat["spurenBehalten"], false);
    assert_eq!(r["vorher"]["spuren"], json!(["Charon"]));
    assert_eq!(r["vorher"]["noten"], 3);
    // Ein veralteter Stand schreibt nichts.
    let puts = motor.rufzahl("PUT");
    let (r, fehler) = rufe(
        &d,
        "ueberschreiben",
        json!({"aktion":"beatgeraetEntfernen","projekt":"Set","erwartet":"alt","geraet":CHARON}),
    );
    assert!(fehler, "{r}");
    assert_eq!(motor.rufzahl("PUT"), puts);
    // Das Schema von ueberschreiben nennt die Aktion.
    let liste = d.tools_list();
    let ueber = liste["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["name"] == "ueberschreiben")
        .unwrap();
    assert!(
        ueber["inputSchema"]["properties"]["aktion"]["enum"]
            .as_array()
            .unwrap()
            .contains(&json!("beatgeraetEntfernen"))
    );
}

/// Jede Geräteart des Katalogs steht in der Auswahl `art`.
#[test]
fn jede_geraeteart_des_katalogs_ist_anlegbar() {
    let arten = |liste: &Value, feld: Option<&str>| -> Vec<String> {
        let mut namen: Vec<String> = liste
            .as_array()
            .unwrap()
            .iter()
            .map(|a| feld.map_or(a, |f| &a[f]).as_str().unwrap().to_owned())
            .collect();
        namen.sort();
        namen
    };
    let katalog: Value = serde_json::from_str(KATALOG).unwrap();
    assert_eq!(
        arten(&katalog["geraetearten"], Some("art")),
        arten(&schema()["properties"]["art"]["enum"], None)
    );
}

#[test]
fn rechte_taten_und_grenzen() {
    assert_eq!(recht(&json!({"aktion":"katalog"})), Recht::Lesen);
    assert_eq!(recht(&json!({"aktion":"lesen"})), Recht::Lesen);
    for a in [
        "anlegen",
        "werte",
        "preset",
        "schritte",
        "aufnahme",
        "entfernen",
    ] {
        assert_eq!(recht(&json!({"aktion":a})), Recht::Bearbeiten, "{a}");
    }
    let motor = motor_mit(&projekt(), "r1");
    let nur_lesen = dienst_mit(Arc::clone(&motor), Rechte::vorgabe());
    let (_, fehler) = rufe(
        &nur_lesen,
        "beatgeraet",
        json!({"aktion":"anlegen","projekt":"Set","erwartet":"r1","art":"acidbass"}),
    );
    assert!(fehler);
    assert_eq!(motor.rufzahl("PUT"), 0);

    let d = dienst_mit(Arc::clone(&motor), alle_rechte());
    let (r, fehler) = rufe(
        &d,
        "beatgeraet",
        json!({"aktion":"anlegen","projekt":"Set","erwartet":"r1","art":"acidbass","name":"Säure"}),
    );
    assert!(!fehler, "{r}");
    let tat = letzte_tat(&motor);
    assert_eq!(
        tat,
        json!({"tat":"geraetAnlegen","besitzer":"global","art":"acidbass","name":"Säure"})
    );
    let (r, fehler) = rufe(
        &d,
        "beatgeraet",
        json!({"aktion":"werte","projekt":"Set","erwartet":"r1","geraet":CHARON,
            "werte":{"bass":{"filter.resonance":0.5}},"pegelDb":{"bass":-3}}),
    );
    assert!(!fehler, "{r}");
    assert_eq!(letzte_tat(&motor)["tat"], "geraetWerte");
    assert_eq!(letzte_tat(&motor)["pegelDb"]["bass"], -3);
    let (r, fehler) = rufe(
        &d,
        "beatgeraet",
        json!({"aktion":"preset","projekt":"Set","erwartet":"r1","geraet":KERBEROS,"kennung":"kerberos-grund"}),
    );
    assert!(!fehler, "{r}");
    assert_eq!(letzte_tat(&motor)["quelle"], "werk");
    let puts = motor.rufzahl("PUT");
    let (_, fehler) = rufe(
        &d,
        "beatgeraet",
        json!({"aktion":"werte","projekt":"Set","erwartet":"r1","geraet":CHARON,"pegelDb":{"bass":2}}),
    );
    assert!(fehler, "über 0 dB nicht");
    let (_, fehler) = rufe(
        &d,
        "beatgeraet",
        json!({"aktion":"werte","projekt":"Set","erwartet":"r1","geraet":CHARON,"vorlage":"x"}),
    );
    assert!(fehler, "unbekanntes Feld");
    assert_eq!(motor.rufzahl("PUT"), puts);
    // Eine Absage der Engine kommt als Satz zurück.
    motor.antwortet(
        "format=bearbeitung",
        422,
        r#"{"code":"notApplicable","message":"Das Preset „x“ gehört nicht zu Charon."}"#,
    );
    let text = rufe_text(
        &d,
        json!({"aktion":"preset","projekt":"Set","erwartet":"r1","geraet":CHARON,"kennung":"x"}),
    );
    assert!(text.contains("gehört nicht zu Charon"), "{text}");
}

#[test]
fn katalog_kurz_und_je_art() {
    let d = dienst_mit(motor_mit(&projekt(), "r1"), Rechte::vorgabe());
    let (r, fehler) = rufe(&d, "beatgeraet", json!({"aktion":"katalog"}));
    assert!(!fehler, "{r}");
    // Jede Art des Katalogs steht in der Übersicht; ihre Zahl führt der Katalogvertrag.
    let alle: Value = serde_json::from_str(KATALOG).unwrap();
    assert_eq!(
        r["geraetearten"].as_array().unwrap().len(),
        alle["geraetearten"].as_array().unwrap().len()
    );
    assert_eq!(r["regeln"]["akzentAb"], 120);
    assert!(r["klangarten"].is_null(), "ohne art nur die Übersicht");
    let (r, _) = rufe(
        &d,
        "beatgeraet",
        json!({"aktion":"katalog","art":"acidbass"}),
    );
    assert_eq!(r["klangarten"].as_array().unwrap().len(), 1);
    assert_eq!(r["klangarten"][0]["name"], "acidladder");
    // Lethe erscheint mit seiner einen Rolle und der ganzen Tafel.
    let (r, _) = rufe(
        &d,
        "beatgeraet",
        json!({"aktion":"katalog","art":"monosynth"}),
    );
    assert_eq!(r["geraetearten"][0]["anzeigename"], "Lethe");
    assert_eq!(r["klangarten"][0]["name"], "monoota");
    // 47 Regler, darunter Dynamik, Startphase und Steilheit, die eigene Filterhülle, der LFO im Takt, Riss,
    // Schwarm, Rückführung, „Bass halten“, Alter und Nachfedern.
    assert_eq!(
        r["klangarten"][0]["parameter"].as_array().unwrap().len(),
        47
    );
    let katalog: Value = serde_json::from_str(KATALOG).unwrap();
    assert_eq!(
        tonrolle(art_def(&katalog, "monosynth")),
        Some("synth"),
        "die Tonrolle steht im Katalog"
    );
    assert_eq!(tonrolle(art_def(&katalog, "acidbass")), Some("bass"));
    assert_eq!(tonrolle(art_def(&katalog, "analogdrums")), None);
}

/// Kontrolle zur Rundreise: Mit einer falschen Gleitüberlappung im Katalog (0
/// statt 60 Ticks) liest sich das geschriebene Gleiten nicht wieder als Gleiten.
/// Die Rundreise prüft also die Notenlänge, nicht nur die Zeichen.
#[test]
fn gegenprobe_falsche_gleitueberlappung_bricht_die_rundreise() {
    let mut katalog: Value = serde_json::from_str(KATALOG).unwrap();
    katalog["gleitenUeberlappungTicks"] = json!(0);
    let mut dokument = projekt();
    let geraet_eintrag = dokument["extensions"]["beatgeraete"]["liste"][1].clone();
    let zeilen = json!({"ton":"F2 F2 . . . . . . . . . . . . . .","gleiten":"x..............."});
    let m = dokument["patterns"][0].clone();
    let mut n = 0;
    let (weg, setzen) = schritte_tat(&dokument, &katalog, &geraet_eintrag, &m, &zeilen, || {
        n += 1;
        format!("note:neu-{n}")
    })
    .unwrap()
    .expect("eine Tat");
    wende_an(
        &mut dokument,
        &json!({"tat":"notenAendern","geltung":"quelle","weg":weg,"setzen":setzen}),
    );
    let gelesen = geraet_lesen(
        &dokument,
        &katalog,
        &geraet_eintrag,
        &dokument["patterns"][0],
    );
    assert_ne!(gelesen["zeilen"]["gleiten"], "x...............");
    // Mit dem Katalog der Engine bleibt das Gleiten stehen.
    let richtig: Value = serde_json::from_str(KATALOG).unwrap();
    let mut dokument = projekt();
    let (weg, setzen) = schritte_tat(&dokument, &richtig, &geraet_eintrag, &m, &zeilen, || {
        n += 1;
        format!("note:neu-{n}")
    })
    .unwrap()
    .unwrap();
    wende_an(
        &mut dokument,
        &json!({"tat":"notenAendern","geltung":"quelle","weg":weg,"setzen":setzen}),
    );
    let gelesen = geraet_lesen(
        &dokument,
        &richtig,
        &geraet_eintrag,
        &dokument["patterns"][0],
    );
    assert_eq!(gelesen["zeilen"]["gleiten"], "x...............");
}

/// Ein eigenes Preset, ein unbekanntes Werkspreset und kein Preset bleiben, wie sie sind. Die frühere
/// Kennung steht nur hier.
#[test]
fn eine_fruehere_presetkennung_liest_sich_als_die_heutige() {
    let katalog: Value = serde_json::from_str(KATALOG).unwrap();
    let charon = art_def(&katalog, "acidbass");
    assert!(charon.is_some(), "Charon fehlt im Katalog");
    let alt = json!({"quelle":"werk","kennung":"charon-teufel","geaendert":true});
    assert_eq!(
        preset_heute(charon, &alt),
        json!({"quelle":"werk","kennung":"charon-wild","geaendert":true})
    );
    for bleibt in [
        json!({"quelle":"eigen","kennung":"charon-teufel"}),
        json!({"quelle":"werk","kennung":"charon-unbekannt"}),
        json!({"quelle":"werk","kennung":"charon-wild","geaendert":false}),
        Value::Null,
    ] {
        assert_eq!(preset_heute(charon, &bleibt), bleibt);
    }
}

/// `lesen` kennt `muster` weiter, `entfernen` nicht.
#[test]
fn werte_und_preset_reichen_muster_durch() {
    let motor = motor_mit(&projekt(), "r1");
    let d = dienst_mit(Arc::clone(&motor), alle_rechte());
    let (r, fehler) = rufe(
        &d,
        "beatgeraet",
        json!({"aktion":"werte","projekt":"Set","erwartet":"r1","geraet":CHARON,"muster":"m2",
            "werte":{"bass":{"filter.baseHz":2000}}}),
    );
    assert!(!fehler, "{r}");
    assert_eq!(letzte_tat(&motor)["muster"], "m2");
    let (r, fehler) = rufe(
        &d,
        "beatgeraet",
        json!({"aktion":"preset","projekt":"Set","erwartet":"r1","geraet":CHARON,"muster":"m2","kennung":"charon-grund"}),
    );
    assert!(!fehler, "{r}");
    assert_eq!(letzte_tat(&motor)["muster"], "m2");
    assert_eq!(letzte_tat(&motor)["tat"], "geraetPreset");
    let (r, fehler) = rufe(
        &d,
        "beatgeraet",
        json!({"aktion":"werte","projekt":"Set","erwartet":"r1","geraet":CHARON,"werte":{"bass":{"filter.baseHz":300}}}),
    );
    assert!(!fehler, "{r}");
    assert!(
        letzte_tat(&motor).get("muster").is_none(),
        "ohne muster der Grundklang"
    );
    let puts = motor.rufzahl("PUT");
    let (_, fehler) = rufe(
        &d,
        "beatgeraet",
        json!({"aktion":"entfernen","projekt":"Set","erwartet":"r1","geraet":CHARON,"muster":"m2","spurenBehalten":true}),
    );
    assert!(fehler, "entfernen kennt muster nicht");
    assert_eq!(motor.rufzahl("PUT"), puts);
}

/// Die Säurespur über MCP: `anlegen` mit `vorlage` schickt genau eine Tat `geraetAnlegen` mit derselben Kennung an
/// die Engine — ein Rückgängig-Schritt, dieselbe Tat wie der Knopf im Studio. Kontrollen: Eine unbekannte Vorlage
/// weist der Adapter ab, und `vorlage` gehört nur zu `anlegen`; beide Male geht nichts hinaus.
#[test]
fn die_saeurespur_ist_eine_tat_mit_vorlage() {
    let motor = motor_mit(&projekt(), "r1");
    let d = dienst_mit(Arc::clone(&motor), alle_rechte());
    let (r, fehler) = rufe(
        &d,
        "beatgeraet",
        json!({"aktion":"anlegen","projekt":"Set","erwartet":"r1","art":"acidbass","vorlage":"saeurespur"}),
    );
    assert!(!fehler, "{r}");
    assert_eq!(
        letzte_tat(&motor),
        json!({"tat":"geraetAnlegen","besitzer":"global","art":"acidbass","vorlage":"saeurespur"})
    );
    // Das breite Pad geht denselben Weg.
    let (r, fehler) = rufe(
        &d,
        "beatgeraet",
        json!({"aktion":"anlegen","projekt":"Set","erwartet":"r1","art":"supersaw","vorlage":"breitespad"}),
    );
    assert!(!fehler, "{r}");
    assert_eq!(
        letzte_tat(&motor),
        json!({"tat":"geraetAnlegen","besitzer":"global","art":"supersaw","vorlage":"breitespad"})
    );
    // Die Gitarrenwand ebenso.
    let (r, fehler) = rufe(
        &d,
        "beatgeraet",
        json!({"aktion":"anlegen","projekt":"Set","erwartet":"r1","art":"guitar","vorlage":"gitarrenwand"}),
    );
    assert!(!fehler, "{r}");
    assert_eq!(
        letzte_tat(&motor),
        json!({"tat":"geraetAnlegen","besitzer":"global","art":"guitar","vorlage":"gitarrenwand"})
    );
    let puts = motor.rufzahl("PUT");
    let (_, fehler) = rufe(
        &d,
        "beatgeraet",
        json!({"aktion":"anlegen","projekt":"Set","erwartet":"r1","art":"acidbass","vorlage":"gibtsnicht"}),
    );
    assert!(fehler, "unbekannte Vorlage");
    let (_, fehler) = rufe(
        &d,
        "beatgeraet",
        json!({"aktion":"preset","projekt":"Set","erwartet":"r1","geraet":CHARON,
            "kennung":"charon-club-mitte","vorlage":"saeurespur"}),
    );
    assert!(fehler, "vorlage gehört nur zu anlegen");
    assert_eq!(motor.rufzahl("PUT"), puts, "keine Absage ging hinaus");
}

const KOKYTOS: &str = "geraet:0000cccc";
const RUF: &str = "D:/Aufnahmen/ruf.wav";

/// Das Probeprojekt mit einem Kokytos; geladen liest er 0,5 bis 1,5 s einer Datei von zwei Sekunden in zwei Schnipseln,
/// der zweite beginnt 1,5 ms vor dem Schlag bei 0,75 s.
fn mit_kokytos(geladen: bool) -> Value {
    let mut d = projekt();
    let mut spur = instrument("tk2", "Kokytos", "slicepoly", "gate");
    let i = &mut spur["content"]["instrument"];
    i["parameters"] = json!({"slice.mode":0.0});
    if geladen {
        i["sampleSourceId"] = json!("quelle:1");
        i["parameters"]["sampleAusschnitt"] =
            json!({"abtastrate":48000,"anfang":24000,"laenge":48000});
        i["parameters"]["schnipsel"] = json!([0, 11_928]);
        d["sources"] = json!([{"id":"quelle:1","name":"ruf.wav","location":RUF,
            "format":{"sampleRate":48000,"channels":1,"frames":96000}}]);
    }
    d["tracks"].as_array_mut().unwrap().push(spur);
    d["globalSequencer"]["trackIds"]
        .as_array_mut()
        .unwrap()
        .push(json!("tk2"));
    d["extensions"]["beatgeraete"]["liste"]
        .as_array_mut()
        .unwrap()
        .push(
            json!({"id":KOKYTOS,"art":"slicer","name":"Kokytos","besitzer":"global",
            "rollen":[{"rolle":"schnipsel","spur":"tk2"}],
            "preset":{"quelle":"werk","kennung":"kokytos-tasten","geaendert":false}}),
        );
    d
}

fn aufnahme(felder: Value) -> Value {
    let mut args = json!({"aktion":"aufnahme","projekt":"Set","erwartet":"r1","geraet":KOKYTOS});
    for (k, w) in felder.as_object().unwrap() {
        args[k.as_str()] = w.clone();
    }
    args
}

/// Der letzte Ruf an die Einsatzsuche, oder keiner.
fn letzte_suche(motor: &Puppenmotor) -> Option<String> {
    let rufe = motor.rufe.lock().unwrap();
    rufe.iter()
        .rev()
        .find(|(_, p, _)| p.starts_with("/schnitt-slices"))
        .map(|(_, p, _)| p.clone())
}

#[test]
fn aufnahme_laedt_und_teilt_in_einer_tat() {
    let motor = motor_mit(&mit_kokytos(false), "r1");
    motor.antwortet(
        "/schnitt-slices",
        200,
        r#"{"abtastrate":48000,"quellenFassung":"f1","einsaetze":[0.5,1.0]}"#,
    );
    motor.antwortet(
        "format=bearbeitung",
        200,
        r#"{"revision":"r2","bearbeitung":"gemerkt","spur":"tk2","hinweise":[],"material":{
            "quelle":{"id":"q","name":"ruf.wav","pfad":"D:/Aufnahmen/ruf.wav","rate":48000,"kanaele":1,"frames":96000},
            "ausschnitt":null,"schnipsel":[0,23928,47928]}}"#,
    );
    let d = dienst_mit(Arc::clone(&motor), alle_rechte());
    let (r, fehler) = rufe(&d, "beatgeraet", aufnahme(json!({"pfad":RUF})));
    assert!(!fehler, "{r}");
    assert_eq!(
        letzte_tat(&motor),
        json!({"tat":"geraetMaterial","geraet":KOKYTOS,"quelle":{"pfad":RUF},"einsaetze":[0.5,1.0]})
    );
    assert!(!letzte_suche(&motor).unwrap().contains("von_s"));
    assert_eq!(r["aufnahme"]["schlaegeS"], json!([0.5, 1.0]));
    assert_eq!(r["aufnahme"]["schnipsel"], 3);
    assert_eq!(r["aufnahme"]["bisS"], 2.0);
    assert!(
        r["aufnahme"]["tasten"]
            .as_str()
            .unwrap()
            .contains("D2 (38)")
    );

    let (r, fehler) = rufe(
        &d,
        "beatgeraet",
        aufnahme(json!({"pfad":RUF,"vonS":0.5,"bisS":1.5,"teile":4})),
    );
    assert!(!fehler, "{r}");
    assert_eq!(
        letzte_tat(&motor),
        json!({"tat":"geraetMaterial","geraet":KOKYTOS,"quelle":{"pfad":RUF},
            "ausschnitt":{"anfang":24000,"laenge":48000},"teile":4})
    );
    assert!(
        letzte_suche(&motor)
            .unwrap()
            .ends_with("&von_s=0.5&bis_s=1.5")
    );
}

/// Was `lesen` zeigt, ergibt zurückgeschrieben dieselben Grenzen; ohne `pfad` gelten Datei und Fenster des Projekts.
#[test]
fn aufnahme_lesen_und_neu_teilen_ohne_pfad() {
    let motor = motor_mit(&mit_kokytos(true), "r1");
    motor.antwortet(
        "/schnitt-slices",
        200,
        r#"{"abtastrate":48000,"quellenFassung":"f1","einsaetze":[]}"#,
    );
    let d = dienst_mit(Arc::clone(&motor), alle_rechte());
    let (r, fehler) = rufe(&d, "beatgeraet", json!({"aktion":"lesen","projekt":"Set"}));
    assert!(!fehler, "{r}");
    let rolle = &geraet(&r, KOKYTOS)["rollen"][0];
    assert_eq!(rolle["werte"], json!({"slice.mode":0.0}));
    let a = &rolle["aufnahme"];
    assert_eq!((&a["vonS"], &a["bisS"]), (&json!(0.5), &json!(1.5)));
    assert_eq!(
        (&a["schnipsel"], &a["schlaegeS"]),
        (&json!(2), &json!([0.75]))
    );
    assert!(geraet(&r, CHARON)["rollen"][0].get("aufnahme").is_none());

    let (r, fehler) = rufe(
        &d,
        "beatgeraet",
        aufnahme(json!({"schlaegeS":a["schlaegeS"]})),
    );
    assert!(!fehler, "{r}");
    assert_eq!(
        letzte_tat(&motor),
        json!({"tat":"geraetMaterial","geraet":KOKYTOS,"einsaetze":[0.75]})
    );
    let (r, fehler) = rufe(&d, "beatgeraet", aufnahme(json!({"bisS":1.25})));
    assert!(!fehler, "{r}");
    assert_eq!(
        letzte_tat(&motor),
        json!({"tat":"geraetMaterial","geraet":KOKYTOS,"ausschnitt":{"anfang":24000,"laenge":36000}})
    );
    assert_eq!(letzte_suche(&motor), None, "die Rate steht im Projekt");
    let (r, fehler) = rufe(&d, "beatgeraet", aufnahme(json!({"empfindlichkeit":0.8})));
    assert!(!fehler, "{r}");
    assert!(
        letzte_suche(&motor)
            .unwrap()
            .ends_with("&empfindlichkeit=0.8&von_s=0.5&bis_s=1.5")
    );
    assert!(r["hinweisEinsaetze"].is_string(), "{r}");
    let (r, fehler) = rufe(&d, "beatgeraet", aufnahme(json!({"leeren":true})));
    assert!(!fehler, "{r}");
    assert_eq!(
        letzte_tat(&motor),
        json!({"tat":"geraetMaterial","geraet":KOKYTOS,"quelle":null})
    );
}

#[test]
fn aufnahme_sagt_ab_bevor_etwas_hinausgeht() {
    let motor = motor_mit(&mit_kokytos(true), "r1");
    let d = dienst_mit(Arc::clone(&motor), alle_rechte());
    for (felder, wort) in [
        (json!({}), "braucht"),
        (json!({"teile":4,"schlaegeS":[0.5]}), "nur eines"),
        (json!({"teile":65}), "1 bis 64"),
        (json!({"empfindlichkeit":1.5}), "zwischen 0 und 1"),
        (json!({"schlaegeS":["a"]}), "Sekunden"),
        (json!({"leeren":true,"pfad":RUF}), "nicht mit pfad"),
        (json!({"vonS":1.0,"bisS":0.5}), "leer"),
    ] {
        let text = rufe_text(&d, aufnahme(felder.clone()));
        assert!(text.contains(wort), "{felder}: {text}");
    }
    let mut fremd = aufnahme(json!({"teile":4}));
    fremd["erwartet"] = json!("r0");
    assert!(rufe_text(&d, fremd).contains("geändert"));
    let leer = motor_mit(&mit_kokytos(false), "r1");
    let ohne = dienst_mit(Arc::clone(&leer), alle_rechte());
    let text = rufe_text(&ohne, aufnahme(json!({"teile":4})));
    assert!(text.contains("keine Aufnahme"), "{text}");
    assert_eq!(motor.rufzahl("PUT") + leer.rufzahl("PUT"), 0);
}
