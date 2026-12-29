//! Fahrten im Stück: eine Linie je Kettenglied, live und im Export.
//!
//! 120 BPM bei 48 kHz: Ein Tick sind genau 25 Frames, ein Takt 96 000.

use super::*;
use crate::projekt::planung::compiler::IndexedEvent;
use crate::projekt::planung::{
    BlockPlanner, CallbackPayload, FAHRT_FREI, FAHRT_LINEAR, Renderlaenge, compile_project,
    compile_sequencer_render_laenge,
};
use crate::projekt::{ChainSweepPoint, PatternRepeat};
use serde_json::json;

const RATE: u32 = 48_000;
const TAKT: i64 = 3840;
const TAKT_FRAMES: u64 = 96_000;
const FILTER: &str = "clubfilter.position";
const RESONANZ: &str = "clubfilter.resonanz";

/// Acht leere Muster zu einem Takt; das erste hat zwei.
fn stueck() -> Project {
    let alle = vec![vec![vec![false; 16]; 4]; 8];
    let mut p = crate::projekt::migration::migrate(
        &json!({"sequenzer":{"stimmen":4,"bpm":120,"musterAlle":alle}}),
        "kettenfahrt",
    )
    .expect("Sequenzerprojekt");
    p.patterns[0].length = MusicalTime::ticks(2 * TAKT);
    p.patterns[1].length = MusicalTime::ticks(TAKT);
    // Der Planer legt nur Blöcke, solange das Stück läuft.
    p.global_sequencer.as_mut().unwrap().state.playing = true;
    p
}

fn linie(regler: &str, punkte: &[(i64, f64)]) -> ChainSweep {
    ChainSweep {
        parameter: regler.into(),
        points: punkte
            .iter()
            .map(|&(tick, value)| ChainSweepPoint {
                at: MusicalTime::ticks(tick),
                value,
                curve: "linear".into(),
            })
            .collect(),
    }
}

fn glied(p: &Project, platz: usize, repeats: u32, sweeps: Vec<ChainSweep>) -> PatternRepeat {
    PatternRepeat {
        sweeps,
        ..PatternRepeat::new(p.patterns[platz].id.clone(), repeats)
    }
}

fn mit_kette(p: &Project, kette: Vec<PatternRepeat>) -> Project {
    let mut p = p.clone();
    let state = &mut p.global_sequencer.as_mut().unwrap().state;
    state.chain = kette;
    state.chain_enabled = true;
    p.validate().expect("gültige Kette");
    p
}

/// Legt eine Bahn des Musters selbst auf den Clubfilter.
fn musterbahn(p: &mut Project, platz: usize, regler: &str, punkte: &[(i64, f64)]) {
    let besitzer = p.global_sequencer.as_ref().unwrap().id.clone();
    let mut neu = bahn(&linie(regler, punkte), &besitzer, &p.patterns[platz].id);
    neu.id = ObjectId(format!("bahn:{platz}:{regler}"));
    for (i, punkt) in neu.points.iter_mut().enumerate() {
        punkt.id = ObjectId(format!("bahn:{platz}:{regler}:{i}"));
    }
    p.patterns[platz].automation_ids.push(neu.id.clone());
    p.automation.push(neu);
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Strecke {
    frame: u64,
    kurve: u8,
    frames: u32,
    von: f32,
    bis: f32,
    t0: f32,
    t1: f32,
    muster: u16,
}

fn strecken(registry: &IdRegistry, events: &[IndexedEvent], regler: &str) -> Vec<Strecke> {
    let Ok(gesucht) = registry.parameter_handle(regler) else {
        return Vec::new();
    };
    events
        .iter()
        .filter_map(|e| match e.template.data {
            CallbackData::Fahrt {
                parameter,
                kurve,
                frames,
                von,
                bis,
                t0,
                t1,
            } if parameter == gesucht => Some(Strecke {
                frame: e.frame,
                kurve,
                frames,
                von,
                bis,
                t0,
                t1,
                muster: e.template.muster,
            }),
            _ => None,
        })
        .collect()
}

fn live(p: &Project, regler: &str) -> Vec<Strecke> {
    let plan = compile_project(p, RATE).expect("Live-Plan");
    let events = plan.global_sequencer.expect("globaler Sequenzer").events;
    strecken(&plan.registry, &events, regler)
}

fn datei(p: &Project, laenge: Renderlaenge, regler: &str) -> Vec<Strecke> {
    let plan = compile_sequencer_render_laenge(p, None, laenge, RATE).expect("Dateiplan");
    strecken(&plan.registry, &plan.timeline.events, regler)
}

/// Von dumpf bis offen über 32 Takte: vier Teile zu acht Takten aus zwei verschieden langen Mustern. Jeder Teil ist eine
/// Strecke über alle seine Durchgänge, und an der Naht steht der nächste genau dort, wo der vorige aufhörte.
#[test]
fn eine_fahrt_ueber_vier_teile_hat_keine_naht() {
    let p = stueck();
    let wert = |nr: usize| -0.8 + 0.2 * nr as f64;
    let teil = |nr: usize| {
        let (platz, mal) = if nr.is_multiple_of(2) { (0, 4) } else { (1, 8) };
        let punkte = [(0, wert(nr)), (8 * TAKT, wert(nr + 1))];
        glied(&p, platz, mal, vec![linie(FILTER, &punkte)])
    };
    let p = mit_kette(&p, (0..4).map(teil).collect());
    let alle = live(&p, FILTER);
    let fahrend: Vec<_> = alle.iter().filter(|s| s.kurve != FAHRT_FREI).collect();
    assert_eq!(fahrend.len(), 4, "{alle:?}");
    for (nr, s) in fahrend.iter().enumerate() {
        assert_eq!(s.frame, nr as u64 * 8 * TAKT_FRAMES);
        assert_eq!(u64::from(s.frames), 8 * TAKT_FRAMES);
        assert_eq!((s.von, s.bis), (wert(nr) as f32, wert(nr + 1) as f32));
        assert_eq!((s.t0, s.t1, s.muster), (0.0, 1.0, 0));
    }
    for naht in 1..4 {
        let dort: Vec<u8> = alle
            .iter()
            .filter(|s| s.frame == naht * 8 * TAKT_FRAMES)
            .map(|s| s.kurve)
            .collect();
        assert_eq!(dort, [FAHRT_FREI, FAHRT_LINEAR], "Naht {naht}");
    }
}

/// Zweimal dasselbe Muster mit eigener Bahn, im ersten Teil liegt eine Linie darüber: Nur dort weicht die Bahn, und nur auf
/// diesem Regler. Kontrolle: Im zweiten Teil fährt das Muster wie immer.
#[test]
fn die_bahn_des_musters_weicht_nur_unter_der_linie() {
    let mut p = stueck();
    musterbahn(&mut p, 1, FILTER, &[(0, 0.5), (TAKT, 0.1)]);
    musterbahn(&mut p, 1, RESONANZ, &[(0, 0.2)]);
    let kette = vec![
        glied(&p, 1, 2, vec![linie(FILTER, &[(0, -0.5)])]),
        glied(&p, 1, 2, Vec::new()),
    ];
    let p = mit_kette(&p, kette);
    let werte = |alle: &[Strecke]| -> Vec<(u64, f32, u16)> {
        alle.iter()
            .filter(|s| s.kurve != FAHRT_FREI)
            .map(|s| (s.frame / TAKT_FRAMES, s.von, s.muster))
            .collect()
    };
    for alle in [
        live(&p, FILTER),
        datei(&p, Renderlaenge::Durchlaeufe(1), FILTER),
    ] {
        assert_eq!(werte(&alle), [(0, -0.5, 0), (2, 0.5, 2), (3, 0.5, 2)]);
        assert!(
            !alle.iter().any(|s| s.frame == TAKT_FRAMES),
            "unter der Linie gibt das Muster auch nichts frei: {alle:?}"
        );
    }
    let resonanz: Vec<u64> = werte(&live(&p, RESONANZ)).iter().map(|w| w.0).collect();
    assert_eq!(
        resonanz,
        [0, 1, 2, 3],
        "den anderen Regler fährt das Muster"
    );
}

/// Live und Datei tragen dieselben Strecken, Ereignis für Ereignis. Hört eine Datei mitten im Teil auf, endet auch die
/// Strecke dort, mit ihrem Anteil am Ganzen.
#[test]
fn live_und_datei_tragen_dieselbe_fahrt() {
    let mut p = stueck();
    musterbahn(&mut p, 0, RESONANZ, &[(TAKT, 0.1), (2 * TAKT, 0.6)]);
    let rampe = linie(FILTER, &[(0, -0.8), (8 * TAKT, 0.0)]);
    let resonanz = linie(RESONANZ, &[(TAKT / 2, 0.3)]);
    let kette = vec![
        glied(&p, 0, 4, vec![rampe]),
        glied(&p, 1, 3, Vec::new()),
        glied(&p, 0, 1, vec![resonanz]),
    ];
    let p = mit_kette(&p, kette);
    for regler in [FILTER, RESONANZ] {
        let datei = datei(&p, Renderlaenge::Durchlaeufe(1), regler);
        // Am Ende der Datei gibt niemand mehr frei; live räumt dort die Schleife auf.
        let live: Vec<_> = live(&p, regler)
            .into_iter()
            .filter(|s| s.frame < 13 * TAKT_FRAMES)
            .collect();
        assert_eq!(live, datei, "{regler}");
        assert!(datei.len() > 1, "{regler} fährt überhaupt");
    }
    let halb = datei(&p, Renderlaenge::Takte(3), FILTER);
    assert_eq!(halb.len(), 1);
    assert_eq!(u64::from(halb[0].frames), 3 * TAKT_FRAMES);
    assert_eq!((halb[0].t0, halb[0].t1), (0.0, 0.375));
}

/// Wer mitten in den Teil springt, hört die Fahrt von dort weiter; läuft die Kette nicht, gibt es keine Fahrt.
#[test]
fn ein_sprung_trifft_den_wert_und_ohne_kette_faehrt_nichts() {
    let p = stueck();
    let rampe = linie(FILTER, &[(0, -0.8), (8 * TAKT, 0.0)]);
    let mut p = mit_kette(&p, vec![glied(&p, 0, 4, vec![rampe])]);
    let plan = compile_project(&p, RATE).unwrap();
    let mut planer = BlockPlanner::new(plan.global_sequencer.unwrap()).unwrap();
    planer.seek(MusicalTime::ticks(6 * TAKT)).unwrap();
    let mut payload = CallbackPayload::with_capacity(32);
    planer.plan_block(0, 1, &mut payload).unwrap();
    let dort: Vec<_> = payload
        .events()
        .iter()
        .filter_map(|e| match e.data {
            CallbackData::Fahrt { frames, t0, .. } => Some((u64::from(frames), t0)),
            _ => None,
        })
        .collect();
    assert_eq!(dort, [(2 * TAKT_FRAMES, 0.75)]);

    assert_eq!(kettenbahnen(&p, None).len(), 1);
    let state = &mut p.global_sequencer.as_mut().unwrap().state;
    state.chain_enabled = false;
    assert!(kettenbahnen(&p, None).is_empty());
    assert!(live(&p, FILTER).is_empty());
    assert!(datei(&p, Renderlaenge::Durchlaeufe(1), FILTER).is_empty());
}

/// Kreisen Takte mitten in einem Teil mit eigener Linie, fährt das Filter in jeder Runde dieselbe Strecke.
#[test]
fn im_kreis_faehrt_die_linie_jede_runde_dieselbe_strecke() {
    let p = stueck();
    let rampe = linie(FILTER, &[(0, -0.8), (8 * TAKT, 0.0)]);
    let p = mit_kette(&p, vec![glied(&p, 0, 4, vec![rampe])]);
    let plan = compile_project(&p, RATE).unwrap();
    let mut planer = BlockPlanner::new(plan.global_sequencer.unwrap()).unwrap();
    planer.seek(MusicalTime::ticks(4 * TAKT)).unwrap();
    assert!(
        planer
            .setze_kreis(Some((4 * TAKT, 6 * TAKT)))
            .expect("kreist")
    );
    let mut payload = CallbackPayload::with_capacity(32);
    // Fünf Takte: Der Kreis läuft zweimal durch und beginnt ein drittes Mal.
    let mut dort = Vec::new();
    for takt in 0..5u64 {
        planer
            .plan_block(takt * TAKT_FRAMES, TAKT_FRAMES as u32, &mut payload)
            .unwrap();
        dort.extend(payload.events().iter().filter_map(|e| match e.data {
            CallbackData::Fahrt { t0, .. } => Some((takt, t0)),
            _ => None,
        }));
    }
    assert_eq!(dort, [(0, 0.5), (2, 0.5), (4, 0.5)]);
}

/// Die Bindung kennt die Linie am richtigen Sequenzer: am globalen und an dem eines Decks, je mit seiner Kennung. Ohne
/// Linie trägt der Plan nicht einmal ihren Namen.
#[test]
fn die_bindung_findet_die_linie_an_jeder_adresse() {
    let p = stueck();
    let ohne = compile_project(&p, RATE).unwrap();
    assert!(ohne.registry.parameter_handle(FILTER).is_err());
    let mut p = mit_kette(&p, vec![glied(&p, 0, 1, vec![linie(FILTER, &[(0, 0.3)])])]);
    let registry = compile_project(&p, RATE).unwrap().registry;
    let bindungen =
        crate::projekt::planung::binde_automation(&registry, &[], &kettenbahnen(&p, None));
    let global = p.global_sequencer.as_ref().unwrap();
    assert_eq!(bindungen.routen.len(), 1);
    assert_eq!(bindungen.routen[0].1, registry.handle(&global.id).unwrap());
    p.decks[2].sequencer = Some(global.state.clone());
    let am_deck = kettenbahnen(&p, Some(p.decks[2].address));
    assert_eq!(am_deck.len(), 1);
    assert_eq!(am_deck[0].target_id, p.decks[2].id);
    assert!(kettenbahnen(&p, Some(p.decks[3].address)).is_empty());
}
