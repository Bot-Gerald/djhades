//! Die Startprojekte liegen dem Programm bei. Jedes geht ohne Hinweis und ohne Verlust auf, und seine Muster sind so lang und so
//! schnell, wie das Verzeichnis sagt.
use super::*;
use serde_json::Value;

fn lies(datei: &str) -> String {
    let pfad = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../ui/startprojekte")
        .join(datei);
    std::fs::read_to_string(&pfad).unwrap_or_else(|e| panic!("{}: {e}", pfad.display()))
}

#[test]
fn jedes_startprojekt_geht_auf_und_spielt_wie_im_verzeichnis() {
    let verzeichnis: Value = serde_json::from_str(&lies("verzeichnis.json")).unwrap();
    let eintraege = verzeichnis["projekte"].as_array().unwrap();
    assert_eq!(eintraege.len(), 6);
    for eintrag in eintraege {
        let titel = eintrag["titel"].as_str().unwrap();
        let gelesen =
            migration::decode_with_notices(&lies(eintrag["datei"].as_str().unwrap()), titel)
                .unwrap_or_else(|e| panic!("{titel}: {e}"));
        assert!(gelesen.notices.is_empty(), "{titel}: {:?}", gelesen.notices);
        let projekt = gelesen.project;
        projekt
            .validate()
            .unwrap_or_else(|e| panic!("{titel}: {e}"));
        let zurueck = serde_json::to_string(&projekt).unwrap();
        assert!(
            migration::decode(&zurueck, titel).unwrap() == projekt,
            "{titel}: Sichern und Lesen verliert etwas"
        );

        let state = &projekt.global_sequencer.as_ref().unwrap().state;
        let muster = eintrag["muster"].as_array().unwrap();
        for (soll, id) in muster.iter().zip(&state.pattern_ids) {
            let wo = format!("{titel}, {}", soll["name"]);
            let ist = projekt.patterns.iter().find(|m| m.id == *id).unwrap();
            assert!(!ist.notes.is_empty(), "{wo}: keine Noten");
            let takte = soll["takte"].as_i64().unwrap();
            assert_eq!(ist.length.tick, takte * 4 * i64::from(PPQ), "{wo}: Takte");
            // Ein Stück in Doppelzeit steht im halben Tempo und ist im ganzen angeschrieben.
            let teiler = if soll["doppelzeit"] == true { 2.0 } else { 1.0 };
            let bpm = soll["bpm"].as_f64().unwrap() / teiler;
            let da = mustertempo::von(state, ist);
            assert!((da - bpm).abs() < 1e-4, "{wo}: {da} statt {bpm} BPM");
        }
        assert!(
            muster.len() <= state.pattern_ids.len(),
            "{titel}: Muster fehlen"
        );
    }
}
