//! Chance und Runde in der Datei.
use super::*;
use serde_json::json;

fn projekt() -> Project {
    migration::migrate(
        &json!({"sequenzer":{"stimmen":4,"bpm":120,"muster":[[true],[true],[],[true]]}}),
        "zufall-datei",
    )
    .unwrap()
}

/// Legt im ersten Muster eine Fahrt mit einem Punkt an.
fn fahre(p: &mut Project, spur: &ObjectId, effect_id: Option<ObjectId>, regler: &str, value: f64) {
    let id = ObjectId("zufall:bahn".into());
    p.patterns[0].automation_ids.push(id.clone());
    p.automation.push(AutomationLane {
        id,
        target_id: spur.clone(),
        effect_id,
        parameter: regler.into(),
        enabled: true,
        mode: AutomationMode::Read,
        points: vec![AutomationPoint {
            id: ObjectId("zufall:punkt".into()),
            at: MusicalTime::ZERO,
            value,
            curve: "linear".into(),
        }],
        rhythmus: None,
    });
}

/// Schreibt wie die Engine und gibt den Text der Datei zurück.
fn sichere(pfad: &std::path::Path, p: &Project) -> (String, Value) {
    let text = ablage::save_locked(pfad, p).unwrap();
    let wert = serde_json::from_str(&text).unwrap();
    (text, wert)
}

#[test]
fn version_5_nur_mit_chance_oder_runde_und_danach_wieder_die_datei_von_frueher() {
    let ordner = crate::testordner::Testordner::neu("zufall-version");
    let pfad = ordner.join("projekt.json");
    let ohne = projekt();
    let (gestern, wert) = sichere(&pfad, &ohne);
    assert_eq!(wert["schemaVersion"], 3);
    for feld in ["\"chance\"", "\"runde\""] {
        assert!(!gestern.contains(feld), "{feld} steht nur, wenn es gilt");
    }

    for (chance, runde) in [
        (Some(60), None),
        (None, Some(Rundenwahl { a: 2, b: 4 })),
        (Some(1), Some(Rundenwahl { a: 8, b: 8 })),
    ] {
        let mut mit = ohne.clone();
        let note = &mut mit.patterns[0].notes[0];
        (note.chance, note.runde) = (chance, runde);
        let (_, wert) = sichere(&pfad, &mit);
        assert_eq!(wert["schemaVersion"], 5, "{chance:?} {runde:?}");
        let mut gelesen = ablage::load(&pfad, "zufall-datei").unwrap().project;
        assert_eq!(gelesen.schema_version, 5);
        let note = &mut gelesen.patterns[0].notes[0];
        assert_eq!((note.chance, note.runde), (chance, runde));
        (note.chance, note.runde) = (None, None);
        assert_eq!(sichere(&pfad, &gelesen).0, gestern, "der Rückweg");
    }
}

#[test]
fn was_nicht_klingen_kann_kommt_nicht_in_die_datei() {
    let pruefe = |chance, a, b| {
        let mut p = projekt();
        let note = &mut p.patterns[0].notes[0];
        (note.chance, note.runde) = (chance, Some(Rundenwahl { a, b }));
        p.validate()
    };
    assert!(pruefe(Some(1), 1, 1).is_ok());
    assert!(pruefe(Some(99), 8, 8).is_ok());
    for (chance, a, b) in [
        (Some(0), 1, 2),
        (Some(100), 1, 2),
        (None, 0, 2),
        (None, 3, 2),
        (None, 1, 9),
        (None, 0, 0),
    ] {
        assert!(pruefe(chance, a, b).is_err(), "{chance:?} {a}:{b}");
    }
}

/// Was Kette, Mix und Effekte tragen.
#[test]
fn auch_kette_mix_und_spaete_effektregler_heben_die_version() {
    fn ablauf(p: &mut Project) -> &mut SequencerState {
        &mut p.global_sequencer.as_mut().unwrap().state
    }
    fn mix(p: &mut Project) -> &mut seqmix::SeqMix {
        ablauf(p).mix.get_or_insert_default()
    }
    let ordner = crate::testordner::Testordner::neu("zufall-version-kette");
    let pfad = ordner.join("projekt.json");
    let mut ohne = projekt();
    let (muster, spur) = (
        ablauf(&mut ohne).playing_pattern_id.clone(),
        ohne.global_sequencer.as_ref().unwrap().track_ids[0].clone(),
    );
    ablauf(&mut ohne).chain = vec![PatternRepeat::new(muster, 2)];
    mix(&mut ohne).regler.insert("duck.attackMs".into(), 3.0);
    mix(&mut ohne)
        .spuren
        .insert(spur.0.clone(), seqmix::SeqMixSpur::default());
    let mut echo = spureffekte::effekt_fuer_test(EffectKind::TapeEcho, 1.0, &[], &[]);
    let spaet = |name: &str| {
        let tafel = spureffekte::spurtafel(EffectKind::TapeEcho).unwrap();
        tafel.regler(name).is_some_and(|r| r.spaeter)
    };
    echo.parameters.retain(|name, _| !spaet(name));
    let spurplatz = ohne.tracks.iter().position(|t| t.id == spur).unwrap();
    ohne.tracks[spurplatz].channel.effects = vec![echo];
    assert_eq!(sichere(&pfad, &ohne).1["schemaVersion"], 3);
    let echo = Some(ohne.tracks[spurplatz].channel.effects[0].id.clone());
    let mut gefahren = ohne.clone();
    fahre(&mut gefahren, &spur, echo.clone(), "mix", 0.4);
    let (_, datei) = sichere(&pfad, &gefahren);
    assert_eq!(
        datei["schemaVersion"], 3,
        "eine Fahrt auf mix braucht keine neuere Schemaversion"
    );

    let pause = ChainPause {
        track_ids: vec![spur.clone()],
        from: MusicalTime::ZERO,
        to: MusicalTime::ticks(960),
    };
    type Tat<'a> = (&'a str, &'a dyn Fn(&mut Project));
    let taten: [Tat; 6] = [
        ("der Name eines Teils", &|p| {
            ablauf(p).chain[0].name = Some("Aufbau".into());
        }),
        ("eine Pause", &|p| {
            ablauf(p).chain[0].pauses = vec![pause.clone()];
        }),
        ("ein neuer Tafelregler", &|p| {
            mix(p).regler.insert("duck.velocity".into(), 1.0);
        }),
        ("die Pumplänge einer Spur", &|p| {
            mix(p).spuren.get_mut(&spur.0).unwrap().duck_laenge = 1.5;
        }),
        ("ein später Effektregler", &|p| {
            let echo = &mut p.tracks[spurplatz].channel.effects[0];
            echo.parameters.insert("headOne".into(), json!(0.4));
        }),
        ("eine Fahrt auf ihn, ohne dass er am Effekt steht", &|p| {
            fahre(p, &spur, echo.clone(), "headOne", 0.4);
        }),
    ];
    for (was, tat) in taten {
        let mut mit = ohne.clone();
        tat(&mut mit);
        assert_eq!(sichere(&pfad, &mit).1["schemaVersion"], 5, "{was}");
    }
}

/// Eine Fahrt, die einem Teil des Stücks gehört: Ein Leser von Version 5 läse die Kette und löschte die Fahrt beim nächsten
/// Sichern.
#[test]
fn eine_fahrt_im_stueck_hebt_auf_version_6_und_geht_wieder_zurueck() {
    let ordner = crate::testordner::Testordner::neu("zufall-version-stueckfahrt");
    let pfad = ordner.join("projekt.json");
    let mut ohne = projekt();
    let state = &mut ohne.global_sequencer.as_mut().unwrap().state;
    state.chain = vec![PatternRepeat::new(state.playing_pattern_id.clone(), 2)];
    let fahrt = ChainSweep {
        parameter: "clubfilter.position".into(),
        points: vec![ChainSweepPoint {
            at: MusicalTime::ZERO,
            value: -0.6,
            curve: "exponentiell".into(),
        }],
    };
    for (name, version) in [(None, 3), (Some("Aufbau".to_string()), 5)] {
        ohne.global_sequencer.as_mut().unwrap().state.chain[0].name = name;
        let (gestern, wert) = sichere(&pfad, &ohne);
        assert_eq!(wert["schemaVersion"], version);
        assert!(!gestern.contains("sweeps"));
        let mut mit = ohne.clone();
        mit.global_sequencer.as_mut().unwrap().state.chain[0].sweeps = vec![fahrt.clone()];
        assert_eq!(sichere(&pfad, &mit).1["schemaVersion"], 6);
        let mut gelesen = ablage::load(&pfad, "zufall-datei").unwrap().project;
        let teil = &mut gelesen.global_sequencer.as_mut().unwrap().state.chain[0];
        assert_eq!(
            std::mem::take(&mut teil.sweeps),
            std::slice::from_ref(&fahrt)
        );
        assert_eq!(sichere(&pfad, &gelesen).0, gestern, "der Rückweg");
    }
    // Der Sequenzer eines Decks zählt genauso.
    let mut deck = ohne.clone();
    let mut state = ohne.global_sequencer.as_ref().unwrap().state.clone();
    state.chain[0].sweeps = vec![fahrt];
    deck.decks[3].sequencer = Some(state);
    assert_eq!(deck.noetige_schema_version(), 6);
}

/// Die Weite einer Spur: Ein Leser von Version 5 läse den Mix und löschte sie beim nächsten Sichern.
#[test]
fn die_weite_einer_spur_hebt_auf_version_6_und_geht_wieder_zurueck() {
    let ordner = crate::testordner::Testordner::neu("zufall-version-weite");
    let pfad = ordner.join("projekt.json");
    let mut ohne = projekt();
    let spur = ohne.global_sequencer.as_ref().unwrap().track_ids[0]
        .0
        .clone();
    let stelle = |p: &mut Project, breite: f64, weite: f64| {
        let mix = &mut p.global_sequencer.as_mut().unwrap().state.mix;
        let zug = seqmix::SeqMixSpur {
            breite,
            weite,
            ..Default::default()
        };
        mix.get_or_insert_default().spuren.insert(spur.clone(), zug);
    };
    stelle(&mut ohne, 1.4, 0.0);
    let (gestern, wert) = sichere(&pfad, &ohne);
    assert_eq!(wert["schemaVersion"], 3);
    assert!(!gestern.contains("weite"));
    let mut mit = ohne.clone();
    stelle(&mut mit, 1.4, 0.4);
    assert_eq!(sichere(&pfad, &mit).1["schemaVersion"], 6);
    let mut gelesen = ablage::load(&pfad, "zufall-datei").unwrap().project;
    let mix = gelesen.global_sequencer.as_ref().unwrap().state.mix.clone();
    assert_eq!(mix.unwrap().spuren[&spur].weite, 0.4);
    stelle(&mut gelesen, 1.4, 0.0);
    assert_eq!(sichere(&pfad, &gelesen).0, gestern, "der Rückweg");
    // Der Sequenzer eines Decks zählt genauso.
    let mut deck = ohne.clone();
    deck.decks[3].sequencer = Some(mit.global_sequencer.unwrap().state);
    assert_eq!(deck.noetige_schema_version(), 6);
}

/// Eine Note, die ihre Silbe nennt: Ein Leser von Version 6 verlöre sie still, und die Melodie sänge ein Wort.
#[test]
fn eine_silbe_hebt_auf_version_7_und_geht_wieder_zurueck() {
    let ordner = crate::testordner::Testordner::neu("zufall-version-silbe");
    let pfad = ordner.join("projekt.json");
    let ohne = projekt();
    let (gestern, wert) = sichere(&pfad, &ohne);
    assert_eq!(wert["schemaVersion"], 3);
    assert!(!gestern.contains("\"silbe\""));
    for silbe in [1, 64] {
        let mut mit = ohne.clone();
        mit.patterns[0].notes[0].silbe = Some(silbe);
        assert_eq!(sichere(&pfad, &mit).1["schemaVersion"], 7);
        let mut gelesen = ablage::load(&pfad, "zufall-datei").unwrap().project;
        let note = &mut gelesen.patterns[0].notes[0];
        assert_eq!(note.silbe.take(), Some(silbe));
        assert_eq!(sichere(&pfad, &gelesen).0, gestern, "der Rückweg");
    }
    for silbe in [0, 65] {
        let mut p = ohne.clone();
        p.patterns[0].notes[0].silbe = Some(silbe);
        assert!(p.validate().is_err(), "Silbe {silbe} gibt es nicht");
    }
}

/// Am Gerät selbst begrenzt er sie nur, und ein Regler, den er nicht kennt, ist ihm gültig und stumm: Beides lässt die
/// Version stehen.
#[test]
fn eine_spaete_stufe_in_fahrt_oder_musterklang_hebt_die_version() {
    let ordner = crate::testordner::Testordner::neu("zufall-version-stufe");
    let pfad = ordner.join("projekt.json");
    let mut p = projekt();
    let anlegen = json!({"tat":"geraetAnlegen","art":"monosynth","besitzer":"global"});
    geraete::tat(&mut p, &anlegen, 0x2284).unwrap();
    let geraet = geraete::lesen(&p).unwrap().unwrap().liste[0].id.clone();
    let muster = p.patterns[0].id.0.clone();
    let track = p.tracks.last_mut().unwrap();
    let spur = track.id.clone();
    let TrackContent::Instrument { instrument } = &mut track.content else {
        panic!("Lethe liegt auf einer Instrumentspur");
    };
    instrument
        .parameters
        .insert("lethe.phaseMode".into(), json!(5.0));
    assert_eq!(sichere(&pfad, &p).1["schemaVersion"], 3, "am Gerät");

    for (regler, wert, version) in [
        ("lethe.phaseMode", 4.0, 3),
        ("lethe.phaseMode", 5.0, 5),
        ("lethe.lfoDamping", 0.4, 3),
    ] {
        let mut mit = p.clone();
        fahre(&mut mit, &spur, None, regler, wert);
        let (_, datei) = sichere(&pfad, &mit);
        assert_eq!(datei["schemaVersion"], version, "Fahrt {regler} {wert}");
    }

    // Beim Einschalten übernimmt ein Muster den vollen Satz des Geräts, also auch die späte Stufe.
    let an = json!({"tat":"musterKlang","muster":muster,"an":true});
    geraete::tat(&mut p, &an, 0).unwrap();
    assert_eq!(sichere(&pfad, &p).1["schemaVersion"], 5, "Klang je Muster");
    let klang = p.extensions.get_mut("musterKlang").unwrap();
    let satz = &mut klang["muster"][&muster]["geraete"][&geraet]["spuren"][&spur.0]["werte"];
    assert_eq!(satz["lethe.phaseMode"], 5.0);
    satz["lethe.phaseMode"] = json!(4.0);
    assert_eq!(sichere(&pfad, &p).1["schemaVersion"], 3, "eine alte Stufe");
}

/// Dasselbe für die Kehle „Chor“ von Kokytos, die erste Stufe, die erst ein Leser von Version 7 kennt.
#[test]
fn der_chor_in_fahrt_oder_musterklang_hebt_auf_version_7() {
    let ordner = crate::testordner::Testordner::neu("zufall-version-chor");
    let pfad = ordner.join("projekt.json");
    let mut p = projekt();
    let anlegen = json!({"tat":"geraetAnlegen","art":"slicer","besitzer":"global"});
    geraete::tat(&mut p, &anlegen, 0x2501).unwrap();
    let muster = p.patterns[0].id.0.clone();
    let track = p.tracks.last_mut().unwrap();
    let spur = track.id.clone();
    let TrackContent::Instrument { instrument } = &mut track.content else {
        panic!("Kokytos liegt auf einer Instrumentspur");
    };
    instrument
        .parameters
        .insert("slice.stretch".into(), json!(4.0));
    assert_eq!(sichere(&pfad, &p).1["schemaVersion"], 3, "am Gerät");
    for (wert, version) in [(3.0, 3), (4.0, 7)] {
        let mut mit = p.clone();
        fahre(&mut mit, &spur, None, "slice.stretch", wert);
        let (_, datei) = sichere(&pfad, &mit);
        assert_eq!(datei["schemaVersion"], version, "Fahrt auf {wert}");
    }
    let an = json!({"tat":"musterKlang","muster":muster,"an":true});
    geraete::tat(&mut p, &an, 0).unwrap();
    assert_eq!(sichere(&pfad, &p).1["schemaVersion"], 7, "Klang je Muster");
}

/// Eine von Hand gezeichnete Kick: Ein Leser von Version 7 führe dort die Fahrt aus ihren Reglern. Solange der Schalter
/// aus ist, sind die Punkte stumm, und die Version bleibt: Sie stehen in jedem Stück mit einem Kit von Thanatos.
/// Rückweg: Ausgeschaltet ist die Datei Byte für Byte die von davor.
#[test]
fn eine_gezeichnete_kick_hebt_auf_version_8_und_geht_wieder_zurueck() {
    let ordner = crate::testordner::Testordner::neu("zufall-version-kick");
    let pfad = ordner.join("projekt.json");
    let mut p = projekt();
    let anlegen = json!({"tat":"geraetAnlegen","art":"clubdrums","besitzer":"global"});
    geraete::tat(&mut p, &anlegen, 0x2507).unwrap();
    let muster = p.patterns[0].id.0.clone();
    let stelle = |p: &mut Project, wert: f64| -> ObjectId {
        for track in &mut p.tracks {
            if let TrackContent::Instrument { instrument } = &mut track.content
                && instrument.name == "vcokick"
            {
                let regler = &mut instrument.parameters;
                assert_eq!(regler["vcokick.curveMode"], 0.0, "ab Werk aus");
                assert!(regler["vcokick.curveSemitones3"].as_f64().unwrap() > 0.0);
                regler.insert("vcokick.curveMode".into(), json!(wert));
                return track.id.clone();
            }
        }
        panic!("Thanatos bringt seine Kick mit");
    };
    // Dasselbe Stück ohne die elf Regler. Es steht schon bei 6: Die Spuren eines neuen Kits bringen ihre Weite mit.
    let mut ohne = p.clone();
    for track in &mut ohne.tracks {
        if let TrackContent::Instrument { instrument } = &mut track.content {
            let regler = &mut instrument.parameters;
            regler.retain(|kennung, _| !kennung.starts_with("vcokick.curve"));
        }
    }
    let davor = sichere(&pfad, &ohne).1["schemaVersion"].clone();
    assert_ne!(davor, 8, "ohne die Regler");
    let (gestern, wert) = sichere(&pfad, &p);
    assert_eq!(wert["schemaVersion"], davor, "ausgeschaltet");
    let mut an = p.clone();
    let spur = stelle(&mut an, 1.0);
    assert_eq!(sichere(&pfad, &an).1["schemaVersion"], 8, "gezeichnet");
    let mut gelesen = ablage::load(&pfad, "zufall-datei").unwrap().project;
    let track = gelesen.tracks.iter_mut().find(|t| t.id == spur).unwrap();
    let TrackContent::Instrument { instrument } = &mut track.content else {
        panic!("eine Instrumentspur");
    };
    instrument
        .parameters
        .insert("vcokick.curveMode".into(), json!(0.0));
    assert_eq!(sichere(&pfad, &gelesen).0, gestern, "der Rückweg");
    // Eine Fahrt auf einem Punkt ist ohne den Schalter stumm, eine auf dem Schalter nicht.
    for (regler, wert, version) in [
        ("vcokick.curveSemitones3", 20.0, davor),
        ("vcokick.curveMode", 1.0, json!(8)),
    ] {
        let mut mit = p.clone();
        fahre(&mut mit, &spur, None, regler, wert);
        let (_, datei) = sichere(&pfad, &mit);
        assert_eq!(datei["schemaVersion"], version, "Fahrt auf {regler}");
    }
    // Klang je Muster: Nur dieses Muster zeichnet, die Spur selbst nicht.
    let ein = json!({"tat":"musterKlang","muster":muster,"an":true});
    geraete::tat(&mut an, &ein, 0).unwrap();
    for track in &mut an.tracks {
        if let TrackContent::Instrument { instrument } = &mut track.content {
            instrument.parameters.remove("vcokick.curveMode");
        }
    }
    assert_eq!(sichere(&pfad, &an).1["schemaVersion"], 8, "Klang je Muster");
}

/// Diese Arten stehen in Dateien der Versionen 3 und 4. Eine neue kommt hier nie dazu: Ihr Dokument wird Version 5, weil
/// das Laden eines älteren Pakets an ihr scheitert.
#[test]
fn die_effektarten_von_frueher_heben_die_version_nicht() {
    for art in [
        "echo",
        "hall",
        "filter",
        "saturation",
        "compressor",
        "distortionChain",
        "movement",
        "gate",
        "clubFilter",
        "tapeEcho",
        "amplifier",
        "frequencyShifter",
        "grainCloud",
    ] {
        let art: EffectKind = serde_json::from_value(json!(art)).unwrap();
        assert!(art.kennt_version_4(), "{art:?}");
    }
}
