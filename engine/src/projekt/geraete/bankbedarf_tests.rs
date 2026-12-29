//! Was ein Stück an Klangbänken braucht, am Dokument geprüft.

use super::*;
use crate::audio::klangbank::BankKennung::{
    self, Blech, Chor, Gitarre, Orgel, Streicher, Trompete,
};
use crate::projekt::geraete::tat;
use crate::projekt::{Note, TrackContent};
use serde_json::{Value, json};

/// Ein Projekt mit acht Musterplätzen und diesen Geräten; die vier alten Spuren haben Noten im ersten Muster.
fn mit(arten: &[&str]) -> (Project, Vec<String>) {
    let mut alle = vec![vec![vec![false; 16]; 4]; 8];
    for stimme in &mut alle[0] {
        stimme[0] = true;
    }
    let mut p = crate::projekt::migration::migrate(
        &json!({"sequenzer":{"stimmen":4,"bpm":120,"musterAlle":alle}}),
        "bankbedarf",
    )
    .expect("Sequenzerprojekt");
    let mut ids = Vec::new();
    for (i, art) in arten.iter().enumerate() {
        let wunsch = json!({"tat":"geraetAnlegen","art":art,"besitzer":"global"});
        let e = tat(&mut p, &wunsch, 0x2451_0000 + i as u32).expect("Gerät angelegt");
        ids.push(e.felder["geraet"]["id"].as_str().expect("id").to_string());
    }
    (p, ids)
}

fn tu(p: &mut Project, wunsch: Value) {
    tat(p, &wunsch, 7).unwrap_or_else(|a| panic!("Tat {wunsch} abgesagt: {a:?}"));
}

fn muster(p: &Project, platz: usize) -> String {
    let global = p.global_sequencer.as_ref().expect("globaler Sequenzer");
    global.state.pattern_ids[platz].0.clone()
}

fn note(p: &mut Project, platz: usize, spur: &str) {
    let id = ObjectId(muster(p, platz));
    let m = p.patterns.iter_mut().find(|m| m.id == id).expect("Muster");
    let n: Note = serde_json::from_value(json!({
        "id": format!("note:{spur}:{platz}"), "trackId": spur, "start": {"tick": 0, "subTick": 0},
        "duration": {"tick": 960, "subTick": 0}, "pitch": 60, "velocity": 100, "releaseVelocity": 0,
        "mode": "gate", "ratchet": 1, "originalStart": null
    }))
    .expect("Note");
    m.notes.push(n);
}

/// Der Bedarf des globalen Sequenzers; die Stimme eines Geräts ist die Stelle seiner Spur.
fn bedarf(p: &Project) -> Bankbedarf {
    bankbedarf(p, &spuren(p), true)
}

fn spuren(p: &Project) -> Vec<&Track> {
    let global = p.global_sequencer.as_ref().expect("globaler Sequenzer");
    let spur = |id: &ObjectId| p.tracks.iter().find(|t| &t.id == id);
    global
        .track_ids
        .iter()
        .filter_map(spur)
        .filter(|t| matches!(t.content, TrackContent::Instrument { .. }))
        .collect()
}

fn menge(baenke: &[BankKennung]) -> Bankmenge {
    baenke.iter().copied().collect()
}

/// Die Gitarre ohne Note bleibt draußen; mit der ersten Note gehört sie zum Stück.
#[test]
fn eine_spur_ohne_note_braucht_keine_bank() {
    let (mut p, g) = mit(&["guitar", "acidbass"]);
    let spur = format!("{}:guitar", g[0]);
    let vorher = bedarf(&p);
    assert_eq!(vorher.stueck, menge(&[]));
    let stimme = spuren(&p)
        .iter()
        .position(|t| t.id.0 == spur)
        .expect("Spur");
    assert_eq!(vorher.je_stimme.len(), spuren(&p).len());
    for (i, b) in vorher.je_stimme.iter().enumerate() {
        assert_eq!(
            *b,
            if i == stimme {
                menge(&[Gitarre])
            } else {
                menge(&[])
            }
        );
    }

    note(&mut p, 5, &spur);
    assert_eq!(
        bedarf(&p).stueck,
        menge(&[Gitarre]),
        "auch im sechsten Muster"
    );
    // Stumm und aus heißt nicht unbenutzt: Beim Dazuschalten soll sie sofort klingen.
    let t = p.tracks.iter_mut().find(|t| t.id.0 == spur).expect("Spur");
    (t.enabled, t.channel.mute) = (false, true);
    assert_eq!(bedarf(&p).stueck, menge(&[Gitarre]));
}

#[test]
fn hekate_braucht_ihre_drei_choere() {
    let (mut p, g) = mit(&["tutti"]);
    assert_eq!(bedarf(&p).stueck, menge(&[]));
    note(&mut p, 0, &format!("{}:tutti", g[0]));
    assert_eq!(bedarf(&p).stueck, menge(&[Chor, Streicher, Blech]));
}

/// Klang je Muster: Gebraucht wird, was in den Mustern mit Noten klingt; ein Deck kennt nur den Grundklang.
#[test]
fn der_klang_des_musters_entscheidet() {
    let (mut p, g) = mit(&["brass"]);
    let spur = format!("{}:brass", g[0]);
    let (m1, m2) = (muster(&p, 0), muster(&p, 1));
    let bank = |b: BankKennung| json!({"brass":{"sample.bank": b as u8}});
    tu(
        &mut p,
        json!({"tat":"geraetWerte","geraet":g[0],"werte":bank(Trompete)}),
    );
    tu(&mut p, json!({"tat":"musterKlang","muster":m1,"an":true}));
    tu(
        &mut p,
        json!({"tat":"geraetWerte","geraet":g[0],"muster":m2,"werte":bank(Orgel)}),
    );

    note(&mut p, 1, &spur);
    let b = bedarf(&p);
    assert_eq!(b.stueck, menge(&[Orgel]), "nur das zweite Muster hat Noten");
    assert_eq!(b.je_stimme.last(), Some(&menge(&[Trompete, Orgel])));
    note(&mut p, 0, &spur);
    assert_eq!(bedarf(&p).stueck, menge(&[Trompete, Orgel]));
    assert_eq!(
        bankbedarf(&p, &spuren(&p), false).stueck,
        menge(&[Trompete])
    );
}

#[test]
fn ein_render_haelt_was_er_liest() {
    let (mut p, g) = mit(&["brass"]);
    note(&mut p, 0, &format!("{}:brass", g[0]));
    let bank = |b: BankKennung| json!({"brass":{"sample.bank": b as u8}});
    let m2 = muster(&p, 1);
    tu(
        &mut p,
        json!({"tat":"geraetWerte","geraet":g[0],"werte":bank(Trompete)}),
    );
    let plan = |p: &Project| {
        crate::projekt::planung::compile_sequencer_render(p, 1, 48_000).expect("Plan")
    };
    let gehalten = crate::audio::mustervorhoeren::gehaltene_baenke;
    assert_eq!(gehalten(plan(&p)), Ok(menge(&[Trompete])));
    tu(
        &mut p,
        json!({"tat":"geraetWerte","geraet":g[0],"muster":m2,"werte":bank(Orgel)}),
    );
    assert_eq!(gehalten(plan(&p)), Ok(menge(&[Trompete, Orgel])));
}

/// Eine Fahrt auf dem Regler, der die Bank wählt, kommt an jeder Stufe dazwischen vorbei.
#[test]
fn eine_fahrt_holt_ihre_baenke_dazu() {
    let (mut p, g) = mit(&["keys"]);
    let spur = format!("{}:keys", g[0]);
    tu(
        &mut p,
        json!({"tat":"geraetWerte","geraet":g[0],"werte":{"keys":{"sample.bank": Orgel as u8}}}),
    );
    note(&mut p, 0, &spur);
    assert_eq!(bedarf(&p).stueck, menge(&[Orgel]));
    let bahn: AutomationLane = serde_json::from_value(json!({
        "id": "bahn", "targetId": spur, "parameter": "sample.bank", "enabled": true, "mode": "read",
        "points": [
            {"id": "bahn:0", "at": {"tick": 0, "subTick": 0}, "value": 2.0, "curve": "linear"},
            {"id": "bahn:1", "at": {"tick": 960, "subTick": 0}, "value": 4.0, "curve": "linear"}
        ]
    }))
    .expect("Bahn");
    p.automation.push(bahn);
    let alle = menge(&[Orgel, Streicher, Trompete, Blech]);
    assert_eq!(bedarf(&p).stueck, alle);
    p.automation[0].enabled = false;
    assert_eq!(bedarf(&p).stueck, menge(&[Orgel]));
}

/// Ein Projekt zu lesen, lädt keine Bank.
#[test]
fn lesen_allein_wuenscht_nichts() {
    use crate::audio::klangbank::WUNSCHZETTEL;
    let (mut p, g) = mit(&["keys"]);
    note(&mut p, 0, &format!("{}:keys", g[0]));
    WUNSCHZETTEL.take();
    let geraete = crate::projekt::geraete::lesen(&p).expect("lesbar");
    for t in spuren(&p) {
        spurklang(geraete.as_ref(), t).expect("lesbar");
    }
    let _ = crate::projekt::klangvertrag::bereinige(&p, None);
    assert_eq!(bedarf(&p).stueck.iter().count(), 1);
    assert_eq!(WUNSCHZETTEL.take(), menge(&[]));

    // Kontrolle: Der Zettel hält fest, was jemand in die Hand nimmt.
    let vorgaben = katalog::vorgaben(GeraeteStimme::BankPoly);
    katalog::wuensche_bank(GeraeteStimme::BankPoly, &vorgaben);
    assert_eq!(WUNSCHZETTEL.take(), menge(&[Chor]));
}
