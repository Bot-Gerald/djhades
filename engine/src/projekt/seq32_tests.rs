use super::*;
use serde_json::json;

fn legacy(voices: usize, active: usize, deck: bool) -> Value {
    let mut rows = vec![vec![false; crate::audio::SCHRITTE]; voices];
    rows[voices - 1][0] = true;
    let seq = json!({"bpm":120,"stimmen":active,"muster":rows,
        "klaenge":vec!["kick"; voices]});
    if deck {
        json!({"decks":[{"deck":"b","inhalt":"sequenzer","sequenzer":seq}]})
    } else {
        json!({"sequenzer":seq})
    }
}

#[test]
fn migration_speichern_oeffnen_und_rasterexport_bis_64() {
    for voices in [16, 17, 31, 32, 33, 63, 64] {
        for deck in [false, true] {
            let p = migration::migrate(&legacy(voices, voices, deck), "grenzen").unwrap();
            p.validate().unwrap();
            let (owner, tracks) = if deck {
                let d = p.decks.iter().find(|d| d.address == 1).unwrap();
                (&d.id, &d.track_ids)
            } else {
                let g = p.global_sequencer.as_ref().unwrap();
                (&g.id, &g.track_ids)
            };
            assert_eq!(tracks.len(), voices);
            let grid = migration::export_seq(&p, owner).unwrap();
            assert_eq!(grid["stimmen"], json!(voices));
            assert_eq!(grid["slots"][0]["muster"].as_array().unwrap().len(), voices);
            assert_eq!(grid["slots"][0]["muster"][voices - 1][0], true);
            let saved = serde_json::to_string(&p).unwrap();
            let reloaded = migration::decode(&saved, "neuladen").unwrap();
            assert_eq!(serde_json::to_string(&reloaded).unwrap(), saved);
            assert_eq!(p.schema_version, 3);
            // Geschrieben wird ab der 33. Stimme Version 4: Ein Leser von Version 3 nimmt
            // höchstens 32 an und hielte die Datei für beschädigt.
            assert_eq!(
                p.noetige_schema_version(),
                if voices > 32 { 4 } else { 3 },
                "{voices} Stimmen"
            );
            let plan =
                planung::compile_sequencer_render_at(&reloaded, deck.then_some(1), 1, 48_000)
                    .unwrap();
            let ereignisse = plan.timeline.event_count();
            let mut ohne = legacy(voices, voices, deck);
            let reihe = if deck {
                &mut ohne["decks"][0]["sequenzer"]["muster"][voices - 1][0]
            } else {
                &mut ohne["sequenzer"]["muster"][voices - 1][0]
            };
            *reihe = json!(false);
            let p_ohne = migration::migrate(&ohne, "ohne-schritt").unwrap();
            let plan_ohne =
                planung::compile_sequencer_render_at(&p_ohne, deck.then_some(1), 1, 48_000)
                    .unwrap();
            assert!(
                ereignisse > plan_ohne.timeline.event_count(),
                "{voices} Spuren: der Schritt der letzten Spur fehlt im Plan ({ereignisse} Ereignisse mit, {} ohne)",
                plan_ohne.timeline.event_count()
            );
            let pcm = crate::audio::mustervorhoeren::rendere_roh(plan, &[], &mut || false).unwrap();
            assert!(
                pcm.iter().any(|x| x.abs() > 0.01),
                "{voices} Spuren: die letzte Spur steht im Plan, klingt aber nicht"
            );
        }
    }
}

#[test]
fn schema4_wird_wirklich_geschrieben_und_ohne_breite_wieder_schema3() {
    let folder = crate::testordner::Testordner::neu("schema4-rueckweg");
    let path = folder.join("projekt.json");
    let wide = migration::migrate(&legacy(33, 33, false), "schema4-rueckweg").unwrap();
    let written: Value = serde_json::from_str(&ablage::save_locked(&path, &wide).unwrap()).unwrap();
    assert_eq!(written["schemaVersion"], 4);
    let mut loaded = ablage::load(&path, "schema4-rueckweg").unwrap().project;
    assert_eq!(loaded.schema_version, 4);
    let removed = loaded
        .global_sequencer
        .as_mut()
        .unwrap()
        .track_ids
        .pop()
        .unwrap();
    loaded.tracks.retain(|t| t.id != removed);
    for pattern in &mut loaded.patterns {
        pattern.notes.retain(|n| n.track_id != removed);
    }
    for arrangement in &mut loaded.arrangements {
        arrangement.track_ids.retain(|id| id != &removed);
    }
    loaded.routes.retain(|r| {
        r.from != RoutePort::Track(removed.clone()) && r.to != RoutePort::Track(removed.clone())
    });
    let written: Value =
        serde_json::from_str(&ablage::save_locked(&path, &loaded).unwrap()).unwrap();
    assert_eq!(written["schemaVersion"], 3);
    let small = ablage::load(&path, "schema4-rueckweg").unwrap().project;
    assert_eq!(small.schema_version, 3);
    assert_eq!(small.global_sequencer.unwrap().track_ids.len(), 32);
    assert!(!std::fs::read_dir(&folder).unwrap().any(|e| {
        e.unwrap()
            .file_name()
            .to_string_lossy()
            .contains(".damaged-")
    }));
}

#[test]
fn migration_und_kanonische_validierung_weisen_65_ab() {
    for deck in [false, true] {
        assert!(
            migration::migrate(&legacy(65, 64, deck), "reihen")
                .unwrap_err()
                .contains("64")
        );
        assert!(
            migration::migrate(&legacy(16, 65, deck), "anzahl")
                .unwrap_err()
                .contains("64")
        );
        let mut p = migration::migrate(&legacy(64, 64, deck), "kanonisch").unwrap();
        let mut track = p
            .tracks
            .iter()
            .find(|t| matches!(t.content, TrackContent::Instrument { .. }))
            .unwrap()
            .clone();
        track.id = ObjectId("probe:extra".into());
        let id = track.id.clone();
        p.tracks.push(track);
        if deck {
            p.decks
                .iter_mut()
                .find(|d| d.address == 1)
                .unwrap()
                .track_ids
                .push(id);
        } else {
            p.global_sequencer.as_mut().unwrap().track_ids.push(id);
        }
        assert!(p.validate().unwrap_err().contains("64"));
        assert!(migration::decode(&serde_json::to_string(&p).unwrap(), "datei").is_err());
    }
}

#[test]
fn migration_bewahrt_alte_kleine_projekte_trotz_16er_klanglisten() {
    let mut raw = legacy(4, 4, false);
    raw["sequenzer"]["klaenge"] = json!(vec!["kick"; 16]);
    let p = migration::migrate(&raw, "alt-klein").unwrap();
    assert_eq!(p.global_sequencer.as_ref().unwrap().track_ids.len(), 4);
    // Eine tatsächliche Erweiterung jenseits von 16 Stimmen bleibt auch dann erhalten,
    // wenn die zusätzliche Spur keine gesetzten Schritte hat.
    raw["sequenzer"]["klaenge"] = json!(vec!["kick"; 17]);
    let p = migration::migrate(&raw, "neu-klein").unwrap();
    assert_eq!(p.global_sequencer.as_ref().unwrap().track_ids.len(), 17);
}

#[test]
fn altes_16_spuren_projekt_rendert_nach_speichern_bitgleich() {
    let p = migration::migrate(&legacy(16, 16, false), "render").unwrap();
    let saved = serde_json::to_string(&p).unwrap();
    let loaded = migration::decode(&saved, "render-neu").unwrap();
    let render = |p: &Project| {
        let plan = planung::compile_sequencer_render(p, 1, 48_000).unwrap();
        crate::audio::mustervorhoeren::rendere_roh(plan, &[], &mut || false).unwrap()
    };
    let before = render(&p);
    assert!(
        before.iter().any(|x| x.abs() > 0.01),
        "Kontrolle gegen Stille"
    );
    assert_eq!(before, render(&loaded));
    assert_eq!(p.global_sequencer.as_ref().unwrap().track_ids.len(), 16);
}

#[test]
fn freeze_thaw_erhaelt_patterns_noten_laengen_anschlag_und_spurzuordnung() {
    for voices in [32, 64] {
        for deck in [false, true] {
            for one_track in [false, true] {
                let mut p =
                    migration::migrate(&legacy(voices, voices, deck), "freeze-http-rundlauf")
                        .unwrap();
                let first_track = if deck {
                    &p.decks.iter().find(|d| d.address == 1).unwrap().track_ids[0]
                } else {
                    &p.global_sequencer.as_ref().unwrap().track_ids[0]
                }
                .clone();
                let pattern = p.patterns.iter_mut().find(|m| !m.notes.is_empty()).unwrap();
                pattern.length = MusicalTime {
                    tick: 7681,
                    sub_tick: 31,
                };
                pattern.notes[0].start = MusicalTime {
                    tick: 241,
                    sub_tick: 17,
                };
                pattern.notes[0].duration = MusicalTime {
                    tick: 721,
                    sub_tick: 33,
                };
                pattern.notes[0].velocity = 91;
                pattern.notes[0].release_velocity = 37;
                pattern.notes[0].original_start = Some(MusicalTime::ticks(239));
                let mut other = pattern.notes[0].clone();
                other.id = ObjectId("freeze-http:zweite-note".into());
                other.track_id = first_track.clone();
                other.pitch = 64;
                other.velocity = 73;
                other.duration = MusicalTime::ticks(193);
                pattern.notes.push(other);
                if one_track {
                    pattern.automation_ids.clear();
                }
                let id = pattern.id.clone();
                p.validate().unwrap();
                let frozen = seq_freeze::freeze(
                    &p,
                    &id,
                    one_track.then_some(&first_track),
                    "r1",
                    "freeze.wav",
                    96_000,
                    "http-rundlauf",
                )
                .unwrap();
                assert_ne!(frozen.patterns, p.patterns);
                // Wie PUT /seq-freeze: Projekt im JSON-Value, danach kanonisches Speichern/Laden.
                let response = json!({"projekt": frozen});
                let folder = crate::testordner::Testordner::neu("freeze-http-rundlauf");
                let path = folder.join("projekt.json");
                let from_response: Project =
                    serde_json::from_value(response["projekt"].clone()).unwrap();
                ablage::save_locked(&path, &from_response).unwrap();
                let loaded = ablage::load(&path, "freeze-http-rundlauf").unwrap().project;
                let thawed = seq_freeze::thaw(&loaded, &id).unwrap();
                assert_eq!(
                    thawed.patterns, p.patterns,
                    "{voices} Stimmen, Deck={deck}, Spur={one_track}"
                );
                assert_eq!(thawed.tracks, p.tracks);
                assert_eq!(thawed.routes, p.routes);
                assert_eq!(thawed.sources, p.sources);
                assert_eq!(thawed.tempo, p.tempo);
                assert_eq!(thawed.global_sequencer, p.global_sequencer);
                assert_eq!(thawed.decks, p.decks);
                let response = json!({"projekt": thawed});
                assert_ne!(
                    serde_json::to_string(&p.patterns).unwrap(),
                    serde_json::to_string(&response["projekt"]["patterns"]).unwrap(),
                    "ein Textvergleich scheitert allein an der Schluesselreihenfolge"
                );
                let back: Project = serde_json::from_value(response["projekt"].clone()).unwrap();
                assert_eq!(back.patterns, p.patterns);
            }
        }
    }
}

#[test]
fn seq_varianten_instrumentbus_rendert_linearen_pegel_und_unabhaengigen_trim() {
    let mut p = migration::migrate(&legacy(1, 1, false), "varianten-automation").unwrap();
    p.automation.clear();
    let pattern = &mut p.patterns[0];
    pattern.notes[0].start = MusicalTime {
        tick: 241,
        sub_tick: 17,
    };
    pattern.notes[0].duration = MusicalTime {
        tick: 720,
        sub_tick: 31,
    };
    pattern.notes[0].velocity = 110;
    pattern.groove = Groove {
        swing: 0.63,
        humanize_ms: 3.0,
        humanize_velocity: 0.04,
        seed: 7,
        shuffle: None,
    };
    let track_id = pattern.notes[0].track_id.clone();
    let lane_id = ObjectId("varianten:pegel".into());
    pattern.automation_ids = vec![lane_id.clone()];
    p.automation.push(AutomationLane {
        id: lane_id,
        target_id: track_id.clone(),
        effect_id: None,
        parameter: "linearGain".into(),
        enabled: true,
        mode: AutomationMode::Read,
        rhythmus: None,
        points: vec![
            AutomationPoint {
                id: ObjectId("varianten:punkt-a".into()),
                at: MusicalTime::ZERO,
                value: 1.0,
                curve: "linear".into(),
            },
            AutomationPoint {
                id: ObjectId("varianten:punkt-b".into()),
                at: MusicalTime::ticks(1920),
                value: 1.0,
                curve: "linear".into(),
            },
        ],
    });
    let render = |project: &Project| {
        let plan = planung::compile_sequencer_render(project, 1, 48_000).unwrap();
        crate::audio::mustervorhoeren::rendere_roh(plan, &[], &mut || false)
    };
    let full = render(&p).unwrap();
    let peak = |pcm: &[f32]| pcm.iter().fold(0.0_f32, |peak, v| peak.max(v.abs()));
    assert!(peak(&full) > 0.01, "Kontrolle gegen Stille");
    let saved = serde_json::to_string(&p).unwrap();
    assert_eq!(
        full,
        render(&migration::decode(&saved, "varianten-neuladen").unwrap()).unwrap()
    );
    for point in &mut p.automation[0].points {
        point.value = 0.5;
    }
    let half = render(&p).unwrap();
    assert!(
        (peak(&half) / peak(&full) - 0.5).abs() < 1e-5,
        "lineare Bahn muss den PCM-Pegel halbieren"
    );
    p.tracks
        .iter_mut()
        .find(|t| t.id == track_id)
        .unwrap()
        .channel
        .trim_db = -12.0;
    let trimmed = render(&p).unwrap();
    assert!((peak(&trimmed) / peak(&half) - 10.0_f32.powf(-12.0 / 20.0)).abs() < 1e-5);
    for point in &mut p.automation[0].points {
        point.value = 0.0;
    }
    assert_eq!(
        peak(&render(&p).unwrap()),
        0.0,
        "Nullautomation ist wirklich stumm"
    );
    p.automation[0].parameter = "gainDb".into();
    for point in &mut p.automation[0].points {
        point.value = -9.0;
    }
    // Die Bahn bleibt wirkungslos und steht als Hinweis im Protokoll: derselbe PCM wie ohne sie.
    let mit_unbekannter_bahn = render(&p).unwrap();
    p.automation[0].enabled = false;
    assert_eq!(
        mit_unbekannter_bahn,
        render(&p).unwrap(),
        "dB ist kein Instrumentbus-Automationsziel und bleibt wirkungslos"
    );
}
