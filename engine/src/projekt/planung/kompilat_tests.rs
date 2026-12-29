//! Der Plan mit Gedächtnis gegen den Plan ohne Gedächtnis.
//!
//! Nach jeder von vielen zufälligen Änderungen muss der Plan aus Musterkompilat und Kennungstafel Ereignis für Ereignis
//! derselbe sein.

use super::*;
use crate::projekt::Rundenwahl;
use crate::projekt::notenblatt::arbeit;
use crate::projekt::{AutomationMode, AutomationPoint, Flam, PatternRepeat, ShuffleGrid};
use serde_json::json;
use std::cell::Cell;
use std::collections::BTreeMap;

const RATE: u32 = 48_000;

thread_local! {
    /// Kontrolle: Der Schlüssel des Musterkompilats vergisst die Länge des Musters.
    pub(super) static LAENGE_EGAL: Cell<bool> = const { Cell::new(false) };
    /// Kontrolle: Er vergisst den Schwung.
    pub(super) static SCHWUNG_EGAL: Cell<bool> = const { Cell::new(false) };
}

/// xorshift64* mit fester Saat: Ein roter Lauf lässt sich wiederholen.
struct Wuerfel(u64);

impl Wuerfel {
    fn roh(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    /// 0 bis `n` − 1.
    fn bis(&mut self, n: usize) -> usize {
        ((self.roh() >> 33) % n.max(1) as u64) as usize
    }

    /// Eine Stelle vor `ende`, meist auf einem Raster von 60 Ticks, jede vierte dazwischen.
    fn stelle(&mut self, ende: MusicalTime) -> MusicalTime {
        let tick = self.bis(ende.tick as usize) as i64;
        if self.bis(4) == 0 {
            MusicalTime {
                tick,
                sub_tick: (self.roh() >> 32) as u32,
            }
        } else {
            MusicalTime::ticks(tick - tick % 60)
        }
    }
}

/// Acht Muster mit je 24 Noten auf vier Stimmen und einem Charon; die Kette ist aus.
fn projekt() -> Project {
    let alle = vec![vec![vec![false; 16]; 4]; 8];
    let mut p = crate::projekt::migration::migrate(
        &json!({"sequenzer":{"stimmen":4,"bpm":134,"musterAlle":alle}}),
        "planung-kompilat",
    )
    .expect("Sequenzerprojekt");
    crate::projekt::geraete::tat(
        &mut p,
        &json!({"tat":"geraetAnlegen","art":"acidbass","besitzer":"global"}),
        0x2002_0001,
    )
    .expect("Charon");
    let spuren = p.global_sequencer.as_ref().unwrap().track_ids.clone();
    let mut w = Wuerfel(0x2002);
    for (m, muster) in p.patterns.iter_mut().enumerate() {
        let laenge = muster.length;
        muster.notes = (0..24)
            .map(|i| note(&mut w, format!("m{m}n{i}"), laenge, &spuren))
            .collect();
    }
    p.global_sequencer.as_mut().unwrap().state.chain_enabled = false;
    p.validate().expect("Ausgangsprojekt");
    p
}

fn note(w: &mut Wuerfel, id: String, laenge: MusicalTime, spuren: &[ObjectId]) -> Note {
    let mut note = Note {
        id: ObjectId(id),
        track_id: spuren[w.bis(spuren.len())].clone(),
        start: w.stelle(laenge),
        duration: MusicalTime::ticks(1 + w.bis(1200) as i64),
        pitch: w.bis(128) as u8,
        velocity: 1 + w.bis(127) as u8,
        release_velocity: w.bis(128) as u8,
        mode: if w.bis(2) == 0 {
            NoteMode::Gate
        } else {
            NoteMode::OneShot
        },
        ratchet: 1 + w.bis(4) as u8,
        original_start: None,
        ratchet_shape: None,
        flam: None,
        chance: None,
        runde: None,
        silbe: None,
    };
    wuerfle(&mut note);
    note
}

/// Ein Teil der Noten hängt an Chance und Runde oder trägt eine Silbe. Sie folgen aus Tonhöhe und Anschlag, damit kein
/// weiterer Zug die Folge der Änderungen verschiebt.
fn wuerfle(note: &mut Note) {
    note.silbe = note
        .velocity
        .is_multiple_of(7)
        .then_some(1 + note.pitch % 64);
    note.chance = note.pitch.is_multiple_of(3).then_some(1 + note.pitch % 99);
    note.runde = note.velocity.is_multiple_of(5).then_some(Rundenwahl {
        a: 1 + note.velocity % 4,
        b: 4,
    });
}

/// Eine zufällige Änderung an Noten, Bahnen, Spurfolge, Kette, Länge, Musterwahl oder Klang; der Rückgabewert nennt sie. Ob
/// das Ergebnis gilt, entscheidet danach `Project::validate`.
fn aendere(p: &mut Project, w: &mut Wuerfel, nr: usize) -> &'static str {
    // Verschiedene Anfänge: Neue Objekte landen vorn, mitten und hinten in der Kennungstafel.
    let neu = format!(
        "{}{nr}",
        ["a-", "m3n", "note:zufall:", "track:0", "zz"][w.bis(5)]
    );
    let spuren = p.global_sequencer.as_ref().unwrap().track_ids.clone();
    let spur = spuren[w.bis(spuren.len())].clone();
    let m = w.bis(p.patterns.len());
    let muster_id = p.patterns[m].id.clone();
    let laenge = p.patterns[m].length;
    let noten = p.patterns[m].notes.len();
    let i = w.bis(noten);
    match w.bis(20) {
        0 if noten > 0 => {
            p.patterns[m].notes[i].start = w.stelle(laenge);
            "verschoben"
        }
        1 if noten > 0 => {
            let n = &mut p.patterns[m].notes[i];
            n.pitch = w.bis(128) as u8;
            wuerfle(n);
            "Tonhöhe"
        }
        2 if noten > 0 => {
            p.patterns[m].notes.remove(i);
            "gelöscht"
        }
        3 => {
            let frisch = note(w, neu, laenge, &spuren);
            let platz = w.bis(noten + 1);
            p.patterns[m].notes.insert(platz, frisch);
            "neue Note"
        }
        4 if noten > 0 => {
            let n = &mut p.patterns[m].notes[i];
            n.velocity = 1 + w.bis(127) as u8;
            wuerfle(n);
            "Anschlag"
        }
        5 if noten > 0 => {
            p.patterns[m].notes[i].ratchet = 1 + w.bis(4) as u8;
            "Wiederholung"
        }
        6 if noten > 0 => {
            let n = &mut p.patterns[m].notes[i];
            n.mode = match n.mode {
                NoteMode::Gate => NoteMode::OneShot,
                NoteMode::OneShot => NoteMode::Gate,
            };
            "Modus"
        }
        7 if noten > 0 => {
            p.patterns[m].notes[i].duration = MusicalTime::ticks(1 + w.bis(4000) as i64);
            "Dauer"
        }
        8 if noten > 0 => {
            p.patterns[m].notes[i].track_id = spur;
            "Spur der Note"
        }
        9 => {
            // Geräteregler werden Strecken, alles übrige Punkte.
            let (parameter, unten, oben) = if spur.0.ends_with(":bass") {
                ("filter.baseHz", 200.0, 2000.0)
            } else {
                ("spurPegel", 0.0, 1.0)
            };
            let mut stellen: Vec<MusicalTime> =
                (0..1 + w.bis(6)).map(|_| w.stelle(laenge)).collect();
            stellen.sort();
            stellen.dedup();
            let points = stellen
                .into_iter()
                .enumerate()
                .map(|(k, at)| AutomationPoint {
                    id: ObjectId(format!("{neu}:p{k}")),
                    at,
                    value: unten + (oben - unten) * w.bis(1000) as f64 / 1000.0,
                    curve: if w.bis(2) == 0 { "linear" } else { "hold" }.into(),
                })
                .collect();
            let id = ObjectId(format!("{neu}:bahn"));
            p.automation.push(AutomationLane {
                id: id.clone(),
                target_id: spur,
                effect_id: None,
                parameter: parameter.into(),
                enabled: w.bis(5) > 0,
                mode: AutomationMode::Read,
                points,
                rhythmus: None,
            });
            p.patterns[m].automation_ids.push(id);
            "neue Bahn"
        }
        10 if !p.automation.is_empty() => {
            let bahn = w.bis(p.automation.len());
            match p.automation[bahn].points.last_mut() {
                Some(punkt) => punkt.value *= 0.9,
                None => p.automation[bahn].enabled ^= true,
            }
            "Bahnpunkt"
        }
        11 => {
            let folge = &mut p.global_sequencer.as_mut().unwrap().track_ids;
            let (a, b) = (w.bis(folge.len()), w.bis(folge.len()));
            folge.swap(a, b);
            "Spurfolge"
        }
        12 => {
            let alle: Vec<ObjectId> = p.patterns.iter().map(|m| m.id.clone()).collect();
            let state = &mut p.global_sequencer.as_mut().unwrap().state;
            state.chain_enabled = w.bis(3) > 0;
            state.chain = (0..1 + w.bis(5))
                .map(|k| {
                    PatternRepeat::new(
                        alle[w.bis(alle.len())].clone(),
                        // Ein Glied mit 0 überspringt sein Muster; das erste klingt immer.
                        if k == 0 { 1 } else { w.bis(4) as u32 },
                    )
                })
                .collect();
            "Kette"
        }
        13 => {
            let kurz = [960, 1920, 3840, 5760, 7680][w.bis(5)];
            p.patterns[m].length = MusicalTime::ticks(kurz);
            if noten > 0 && p.patterns[m].notes.iter().any(|n| n.start.tick >= kurz) {
                p.patterns[m].notes.retain(|n| n.start.tick < kurz);
            }
            "Länge"
        }
        14 => {
            let letzte = p.patterns[m].notes.iter().map(|n| n.start.tick).max();
            p.patterns[m].length = MusicalTime::ticks(letzte.unwrap_or(0) + 1 + w.bis(400) as i64);
            "Länge am selben Blatt"
        }
        15 => {
            let state = &mut p.global_sequencer.as_mut().unwrap().state;
            state.playing_pattern_id = muster_id;
            "spielendes Muster"
        }
        16 => {
            let geraet = spuren
                .iter()
                .find_map(|id| id.0.strip_suffix(":bass"))
                .expect("Charonspur")
                .to_string();
            let tat = if w.bis(3) == 0 {
                json!({"tat":"musterKlang","muster":muster_id,"aus":true})
            } else {
                json!({"tat":"geraetWerte","geraet":geraet,"muster":muster_id,
                    "werte":{"bass":{"filter.baseHz":200 + w.bis(1800)}}})
            };
            // Eine Absage (Muster ohne eigenen Klang) ist hier keine Änderung.
            let _ = crate::projekt::geraete::tat(p, &tat, nr as u32);
            "Klang des Musters"
        }
        17 => {
            // Nur Schwung und Saat: Die Noten bleiben dasselbe Blatt, klingen aber anderswo und in anderen Runden.
            p.patterns[m].groove.seed = nr as u64;
            let mut tracks = BTreeMap::new();
            if w.bis(2) == 0 {
                tracks.insert(spur.0, w.bis(11) as f64 / 10.0);
            }
            p.patterns[m].groove.shuffle = (w.bis(5) > 0).then(|| Shuffle {
                on: w.bis(4) > 0,
                amount: 0.5 + w.bis(26) as f64 / 100.0,
                grid: if w.bis(2) == 0 {
                    ShuffleGrid::Sixteenth
                } else {
                    ShuffleGrid::Eighth
                },
                tracks,
            });
            "Schwung am selben Blatt"
        }
        18 if noten > 0 => {
            let n = &mut p.patterns[m].notes[i];
            if w.bis(2) == 0 {
                n.ratchet = 1;
                n.flam = Some(Flam {
                    strokes: 2 + w.bis(2) as u8,
                    ms: 5 + w.bis(56) as u8,
                });
            } else {
                n.ratchet = 2 + w.bis(3) as u8;
                n.ratchet_shape = Some(RatchetShape::Rising);
            }
            "Flam oder Verlauf"
        }
        _ => {
            // Wie ein Dokument, das ein Client als Ganzes schickt: gleicher Inhalt, lauter neue Blätter.
            *p = serde_json::from_str(&serde_json::to_string(p).unwrap()).unwrap();
            "neu gelesen"
        }
    }
}

fn voller_weg(project: &Project) -> TimelinePlan {
    let registry = IdRegistry::from_project(project).unwrap();
    let global = project.global_sequencer.as_ref().unwrap();
    let state = &global.state;
    let owner = registry.handle(&global.id).unwrap();
    let klangplaetze = crate::projekt::geraete::musterklang::klangplaetze(project, &global.id);
    let mut events = Vec::new();
    let mut base = MusicalTime::ZERO;
    let mut occurrence = 0u32;
    let folge = folge_von(project, state).unwrap();
    let mut runden = Rundenzaehler::neu(folge.iter().map(|g| (&g.muster.id, g.repeats)));
    for glied in &folge {
        let pattern = glied.muster;
        for _ in 0..glied.repeats {
            let (vorkommen, je_durchlauf) = runden.naechste(&pattern.id);
            let griff = registry.handle(&pattern.id).unwrap();
            klang_am_fenster(
                &mut events,
                klangplaetze,
                base,
                owner,
                &pattern.id,
                griff,
                occurrence,
            );
            push(
                &mut events,
                base,
                ORDER_PATTERN,
                StaticIdentity {
                    container: owner,
                    event: griff,
                    occurrence,
                    sub_index: 0,
                },
                owner,
                CallbackEventKind::PatternSwitch,
                CallbackData::Pattern { pattern: griff },
            );
            events.last_mut().unwrap().template.muster = musterplatz(project, pattern);
            let end = add(base, pattern.length).unwrap();
            let ab = events.len();
            noten_wie_frueher(
                &registry,
                pattern,
                owner,
                (MusicalTime::ZERO, pattern.length),
                base,
                (base, end),
                occurrence,
                &mut events,
            );
            for e in &mut events[ab..] {
                let wurf = &mut e.template.wurf;
                *wurf = wurf.map(|w| w.gelegt(vorkommen, je_durchlauf));
            }
            append_bahnen_window(
                project,
                &registry,
                pattern,
                owner,
                MusicalTime::ZERO,
                pattern.length,
                base,
                (base, end),
                occurrence,
                &mut events,
            )
            .unwrap();
            base = end;
            occurrence += 1;
        }
    }
    TimelinePlan::new(
        Startzustand {
            deck_address: GLOBAL_ADDRESS,
            owner: TransportOwner::Live,
            initial_playing: state.playing,
            initial_position: MusicalTime::ZERO,
            default_loop: Some(MusicalRange::new(MusicalTime::ZERO, base).unwrap()),
        },
        &TempoMap::constant(state.tempo_bpm),
        RATE,
        events,
    )
    .unwrap()
}

/// Die einfache Notenschleife zum Vergleich: jede Note des Fensters, jede Kennung
/// einzeln nachgeschlagen.
#[allow(clippy::too_many_arguments)]
fn noten_wie_frueher(
    registry: &IdRegistry,
    pattern: &Pattern,
    container: ObjectHandle,
    fenster: (MusicalTime, MusicalTime),
    output_start: MusicalTime,
    ausgabe: (MusicalTime, MusicalTime),
    occurrence: u32,
    events: &mut Vec<UnframedEvent>,
) {
    let ende = add(fenster.0, fenster.1).unwrap();
    let schwung = pattern.groove.shuffle.as_ref().filter(|s| s.on);
    let silben = Silbenreihe::von(&pattern.notes);
    for note in pattern.notes.iter() {
        if note.start < fenster.0 || note.start >= ende {
            continue;
        }
        let zeiten = notenzeiten(schwung, pattern.length, note).unwrap();
        let at = add(output_start, sub(zeiten.start, fenster.0).unwrap()).unwrap();
        let ziel = Notenplatz {
            note: registry.handle(&note.id).unwrap(),
            spur: registry.handle(&note.track_id).unwrap(),
            rang: registry.spurrang(&note.track_id),
            wurf: Wurf::von(note).map(|w| w.gesaet(pattern.groove.seed)),
            silbe: silben.fuer(note),
        };
        append_note(
            note, ziel, zeiten, container, at, ausgabe, occurrence, events,
        )
        .unwrap();
    }
}

/// Vergleicht beide Wege; `Err` nennt die erste Abweichung, `Ok` die Zahl der Ereignisse.
fn vergleiche(p: &Project) -> Result<usize, String> {
    let plan = compile_project(p, RATE).map_err(|e| e.to_string())?;
    let mit = plan.global_sequencer.as_ref().unwrap();
    let ohne = voller_weg(p);
    if mit.default_loop != ohne.default_loop || mit.unframed.len() != ohne.unframed.len() {
        return Err(format!(
            "{:?} mit {} Ereignissen gegen {:?} mit {}",
            mit.default_loop,
            mit.unframed.len(),
            ohne.default_loop,
            ohne.unframed.len()
        ));
    }
    for (i, (a, b)) in mit.unframed.iter().zip(&ohne.unframed).enumerate() {
        if a != b {
            return Err(format!("Ereignis {i}: {a:?} gegen {b:?}"));
        }
    }
    for (i, (a, b)) in mit.events.iter().zip(&ohne.events).enumerate() {
        if a != b {
            return Err(format!("Frame-Ereignis {i}: {a:?} gegen {b:?}"));
        }
    }
    Ok(mit.events.len())
}

fn alte_tafel(p: &Project) -> Vec<ObjectId> {
    let mut ids = vec![
        p.id.clone(),
        p.root_arrangement_id.clone(),
        p.master.id.clone(),
    ];
    ids.extend(p.decks.iter().map(|x| x.id.clone()));
    ids.extend(p.sources.iter().map(|x| x.id.clone()));
    ids.extend(p.tracks.iter().map(|x| x.id.clone()));
    ids.extend(p.patterns.iter().map(|x| x.id.clone()));
    ids.extend(
        p.patterns
            .iter()
            .flat_map(|m| m.notes.iter().map(|x| x.id.clone())),
    );
    ids.extend(p.clips.iter().map(|x| x.id.clone()));
    ids.extend(p.arrangements.iter().map(|x| x.id.clone()));
    ids.extend(p.automation.iter().map(|x| x.id.clone()));
    ids.extend(
        p.automation
            .iter()
            .flat_map(|a| a.points.iter().map(|x| x.id.clone())),
    );
    ids.extend(p.global_sequencer.iter().map(|x| x.id.clone()));
    ids.sort();
    ids.dedup();
    ids
}

/// Handle, Kennung und Blattgriffe sind die der einfachen Tafel zum Vergleich.
fn pruefe_tafel(p: &Project) {
    let tafel = IdRegistry::from_project(p).unwrap();
    let alt = alte_tafel(p);
    for (platz, id) in alt.iter().enumerate() {
        let griff = ObjectHandle(platz as u32);
        assert_eq!(tafel.handle(id), Ok(griff), "Handle von {}", id.0);
        assert_eq!(tafel.kennung(griff), Some(id));
    }
    assert_eq!(tafel.kennung(ObjectHandle(alt.len() as u32)), None);
    assert!(tafel.handle(&ObjectId("gibt:es:nicht".into())).is_err());
    for muster in &p.patterns {
        let griffe = tafel
            .blattgriffe(&muster.notes)
            .expect("ein Blatt dieses Projekts");
        assert_eq!(griffe.len(), muster.notes.len());
        for (note, griff) in muster.notes.iter().zip(griffe) {
            assert_eq!(tafel.handle(&note.id), Ok(*griff));
        }
    }
}

/// Die Regel: Nach jeder Änderung ist der Plan mit Gedächtnis der ohne. Alte Stände kommen dazwischen zurück (wie bei
/// Rückgängig) und teilen ihre Blätter samt Übersetzung mit neueren.
#[test]
fn zufaellige_aenderungen_ereignis_fuer_ereignis_wie_der_volle_weg() {
    let mut p = projekt();
    let mut w = Wuerfel(0x1222_2026);
    let mut fruehere: Vec<Project> = Vec::new();
    let mut gewirkt: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut ereignisse = 0;
    for nr in 0..700 {
        let vorher = p.clone();
        let was = if nr % 23 == 22 {
            let platz = w.bis(fruehere.len());
            p = fruehere[platz].clone();
            "früherer Stand"
        } else {
            aendere(&mut p, &mut w, nr)
        };
        if p.validate().is_err() {
            p = vorher;
            continue;
        }
        match vergleiche(&p) {
            Ok(anzahl) => ereignisse += anzahl,
            Err(abweichung) => panic!("Schritt {nr} ({was}): {abweichung}"),
        }
        if nr % 10 == 0 {
            pruefe_tafel(&p);
        }
        *gewirkt.entry(was).or_default() += 1;
        fruehere.push(vorher);
    }
    assert!(
        ereignisse > 50_000,
        "nur {ereignisse} Ereignisse verglichen"
    );
    assert_eq!(gewirkt.len(), 21, "jede Art kam vor: {gewirkt:?}");
}

/// Kontrolle zur Regel: Ohne die Länge im Schlüssel klänge nach einer Längenänderung das alte Kompilat weiter, und der
/// Vergleich findet es.
#[test]
fn ohne_die_laenge_im_schluessel_faellt_der_vergleich() {
    let mut p = projekt();
    let spielt = p
        .global_sequencer
        .as_ref()
        .unwrap()
        .state
        .playing_pattern_id
        .clone();
    let m = p.patterns.iter().position(|x| x.id == spielt).unwrap();
    // Eine Note reicht über das neue Ende: Ihre Freigabe rückt mit der Länge.
    let ende = p.patterns[m].length;
    p.patterns[m].notes.truncate(1);
    p.patterns[m].notes[0].start = MusicalTime::ZERO;
    p.patterns[m].notes[0].duration = ende;
    p.validate().unwrap();
    vergleiche(&p).expect("vor der Änderung gleich");
    let halb = MusicalTime::ticks(ende.tick / 2);
    let mut kurz = p.clone();
    kurz.patterns[m].length = halb;
    assert!(kurz.patterns[m].notes.teilt(&p.patterns[m].notes));
    LAENGE_EGAL.set(true);
    let abweichung = vergleiche(&kurz);
    LAENGE_EGAL.set(false);
    assert!(
        abweichung.is_err(),
        "die Kontrolle findet das alte Kompilat"
    );
    vergleiche(&kurz).expect("mit der Länge im Schlüssel gleich");
    vergleiche(&p).expect("und zurück");
}

/// Dieselbe Kontrolle für den Schwung: Er liegt neben dem Blatt und verschiebt trotzdem jede zweite Note.
#[test]
fn ohne_den_schwung_im_schluessel_faellt_der_vergleich() {
    let gerade = projekt();
    let spielt = &gerade.global_sequencer.as_ref().unwrap().state;
    let m = gerade
        .patterns
        .iter()
        .position(|x| x.id == spielt.playing_pattern_id)
        .unwrap();
    vergleiche(&gerade).expect("vor der Änderung gleich");
    let mut geschwungen = gerade.clone();
    geschwungen.patterns[m].groove.shuffle = Some(Shuffle {
        on: true,
        amount: 0.66,
        grid: ShuffleGrid::Sixteenth,
        tracks: BTreeMap::new(),
    });
    assert!(
        geschwungen.patterns[m]
            .notes
            .teilt(&gerade.patterns[m].notes)
    );
    SCHWUNG_EGAL.set(true);
    let abweichung = vergleiche(&geschwungen);
    SCHWUNG_EGAL.set(false);
    assert!(
        abweichung.is_err(),
        "die Kontrolle findet das alte Kompilat"
    );
    vergleiche(&geschwungen).expect("mit dem Schwung im Schlüssel gleich");
    vergleiche(&gerade).expect("und zurück");
}

/// Übersetzt wird nur, was sich geändert hat — am Aufwand gemessen, nicht an der Uhr. Eine neue Spur verschiebt jeden
/// Handle und macht trotzdem keine Übersetzung alt.
#[test]
fn nur_das_geaenderte_muster_wird_uebersetzt() {
    let mut p = projekt();
    let alle: Vec<ObjectId> = p.patterns.iter().map(|m| m.id.clone()).collect();
    let state = &mut p.global_sequencer.as_mut().unwrap().state;
    state.chain_enabled = true;
    state.chain = alle
        .iter()
        .chain(&alle)
        .map(|id| PatternRepeat::new(id.clone(), 2))
        .collect();
    p.validate().unwrap();
    let gesamt: usize = p.patterns.iter().map(|m| m.notes.len()).sum();
    let aufwand = |p: &Project| {
        let vorher = arbeit::stand();
        compile_project(p, RATE).unwrap();
        arbeit::stand().seit(vorher)
    };
    let erst = aufwand(&p);
    assert_eq!(
        erst.uebersetzt, gesamt,
        "jedes Muster einmal, obwohl die Kette jedes viermal spielt"
    );
    assert_eq!(
        aufwand(&p),
        arbeit::Stand::default(),
        "derselbe Stand: nichts"
    );

    let mut geaendert = p.clone();
    geaendert.patterns[3].notes[0].pitch ^= 1;
    let noten = geaendert.patterns[3].notes.len();
    let nach_der_note = aufwand(&geaendert);
    assert_eq!(nach_der_note.uebersetzt, noten, "nur sein Muster");
    assert_eq!(nach_der_note.geprueft, noten);
    vergleiche(&geaendert).unwrap();

    let id = geaendert.patterns[7].notes[0].id.clone();
    let griff = |p: &Project| IdRegistry::from_project(p).unwrap().handle(&id).unwrap();
    let vorher = griff(&geaendert);
    crate::projekt::geraete::tat(
        &mut geaendert,
        &json!({"tat":"geraetAnlegen","art":"analogdrums","besitzer":"global"}),
        0x2002_0002,
    )
    .expect("Kerberos");
    assert_ne!(griff(&geaendert), vorher, "die Handles sind verschoben");
    assert_eq!(aufwand(&geaendert).uebersetzt, 0);
    vergleiche(&geaendert).unwrap();
}

/// Ein Fenster aus der Mitte eines Musters (Arrangement, Gruppen, Vorhören) nimmt nicht das Kompilat, aber dieselbe Note:
/// wie die einfache Schleife, vorn und hinten angeschnitten, mit und ohne Blattgriffe.
#[test]
fn angeschnittene_fenster_wie_die_alte_schleife() {
    let p = projekt();
    let tafel = IdRegistry::from_project(&p).unwrap();
    // Dieselben Kennungen in neuen Blättern: Diese Tafel kennt die Blätter von `p` nicht und schlägt jede Note nach.
    let gelesen: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    let fremde = IdRegistry::from_project(&gelesen).unwrap();
    assert!(fremde.blattgriffe(&p.patterns[0].notes).is_none());
    let mut w = Wuerfel(0x0300);
    let mut noten = 0;
    for runde in 0..300 {
        let muster = &p.patterns[w.bis(p.patterns.len())];
        let laenge = muster.length;
        let anfang = w.stelle(laenge);
        let weite = MusicalTime::ticks(1 + w.bis(laenge.tick as usize) as i64);
        let ziel = MusicalTime::ticks(w.bis(9000) as i64);
        let boden = add(ziel, MusicalTime::ticks(w.bis(700) as i64)).unwrap();
        let decke = add(boden, w.stelle(laenge)).unwrap();
        let behaelter = ObjectHandle(7);
        let mut frueher = Vec::new();
        noten_wie_frueher(
            &tafel,
            muster,
            behaelter,
            (anfang, weite),
            ziel,
            (boden, decke),
            5,
            &mut frueher,
        );
        noten += frueher.len();
        for tafel in [&tafel, &fremde] {
            let mut jetzt = Vec::new();
            append_pattern_window(
                &p,
                tafel,
                muster,
                behaelter,
                anfang,
                weite,
                ziel,
                (boden, decke),
                5,
                &mut jetzt,
            )
            .unwrap();
            assert_eq!(jetzt, frueher, "Runde {runde}");
        }
    }
    assert!(noten > 1000, "nur {noten} Ereignisse verglichen");
}
