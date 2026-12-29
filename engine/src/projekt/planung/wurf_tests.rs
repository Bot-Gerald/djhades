//! Chance und Runde im Lauf: Die Runde zählt das Muster und springt beim Sichern nicht, ein ausgefallener Ton lässt
//! kein Ende zurück, und eine Datei klingt wie der Lauf.

use super::*;
use crate::projekt::noten::Notenziel;
use crate::projekt::{
    ChainPause, ClipContent, MusicalTime, Note, NoteMode, ObjectId, PatternRepeat, Project,
    Rundenwahl, TempoMap,
};
use serde_json::json;
use std::collections::BTreeSet;
use std::sync::Arc;

const RATE: u32 = 48_000;
/// Ein Takt bei 120 BPM; so lang ist hier jedes Muster.
const TAKT: u64 = 96_000;

/// Zwei Muster mit je vier Basstönen auf den Zählzeiten, eine halbe Zählzeit lang: 36 bis 39 und 48 bis 51. Die Folge ist
/// Muster 1 zweimal, Muster 2, Muster 1.
fn projekt() -> Project {
    let mut alle = vec![vec![vec![false; 16]; 4]; 8];
    for muster in &mut alle[..2] {
        for schritt in [0, 4, 8, 12] {
            muster[3][schritt] = true;
        }
    }
    let mut p = crate::projekt::migration::migrate(
        &json!({"sequenzer":{"stimmen":4,"bpm":120,"musterAlle":alle}}),
        "planung-wurf",
    )
    .expect("Sequenzerprojekt");
    let ids = p
        .global_sequencer
        .as_ref()
        .unwrap()
        .state
        .pattern_ids
        .clone();
    for (platz, grundton) in [(0, 36), (1, 48)] {
        for (i, n) in noten(&mut p, platz).iter_mut().enumerate() {
            n.id = ObjectId(format!("wurf:{platz}:{i}"));
            n.start = MusicalTime::ticks(960 * i as i64);
            n.duration = MusicalTime::ticks(480);
            n.pitch = grundton + i as u8;
            n.mode = NoteMode::Gate;
        }
    }
    let glied = |platz: usize, repeats| PatternRepeat::new(ids[platz].clone(), repeats);
    let state = &mut p.global_sequencer.as_mut().unwrap().state;
    state.chain = vec![glied(0, 2), glied(1, 1), glied(0, 1)];
    state.chain_enabled = true;
    state.playing_pattern_id = ids[0].clone();
    state.playing = true;
    p.validate().expect("Ausgangsprojekt");
    p
}

/// Die Noten des Musters an einem Platz, ab null.
fn noten(p: &mut Project, platz: usize) -> &mut Vec<Note> {
    let id = p.global_sequencer.as_ref().unwrap().state.pattern_ids[platz].clone();
    &mut p.patterns.iter_mut().find(|m| m.id == id).unwrap().notes
}

/// Nur Muster 1 in Schleife, darin nur der erste Ton, in Runde `a` von je `b`.
fn ein_ton(a: u8, b: u8) -> Project {
    let mut p = projekt();
    p.global_sequencer.as_mut().unwrap().state.chain_enabled = false;
    noten(&mut p, 0).truncate(1);
    noten(&mut p, 0)[0].runde = Some(Rundenwahl { a, b });
    p
}

/// Mit den Kennungen des Kompilats, wie ihn der Planungsdienst baut: Danach beendet ein Tausch klingende Noten zu ihrer Zeit.
fn planer(p: &Project) -> BlockPlanner {
    let plan = compile_project(p, RATE).unwrap();
    let mut planer = BlockPlanner::new(plan.global_sequencer.unwrap()).unwrap();
    planer.merke_kennungen(Arc::new(plan.registry));
    planer
}

/// Spielt die Frames `ab` bis `bis` in Paketen zu 512 und sammelt, was im Callback ankäme.
fn spiele(planer: &mut BlockPlanner, mut ab: u64, bis: u64) -> Vec<(u64, CallbackEvent)> {
    let mut payload = CallbackPayload::with_capacity(256);
    let mut alles = Vec::new();
    while ab < bis {
        let frames = (bis - ab).min(512) as u32;
        planer.plan_block(ab, frames, &mut payload).unwrap();
        alles.extend(
            payload
                .events()
                .iter()
                .map(|e| (ab + u64::from(e.sample_offset), *e)),
        );
        ab += u64::from(frames);
    }
    alles
}

/// Anfang und Ende jeder Note, ohne die Kennung der Instanz: Die vergibt jeder Plan anders.
fn klang(
    ereignisse: &[(u64, CallbackEvent)],
) -> Vec<(u64, CallbackEventKind, CallbackData, ObjectHandle)> {
    ereignisse
        .iter()
        .filter(|(_, e)| {
            matches!(
                e.kind,
                CallbackEventKind::NoteOn | CallbackEventKind::NoteOff
            )
        })
        .map(|(frame, e)| (*frame, e.kind, e.data, e.target))
        .collect()
}

/// Frame und Tonhöhe jedes Anschlags.
fn anschlaege(ereignisse: &[(u64, CallbackEvent)]) -> Vec<(u64, u8)> {
    klang(ereignisse)
        .into_iter()
        .filter(|e| e.1 == CallbackEventKind::NoteOn)
        .map(|(frame, _, data, _)| match data {
            CallbackData::Note { pitch, .. } => (frame, pitch),
            anderes => panic!("ein Anschlag ohne Note: {anderes:?}"),
        })
        .collect()
}

/// Muster 1 steht dreimal in der Folge: „2 von 4“ zählt das Muster. Nach Durchläufen gezählt fiele die Note an allen drei
/// Stellen zugleich aus oder klänge an allen dreien.
#[test]
fn die_runde_zaehlt_das_muster_in_der_kette() {
    let mut p = projekt();
    for (platz, a, b) in [(0, 2, 4), (1, 1, 2)] {
        noten(&mut p, platz).truncate(1);
        noten(&mut p, platz)[0].runde = Some(Rundenwahl { a, b });
    }
    let gehoert = anschlaege(&spiele(&mut planer(&p), 0, 16 * TAKT));
    let soll = [(1, 36), (2, 48), (7, 36), (10, 48), (12, 36)].map(|(t, ton)| (t * TAKT, ton));
    assert_eq!(gehoert, soll);
}

/// Sichern im Lauf stellt die Runde nicht zurück. Alle 1,6 Zählzeiten übernimmt ein neuer Plan, mal genau auf einem
/// Anschlag, mal mitten in einer klingenden oder ausgefallenen Note, und es klingt dasselbe wie an einem Stück.
#[test]
fn ein_tausch_im_lauf_aendert_keinen_wurf() {
    let mut p = projekt();
    for platz in 0..2 {
        for n in noten(&mut p, platz).iter_mut() {
            n.chance = Some(50);
        }
    }
    let am_stueck = klang(&spiele(&mut planer(&p), 0, 32 * TAKT));
    assert!(am_stueck.len() > 80, "nur {} Ereignisse", am_stueck.len());

    let mut lauf = planer(&p);
    let mut zerteilt = Vec::new();
    let weite = 38_400;
    for nr in 0..32 * TAKT / weite {
        if nr > 0 {
            let mut neu = planer(&p);
            assert!(neu.uebernimm_lauf(&mut lauf).unwrap(), "dieselbe Uhr");
            lauf = neu;
        }
        zerteilt.extend(spiele(&mut lauf, nr * weite, (nr + 1) * weite));
    }
    assert_eq!(klang(&zerteilt), am_stueck);
}

/// Auch mit anderem Tempo geht die Runde weiter: Der Tausch liegt in der ersten, „2 von 4“ klingt in der zweiten und der
/// sechsten.
#[test]
fn ein_anderes_tempo_im_lauf_zaehlt_weiter() {
    let mut p = ein_ton(2, 4);
    let mut alt = planer(&p);
    let ab = TAKT / 2;
    assert!(anschlaege(&spiele(&mut alt, 0, ab)).is_empty());
    p.tempo = TempoMap::constant(150.0);
    p.global_sequencer.as_mut().unwrap().state.tempo_bpm = 150.0;
    let mut neu = planer(&p);
    assert!(!neu.uebernimm_lauf(&mut alt).unwrap(), "eine andere Uhr");
    let takt = TAKT * 120 / 150;
    let zweite = ab + takt / 2;
    assert_eq!(
        anschlaege(&spiele(&mut neu, ab, ab + 6 * takt)),
        [(zweite, 36), (zweite + 4 * takt, 36)]
    );
}

/// Gewechselt wird mitten im zweiten Takt: Die angefangene Runde ist die erste, „2 von 2“ klingt in der naechsten.
#[test]
fn ein_anderes_muster_im_lauf_beginnt_mit_seiner_ersten_runde() {
    let mut p = ein_ton(1, 2);
    noten(&mut p, 1).truncate(1);
    noten(&mut p, 1)[0].runde = Some(Rundenwahl { a: 2, b: 2 });
    let mut alt = planer(&p);
    let ab = TAKT + TAKT / 2;
    assert_eq!(anschlaege(&spiele(&mut alt, 0, ab)), [(0, 36)]);
    let state = &mut p.global_sequencer.as_mut().unwrap().state;
    state.playing_pattern_id = state.pattern_ids[1].clone();
    let mut neu = planer(&p);
    assert!(
        !neu.uebernimm_lauf(&mut alt).unwrap(),
        "der Aufrufer verankert die Meldung neu"
    );
    assert_eq!(
        anschlaege(&spiele(&mut neu, ab, ab + 3 * TAKT)),
        [(2 * TAKT, 48), (4 * TAKT, 48)]
    );
}

/// Ein Sprung beginnt wieder mit der ersten Runde: Von derselben Stelle an klingt immer dasselbe.
#[test]
fn ein_sprung_beginnt_mit_der_ersten_runde() {
    let mut lauf = planer(&ein_ton(2, 4));
    let ab = TAKT + TAKT / 2;
    assert_eq!(anschlaege(&spiele(&mut lauf, 0, ab)), [(TAKT, 36)]);
    lauf.seek(MusicalTime::ZERO).unwrap();
    assert_eq!(
        anschlaege(&spiele(&mut lauf, ab, ab + 2 * TAKT)),
        [(ab + TAKT, 36)]
    );
}

/// Fällt der Anschlag aus, geht auch kein Ende hinaus. Bei 50 % klingt etwa die Hälfte der 256 Töne.
#[test]
fn ein_ausgefallener_ton_laesst_kein_ende_zurueck() {
    let mut p = projekt();
    for platz in 0..2 {
        for n in noten(&mut p, platz).iter_mut() {
            n.chance = Some(50);
        }
    }
    let mut klingt = BTreeSet::new();
    let mut angefangen = 0;
    for (frame, e) in spiele(&mut planer(&p), 0, 64 * TAKT) {
        match e.kind {
            CallbackEventKind::NoteOn => {
                assert!(klingt.insert(e.identity), "zweimal angefangen bei {frame}");
                angefangen += 1;
            }
            CallbackEventKind::NoteOff => {
                assert!(klingt.remove(&e.identity), "Ende ohne Anfang bei {frame}");
            }
            _ => {}
        }
    }
    assert!(klingt.is_empty(), "jeder Ton ist zu Ende");
    assert!(
        (90..=166).contains(&angefangen),
        "{angefangen} von 256 Tönen"
    );
}

/// Die Datei legt die Runden hintereinander, der Lauf wiederholt seine Schleife: acht Durchläufe lang dieselben Noten auf
/// denselben Frames.
#[test]
fn die_datei_klingt_wie_der_lauf() {
    let mut p = projekt();
    for platz in 0..2 {
        for (i, n) in noten(&mut p, platz).iter_mut().enumerate() {
            n.chance = Some(20 + 20 * i as u8);
            n.runde = (i == 3).then_some(Rundenwahl { a: 2, b: 3 });
        }
    }
    // Dazu schweigt der Bass im ersten Glied anderthalb Zählzeiten: Pause und Wurf stören sich nicht.
    let bass = noten(&mut p, 0)[0].track_id.clone();
    p.global_sequencer.as_mut().unwrap().state.chain[0].pauses = vec![ChainPause {
        track_ids: vec![bass],
        from: MusicalTime::ticks(960),
        to: MusicalTime::ticks(2_400),
    }];
    let live = klang(&spiele(&mut planer(&p), 0, 32 * TAKT));
    let datei =
        compile_sequencer_render_laenge(&p, None, Renderlaenge::Durchlaeufe(8), RATE).unwrap();
    assert_eq!(datei.frames, 32 * TAKT);
    let mut datei = BlockPlanner::new(datei.timeline).unwrap();
    assert_eq!(klang(&spiele(&mut datei, 0, 32 * TAKT)), live);
    assert!(live.len() > 40, "nur {} Ereignisse verglichen", live.len());
}

/// Eine nahtlose Datei beginnt bei Runde eins, und jede Fassung ihres Vorlaufs ist dieselbe: Nur so trägt ihr Anfang
/// den Ausklang ihres Endes.
#[test]
fn eine_nahtlose_datei_beginnt_bei_der_ersten_runde() {
    let p = ein_ton(2, 4);
    let takte = |plan: PatternPreviewPlan| {
        let ende = plan.vorlauf_frames + plan.frames;
        let mut planer = BlockPlanner::new(plan.timeline).unwrap();
        anschlaege(&spiele(&mut planer, 0, ende))
            .into_iter()
            .map(|(frame, _)| frame / TAKT)
            .collect::<Vec<_>>()
    };
    let naht = compile_sequencer_render_nahtlos(&p, None, 2, RATE).unwrap();
    assert!(naht.nahtlos);
    assert_eq!((naht.vorlauf_frames, naht.frames), (6 * TAKT, 2 * TAKT));
    assert_eq!(takte(naht), [1, 3, 5, 7]);
    let gewohnt =
        compile_sequencer_render_laenge(&p, None, Renderlaenge::Durchlaeufe(8), RATE).unwrap();
    assert!(!gewohnt.nahtlos);
    assert_eq!((gewohnt.vorlauf_frames, gewohnt.frames), (0, 8 * TAKT));
    assert_eq!(takte(gewohnt), [1, 5]);
}

/// Ein Muster für sich ist ein Durchgang, also die erste Runde.
#[test]
fn das_vorhoeren_spielt_die_erste_runde() {
    let mut p = projekt();
    let toene = noten(&mut p, 0);
    toene[0].runde = Some(Rundenwahl { a: 1, b: 2 });
    toene[1].runde = Some(Rundenwahl { a: 2, b: 2 });
    let ziel = Notenziel {
        muster: p.global_sequencer.as_ref().unwrap().state.pattern_ids[0].clone(),
        instanz: None,
    };
    let plan = compile_pattern_preview(&p, &ziel, None, RATE).unwrap();
    let mut planer = BlockPlanner::new(plan.timeline).unwrap();
    let toene: Vec<u8> = anschlaege(&spiele(&mut planer, 0, TAKT))
        .into_iter()
        .map(|(_, ton)| ton)
        .collect();
    assert_eq!(toene, [36, 38, 39]);
}

/// Im Arrangement zählt die Wiederholung im Clip. Entschieden ist beim Übersetzen: Der Plan trägt keinen offenen Wurf.
#[test]
fn im_arrangement_zaehlt_die_wiederholung_im_clip() {
    let anfaenge = |runde: Option<Rundenwahl>| -> Vec<u64> {
        let mut p = crate::projekt::navigation::tests::testprojekt();
        let clip = p
            .clips
            .iter_mut()
            .find(|c| c.id.0 == "patternclip")
            .unwrap();
        let ClipContent::Pattern { loop_length, .. } = &mut clip.content else {
            panic!("kein Musterclip");
        };
        *loop_length = Some(MusicalTime::ticks(480));
        let muster = p.patterns.iter_mut().find(|m| m.id.0 == "muster").unwrap();
        muster.notes[0].runde = runde;
        let plan = compile_project(&p, RATE).unwrap().global_arrangement;
        assert!(plan.events.iter().all(|e| e.template.wurf.is_none()));
        plan.events
            .iter()
            .filter(|e| e.template.kind == CallbackEventKind::NoteOn)
            .map(|e| e.frame)
            .collect()
    };
    let erste = anfaenge(Some(Rundenwahl { a: 1, b: 2 }));
    let zweite = anfaenge(Some(Rundenwahl { a: 2, b: 2 }));
    assert!(!erste.is_empty() && !zweite.is_empty());
    let mut zusammen = [erste, zweite].concat();
    zusammen.sort_unstable();
    assert_eq!(zusammen, anfaenge(None));
}
