//! Pausen in der Kette: was von den Noten eines Durchgangs hörbar bleibt, live und im Export.
//!
//! Die festen Fälle laufen mit 120 BPM bei 48 kHz: Ein Tick sind genau 25 Frames, ein Takt zwei Sekunden.

use super::*;
use crate::projekt::planung::compiler::IndexedEvent;
use crate::projekt::planung::{
    Renderlaenge, compile_project, compile_sequencer_render, compile_sequencer_render_laenge,
};
use crate::projekt::{AutomationLane, Flam, Note, NoteMode, PatternRepeat, Project};
use serde_json::json;

const RATE: u32 = 48_000;
const FRAMES_JE_TICK: u64 = 25;
const TAKT: i64 = TAKT_TICKS;

/// Acht leere Muster zu einem Takt auf vier Stimmen, ohne Kette.
fn leer(bpm: u32) -> Project {
    let alle = vec![vec![vec![false; 16]; 4]; 8];
    crate::projekt::migration::migrate(
        &json!({"sequenzer":{"stimmen":4,"bpm":bpm,"musterAlle":alle}}),
        "kettenpausen",
    )
    .expect("Sequenzerprojekt")
}

/// Zwei Muster zu einem Takt, auf jeder Stimme eine Note je Viertel. `m0s2v1`: Muster 0, Stimme 2, Viertel 1.
fn viertel() -> Project {
    let mut p = leer(120);
    for platz in 0..2 {
        let mut noten = Vec::new();
        for stimme in 0..4 {
            let wo = spur(&p, stimme);
            for viertel in 0..4 {
                let id = format!("m{platz}s{stimme}v{viertel}");
                noten.push(note(&id, &wo, viertel * 960, 480));
            }
        }
        setze(&mut p, platz, 1, noten);
    }
    p
}

fn spur(p: &Project, stimme: usize) -> ObjectId {
    p.global_sequencer.as_ref().unwrap().track_ids[stimme].clone()
}

fn note(id: &str, spur: &ObjectId, start: i64, dauer: i64) -> Note {
    Note {
        id: ObjectId(id.into()),
        track_id: spur.clone(),
        start: MusicalTime::ticks(start),
        duration: MusicalTime::ticks(dauer),
        pitch: 48,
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
    }
}

fn setze(p: &mut Project, platz: usize, takte: i64, noten: Vec<Note>) {
    let muster = &mut p.patterns[platz];
    muster.length = MusicalTime::ticks(takte * TAKT);
    muster.notes = noten.into();
}

fn pause(spuren: &[&ObjectId], von: i64, bis: i64) -> ChainPause {
    ChainPause {
        track_ids: spuren.iter().map(|&id| id.clone()).collect(),
        from: MusicalTime::ticks(von),
        to: MusicalTime::ticks(bis),
    }
}

fn glied(p: &Project, platz: usize, repeats: u32, pausen: Vec<ChainPause>) -> PatternRepeat {
    PatternRepeat {
        pauses: pausen,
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

/// Eine Kette aus einem einzigen Glied über das erste Muster.
fn eins(p: &Project, repeats: u32, pausen: Vec<ChainPause>) -> Project {
    mit_kette(p, vec![glied(p, 0, repeats, pausen)])
}

fn live_events(p: &Project) -> Vec<IndexedEvent> {
    let plan = compile_project(p, RATE).expect("Live-Plan");
    plan.global_sequencer.expect("globaler Sequenzer").events
}

fn ist_note(e: &IndexedEvent) -> bool {
    ist_anschlag(e.template.kind) || ist_ende(e.template.kind)
}

/// Ein Ton in Frames, mit der Kennung, an der ihn der nahtlose Plantausch wiederfindet.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Ton<'a> {
    von: u64,
    bis: u64,
    note: &'a str,
    durchgang: u32,
    unter: u16,
}

/// Die Töne eines Plans, nach ihrem Anfang geordnet. Prüft nebenbei, was jeder Plan halten muss: keine Kennung zweimal,
/// zu jedem Anschlag ein Ende.
fn toene<'a>(p: &'a Project, registry: &IdRegistry, events: &[IndexedEvent]) -> Vec<Ton<'a>> {
    let namen: BTreeMap<ObjectHandle, &'a str> = p
        .patterns
        .iter()
        .flat_map(|m| m.notes.iter())
        .map(|n| (registry.handle(&n.id).unwrap(), n.id.0.as_str()))
        .collect();
    let mut anfaenge = BTreeMap::new();
    let mut enden = BTreeMap::new();
    for e in events.iter().filter(|e| ist_note(e)) {
        let k = e.template.identity;
        let seite = if ist_anschlag(e.template.kind) {
            &mut anfaenge
        } else {
            &mut enden
        };
        let doppelt = seite.insert((k.event, k.occurrence, k.sub_index), e.frame);
        assert_eq!(doppelt, None, "Kennung zweimal im Plan: {k:?}");
    }
    let mut gefunden: Vec<Ton<'a>> = anfaenge
        .into_iter()
        .map(|(k, von)| Ton {
            von,
            bis: enden.remove(&k).expect("zu jedem Anschlag ein Ende"),
            note: namen[&k.0],
            durchgang: k.1,
            unter: k.2,
        })
        .collect();
    assert!(enden.is_empty(), "ein Ende ohne Anschlag");
    gefunden.sort();
    gefunden
}

fn live(p: &Project) -> Vec<Ton<'_>> {
    let plan = compile_project(p, RATE).expect("Live-Plan");
    let global = plan.global_sequencer.as_ref().expect("globaler Sequenzer");
    toene(p, &plan.registry, &global.events)
}

/// Was live klingt: Note, von, bis, in Ticks ab dem Anfang der Kette.
fn hoerbar(p: &Project) -> Vec<(&str, i64, i64)> {
    let tick = |frame: u64| {
        assert_eq!(
            frame % FRAMES_JE_TICK,
            0,
            "Frame {frame} liegt auf keinem Tick"
        );
        (frame / FRAMES_JE_TICK) as i64
    };
    live(p)
        .into_iter()
        .map(|t| (t.note, tick(t.von), tick(t.bis)))
        .collect()
}

/// Ohne wirksame Pause ist der Plan Ereignis für Ereignis derselbe wie ganz ohne Pausen, live wie im Export: auch mit
/// einem Namen, mit einer Spur, die es nicht gibt, mit einer Pause hinter dem Ende ihres Glieds und bei ausgeschalteter
/// Kette.
#[test]
fn ohne_wirksame_pause_derselbe_plan() {
    let p = viertel();
    let kick = spur(&p, 0);
    let fort = ObjectId("track:fort".into());
    let plan = |kette: Vec<PatternRepeat>, an: bool| {
        let mut p = mit_kette(&p, kette);
        p.global_sequencer.as_mut().unwrap().state.chain_enabled = an;
        let export = compile_sequencer_render(&p, 2, RATE).expect("Export");
        (live_events(&p), export.timeline.events)
    };
    let kette = |pausen: Vec<ChainPause>| vec![glied(&p, 0, 2, pausen), glied(&p, 1, 1, vec![])];
    let alt = plan(kette(vec![]), true);
    assert_eq!(alt.0.iter().filter(|e| ist_note(e)).count(), 3 * 16 * 2);

    let mut benannt = kette(vec![]);
    benannt[0].name = Some("Aufbau".into());
    assert!(plan(benannt, true) == alt, "ein Name ändert nichts");
    let unbekannt = kette(vec![pause(&[&fort], 0, TAKT)]);
    assert!(plan(unbekannt, true) == alt, "eine Spur, die es nicht gibt");
    let dahinter = kette(vec![pause(&[&kick], 2 * TAKT, 9 * TAKT)]);
    assert!(plan(dahinter, true) == alt, "hinter dem Ende des Glieds");

    let echt = kette(vec![pause(&[&kick], 0, TAKT)]);
    let mit = plan(echt.clone(), true);
    assert!(
        mit.0 != alt.0 && mit.1 != alt.1,
        "der Vergleich sieht eine echte Pause"
    );
    assert!(
        plan(echt, false) == plan(kette(vec![]), false),
        "ohne laufende Kette gibt es keine Pausen"
    );
}

/// Die Pause nimmt genau ihre Spuren in genau ihrem Bereich, den Anfang mit und das Ende nicht. Reglerfahrten und
/// Musterwechsel laufen weiter.
#[test]
fn pause_nimmt_genau_ihre_spuren_im_genannten_bereich() {
    let mut p = viertel();
    let bahn: AutomationLane = serde_json::from_value(json!({
        "id":"bahn","targetId":spur(&p, 0),"parameter":"spurPegel","enabled":true,"mode":"read",
        "points":[
            {"id":"bahn:a","at":{"tick":0,"subTick":0},"value":0.5,"curve":"linear"},
            {"id":"bahn:b","at":{"tick":1920,"subTick":0},"value":0.9,"curve":"linear"}
        ]
    }))
    .unwrap();
    p.patterns[0].automation_ids.push(bahn.id.clone());
    p.automation.push(bahn);
    let (kick, hihat) = (spur(&p, 0), spur(&p, 2));
    let ohne = eins(&p, 2, vec![]);
    let mit = eins(&p, 2, vec![pause(&[&kick, &hihat], 960, TAKT + 1920)]);

    let mut soll = hoerbar(&ohne);
    let vorher = soll.len();
    soll.retain(|(note, von, _)| {
        let gemeint = note.starts_with("m0s0") || note.starts_with("m0s2");
        !(gemeint && (960..TAKT + 1920).contains(von))
    });
    assert_eq!(vorher - soll.len(), 2 * 5, "je Spur fünf Viertel");
    assert_eq!(hoerbar(&mit), soll);

    let uebrige = |p: &Project| -> Vec<IndexedEvent> {
        let mut events = live_events(p);
        events.retain(|e| !ist_note(e));
        events
    };
    assert!(
        uebrige(&ohne).len() > 2,
        "nicht nur Musterwechsel, auch Bahnpunkte"
    );
    assert_eq!(uebrige(&mit), uebrige(&ohne));
}

/// Ein Pad endet am Anfang der Pause. Nach ihr kommt es wieder, sobald noch ein ganzer Takt übrig ist, auch wenn es
/// mitten in der Pause begonnen hätte; ein kürzerer Rest bleibt weg.
#[test]
fn pad_endet_am_pausenanfang_und_kommt_mit_dem_rest_wieder() {
    let mut p = leer(120);
    let pad = spur(&p, 3);
    setze(&mut p, 0, 4, vec![note("pad", &pad, 0, 4 * TAKT)]);
    let mit = |bereiche: &[(i64, i64)]| {
        let pausen = bereiche.iter().map(|&(von, bis)| pause(&[&pad], von, bis));
        eins(&p, 1, pausen.collect())
    };
    assert_eq!(
        hoerbar(&mit(&[(TAKT, 2 * TAKT)])),
        [("pad", 0, TAKT), ("pad", 2 * TAKT, 4 * TAKT)]
    );
    // Genau ein Takt übrig: Es kommt wieder. Ein Tick weniger: Es bleibt weg.
    assert_eq!(
        hoerbar(&mit(&[(TAKT, 3 * TAKT)])),
        [("pad", 0, TAKT), ("pad", 3 * TAKT, 4 * TAKT)]
    );
    assert_eq!(hoerbar(&mit(&[(TAKT, 3 * TAKT + 1)])), [("pad", 0, TAKT)]);
    // In der Pause begonnen, mit und ohne genug Rest.
    assert_eq!(hoerbar(&mit(&[(0, TAKT)])), [("pad", TAKT, 4 * TAKT)]);
    assert!(hoerbar(&mit(&[(0, 3 * TAKT + 1)])).is_empty());
    // Stoßen sie aneinander, sind sie eine.
    assert_eq!(
        hoerbar(&mit(&[(2 * TAKT, 3 * TAKT), (TAKT, TAKT + 960)])),
        [
            ("pad", 0, TAKT),
            ("pad", TAKT + 960, 2 * TAKT),
            ("pad", 3 * TAKT, 4 * TAKT)
        ]
    );
    assert_eq!(
        hoerbar(&mit(&[(TAKT, 2 * TAKT), (2 * TAKT, 3 * TAKT)])),
        [("pad", 0, TAKT), ("pad", 3 * TAKT, 4 * TAKT)]
    );
}

/// Eine Pause zählt über die Wiederholungen ihres Glieds hinweg, und jedes Glied zählt von seinem eigenen Anfang.
#[test]
fn pause_ueber_die_grenze_zweier_wiederholungen() {
    let mut p = leer(120);
    let (kick, pad) = (spur(&p, 0), spur(&p, 3));
    let mut noten = vec![note("pad", &pad, 0, TAKT)];
    noten.extend((0..4).map(|v| note(&format!("kick{v}"), &kick, v * 960, 240)));
    setze(&mut p, 0, 1, noten);

    // Von der Mitte des zweiten bis zur Mitte des dritten Durchgangs.
    let bereich = 5760..9600;
    let mit = eins(
        &p,
        4,
        vec![pause(&[&kick, &pad], bereich.start, bereich.end)],
    );
    let (kicks, pads): (Vec<_>, Vec<_>) = hoerbar(&mit)
        .into_iter()
        .partition(|(note, ..)| note.starts_with("kick"));
    let kicks: Vec<i64> = kicks.into_iter().map(|(_, von, _)| von).collect();
    let soll: Vec<i64> = (0..16)
        .map(|v| v * 960)
        .filter(|v| !bereich.contains(v))
        .collect();
    assert_eq!(kicks, soll);
    assert_eq!(kicks.len(), 12);
    // Der dritte Durchgang des Pads begänne in der Pause; danach bliebe ihm nur ein halber Takt.
    assert_eq!(
        pads,
        [
            ("pad", 0, TAKT),
            ("pad", TAKT, 5760),
            ("pad", 3 * TAKT, 4 * TAKT)
        ]
    );

    let zweites = mit_kette(
        &p,
        vec![
            glied(&p, 0, 2, vec![]),
            glied(&p, 0, 2, vec![pause(&[&kick], TAKT, 2 * TAKT)]),
        ],
    );
    let kicks: Vec<i64> = hoerbar(&zweites)
        .into_iter()
        .filter(|(note, ..)| note.starts_with("kick"))
        .map(|(_, von, _)| von)
        .collect();
    assert_eq!(kicks, (0..12).map(|v| v * 960).collect::<Vec<i64>>());
}

#[test]
fn alte_datei_laeuft_byte_fuer_byte_rund() {
    let alt = r#"{"patternId":"pattern:1","repeats":2}"#;
    let teil: PatternRepeat = serde_json::from_str(alt).unwrap();
    assert!(teil.name.is_none() && teil.pauses.is_empty());
    assert_eq!(serde_json::to_string(&teil).unwrap(), alt);

    let p = viertel();
    let p = mit_kette(&p, vec![glied(&p, 0, 2, vec![]), glied(&p, 1, 1, vec![])]);
    let text = serde_json::to_string(&p).unwrap();
    assert!(!text.contains("\"pauses\""));
    let wieder: Project = serde_json::from_str(&text).unwrap();
    assert_eq!(serde_json::to_string(&wieder).unwrap(), text);

    let neu = r#"{"patternId":"pattern:1","repeats":2,"name":"Aufbau","pauses":[{"trackIds":["track:1"],"from":{"tick":0,"subTick":0},"to":{"tick":30720,"subTick":0}}]}"#;
    let teil: PatternRepeat = serde_json::from_str(neu).unwrap();
    let spur = ObjectId("track:1".into());
    assert_eq!(teil.name.as_deref(), Some("Aufbau"));
    assert_eq!(teil.pauses, [pause(&[&spur], 0, 30_720)]);
    assert_eq!(serde_json::to_string(&teil).unwrap(), neu);
}

/// Ein zufälliges Stück: drei Muster zu einem bis vier Takten mit Noten jeder Art und Länge, fünf Glieder mit bis zu vier
/// Pausen, die sich überlappen und über das Ende hinausreichen dürfen.
fn zufallsstueck(wurf: &mut impl FnMut(i64) -> i64) -> Project {
    let mut p = leer(134);
    let spuren: Vec<ObjectId> = (0..4).map(|stimme| spur(&p, stimme)).collect();
    for platz in 0..3 {
        let takte = 1 + wurf(4);
        let mut noten = Vec::new();
        for i in 0..24 {
            let wo = wurf(4) as usize;
            let mut start = wurf(takte * 16) * 240;
            if wurf(3) == 0 {
                start += wurf(240);
            }
            let laengste = [240, 2 * TAKT, 4 * TAKT][wurf(3) as usize];
            let dauer = 1 + wurf(laengste);
            let mut n = note(&format!("m{platz}n{i}"), &spuren[wo], start, dauer);
            match wurf(6) {
                0 => n.mode = NoteMode::OneShot,
                1 => n.ratchet = 2 + wurf(3) as u8,
                2 => {
                    n.flam = Some(Flam {
                        strokes: 2 + wurf(2) as u8,
                        ms: 5 + wurf(56) as u8,
                    });
                }
                _ => {}
            }
            noten.push(n);
        }
        setze(&mut p, platz, takte, noten);
    }
    let mut kette = Vec::new();
    for _ in 0..5 {
        let platz = wurf(3) as usize;
        let repeats = 1 + wurf(3) as u32;
        let laenge = p.patterns[platz].length.tick * i64::from(repeats);
        let mut pausen = Vec::new();
        for _ in 0..wurf(5) {
            let raster = if wurf(3) == 0 { 1 } else { 240 };
            let von = wurf(laenge / raster) * raster;
            let bis = von + (1 + wurf(2 * TAKT / raster)) * raster;
            let (eine, andere) = (wurf(4) as usize, wurf(4) as usize);
            pausen.push(pause(&[&spuren[eine], &spuren[andere]], von, bis));
        }
        kette.push(glied(&p, platz, repeats, pausen));
    }
    mit_kette(&p, kette)
}

/// Der Live-Plan und der Datei-Export ergeben dieselben Noten, Ereignis für Ereignis, auch wenn der Export mitten in
/// einem Muster aufhört: Dann sind es dieselben Töne, am Ende gekappt.
#[test]
fn live_plan_und_export_ergeben_dieselben_noten() {
    let mut saat = 0x2270_0001_u64;
    let mut wurf = |n: i64| {
        saat ^= saat << 13;
        saat ^= saat >> 7;
        saat ^= saat << 17;
        ((saat >> 20) % n as u64) as i64
    };
    let nur_noten = |events: &[IndexedEvent]| -> Vec<IndexedEvent> {
        events.iter().filter(|e| ist_note(e)).copied().collect()
    };
    let (mut neueinsaetze, mut gekappt) = (0, 0);
    for lauf in 0..60 {
        let mut p = zufallsstueck(&mut wurf);
        let soll = nur_noten(&live_events(&p));
        let einmal = compile_sequencer_render(&p, 1, RATE).expect("Export");
        assert_eq!(nur_noten(&einmal.timeline.events), soll, "Lauf {lauf}");
        let zweimal = compile_sequencer_render(&p, 2, RATE).expect("Export");
        assert_eq!(
            nur_noten(&zweimal.timeline.events).len(),
            2 * soll.len(),
            "Lauf {lauf}: zwei Durchläufe"
        );
        neueinsaetze += live(&p).iter().filter(|t| t.unter >= 4).count();

        // Ein Flam rückt am Ende eines Renders zusammen, damit sein letzter Schlag nicht hängt; darum hier ohne.
        for n in p.patterns.iter_mut().flat_map(|m| m.notes.iter_mut()) {
            n.flam = None;
        }
        let state = &p.global_sequencer.as_ref().unwrap().state;
        let ticks: i64 = state
            .chain
            .iter()
            .map(|teil| {
                let muster = p.patterns.iter().find(|m| m.id == teil.pattern_id).unwrap();
                muster.length.tick * i64::from(teil.repeats)
            })
            .sum();
        let takte = 1 + wurf(ticks / TAKT);
        let laenge = Renderlaenge::Takte(takte as u32);
        let kurz = compile_sequencer_render_laenge(&p, None, laenge, RATE).expect("Export");
        let ende = kurz
            .timeline
            .frame_at(MusicalTime::ticks(takte * TAKT))
            .unwrap();
        let mut soll: Vec<Ton> = live(&p).into_iter().filter(|t| t.von < ende).collect();
        for ton in &mut soll {
            gekappt += usize::from(ton.bis > ende);
            ton.bis = ton.bis.min(ende);
        }
        soll.sort();
        assert_eq!(
            toene(&p, &kurz.registry, &kurz.timeline.events),
            soll,
            "Lauf {lauf}: {takte} Takte"
        );
    }
    assert!(
        neueinsaetze > 0 && gekappt > 0,
        "der Vergleich hat nichts gesehen: {neueinsaetze} Neueinsätze, {gekappt} gekappt"
    );
}

/// Ein gelöschtes Gerät verschwindet mit seinen Spuren aus den Pausen; eine Pause, die niemanden mehr nennt, geht mit.
#[test]
fn geloeschte_spur_verschwindet_aus_der_pause() {
    let mut p = viertel();
    let kick = spur(&p, 0);
    let angelegt = crate::projekt::geraete::tat(
        &mut p,
        &json!({"tat":"geraetAnlegen","art":"acidbass","besitzer":"global"}),
        0x2270_0002,
    )
    .expect("Gerät angelegt");
    let geraet = angelegt.felder["geraet"]["id"].as_str().unwrap();
    let bass = ObjectId(format!("{geraet}:bass"));
    let mut p = eins(
        &p,
        1,
        vec![
            pause(&[&bass], 0, 960),
            pause(&[&bass, &kick], 960, 1920),
            pause(&[&kick], 1920, 2880),
        ],
    );
    crate::projekt::geraete::tat(
        &mut p,
        &json!({"tat":"geraetEntfernen","geraet":geraet,"spurenBehalten":false}),
        0,
    )
    .expect("Gerät entfernt");
    let kette = &p.global_sequencer.as_ref().unwrap().state.chain;
    assert_eq!(
        kette[0].pauses,
        [pause(&[&kick], 960, 1920), pause(&[&kick], 1920, 2880)]
    );
    p.validate().unwrap();
}

/// Vierzig Glieder: Der alte Rasterweg hört bei sechzehn auf, das Projekt nicht.
#[test]
fn kette_mit_vierzig_gliedern() {
    let p = viertel();
    let kick = spur(&p, 0);
    // Jedes zweite Glied ohne Kick in seiner ersten Hälfte.
    let kette = (0..40)
        .map(|nr| {
            let pausen = match nr % 2 {
                0 => vec![],
                _ => vec![pause(&[&kick], 0, 1920)],
            };
            glied(&p, nr % 2, 1, pausen)
        })
        .collect();
    let p = mit_kette(&p, kette);
    let klingt = hoerbar(&p);
    assert_eq!(klingt.len(), 40 * 16 - 20 * 2);
    for nr in 0..40 {
        let kicks = klingt
            .iter()
            .filter(|(note, von, _)| note.contains("s0") && von / TAKT == nr)
            .count();
        assert_eq!(kicks, if nr % 2 == 0 { 4 } else { 2 }, "Glied {nr}");
    }
    let export = compile_sequencer_render(&p, 1, RATE).expect("Export");
    assert_eq!(
        toene(&p, &export.registry, &export.timeline.events),
        live(&p)
    );
}

/// Ein `to` hinter dem Ende und eine Spur, die es nicht gibt, machen keine Datei unlesbar: Beim Planen wird geklemmt.
/// Was die Prüfung abweist, nennt seinen Grund.
#[test]
fn to_hinter_dem_ende_ist_gueltig_und_die_pruefregel_haelt() {
    let p = viertel();
    let kick = spur(&p, 0);
    let fort = ObjectId("track:fort".into());
    let lang = mit_kette(
        &p,
        vec![
            glied(&p, 0, 1, vec![pause(&[&kick, &fort], 1920, 1_000 * TAKT)]),
            glied(&p, 1, 1, vec![]),
        ],
    );
    let kicks: Vec<i64> = hoerbar(&lang)
        .into_iter()
        .filter(|(note, ..)| note.contains("s0"))
        .map(|(_, von, _)| von)
        .collect();
    assert_eq!(kicks, [0, 960, TAKT, TAKT + 960, TAKT + 1920, TAKT + 2880]);

    let pruefe = |teil: PatternRepeat| {
        let mut p = p.clone();
        let state = &mut p.global_sequencer.as_mut().unwrap().state;
        state.chain = vec![teil];
        state.chain_enabled = true;
        p.validate()
    };
    let benannt = |zeichen: usize| PatternRepeat {
        name: Some("ü".repeat(zeichen)),
        ..glied(&p, 0, 1, vec![])
    };
    let mit = |pausen: Vec<ChainPause>| glied(&p, 0, 1, pausen);
    assert_eq!(pruefe(benannt(120)), Ok(()));
    assert_eq!(pruefe(mit(vec![pause(&[&kick], 0, 1); 256])), Ok(()));
    for (teil, grund) in [
        (benannt(121), "120 Zeichen"),
        (mit(vec![pause(&[&kick], 0, 1); 257]), "256 Pausen"),
        (mit(vec![pause(&[&kick], -1, 240)]), "Pause der Kette"),
        (mit(vec![pause(&[&kick], 240, 240)]), "Pause der Kette"),
        (mit(vec![pause(&[&kick], 480, 240)]), "Pause der Kette"),
    ] {
        let absage = pruefe(teil).unwrap_err();
        assert!(absage.contains(grund), "{grund}: {absage}");
    }
}

/// Jeder Schlag eines Wirbels und eines Flams zählt für sich, nach seiner eigenen Zeit.
#[test]
fn jeder_schlag_zaehlt_fuer_sich() {
    let mut p = leer(120);
    let snare = spur(&p, 1);
    // Vier Schläge bei 0, 60, 120 und 180.
    let mut wirbel = note("wirbel", &snare, 0, 960);
    wirbel.ratchet = 4;
    setze(&mut p, 0, 1, vec![wirbel]);
    let mit = eins(&p, 1, vec![pause(&[&snare], 90, 150)]);
    assert_eq!(
        hoerbar(&mit),
        [("wirbel", 0, 60), ("wirbel", 60, 90), ("wirbel", 180, 960)]
    );

    // Drei Schläge im Abstand von 60 ms, also 115,2 Ticks oder 2880 Frames. Die Pause liegt um den zweiten.
    let mut flam = note("flam", &snare, 0, 960);
    flam.flam = Some(Flam { strokes: 3, ms: 60 });
    setze(&mut p, 0, 1, vec![flam]);
    let frames = |pausen: Vec<ChainPause>| -> Vec<(u64, u64)> {
        let p = eins(&p, 1, pausen);
        live(&p).iter().map(|t| (t.von, t.bis)).collect()
    };
    assert_eq!(frames(vec![]), [(0, 2880), (2880, 5760), (5760, 24_000)]);
    assert_eq!(
        frames(vec![pause(&[&snare], 100, 200)]),
        [(0, 2500), (5760, 24_000)]
    );
}

/// Ein Einzelschlag klingt aus und hört auf kein Ende. Hat er vor der Pause begonnen, setzt er nach ihr nicht noch einmal
/// ein: Er klänge doppelt. Hätte er in der Pause begonnen, setzt er nach ihr zum ersten Mal ein.
#[test]
fn einzelschlag_setzt_nicht_doppelt_ein() {
    let mut p = leer(120);
    let flaeche = spur(&p, 3);
    let mut sample = note("sample", &flaeche, 0, 4 * TAKT);
    sample.mode = NoteMode::OneShot;
    setze(&mut p, 0, 4, vec![sample]);
    let mit = |von: i64, bis: i64| eins(&p, 1, vec![pause(&[&flaeche], von, bis)]);
    assert_eq!(hoerbar(&mit(TAKT, 2 * TAKT)), [("sample", 0, TAKT)]);
    assert_eq!(hoerbar(&mit(0, TAKT)), [("sample", TAKT, 4 * TAKT)]);
}

/// Der Neueinsatz trägt eine eigene Kennung, und sie bleibt dieselbe, wenn weiter vorn eine Pause dazukommt: Daran findet
/// der nahtlose Plantausch den klingenden Ton wieder.
#[test]
fn neueinsatz_behaelt_beim_weitermalen_seine_kennung() {
    let mut p = leer(120);
    let pad = spur(&p, 3);
    setze(&mut p, 0, 8, vec![note("pad", &pad, 0, 8 * TAKT)]);
    let kennungen = |pausen: Vec<ChainPause>| -> Vec<(u64, u16)> {
        let p = eins(&p, 1, pausen);
        let takt = TAKT as u64 * FRAMES_JE_TICK;
        live(&p).iter().map(|t| (t.von / takt, t.unter)).collect()
    };
    let hinten = pause(&[&pad], 5 * TAKT, 6 * TAKT);
    let eine = kennungen(vec![hinten.clone()]);
    let beide = kennungen(vec![hinten, pause(&[&pad], TAKT, 2 * TAKT)]);
    assert_eq!((eine.len(), beide.len()), (2, 3));
    assert_eq!(
        eine[0],
        (0, 0),
        "die erste Hälfte behält die Kennung der Note"
    );
    assert_eq!((beide[0], beide[2]), (eine[0], eine[1]));
    assert_eq!((beide[1].0, beide[2].0), (2, 6));
    assert_ne!(beide[1].1, beide[2].1);
}
