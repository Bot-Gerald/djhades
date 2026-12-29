//! Zeilen im offenen Stück: Was gleich bleibt, geht nicht hinaus, und Feineres wird gemeldet statt plattgemacht.

use super::*;

fn note(id: &str, spur: &str, tick: i64, dauer: i64, ton: i64, anschlag: i64) -> Value {
    json!({"id":id,"trackId":spur,"start":{"tick":tick,"subTick":0},"duration":{"tick":dauer,"subTick":0},"pitch":ton,
        "velocity":anschlag,"releaseVelocity":22,"mode":"gate","ratchet":1,"originalStart":{"tick":tick + 3,"subTick":0}})
}

/// Vier Takte: gerade Kick, federnder Bass aus halben Schritten, eine Fläche, eine offene Hat mit allem, was fein ist.
pub(crate) fn stueck() -> Value {
    let mut noten = Vec::new();
    for takt in 0..4i64 {
        let t = takt * 3840;
        for schlag in 0..4i64 {
            let anschlag = if schlag == 0 { 127 } else { 100 };
            noten.push(note(
                &format!("k{takt}{schlag}"),
                "kick",
                t + schlag * 960,
                240,
                36,
                anschlag,
            ));
            for (i, versatz) in [480, 720].into_iter().enumerate() {
                let id = format!("b{takt}{schlag}{i}");
                noten.push(note(&id, "bass", t + schlag * 960 + versatz, 120, 33, 100));
            }
        }
    }
    for (i, ton) in [57, 60, 64].into_iter().enumerate() {
        noten.push(note(&format!("p{i}"), "pad", 0, 7680, ton, 90));
    }
    noten.push(note("h1", "hat", 480, 60, 42, 60));
    let mut ratsche = note("h2", "hat", 960, 60, 42, 100);
    ratsche["ratchet"] = json!(3);
    let mut manchmal = note("h3", "hat", 1440, 60, 42, 100);
    manchmal["chance"] = json!(40);
    noten.extend([ratsche, manchmal, note("h4", "hat", 1925, 60, 42, 100)]);
    let spur = |id: &str, name: &str, art: &str, modus: &str, grundton: i64| json!({"id":id,"name":name,"content":{"kind":"instrument","instrument":{"name":art,"noteMode":modus,"rootNote":grundton}}});
    json!({"ppq":960,"globalSequencer":{"id":"g","trackIds":["kick","bass","pad","hat","ride","reverb"],
            "state":{"patternIds":["m1","m2"],"selectedPatternId":"m1","playingPatternId":"m1","tempoBpm":142.0}},
        "tracks":[spur("kick","Thanatos Kick","thanatoskick","oneShot",36),spur("bass","Rollt","acid","gate",36),
            spur("pad","Fläche","pad","gate",48),spur("hat","Hat offen","hihat","oneShot",42),spur("ride","Ride","hihat","oneShot",51),
            {"id":"reverb","name":"Hall","content":{"kind":"audio"}}],
        "extensions":{"beatgeraete":{"liste":[
            {"id":"ge1","name":"Thanatos","art":"clubdrums","rollen":[{"rolle":"kick","spur":"kick"},{"rolle":"hatOpen","spur":"hat"},{"rolle":"ride","spur":"ride"}]},
            {"id":"ge2","name":"Charon","art":"acidbass","rollen":[{"rolle":"bass","spur":"bass"}]}]}},
        "patterns":[{"id":"m1","ownerId":"g","name":"global 1","length":{"tick":15360,"subTick":0},"notes":noten},
            {"id":"m2","ownerId":"g","name":"Bruch","length":{"tick":3840,"subTick":0},"notes":[note("r1","ride",0,60,51,100)]}]})
}

fn zeilen(sicht: &Map<String, Value>, nr: usize) -> &Vec<Value> {
    let spuren = sicht["spuren"].as_array().unwrap();
    let spur = spuren.iter().find(|s| s["nr"] == nr).expect("Spur");
    spur["takte"].as_array().unwrap()
}

fn plane(p: &Value, bereich: (usize, usize), stimmen: Value) -> Result<(Aenderung, Value), Absage> {
    let s = Stueck::lies(p, None).unwrap();
    let muster = s.muster[0];
    let wuensche = wuensche(&s, &stimmen);
    let mut n = 0;
    let bereich = Bereich::takte(bereich.0, bereich.1, s.schritte(muster));
    let tat = s.plane(muster, bereich, &wuensche, || {
        n += 1;
        format!("neu{n}")
    })?;
    let danach = tat.auf(muster);
    Ok((tat, danach))
}

fn wuensche(s: &Stueck, stimmen: &Value) -> Vec<Wunsch> {
    let stimmen = stimmen.as_object().unwrap().iter();
    stimmen
        .map(|(wort, roh)| Wunsch::lies(s.spur(wort, s.muster[0]).unwrap(), roh, None).unwrap())
        .collect()
}

/// Die Noten einer Spur in einem Takt (ab 1), nach Anfang sortiert.
fn noten(muster: &Value, spur: &str, takt: i64) -> Vec<Value> {
    let mut aus: Vec<Value> = noten_der_spur(muster, spur)
        .filter(|n| tick(n, "start").div_euclid(3840) == takt - 1)
        .cloned()
        .collect();
    aus.sort_by_key(|n| (tick(n, "start"), tonhoehe(n)));
    aus
}

#[test]
fn lesen_zeigt_je_spur_und_takt_was_dasteht_und_warum_etwas_feiner_ist() {
    let p = stueck();
    let s = Stueck::lies(&p, None).unwrap();
    assert_eq!(s.spuren.len(), 5, "eine Audiospur ist keine Stimme");
    let sicht = s.zeige(s.muster[0], Bereich::takte(1, 4, 64), None, Some("bass"));
    let kick = zeilen(&sicht, 1);
    assert_eq!(kick.len(), 1, "vier gleiche Takte stehen einmal da");
    assert_eq!(
        kick[0],
        json!({"takt":"1 bis 4","zeile":"X...x...x...x..."})
    );
    assert_eq!(
        zeilen(&sicht, 2)[0],
        json!({"takt":"1 bis 4","zeile":"..xx..xx..xx..xx","note":33,"laengen":0.5})
    );
    // Der Akkord nennt seine Töne und klingt zwei Takte.
    let pad = zeilen(&sicht, 3);
    assert_eq!(
        pad[0],
        json!({"takt":"1","zeile":"#---------------","noten":{"1":[57,60,64]},"fein":"Akkord"})
    );
    assert_eq!(pad[1], json!({"takt":"2","zeile":"----------------"}));
    assert_eq!(pad[2], json!({"takt":"3 bis 4","zeile":"................"}));
    let hat = &zeilen(&sicht, 4)[0];
    assert_eq!(hat["zeile"], "..o.#.#.#.......");
    assert_eq!(
        hat["fein"],
        "Ratsche an 5; Chance an 7; neben dem Raster an 9"
    );
    assert_eq!(sicht["leer"], json!(["Thanatos: 5 Ride"]));
    let spuren = sicht["spuren"].as_array().unwrap();
    assert_eq!(spuren[1]["geraet"], "Charon");
    assert_eq!(spuren[0]["geraet"], "Thanatos");
    assert_eq!(spuren[1]["gewaehlt"], true);
    assert_eq!(spuren[0].get("gewaehlt"), None);
}

/// Die Sicht unverändert zurückgeschickt ändert nichts: keine Note geht hinaus.
#[test]
fn lesen_und_unveraendert_schreiben_ist_kein_schreiben() {
    let p = stueck();
    let s = Stueck::lies(&p, None).unwrap();
    let sicht = s.zeige(s.muster[0], Bereich::takte(1, 4, 64), None, None);
    for spur in sicht["spuren"].as_array().unwrap() {
        let nr = spur["nr"].as_u64().unwrap();
        for takt in spur["takte"].as_array().unwrap() {
            let mut roh = takt.clone();
            let wo = roh.as_object_mut().unwrap().remove("takt").unwrap();
            let wo = wo.as_str().unwrap();
            let (von, bis) = wo.split_once(" bis ").unwrap_or((wo, wo));
            let takte = (von.parse().unwrap(), bis.parse().unwrap());
            let (tat, _) = plane(&p, takte, json!({nr.to_string(): roh})).unwrap();
            assert!(tat.leer(), "Spur {nr}, Takt {wo}: {tat:?}");
        }
    }
}

/// Über alle Spuren steht nur die Spanne von Anschlag und Länge, an einer genannten jede Zahl; beides lässt sich zurückschicken.
#[test]
fn die_uebersicht_ist_kurz_und_eine_genannte_spur_genau() {
    let mut p = stueck();
    let alle = p["patterns"][0]["notes"].as_array_mut().unwrap();
    for (n, v) in alle
        .iter_mut()
        .filter(|n| n["trackId"] == "bass")
        .zip([104, 96, 110].into_iter().cycle())
    {
        n["velocity"] = json!(v);
    }
    // Takt 3 klingt anders, Takt 4 wieder wie Takt 1.
    for n in alle.iter_mut() {
        match n["id"].as_str().unwrap() {
            id if id.starts_with("b2") => n["pitch"] = json!(36),
            // Ein leiserer Schlag macht aus demselben Takt keinen anderen.
            "b310" => n["velocity"] = json!(90),
            _ => {}
        }
    }
    let s = Stueck::lies(&p, None).unwrap();
    let ganz = Bereich::takte(1, 4, 64);
    let kurz = s.zeige(s.muster[0], ganz, None, None);
    assert_eq!(
        *zeilen(&kurz, 2),
        [
            json!({"takt":"1 bis 2, 4","zeile":"..xx..xx..xx..xx","note":33,"laengen":0.5,"velocity":"90 bis 110"}),
            json!({"takt":"3","zeile":"..xx..xx..xx..xx","note":36,"laengen":0.5,"velocity":"96 bis 110"}),
        ]
    );
    let genau = s.zeige(s.muster[0], Bereich::takte(1, 1, 64), Some(&[1]), None);
    assert_eq!(
        zeilen(&genau, 2)[0]["velocity"],
        json!([
            null, null, 104, 96, null, null, 110, 104, null, null, 96, 110, null, null, 104, 96
        ])
    );
    for roh in [&zeilen(&kurz, 2)[0], &zeilen(&genau, 2)[0]] {
        let mut roh = roh.clone();
        roh.as_object_mut().unwrap().remove("takt");
        let (tat, _) = plane(&p, (1, 1), json!({ "2": roh })).unwrap();
        assert!(tat.leer(), "{tat:?}");
    }
    let wenige = vec![(1, json!(63)), (9, json!(60))];
    let mut felder = Map::new();
    eintragen(&mut felder, "note", "noten", wenige);
    assert_eq!(felder["noten"], json!({"1":63,"9":60}), "wenige als Objekt");
}

/// „Mach den Bass in diesen zwei Takten dichter“.
#[test]
fn schreiben_aendert_genau_die_genannten_takte_und_behaelt_vorhandene_noten() {
    let p = stueck();
    let vorher = p["patterns"][0].clone();
    let (tat, danach) = plane(&p, (2, 3), json!({"Rollt":{"zeile":".xxx.xxx.xxx.xxx"}})).unwrap();
    assert!(tat.weg.is_empty());
    assert_eq!(tat.setzen.len(), 8, "je Takt vier neue");
    for takt in [1, 4] {
        assert_eq!(noten(&danach, "bass", takt), noten(&vorher, "bass", takt));
    }
    for spur in ["kick", "pad", "hat"] {
        for takt in 1..=4 {
            assert_eq!(noten(&danach, spur, takt), noten(&vorher, spur, takt));
        }
    }
    let takt2 = noten(&danach, "bass", 2);
    assert_eq!(takt2.len(), 12);
    let neu = &takt2[0];
    assert_eq!(
        (&neu["start"]["tick"], &neu["pitch"]),
        (&json!(4080), &json!(33))
    );
    assert_eq!(neu["duration"]["tick"], 120, "so kurz wie die anderen");
    assert_eq!(neu["mode"], "gate");
    for alt in noten(&vorher, "bass", 2) {
        assert!(takt2.contains(&alt), "{alt}");
    }
}

#[test]
fn was_feiner_ist_wird_gemeldet_und_nichts_geschrieben() {
    let p = stueck();
    let absage = plane(
        &p,
        (1, 1),
        json!({"kick":{"zeile":"X.......x......."},"4":{"zeile":"..o.x.#.x......."}}),
    )
    .expect_err("zu grob");
    let Absage::Feiner(stellen) = absage else {
        panic!("{absage:?}")
    };
    assert_eq!(
        stellen,
        [
            json!({"spur":4,"name":"Hat offen","takt":1,"schritt":5,"grund":"Ratsche"}),
            json!({"spur":4,"name":"Hat offen","takt":1,"schritt":9,"grund":"neben dem Raster"}),
        ]
    );
    // Mit # bleiben sie stehen, und daneben kommt etwas dazu.
    let (tat, danach) = plane(&p, (1, 1), json!({"4":{"zeile":"x.o.#.#.#......."}})).unwrap();
    assert_eq!((tat.weg.len(), tat.setzen.len()), (0, 1));
    let hats = noten(&danach, "hat", 1);
    assert_eq!(hats.len(), 5);
    assert_eq!(hats[2]["ratchet"], 3);
    assert_eq!(hats[3]["chance"], 40);
}

#[test]
fn ein_anderes_zeichen_aendert_nur_den_anschlag() {
    let p = stueck();
    let (tat, _) = plane(&p, (1, 1), json!({"1":{"zeile":"x...X...o...x..."}})).unwrap();
    let werte: Vec<(&str, i64)> = tat
        .setzen
        .iter()
        .map(|n| (n["id"].as_str().unwrap(), anschlag(n)))
        .collect();
    assert_eq!(
        werte,
        [("k00", 100), ("k01", 127), ("k02", 60)],
        "der vierte blieb"
    );
    assert_eq!(tat.setzen[0]["originalStart"]["tick"], 3);
    assert_eq!(tat.setzen[0]["releaseVelocity"], 22);
    // Ein Punkt nimmt den Schlag weg.
    let (tat, _) = plane(&p, (4, 4), json!({"kick":{"zeile":"................"}})).unwrap();
    assert_eq!(tat.weg, ["k30", "k31", "k32", "k33"]);
}

#[test]
fn striche_halten_den_ton_und_gleich_viele_lassen_seine_genaue_laenge() {
    let p = stueck();
    let (tat, danach) = plane(
        &p,
        (3, 4),
        json!({"pad":{"zeile":"x-----------....","note":45}}),
    )
    .unwrap();
    assert_eq!(tat.setzen.len(), 2);
    assert_eq!(noten(&danach, "pad", 3)[0]["duration"]["tick"], 12 * 240);
    // Danach kürzer: dieselbe Note, neue Länge.
    let mut q = p.clone();
    q["patterns"][0] = danach;
    q["patterns"][0]["notes"]
        .as_array_mut()
        .unwrap()
        .last_mut()
        .unwrap()["duration"]["tick"] = json!(2790);
    let gleich = json!({"pad":{"zeile":"x-----------...."}});
    assert!(
        plane(&q, (4, 4), gleich).unwrap().0.leer(),
        "11,6 Schritte sind zwölf Zeichen"
    );
    let (tat, _) = plane(&q, (4, 4), json!({"pad":{"zeile":"x---x----......."}})).unwrap();
    assert_eq!(tat.setzen[0]["id"], "neu2");
    assert_eq!(tat.setzen[0]["duration"]["tick"], 960);
    assert_eq!(tat.setzen[1]["duration"]["tick"], 5 * 240);
    // Eine Trommel hält nichts: Der Strich ist ein Punkt.
    let (tat, _) = plane(&p, (1, 1), json!({"kick":{"zeile":"X---x---x---x---"}})).unwrap();
    assert!(tat.leer());
}

#[test]
fn listen_gelten_takt_fuer_takt_und_wiederholen_sich_nur_wenn_sie_aufgehen() {
    let p = stueck();
    let zwei = json!(["X...x...x...x...", "X...x...x..xx.x."]);
    let (tat, danach) = plane(&p, (1, 4), json!({"kick":{"zeile":zwei}})).unwrap();
    assert_eq!(tat.setzen.len(), 4);
    let anzahl: Vec<usize> = (1..=4).map(|t| noten(&danach, "kick", t).len()).collect();
    assert_eq!(anzahl, [4, 6, 4, 6]);
    // Ein langer Text ist dasselbe wie die Liste.
    let lang = "X...x...x...x... | X...x...x..xx.x.";
    let (gleich, _) = plane(&p, (1, 4), json!({"kick":{"zeile":lang}})).unwrap();
    assert_eq!(gleich, tat);
    let Err(Absage::Ungueltig(satz)) = plane(&p, (1, 3), json!({"kick":{"zeile":zwei}})) else {
        panic!("drei Takte aus zweien gehen nicht auf")
    };
    assert!(
        satz.contains("2 Takte") && satz.contains("1 Thanatos Kick"),
        "{satz}"
    );
}

#[test]
fn toene_anschlag_und_laengen_gehen_je_schritt_und_je_takt() {
    let p = stueck();
    let bass = json!({"zeile":"x...x...x...x...","noten":[{"1":33,"5":36},{"1":40,"13":45}],"velocity":90,"laengen":{"1":1.5}});
    let (_, danach) = plane(&p, (1, 2), json!({"bass":bass})).unwrap();
    let werte = |takt| -> Vec<(i64, i64, i64)> {
        let noten = noten(&danach, "bass", takt);
        let je = noten.iter();
        je.map(|n| (tonhoehe(n), anschlag(n), tick(n, "duration")))
            .collect()
    };
    assert_eq!(
        werte(1),
        [(33, 90, 360), (36, 90, 120), (33, 90, 120), (33, 90, 120)]
    );
    assert_eq!(werte(2)[0], (40, 90, 360));
    assert_eq!(werte(2)[3], (45, 90, 120));
    // Ohne Zeile gilt es für das, was schon steht.
    let (tat, _) = plane(&p, (1, 1), json!({"bass":{"note":45}})).unwrap();
    assert_eq!(tat.setzen.len(), 8);
    assert!(
        tat.setzen
            .iter()
            .all(|n| n["pitch"] == 45 && n["duration"]["tick"] == 120)
    );
    let falsch = json!({"bass":{"zeile":"x...............","noten":{"5":40}}});
    let Err(Absage::Ungueltig(satz)) = plane(&p, (1, 1), falsch) else {
        panic!("Schritt 5 ist leer")
    };
    assert!(satz.contains("Schritt 5 in Takt 1"), "{satz}");
}

#[test]
fn leeren_nimmt_auch_das_feine_weg_und_eine_zeile_daneben_ersetzt_alles() {
    let p = stueck();
    let (tat, danach) = plane(
        &p,
        (1, 1),
        json!({"hat":{"leeren":true,"zeile":"x.x.x.x.x.x.x.x."}}),
    )
    .unwrap();
    assert_eq!(tat.weg, ["h1", "h2", "h3", "h4"]);
    assert_eq!(noten(&danach, "hat", 1).len(), 8);
    assert!(noten(&danach, "hat", 1).iter().all(|n| n["ratchet"] == 1));
    let (tat, danach) = plane(&p, (1, 2), json!({"Fläche":{"leeren":true}})).unwrap();
    assert_eq!(tat.weg, ["p0", "p1", "p2"]);
    assert_eq!(noten(&danach, "pad", 1).len(), 0);
}

/// Gewählt sind nur zwei Schläge mitten im Takt: Davor und danach bleibt alles, was die Zeile dort auch sagt.
#[test]
fn eine_wahl_mitten_im_takt_schreibt_nur_dort() {
    let p = stueck();
    let s = Stueck::lies(&p, None).unwrap();
    let bereich = s.wahl(s.muster[0], (3840 + 960, 3840 + 2880)).unwrap();
    assert_eq!(
        bereich,
        Bereich {
            von: 2,
            bis: 2,
            ab: 20,
            ende: 28
        }
    );
    assert_eq!(bereich.schritte_im_takt(64), Some((5, 12)));
    assert_eq!(
        Bereich::takte(1, 4, 60).schritte_im_takt(60),
        None,
        "das Ende des Musters ist keine Lücke"
    );
    let wunsch = wuensche(&s, &json!({"kick":{"zeile":"................"}}));
    let tat = s.plane(s.muster[0], bereich, &wunsch, String::new).unwrap();
    assert_eq!(tat.weg, ["k11", "k12"]);
    // Hinter dem Ende des Musters liegt nichts; was hineinragt, wird gekürzt.
    assert_eq!(s.wahl(s.muster[0], (15_360, 19_200)), None);
    assert_eq!(
        s.wahl(s.muster[0], (11_520, 23_040)).unwrap(),
        Bereich::takte(4, 4, 64)
    );
}

#[test]
fn eine_spur_findet_man_an_nummer_name_rolle_und_klang() {
    let p = stueck();
    let s = Stueck::lies(&p, None).unwrap();
    let spur = |wort: &str| s.spur(wort, s.muster[0]);
    for (wort, i) in [
        ("2", 1),
        ("bass", 1),
        ("rollt", 1),
        ("Charon", 1),
        ("kick", 0),
        ("hatOpen", 3),
        ("fläche", 2),
        ("acid", 1),
    ] {
        assert_eq!(spur(wort), Ok(i), "{wort}");
    }
    // Zwei Hats: Gemeint ist die, die in diesem Muster spielt. Spielt keine oder jede, wird gefragt.
    assert_eq!(spur("hihat"), Ok(3));
    assert_eq!(s.spur("hihat", s.muster[1]), Ok(4));
    let satz = s
        .spur("hihat", &json!({"notes":[]}))
        .expect_err("beide still");
    assert!(
        satz.contains("4 Hat offen (Thanatos), 5 Ride (Thanatos)"),
        "{satz}"
    );
    let satz = spur("Trompete").expect_err("gibt es nicht");
    assert!(
        satz.contains("1 Thanatos Kick (Thanatos), 2 Rollt (Charon), 3 Fläche"),
        "{satz}"
    );
    assert!(spur("6").is_err() && spur("0").is_err() && spur("").is_err());
}

#[test]
fn ohne_vorbild_klingt_der_grundton_und_sonst_der_naechste_ton_der_spur() {
    let p = stueck();
    let s = Stueck::lies(&p, None).unwrap();
    let (tat, _) = plane(&p, (3, 3), json!({"ride":{"zeile":"x..............."}})).unwrap();
    assert_eq!(tat.setzen[0]["pitch"], 51, "aus Muster 2");
    assert_eq!(tat.setzen[0]["mode"], "oneShot");
    let mut q = p.clone();
    q["patterns"][1]["notes"] = json!([]);
    let (tat, _) = plane(&q, (3, 3), json!({"ride":{"zeile":"x..............."}})).unwrap();
    assert_eq!(
        (tonhoehe(&tat.setzen[0]), tick(&tat.setzen[0], "duration")),
        (51, 240)
    );
    // Genau: jede Note mit Kennung, für sequenzer_noten.
    let (genau, alle) = s.genau(s.muster[0], &s.spuren[3], Bereich::takte(1, 4, 64), 3);
    assert_eq!((genau.len(), alle), (3, 4));
    assert_eq!(genau[1]["note"], "h2");
    assert_eq!(genau[1]["ratchet"], 3);
    let (genau, _) = s.genau(s.muster[0], &s.spuren[3], Bereich::takte(1, 4, 64), 9);
    assert_eq!(genau[3]["schritt"], 9.021);
}

#[test]
fn falsche_zeilen_und_felder_nennen_den_fehler() {
    let lies = |roh: Value| Wunsch::lies(0, &roh, None).expect_err("falsch");
    assert!(lies(json!({"zeile":"x..."})).contains("16 Zeichen"));
    assert!(lies(json!({"zeile":"x...y..........."})).contains("Schritt 5"));
    assert!(lies(json!({"zeile":7})).contains("Text"));
    assert!(lies(json!({"muster":"x"})).contains("muster"));
    assert!(lies(json!({})).contains("nichts zu tun"));
    assert!(lies(json!({"note":128})).contains("von 0 bis 127"));
    assert!(lies(json!({"note":33,"noten":{"1":33}})).contains("nenne eines"));
    assert!(lies(json!({"velocity":{"17":80}})).contains("1 bis 16"));
    assert!(lies(json!({"velocity":0})).contains("von 1 bis 127"));
    assert!(lies(json!({"laengen":0})).contains("laengen"));
    assert!(lies(json!({"leeren":"ja"})).contains("true oder false"));
    // Eine gemeinsame Länge gilt, wo die Spur keine eigene nennt.
    let w = Wunsch::lies(0, &json!({"zeile":"x..............."}), Some(&json!(2))).unwrap();
    assert_eq!(w.laengen, Some(Werte::Alle(2.0)));
    assert_eq!(w.takte(), 1);
}

#[test]
fn ein_deck_hat_seinen_eigenen_sequenzer() {
    let mut p = stueck();
    let global = p["globalSequencer"].clone();
    p["decks"] =
        json!([{"id":"d","address":1,"trackIds":["reverb","bass"],"sequencer":global["state"]}]);
    let s = Stueck::lies(&p, Some("b")).unwrap();
    assert_eq!(s.spuren.len(), 1);
    assert_eq!((s.spuren[0].nr, s.spuren[0].id), (1, "bass"));
    assert!(Stueck::lies(&p, Some("a")).is_err_and(|e| e.contains("Deck a")));
    assert!(Stueck::lies(&json!({}), None).is_err());
}
