use super::{CallbackData, CallbackEventKind, compile_arrangement_pattern_plan, compile_project};
use crate::projekt::bearbeitung::{Strukturwunsch, strukturieren};
use crate::projekt::*;

fn at(quarters: f64) -> MusicalTime {
    MusicalTime::from_quarters(quarters).unwrap()
}

fn projekt(kurve: &str, fenster: &[(f64, f64, f64)]) -> Project {
    let raw = serde_json::json!({"v":2,"tempo":120,"spuren":[{}],"clips":[{
        "id":"audio","pfad":"q.wav","spur":0,"startTakt":0,"laengeTakte":6,"dauerS":20
    }]});
    let mut p = migration::migrate(&raw, "quellfenster").unwrap();
    let mut spur = p.tracks[0].clone();
    spur.id = ObjectId("automationsspur".into());
    spur.content = TrackContent::Automation;
    p.arrangements[0].track_ids.push(spur.id.clone());
    p.automation.push(AutomationLane {
        id: ObjectId("quellbahn".into()),
        target_id: p.tracks[0].id.clone(),
        effect_id: None,
        rhythmus: None,
        parameter: "spurPegel".into(),
        enabled: true,
        mode: AutomationMode::Read,
        points: [(0.0, 0.2), (4.0, 0.8), (8.0, 0.4)]
            .into_iter()
            .enumerate()
            .map(|(i, (q, value))| AutomationPoint {
                id: ObjectId(format!("punkt-{i}")),
                at: at(q),
                value,
                curve: kurve.into(),
            })
            .collect(),
    });
    for (i, &(start, duration, offset)) in fenster.iter().enumerate() {
        let mut clip = p.clips[0].clone();
        clip.id = ObjectId(format!("clip-{i}"));
        clip.track_id = spur.id.clone();
        clip.start = at(start);
        clip.duration = at(duration);
        clip.fades = Fades::default();
        clip.content = ClipContent::Automation {
            automation_id: p.automation[0].id.clone(),
            offset: at(offset),
        };
        p.clips.push(clip);
    }
    p.tracks.push(spur);
    p.validate().unwrap();
    p
}

fn offset(p: &Project, id: &ObjectId) -> MusicalTime {
    match p.clips.iter().find(|c| &c.id == id).unwrap().content {
        ClipContent::Automation { offset, .. } => offset,
        _ => panic!("Automationsinstanz erwartet"),
    }
}

#[test]
fn zwei_quellfenster_rechnen_echte_kurven_und_stereo_pcm() {
    for kurve in ["linear", "gehalten", "exponentiell"] {
        let p = projekt(kurve, &[(0.0, 2.0, 1.0), (4.0, 2.0, 5.0)]);
        let quelle = p.automation[0].clone();
        let plan = compile_arrangement_pattern_plan(&p, 48_000).unwrap();
        let mut bus = crate::schnitt::gruppenbus::Gruppenbus::neu(
            &p,
            48_000,
            plan.arrangement_automation,
            &[],
        )
        .unwrap();
        let bericht = bus.pegelbericht();
        let mut referenz = crate::audio::arrangementkanal::KanonischerKanal::neu(
            &p.tracks[0].channel,
            48_000,
            120.0,
        )
        .unwrap();
        let index = bus
            .index(&super::InstrumentBusAdresse {
                track: p.tracks[0].id.clone(),
                pfad: vec![],
            })
            .unwrap();
        let mut eingang = vec![(0.0, 0.0); bus.anzahl()];
        let mut aus = vec![(0.0, 0.0); 1];
        for frame in 0..144_000u64 {
            let q = frame as f64 / 24_000.0;
            let quellzeit = if q < 2.0 {
                Some(1.0 + q)
            } else if q >= 4.0 {
                Some(5.0 + q - 4.0)
            } else {
                None
            };
            let erwartet = quellzeit.map_or(1.0, |q| {
                automation::wert_zur_zeit(&quelle.points, at(q)).unwrap()
            }) as f32;
            if let Some((_, wert)) = bericht.werte(frame).next() {
                assert!(quellzeit.is_some());
                assert!((wert.ist - erwartet).abs() < 1e-6, "{kurve}, Frame{frame}");
            } else {
                assert!(
                    quellzeit.is_none(),
                    "Aktives Fenster fehlt im Produktionsbericht"
                );
            }
            eingang[index] = (0.25, -0.125);
            bus.schritt(frame, &eingang, &mut aus).unwrap();
            referenz.linear_gain(erwartet);
            let soll = referenz.schritt(0.25, -0.125);
            assert!(
                (aus[0].0 - soll.0).abs() < 1e-6 && (aus[0].1 - soll.1).abs() < 1e-6,
                "{kurve}, Stereo-PCM Frame{frame}: {:?} vs {soll:?}",
                aus[0]
            );
        }
        assert_eq!(
            p.automation[0], quelle,
            "Keine Instanz darf die gemeinsame Quelle umschreiben"
        );
    }
}

#[test]
fn diskreter_randwert_zwischen_auf_und_nach_quellpunkten_ist_eindeutig() {
    for offset_q in [0.0, 1.0, 4.0, 7.999, 9.0] {
        let p = projekt("exponentiell", &[(0.0, 0.001, offset_q)]);
        let plan = compile_project(&p, 48_000).unwrap();
        let events = &plan.global_arrangement.events;
        let starts: Vec<_> = events
            .iter()
            .filter(|e| e.frame == 0 && e.template.kind == CallbackEventKind::Automation)
            .collect();
        assert_eq!(
            starts.len(),
            1,
            "Genau ein Anfangswert bei Quelloffset{offset_q}"
        );
        let CallbackData::Automation { value, .. } = starts[0].template.data else {
            unreachable!()
        };
        let soll = automation::wert_zur_zeit(&p.automation[0].points, at(offset_q)).unwrap() as f32;
        assert_eq!(value, soll);
        let clip_start = events
            .iter()
            .find(|e| {
                e.template.kind == CallbackEventKind::ClipStart
                    && e.template.identity.container == starts[0].template.identity.container
            })
            .unwrap();
        assert_ne!(
            starts[0].template.identity, clip_start.template.identity,
            "Randereignis besitzt eigene Identitaet"
        );
        let ids: Vec<_> = events
            .iter()
            .filter(|e| e.template.kind == CallbackEventKind::Automation)
            .map(|e| e.template.identity)
            .collect();
        for (i, id) in ids.iter().enumerate() {
            assert!(
                !ids[..i].contains(id),
                "Jedes Automationsereignis besitzt eine eigene Identitaet"
            );
        }
    }
}

#[test]
fn fronttrim_split_und_zeitentnahme_bewahren_lokale_quelle() {
    let mut p = projekt("linear", &[(0.0, 8.0, 1.0), (10.0, 2.0, 4.0)]);
    let quelle = p.automation[0].clone();
    let id = p.clips[1].id.clone();
    strukturieren(
        &mut p,
        &Strukturwunsch::BlattTrimmen {
            pfad: vec![],
            clip: id.clone(),
            start: at(1.0),
            duration: at(6.0),
        },
    )
    .unwrap();
    assert_eq!(offset(&p, &id), at(2.0));
    let tat = Strukturwunsch::schnitt_wunsch(
        &serde_json::json!({"tat":"clipTeilen","clip":id,"beiTakt":0.75}),
    )
    .unwrap();
    strukturieren(&mut p, &tat).unwrap();
    let rechts = p
        .clips
        .iter()
        .find(|c| c.track_id == p.tracks[1].id && c.start == at(3.0))
        .unwrap();
    assert!(matches!(rechts.content, ClipContent::Automation { offset, .. } if offset == at(4.0)));
    let vorher = p.clone();
    strukturieren(
        &mut p,
        &Strukturwunsch::ZeitEntfernen {
            von: at(4.0),
            bis: at(5.0),
        },
    )
    .unwrap();
    assert_eq!(p.automation[0], quelle);
    let fenster: Vec<_> = p
        .clips
        .iter()
        .filter(|c| c.track_id == p.tracks[1].id)
        .map(|c| (c.start, c.duration, offset(&p, &c.id)))
        .collect();
    assert!(fenster.contains(&(at(3.0), at(1.0), at(4.0))));
    assert!(fenster.contains(&(at(4.0), at(2.0), at(6.0))));
    assert!(
        fenster.contains(&(at(9.0), at(2.0), at(4.0))),
        "Andere Instanz rueckt, ihr Quellfenster bleibt"
    );
    let tx = bearbeitung::difference(&vorher, &p).unwrap();
    let nachher = p.clone();
    bearbeitung::apply(&mut p, &tx.backward).unwrap();
    p.edit_revision = vorher.edit_revision;
    // Projektlisten sind im kanonischen Inhalt nach Kennung sortiert; ihre Reihenfolge ist bedeutungslos.
    assert_eq!(
        bearbeitung::inhalt(&p),
        bearbeitung::inhalt(&vorher),
        "Undo stellt denselben kanonischen Projektinhalt wieder her"
    );
    bearbeitung::apply(&mut p, &tx.forward).unwrap();
    p.edit_revision = nachher.edit_revision;
    assert_eq!(
        bearbeitung::inhalt(&p),
        bearbeitung::inhalt(&nachher),
        "Redo stellt denselben kanonischen Projektinhalt wieder her"
    );
}

#[test]
fn save_reload_ebene_und_legacy_schnitt_erhalten_subticks() {
    let mut p = projekt("linear", &[(0.0, 2.0, 1.0)]);
    let id = p.clips[1].id.clone();
    if let ClipContent::Automation { offset, .. } = &mut p.clips[1].content {
        offset.sub_tick = 123;
    }
    let erwartet = offset(&p, &id);
    let ordner = crate::testordner::Testordner::neu("quellfenster-save");
    let pfad = ordner.join("projekt.json");
    {
        let _lock = ablage::acquire_project_lock(&pfad).unwrap();
        ablage::save_locked(&pfad, &p).unwrap();
    }
    let geladen = ablage::load(&pfad, "save").unwrap().project;
    assert_eq!(geladen, p);
    let ebene = navigation::ebene(&geladen, &[]).unwrap();
    let sicht = serde_json::to_value(&ebene).unwrap();
    assert_eq!(
        sicht["clips"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == id.0)
            .unwrap()["content"]["offset"]["subTick"],
        123
    );
    let mut alt = migration::export_cut_v2(&p).unwrap();
    alt["clips"][0]["db"] = serde_json::json!(-3);
    migration::merge_cut_v2(&mut p, &alt, "legacy").unwrap();
    assert_eq!(offset(&p, &id), erwartet);
    let mut raw = serde_json::to_value(&p).unwrap();
    raw["clips"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|c| c["id"] == id.0)
        .unwrap()["content"]
        .as_object_mut()
        .unwrap()
        .remove("offset");
    let alt: Project = serde_json::from_value(raw).unwrap();
    assert_eq!(
        offset(&alt, &id),
        MusicalTime::ZERO,
        "Alte Dokumente starten am Quellanfang"
    );
}

#[test]
fn negative_und_ueberlaufende_fenster_bleiben_atomare_absagen() {
    let mut p = projekt("linear", &[(1.0, 2.0, 0.0)]);
    let id = p.clips[1].id.clone();
    let vorher = p.clone();
    assert!(
        strukturieren(
            &mut p,
            &Strukturwunsch::BlattTrimmen {
                pfad: vec![],
                clip: id,
                start: at(0.0),
                duration: at(3.0)
            }
        )
        .is_err()
    );
    assert_eq!(p, vorher);
    for offset in [
        MusicalTime::ticks(-1),
        MusicalTime::ticks(i64::MAX),
        MusicalTime {
            tick: 9_007_199_254_740_991,
            sub_tick: u32::MAX,
        },
    ] {
        let mut ungueltig = vorher.clone();
        if let ClipContent::Automation { offset: o, .. } = &mut ungueltig.clips[1].content {
            *o = offset;
        }
        assert!(ungueltig.validate().is_err());
        assert!(compile_project(&ungueltig, 48_000).is_err());
    }
}

#[test]
fn letzte_entfernte_instanz_wird_keine_freie_rootbahn() {
    let mut p = projekt("linear", &[(1.0, 1.0, 4.0)]);
    let mut root = p.automation[0].clone();
    root.id = ObjectId("rootbahn".into());
    for point in &mut root.points {
        point.id.0.push_str("-root");
    }
    p.automation.push(root.clone());
    let vorher = p.clone();
    strukturieren(
        &mut p,
        &Strukturwunsch::ZeitEntfernen {
            von: at(1.0),
            bis: at(2.0),
        },
    )
    .unwrap();
    assert!(!p.automation.iter().any(|a| a.id.0 == "quellbahn"));
    assert!(
        p.automation.iter().any(|a| a.id == root.id),
        "Die freie Rootbahn bleibt ein eigener Weg"
    );
    let plan = compile_arrangement_pattern_plan(&p, 48_000).unwrap();
    assert!(
        plan.arrangement_automation.is_empty(),
        "Keine verwaiste Quellinstanz im Compiler"
    );
    let bus =
        crate::schnitt::gruppenbus::Gruppenbus::neu(&p, 48_000, plan.arrangement_automation, &[])
            .unwrap();
    let wert = bus.pegelbericht().werte(0).next().unwrap().1.ist;
    assert!(
        (wert - root.points[0].value as f32).abs() < 1e-6,
        "Nur die Rootbahn, kein Produkt mit verwaister Quelle"
    );
    let tx = bearbeitung::difference(&vorher, &p).unwrap();
    bearbeitung::apply(&mut p, &tx.backward).unwrap();
    p.edit_revision = vorher.edit_revision;
    // Undo vergleicht hier fachlichen Inhalt; Objektlisten haben keine Reihenfolgesemantik.
    assert_eq!(
        bearbeitung::inhalt(&p),
        bearbeitung::inhalt(&vorher),
        "Undo holt Quelle und letzte Instanz im kanonischen Inhalt zusammen zurueck"
    );
}

#[test]
fn andere_arrangements_und_pattern_bewahren_die_gemeinsame_quelle() {
    for pattern in [false, true] {
        let mut p = projekt("exponentiell", &[(1.0, 1.0, 4.0)]);
        let quelle = p.automation[0].clone();
        if pattern {
            p.patterns.push(Pattern {
                id: ObjectId("muster".into()),
                name: "Andere Quellinstanz".into(),
                owner_id: None,
                length: at(8.0),
                notes: Noten::default(),
                groove: Groove::default(),
                automation_ids: vec![quelle.id.clone()],
                tempo_bpm: None,
            });
        } else {
            let mut innen = p.arrangements[0].clone();
            innen.id = ObjectId("innen".into());
            innen.track_ids = vec![p.tracks[1].id.clone()];
            let mut clip = p.clips[1].clone();
            clip.id = ObjectId("andere-instanz".into());
            clip.arrangement_id = innen.id.clone();
            p.arrangements.push(innen);
            p.clips.push(clip);
        }
        p.validate().unwrap();
        strukturieren(
            &mut p,
            &Strukturwunsch::ZeitEntfernen {
                von: at(1.0),
                bis: at(2.0),
            },
        )
        .unwrap();
        assert_eq!(
            p.automation[0], quelle,
            "Quelle fuer anderen Nutzer muss vollstaendig erhalten bleiben"
        );
        let plan = compile_arrangement_pattern_plan(&p, 48_000).unwrap();
        let bus = crate::schnitt::gruppenbus::Gruppenbus::neu(
            &p,
            48_000,
            plan.arrangement_automation,
            &[],
        )
        .unwrap();
        assert!(
            bus.pegelbericht().werte(0).next().is_none(),
            "Erhaltene Quelle darf im Root nicht frei wirken"
        );
    }
}
