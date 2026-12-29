//! Tempo je Muster im Plan: das Tempo-Ereignis am Anfang jedes Musterfensters, nur wenn ein Muster dieses Sequenzers
//! ein eigenes Tempo trägt, vor Klang, Fahrten und Noten; das Aufholen nach Sprung, Planstart und nahtlosem Tausch;
//! der Wechsel auf der Eins; und der Render, der in genau einem Tempo rechnet.

use super::compiler::{IndexedEvent, TimelinePlan};
use super::*;
use crate::projekt::mustertempo::tests::{muster_mit, sequenzerprojekt};
use crate::projekt::{MusicalTime, PatternRepeat, Project};

const RATE: u32 = 48_000;
/// Ein Takt bei 120 BPM und bei 150 BPM in Frames: beide gehen auf.
const TAKT_120: u64 = 96_000;
const TAKT_150: u64 = 76_800;

/// Dieses Muster (ab 0) allein, ohne Kette.
fn spielt(p: &Project, platz: usize) -> Project {
    let mut p = p.clone();
    let stand = &mut p.global_sequencer.as_mut().unwrap().state;
    stand.playing = true;
    stand.chain_enabled = false;
    stand.playing_pattern_id = stand.pattern_ids[platz].clone();
    p
}

/// Diese Muster als eingeschaltete Kette, jedes einmal.
fn kette(p: &Project, plaetze: &[usize]) -> Project {
    let mut p = spielt(p, plaetze[0]);
    let stand = &mut p.global_sequencer.as_mut().unwrap().state;
    stand.chain = plaetze
        .iter()
        .map(|i| PatternRepeat::new(stand.pattern_ids[*i].clone(), 1))
        .collect();
    stand.chain_enabled = true;
    p
}

/// Grundtempo 120; `eigenes`: Muster 2 spielt mit 150.
fn projekt(eigenes: bool) -> Project {
    let mut p = sequenzerprojekt(120.0);
    if eigenes {
        muster_mit(&mut p, 1, 150.0);
    }
    p
}

fn zeitlinie(p: &Project) -> TimelinePlan {
    compile_project(p, RATE).unwrap().global_sequencer.unwrap()
}

fn planer(p: &Project) -> BlockPlanner {
    BlockPlanner::new(zeitlinie(p)).unwrap()
}

fn tempo(daten: &CallbackData) -> Option<f64> {
    match daten {
        CallbackData::Tempo { bpm } => Some(*bpm),
        _ => None,
    }
}

/// Jedes Tempo-Ereignis eines Plans: Frame und Zahl.
fn tempi(ereignisse: &[IndexedEvent]) -> Vec<(u64, f64)> {
    let alle = ereignisse.iter();
    alle.filter_map(|e| Some((e.frame, tempo(&e.template.data)?)))
        .collect()
}

/// Dieselben für einen Block: Offset und Zahl.
fn tempi_im_block(ereignisse: &[CallbackEvent]) -> Vec<(u32, f64)> {
    let alle = ereignisse.iter();
    alle.filter_map(|e| Some((e.sample_offset, tempo(&e.data)?)))
        .collect()
}

fn block(planer: &mut BlockPlanner, ab: u64, frames: u64) -> Vec<CallbackEvent> {
    let mut payload = CallbackPayload::with_capacity(4_096);
    let frames = u32::try_from(frames).unwrap();
    planer.plan_block(ab, frames, &mut payload).unwrap();
    payload.events().to_vec()
}

/// Alles, was ein Plan sagt.
fn ganz(ereignisse: &[IndexedEvent]) -> Vec<String> {
    ereignisse.iter().map(|e| format!("{e:?}")).collect()
}

/// Trägt ein anderes Muster ein eigenes Tempo, kommt genau ein Ereignis dazu, am Anfang des Fensters und mit dem
/// Grundtempo; sonst steht dasselbe an derselben Stelle.
#[test]
fn ein_tempoereignis_je_fenster_nur_mit_eigenem_tempo() {
    let (ohne, mit) = (spielt(&projekt(false), 0), spielt(&projekt(true), 0));
    let (plan_ohne, plan_mit) = (zeitlinie(&ohne), zeitlinie(&mit));
    assert!(tempi(&plan_ohne.events).is_empty());
    assert_eq!(tempi(&plan_mit.events), [(0, 120.0)]);
    let rest: Vec<IndexedEvent> = plan_mit
        .events
        .iter()
        .filter(|e| tempo(&e.template.data).is_none())
        .copied()
        .collect();
    assert_eq!(ganz(&rest), ganz(&plan_ohne.events));
    let erste_note = plan_mit
        .events
        .iter()
        .position(|e| matches!(e.template.data, CallbackData::Note { .. }));
    let stelle = plan_mit
        .events
        .iter()
        .position(|e| tempo(&e.template.data).is_some());
    assert!(stelle < erste_note, "das Tempo steht vor den Noten");

    // Der Render rechnet in einem Tempo und braucht kein Ereignis.
    let (r_ohne, r_mit) = (
        compile_sequencer_render(&ohne, 2, RATE).unwrap(),
        compile_sequencer_render(&mit, 2, RATE).unwrap(),
    );
    assert_eq!(ganz(&r_ohne.timeline.events), ganz(&r_mit.timeline.events));
    assert_eq!(
        (r_mit.frames, r_mit.tempo_bpm),
        (r_ohne.frames, r_ohne.tempo_bpm)
    );
    assert_eq!((r_mit.frames, r_mit.tempo_bpm), (2 * TAKT_120, 120.0));
}

/// Das Muster mit eigenem Tempo spielt darin, live wie im Render: Der Durchgang ist so lang, wie er bei 150 BPM ist.
/// Kontrolle: Ohne das Feld dauert derselbe Takt so lang wie im Grundtempo.
#[test]
fn das_muster_spielt_in_seinem_tempo() {
    for (eigenes, bpm, takt) in [(false, 120.0, TAKT_120), (true, 150.0, TAKT_150)] {
        let p = spielt(&projekt(eigenes), 1);
        let ende = MusicalTime::ticks(3_840);
        let plan = zeitlinie(&p);
        assert_eq!(plan.frame_at(ende).unwrap(), takt);
        let gestellt = tempi(&plan.events);
        assert_eq!(gestellt.len(), usize::from(eigenes));
        assert!(gestellt.iter().all(|t| *t == (0, bpm)));
        let render = compile_sequencer_render(&p, 3, RATE).unwrap();
        assert_eq!((render.frames, render.tempo_bpm), (3 * takt, bpm));
        assert!(tempi(&render.timeline.events).is_empty());
        let mass = sequenz_mass(&p, None).unwrap();
        assert_eq!(mass.tempo_bpm, bpm);
        assert_eq!(sequenz_frames(&mass, ende, RATE).unwrap(), takt);
    }
}

/// Eine Kette in einem Tempo stellt es an jedem Fenster; eine mit zweien plant niemand, weder live noch als Datei.
#[test]
fn eine_kette_mit_zwei_tempi_plant_niemand() {
    let mut p = projekt(true);
    let gemischt = kette(&p, &[0, 1]);
    for satz in [
        compile_project(&gemischt, RATE).map(|_| ()).unwrap_err(),
        compile_sequencer_render(&gemischt, 1, RATE)
            .map(|_| ())
            .unwrap_err(),
    ] {
        assert!(satz.to_string().contains("120 und 150 BPM"), "{satz}");
    }
    muster_mit(&mut p, 0, 150.0);
    let plan = zeitlinie(&kette(&p, &[0, 1]));
    assert_eq!(tempi(&plan.events), [(0, 150.0), (TAKT_150, 150.0)]);
}

/// Aufholen: Nach einem Sprung mitten ins Muster, bei einem Planstart dort und bei einem nahtlosen Tausch dort steht das
/// Tempo im ersten Block bei Offset 0; genau auf dem Fensteranfang genau einmal. Kontrolle: Trägt kein Muster ein
/// eigenes, holt niemand eines auf.
#[test]
fn sprung_planstart_und_tausch_holen_das_tempo_auf() {
    let mit = spielt(&projekt(true), 1);
    let mitten = MusicalTime::ticks(1_000);

    let mut gesprungen = planer(&mit);
    gesprungen.seek(mitten).unwrap();
    let ereignisse = block(&mut gesprungen, 0, 128);
    assert_eq!(tempi_im_block(&ereignisse), [(0, 150.0)]);
    let reset = ereignisse
        .iter()
        .position(|e| e.kind == CallbackEventKind::TransportReset);
    let stelle = ereignisse.iter().position(|e| tempo(&e.data).is_some());
    assert!(reset.is_some() && reset < stelle, "hinter dem Reset");

    let mut am_anfang = planer(&mit);
    am_anfang.seek(MusicalTime::ZERO).unwrap();
    assert_eq!(tempi_im_block(&block(&mut am_anfang, 0, 128)), [(0, 150.0)]);

    let mut plan = zeitlinie(&mit);
    plan.initial_position = mitten;
    let mut gestartet = BlockPlanner::new(plan).unwrap();
    assert_eq!(tempi_im_block(&block(&mut gestartet, 0, 128)), [(0, 150.0)]);

    // Eine Musterwahl mitten im Takt: das zweite Muster ab derselben Stelle, in seinem Tempo.
    let mut alt = planer(&spielt(&projekt(true), 0));
    let _ = block(&mut alt, 0, TAKT_120 / 2);
    let mut neu = planer(&mit);
    neu.uebernimm_lauf(&mut alt).unwrap();
    assert_eq!(
        neu.project_frame(),
        TAKT_150 / 2,
        "die Taktstelle bleibt, der Frame folgt dem Tempo"
    );
    assert_eq!(
        tempi_im_block(&block(&mut neu, TAKT_120 / 2, 128)),
        [(0, 150.0)]
    );

    let mut ohne = planer(&spielt(&projekt(false), 1));
    ohne.seek(mitten).unwrap();
    assert!(tempi_im_block(&block(&mut ohne, 0, 128)).is_empty());
}

/// Auf der Eins kommt das Tempo mit, und beim Zurückwechseln das alte: Bis zur Grenze bleibt das des alten Musters,
/// auf ihr stellt der neue Plan seins, hinter dem Reset und vor seinen Noten, alles auf demselben Frame. Muster 1 trägt
/// selbst keines: Sein Fenster stellt das Grundtempo, sonst kehrte es nie zurück.
#[test]
fn der_wechsel_auf_der_eins_bringt_das_tempo_mit_und_zurueck() {
    let p = projekt(true);
    let mut alt = planer(&spielt(&p, 0));
    let mut frame = 0;
    let _ = block(&mut alt, 0, 128);
    for (platz, takt, bpm) in [
        (1, TAKT_120, 150.0),
        (0, TAKT_150, 120.0),
        (1, TAKT_120, 150.0),
    ] {
        let rest = alt.naechste_grenze(1).unwrap().frames;
        assert_eq!(rest, takt - 128);
        let bis_zur_grenze = block(&mut alt, frame + 128, rest);
        assert!(tempi_im_block(&bis_zur_grenze).is_empty());
        frame += takt;
        let mut neu = planer(&spielt(&p, platz));
        let grenze = alt.naechste_grenze(1).unwrap();
        assert_eq!(grenze.frames, 0);
        neu.uebernimm_an_grenze(&mut alt, grenze).unwrap();
        let ereignisse = block(&mut neu, frame, 128);
        assert_eq!(tempi_im_block(&ereignisse), [(0, bpm)]);
        let stelle = |f: &dyn Fn(&CallbackEvent) -> bool| ereignisse.iter().position(f).unwrap();
        let reset = stelle(&|e| e.kind == CallbackEventKind::TransportReset);
        let gestellt = stelle(&|e| tempo(&e.data).is_some());
        assert!(reset < gestellt, "{reset}, {gestellt}");
        if platz == 0 {
            // Muster 1 schlägt auf der Eins an, Muster 2 ein Sechzehntel später.
            let note = stelle(&|e| matches!(e.data, CallbackData::Note { .. }));
            assert!(gestellt < note, "{gestellt}, {note}");
        }
        alt = neu;
    }
}
