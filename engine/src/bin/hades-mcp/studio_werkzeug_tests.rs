//! Der Agent am offenen Stück.

use std::sync::{Arc, Mutex};

use super::*;
use crate::Rechte;
use crate::http::{Antwort, Motor, MotorErgebnis};
use crate::studio_muster::tests::stueck;
use crate::testhilfe::{
    Puppenleitung, alle_rechte, bild_mit, dienst_mit_motor, rechte_ohne, rufe, rufe_text,
    sequenzer_leer,
};

/// Eine Engine in Klein: Sie kennt das offene Stück, führt seine Revision und prüft sie beim Schreiben.
struct Engine {
    z: Mutex<Lage>,
}

struct Lage {
    fenster: Value,
    dokument: Value,
    revision: u32,
    dazwischen: u32,
    quittung: Value,
    puts: Vec<(String, Value)>,
}

impl Engine {
    fn neu(takte: Option<(i64, i64)>) -> Arc<Self> {
        let mut sicht = json!({"sitzung":7,"folge":3,"adresse":"global","sichtbar":true,"frisch":true,"projekt":"Set","revision":"r1",
            "muster":"m1","spur":"bass","entwurf":false,"arbeitsbereich":"sequenzer"});
        if let Some((von, bis)) = takte {
            sicht["takte"] = json!({"vonTick":von,"bisTick":bis});
        }
        let bindung =
            json!({"aktiv":true,"spielend":true,"projekt":"Set","muster":"m1","folgen":true});
        Arc::new(Self {
            z: Mutex::new(Lage {
                fenster: json!({"adresse":"global","ui":[sicht],"live":{"bindung":bindung}}),
                dokument: stueck(),
                revision: 1,
                dazwischen: 0,
                quittung: json!({"schritt":"Bass dichter","marke":"Agent: Bass dichter","bearbeitung":"gemerkt"}),
                puts: Vec::new(),
            }),
        })
    }

    fn stelle(&self, f: impl FnOnce(&mut Lage)) {
        f(&mut self.z.lock().unwrap());
    }

    fn puts(&self) -> Vec<(String, Value)> {
        self.z.lock().unwrap().puts.clone()
    }
}

impl Motor for Engine {
    fn hole(&self, pfad: &str) -> MotorErgebnis {
        let z = self.z.lock().unwrap();
        let rumpf = if pfad.starts_with("/seq-kontext?nurFenster=true") {
            z.fenster.to_string()
        } else if pfad.contains("format=kanonisch") {
            z.dokument.to_string()
        } else {
            return Ok(Antwort {
                status: 404,
                ..Antwort::default()
            });
        };
        Ok(Antwort {
            status: 200,
            rumpf,
            revision: Some(format!("r{}", z.revision)),
            nummer: None,
        })
    }

    fn setze(&self, pfad: &str, rumpf: &str) -> MotorErgebnis {
        let mut z = self.z.lock().unwrap();
        z.puts
            .push((pfad.to_string(), serde_json::from_str(rumpf).unwrap()));
        if z.dazwischen > 0 {
            z.dazwischen -= 1;
            z.revision += 1;
            // Der Benutzer hat gerade eine Kick weggenommen.
            let noten = z.dokument["patterns"][0]["notes"].as_array_mut().unwrap();
            noten.retain(|n| n["id"] != "k20");
        }
        let gilt = format!("erwartet=r{}&", z.revision);
        let (status, mut quittung) = if pfad.contains(&gilt) {
            z.revision += 1;
            (200, z.quittung.clone())
        } else {
            (409, json!({"konflikt":true}))
        };
        quittung["revision"] = json!(format!("r{}", z.revision));
        Ok(Antwort {
            status,
            rumpf: quittung.to_string(),
            ..Antwort::default()
        })
    }
}

const TAKT_3_4: Option<(i64, i64)> = Some((7680, 15_360));

fn dienst(engine: &Arc<Engine>, rechte: Rechte) -> Dienst {
    dienst_mit_motor(Arc::clone(engine) as Arc<dyn Motor>, rechte)
}

/// Dasselbe mit einer Leitung, deren Sequenzer so viele Stimmen führt wie das Stück Spuren.
fn mit_leitung(engine: &Arc<Engine>, rechte: Rechte) -> (Dienst, Arc<Puppenleitung>) {
    let mut bild = bild_mit(2);
    bild.status["sequenzer"] = sequenzer_leer(5);
    let leitung = Arc::new(Puppenleitung::neu(bild));
    let motor = Arc::clone(engine) as Arc<dyn Motor>;
    (Dienst::neu(motor, leitung.clone(), rechte, 4711), leitung)
}

fn dichter() -> Value {
    json!({"stimmen":{"bass":{"zeile":".xxx.xxx.xxx.xxx"}},"titel":"Bass dichter"})
}

#[test]
fn er_markiert_zwei_takte_und_genau_die_aendern_sich() {
    let engine = Engine::neu(TAKT_3_4);
    let d = dienst(&engine, alle_rechte());
    let (r, fehler) = rufe(&d, "sequenzer_muster", dichter());
    assert!(!fehler, "{r}");
    assert_eq!(r["status"], "geschrieben");
    assert_eq!(r["takte"], json!({"von":3,"bis":4}));
    assert_eq!(
        (&r["gewaehlt"], &r["klingt"], &r["strgZ"]),
        (&json!(true), &json!(true), &json!(true))
    );
    assert_eq!((&r["notenNeu"], &r["notenWeg"]), (&json!(8), &json!(0)));
    // Die Antwort zeigt die Spur, wie sie jetzt dasteht.
    assert_eq!(
        r["spuren"][0]["takte"],
        json!([{"takt":"3 bis 4","zeile":".xxx.xxx.xxx.xxx","note":33,"laengen":0.5}])
    );
    let puts = engine.puts();
    let [(pfad, rumpf)] = puts.as_slice() else {
        panic!("ein Schreiben: {puts:?}")
    };
    for teil in [
        "name=Set&",
        "erwartet=r1&",
        "sitzung=4711",
        "verlaufsfach=7",
    ] {
        assert!(pfad.contains(teil), "{teil} fehlt in {pfad}");
    }
    assert_eq!(rumpf["tat"], "notenAendern");
    assert_eq!(rumpf["ziel"], json!({"muster":"m1"}));
    assert_eq!(rumpf["titel"], "Bass dichter");
    let anfaenge = rumpf["setzen"].as_array().unwrap().iter();
    assert!(
        anfaenge
            .map(|n| n["start"]["tick"].as_i64().unwrap())
            .all(|t| (7680..15_360).contains(&t)),
        "nur Takt 3 und 4: {rumpf}"
    );
}

#[test]
fn lesen_zeigt_die_markierten_takte_und_unveraendert_zurueck_ist_kein_schreiben() {
    let engine = Engine::neu(TAKT_3_4);
    let d = dienst(&engine, alle_rechte());
    let (r, fehler) = rufe(&d, "sequenzer_lesen", json!({}));
    assert!(!fehler, "{r}");
    assert_eq!(
        (&r["quelle"], &r["projektname"]),
        (&json!("projekt"), &json!("Set"))
    );
    assert_eq!(r["takte"], json!({"von":3,"bis":4}));
    assert_eq!(
        r["muster"],
        json!({"nr":1,"id":"m1","takte":4}),
        "„global 1“ ist kein Name von ihm"
    );
    assert_eq!(r["weitereMuster"], json!([2]));
    assert_eq!(r["bpm"], 142.0);
    let takt = r["spuren"][1]["takte"][0].clone();
    let spur = json!({"2":{"zeile":takt["zeile"],"note":takt["note"],"laengen":takt["laengen"]}});
    let (s, fehler) = rufe(&d, "sequenzer_muster", json!({ "stimmen": spur }));
    assert!(!fehler, "{s}");
    assert_eq!(
        (&s["status"], &s["geaendert"]),
        (&json!("unveraendert"), &json!(false))
    );
    assert!(engine.puts().is_empty());
}

#[test]
fn ohne_wahl_gilt_beim_lesen_das_ganze_muster_und_beim_schreiben_so_viel_wie_beschrieben_ist() {
    let engine = Engine::neu(None);
    let d = dienst(&engine, alle_rechte());
    let (r, _) = rufe(&d, "sequenzer_lesen", json!({}));
    assert_eq!(
        (&r["takte"], &r["gewaehlt"]),
        (&json!({"von":1,"bis":4}), &json!(false))
    );
    let (r, _) = rufe(&d, "sequenzer_lesen", json!({"takte":2,"stimme":"Rollt"}));
    assert_eq!(r["takte"], json!({"von":2,"bis":2}));
    assert_eq!(r["spuren"].as_array().unwrap().len(), 1);
    let kick = |zeile: Value| json!({"stimmen":{"kick":{"zeile":zeile}}});
    let (r, _) = rufe(&d, "sequenzer_muster", kick(json!("x...x...x...x...")));
    assert_eq!(r["takte"], json!({"von":1,"bis":1}));
    let zwei = json!(["x...x...x...x...", "x...x...x...x..x"]);
    let (r, _) = rufe(&d, "sequenzer_muster", kick(zwei.clone()));
    assert_eq!(r["takte"], json!({"von":1,"bis":2}));
    let mut dort = kick(zwei);
    dort["takte"] = json!({"von":3,"bis":4});
    let (r, _) = rufe(&d, "sequenzer_muster", dort);
    assert_eq!(r["takte"], json!({"von":3,"bis":4}));
    let (r, fehler) = rufe(&d, "sequenzer_lesen", json!({"takte":9}));
    assert!(fehler && r["status"] == "ungueltig", "{r}");
    assert!(rufe_text(&d, "sequenzer_lesen", json!({"takte":9})).contains("4 Takte"));
}

/// Die Markierung des Benutzers gehört dem Muster, das er sieht. Ein anderes Muster
/// hat sie nicht.
#[test]
fn die_wahl_gilt_nur_in_dem_muster_das_er_sieht() {
    let engine = Engine::neu(Some((0, 1920)));
    let d = dienst(&engine, alle_rechte());
    let (r, _) = rufe(&d, "sequenzer_lesen", json!({"platz":2}));
    assert_eq!(
        (&r["gewaehlt"], &r["klingt"]),
        (&json!(false), &json!(false))
    );
    assert_eq!(r["klingtMuster"], json!([1]));
    assert_eq!(r["muster"]["name"], "Bruch");
    // Nur zwei Schläge gewählt: Geändert wird nur dort, und die Antwort sagt es.
    let (r, _) = rufe(
        &d,
        "sequenzer_muster",
        json!({"stimmen":{"kick":{"zeile":"................"}}}),
    );
    assert_eq!(
        r["gewaehlteSchritte"],
        json!({"vonSchritt":1,"bisSchritt":8})
    );
    assert_eq!(r["notenWeg"], 2);
    assert_eq!(engine.puts()[0].1["weg"], json!(["k00", "k01"]));
}

#[test]
fn was_feiner_ist_bleibt_stehen_und_die_absage_nennt_stelle_und_auswege() {
    let engine = Engine::neu(Some((0, 3840)));
    let d = dienst(&engine, alle_rechte());
    let args = json!({"stimmen":{"Hat offen":{"zeile":"x.x.x.x.x.x.x.x."},"kick":{"zeile":"................"}}});
    let (r, fehler) = rufe(&d, "sequenzer_muster", args.clone());
    assert!(fehler);
    assert_eq!(r["status"], "feiner_als_zeile");
    assert_eq!(
        r["stellen"][0],
        json!({"spur":4,"name":"Hat offen","takt":1,"schritt":5,"grund":"Ratsche"})
    );
    let text = rufe_text(&d, "sequenzer_muster", args);
    for wort in ["Takt 1, Schritt 5", "sequenzer_noten", "leeren: true"] {
        assert!(text.contains(wort), "{wort}: {text}");
    }
    assert!(engine.puts().is_empty(), "auch die Kick nicht");
    let (r, _) = rufe(
        &d,
        "sequenzer_lesen",
        json!({"bereich":"detail","stimme":"Hat offen"}),
    );
    assert_eq!(r["noten"].as_array().unwrap().len(), 4);
    assert_eq!(r["noten"][1]["note"], "h2");
}

#[test]
fn schreibt_er_dazwischen_wird_einmal_auf_seinem_stand_neu_gerechnet() {
    let engine = Engine::neu(TAKT_3_4);
    engine.stelle(|z| z.dazwischen = 1);
    let d = dienst(&engine, alle_rechte());
    let kick = json!({"stimmen":{"kick":{"zeile":"X...x...x...x..x"}}});
    let (r, fehler) = rufe(&d, "sequenzer_muster", kick.clone());
    assert!(!fehler, "{r}");
    let puts = engine.puts();
    assert_eq!(puts.len(), 2);
    assert!(puts[1].0.contains("erwartet=r2&"));
    let neu = |i: usize| puts[i].1["setzen"].as_array().unwrap().len();
    assert_eq!(
        (neu(0), neu(1)),
        (2, 3),
        "die Eins, die er wegnahm, gehört jetzt zum Auftrag"
    );
    // Zweimal hintereinander: Der Griff des Benutzers geht vor.
    let engine = Engine::neu(TAKT_3_4);
    engine.stelle(|z| z.dazwischen = 9);
    let (r, fehler) = rufe(
        &dienst(&engine, alle_rechte()),
        "sequenzer_muster",
        kick.clone(),
    );
    assert!(fehler);
    assert_eq!(
        (r["status"].as_str(), engine.puts().len()),
        (Some("konflikt"), 2)
    );
    // Wer eine Revision nennt, meint genau sie.
    let engine = Engine::neu(TAKT_3_4);
    engine.stelle(|z| z.dazwischen = 1);
    let mut fest = kick;
    fest["erwartet"] = json!("r1");
    let (r, _) = rufe(
        &dienst(&engine, alle_rechte()),
        "sequenzer_muster",
        fest.clone(),
    );
    assert_eq!(
        (r["status"].as_str(), engine.puts().len()),
        (Some("konflikt"), 1)
    );
    let (r, _) = rufe(&dienst(&engine, alle_rechte()), "sequenzer_muster", fest);
    assert_eq!(
        (r["status"].as_str(), engine.puts().len()),
        (Some("konflikt"), 1),
        "schon beim Lesen"
    );
}

#[test]
fn noten_brauchen_bearbeiten_und_das_raster_spielen() {
    let engine = Engine::neu(TAKT_3_4);
    let d = dienst(&engine, rechte_ohne(Recht::Spielen));
    let (r, fehler) = rufe(&d, "sequenzer_muster", dichter());
    assert!(!fehler, "Noten schreiben ist bearbeiten: {r}");
    let (r, fehler) = rufe(
        &d,
        "sequenzer_muster",
        json!({"seqDeck":"raster","leeren":true}),
    );
    assert!(fehler);
    assert_eq!(
        (&r["status"], &r["recht"]),
        (&json!("recht_fehlt"), &json!("spielen"))
    );
    let d = dienst(&engine, rechte_ohne(Recht::Bearbeiten));
    let (r, fehler) = rufe(&d, "sequenzer_muster", dichter());
    assert!(fehler);
    assert_eq!(
        (&r["status"], &r["recht"]),
        (&json!("recht_fehlt"), &json!("bearbeiten"))
    );
    assert_eq!(engine.puts().len(), 1);
}

#[test]
fn die_antwort_verspricht_strg_z_nur_wo_es_gilt() {
    // Kein Fenster offen, aber das Stück ist genannt.
    let engine = Engine::neu(None);
    engine.stelle(|z| {
        z.fenster["ui"] = json!([]);
        z.quittung =
            json!({"schritt":"Bass dichter","marke":"Bass dichter","bearbeitung":"gemerkt"});
    });
    let d = dienst(&engine, alle_rechte());
    let mut args = dichter();
    args["projekt"] = json!("Set");
    let (r, _) = rufe(&d, "sequenzer_muster", args);
    assert_eq!(r["strgZ"], false);
    assert!(r["hinweis"].as_str().unwrap().contains("rueckgaengig"));
    assert!(!engine.puts()[0].0.contains("verlaufsfach"));
    // Ein geschütztes Stück: Die Änderung liegt in einer Variante.
    let engine = Engine::neu(TAKT_3_4);
    engine.stelle(|z| {
        z.quittung = json!({"schritt":"Bass dichter","marke":"Bass dichter","bearbeitung":"gemerkt","projekt":"Set Variante 1","varianteVon":"Set"});
    });
    let (r, _) = rufe(
        &dienst(&engine, alle_rechte()),
        "sequenzer_muster",
        dichter(),
    );
    assert_eq!(
        (&r["projektname"], &r["strgZ"]),
        (&json!("Set Variante 1"), &json!(false))
    );
    assert!(r["hinweis"].as_str().unwrap().contains("Original"));
    // Zu groß für den Verlauf: geschrieben, aber niemand nimmt es zurück.
    let engine = Engine::neu(TAKT_3_4);
    engine.stelle(|z| {
        z.quittung =
            json!({"schritt":"Bass dichter","marke":"Agent: Früher","bearbeitung":"zuGross"});
    });
    let (r, _) = rufe(
        &dienst(&engine, alle_rechte()),
        "sequenzer_muster",
        dichter(),
    );
    assert_eq!(
        (&r["geaendert"], &r["strgZ"]),
        (&json!(true), &json!(false))
    );
    assert!(r["hinweis"].as_str().unwrap().contains("kein Schritt"));
}

#[test]
fn ganze_muster_nimmt_es_nicht_weg_und_die_kette_behaelt_was_an_ihr_haengt() {
    let engine = Engine::neu(None);
    engine.stelle(|z| {
        z.dokument["patterns"].as_array_mut().unwrap().push(
            json!({"id":"m3","ownerId":"g","name":"global 3","length":{"tick":3840},"notes":[]}),
        );
        let zustand = &mut z.dokument["globalSequencer"]["state"];
        zustand["patternIds"] = json!(["m1", "m2", "m3"]);
        zustand["chain"] = json!([{"patternId":"m1","repeats":2,"name":"Anfang"},{"patternId":"m2","repeats":1,"pauses":[{"trackIds":["kick"]}]}]);
    });
    let d = dienst(&engine, alle_rechte());
    for args in [
        json!({"leeren":true}),
        json!({"leeren":true,"stimmen":{"kick":{"zeile":"x..............."}}}),
        json!({"kopieren":{"von":2,"nach":1}}),
    ] {
        let (r, fehler) = rufe(&d, "sequenzer_muster", args.clone());
        assert!(fehler, "{args}");
        assert_eq!(r["status"], "platz_belegt", "{args}: {r}");
    }
    assert!(engine.puts().is_empty());
    // Ein leeres Muster darf „leeren“ mitbekommen, wie es jeder Beat aus einem Ruf tut.
    let neu = json!({"platz":3,"leeren":true,"stimmen":{"kick":{"zeile":"x...x...x...x..."}}});
    let (r, fehler) = rufe(&d, "sequenzer_muster", neu);
    assert!(!fehler, "{r}");
    // So quittiert die Engine einen Auftrag: ohne Marke.
    engine.stelle(|z| {
        z.quittung = json!({"schritt":"Muster 1 auf 3 kopiert","geaendert":true,"status":"gespeichert","bearbeitung":"gemerkt"});
    });
    let (r, fehler) = rufe(
        &d,
        "sequenzer_muster",
        json!({"kopieren":{"von":1,"nach":3}}),
    );
    assert!(!fehler, "{r}");
    assert_eq!((&r["strgZ"], &r["hinweis"]), (&json!(true), &Value::Null));
    assert_eq!(engine.puts()[1].1["operationen"][0]["ziel"], "m3");
    let kette = json!([{"platz":2,"wiederholungen":4},{"platz":3,"wiederholungen":0},{"platz":1,"wiederholungen":1},{"platz":1,"wiederholungen":1}]);
    rufe(&d, "sequenzer_muster", json!({ "kette": kette }));
    assert_eq!(
        engine.puts()[2].1["glieder"],
        json!([{"patternId":"m2","repeats":4,"pauses":[{"trackIds":["kick"]}]},{"patternId":"m1","repeats":1,"name":"Anfang"},{"patternId":"m1","repeats":1}])
    );
    // Eine leere Liste schaltet sie aus, ohne sie wegzunehmen. An und Aus ist kein Schritt, auch wenn über ihm im Verlauf
    // noch ein älterer des Agenten liegt.
    engine.stelle(|z| {
        z.quittung = json!({"schritt":"Kette aus","marke":"Agent: Kette geändert (3 Teile)","bearbeitung":"nichts"});
    });
    let (r, _) = rufe(&d, "sequenzer_muster", json!({"kette":[]}));
    assert_eq!(
        (&r["status"], &r["strgZ"]),
        (&json!("geschrieben"), &json!(false))
    );
    let aus = &engine.puts()[3].1;
    assert_eq!(
        (&aus["an"], aus["glieder"].as_array().unwrap().len()),
        (&json!(false), 2)
    );
    engine.stelle(|z| z.quittung = json!({"schritt":null,"bearbeitung":"nichts"}));
    let (r, _) = rufe(&d, "sequenzer_muster", json!({"kette":[]}));
    assert_eq!(
        (&r["status"], &r["geaendert"]),
        (&json!("unveraendert"), &json!(false))
    );
    let (r, _) = rufe(&d, "sequenzer_muster", json!({"kopieren":{"von":1}}));
    assert_eq!(r["status"], "ungueltig");
    let (r, _) = rufe(&d, "sequenzer_muster", json!({"kette":[],"stimmen":{}}));
    assert_eq!(r["status"], "ungueltig", "zwei Schritte in einem Ruf");
}

#[test]
fn start_spielt_was_er_sieht_und_folgt_ihm_danach() {
    let engine = Engine::neu(None);
    engine.stelle(|z| z.fenster["live"]["bindung"] = Value::Null);
    let leitung = Arc::new(Puppenleitung::neu(bild_mit(2)));
    leitung.antwortet(
        "seqZeitlinieAktivieren",
        json!({"type":"seqZeitlinie","aktiv":true,"spielend":true}),
    );
    let motor = Arc::clone(&engine) as Arc<dyn Motor>;
    let d = Dienst::neu(motor, leitung.clone(), alle_rechte(), 4711);
    let (r, fehler) = rufe(&d, "sequenzer_transport", json!({"laeuft":true}));
    assert!(!fehler, "{r}");
    assert_eq!(
        (&r["quelle"], &r["laeuft"], &r["kette"]),
        (&json!("projekt"), &json!(true), &json!(false))
    );
    // Der Rat, den gespeicherten Klang zu laden, nähme dem Benutzer, was er gerade live
    // gestellt hat.
    assert!(
        r.get("hinweis").is_none() && r.get("klang").is_none(),
        "{r}"
    );
    let gesendet = leitung.gesendet();
    let [(typ, felder)] = gesendet.as_slice() else {
        panic!("ein Befehl: {gesendet:?}")
    };
    assert_eq!(typ, "seqZeitlinieAktivieren");
    for (feld, wert) in [
        ("projekt", json!("Set")),
        ("muster", json!("m1")),
        ("spielen", json!(true)),
        ("folgen", json!(true)),
        ("nahtlos", json!(true)),
    ] {
        assert_eq!(felder[feld], wert, "{feld}: {felder}");
    }
    // Läuft es schon, stolpert nichts; und das alte Raster läuft nicht heimlich darüber an.
    engine.stelle(|z| {
        z.fenster["live"]["bindung"] =
            json!({"aktiv":true,"spielend":true,"projekt":"Set","muster":"m1","folgen":true});
    });
    let (r, _) = rufe(&d, "sequenzer_transport", json!({"laeuft":true}));
    assert!(r["hinweis"].as_str().unwrap().contains("läuft schon"));
    let (r, fehler) = rufe(&d, "sequenzer_transport", json!({"laeuft":true,"bpm":140}));
    assert!(fehler && r["status"] == "ungueltig", "{r}");
    assert_eq!(leitung.gesendet().len(), 1);
}

#[test]
fn ohne_offenes_stueck_gilt_das_raster_und_sagt_es() {
    let engine = Engine::neu(None);
    engine.stelle(|z| {
        z.fenster["ui"] = json!([]);
        z.fenster["live"]["bindung"] = Value::Null;
    });
    let leitung = Arc::new(Puppenleitung::neu(bild_mit(2)));
    let motor = Arc::clone(&engine) as Arc<dyn Motor>;
    let d = Dienst::neu(motor, leitung.clone(), alle_rechte(), 4711);
    let (r, fehler) = rufe(&d, "sequenzer_lesen", json!({}));
    assert!(!fehler, "{r}");
    assert_eq!(r["quelle"], "raster");
    assert!(r["studio"].as_str().unwrap().contains("kein Stück offen"));
    let zeile = json!({"stimmen":{"kick":{"zeile":"x...x...x...x..."}},"titel":"Kick"});
    let (r, fehler) = rufe(&d, "sequenzer_muster", zeile);
    assert!(!fehler, "{r}");
    assert_eq!(leitung.gesendet().len(), 4, "vier Schritte ins Raster");
    assert!(engine.puts().is_empty());
    // Ausdrücklich verlangt, gilt es auch neben einem offenen Stück, ohne den Hinweis.
    let engine = Engine::neu(None);
    let motor = Arc::clone(&engine) as Arc<dyn Motor>;
    let d = Dienst::neu(motor, leitung, alle_rechte(), 4711);
    let (r, _) = rufe(&d, "sequenzer_lesen", json!({"seqDeck":"raster"}));
    assert!(r.get("quelle").is_none() && r["stimmen"].is_array(), "{r}");
}

/// „Bass leiser“ meint in jedem Werkzeug dieselbe Spur. Die Engine nennt ihre ersten vier Stimmen fest kick, snare, hihat und
/// bass; in diesem Stück ist der Bass die zweite und die vierte eine Hat.
#[test]
fn bass_ist_beim_klang_dieselbe_spur_wie_bei_den_noten() {
    let engine = Engine::neu(None);
    let (d, leitung) = mit_leitung(&engine, alle_rechte());
    let (r, _) = rufe(&d, "sequenzer_lesen", json!({"stimme":"bass"}));
    assert_eq!(r["spuren"][0]["nr"], 2, "{r}");
    let (r, fehler) = rufe(
        &d,
        "sequenzer_klang",
        json!({"stimmen":{"bass":{"pegelDb":-6.0},"hihat":{"mix":{"pan":0.3}}},"mix":{"duckQuelle":"kick"}}),
    );
    assert!(!fehler, "{r}");
    let gesendet = leitung.gesendet();
    let stimmen: Vec<(&str, &Value)> = gesendet
        .iter()
        .map(|(typ, felder)| (typ.as_str(), &felder["stimme"]))
        .collect();
    assert_eq!(
        stimmen,
        [
            ("seqStimmeGain", &json!("snare")),
            ("seqMixRegler", &json!("bass")),
            ("seqMixRegler", &json!("kick")),
        ],
        "die zweite, die vierte und die erste Stimme"
    );
    let spuren = r["spuren"].as_array().expect("Spuren");
    let spur = |nr: u64| spuren.iter().find(|s| s["nr"] == nr).expect("Spur");
    assert_eq!(
        (&spur(2)["name"], &spur(2)["geraet"], &spur(2)["pegelDb"]),
        (&json!("Rollt"), &json!("Charon"), &json!(-6.0))
    );
    assert_eq!(spur(4)["name"], "Hat offen");
    assert!(
        r.get("sequenzer").is_none(),
        "das Bild des Rasters nennte den Bass snare: {r}"
    );
    // Auch ein begrenztes Preset steht unter der Nummer, nicht unter dem festen Namen.
    let laut = json!({"stimmen":{"Hat offen":{"preset":"stab-hell"}}});
    let (r, _) = rufe(&d, "sequenzer_klang", laut);
    assert!(r["begrenzt"]["4"].is_string(), "{r}");
    // Beschreiben und Wählen suchen mit denselben Worten.
    for (wort, nr, name) in [(json!("bass"), "2", "Rollt"), (json!(4), "4", "Hat offen")] {
        let (ruf, spuren) = d.klang_im_stueck(&json!({"stimme":wort})).expect("Spur");
        assert_eq!(
            (&ruf["stimme"], &spuren[0]["name"]),
            (&json!(nr), &json!(name))
        );
    }
    let vorher = leitung.gesendet().len();
    for (args, wort) in [
        (json!({"stimmen":{"tuba":{"pegelDb":-6.0}}}), "tuba"),
        (
            json!({"stimmen":{"bass":{"pegelDb":-6.0},"2":{"send":0.1}}}),
            "zweiten Mal",
        ),
    ] {
        let (r, fehler) = rufe(&d, "sequenzer_klang", args.clone());
        assert!(fehler && r["status"] == "ungueltig", "{args}: {r}");
        assert!(rufe_text(&d, "sequenzer_klang", args).contains(wort));
    }
    assert_eq!(leitung.gesendet().len(), vorher);
    // Kontrolle: Ausdrücklich am alten Raster ist „bass“ die vierte Stimme.
    let raster = json!({"seqDeck":"raster","stimmen":{"bass":{"pegelDb":-6.0}}});
    let (r, _) = rufe(&d, "sequenzer_klang", raster);
    assert_eq!(leitung.gesendet()[vorher].1["stimme"], "bass");
    assert!(
        r["sequenzer"].is_object() && r.get("spuren").is_none(),
        "{r}"
    );
}

/// „Mach Muster 1 leer“: Der Benutzer wird gefragt, und dann ist sein Muster leer, mit einem Strg + Z zurück. Das alte
/// Raster, das kein Zurück hat, bleibt unberührt.
#[test]
fn ein_ganzes_muster_weicht_mit_nachfrage_und_im_stueck() {
    let engine = Engine::neu(None);
    let (d, leitung) = mit_leitung(&engine, alle_rechte());
    let alle = stueck()["patterns"][0]["notes"].as_array().unwrap().len();
    let (r, fehler) = rufe(
        &d,
        "ueberschreiben",
        json!({"aktion":"musterLeeren","platz":1}),
    );
    assert!(!fehler, "{r}");
    assert_eq!(
        (&r["status"], &r["strgZ"], &r["muster"]["nr"]),
        (&json!("geschrieben"), &json!(true), &json!(1))
    );
    assert_eq!(r["notenWeg"], alle);
    let (r, fehler) = rufe(
        &d,
        "ueberschreiben",
        json!({"aktion":"musterKopieren","von":2,"nach":1}),
    );
    assert!(!fehler, "{r}");
    let puts = engine.puts();
    assert_eq!(puts[0].1["weg"].as_array().unwrap().len(), alle);
    assert_eq!(puts[0].1["ziel"]["muster"], "m1");
    let auftrag = &puts[1].1["operationen"][0];
    assert_eq!(
        (&auftrag["quelle"], &auftrag["ziel"]),
        (&json!("m2"), &json!("m1"))
    );
    for args in [
        json!({"aktion":"musterLeeren"}),
        json!({"aktion":"musterLeeren","platz":9}),
        json!({"aktion":"musterLeeren","platz":1,"von":2}),
        json!({"aktion":"musterKopieren","von":2}),
    ] {
        let (r, fehler) = rufe(&d, "ueberschreiben", args.clone());
        assert!(fehler && r["status"] == "ungueltig", "{args}: {r}");
    }
    assert_eq!(engine.puts().len(), 2);
    assert!(leitung.gesendet().is_empty(), "das alte Raster bleibt");
    // Kontrolle: Ausdrücklich verlangt, gilt es ihm.
    let raster = json!({"aktion":"musterLeeren","platz":1,"seqDeck":"raster"});
    let (r, fehler) = rufe(&d, "ueberschreiben", raster);
    assert!(!fehler, "{r}");
    assert_eq!(leitung.gesendet()[0].0, "seqClear");
    assert_eq!(engine.puts().len(), 2);
}

/// „Mach es auf 145“: Das Stück trägt das neue Tempo, mit einem Strg + Z zurück, und der laufende Sequenzer bekommt es auch.
/// Kick und Bass des Startstücks bleiben zusammen.
#[test]
fn das_tempo_steht_im_stueck_und_der_lauf_bekommt_es_auch() {
    const KICK: &str = "/tracks/0/content/instrument/parameters/vcokick.sweepMs";
    let engine = Engine::neu(None);
    engine.stelle(|z| {
        z.quittung = json!({"marke":"Agent: Tempo geändert","bearbeitung":"gemerkt"});
        let p = &mut z.dokument;
        p["editRevision"] = json!(7);
        p["tracks"][0]["content"]["instrument"]["parameters"] = json!({"vcokick.sweepMs":288});
        p["extensions"]["fundament"] = json!({"kick":"kick","fahrtMs":288});
        let eigen = json!({"spuren":{"kick":{"werte":{"vcokick.sweepMs":288}}}});
        p["extensions"]["musterKlang"] = json!({"muster":{"m2":{"geraete":{"ge1":eigen}}}});
    });
    let (d, leitung) = mit_leitung(&engine, alle_rechte());
    let (r, fehler) = rufe(&d, "sequenzer_transport", json!({"bpm":145}));
    assert!(!fehler, "{r}");
    assert_eq!(
        (&r["bpm"], &r["vorher"], &r["live"], &r["strgZ"]),
        (&json!(145.0), &json!(142.0), &json!(true), &json!(true))
    );
    assert_eq!(r["schritt"], "Tempo geändert");
    let puts = engine.puts();
    let [(pfad, rumpf)] = puts.as_slice() else {
        panic!("ein Schreiben: {puts:?}")
    };
    assert!(
        pfad.contains("format=kanonisch&") && pfad.contains("verlaufsfach=7"),
        "{pfad}"
    );
    assert_eq!(rumpf["globalSequencer"]["state"]["tempoBpm"], 145.0);
    assert_eq!(rumpf["editRevision"], 8);
    for ort in [
        KICK,
        "/extensions/fundament/fahrtMs",
        "/extensions/musterKlang/muster/m2/geraete/ge1/spuren/kick/werte/vcokick.sweepMs",
    ] {
        assert_eq!(rumpf.pointer(ort), Some(&json!(291.0)), "{ort}");
    }
    assert_eq!(
        leitung.gesendet(),
        [("seqBpm".to_string(), json!({"bpm":145.0}))]
    );
    // Hat der Benutzer selbst an der Kick gedreht, bleibt sein Wert.
    engine.stelle(|z| *z.dokument.pointer_mut(KICK).unwrap() = json!(250));
    rufe(&d, "sequenzer_transport", json!({"bpm":150}));
    let zweites = &engine.puts()[1].1;
    assert_eq!(zweites.pointer(KICK), Some(&json!(250)));
    assert_eq!(zweites["extensions"]["fundament"]["fahrtMs"], 288);
    // Steht es schon so da, ist es kein Schritt.
    let (r, _) = rufe(&d, "sequenzer_transport", json!({"bpm":142}));
    assert_eq!(r["status"], "unveraendert", "{r}");
    let gesendet = leitung.gesendet().len();
    for args in [
        json!({"bpm":30}),
        json!({"bpm":"schnell"}),
        json!({"bpm":145,"laeuft":true}),
        json!({"bpm":145,"platz":2}),
        // Das Angleichen verstellte nur den Sequenzer.
        json!({"angleichenAn":"a"}),
    ] {
        let (r, fehler) = rufe(&d, "sequenzer_transport", args.clone());
        assert!(fehler && r["status"] == "ungueltig", "{args}: {r}");
    }
    let (ohne, _) = mit_leitung(&engine, rechte_ohne(Recht::Bearbeiten));
    let (r, _) = rufe(&ohne, "sequenzer_transport", json!({"bpm":145}));
    assert_eq!(r["status"], "recht_fehlt");
    assert_eq!(
        (engine.puts().len(), leitung.gesendet().len()),
        (2, gesendet)
    );
}

/// Trägt das Muster, das er sieht, ein eigenes Tempo, liest der Agent dieses und stellt es. Klingt gerade ein anderes,
/// behält die Musik ihr Tempo, und die Antwort sagt es. Die Kick des Startstücks geht nur mit dem Grundtempo.
#[test]
fn das_eigene_tempo_des_gezeigten_musters_gilt_auch_dem_agenten() {
    const KICK: &str = "/tracks/0/content/instrument/parameters/vcokick.sweepMs";
    let engine = Engine::neu(None);
    engine.stelle(|z| {
        let p = &mut z.dokument;
        p["patterns"][0]["tempoBpm"] = json!(159.4);
        p["tracks"][0]["content"]["instrument"]["parameters"] = json!({"vcokick.sweepMs":288});
        p["extensions"]["fundament"] = json!({"kick":"kick","fahrtMs":288});
    });
    let (d, leitung) = mit_leitung(&engine, alle_rechte());
    let stelle = |bpm: f64| {
        let (r, fehler) = rufe(&d, "sequenzer_transport", json!({ "bpm": bpm }));
        assert!(!fehler, "{r}");
        let rumpf = engine.puts().last().unwrap().1.clone();
        let grund = rumpf["globalSequencer"]["state"]["tempoBpm"].clone();
        let kick = rumpf.pointer(KICK).cloned();
        (r, rumpf["patterns"][0]["tempoBpm"].clone(), grund, kick)
    };
    let (r, fehler) = rufe(&d, "sequenzer_lesen", json!({}));
    assert!(!fehler, "{r}");
    assert_eq!(
        (&r["bpm"], &r["eigenesTempo"]),
        (&json!(159.4), &json!(true))
    );

    let (r, eigenes, grund, kick) = stelle(160.0);
    assert_eq!(
        (&r["vorher"], &r["eigenesTempo"], &r["live"]),
        (&json!(159.4), &json!(true), &json!(true))
    );
    assert_eq!(
        (eigenes, grund, kick),
        (json!(160.0), json!(142.0), Some(json!(288)))
    );
    assert_eq!(
        leitung.gesendet(),
        [("seqBpm".to_string(), json!({"bpm":160.0}))]
    );

    // Er sieht weiter Muster 1, und Muster 2 klingt: Die Zahl geht ins Stück, nicht in die Musik.
    engine.stelle(|z| z.fenster["live"]["bindung"]["muster"] = json!("m2"));
    let (r, eigenes, ..) = stelle(161.0);
    assert_eq!((&r["live"], eigenes), (&json!(false), json!(161.0)));
    assert!(
        r["hinweis"].as_str().unwrap().contains("behält sein Tempo"),
        "{r}"
    );
    assert_eq!(leitung.gesendet().len(), 1);

    // Kontrolle: Muster 2 trägt keines, dort ist es das Tempo des Stücks, und die Kick geht mit.
    engine.stelle(|z| z.fenster["ui"][0]["muster"] = json!("m2"));
    let (r, _) = rufe(&d, "sequenzer_lesen", json!({}));
    assert_eq!(
        (&r["bpm"], &r["eigenesTempo"]),
        (&json!(142.0), &Value::Null)
    );
    let (r, eigenes, grund, kick) = stelle(145.0);
    assert_eq!((&r["vorher"], &r["live"]), (&json!(142.0), &json!(true)));
    assert_eq!(
        (eigenes, grund, kick),
        (json!(159.4), json!(145.0), Some(json!(291.0)))
    );
}
