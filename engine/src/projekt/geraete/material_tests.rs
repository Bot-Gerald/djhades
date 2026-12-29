//! Die Tat `geraetMaterial` am Dokument: setzen, teilen, verschieben, herausnehmen, jeweils mit Rückweg; dazu Prüfung,
//! Klangvertrag und der Bedarf an der zerlegten Stimme.

use super::*;
use crate::projekt::bearbeitung;
use crate::projekt::geraete::tat;
use crate::projekt::klangvertrag::bereinige;

const ID: &str = "geraet:4f2a9c1e";
const SPUR: &str = "geraet:4f2a9c1e:schnipsel";

fn mit_geraet(identitaet: &str, art: &str) -> Project {
    let mut alle = vec![vec![vec![false; 16]; 4]; 8];
    alle[0][0][0] = true;
    let mut p = crate::projekt::migration::migrate(
        &json!({"sequenzer":{"stimmen":4,"bpm":120,"musterAlle":alle}}),
        identitaet,
    )
    .expect("Sequenzerprojekt");
    ok(&mut p, json!({"tat":"geraetAnlegen","art":art}));
    p
}

fn kokytos(identitaet: &str) -> Project {
    mit_geraet(identitaet, "slicer")
}

fn ok(p: &mut Project, wunsch: Value) -> Ergebnis {
    let e = tat(p, &wunsch, 0x4f2a_9c1e).unwrap_or_else(|a| panic!("Tat {wunsch} abgesagt: {a:?}"));
    p.validate()
        .unwrap_or_else(|e| panic!("nach {wunsch}: {e}"));
    e
}

fn absage(p: &mut Project, wunsch: Value) -> String {
    let vorher = serde_json::to_string(p).unwrap();
    let a = tat(p, &wunsch, 7).expect_err("die Tat muss abgesagt werden");
    assert_eq!(serde_json::to_string(p).unwrap(), vorher, "{wunsch}");
    a.satz().to_string()
}

fn datei(pfad: &str, frames: u64) -> Value {
    json!({"pfad":pfad,"rate":48_000,"kanaele":2,"frames":frames})
}

fn instrument(p: &Project) -> &Instrument {
    let track = p.tracks.iter().find(|t| t.id.0 == SPUR).expect("Spur");
    match &track.content {
        TrackContent::Instrument { instrument } => instrument,
        _ => panic!("keine Instrumentspur"),
    }
}

fn schnipsel(e: &Ergebnis) -> Vec<u64> {
    e.felder["material"]["schnipsel"]
        .as_array()
        .expect("Liste")
        .iter()
        .map(|v| v.as_u64().unwrap())
        .collect()
}

fn hin_und_zurueck(vorher: &Project, nachher: &Project) {
    let inhalt = |p: &Project| {
        let mut q = p.clone();
        q.edit_revision = 0;
        serde_json::to_string(&q).unwrap()
    };
    let schritt = bearbeitung::difference(vorher, nachher).expect("der Verlauf kennt die Tat");
    let mut p = nachher.clone();
    bearbeitung::apply(&mut p, &schritt.backward).expect("zurück");
    assert_eq!(inhalt(&p), inhalt(vorher), "Rückgängig ist bytegleich");
    bearbeitung::apply(&mut p, &schritt.forward).expect("vor");
    assert_eq!(inhalt(&p), inhalt(nachher), "Wiederholen ist bytegleich");
}

#[test]
fn eine_aufnahme_kommt_ans_geraet_und_wieder_weg() {
    let leer = kokytos("material-setzen");
    assert_eq!(
        aufnahme_der_spur(&leer.sources, leer.tracks.last().unwrap()),
        None
    );
    let mut p = leer.clone();
    let e = ok(
        &mut p,
        json!({"tat":TAT,"geraet":ID,"quelle":datei("D:/Aufnahmen/ruf.wav", 96_000),"teile":8}),
    );
    assert_eq!(e.satz, "Kokytos: Aufnahme „ruf.wav“, 8 Schnipsel");
    assert_eq!(e.felder["spur"], SPUR);
    // Jeder Teil beginnt anderthalb Millisekunden vor seinem Schlag.
    let schlaege: Vec<u64> = (0..8)
        .map(|i: u64| (i * 12_000).saturating_sub(72))
        .collect();
    assert_eq!(schnipsel(&e), schlaege);
    let track = p.tracks.iter().find(|t| t.id.0 == SPUR).unwrap();
    let a = aufnahme_der_spur(&p.sources, track).expect("geladen");
    assert_eq!(
        (a.ort.as_str(), a.ausschnitt),
        ("D:/Aufnahmen/ruf.wav", None)
    );
    assert_eq!(a.grenzen.len(), 8);
    hin_und_zurueck(&leer, &p);

    // Dieselbe Datei steht nur einmal in den Quellen, gleich wie ihr Pfad geschrieben ist.
    let quellen = p.sources.len();
    let anders = format!("D:{}Aufnahmen/ruf.wav", '\\');
    ok(
        &mut p,
        json!({"tat":TAT,"geraet":ID,"quelle":datei(&anders, 96_000)}),
    );
    assert_eq!(p.sources.len(), quellen);
    // Dieselbe Quelle noch einmal: Die Grenzen bleiben.
    assert_eq!(grenzen(instrument(&p)).len(), 8);
    // Eine andere Datei beginnt wieder an einem Stück.
    let e = ok(
        &mut p,
        json!({"tat":TAT,"geraet":ID,"quelle":datei("D:/Aufnahmen/zwei.wav", 48_000)}),
    );
    assert_eq!(schnipsel(&e), [0]);

    let vorher = p.clone();
    let e = ok(&mut p, json!({"tat":TAT,"geraet":ID,"quelle":null}));
    assert_eq!(e.satz, "Kokytos: Aufnahme herausgenommen");
    assert!(e.felder["material"].is_null());
    let i = instrument(&p);
    assert!(i.sample_source_id.is_none());
    assert!(!i.parameters.contains_key(SCHNIPSEL) && !i.parameters.contains_key(AUSSCHNITT));
    hin_und_zurueck(&vorher, &p);
}

#[test]
fn ein_verschobenes_fenster_laesst_jede_grenze_an_ihrer_stelle() {
    let mut p = kokytos("material-fenster");
    ok(
        &mut p,
        json!({"tat":TAT,"geraet":ID,"quelle":datei("D:/a.wav", 480_000),
            "ausschnitt":{"anfang":10_000,"laenge":48_000},"schnipsel":[0,12_000,30_000]}),
    );
    // Grenzen bei 22 000 und 40 000 der Datei.
    let schiebe = |p: &mut Project, anfang: u64| {
        ok(
            p,
            json!({"tat":TAT,"geraet":ID,"ausschnitt":{"anfang":anfang,"laenge":48_000}}),
        )
    };
    let e = schiebe(&mut p, 16_000);
    assert_eq!(schnipsel(&e), [0, 6_000, 24_000]);
    assert_eq!(e.felder["material"]["ausschnitt"]["anfang"], 16_000);
    // Was vor dem Fenster liegt, fällt weg.
    assert_eq!(schnipsel(&schiebe(&mut p, 23_000)), [0, 17_000]);
    // Die ganze Datei.
    let e = ok(&mut p, json!({"tat":TAT,"geraet":ID,"ausschnitt":null}));
    assert_eq!(schnipsel(&e), [0, 40_000]);
    assert!(e.felder["material"]["ausschnitt"].is_null());
}

#[test]
fn gefundene_einsaetze_zaehlen_in_sekunden_der_datei() {
    let mut p = kokytos("material-einsaetze");
    let e = ok(
        &mut p,
        json!({"tat":TAT,"geraet":ID,"quelle":datei("D:/a.wav", 480_000),
            "ausschnitt":{"anfang":48_000,"laenge":96_000},
            "einsaetze":[0.5,1.0,1.015,1.25,2.5,4.0]}),
    );
    // Das Fenster reicht von 1 s bis 3 s: Der Schlag bei 1 s ist sein Anfang, der 15 ms danach gehört noch zu ihm (sonst läge
    // auf der ersten Taste nur Stille), 0,5 s und 4 s liegen außerhalb.
    assert_eq!(schnipsel(&e), [0, 12_000 - 72, 72_000 - 72]);
    assert_eq!(e.felder["hinweise"], json!([]));
}

#[test]
fn zu_enge_und_zu_viele_grenzen_werden_geordnet_und_gesagt() {
    let mut p = kokytos("material-grenzen");
    ok(
        &mut p,
        json!({"tat":TAT,"geraet":ID,"quelle":datei("D:/a.wav", 96_000)}),
    );
    let e = ok(
        &mut p,
        json!({"tat":TAT,"geraet":ID,"schnipsel":[50_000,0,100,20_000,99_999]}),
    );
    assert_eq!(schnipsel(&e), [0, 20_000, 50_000]);
    let hinweise = e.felder["hinweise"].as_array().unwrap();
    assert_eq!(hinweise.len(), 1, "{hinweise:?}");
    assert!(hinweise[0].as_str().unwrap().starts_with("2 Grenzen"));
    // Eine sehr lange Datei beginnt mit ihrem Anfang, und die Quittung sagt es.
    let e = ok(
        &mut p,
        json!({"tat":TAT,"geraet":ID,"quelle":datei("D:/lang.wav", 48_000 * 300)}),
    );
    assert_eq!(e.felder["material"]["ausschnitt"]["laenge"], FENSTER_MAX);
    assert_eq!(e.felder["hinweise"].as_array().unwrap().len(), 1);
}

#[test]
fn was_nicht_geht_sagt_ab_und_laesst_das_dokument_stehen() {
    let mut p = kokytos("material-absagen");
    let mit = |felder: Value| {
        let mut w = json!({"tat":TAT,"geraet":ID});
        w.as_object_mut()
            .unwrap()
            .extend(felder.as_object().unwrap().clone());
        w
    };
    assert!(absage(&mut p, mit(json!({"teile":4}))).contains("noch keine Aufnahme"));
    assert!(absage(&mut p, mit(json!({}))).contains("braucht quelle"));
    let ohne_kopf = mit(json!({"quelle":{"pfad":"D:/a.wav"}}));
    assert!(absage(&mut p, ohne_kopf).contains("fehlen"));
    ok(&mut p, mit(json!({"quelle":datei("D:/a.wav", 96_000)})));
    for (felder, wort) in [
        (json!({"teile":65}), "1 bis 64"),
        (json!({"teile":4,"schnipsel":[0]}), "nur eines"),
        (json!({"einsaetze":["a"]}), "Sekunden"),
        (json!({"schnipsel":["a"]}), "Framezahlen"),
        (json!({"ausschnitt":{"anfang":96_000}}), "außerhalb"),
        (
            json!({"ausschnitt":{"anfang":0,"abtastrate":44_100}}),
            "anderen Abtastrate",
        ),
        (json!({"teile":4,"muster":"m1"}), "alle Muster"),
    ] {
        let satz = absage(&mut p, mit(felder.clone()));
        assert!(satz.contains(wort), "{felder}: {satz}");
    }
    let mut charon = mit_geraet("material-charon", "acidbass");
    let wunsch = mit(json!({"quelle":datei("D:/a.wav", 96_000)}));
    assert_eq!(absage(&mut charon, wunsch), "Charon spielt keine Aufnahme.");
}

#[test]
fn werksklang_und_klang_je_muster_lassen_die_aufnahme_liegen() {
    let mut p = kokytos("material-preset");
    ok(
        &mut p,
        json!({"tat":TAT,"geraet":ID,"quelle":datei("D:/a.wav", 96_000),
            "ausschnitt":{"anfang":100,"laenge":90_000},"teile":4}),
    );
    let track = |p: &Project| p.tracks.iter().find(|t| t.id.0 == SPUR).unwrap().clone();
    let vorher = aufnahme_der_spur(&p.sources, &track(&p)).unwrap();
    assert!(
        !braucht_stimme(&track(&p), None, &[]),
        "der Grundklang dehnt"
    );
    ok(
        &mut p,
        json!({"tat":"geraetPreset","geraet":ID,"quelle":"werk","kennung":"kokytos-helium"}),
    );
    assert_eq!(
        aufnahme_der_spur(&p.sources, &track(&p)),
        Some(vorher.clone())
    );
    assert!(braucht_stimme(&track(&p), None, &[]), "„Helle Kehle“ singt");
    ok(
        &mut p,
        json!({"tat":"geraetWerte","geraet":ID,"werte":{"schnipsel":{"slice.stretch":1.0}}}),
    );
    assert!(!braucht_stimme(&track(&p), None, &[]));

    // Nur Muster 2 singt: Die Tafel sagt es, der Grundklang nicht.
    let m2 = p.global_sequencer.as_ref().unwrap().state.pattern_ids[1]
        .0
        .clone();
    ok(&mut p, json!({"tat":"musterKlang","muster":m2,"an":true}));
    ok(
        &mut p,
        json!({"tat":"geraetWerte","geraet":ID,"muster":m2,
            "werte":{"schnipsel":{"slice.stretch":2.0}}}),
    );
    assert_eq!(aufnahme_der_spur(&p.sources, &track(&p)), Some(vorher));
    let ids = p.global_sequencer.as_ref().unwrap().track_ids.clone();
    let spuren: Vec<&Track> = ids
        .iter()
        .map(|id| p.tracks.iter().find(|t| &t.id == id).unwrap())
        .collect();
    let i = spuren.iter().position(|t| t.id.0 == SPUR).unwrap();
    let tafel = crate::projekt::geraete::musterklang::tafel_live(&p, &spuren)
        .unwrap()
        .expect("Klang je Muster");
    assert!(!braucht_stimme(spuren[i], None, &[]));
    let stimme = Stimme::von_index(i);
    assert!(braucht_stimme(spuren[i], Some((&tafel, stimme)), &[]));
    assert!(!braucht_stimme(
        spuren[i],
        Some((&tafel, Stimme::von_index(0))),
        &[]
    ));
}

#[test]
fn unlesbares_material_macht_nur_die_aufnahme_still() {
    let mut p = kokytos("material-vertrag");
    ok(
        &mut p,
        json!({"tat":TAT,"geraet":ID,"quelle":datei("D:/a.wav", 96_000),"teile":4}),
    );
    let index = p.tracks.iter().position(|t| t.id.0 == SPUR).unwrap();
    let (rein, hinweise) = bereinige(&p, None);
    assert!(hinweise.is_empty(), "Material ist kein fremder Regler");
    assert_eq!(rein.tracks[index], p.tracks[index]);

    // Zu viele Grenzen: Das Schreiben weist sie ab, das Laden lässt sie weg.
    let mut kaputt = p.clone();
    let i = instrument_mut(&mut kaputt.tracks[index]).unwrap();
    i.parameters
        .insert(SCHNIPSEL.into(), json!((0..65).collect::<Vec<u32>>()));
    assert!(kaputt.validate().is_err());
    let (rein, hinweise) = bereinige(&kaputt, None);
    assert_eq!(hinweise.len(), 1);
    let a = aufnahme_der_spur(&rein.sources, &rein.tracks[index]).expect("die Aufnahme bleibt");
    assert!(a.grenzen.is_empty());

    // Fehlt die Quelle, ist das Gerät still, und sein Pegel bleibt, wie er steht.
    let mut fort = p.clone();
    fort.sources.clear();
    let (rein, hinweise) = bereinige(&fort, None);
    assert_eq!(hinweise.len(), 1);
    let track = &rein.tracks[index];
    assert_eq!(track.channel.gain_db, p.tracks[index].channel.gain_db);
    assert_eq!(aufnahme_der_spur(&rein.sources, track), None);
}
