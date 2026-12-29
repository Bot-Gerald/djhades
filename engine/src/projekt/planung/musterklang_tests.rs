//! Klang je Muster im Plan: das Klang-Ereignis am Anfang jedes Musterfensters, nur mit
//! `extensions.musterKlang`, vor Fahrten und Noten; das Aufholen nach Sprung, Planstart und nahtloser
//! Übernahme.

use super::compiler::IndexedEvent;
use super::*;
use crate::projekt::{MusicalTime, NoteMode, ObjectId, PatternRepeat, Project};
use serde_json::json;

const RATE: u32 = 48_000;

/// Ein Projekt mit Charon, Kette aus den ersten zwei Mustern, Charon-Ton am Anfang beider Muster. `eigen`: Muster 2
/// trägt einen eigenen Klang (Filter 2000 Hz).
fn projekt(eigen: bool) -> (Project, ObjectId, ObjectId) {
    let mut alle = vec![vec![vec![false; 16]; 4]; 8];
    for stimme in 0..4 {
        alle[0][stimme][stimme * 4] = true;
        alle[1][stimme][stimme * 4] = true;
    }
    let mut p = crate::projekt::migration::migrate(
        &json!({"sequenzer":{"stimmen":4,"bpm":120,"musterAlle":alle}}),
        "planung-musterklang",
    )
    .expect("Sequenzerprojekt");
    let e = crate::projekt::geraete::tat(
        &mut p,
        &json!({"tat":"geraetAnlegen","art":"acidbass","besitzer":"global"}),
        0x1955_0002,
    )
    .expect("Charon");
    let geraet = e.felder["geraet"]["id"].as_str().unwrap().to_string();
    let charon = ObjectId(format!("{geraet}:bass"));
    let global = p.global_sequencer.as_ref().unwrap();
    let (m1, m2) = (
        global.state.pattern_ids[0].clone(),
        global.state.pattern_ids[1].clone(),
    );
    for (nr, m) in [&m1, &m2].into_iter().enumerate() {
        let muster = p.patterns.iter_mut().find(|x| &x.id == m).unwrap();
        let mut n = muster.notes[0].clone();
        n.id = ObjectId(format!("mk-charon-{nr}"));
        n.track_id = charon.clone();
        n.start = MusicalTime::ZERO;
        n.duration = MusicalTime::ticks(480);
        n.pitch = 36;
        n.mode = NoteMode::Gate;
        muster.notes.push(n);
    }
    let state = &mut p.global_sequencer.as_mut().unwrap().state;
    state.chain = vec![
        PatternRepeat::new(m1.clone(), 1),
        PatternRepeat::new(m2.clone(), 1),
    ];
    state.chain_enabled = true;
    state.playing = true;
    if eigen {
        crate::projekt::geraete::tat(
            &mut p,
            &json!({"tat":"geraetWerte","geraet":geraet,"muster":m2,"werte":{"bass":{"filter.baseHz":2000}}}),
            0,
        )
        .expect("Wert im Muster");
    }
    p.validate().unwrap();
    (p, m1, m2)
}

fn ist_klang(e: &IndexedEvent) -> bool {
    matches!(e.template.data, CallbackData::Klang { .. })
}

fn platz(e: &CallbackEvent) -> Option<u8> {
    match e.data {
        CallbackData::Klang { platz } => Some(platz),
        _ => None,
    }
}

/// Ereignisse ohne Ordnungszahl (die rückt mit `ORDER_KLANG` um eins), für den Vergleich mit und ohne Teilbaum.
fn beschreibe(events: &[IndexedEvent]) -> Vec<String> {
    events
        .iter()
        .map(|e| {
            format!(
                "{}:{:?}:{:?}:{:?}",
                e.frame, e.template.kind, e.template.data, e.template.identity
            )
        })
        .collect()
}

/// Ohne Teilbaum kein Klang-Ereignis, weder live noch im Render, und keine Tafel im Renderplan. Mit Teilbaum
/// genau ein Klang-Ereignis je Musterfenster, am Fensteranfang, mit dem Platz des Musters — und sonst
/// dieselben Ereignisse. Am Fensteranfang steht der Klang vor den Noten desselben Frames.
#[test]
fn ein_klangereignis_je_fenster_nur_mit_teilbaum() {
    let (ohne, _, _) = projekt(false);
    let (mit, m1, m2) = projekt(true);
    let plan_ohne = compile_project(&ohne, RATE).unwrap();
    let plan_mit = compile_project(&mit, RATE).unwrap();
    let tl_ohne = plan_ohne.global_sequencer.as_ref().unwrap();
    let tl_mit = plan_mit.global_sequencer.as_ref().unwrap();
    assert!(
        !tl_ohne.events.iter().any(ist_klang),
        "ohne Teilbaum kein Klang-Ereignis"
    );
    let klaenge: Vec<_> = tl_mit.events.iter().filter(|e| ist_klang(e)).collect();
    assert_eq!(
        klaenge.len(),
        2,
        "ein Klang je Fenster (Kette aus zwei Mustern)"
    );
    let ids = &mit.global_sequencer.as_ref().unwrap().state.pattern_ids;
    let platz_von = |m: &ObjectId| ids.iter().position(|id| id == m).unwrap() as u8;
    let fenster2 = tl_mit
        .frame_at(mit.patterns.iter().find(|p| p.id == m1).unwrap().length)
        .unwrap();
    assert_eq!(klaenge[0].frame, 0);
    assert_eq!(
        klaenge[0].template.data,
        CallbackData::Klang {
            platz: platz_von(&m1)
        }
    );
    assert_eq!(klaenge[1].frame, fenster2, "framegenau am Fensteranfang");
    assert_eq!(
        klaenge[1].template.data,
        CallbackData::Klang {
            platz: platz_von(&m2)
        }
    );
    // Sonst dieselben Ereignisse (Ordnungszahlen ausgenommen; ihre Reihenfolge bleibt).
    let rest: Vec<IndexedEvent> = tl_mit
        .events
        .iter()
        .filter(|e| !ist_klang(e))
        .copied()
        .collect();
    assert_eq!(beschreibe(&rest), beschreibe(&tl_ohne.events));
    // Vor den Noten desselben Frames.
    for k in &klaenge {
        let stelle = tl_mit
            .events
            .iter()
            .position(|e| std::ptr::eq(e, *k))
            .unwrap();
        assert!(
            tl_mit.events[..stelle]
                .iter()
                .filter(|e| e.frame == k.frame)
                .all(|e| !matches!(
                    e.template.kind,
                    CallbackEventKind::NoteOn | CallbackEventKind::TriggerOn
                )),
            "der Klang steht vor den Anschlaegen seines Frames"
        );
        assert!(
            tl_mit.events[stelle..]
                .iter()
                .any(|e| e.frame == k.frame && e.template.kind == CallbackEventKind::NoteOn),
            "Kontrolle: am Fensteranfang schlaegt der Charon an"
        );
    }
    // Der Render: zwei Durchläufe, vier Fenster, vier Klänge; ohne Teilbaum keiner und keine Tafel.
    let r_ohne = compile_sequencer_render(&ohne, 2, RATE).unwrap();
    let r_mit = compile_sequencer_render(&mit, 2, RATE).unwrap();
    assert!(r_ohne.muster_klang.is_none());
    assert!(!r_ohne.timeline.events.iter().any(ist_klang));
    assert!(r_mit.muster_klang.is_some());
    assert_eq!(
        r_mit
            .timeline
            .events
            .iter()
            .filter(|e| ist_klang(e))
            .count(),
        4
    );
}

fn erster_block(planer: &mut BlockPlanner) -> Vec<CallbackEvent> {
    let mut payload = CallbackPayload::with_capacity(4096);
    planer.plan_block(0, 128, &mut payload).unwrap();
    payload.events().to_vec()
}

/// Aufholen: Ein Sprung mitten ins zweite Muster, ein Planstart dort und eine nahtlose Übernahme dort tragen
/// den Satz des zweiten Musters im ersten Block, bei Offset 0. Ein Sprung genau auf den Fensteranfang bringt
/// ihn genau einmal. Kontrolle: Ohne Teilbaum holt nichts auf.
#[test]
fn sprung_planstart_und_uebernahme_holen_den_klang_auf() {
    let (mit, m1, m2) = projekt(true);
    let ids = mit
        .global_sequencer
        .as_ref()
        .unwrap()
        .state
        .pattern_ids
        .clone();
    let platz2 = ids.iter().position(|id| id == &m2).unwrap() as u8;
    let laenge1 = mit.patterns.iter().find(|p| p.id == m1).unwrap().length;
    let mitten = MusicalTime::ticks(laenge1.tick + 960);
    let zeitlinie = || {
        compile_project(&mit, RATE)
            .unwrap()
            .global_sequencer
            .unwrap()
    };

    // Sprung mitten ins zweite Muster.
    let mut planer = BlockPlanner::new(zeitlinie()).unwrap();
    planer.seek(mitten).unwrap();
    let ev = erster_block(&mut planer);
    let klaenge: Vec<_> = ev
        .iter()
        .filter_map(|e| platz(e).map(|p| (e.sample_offset, p)))
        .collect();
    assert_eq!(
        klaenge,
        vec![(0, platz2)],
        "nach dem Sprung der Satz des zweiten Musters"
    );
    let reset = ev
        .iter()
        .position(|e| e.kind == CallbackEventKind::TransportReset)
        .unwrap();
    let klang = ev.iter().position(|e| platz(e).is_some()).unwrap();
    assert!(reset < klang, "hinter dem Reset");

    // Sprung genau auf den Fensteranfang: genau ein Klang.
    let mut planer = BlockPlanner::new(zeitlinie()).unwrap();
    planer.seek(laenge1).unwrap();
    let ev = erster_block(&mut planer);
    assert_eq!(ev.iter().filter(|e| platz(e).is_some()).count(), 1);

    // Planstart an der Stelle (ein Plan, dessen Startposition dort liegt).
    let mut tl = zeitlinie();
    tl.initial_position = mitten;
    let mut planer = BlockPlanner::new(tl).unwrap();
    let ev = erster_block(&mut planer);
    assert_eq!(
        ev.iter()
            .filter_map(|e| platz(e).map(|p| (e.sample_offset, p)))
            .collect::<Vec<_>>(),
        vec![(0, platz2)],
        "der Planstart holt den Klang auf"
    );

    // Nahtlose Übernahme mitten im zweiten Muster: Der Nachfolger bringt den Satz im ersten Block, ohne Reset.
    let mut alt = BlockPlanner::new(zeitlinie()).unwrap();
    alt.seek(mitten).unwrap();
    let _ = erster_block(&mut alt);
    let mut neu = BlockPlanner::new(zeitlinie()).unwrap();
    neu.uebernimm_lauf(&mut alt).unwrap();
    let ev = erster_block(&mut neu);
    assert_eq!(
        ev.iter()
            .filter_map(|e| platz(e).map(|p| (e.sample_offset, p)))
            .collect::<Vec<_>>(),
        vec![(0, platz2)],
        "die Uebernahme holt den Klang immer auf"
    );
    assert!(
        !ev.iter()
            .any(|e| e.kind == CallbackEventKind::TransportReset)
    );

    // Kontrolle: ohne Teilbaum holt nichts auf.
    let (ohne, _, _) = projekt(false);
    let mut planer = BlockPlanner::new(
        compile_project(&ohne, RATE)
            .unwrap()
            .global_sequencer
            .unwrap(),
    )
    .unwrap();
    planer.seek(mitten).unwrap();
    assert!(!erster_block(&mut planer).iter().any(|e| platz(e).is_some()));
}

/// Auf der Eins kommt der Klang mit: Bis zur Grenze bleibt der Satz des alten Musters, auf ihr setzt der neue Plan
/// den seinen - hinter dem Reset, vor seinen Noten, alles auf demselben Frame.
#[test]
fn der_wechsel_auf_der_eins_bringt_den_klang_seines_musters_mit() {
    let (mit, m1, m2) = projekt(true);
    let ids = &mit.global_sequencer.as_ref().unwrap().state.pattern_ids;
    let platz2 = ids.iter().position(|id| id == &m2).unwrap() as u8;
    let nur = |muster: &ObjectId| {
        let mut p = mit.clone();
        let state = &mut p.global_sequencer.as_mut().unwrap().state;
        state.chain_enabled = false;
        state.playing_pattern_id = muster.clone();
        BlockPlanner::new(compile_project(&p, RATE).unwrap().global_sequencer.unwrap()).unwrap()
    };
    let mut alt = nur(&m1);
    let _ = erster_block(&mut alt);
    let rest = alt.naechste_grenze(1).unwrap().frames;
    let mut payload = CallbackPayload::with_capacity(4096);
    alt.plan_block(128, u32::try_from(rest).unwrap(), &mut payload)
        .unwrap();
    assert!(
        !payload.events().iter().any(|e| platz(e).is_some()),
        "bis zur Grenze bleibt der Klang des alten"
    );
    let grenze = alt.naechste_grenze(1).unwrap();
    assert_eq!(grenze.frames, 0);
    let mut neu = nur(&m2);
    neu.uebernimm_an_grenze(&mut alt, grenze).unwrap();
    let ev = erster_block(&mut neu);
    let stelle = |f: &dyn Fn(&CallbackEvent) -> bool| ev.iter().position(f).unwrap();
    let reset = stelle(&|e| e.kind == CallbackEventKind::TransportReset);
    let klang = stelle(&|e| platz(e) == Some(platz2));
    let note = stelle(&|e| e.kind == CallbackEventKind::NoteOn);
    assert!(reset < klang && klang < note, "{reset}, {klang}, {note}");
    assert!(
        [reset, klang, note]
            .iter()
            .all(|i| ev[*i].sample_offset == 0)
    );
    assert_eq!(ev.iter().filter(|e| platz(e).is_some()).count(), 1);
}
