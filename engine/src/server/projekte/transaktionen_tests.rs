use super::*;
use crate::projekt::{Note, NoteMode};
use serde_json::{Value, json};

fn fixture() -> Project {
    let mut project = migration::decode(
        &json!({"name":"Transaktion", "sequenzer":{
            "stimmen":4,"musterAlle":vec![vec![vec![false;16];4];8]
        }})
        .to_string(),
        "mcp-transaktion",
    )
    .unwrap();
    let track = project.global_sequencer.as_ref().unwrap().track_ids[0].clone();
    project.patterns[0].length = MusicalTime::ticks(16 * 3840);
    project.patterns[0].notes = (0..4)
        .map(|i| Note {
            id: ObjectId(format!("trans-test:{i}")),
            track_id: track.clone(),
            start: MusicalTime {
                tick: i * 240,
                sub_tick: 31,
            },
            duration: MusicalTime::ticks(120),
            pitch: 60,
            velocity: 100,
            release_velocity: 64,
            mode: NoteMode::Gate,
            ratchet: 1,
            original_start: None,
            ratchet_shape: None,
            flam: None,
            chance: None,
            runde: None,
            silbe: None,
        })
        .collect();
    project.validate().unwrap();
    project
}

fn request(operations: Value, dry: bool) -> Value {
    json!({"tat":"projektTransaktion","titel":"Bass und Fortsetzung","trocken":dry,"operationen":operations})
}

fn move_notes(project: &Project) -> Value {
    json!({"aktion":"notenVerschieben","muster":project.patterns[0].id,
        "spur":project.patterns[0].notes[0].track_id,"vonTick":0,"bisTick":960,"versatzTicks":960})
}

fn folder(name: &str) -> (crate::testordner::Testordner, Project, String) {
    let folder = crate::testordner::Testordner::neu(name);
    let project = fixture();
    let revision =
        schreibe_kanonisch_geprueft_in(&folder, name, &project, Some(REVISION_NEU)).unwrap();
    (folder, project, revision)
}

async fn body(response: Response) -> Value {
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn transaktion_teilabsage_beruehrt_weder_datei_noch_undo() {
    let name = "tx-teilabsage";
    let (folder, project, revision) = folder(name);
    let before = std::fs::read(datei_in(&folder, name).unwrap()).unwrap();
    let reply = respond(
        &folder,
        name,
        &request(
            json!([move_notes(&project),
        {"aktion":"notenVerschieben","muster":"fehlt","vonTick":0,"bisTick":960,"versatzTicks":1}]),
            false,
        ),
        &revision,
        Some(1130),
    );
    assert_eq!(reply.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body(reply).await["fehlendeOperation"], 2);
    assert_eq!(
        std::fs::read(datei_in(&folder, name).unwrap()).unwrap(),
        before
    );
    assert_eq!(bearbeitung::stats(name, Some(1130)).undo_groups, 0);
}

#[tokio::test]
async fn transaktion_trocken_diff_und_ein_undo_fuer_mehrere_operationen() {
    let name = "tx-undo";
    let (folder, project, revision) = folder(name);
    let operations = json!([move_notes(&project),{"aktion":"bereichDuplizieren",
        "muster":project.patterns[0].id,"vonTick":960,"bisTick":1920,"zielTick":3840}]);
    let dry = respond(
        &folder,
        name,
        &request(operations.clone(), true),
        &revision,
        Some(1131),
    );
    assert_eq!(dry.status(), StatusCode::OK);
    let dry = body(dry).await;
    assert_eq!(dry["undoSchritte"], 1);
    assert_eq!(lies_mit_revision_in(&folder, name).unwrap().1, revision);
    assert_eq!(bearbeitung::stats(name, Some(1131)).undo_groups, 0);
    let committed = antwort_bearbeitung_sichern(
        &folder,
        name,
        &request(operations, false).to_string(),
        Some(&revision),
        Some(1131),
    );
    assert_eq!(committed.status(), StatusCode::OK);
    let committed = body(committed).await;
    assert_eq!(committed["diff"], dry["diff"]);
    assert_eq!(committed["schritt"], "Bass und Fortsetzung");
    assert_eq!(committed["bearbeitung"], "gemerkt");
    assert_eq!(bearbeitung::stats(name, Some(1131)).undo_groups, 1);
    let current = lies_kanonisch_in(&folder, name).unwrap().unwrap();
    assert_eq!(current.projekt.patterns[0].notes.len(), 8);
    assert!(
        current.projekt.patterns[0]
            .notes
            .iter()
            .all(|n| n.start.sub_tick == 31)
    );
    let undone = antwort_bearbeitung_sichern(
        &folder,
        name,
        r#"{"tat":"rueckgaengig"}"#,
        Some(&current.revision),
        Some(1131),
    );
    assert_eq!(undone.status(), StatusCode::OK);
    let restored = lies_kanonisch_in(&folder, name).unwrap().unwrap();
    assert_eq!(restored.projekt.patterns, project.patterns);
    assert!(restored.projekt.edit_revision > current.projekt.edit_revision);
    let redone = antwort_bearbeitung_sichern(
        &folder,
        name,
        r#"{"tat":"wiederholen"}"#,
        Some(&restored.revision),
        Some(1131),
    );
    assert_eq!(redone.status(), StatusCode::OK);
    assert_eq!(
        lies_kanonisch_in(&folder, name)
            .unwrap()
            .unwrap()
            .projekt
            .patterns,
        current.projekt.patterns
    );
}

#[tokio::test]
async fn transaktion_alte_revision_und_favorit_schreiben_nichts() {
    let name = "tx-konflikt";
    let (folder, mut project, revision) = folder(name);
    let action = request(json!([move_notes(&project)]), false);
    assert_eq!(
        respond(&folder, name, &action, "fremd", Some(1132)).status(),
        StatusCode::CONFLICT
    );
    project.extensions.insert(
        "favoriteProtection".into(),
        json!({"project":true,"patternIds":[]}),
    );
    let protected =
        schreibe_kanonisch_geprueft_in(&folder, name, &project, Some(&revision)).unwrap();
    let before = std::fs::read(datei_in(&folder, name).unwrap()).unwrap();
    assert_eq!(
        respond(&folder, name, &action, &protected, Some(1132)).status(),
        StatusCode::CONFLICT
    );
    assert_eq!(
        std::fs::read(datei_in(&folder, name).unwrap()).unwrap(),
        before
    );
    assert_eq!(liste_in(&folder).len(), 1, "keine still angelegte Variante");
}

#[test]
fn transaktion_spur_anlegen_kopieren_klang_und_variante() {
    let project = fixture();
    let owner = project.global_sequencer.as_ref().unwrap().id.clone();
    let source = project.patterns[0].notes[0].track_id.clone();
    let TrackContent::Instrument { instrument } = project
        .tracks
        .iter()
        .find(|t| t.id == source)
        .unwrap()
        .content
        .clone()
    else {
        panic!("Instrument")
    };
    let mut changed = instrument.clone();
    changed.root_note = 48;
    let value = request(
        json!([
            {"aktion":"spurAnlegen","besitzer":owner,"id":"track:new","name":"Neu","instrument":instrument},
            {"aktion":"spurKopieren","spur":source,"id":"track:copy","name":"Bass Kopie"},
            {"aktion":"klangAendern","spur":"track:copy","instrument":changed},
            {"aktion":"varianteErstellen","muster":project.patterns[0].id,"name":"Neue Fassung"}
        ]),
        false,
    );
    let planned =
        plan(&project, serde_json::from_value(value).unwrap()).unwrap_or_else(|e| panic!("{e:?}"));
    planned.project.validate().unwrap();
    assert_eq!(planned.project.tracks.len(), project.tracks.len() + 2);
    assert_eq!(planned.project.patterns.len(), project.patterns.len() + 1);
    assert!(
        planned.project.arrangements[0]
            .track_ids
            .contains(&ObjectId("track:new".into()))
    );
    assert!(
        planned.project.arrangements[0]
            .track_ids
            .contains(&ObjectId("track:copy".into()))
    );
    for id in ["track:new", "track:copy"] {
        assert!(
            planned
                .project
                .routes
                .iter()
                .any(|r| r.from == RoutePort::Track(ObjectId(id.into()))
                    && r.to == RoutePort::GlobalSequencer(owner.clone()))
        );
    }
    assert_eq!(planned.project.patterns[0].notes.len(), 8);
    let variant = planned.project.patterns.last().unwrap();
    assert_eq!(variant.name, "Neue Fassung");
    assert_eq!(variant.notes.len(), 8);
    assert_eq!(variant.groove, project.patterns[0].groove);
    assert!(variant.notes.iter().all(|n| {
        !planned.project.patterns[0]
            .notes
            .iter()
            .any(|o| o.id == n.id)
    }));
}

/// Der Ursprungseinsatz wandert mit: Eine quantisierte Note trägt ihren gespielten
/// Einsatz in `original_start`, und die Quantisierung rechnet von ihm aus.
#[test]
fn transaktion_noten_verschieben_nimmt_den_ursprungseinsatz_mit() {
    use crate::projekt::timing::{Quantisierung, Raster, quantisiere};
    let mut project = fixture();
    // Note 0 ohne Ursprung, die übrigen 70 Ticks vor ihrem Rasterplatz gespielt.
    for (i, note) in project.patterns[0].notes.iter_mut().enumerate().skip(1) {
        note.original_start = Some(MusicalTime {
            tick: i as i64 * 240 - 70,
            sub_tick: 7,
        });
    }
    project.validate().unwrap();
    let planned = plan(
        &project,
        serde_json::from_value(request(json!([move_notes(&project)]), false)).unwrap(),
    )
    .unwrap();
    for (vorher, nachher) in project.patterns[0]
        .notes
        .iter()
        .zip(&planned.project.patterns[0].notes)
    {
        assert_eq!(
            nachher.original_start,
            vorher.original_start.map(|t| MusicalTime {
                tick: t.tick + 960,
                sub_tick: t.sub_tick,
            }),
            "{}",
            vorher.id.0
        );
    }
    // Quantisieren mit Stärke 0 setzt jede Note auf ihren Ursprung: jetzt den
    // mitgewanderten. Ohne ihn spränge sie um 960 Ticks zurück.
    let mut noten = planned.project.patterns[0].notes.clone();
    quantisiere(
        &mut noten,
        &Quantisierung {
            start: Some(Raster {
                nenner: 16,
                triole: false,
            }),
            staerke: 0.0,
            ..Quantisierung::default()
        },
    )
    .unwrap();
    for (note, vorher) in noten.iter().zip(&project.patterns[0].notes).skip(1) {
        assert_eq!(
            note.start.tick,
            vorher.original_start.unwrap().tick + 960,
            "{} bleibt an seiner neuen Stelle",
            vorher.id.0
        );
    }
    // Kontrolle am Anfang der Zeitachse: Die Note rückt auf Takt 1, ihr Ursprung
    // fiele davor und liegt darum am Anfang; der Griff selbst ist gültig.
    let mut nach_vorn = move_notes(&project);
    nach_vorn["vonTick"] = json!(240);
    nach_vorn["bisTick"] = json!(480);
    nach_vorn["versatzTicks"] = json!(-240);
    let planned = plan(
        &project,
        serde_json::from_value(request(json!([nach_vorn]), false)).unwrap(),
    )
    .unwrap();
    let note = planned.project.patterns[0]
        .notes
        .iter()
        .find(|n| n.id.0 == "trans-test:1")
        .unwrap();
    assert_eq!(
        note.start,
        MusicalTime {
            tick: 0,
            sub_tick: 31
        }
    );
    assert_eq!(note.original_start, Some(MusicalTime::ZERO));
    planned.project.validate().unwrap();
}

#[test]
fn transaktion_bereichsfehler_ueberlauf_und_unbekanntes_feld_werden_abgelehnt() {
    let project = fixture();
    let valid: Request =
        serde_json::from_value(request(json!([move_notes(&project)]), false)).unwrap();
    let result = plan(&project, valid).unwrap();
    assert_eq!(result.project.patterns[0].notes[0].start.tick, 960);
    // Jede Kontrolle beginnt wieder beim unveraenderten Original.
    for (field, value) in [
        ("bisTick", json!(0)),
        ("versatzTicks", json!(i64::MAX)),
        ("halbtoene", json!(100)),
        ("fremd", json!(true)),
    ] {
        let mut operation = move_notes(&project);
        operation[field] = value;
        let request = serde_json::from_value::<Request>(request(json!([operation]), false));
        assert!(request.is_err() || plan(&project, request.unwrap()).is_err());
    }
}

#[test]
fn ursprungseinsatz_duplizieren_klemmt_nur_vor_null_und_ueberlauf_sagt_ab() {
    let mut project = fixture();
    project.patterns[0].notes[1].original_start = Some(MusicalTime {
        tick: 170,
        sub_tick: 7,
    });
    let operation = json!({"aktion":"bereichDuplizieren","muster":project.patterns[0].id,
        "vonTick":240,"bisTick":480,"zielTick":0});
    let planned = plan(
        &project,
        serde_json::from_value(request(json!([operation]), false)).unwrap(),
    )
    .unwrap();
    let copied = planned.project.patterns[0].notes.last().unwrap();
    assert_eq!(
        copied.start,
        MusicalTime {
            tick: 0,
            sub_tick: 31
        }
    );
    assert_eq!(copied.original_start, Some(MusicalTime::ZERO));
    project.patterns[0].notes[0].original_start = Some(MusicalTime::ticks(9_007_199_254_740_991));
    let error = plan(
        &project,
        serde_json::from_value(request(json!([move_notes(&project)]), false)).unwrap(),
    )
    .err()
    .unwrap();
    assert!(error.1.contains("Zeitachse"), "{error:?}");
}

#[test]
fn transaktion_zu_grosse_undo_grenze_veraendert_nichts() {
    let name = "tx-budget";
    let (folder, mut project, revision) = folder(name);
    let template = project.patterns[0].notes[0].clone();
    // Der Rückgängig-Speicher fasst 16 MiB; jede verschobene Note steht zweimal darin, mit gut 300 Byte.
    const NOTEN: i64 = 60_000;
    project.patterns[0].length = MusicalTime::ticks(3_840 * 20);
    project.patterns[0].notes = (0..NOTEN)
        .map(|i| {
            let mut note = template.clone();
            note.id = ObjectId(format!("budget-note:{i:020}"));
            note.start = MusicalTime::ticks(i);
            note
        })
        .collect();
    let revision =
        schreibe_kanonisch_geprueft_in(&folder, name, &project, Some(&revision)).unwrap();
    let mut operation = move_notes(&project);
    operation["bisTick"] = json!(NOTEN);
    let reply = respond(
        &folder,
        name,
        &request(json!([operation]), false),
        &revision,
        Some(1133),
    );
    assert_eq!(reply.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(lies_mit_revision_in(&folder, name).unwrap().1, revision);
    assert_eq!(bearbeitung::stats(name, Some(1133)).undo_groups, 0);
}

#[test]
fn transaktion_zwei_schreiber_haben_genau_einen_cas_sieger() {
    let name = "tx-zwei-schreiber";
    let (folder, project, revision) = folder(name);
    let operation = request(json!([move_notes(&project)]), false);
    let barrier = std::sync::Barrier::new(2);
    let results = std::thread::scope(|scope| {
        let a = scope.spawn(|| {
            barrier.wait();
            respond(&folder, name, &operation, &revision, Some(1134)).status()
        });
        let b = scope.spawn(|| {
            barrier.wait();
            respond(&folder, name, &operation, &revision, Some(1135)).status()
        });
        [a.join().unwrap(), b.join().unwrap()]
    });
    assert_eq!(results.iter().filter(|s| **s == StatusCode::OK).count(), 1);
    assert_eq!(
        results
            .iter()
            .filter(|s| **s == StatusCode::CONFLICT)
            .count(),
        1
    );
    assert_eq!(
        bearbeitung::stats(name, Some(1134)).undo_groups
            + bearbeitung::stats(name, Some(1135)).undo_groups,
        1
    );
}

#[test]
fn transaktion_spurkopie_mit_automation_wird_nicht_unvollstaendig() {
    let mut project = fixture();
    // Ein zusaetzlicher Arrangementpfad reicht als Kontrolle fuer Teilkopien.
    let source = project.patterns[0].notes[0].track_id.clone();
    let mut arrangement = project.arrangements[0].clone();
    arrangement.id = ObjectId("arrangement:second".into());
    arrangement.track_ids = vec![source.clone()];
    project.arrangements.push(arrangement);
    let request: Request = serde_json::from_value(request(
        json!([
            {"aktion":"spurKopieren","spur":source,"id":"track:copy","name":"Kopie"}
        ]),
        false,
    ))
    .unwrap();
    assert!(
        plan(&project, request)
            .unwrap_err()
            .1
            .contains("unvollstaendig")
    );
}

/// Klang abzweigen legt dem Muster eigene Spuren an: Die Pausen seiner Kettenglieder nennen danach sie. Glieder anderer
/// Muster behalten ihre.
#[test]
fn klang_abzweigen_nimmt_die_pausen_der_kette_mit() {
    let mut project = fixture();
    let branched = project.patterns[0].id.clone();
    let other = project.patterns[1].id.clone();
    let track = project.patterns[0].notes[0].track_id.clone();
    let part = |pattern: &ObjectId| {
        let mut part = crate::projekt::PatternRepeat::new(pattern.clone(), 1);
        part.pauses.push(crate::projekt::ChainPause {
            track_ids: vec![track.clone()],
            from: MusicalTime::ZERO,
            to: MusicalTime::ticks(3840),
        });
        part
    };
    let state = &mut project.global_sequencer.as_mut().unwrap().state;
    state.chain = vec![part(&branched), part(&other)];
    state.chain_enabled = true;
    let request: Request = serde_json::from_value(request(
        json!([{"aktion":"klangAbzweigen","muster":branched}]),
        false,
    ))
    .unwrap();
    let out = plan(&project, request).unwrap().project;
    let own = out.patterns[0].notes[0].track_id.clone();
    assert_ne!(own, track);
    let chain = &out.global_sequencer.as_ref().unwrap().state.chain;
    assert_eq!(chain[0].pauses[0].track_ids, [own]);
    assert_eq!(chain[1].pauses[0].track_ids, [track]);
}

#[tokio::test]
async fn transaktion_vollkopie_klangzweig_und_bewertung_sind_ein_schritt() {
    let name = "tx-varianten";
    let (folder, mut project, revision) = folder(name);
    let source = project.patterns[0].id.clone();
    let target = project.patterns[1].id.clone();
    let track = project.patterns[0].notes[0].track_id.clone();
    let lane: crate::projekt::AutomationLane = serde_json::from_value(json!({
        "id":"test:lane","targetId":track,"parameter":"spurPegel","enabled":true,"mode":"read",
        "points":[{"id":"test:point","at":{"tick":0,"subTick":0},"value":0.5,"curve":"linear"}]
    }))
    .unwrap();
    project.patterns[0].automation_ids.push(lane.id.clone());
    project.automation.push(lane.clone());
    let mut free = lane.clone();
    free.id = ObjectId("test:free".into());
    free.points[0].id = ObjectId("test:free-point".into());
    free.points[0].value = 0.25;
    project.automation.push(free.clone());
    project.tracks.iter_mut().find(|t| t.id == track).unwrap().channel.effects.push(serde_json::from_value(json!({
        "id":"test:effect","kind":"hall","enabled":true,"bypassed":false,"mix":0.2,"beats":1.0,"length":0.3,"damping":0.4,"parameters":{}
    })).unwrap());
    project
        .extensions
        .insert("variantRatings".into(), json!({target.0.clone():5}));
    let revision =
        schreibe_kanonisch_geprueft_in(&folder, name, &project, Some(&revision)).unwrap();
    let before = std::fs::read(datei_in(&folder, name).unwrap()).unwrap();
    let operations = json!([
        {"aktion":"musterKopieren","quelle":source,"ziel":target,"modus":"vollstaendig"},
        {"aktion":"klangAbzweigen","muster":target},
        {"aktion":"bewerten","muster":target,"bewertung":4}
    ]);
    let dry = respond(
        &folder,
        name,
        &request(operations.clone(), true),
        &revision,
        Some(1272),
    );
    assert_eq!(dry.status(), StatusCode::OK, "{}", body(dry).await);
    assert_eq!(
        std::fs::read(datei_in(&folder, name).unwrap()).unwrap(),
        before
    );
    let result = respond(
        &folder,
        name,
        &request(operations, false),
        &revision,
        Some(1272),
    );
    assert_eq!(result.status(), StatusCode::OK, "{}", body(result).await);
    let stored = lies_kanonisch_in(&folder, name).unwrap().unwrap();
    let out = &stored.projekt;
    let copied = out.patterns.iter().find(|p| p.id == target).unwrap();
    assert_eq!(
        out.patterns[0], project.patterns[0],
        "Quelle musikalisch unveraendert"
    );
    assert_eq!(copied.notes.len(), 4);
    assert_eq!(copied.groove, project.patterns[0].groove);
    assert_eq!(copied.length, project.patterns[0].length);
    let clone_id = &copied.notes[0].track_id;
    assert_ne!(clone_id, &track);
    assert_ne!(copied.notes[0].id, project.patterns[0].notes[0].id);
    let cloned = out.tracks.iter().find(|t| &t.id == clone_id).unwrap();
    let original = project.tracks.iter().find(|t| t.id == track).unwrap();
    assert_eq!(cloned.content, original.content);
    assert_eq!(cloned.channel.effects[0].mix, 0.2);
    assert_ne!(cloned.channel.effects[0].id, original.channel.effects[0].id);
    let copied_lane = out
        .automation
        .iter()
        .find(|a| copied.automation_ids.contains(&a.id))
        .unwrap();
    assert_eq!(&copied_lane.target_id, clone_id);
    assert_ne!(copied_lane.id, lane.id);
    assert_ne!(copied_lane.points[0].id, lane.points[0].id);
    assert_eq!(copied_lane.points[0].value, 0.5);
    assert!(
        out.automation
            .iter()
            .any(|a| &a.target_id == clone_id && a.points[0].value == 0.25 && a.id != free.id),
        "freie Spurbahn mitkopiert"
    );
    assert_eq!(out.extensions["variantRatings"][&target.0], 4);
    assert!(
        out.extensions["patternSounds"][&source.0]
            .as_array()
            .unwrap()
            .contains(&json!(track))
    );
    assert!(
        out.routes
            .iter()
            .any(|r| r.from == RoutePort::Track(clone_id.clone()))
    );
    assert!(out.arrangements[0].track_ids.contains(clone_id));
    assert_eq!(bearbeitung::stats(name, Some(1272)).undo_groups, 1);
    let undo = antwort_bearbeitung_sichern(
        &folder,
        name,
        r#"{"tat":"rueckgaengig"}"#,
        Some(&stored.revision),
        Some(1272),
    );
    assert_eq!(undo.status(), StatusCode::OK);
    let restored = lies_kanonisch_in(&folder, name).unwrap().unwrap().projekt;
    assert_eq!(restored.tracks, project.tracks);
    assert_eq!(restored.patterns, project.patterns);
    assert_eq!(restored.automation, project.automation);
    assert_eq!(restored.extensions, project.extensions);
}

#[test]
fn transaktion_nur_noten_nutzt_den_abgezweigten_zielklang() {
    let mut project = fixture();
    let source = project.patterns[0].id.clone();
    let target = project.patterns[1].id.clone();
    project.patterns[1].groove.swing = 0.7;
    let groove = project.patterns[1].groove.clone();
    let operations = json!([
        {"aktion":"klangAbzweigen","muster":target},
        {"aktion":"musterKopieren","quelle":source,"ziel":target,"modus":"nurNoten"}
    ]);
    let result = plan(
        &project,
        serde_json::from_value(request(operations, false)).unwrap(),
    )
    .unwrap();
    let copied = &result.project.patterns[1];
    assert_eq!(copied.groove, groove);
    assert_eq!(copied.name, project.patterns[1].name);
    assert_eq!(copied.notes.len(), project.patterns[0].notes.len());
    assert_ne!(
        copied.notes[0].track_id,
        project.patterns[0].notes[0].track_id
    );
    assert_eq!(copied.notes[0].start, project.patterns[0].notes[0].start);
    assert_eq!(
        copied.notes[0].duration,
        project.patterns[0].notes[0].duration
    );
    assert_eq!(result.project.patterns[0], project.patterns[0]);
}

#[test]
fn transaktion_variantengraph_kopiert_automation_und_bewahrt_die_quelle() {
    let mut project = fixture();
    let source = project.patterns[0].id.clone();
    let target = project.patterns[1].id.clone();
    let track = project.patterns[0].notes[0].track_id.clone();
    let lane: crate::projekt::AutomationLane = serde_json::from_value(json!({
        "id":"plan:lane","targetId":track,"parameter":"spurPegel","enabled":true,"mode":"read",
        "points":[{"id":"plan:point","at":{"tick":0,"subTick":0},"value":0.5,"curve":"linear"}]
    }))
    .unwrap();
    project.patterns[0].automation_ids.push(lane.id.clone());
    project.automation.push(lane.clone());
    project
        .extensions
        .insert("fahrtschleifen".into(), json!({"plan:lane": 960}));
    let operations = json!([
        {"aktion":"musterKopieren","quelle":source,"ziel":target,"modus":"vollstaendig"},
        {"aktion":"klangAbzweigen","muster":target}
    ]);
    let result = plan(
        &project,
        serde_json::from_value(request(operations, true)).unwrap(),
    )
    .unwrap();
    result.project.validate().unwrap();
    let copied = &result.project.patterns[1];
    let copied_lane = result
        .project
        .automation
        .iter()
        .find(|a| copied.automation_ids.contains(&a.id))
        .unwrap();
    assert_ne!(copied.notes[0].track_id, track);
    assert_eq!(copied_lane.target_id, copied.notes[0].track_id);
    assert_ne!(copied_lane.id, lane.id);
    assert_ne!(copied_lane.points[0].id, lane.points[0].id);
    assert_eq!(copied_lane.points[0].value, lane.points[0].value);
    // Der Schleifenvermerk geht durch Kopie und Abzweigung mit; die Zwischenkennung bleibt nicht liegen.
    let mut schleifen = json!({"plan:lane": 960});
    schleifen[copied_lane.id.0.as_str()] = json!(960);
    assert_eq!(result.project.extensions["fahrtschleifen"], schleifen);
    assert_eq!(result.project.patterns[0], project.patterns[0]);
    assert_eq!(
        result.project.extensions["patternSounds"][&source.0][0],
        json!(track)
    );
}

#[test]
fn transaktion_bewertung_ist_metadatum_und_absagen_sind_unteilbar() {
    let project = fixture();
    let target = project.patterns[0].id.clone();
    let command = request(
        json!([{"aktion":"bewerten","bewertung":5,"art":"final"}]),
        false,
    );
    let result = plan(&project, serde_json::from_value(command).unwrap()).unwrap();
    assert_eq!(result.project.edit_revision, project.edit_revision);
    assert_eq!(result.project.extensions["variantFamily"]["rating"], 5);
    assert_eq!(result.project.patterns, project.patterns);
    let rerate = plan(
        &result.project,
        serde_json::from_value(request(json!([{"aktion":"bewerten","bewertung":3}]), false))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        rerate.project.extensions["variantFamily"]["kind"], "final",
        "ohne art keine Umklassifizierung"
    );
    assert_eq!(rerate.project.extensions["variantFamily"]["rating"], 3);
    for operation in [
        json!({"aktion":"bewerten","muster":target,"bewertung":6}),
        json!({"aktion":"bewerten","muster":"fehlt","bewertung":1}),
        json!({"aktion":"musterKopieren","quelle":target,"ziel":target,"modus":"vollstaendig"}),
        json!({"aktion":"klangAbzweigen","muster":"fehlt"}),
    ] {
        let command = request(json!([operation]), false);
        assert!(plan(&project, serde_json::from_value(command).unwrap()).is_err());
    }
}

#[test]
fn transaktion_musterklang_an_und_teilabsage() {
    let mut project = fixture();
    crate::projekt::geraete::tat(
        &mut project,
        &json!({"tat":"geraetAnlegen","art":"acidbass","besitzer":"global"}),
        0x1955_0003,
    )
    .unwrap();
    let target = project.patterns[1].id.clone();
    let result = plan(
        &project,
        serde_json::from_value(request(
            json!([{"aktion":"musterKlang","muster":target,"an":true}]),
            false,
        ))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(result.diff[0]["aktion"], json!("musterKlang"));
    assert_eq!(result.diff[0]["geraete"], json!(["Charon"]));
    assert_eq!(result.project.tracks, project.tracks);
    assert!(crate::projekt::geraete::musterklang::aktiv(&result.project));
    let doppelt = plan(
        &project,
        serde_json::from_value(request(
            json!([
                {"aktion":"musterKlang","muster":target,"an":true},
                {"aktion":"musterKlang","muster":target,"an":true}
            ]),
            false,
        ))
        .unwrap(),
    );
    assert!(
        matches!(doppelt, Err((2, _))),
        "die zweite Operation sagt ab"
    );
}

#[test]
fn transaktion_musterkopie_vollstaendig_nimmt_den_klang_je_muster_mit() {
    let mut project = fixture();
    let g = crate::projekt::geraete::tat(
        &mut project,
        &json!({"tat":"geraetAnlegen","art":"acidbass","besitzer":"global"}),
        0x1955_0004,
    )
    .unwrap()
    .felder["geraet"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (m1, m2, m3) = (
        project.patterns[0].id.clone(),
        project.patterns[1].id.clone(),
        project.patterns[2].id.clone(),
    );
    crate::projekt::geraete::tat(
        &mut project,
        &json!({"tat":"geraetWerte","geraet":g,"muster":m1,"werte":{"bass":{"filter.baseHz":420.0}}}),
        0,
    )
    .unwrap();
    crate::projekt::geraete::tat(
        &mut project,
        &json!({"tat":"musterKlang","muster":m3,"an":true}),
        0,
    )
    .unwrap();
    let eintrag = |p: &Project, m: &ObjectId| {
        p.extensions["musterKlang"]
            .pointer(&format!("/muster/{}", m.0))
            .cloned()
    };
    let kopie = |quelle: &ObjectId, ziel: &ObjectId, modus: &str| {
        plan(
            &project,
            serde_json::from_value(request(
                json!([{"aktion":"musterKopieren","quelle":quelle,"ziel":ziel,"modus":modus}]),
                false,
            ))
            .unwrap(),
        )
        .unwrap()
        .project
    };
    let voll = kopie(&m1, &m2, "vollstaendig");
    assert!(eintrag(&voll, &m1).is_some());
    assert_eq!(
        eintrag(&voll, &m2),
        eintrag(&voll, &m1),
        "die Kopie trägt den Klang der Quelle"
    );
    assert_eq!(
        eintrag(&voll, &m2).and_then(|k| k
            .pointer(&format!("/geraete/{g}/spuren/{g}:bass/werte/filter.baseHz"))
            .cloned()),
        Some(json!(420.0))
    );
    // Eine Quelle ohne eigenen Klang nimmt dem Ziel seinen (es klingt dann wie sie im Grundklang).
    let ohne = kopie(&m2, &m3, "vollstaendig");
    assert_eq!(eintrag(&ohne, &m3), None);
    assert_eq!(
        eintrag(&ohne, &m1),
        eintrag(&project, &m1),
        "die Quelle bleibt"
    );
    // Kontrolle: nur Noten kopiert keinen Klang.
    let noten = kopie(&m1, &m2, "nurNoten");
    assert_eq!(eintrag(&noten, &m2), None);
    assert_eq!(
        noten.extensions["musterKlang"],
        project.extensions["musterKlang"]
    );
}

/// Eine vollständige Kopie spielt so schnell wie ihre Quelle: mit deren eigenem Tempo, und ohne eines wieder im
/// Grundtempo. Nur Noten kopiert lässt dem Ziel seins.
#[test]
fn eine_kopie_nimmt_das_tempo_ihrer_quelle_mit() {
    let mut alle = vec![vec![vec![false; 16]; 4]; 8];
    alle[0][0][0] = true;
    let mut project = migration::migrate(
        &json!({"sequenzer":{"stimmen":4,"bpm":134,"musterAlle":alle}}),
        "kopie-tempo",
    )
    .unwrap();
    let tempo_von = |p: &Project, i: usize| p.patterns[i].tempo_bpm;
    project.patterns[0].tempo_bpm = Some(159.4);
    project.patterns[2].tempo_bpm = Some(99.0);
    let ids: Vec<ObjectId> = project.patterns.iter().map(|m| m.id.clone()).collect();
    let kopie = |quelle: usize, ziel: usize, modus: &str| {
        let auftrag = request(
            json!([{"aktion":"musterKopieren","quelle":ids[quelle],"ziel":ids[ziel],"modus":modus}]),
            false,
        );
        plan(&project, serde_json::from_value(auftrag).unwrap())
            .unwrap()
            .project
    };
    assert_eq!(tempo_von(&kopie(0, 1, "vollstaendig"), 1), Some(159.4));
    assert_eq!(tempo_von(&kopie(1, 2, "vollstaendig"), 2), None);
    assert_eq!(tempo_von(&kopie(0, 2, "nurNoten"), 2), Some(99.0));
    assert_eq!(tempo_von(&kopie(0, 1, "nurNoten"), 1), None);
}
