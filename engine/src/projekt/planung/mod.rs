//! Ereignisse und samplegenaue musikalische Blockplanung.
//!
//! `compile_project` baut auf dem Steuerthread unveraenderliche Zeitindizes und
//! numerische Handles. `BlockPlanner` fuellt danach eine vorallokierte
//! `CallbackPayload`; der Audiocallback sucht weder Projektobjekte noch Dateipfade.

mod compiler;
mod ereignis;
mod kettenfahrt;
mod kettenpausen;
mod silben;
mod spieler;
mod wurf;
mod zeitindex;

#[cfg(test)]
#[path = "../automation_quellfenster_tests.rs"]
mod automation_quellfenster_tests;
#[cfg(test)]
mod musterklang_tests;
#[cfg(test)]
mod mustertempo_tests;
#[cfg(test)]
mod wurf_tests;

// Nur, was ausserhalb dieses Moduls benannt wird. `ProjectPlan`,
// `TimelinePlan` und `BlockReport` bleiben ueber die Rueckgabetypen von
// `compile_project` und `BlockPlanner::plan_block` erreichbar; ein
// Re-Export, den niemand schreibt, ist toter Draht.
pub use compiler::compile_project;
pub(crate) use compiler::{
    ArrangementAutomation, ArrangementPunkt, InstrumentBusAdresse, Musterkompilat, PatternNotenMix,
    PatternPreviewPlan, ProjectPlan, Renderlaenge, Sequenzmass, compile_arrangement_pattern_plan,
    compile_pattern_preview, compile_sequencer_render_laenge, compile_sequencer_render_nahtlos,
    sequenz_ende, sequenz_frames, sequenz_mass,
};
// Die Kurzformen mit ganzen Durchläufen braucht nur der Test.
#[cfg(test)]
pub(crate) use compiler::{compile_sequencer_render, compile_sequencer_render_at};
pub use ereignis::{
    CallbackClipKind, CallbackData, CallbackEvent, CallbackEventKind, CallbackNoteMode,
    CallbackPayload, EventIdentity, FAHRT_EXPONENTIELL, FAHRT_FREI, FAHRT_GEHALTEN, GLOBAL_ADDRESS,
    ObjectHandle, ParameterHandle, ResetReason,
};
// Die lineare Fahrt ist die Vorgabe der Bank (`_ =>`); benannt wird sie ausserhalb nur in deren Tests.
#[cfg(test)]
pub use ereignis::FAHRT_LINEAR;
// Die Namensbindung der Automation, eine für Live und Offline.
mod bindung;
pub(crate) use bindung::{
    Bindungen, FAHRT_BAHNEN_JE_MUSTER_MAX, FAHRT_PUNKTE_MAX, PEGELBAHNEN, binde_automation,
    geraetebereich, ist_geraeteregler,
};
pub(crate) use kettenfahrt::kettenbahnen;
pub use spieler::BlockPlanner;
pub use spieler::Kreisstand;
pub(crate) use spieler::Taktgrenze;
pub use zeitindex::{MusicalRange, TempoIndex};
pub(crate) use zeitindex::{
    add as zeit_addieren, from_units as zeit_aus_einheiten, sub as zeit_subtrahieren,
    units as subtick_einheiten,
};

use std::error::Error;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanningError {
    InvalidSampleRate,
    InvalidProject(String),
    InvalidTime(String),
    InvalidLoop(String),
    MissingObject(String),
    FrameOverflow,
    TooManyEvents,
    TooManyLoopWraps { limit: usize },
    CapacityExceeded { required: usize, capacity: usize },
}

impl fmt::Display for PlanningError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSampleRate => formatter.write_str("Geraeteabtastrate fehlt"),
            Self::InvalidProject(message)
            | Self::InvalidTime(message)
            | Self::InvalidLoop(message)
            | Self::MissingObject(message) => formatter.write_str(message),
            Self::FrameOverflow => {
                formatter.write_str("Audiogeräteframe liegt ausserhalb des Bereichs")
            }
            Self::TooManyEvents => {
                formatter.write_str("Der Ereignisplan ist groesser als sein Zahlenformat")
            }
            Self::TooManyLoopWraps { limit } => write!(
                formatter,
                "Eine Loop ueberschreitet die Grenze von {limit} Durchlaeufen pro Audioblock"
            ),
            Self::CapacityExceeded { required, capacity } => write!(
                formatter,
                "Callbackplan braucht {required} Ereignisplaetze; vorallokiert sind {capacity}"
            ),
        }
    }
}

impl Error for PlanningError {}

#[cfg(test)]
mod tests {
    use super::compiler::{ProjectPlan, TimelinePlan};
    use super::zeitindex::TempoIndex;
    use super::*;
    use crate::projekt::migration;
    use crate::projekt::{MusicalTime, TempoMap, TransportOwner};
    use serde_json::json;

    const RATE: u32 = 48_000;

    fn live_deck(pattern: serde_json::Value) -> ProjectPlan {
        let raw = json!({
            "decks": [{
                "deck": "a",
                "inhalt": "sequenzer",
                "sequenzer": {
                    "bpm": 120.0,
                    "laeuft": true,
                    "stimmen": 4,
                    "muster": pattern
                }
            }]
        });
        let project = migration::migrate(&raw, "live").unwrap();
        compile_project(&project, RATE).unwrap()
    }

    fn gate_plan() -> TimelinePlan {
        gate_plan_bei(120.0)
    }

    fn gate_plan_bei(bpm: f64) -> TimelinePlan {
        let raw = json!({
            "decks": [{
                "deck": "a",
                "inhalt": "sequenzer",
                "sequenzer": {
                    "bpm": bpm,
                    "laeuft": true,
                    "stimmen": 4,
                    "muster": [[], [], [], [true]],
                    "gates": [16]
                }
            }]
        });
        let project = migration::migrate(&raw, "gate").unwrap();
        let mut plan = compile_project(&project, RATE).unwrap();
        plan.decks.remove(0)
    }

    fn deck_plan(plan: &ProjectPlan, adresse: u8) -> &TimelinePlan {
        plan.decks
            .iter()
            .find(|zeitlinie| zeitlinie.deck_address == adresse)
            .expect("Deckzeitlinie")
    }

    fn kinds(payload: &CallbackPayload, kind: CallbackEventKind) -> Vec<&CallbackEvent> {
        payload
            .events()
            .iter()
            .filter(|event| event.kind == kind)
            .collect()
    }

    #[test]
    fn event_trifft_exakten_samplepunkt_und_geraeteframe() {
        let mut plan = live_deck(json!([[false, false, true], [], [], []]));
        let mut planner = BlockPlanner::new(plan.decks.remove(0)).unwrap();
        let mut payload = CallbackPayload::with_capacity(32);
        planner.plan_block(1_000, 11_990, &mut payload).unwrap();
        assert!(kinds(&payload, CallbackEventKind::TriggerOn).is_empty());

        planner.plan_block(20_000, 32, &mut payload).unwrap();
        let trigger = kinds(&payload, CallbackEventKind::TriggerOn);
        assert_eq!(trigger.len(), 1);
        assert_eq!(trigger[0].sample_offset, 10);
        assert_eq!(payload.event_device_frame(trigger[0]), Some(20_010));
    }

    #[test]
    fn seek_beendet_aktive_note_am_naechsten_blockanfang() {
        let mut planner = BlockPlanner::new(gate_plan()).unwrap();
        let mut payload = CallbackPayload::with_capacity(32);
        planner.plan_block(0, 1, &mut payload).unwrap();
        assert_eq!(planner.active_instances(), 1);

        planner.seek(MusicalTime::ticks(960)).unwrap();
        planner.plan_block(100, 1, &mut payload).unwrap();
        assert_eq!(kinds(&payload, CallbackEventKind::NoteOff).len(), 1);
        assert!(payload.events().iter().any(|event| {
            event.sample_offset == 0
                && event.data
                    == CallbackData::Reset {
                        reason: ResetReason::Seek,
                    }
        }));
    }

    /// Die Anschlaege eines Pakets, die mitten in ihrem Ton einsetzen.
    fn liegende(payload: &CallbackPayload) -> Vec<CallbackEvent> {
        kinds(payload, CallbackEventKind::NoteOn)
            .into_iter()
            .filter(|e| {
                matches!(
                    e.data,
                    CallbackData::Note {
                        mode: CallbackNoteMode::Liegend,
                        ..
                    }
                )
            })
            .copied()
            .collect()
    }

    /// Wer mitten in einem Ton startet oder springt, hoert ihn sofort: ein Anschlag am ersten Frame, hinter dem Reset,
    /// unter der Identitaet, die das geplante Ende sucht. Am Schleifenpunkt aendert sich nichts. Kontrollen: An
    /// seinem Anfang ist es der gewoehnliche Anschlag; ein Rest unter einem Sechzehntel bleibt weg; ein Einzelschlag kommt
    /// nie nach.
    #[test]
    fn start_und_sprung_setzen_liegende_toene_ein() {
        const TAKT: u32 = 96_000;
        let mut payload = CallbackPayload::with_capacity(64);
        let mut gestartet = gate_plan();
        gestartet.initial_position = MusicalTime::ticks(1_920);
        let mut gesprungen = BlockPlanner::new(gate_plan()).unwrap();
        gesprungen.seek(MusicalTime::ticks(1_920)).unwrap();
        for (weg, mut planner) in [
            ("Start", BlockPlanner::new(gestartet).unwrap()),
            ("Sprung", gesprungen),
        ] {
            // Bis eins hinter das Schleifenende: Der liegende Ton endet dort, der naechste Durchgang beginnt.
            planner.plan_block(0, TAKT / 2 + 1, &mut payload).unwrap();
            let ein = liegende(&payload);
            assert_eq!(ein.len(), 1, "{weg}");
            assert_eq!(ein[0].sample_offset, 0, "{weg}");
            assert!(
                matches!(ein[0].data, CallbackData::Note { vor, .. } if vor == TAKT / 2),
                "{weg}: {:?}",
                ein[0].data
            );
            let aus = kinds(&payload, CallbackEventKind::NoteOff);
            assert!(
                aus.iter()
                    .any(|e| e.identity == ein[0].identity && e.sample_offset == TAKT / 2),
                "{weg}: Sein Ende findet ihn"
            );
            assert_eq!(kinds(&payload, CallbackEventKind::NoteOn).len(), 2, "{weg}");
            assert_eq!(
                planner.active_instances(),
                1,
                "{weg}: nur der neue Durchgang"
            );
            let stelle = |art: CallbackEventKind| {
                payload.events().iter().position(|e| e.kind == art).unwrap()
            };
            if weg == "Sprung" {
                assert!(
                    stelle(CallbackEventKind::TransportReset) < stelle(CallbackEventKind::NoteOn),
                    "erst raeumen, dann einsetzen"
                );
            }
        }
        // Am Anfang des Tons, und so spaet, dass nur noch ein Rest uebrig ist (3 840 Ticks sind der Takt).
        for (tick, anschlaege) in [(0, 1), (3_700, 0)] {
            let mut planner = BlockPlanner::new(gate_plan()).unwrap();
            planner.seek(MusicalTime::ticks(tick)).unwrap();
            planner.plan_block(0, 64, &mut payload).unwrap();
            assert!(liegende(&payload).is_empty(), "Tick {tick}");
            assert_eq!(
                kinds(&payload, CallbackEventKind::NoteOn).len(),
                anschlaege,
                "Tick {tick}"
            );
        }
        // Ein Einzelschlag auf der Eins kommt nur als Frage an die Aufnahme nach: Er nennt, wie lange er her ist, und
        // der Callback lässt jeden aus, der keine lange Aufnahme spielt.
        let mut plan = live_deck(json!([[true], [], [], []]));
        let mut planner = BlockPlanner::new(plan.decks.remove(0)).unwrap();
        planner.seek(MusicalTime::ticks(60)).unwrap();
        planner.plan_block(0, 64, &mut payload).unwrap();
        let schlaege = kinds(&payload, CallbackEventKind::TriggerOn);
        assert_eq!(schlaege.len(), 1);
        assert!(matches!(
            schlaege[0].data,
            CallbackData::Note {
                mode: CallbackNoteMode::Liegend,
                vor: 1_500,
                ..
            }
        ));
        assert!(kinds(&payload, CallbackEventKind::NoteOn).is_empty());
    }

    /// Die Schleife eines Live-Musters ist seine eigene Laenge.
    #[test]
    fn loop_beendet_altinstanz_und_startet_neuen_durchlauf_am_selben_sample() {
        const TAKT_FRAMES: u32 = 96_000;
        let mut planner = BlockPlanner::new(gate_plan()).unwrap();
        let mut payload = CallbackPayload::with_capacity(64);
        planner
            .plan_block(5_000, TAKT_FRAMES + 1, &mut payload)
            .unwrap();
        let offs = kinds(&payload, CallbackEventKind::NoteOff);
        assert!(
            offs.iter().any(|event| event.sample_offset == TAKT_FRAMES),
            "die alte Instanz endet am Schleifenpunkt"
        );
        let ons = kinds(&payload, CallbackEventKind::NoteOn);
        assert!(
            ons.iter().any(|event| {
                event.sample_offset == TAKT_FRAMES && event.identity.loop_iteration == 1
            }),
            "und der neue Durchlauf beginnt im selben Sample"
        );
        assert!(payload.events().iter().any(|event| {
            event.sample_offset == TAKT_FRAMES
                && event.data
                    == CallbackData::Reset {
                        reason: ResetReason::Loop,
                    }
        }));
    }

    /// Die Lage ist der Schlag im Lauf: Sie beginnt dort, wo der Lauf beginnt, und zaehlt ueber die Schleife
    /// weiter - wie der Render, der die Umlaeufe hintereinanderlegt. Das Schleifenende trifft einmal genau das
    /// Paketende und liegt einmal mitten im Paket; der Planer behandelt beides verschieden.
    #[test]
    fn die_lage_zaehlt_ueber_die_schleife_weiter() {
        let mut planner = BlockPlanner::new(gate_plan()).unwrap();
        let mut payload = CallbackPayload::with_capacity(64);
        let mut ab = 0u64;
        for (frames, soll) in [(48_000u32, 0.0), (48_000, 2.0), (120_000, 4.0), (1, 9.0)] {
            planner.plan_block(ab, frames, &mut payload).unwrap();
            let lage = payload.lage().expect("ein spielender Plan steht irgendwo");
            assert!(
                (lage - soll).abs() < 1e-9,
                "ab Frame {ab}: {lage} statt {soll}"
            );
            ab += u64::from(frames);
        }
        planner.plan_block(ab, 0, &mut payload).unwrap();
        assert_eq!(payload.lage(), None, "ohne Frames keine Lage");
        planner.seek(MusicalTime::ticks(1_920)).unwrap();
        planner.plan_block(ab, 1, &mut payload).unwrap();
        let lage = payload.lage().unwrap();
        assert!(
            (lage - 2.0).abs() < 1e-9,
            "ein Sprung beginnt den Lauf an seiner Stelle: {lage}"
        );
    }

    /// Ein nahtloser Tausch haelt die Lage, auch mit anderem Tempo: Takttor und Wobbel springen nicht, weil
    /// jemand im Lauf das Muster wechselt. Der Vorgaenger ist einen ganzen Umlauf und anderthalb Schlaege weit.
    #[test]
    fn ein_nahtloser_tausch_haelt_die_lage() {
        for (bpm, gleiche_uhr) in [(120.0, true), (150.0, false)] {
            let mut alt = BlockPlanner::new(gate_plan()).unwrap();
            let mut payload = CallbackPayload::with_capacity(64);
            alt.plan_block(0, 132_000, &mut payload).unwrap();
            let mut neu = BlockPlanner::new(gate_plan_bei(bpm)).unwrap();
            assert_eq!(neu.uebernimm_lauf(&mut alt).unwrap(), gleiche_uhr);
            neu.plan_block(132_000, 480, &mut payload).unwrap();
            let lage = payload.lage().unwrap();
            assert!((lage - 5.5).abs() < 1e-4, "bei {bpm} BPM: {lage}");
        }
    }

    /// Ein Deck mit einem Muster aus sechs Takten und einem langen Ton auf der Eins.
    fn sechs_takte() -> BlockPlanner {
        let raw = json!({
            "decks": [{
                "deck": "a",
                "inhalt": "sequenzer",
                "sequenzer": {
                    "bpm": 120.0,
                    "laeuft": true,
                    "stimmen": 4,
                    "muster": [[], [], [], [true]],
                    "gates": [16]
                }
            }]
        });
        let mut project = migration::migrate(&raw, "musterwechsel-grenze").unwrap();
        for muster in &mut project.patterns {
            muster.length = MusicalTime::from_quarters(24.0).unwrap();
        }
        let mut plan = compile_project(&project, RATE).unwrap();
        BlockPlanner::new(plan.decks.remove(0)).unwrap()
    }

    /// Wo ein wartendes Muster einsetzt: am naechsten Vielfachen ab dem Beginn des Durchgangs, spaetestens an dessen
    /// Ende. Sechs Takte bei 4 heisst Takt 5, das Ende, und im naechsten Durchgang wieder Takt 5. Steht der Lauf genau auf
    /// der Grenze, sind es 0 Frames; ein Frame spaeter gilt die naechste.
    #[test]
    fn die_grenze_ist_das_naechste_vielfache_spaetestens_das_ende() {
        const TAKT: u32 = 96_000;
        let mut payload = CallbackPayload::with_capacity(64);
        for (takte, gespielt, rest) in [
            (4, 1, 4 * TAKT - 1),
            (4, 4 * TAKT - 1, 1),
            (4, 4 * TAKT, 0),
            (4, 4 * TAKT + 1, 2 * TAKT - 1),
            (4, 6 * TAKT, 0),
            (4, 6 * TAKT + 1, 4 * TAKT - 1),
            (1, TAKT / 2, TAKT / 2),
            (16, 10, 6 * TAKT - 10),
        ] {
            let mut planner = sechs_takte();
            planner.plan_block(0, gespielt, &mut payload).unwrap();
            let grenze = planner.naechste_grenze(takte).unwrap();
            assert_eq!(
                grenze.frames,
                u64::from(rest),
                "alle {takte} Takte, nach {gespielt} Frames"
            );
        }
    }

    /// An der Grenze endet, was klingt, das neue Muster beginnt bei seinem Takt 1, und die Lage im Takt laeuft durch -
    /// mitten im alten Durchgang wie an seinem Ende.
    #[test]
    fn an_der_grenze_beginnt_takt_1_und_die_lage_laeuft_durch() {
        const TAKT: u32 = 96_000;
        for (takte, gespielt) in [(4, 4), (4, 6), (1, 1)] {
            let mut payload = CallbackPayload::with_capacity(64);
            let mut alt = sechs_takte();
            alt.plan_block(0, gespielt * TAKT, &mut payload).unwrap();
            let grenze = alt.naechste_grenze(takte).unwrap();
            assert_eq!(grenze.frames, 0);
            let mut neu = BlockPlanner::new(gate_plan()).unwrap();
            neu.uebernimm_an_grenze(&mut alt, grenze).unwrap();
            assert_eq!(alt.active_instances(), 0, "nichts bleibt beim alten");
            for durchgang in 0..2 {
                let ab = u64::from(gespielt + durchgang) * u64::from(TAKT);
                neu.plan_block(ab, TAKT, &mut payload).unwrap();
                let lage = payload.lage().unwrap();
                let soll = f64::from(gespielt + durchgang) * 4.0;
                assert!((lage - soll).abs() < 1e-9, "Lage {lage} statt {soll}");
                let anschlag = kinds(&payload, CallbackEventKind::NoteOn);
                assert_eq!(anschlag.len(), 1);
                assert_eq!(anschlag[0].sample_offset, 0, "der Ton der Eins");
            }
        }
    }

    #[test]
    fn ohne_kreis_ist_jedes_paket_dasselbe() {
        const PAKET: u32 = 4_800;
        let lauf = |bereich: Option<(i64, i64)>, loesen: bool| {
            let mut planner = sechs_takte();
            if bereich.is_some() {
                assert!(planner.setze_kreis(bereich).unwrap());
            }
            if loesen {
                assert!(planner.setze_kreis(None).unwrap());
            }
            let mut payload = CallbackPayload::with_capacity(64);
            // Sieben Takte zu je zwanzig Paketen: einmal über das Ende der Folge.
            (0..7 * 20u64)
                .map(|paket| {
                    let ab = paket * u64::from(PAKET);
                    let bericht = planner.plan_block(ab, PAKET, &mut payload).unwrap();
                    (
                        payload.events().to_vec(),
                        payload.lage(),
                        bericht.project_frame_after,
                        planner.durchlauf(),
                    )
                })
                .collect::<Vec<_>>()
        };
        let nie = lauf(None, false);
        assert_eq!(lauf(Some((3_840, 7_680)), true), nie, "gesetzt und gelöst");
        assert_eq!(lauf(Some((0, 6 * 3_840)), false), nie, "die ganze Folge");
        let kurz = lauf(Some((0, 7_680)), false);
        let ab = kurz.iter().zip(&nie).position(|(a, b)| a != b);
        assert_eq!(ab, Some(39), "Kontrolle: am Ende des zweiten Takts");
    }

    /// Was nicht kreisen kann, wird mit einem Satz abgesagt, und was schon kreist, kreist weiter.
    #[test]
    fn ein_unmoeglicher_kreis_laesst_den_alten_stehen() {
        let mut planner = sechs_takte();
        assert!(planner.setze_kreis(Some((3_840, 7_680))).unwrap());
        let steht = planner.kreisstand();
        assert!(steht.is_some());
        assert!(
            !planner.setze_kreis(Some((3_840, 7_680))).unwrap(),
            "derselbe noch einmal ist keine Änderung"
        );
        for (von, bis, satz) in [
            (3_840, 4_799, "Ein Kreis ist mindestens einen Schlag lang"),
            (7_680, 3_840, "Ein Kreis ist mindestens einen Schlag lang"),
            (-960, 3_840, "Diese Takte laufen gerade nicht"),
            (19_200, 23_041, "Diese Takte laufen gerade nicht"),
            (i64::MIN, i64::MAX, "Diese Takte laufen gerade nicht"),
        ] {
            let grund = planner.setze_kreis(Some((von, bis))).unwrap_err();
            assert_eq!(grund.to_string(), satz, "{von} bis {bis}");
            assert_eq!(planner.kreisstand(), steht);
        }
        assert!(planner.setze_kreis(None).unwrap());
        assert!(
            !planner.setze_kreis(None).unwrap(),
            "gelöst ist nichts mehr"
        );
    }

    /// Derselbe Plan ueber `takte` Takte.
    fn gate_plan_ueber(bpm: f64, takte: f64) -> TimelinePlan {
        let mut plan = gate_plan_bei(bpm);
        let ende = MusicalTime::from_quarters(takte * 4.0).unwrap();
        plan.default_loop = Some(MusicalRange::new(MusicalTime::ZERO, ende).unwrap());
        plan
    }

    /// Ein Muster anderer Laenge beginnt seine Bewegungen an seinem Anfang. Zurueck geht es dabei hoechstens um
    /// ein neues Muster.
    #[test]
    fn ein_muster_anderer_laenge_beginnt_an_seinem_anfang() {
        for (alt_takte, neu_takte, alt_bpm, neu_bpm, bis) in [
            (2.0, 4.0, 120.0, 120.0, 25.0),
            (2.0, 4.0, 138.0, 140.0, 25.0),
            (1.0, 4.0, 120.0, 120.0, 22.0),
            (1.0, 4.0, 137.0, 138.0, 29.0),
            (3.0, 4.0, 120.0, 120.0, 40.0),
            (4.0, 2.0, 120.0, 120.0, 21.0),
        ] {
            let fall = format!("{alt_takte} auf {neu_takte} Takte, {alt_bpm} auf {neu_bpm} BPM");
            let mut payload = CallbackPayload::with_capacity(256);
            let mut alt = BlockPlanner::new(gate_plan_ueber(alt_bpm, alt_takte)).unwrap();
            let frames = (bis * 60.0 / alt_bpm * f64::from(RATE)).round() as u32;
            alt.plan_block(0, frames, &mut payload).unwrap();
            let mut neu = BlockPlanner::new(gate_plan_ueber(neu_bpm, neu_takte)).unwrap();
            assert!(!neu.uebernimm_lauf(&mut alt).unwrap(), "{fall}: andere Uhr");
            neu.plan_block(u64::from(frames), 480, &mut payload)
                .unwrap();
            let lage = payload.lage().unwrap();
            let laenge = neu_takte * 4.0;
            let im_muster = (bis % (alt_takte * 4.0)) % laenge;
            let umlaeufe = (lage - im_muster) / laenge;
            assert!(
                (umlaeufe - umlaeufe.round()).abs() < 1e-3,
                "{fall}: am Musteranfang steht {} statt eines Vielfachen von {laenge}",
                lage - im_muster
            );
            assert!(
                lage < bis + 1e-3 && lage > bis - laenge - 1e-3,
                "{fall}: von Schlag {bis} auf {lage}"
            );
        }
    }

    /// Bei gleicher Laenge haelt die Lage auch mit krummem Tempo: Die Uebergabestelle ist auf ganze Frames
    /// gerundet; ein Abrunden auf die Musterlaenge wuerfe die Lage dort an jeder zweiten Stelle um ein ganzes Muster
    /// zurueck.
    #[test]
    fn ein_tempowechsel_wirft_die_lage_nirgends_zurueck() {
        let (alt_bpm, neu_bpm) = (137.0, 138.0);
        let (vorher, nachher) = (gate_plan_bei(alt_bpm), gate_plan_bei(neu_bpm));
        for stelle in 1..=52u32 {
            let mut payload = CallbackPayload::with_capacity(256);
            let mut alt = BlockPlanner::new(vorher.clone()).unwrap();
            let schlag = f64::from(stelle) * 0.5;
            let frames = (schlag * 60.0 / alt_bpm * f64::from(RATE)).round() as u32;
            alt.plan_block(0, frames, &mut payload).unwrap();
            let mut neu = BlockPlanner::new(nachher.clone()).unwrap();
            neu.uebernimm_lauf(&mut alt).unwrap();
            neu.plan_block(u64::from(frames), 480, &mut payload)
                .unwrap();
            let lage = payload.lage().unwrap();
            assert!((lage - schlag).abs() < 1e-3, "bei Schlag {schlag}: {lage}");
        }
    }

    #[test]
    fn ueberlappende_clips_behalten_getrennte_instanzkennungen() {
        let raw = json!({
            "v": 2,
            "tempo": 120.0,
            "spuren": 2,
            "clips": [
                { "id": "one", "pfad": "same.wav", "spur": 0, "startTakt": 0.0, "laengeTakte": 1.0, "quelleStartS": 0.0 },
                { "id": "two", "pfad": "same.wav", "spur": 1, "startTakt": 0.0, "laengeTakte": 1.0, "quelleStartS": 0.0 }
            ]
        });
        let project = migration::migrate(&raw, "overlap").unwrap();
        let plan = compile_project(&project, RATE).unwrap();
        assert_eq!(plan.resource_windows.len(), 2);
        let mut planner = BlockPlanner::new(plan.global_arrangement).unwrap();
        let mut payload = CallbackPayload::with_capacity(16);
        planner.plan_block(0, 1, &mut payload).unwrap();
        let starts = kinds(&payload, CallbackEventKind::ClipStart);
        assert_eq!(starts.len(), 2);
        assert_ne!(starts[0].identity.container, starts[1].identity.container);
        assert_eq!(planner.active_instances(), 2);
    }

    #[test]
    fn lange_duenne_zeitachse_kostet_pro_block_nicht_songlaenge() {
        fn plan_at(start_bar: f64, identity: &str) -> (BlockPlanner, MusicalTime) {
            let raw = json!({
                "v": 2,
                "tempo": 120.0,
                "spuren": 1,
                "clips": [{
                    "id": "only",
                    "pfad": "sparse.wav",
                    "spur": 0,
                    "startTakt": start_bar,
                    "laengeTakte": 1.0,
                    "quelleStartS": 0.0
                }]
            });
            let project = migration::migrate(&raw, identity).unwrap();
            let at = MusicalTime::from_quarters(start_bar * 4.0).unwrap();
            let plan = compile_project(&project, RATE).unwrap();
            (BlockPlanner::new(plan.global_arrangement).unwrap(), at)
        }

        let (mut short, short_at) = plan_at(1.0, "short");
        let (mut long, long_at) = plan_at(100_000.0, "long");
        short.seek(short_at).unwrap();
        long.seek(long_at).unwrap();
        let mut a = CallbackPayload::with_capacity(8);
        let mut b = CallbackPayload::with_capacity(8);
        let short_report = short.plan_block(0, 1, &mut a).unwrap();
        let long_report = long.plan_block(0, 1, &mut b).unwrap();
        assert_eq!(short_report.stats.indexed_events_examined, 1);
        assert_eq!(long_report.stats.indexed_events_examined, 1);
        assert_eq!(
            short_report.stats.index_comparisons,
            long_report.stats.index_comparisons
        );
    }

    #[test]
    fn migrierte_schritte_behalten_einsatz_ratcheting_und_notenart() {
        let raw = json!({
            "bpm": 120.0,
            "laeuft": true,
            "stimmen": 4,
            "muster": [[true, false, false, false, true], [], [], [false, true]],
            "ratchet": [[2], [], [], []],
            "gates": [1, 3]
        });
        let project = migration::migrate(&raw, "migration").unwrap();
        let plan = compile_project(&project, RATE).unwrap();
        let timeline = plan.global_sequencer.unwrap();
        let mut planner = BlockPlanner::new(timeline).unwrap();
        let mut payload = CallbackPayload::with_capacity(32);
        planner.plan_block(0, 24_001, &mut payload).unwrap();
        let triggers = kinds(&payload, CallbackEventKind::TriggerOn);
        assert!(triggers.iter().any(|event| event.sample_offset == 0));
        assert!(triggers.iter().any(|event| event.sample_offset == 3_000));
        assert!(triggers.iter().any(|event| event.sample_offset == 24_000));
        let notes = kinds(&payload, CallbackEventKind::NoteOn);
        assert!(notes.iter().any(|event| event.sample_offset == 6_000));
    }

    #[test]
    fn callbacknutzlast_bleibt_fest_und_fehler_aendert_cursor_nicht() {
        let mut planner = BlockPlanner::new(gate_plan()).unwrap();
        let mut payload = CallbackPayload::with_capacity(0);
        let before = planner.project_frame();
        let error = planner.plan_block(0, 1, &mut payload).unwrap_err();
        assert!(matches!(
            error,
            PlanningError::CapacityExceeded {
                required: 2,
                capacity: 0
            }
        ));
        assert_eq!(planner.project_frame(), before);
        assert_eq!(payload.capacity(), 0);
        assert!(payload.events().is_empty());
        assert!(std::mem::size_of::<CallbackEvent>() <= 64);
    }

    #[test]
    fn live_arrangement_zustaendigkeit_ist_im_deck_gespeichert() {
        let raw = json!({
            "decks": [{
                "deck": "a",
                "inhalt": "sequenzer",
                "sequenzer": { "bpm": 120.0, "laeuft": true, "stimmen": 4, "muster": [[true], [], [], []] }
            }]
        });
        let mut project = migration::migrate(&raw, "owner").unwrap();
        let live = compile_project(&project, RATE).unwrap();
        assert_eq!(deck_plan(&live, 0).owner, TransportOwner::Live);
        assert!(deck_plan(&live, 0).event_count() > 0);

        project.decks[0].transport.owner = TransportOwner::Arrangement;
        let arrangement = compile_project(&project, RATE).unwrap();
        assert_eq!(
            deck_plan(&arrangement, 0).owner,
            TransportOwner::Arrangement
        );
        assert_eq!(deck_plan(&arrangement, 0).event_count(), 0);
        assert_eq!(
            project.decks[0]
                .sequencer
                .as_ref()
                .unwrap()
                .pattern_ids
                .len(),
            1
        );
    }

    #[test]
    fn tempoindex_rundet_erst_am_ziel_auch_ueber_tempowechsel() {
        use crate::projekt::zeit::TempoPoint;
        let map = TempoMap(vec![
            TempoPoint {
                at: MusicalTime::ZERO,
                bpm: 137.0,
            },
            TempoPoint {
                at: MusicalTime::ticks(960 * 137),
                bpm: 174.0,
            },
        ]);
        let time = MusicalTime::from_quarters(137.0 + 174.0 * 179.0).unwrap();
        assert_eq!(
            TempoIndex::new(&map, RATE).unwrap().frame_at(time).unwrap(),
            10_800 * u64::from(RATE)
        );
    }
}
