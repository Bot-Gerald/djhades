//! Gesungenes im Muster, vom Projekt bis in die Datei: Jede Note singt ihre Silbe auf ihrer Tonhöhe.

use super::*;
use crate::analyze::stimme::tests::{kunststimme, untersuche};
use crate::projekt::{MusicalTime, Note, Project};
use serde_json::json;

const RATE: u32 = 48_000;
/// Die Töne der Aufnahme, je eine halbe Sekunde.
const GESUNGEN: [f32; 5] = [57.0, 60.0, 62.0, 64.0, 57.0];
const SILBE: usize = RATE as usize / 2;

/// Ein Stück mit einem Kokytos, der die Kunststimme in ihren fünf Silben trägt. `noten`: Schlag, Ton und eigene Silbe.
fn stueck(noten: &[(i64, u8, Option<u8>)]) -> (Project, Vec<(ObjectId, GeteilterTrack)>) {
    let mut p = crate::projekt::migration::migrate(
        &json!({"sequenzer":{"stimmen":4,"bpm":120,"muster":[[true],[true],[],[]]}}),
        "silben",
    )
    .unwrap();
    let mut tat = |wunsch: serde_json::Value| {
        crate::projekt::geraete::tat(&mut p, &wunsch, 0x2503)
            .unwrap_or_else(|a| panic!("Tat {wunsch} abgesagt: {a:?}"))
            .felder
    };
    let angelegt = tat(json!({"tat":"geraetAnlegen","art":"slicer","besitzer":"global"}));
    let geraet = angelegt["geraet"]["id"].as_str().unwrap().to_string();
    let grenzen: Vec<usize> = (0..5).map(|i| i * SILBE).collect();
    tat(
        json!({"tat":"geraetMaterial","geraet":geraet,"schnipsel":grenzen,
        "quelle":{"pfad":"C:/probe/zeile.wav","rate":RATE,"kanaele":2,"frames":5 * SILBE}}),
    );
    // Die Tasten spielen Schnipsel, die Stimme singt, solange die Note liegt.
    tat(
        json!({"tat":"geraetWerte","geraet":geraet,"werte":{"schnipsel":{"slice.mode":0,"slice.stretch":2,"slice.hold":0}}}),
    );
    let spur = ObjectId(format!("{geraet}:schnipsel"));

    let state = &mut p.global_sequencer.as_mut().unwrap().state;
    state.chain_enabled = false;
    let spielt = state.playing_pattern_id.clone();
    let muster = p.patterns.iter_mut().find(|m| m.id == spielt).unwrap();
    muster.length = MusicalTime::ticks(5 * 960);
    let vorlage = muster.notes[0].clone();
    *muster.notes = noten
        .iter()
        .enumerate()
        .map(|(i, &(schlag, pitch, silbe))| Note {
            id: ObjectId(format!("silben:{i}")),
            track_id: spur.clone(),
            start: MusicalTime::ticks(schlag * 960),
            duration: MusicalTime::ticks(900),
            pitch,
            velocity: 100,
            mode: crate::projekt::NoteMode::Gate,
            silbe,
            ..vorlage.clone()
        })
        .collect();
    p.validate().unwrap();

    let pcm = kunststimme(&GESUNGEN.map(|ton| (ton, 0.5)), 0.0);
    let frames = pcm.len() / 2;
    let clip = TrackPuffer::fuer_test(pcm.into_boxed_slice(), 2, RATE, frames);
    (p, vec![(spur, std::sync::Arc::new(clip))])
}

fn datei(p: &Project, samples: &[(ObjectId, GeteilterTrack)]) -> Vec<f32> {
    let plan = crate::projekt::planung::compile_sequencer_render_laenge(
        p,
        None,
        crate::projekt::planung::Renderlaenge::Durchlaeufe(1),
        RATE,
    )
    .unwrap();
    rendere_roh(plan, samples, &mut || false).unwrap()
}

/// Der gesungene Ton je Schlag: der Median der Melodielinie in der Mitte der Silbe.
fn toene(pcm: &[f32]) -> Vec<f32> {
    let linie = untersuche(pcm).linie;
    (0..5)
        .map(|schlag| {
            let platz = |s: f32| ((schlag as f32 * 0.5 + s) / linie.schritt_s) as usize;
            let mut t: Vec<f32> = linie.vorher[platz(0.18)..platz(0.42)]
                .iter()
                .copied()
                .filter(|t| *t > 0.0)
                .collect();
            t.sort_by(f32::total_cmp);
            t.get(t.len() / 2).copied().unwrap_or(0.0)
        })
        .collect()
}

/// Fünf Silben auf fünf neuen Tönen: Jeder liegt höchstens zehn Cent neben seiner Note. Kontrolle: Ohne Silben spielen
/// dieselben Tasten Schnipsel, und die Töne sind die der Aufnahme.
#[test]
fn jede_note_singt_ihre_silbe_auf_ihrem_ton() {
    let noten = [60u8, 62, 59, 65, 55];
    let mit: Vec<_> = (0i64..)
        .zip(noten)
        .map(|(i, ton)| (i, ton, Some(i as u8 + 1)))
        .collect();
    let (p, samples) = stueck(&mit);
    let gesungen = toene(&datei(&p, &samples));
    for (ist, soll) in gesungen.iter().zip(noten) {
        assert!(
            (ist - f32::from(soll)).abs() <= 0.10,
            "gesungen {gesungen:?}, gesetzt {noten:?}"
        );
    }

    let ohne: Vec<_> = mit.iter().map(|&(i, ton, _)| (i, ton, None)).collect();
    let (p, samples) = stueck(&ohne);
    let wie_aufgenommen = toene(&datei(&p, &samples));
    for (ist, taste) in wie_aufgenommen.iter().zip(noten) {
        let soll = GESUNGEN[usize::from(taste - 36) % 5];
        assert!(
            (ist - soll).abs() <= 0.35,
            "Taste {taste}: {ist} statt {soll}"
        );
    }
}

#[test]
fn eine_gezogene_silbe_laesst_die_nachbarn_in_ruhe() {
    let zeile = |dritte: u8| -> Vec<f32> {
        let noten: Vec<_> = (0i64..)
            .zip([57u8, 60, dritte, 64, 57])
            .map(|(i, ton)| (i, ton, Some(i as u8 + 1)))
            .collect();
        let (p, samples) = stueck(&noten);
        toene(&datei(&p, &samples))
    };
    let (vorher, nachher) = (zeile(62), zeile(66));
    for (i, (a, b)) in vorher.iter().zip(&nachher).enumerate() {
        let soll = if i == 2 { 4.0 } else { 0.0 };
        assert!(
            (b - a - soll).abs() <= if i == 2 { 0.10 } else { 0.05 },
            "Silbe {}: {a} und {b}",
            i + 1
        );
    }
}

/// Trägt nur die Melodie ihre Silben, singt ein Ton darunter dasselbe Wort mit: Die Datei ist Bit für Bit die, in der er es
/// selbst nennt.
#[test]
fn ein_ton_darunter_singt_dasselbe_wort() {
    let mit = |darunter: Option<u8>| {
        let (p, samples) = stueck(&[(0, 64, Some(2)), (0, 57, darunter), (2, 65, Some(4))]);
        datei(&p, &samples)
    };
    let (geerbt, genannt, anders) = (mit(None), mit(Some(2)), mit(Some(3)));
    assert!(geerbt == genannt, "geerbt ist wie genannt");
    assert!(
        geerbt != anders,
        "Kontrolle: ein anderes Wort klingt anders"
    );
}
