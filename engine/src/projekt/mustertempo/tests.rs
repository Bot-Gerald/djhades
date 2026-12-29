//! Das Tempo eines Musters im Dokument: welches gilt, was eine Kette darf, was in der Datei steht und was der Verlauf
//! trägt.

use super::*;
use crate::projekt::bearbeitung::{self, EditOperation};
use crate::projekt::projekttext::Projekttext;
use crate::projekt::{PatternRepeat, SCHEMA_VERSION, SCHEMA_VERSION_MAX, aenderung, migration};
use serde_json::{Value, json};

/// Acht Muster, vier Stimmen, in den ersten zwei je ein Anschlag; das erste spielt.
pub(crate) fn sequenzerprojekt(bpm: f64) -> Project {
    let mut alle = vec![vec![vec![false; 16]; 4]; 8];
    for (platz, muster) in alle.iter_mut().take(2).enumerate() {
        for (stimme, spur) in muster.iter_mut().enumerate() {
            spur[(stimme * 4 + platz) % 16] = true;
        }
    }
    migration::migrate(
        &json!({"sequenzer":{"stimmen":4,"bpm":bpm,"platz":0,"klingt":0,"musterAlle":alle}}),
        "mustertempo",
    )
    .expect("Sequenzerprojekt")
}

/// Gibt dem Muster auf `platz` (ab 0) des globalen Sequenzers sein eigenes Tempo.
pub(crate) fn muster_mit(p: &mut Project, platz: usize, bpm: f64) {
    let id = stand(p).pattern_ids[platz].clone();
    let muster = p.patterns.iter_mut().find(|m| m.id == id).unwrap();
    muster.tempo_bpm = Some(bpm);
}

fn stand(p: &Project) -> &SequencerState {
    &p.global_sequencer.as_ref().unwrap().state
}

fn stand_mut(p: &mut Project) -> &mut SequencerState {
    &mut p.global_sequencer.as_mut().unwrap().state
}

fn spiele(p: &mut Project, platz: usize) {
    let stand = stand_mut(p);
    stand.playing_pattern_id = stand.pattern_ids[platz].clone();
}

fn kette(p: &mut Project, plaetze: &[usize], an: bool) {
    let stand = stand_mut(p);
    stand.chain = plaetze
        .iter()
        .map(|i| PatternRepeat::new(stand.pattern_ids[*i].clone(), 1))
        .collect();
    stand.chain_enabled = an;
}

#[test]
fn es_gilt_das_eigene_tempo_sonst_das_grundtempo() {
    let mut p = sequenzerprojekt(134.0);
    assert!(!traegt_eigenes(&p, stand(&p)));
    assert_eq!(folge(&p, stand(&p)), Ok(134.0));
    muster_mit(&mut p, 1, 159.4);
    assert!(traegt_eigenes(&p, stand(&p)));
    assert_eq!(folge(&p, stand(&p)), Ok(134.0), "Muster 1 spielt");
    spiele(&mut p, 1);
    assert_eq!(folge(&p, stand(&p)), Ok(159.4), "Muster 2 spielt");
    p.validate().unwrap();
}

/// Eine Kette mit einem Tempo spielt, gleich woher es kommt; eine mit zweien ist eine Absage, die beide nennt. Aus darf sie
/// stehen bleiben, wie sie ist.
#[test]
fn eine_kette_spielt_in_einem_tempo() {
    let mut p = sequenzerprojekt(134.0);
    muster_mit(&mut p, 1, 159.4);
    kette(&mut p, &[0, 1], false);
    p.validate().expect("ausgeschaltet darf sie so stehen");
    kette(&mut p, &[0, 1], true);
    let satz = p.validate().unwrap_err();
    assert!(satz.contains("134 und 159,4 BPM"), "{satz}");
    assert!(satz.contains("Kette ausschalten"), "{satz}");

    // Ein Glied, das nicht klingt, zählt nicht.
    stand_mut(&mut p).chain[1].repeats = 0;
    assert_eq!(folge(&p, stand(&p)), Ok(134.0));

    muster_mit(&mut p, 0, 159.4);
    kette(&mut p, &[0, 1, 0], true);
    assert_eq!(folge(&p, stand(&p)), Ok(159.4), "zweimal dasselbe eigene");
    muster_mit(&mut p, 1, 134.0);
    kette(&mut p, &[2, 1], true);
    assert_eq!(folge(&p, stand(&p)), Ok(134.0), "eigenes gleich Grundtempo");
    p.validate().unwrap();
}

#[test]
fn das_tempo_eines_musters_liegt_im_bereich_des_sequenzers() {
    for bpm in [40.0, 156.97534, 220.0] {
        let mut p = sequenzerprojekt(134.0);
        muster_mit(&mut p, 3, bpm);
        p.validate().unwrap_or_else(|e| panic!("{bpm}: {e}"));
    }
    for bpm in [39.9, 220.1, 0.0, -134.0, f64::NAN, f64::INFINITY] {
        let mut p = sequenzerprojekt(134.0);
        muster_mit(&mut p, 3, bpm);
        assert!(p.validate().unwrap_err().contains("40 und 220"), "{bpm}");
    }
}

/// Mit ihm trägt sie Version 9.
#[test]
fn nur_ein_projekt_mit_dem_feld_wird_version_9() {
    let ohne = sequenzerprojekt(134.0);
    let bytes = serde_json::to_string(&ohne).unwrap();
    let muster = |p: &Project| serde_json::to_value(&p.patterns).unwrap();
    assert!(!muster(&ohne).to_string().contains("tempoBpm"));
    assert_eq!(ohne.noetige_schema_version(), SCHEMA_VERSION);

    let mut mit = ohne.clone();
    muster_mit(&mut mit, 1, 159.4);
    assert_eq!(mit.noetige_schema_version(), SCHEMA_VERSION_MAX);
    assert_eq!(SCHEMA_VERSION_MAX, 9);
    assert_eq!(muster(&mit)[1]["tempoBpm"], json!(159.4));
    let text = Projekttext::neu(&mit).unwrap();
    assert_eq!(text.text, serde_json::to_string(&mit).unwrap());
    assert_eq!(text.gegenlesen(&mit), Ok(true), "gelesen wie geschrieben");

    mit.patterns[1].tempo_bpm = None;
    assert_eq!(serde_json::to_string(&mit).unwrap(), bytes, "der Rückweg");
    assert_eq!(Projekttext::neu(&mit).unwrap().text, bytes);
}

/// Die Quittung von Zurück und Vor nennt das neue Tempo oder dass der Schlüssel fort ist, nie `null`.
#[test]
fn die_quittung_nennt_ein_weggefallenes_tempo_als_fehlend() {
    let ohne = sequenzerprojekt(134.0);
    let mut mit = ohne.clone();
    muster_mit(&mut mit, 1, 159.4);
    let id = mit.patterns[1].id.0.clone();
    let knoten = |alt: &Project, neu: &Project| -> Value {
        let v: Value =
            serde_json::from_str(&aenderung::als_json(alt, neu, "a", "b").unwrap()).unwrap();
        v["felder"]["patterns"]["liste"]["aendern"][&id]["felder"].clone()
    };
    assert_eq!(knoten(&ohne, &mit), json!({"tempoBpm":{"wert":159.4}}));
    assert_eq!(knoten(&mit, &ohne), json!({"tempoBpm":{"fehlt":true}}));
    let mut anders = mit.clone();
    anders.patterns[1].name = "Turbo".into();
    assert_eq!(
        knoten(&mit, &anders),
        json!({"name":{"wert":"Turbo"}}),
        "Kontrolle: unverändert steht es nicht darin"
    );
}

#[test]
fn der_verlauf_traegt_nur_die_zahl() {
    let ohne = sequenzerprojekt(134.0);
    let mut mit = ohne.clone();
    muster_mit(&mut mit, 1, 159.4);
    let id = mit.patterns[1].id.clone();
    let schritt = bearbeitung::difference(&ohne, &mit).unwrap();
    let tempo = |bpm| {
        vec![EditOperation::MusterTempo {
            pattern: id.clone(),
            bpm,
        }]
    };
    assert_eq!(schritt.forward, tempo(Some(159.4)));
    assert_eq!(schritt.backward, tempo(None));

    let mut spaeter = mit.clone();
    spaeter.patterns[1].notes[0].velocity = 17;
    bearbeitung::apply(&mut spaeter, &schritt.backward).unwrap();
    assert_eq!(spaeter.patterns[1].tempo_bpm, None);
    assert_eq!(spaeter.patterns[1].notes[0].velocity, 17, "die Note bleibt");

    // Länge und Tempo zusammen sind ein ganzes Objekt, wie jede andere Änderung am Muster.
    let mut beides = mit.clone();
    beides.patterns[1].length = crate::projekt::MusicalTime::ticks(7680);
    beides.patterns[1].tempo_bpm = Some(150.0);
    let schritt = bearbeitung::difference(&mit, &beides).unwrap();
    assert!(matches!(schritt.forward[..], [EditOperation::Struktur(_)]));
}

/// Ein gehörtes Tempo kommt dorthin, wo das Tempo der Folge steht. Das andere Muster behält seins.
#[test]
fn ein_gehoertes_tempo_verstellt_kein_anderes_muster() {
    let mut p = sequenzerprojekt(134.0);
    muster_mit(&mut p, 1, 159.4);
    let stelle = |p: &mut Project, bpm| {
        let Project {
            patterns,
            global_sequencer,
            ..
        } = p;
        stelle_folge(patterns, &mut global_sequencer.as_mut().unwrap().state, bpm);
    };
    stelle(&mut p, 135.0);
    assert_eq!(stand(&p).tempo_bpm, 135.0, "Muster 1 hat kein eigenes");
    assert_eq!(p.patterns[1].tempo_bpm, Some(159.4));
    spiele(&mut p, 1);
    stelle(&mut p, 160.0);
    assert_eq!(stand(&p).tempo_bpm, 135.0, "das Grundtempo bleibt");
    assert_eq!(p.patterns[1].tempo_bpm, Some(160.0));
    muster_mit(&mut p, 1, 135.0);
    kette(&mut p, &[0, 1], true);
    stelle(&mut p, 140.0);
    assert_eq!(folge(&p, stand(&p)), Ok(140.0), "die Kette bleibt in einem");
}
