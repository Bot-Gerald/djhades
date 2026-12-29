//! Klang je Muster am Dokument: Taten, Validierung, Rückweg über den Bearbeitungsdienst,
//! die Tafel.

use super::*;
use crate::projekt::bearbeitung;
use crate::projekt::geraete::tat;
use serde_json::json;

/// Die Instrumentspuren des globalen Sequenzers in ihrer Reihenfolge (die Stimmenfolge des Live-Wegs).
fn besitzerspuren(p: &Project) -> Vec<&Track> {
    let global = p.global_sequencer.as_ref().unwrap();
    global
        .track_ids
        .iter()
        .filter_map(|id| p.tracks.iter().find(|t| &t.id == id))
        .filter(|t| matches!(t.content, TrackContent::Instrument { .. }))
        .collect()
}

/// Ein Projekt mit globalem Sequenzer (acht Musterplätze) und einem Charon.
fn projekt_mit_charon(identitaet: &str) -> (Project, String) {
    let mut alle = vec![vec![vec![false; 16]; 4]; 8];
    for stimme in 0..4 {
        alle[0][stimme][stimme * 4] = true;
    }
    let mut p = crate::projekt::migration::migrate(
        &json!({"sequenzer":{"stimmen":4,"bpm":120,"musterAlle":alle}}),
        identitaet,
    )
    .expect("Sequenzerprojekt");
    let e = tat(
        &mut p,
        &json!({"tat":"geraetAnlegen","art":"acidbass","besitzer":"global"}),
        0x1955_0001,
    )
    .expect("Charon angelegt");
    let id = e.felder["geraet"]["id"].as_str().expect("id").to_string();
    p.validate().expect("gueltig");
    (p, id)
}

fn muster(p: &Project, i: usize) -> String {
    p.global_sequencer.as_ref().unwrap().state.pattern_ids[i]
        .0
        .clone()
}

fn ok(p: &mut Project, wunsch: Value) -> Ergebnis {
    tat(p, &wunsch, 7).unwrap_or_else(|a| panic!("Tat {wunsch} abgesagt: {a:?}"))
}

fn absage(p: &mut Project, wunsch: Value) -> Absage {
    let vorher = serde_json::to_string(p).unwrap();
    let a = tat(p, &wunsch, 7).expect_err("die Tat muss abgesagt werden");
    assert_eq!(
        serde_json::to_string(p).unwrap(),
        vorher,
        "eine Absage laesst das Dokument stehen"
    );
    a
}

fn inhalt(p: &Project) -> String {
    let mut q = p.clone();
    q.edit_revision = 0;
    serde_json::to_string_pretty(&q).unwrap()
}

/// Hin und zurück über den Bearbeitungsdienst, Byte für Byte.
fn hin_und_zurueck(vorher: &Project, nachher: &Project) {
    let schritt = bearbeitung::difference(vorher, nachher).expect("der Verlauf kennt die Tat");
    let mut zurueck = nachher.clone();
    bearbeitung::apply(&mut zurueck, &schritt.backward).expect("zurueck");
    assert_eq!(
        inhalt(&zurueck),
        inhalt(vorher),
        "Rueckgaengig ist bytegleich"
    );
    let mut wieder = zurueck.clone();
    bearbeitung::apply(&mut wieder, &schritt.forward).expect("vor");
    assert_eq!(
        inhalt(&wieder),
        inhalt(nachher),
        "Wiederholen ist bytegleich"
    );
}

/// Der Eintrag eines Musters als JSON, `Null`, wenn es keinen gibt.
fn eintrag_json(p: &Project, m: &str) -> Value {
    p.extensions
        .get(SCHLUESSEL)
        .and_then(|mk| mk.pointer(&format!("/muster/{m}")))
        .cloned()
        .unwrap_or(Value::Null)
}

fn spur_id(geraet: &str) -> String {
    format!("{geraet}:bass")
}

#[test]
fn ohne_eigenen_klang_gibt_es_weder_teilbaum_noch_tafel() {
    let (p, _) = projekt_mit_charon("mk-ohne");
    assert!(!p.extensions.contains_key(SCHLUESSEL));
    assert!(!aktiv(&p));
    let spuren: Vec<&Track> = p.tracks.iter().collect();
    assert_eq!(tafel_live(&p, &spuren).unwrap(), None);
    let global = p.global_sequencer.as_ref().unwrap();
    assert_eq!(klangplaetze(&p, &global.id), None);
}

/// Eine Tat mit `muster` schreibt nur in dieses Muster: Grundklang und alle anderen Muster bleiben Byte für
/// Byte. Hin und zurück ist bytegleich. Kontrolle: dieselbe Tat ohne `muster` ändert den Grundklang.
#[test]
fn eine_tat_mit_muster_laesst_grundklang_und_andere_muster_stehen() {
    let (mut p, g) = projekt_mit_charon("mk-werte");
    let (m1, m2) = (muster(&p, 0), muster(&p, 1));
    ok(&mut p, json!({"tat":"musterKlang","muster":m2,"an":true}));
    let vorher = p.clone();
    let spur_vorher = serde_json::to_string(&p.tracks).unwrap();
    let m2_vorher = eintrag_json(&p, &m2);
    let e = ok(
        &mut p,
        json!({"tat":"geraetWerte","geraet":g,"muster":m1,"werte":{"bass":{"filter.baseHz":300}},"pegelDb":{"bass":-6}}),
    );
    assert_eq!(e.felder["muster"], json!(m1));
    assert_eq!(e.felder["eigenerKlangAngelegt"], json!(true));
    assert_eq!(
        serde_json::to_string(&p.tracks).unwrap(),
        spur_vorher,
        "Grundklang unberuehrt"
    );
    assert_eq!(
        eintrag_json(&p, &m2),
        m2_vorher,
        "das andere Muster unberuehrt"
    );
    let s = spur_id(&g);
    let m1_satz = eintrag_json(&p, &m1);
    assert_eq!(
        m1_satz.pointer(&format!("/geraete/{g}/spuren/{s}/werte/filter.baseHz")),
        Some(&json!(300.0))
    );
    assert_eq!(
        m1_satz.pointer(&format!("/geraete/{g}/spuren/{s}/pegelDb")),
        Some(&json!(-6.0))
    );
    // Der Satz ist vollständig: jeder Regler der Tafel steht darin.
    let werte = m1_satz
        .pointer(&format!("/geraete/{g}/spuren/{s}/werte"))
        .and_then(Value::as_object)
        .unwrap();
    assert_eq!(werte.len(), katalog::tafel(GeraeteStimme::AcidLadder).len());
    hin_und_zurueck(&vorher, &p);

    // Kontrolle: ohne `muster` trifft dieselbe Tat den Grundklang.
    let mut q = vorher.clone();
    ok(
        &mut q,
        json!({"tat":"geraetWerte","geraet":g,"werte":{"bass":{"filter.baseHz":300}}}),
    );
    assert_ne!(serde_json::to_string(&q.tracks).unwrap(), spur_vorher);
}

/// `musterKlang` an, von, aus: Kopie des Grundklangs, Übernahme des wirksamen Klangs eines anderen Musters,
/// Herausnehmen. Jeder Schritt hin und zurück bytegleich; das letzte `aus` nimmt den Teilbaum ganz heraus.
#[test]
fn an_von_aus_und_zurueck() {
    let (mut p, g) = projekt_mit_charon("mk-an-von-aus");
    let (m1, m2) = (muster(&p, 0), muster(&p, 1));
    let leer = p.clone();
    let e = ok(&mut p, json!({"tat":"musterKlang","muster":m1,"an":true}));
    assert_eq!(e.felder["geraete"], json!(["Charon"]));
    assert!(aktiv(&p));
    hin_und_zurueck(&leer, &p);
    assert!(matches!(
        absage(&mut p, json!({"tat":"musterKlang","muster":m1,"an":true})),
        Absage::Nicht(_)
    ));
    ok(
        &mut p,
        json!({"tat":"geraetWerte","geraet":g,"muster":m1,"werte":{"bass":{"filter.resonance":0.9}}}),
    );
    let vorher = p.clone();
    ok(&mut p, json!({"tat":"musterKlang","muster":m2,"von":m1}));
    let s = spur_id(&g);
    assert_eq!(
        eintrag_json(&p, &m2).pointer(&format!("/geraete/{g}/spuren/{s}/werte/filter.resonance")),
        Some(&json!(0.9))
    );
    hin_und_zurueck(&vorher, &p);
    assert!(matches!(
        absage(&mut p, json!({"tat":"musterKlang","muster":m1,"von":m1})),
        Absage::Nicht(_)
    ));
    assert!(matches!(
        absage(
            &mut p,
            json!({"tat":"musterKlang","muster":m1,"an":true,"aus":true})
        ),
        Absage::Form(_)
    ));
    ok(&mut p, json!({"tat":"musterKlang","muster":m1,"aus":true}));
    ok(&mut p, json!({"tat":"musterKlang","muster":m2,"aus":true}));
    assert!(
        !p.extensions.contains_key(SCHLUESSEL),
        "ohne Muster verschwindet der Teilbaum"
    );
    assert_eq!(
        inhalt(&p),
        inhalt(&leer),
        "an und aus hinterlassen das Projekt wie vorher"
    );
    assert!(matches!(
        absage(&mut p, json!({"tat":"musterKlang","muster":m1,"aus":true})),
        Absage::Nicht(_)
    ));
    // Ein Muster, das es nicht gibt, ist eine Absage.
    assert!(matches!(
        absage(
            &mut p,
            json!({"tat":"musterKlang","muster":"gibt-es-nicht","an":true})
        ),
        Absage::Nicht(_)
    ));
}

/// Preset im Muster: alle Werte und Pegel des Presets im Satz des Musters, Grundklang unberührt.
#[test]
fn ein_preset_im_muster_trifft_nur_das_muster() {
    let (mut p, g) = projekt_mit_charon("mk-preset");
    let m1 = muster(&p, 0);
    let spuren_vorher = serde_json::to_string(&p.tracks).unwrap();
    let kennung = katalog::art_von_name("acidbass").unwrap().def().presets[1].kennung;
    let vorher = p.clone();
    let e = ok(
        &mut p,
        json!({"tat":"geraetPreset","geraet":g,"muster":m1,"kennung":kennung}),
    );
    assert_eq!(e.felder["muster"], json!(m1));
    assert_eq!(serde_json::to_string(&p.tracks).unwrap(), spuren_vorher);
    let satz = eintrag_json(&p, &m1);
    assert_eq!(
        satz.pointer(&format!("/geraete/{g}/preset/kennung")),
        Some(&json!(kennung))
    );
    assert_eq!(
        satz.pointer(&format!("/geraete/{g}/preset/geaendert")),
        Some(&json!(false))
    );
    hin_und_zurueck(&vorher, &p);
    // Ein Wert daneben macht den Satz „geändert“.
    ok(
        &mut p,
        json!({"tat":"geraetWerte","geraet":g,"muster":m1,"werte":{"bass":{"filter.baseHz":777}}}),
    );
    assert_eq!(
        eintrag_json(&p, &m1).pointer(&format!("/geraete/{g}/preset/geaendert")),
        Some(&json!(true))
    );
}

/// Validierung wie bei den Gerätebahnen: ein Wert ausserhalb der Tafel, keine Zahl, ein Pegel über 0 dB
/// weist ab; eine unbekannte Kennung und ein Eintrag für ein fehlendes Muster bleiben gültig.
#[test]
fn die_validierung_haelt_tafel_und_pegel() {
    let (mut p, g) = projekt_mit_charon("mk-validierung");
    let m1 = muster(&p, 0);
    ok(&mut p, json!({"tat":"musterKlang","muster":m1,"an":true}));
    let s = spur_id(&g);
    let mit = |wert: Value, feld: &str| {
        let mut q = p.clone();
        let ziel = q
            .extensions
            .get_mut(SCHLUESSEL)
            .and_then(|mk| mk.pointer_mut(&format!("/muster/{m1}/geraete/{g}/spuren/{s}")))
            .unwrap();
        if feld == "pegelDb" {
            ziel["pegelDb"] = wert;
        } else {
            ziel["werte"][feld] = wert;
        }
        q
    };
    assert!(p.validate().is_ok());
    assert!(
        mit(json!(50_000.0), "filter.baseHz").validate().is_err(),
        "ausserhalb der Tafel"
    );
    assert!(
        mit(json!("hoch"), "filter.baseHz").validate().is_err(),
        "keine Zahl"
    );
    assert!(mit(json!(3.0), "pegelDb").validate().is_err(), "ueber 0 dB");
    assert!(
        mit(json!(1.0), "unbekannt.regler").validate().is_ok(),
        "unbekannte Kennung bleibt"
    );
    let mut q = p.clone();
    let mk = q.extensions.get_mut(SCHLUESSEL).unwrap();
    let satz = mk["muster"][&m1].clone();
    mk["muster"]["geloeschtes-muster"] = satz;
    assert!(
        q.validate().is_ok(),
        "ein Eintrag fuer ein fehlendes Muster bleibt gueltig"
    );
    // Fremde Felder bleiben über Lesen und Schreiben erhalten.
    let mut r = p.clone();
    r.extensions.get_mut(SCHLUESSEL).unwrap()["zukunft"] = json!({"x": 1});
    ok(
        &mut r,
        json!({"tat":"geraetWerte","geraet":g,"muster":m1,"werte":{"bass":{"filter.baseHz":400}}}),
    );
    assert_eq!(r.extensions[SCHLUESSEL]["zukunft"], json!({"x": 1}));
}

/// Die Tafel: ein vollständiger Platz je Muster, ein Muster ohne Eintrag trägt den Grundklang, der Pegel als
/// Faktor wie `setze_geraet_satz`. Im Render ohne Pegel, dort steht er je Platz und Stimme für den kanonischen
/// Kanal. Kontrolle: Das Muster mit Eintrag weicht ab.
#[test]
fn die_tafel_traegt_jeden_platz_und_den_grundklang_fuer_muster_ohne_eintrag() {
    let (mut p, g) = projekt_mit_charon("mk-tafel");
    let (m1, m2) = (muster(&p, 0), muster(&p, 1));
    ok(
        &mut p,
        json!({"tat":"geraetWerte","geraet":g,"muster":m1,"werte":{"bass":{"filter.baseHz":300}},"pegelDb":{"bass":-6}}),
    );
    let spuren = besitzerspuren(&p);
    let tafel = tafel_live(&p, &spuren).unwrap().expect("Tafel");
    let n_muster = p.global_sequencer.as_ref().unwrap().state.pattern_ids.len();
    assert_eq!(tafel.plaetze.len(), n_muster);
    assert!(!tafel.sofort);
    let charon = spuren.iter().position(|t| t.id.0 == spur_id(&g)).unwrap();
    let index =
        usize::from(katalog::param_index(GeraeteStimme::AcidLadder, "filter.baseHz").unwrap());
    let eintrag = |platz: usize| {
        *tafel.plaetze[platz]
            .gueltige()
            .iter()
            .find(|e| e.stimme.index() == charon)
            .expect("Charon im Platz")
    };
    let grund = crate::projekt::geraete::spurklang(
        crate::projekt::geraete::lesen(&p).unwrap().as_ref(),
        p.tracks.iter().find(|t| t.id.0 == spur_id(&g)).unwrap(),
    )
    .unwrap()
    .unwrap();
    let grund_pegel = p
        .tracks
        .iter()
        .find(|t| t.id.0 == spur_id(&g))
        .unwrap()
        .channel
        .gain_db;
    assert_eq!(eintrag(0).werte[index], 300.0);
    assert_eq!(eintrag(0).pegel, Some(10f32.powf(-6.0 / 20.0)));
    let zweites = p
        .global_sequencer
        .as_ref()
        .unwrap()
        .state
        .pattern_ids
        .iter()
        .position(|id| id.0 == m2)
        .unwrap();
    assert_eq!(
        eintrag(zweites).werte,
        grund.werte,
        "ohne Eintrag gilt der Grundklang"
    );
    assert_eq!(
        eintrag(zweites).pegel,
        Some(10f32.powf((grund_pegel as f32).clamp(-60.0, 12.0) / 20.0))
    );
    assert_ne!(
        eintrag(0).werte,
        eintrag(zweites).werte,
        "Kontrolle: das Muster mit Eintrag weicht ab"
    );
    // Im Render: Stimmen nach den Spuren des Plans, ohne Pegel in der Tafel.
    let spur = p
        .tracks
        .iter()
        .find(|t| t.id.0 == spur_id(&g))
        .unwrap()
        .clone();
    let r = render_klang(&p, std::slice::from_ref(&spur))
        .unwrap()
        .expect("Render-Klang");
    assert!(
        r.tafel.plaetze[0]
            .gueltige()
            .iter()
            .all(|e| e.pegel.is_none())
    );
    assert_eq!(r.tafel.plaetze[0].gueltige()[0].stimme.index(), 0);
    assert_eq!(
        r.pegel[0],
        vec![Some(crate::schnitt::db_zu_linear_bounce(-6.0))]
    );
    assert_eq!(
        r.pegel[zweites],
        vec![Some(crate::schnitt::db_zu_linear_bounce(
            grund_pegel as f32
        ))]
    );
}

/// `geraetEntfernen` nimmt die Einträge des Geräts aus allen Mustern; ohne Muster verschwindet der Teilbaum.
#[test]
fn ein_entferntes_geraet_nimmt_seinen_musterklang_mit() {
    let (mut p, g) = projekt_mit_charon("mk-entfernen");
    let m1 = muster(&p, 0);
    ok(&mut p, json!({"tat":"musterKlang","muster":m1,"an":true}));
    assert!(aktiv(&p));
    ok(
        &mut p,
        json!({"tat":"geraetEntfernen","geraet":g,"spurenBehalten":true}),
    );
    assert!(!p.extensions.contains_key(SCHLUESSEL));
}
