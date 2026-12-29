use super::*;
use crate::projekt::bearbeitung;
use serde_json::json;

/// Ein Projekt mit globalem Sequenzer und vier alten Stimmen, wie es der
/// Migrationsweg aus einem Pultstand baut.
fn sequenzerprojekt(identitaet: &str) -> Project {
    let mut alle = vec![vec![vec![false; 16]; 4]; 8];
    for stimme in 0..4 {
        alle[0][stimme][stimme * 4] = true;
    }
    let p = crate::projekt::migration::migrate(
        &json!({"sequenzer":{"stimmen":4,"bpm":120,"musterAlle":alle}}),
        identitaet,
    )
    .expect("Sequenzerprojekt");
    p.validate().expect("gueltig");
    p
}

/// Die Bytes, wie die Ablage sie schreibt.
fn bytes(p: &Project) -> String {
    serde_json::to_string_pretty(p).expect("darstellbar")
}

/// Die Bytes ohne die laufende Nummer: `editRevision` steigt bei jedem Schreiben, auch beim Zurücknehmen (neue, höhere
/// Revision), und gehört nicht zum Inhalt.
///
/// Die Objektlisten stehen nach Kennung: Was der Bearbeitungsdienst zurückholt, hängt er hinten an, ihre Reihenfolge
/// trägt keine Bedeutung (`Strukturschritt`). Wie die Spuren im Rack stehen, sagt `trackIds`, und das vergleicht er mit.
fn inhalt(p: &Project) -> String {
    let mut q = p.clone();
    q.edit_revision = 0;
    q.tracks.sort_by(|a, b| a.id.cmp(&b.id));
    q.patterns.sort_by(|a, b| a.id.cmp(&b.id));
    q.clips.sort_by(|a, b| a.id.cmp(&b.id));
    q.automation.sort_by(|a, b| a.id.cmp(&b.id));
    bytes(&q)
}

fn ok(p: &mut Project, wunsch: Value) -> Ergebnis {
    tat(p, &wunsch, 0x4f2a_9c1e).unwrap_or_else(|a| panic!("Tat {wunsch} abgesagt: {a:?}"))
}

fn absage(p: &mut Project, wunsch: Value) -> Absage {
    let vorher = bytes(p);
    let a = tat(p, &wunsch, 7).expect_err("die Tat muss abgesagt werden");
    assert_eq!(
        bytes(p),
        vorher,
        "eine Absage laesst das Dokument unberuehrt"
    );
    a
}

/// Hin und zurück über den Bearbeitungsdienst: Was die Tat tat, nimmt sein
/// Rückweg Byte für Byte zurück, und der Hinweg stellt es wieder her.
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

fn geraet_id(e: &Ergebnis) -> String {
    e.felder["geraet"]["id"].as_str().expect("id").to_string()
}

fn spur<'a>(p: &'a Project, id: &str) -> &'a Track {
    p.tracks.iter().find(|t| t.id.0 == id).expect("Spur")
}

fn param(p: &Project, spur_id: &str, kennung: &str) -> f64 {
    match &spur(p, spur_id).content {
        TrackContent::Instrument { instrument } => {
            instrument.parameters[kennung].as_f64().expect("Zahl")
        }
        _ => panic!("keine Instrumentspur"),
    }
}

#[test]
fn anlegen_baut_elf_spuren_und_zurueck_ist_bytegleich() {
    let vorher = sequenzerprojekt("geraet-anlegen");
    let mut p = vorher.clone();
    let e = ok(
        &mut p,
        json!({"tat":"geraetAnlegen","art":"analogdrums","besitzer":"global"}),
    );
    assert_eq!(e.satz, "Kerberos eingesetzt (11 Spuren)");
    assert_eq!(geraet_id(&e), "geraet:4f2a9c1e");
    assert_eq!(p.edit_revision, vorher.edit_revision + 1);
    // Kontrolle: Es ist etwas geschehen, und zwar genau das.
    assert_eq!(p.tracks.len(), vorher.tracks.len() + 11);
    let kick = spur(&p, "geraet:4f2a9c1e:kick");
    assert_eq!(kick.name, "Kick");
    // Der Spurpegel kommt aus dem ersten Werkspreset.
    let erstes = GeraeteArt::AnalogDrums
        .def()
        .presets
        .first()
        .expect("Werkspreset");
    assert_eq!(kick.channel.gain_db, presetpegel(erstes, "kick"));
    assert_ne!(
        kick.channel.gain_db, 0.0,
        "Kontrolle: ohne Preset stünde 0 dB"
    );
    let TrackContent::Instrument { instrument } = &kick.content else {
        panic!("Instrument");
    };
    assert_eq!(instrument.name, "drumkick");
    assert_eq!(instrument.root_note, 36);
    assert_eq!(instrument.voice_mode, VoiceMode::MonoRetrigger);
    assert_eq!(instrument.voice_limit, 1);
    assert_eq!(instrument.note_mode, NoteMode::OneShot);
    assert_eq!(instrument.parameters.len(), 9, "alle Kennungen der Tafel");
    assert_eq!(
        param(&p, "geraet:4f2a9c1e:hatClosed", "hat.decayT60Seconds"),
        0.065
    );
    let g = p.global_sequencer.as_ref().expect("Sequenzer");
    assert_eq!(g.track_ids.len(), 4 + 11);
    assert!(
        p.routes
            .iter()
            .any(|r| r.id.0 == "geraet:4f2a9c1e:bell:route")
    );
    let b = lesen(&p).expect("lesbar").expect("Eintrag");
    assert_eq!(b.version, FASSUNG);
    assert_eq!(b.liste[0].rollen.len(), 11);
    assert_eq!(
        b.liste[0].preset.as_ref().expect("Preset").kennung,
        "kerberos-grund"
    );
    hin_und_zurueck(&vorher, &p);
}

#[test]
fn charon_ist_eine_gatespur_und_der_zweite_heisst_kerberos_2() {
    let mut p = sequenzerprojekt("geraet-charon");
    ok(&mut p, json!({"tat":"geraetAnlegen","art":"acidbass"}));
    let TrackContent::Instrument { instrument } = &spur(&p, "geraet:4f2a9c1e:bass").content else {
        panic!("Instrument");
    };
    assert_eq!(instrument.name, "acidladder");
    assert_eq!(instrument.note_mode, NoteMode::Gate);
    // Ein neuer Charon beginnt mit dem ersten Werkspreset „Club Mitte“.
    assert_eq!(instrument.parameters["filter.baseHz"], json!(615.6));
    assert_eq!(instrument.parameters["filter.keyTrack"], json!(0.3));
    let erster = ok(&mut p, json!({"tat":"geraetAnlegen","art":"analogdrums"}));
    let zweiter = ok(&mut p, json!({"tat":"geraetAnlegen","art":"analogdrums"}));
    assert_eq!(erster.felder["geraet"]["name"], "Kerberos");
    assert_eq!(zweiter.felder["geraet"]["name"], "Kerberos 2");
    // Dieselbe Zufallszahl dreimal: Die Kennung weicht auf die nächste freie aus.
    assert_ne!(geraet_id(&erster), geraet_id(&zweiter));
}

#[test]
fn entfernen_ohne_spuren_nimmt_alles_mit_und_zurueck_bringt_es_wieder() {
    let mut p = sequenzerprojekt("geraet-entfernen");
    ok(&mut p, json!({"tat":"geraetAnlegen","art":"acidbass"}));
    let e = ok(&mut p, json!({"tat":"geraetAnlegen","art":"lightdrums"}));
    let hypnos = geraet_id(&e);
    // Eine Note auf der Kick des Hypnos, damit Entfernen auch Noten mitnehmen muss.
    let muster = p.global_sequencer.as_ref().unwrap().state.pattern_ids[0].clone();
    let m = p.patterns.iter_mut().find(|m| m.id == muster).unwrap();
    let mut note = m.notes[0].clone();
    note.id = ObjectId("note:hypnos:1".into());
    note.track_id = ObjectId(format!("{hypnos}:kick"));
    m.notes.push(note);
    p.validate().expect("gueltig");
    let vorher = p.clone();

    let e = ok(
        &mut p,
        json!({"tat":"geraetEntfernen","geraet":hypnos,"spurenBehalten":false}),
    );
    assert_eq!(e.satz, "Hypnos entfernt (7 Spuren)");
    assert!(
        !p.tracks
            .iter()
            .any(|t| t.id.0.starts_with(&format!("{hypnos}:")))
    );
    assert!(
        !p.routes
            .iter()
            .any(|r| r.id.0.starts_with(&format!("{hypnos}:")))
    );
    assert!(
        !p.patterns
            .iter()
            .any(|m| m.notes.iter().any(|n| n.id.0 == "note:hypnos:1"))
    );
    let b = lesen(&p).unwrap().unwrap();
    assert_eq!(b.liste.len(), 1, "Charon bleibt");
    hin_und_zurueck(&vorher, &p);
}

#[test]
fn entfernen_mit_spuren_laesst_die_spuren_stehen_und_zurueck_bringt_das_geraet() {
    let mut p = sequenzerprojekt("geraet-behalten");
    let e = ok(&mut p, json!({"tat":"geraetAnlegen","art":"analogdrums"}));
    let id = geraet_id(&e);
    let vorher = p.clone();
    let e = ok(
        &mut p,
        json!({"tat":"geraetEntfernen","geraet":id,"spurenBehalten":true}),
    );
    assert_eq!(e.satz, "Kerberos entfernt, 11 Spuren bleiben");
    assert_eq!(p.tracks.len(), vorher.tracks.len(), "die Spuren bleiben");
    assert!(
        lesen(&p).unwrap().is_none(),
        "das letzte Geraet nimmt den Teilbaum mit"
    );
    hin_und_zurueck(&vorher, &p);
}

#[test]
fn anlegen_und_entfernen_hinterlassen_das_projekt_wie_vorher() {
    let vorher = sequenzerprojekt("geraet-kein-rest");
    let mut p = vorher.clone();
    let e = ok(&mut p, json!({"tat":"geraetAnlegen","art":"analogdrums"}));
    ok(
        &mut p,
        json!({"tat":"geraetEntfernen","geraet":geraet_id(&e),"spurenBehalten":false}),
    );
    assert_eq!(
        inhalt(&p),
        inhalt(&vorher),
        "kein Rest: Spuren, Routen, Arrangement, Teilbaum"
    );
}

#[test]
fn ein_projekt_ohne_geraet_bleibt_bytegleich() {
    let mut p = sequenzerprojekt("geraet-ohne");
    let vorher = bytes(&p);
    assert!(lesen(&p).expect("lesbar").is_none());
    // Lesen und Schreiben durch die Ablage ändern nichts.
    let wieder = crate::projekt::migration::decode(&vorher, "geraet-ohne").expect("lesbar");
    assert_eq!(bytes(&wieder), vorher);
    // Eine Tat, die ein Gerät braucht, sagt es und lässt das Dokument stehen.
    let a = absage(
        &mut p,
        json!({"tat":"geraetUmbenennen","geraet":"geraet:00000001","name":"X"}),
    );
    assert_eq!(a, Absage::Nicht("Das Projekt hat kein Beatgerät.".into()));
    assert_eq!(bytes(&p), vorher);
}

#[test]
fn eine_unbekannte_art_und_fremde_felder_bleiben_erhalten() {
    let mut p = sequenzerprojekt("geraet-unbekannt");
    let fremd = json!({
        "id": "geraet:0000beef", "art": "hybriddrums", "name": "Thanatos", "besitzer": "global",
        "rollen": [{"rolle": "kick", "spur": "track:gibt:es:nicht", "farbe": 3}],
        "zukunft": {"x": [1, 2, 3]}
    });
    p.extensions.insert(
        SCHLUESSEL.into(),
        json!({"version": 1, "liste": [fremd.clone()], "spaeter": true}),
    );
    p.validate().expect("gueltig");
    let text = bytes(&p);
    let gelesen = crate::projekt::migration::decode(&text, "geraet-unbekannt").expect("lesbar");
    assert_eq!(bytes(&gelesen), text, "Rundweg durch die Ablage");

    ok(&mut p, json!({"tat":"geraetAnlegen","art":"acidbass"}));
    ok(
        &mut p,
        json!({"tat":"geraetUmbenennen","geraet":"geraet:4f2a9c1e","name":"Fährmann"}),
    );
    let teilbaum = &p.extensions[SCHLUESSEL];
    assert_eq!(
        teilbaum["liste"][0], fremd,
        "das unbekannte Geraet Wort fuer Wort"
    );
    assert_eq!(teilbaum["spaeter"], true, "fremde Felder des Teilbaums");
    assert_eq!(teilbaum["liste"][1]["name"], "Fährmann");
    // Werte für eine unbekannte Art: ein Satz, keine Änderung.
    let a = absage(
        &mut p,
        json!({"tat":"geraetWerte","geraet":"geraet:0000beef","werte":{"kick":{"kick.tuneHz":50}}}),
    );
    assert_eq!(
        a.satz(),
        "Diese Fassung kennt die Geräteart „hybriddrums“ nicht."
    );
}

#[test]
fn die_grenze_von_64_spuren_sagt_was_fehlt() {
    let mut p = sequenzerprojekt("geraet-grenze");
    for _ in 0..5 {
        ok(&mut p, json!({"tat":"geraetAnlegen","art":"analogdrums"}));
    }
    // 4 alte Stimmen + 5 × 11 = 59 von 64.
    let a = absage(&mut p, json!({"tat":"geraetAnlegen","art":"lightdrums"}));
    assert_eq!(
        a.satz(),
        "Kein Platz für Hypnos: Es braucht 7 Spuren, im globalen Sequenzer sind 59 von 64 belegt, frei sind 5."
    );
    // Kontrolle: Was passt, geht, bis genau 64.
    for _ in 0..5 {
        ok(&mut p, json!({"tat":"geraetAnlegen","art":"acidbass"}));
    }
    assert_eq!(p.global_sequencer.as_ref().unwrap().track_ids.len(), 64);
    // Die 65. Spur nicht, auch wenn sie nur eine ist.
    let a = absage(&mut p, json!({"tat":"geraetAnlegen","art":"acidbass"}));
    assert_eq!(
        a.satz(),
        "Kein Platz für Charon: Es braucht 1 Spur, im globalen Sequenzer sind 64 von 64 belegt, frei sind 0."
    );
}

#[test]
fn die_hats_bekommen_die_erste_freie_chokegruppe_oder_einen_hinweis() {
    let mut p = sequenzerprojekt("geraet-choke");
    let choke = |p: &Project, id: &str| match &spur(p, id).content {
        TrackContent::Instrument { instrument } => instrument.choke_group,
        _ => 99,
    };
    let e = ok(&mut p, json!({"tat":"geraetAnlegen","art":"analogdrums"}));
    let erst = geraet_id(&e);
    assert_eq!(choke(&p, &format!("{erst}:hatOpen")), 1);
    assert_eq!(choke(&p, &format!("{erst}:hatClosed")), 1);
    assert_eq!(choke(&p, &format!("{erst}:kick")), 0);
    assert_eq!(e.felder["hinweise"], json!([]));
    // Gruppe 1 ist jetzt belegt; die alten Stimmen nehmen 2 und 3.
    for (i, gruppe) in [(0usize, 2u8), (1, 3)] {
        let id = p.global_sequencer.as_ref().unwrap().track_ids[i].clone();
        let t = p.tracks.iter_mut().find(|t| t.id == id).unwrap();
        if let TrackContent::Instrument { instrument } = &mut t.content {
            instrument.choke_group = gruppe;
        }
    }
    let e = ok(&mut p, json!({"tat":"geraetAnlegen","art":"lightdrums"}));
    assert_eq!(choke(&p, &format!("{}:hatOpen", geraet_id(&e))), 4);
    let e = ok(&mut p, json!({"tat":"geraetAnlegen","art":"lightdrums"}));
    assert_eq!(choke(&p, &format!("{}:hatClosed", geraet_id(&e))), 0);
    assert_eq!(
        e.felder["hinweise"],
        json!([
            "Alle 4 Choke-Gruppen des Sequenzers sind belegt: Hat offen und Hat geschlossen schneiden einander bei Hypnos 2 nicht ab."
        ])
    );
}

#[test]
fn werte_werden_begrenzt_und_der_hinweis_sagt_es() {
    let mut p = sequenzerprojekt("geraet-werte");
    let id = geraet_id(&ok(
        &mut p,
        json!({"tat":"geraetAnlegen","art":"analogdrums"}),
    ));
    let vorher = p.clone();
    let e = ok(
        &mut p,
        json!({"tat":"geraetWerte","geraet":id,"werte":{"snare":{"snare.snappy":0.85}}}),
    );
    assert_eq!(e.satz, "Snare: Teppich 0,64 → 0,85");
    assert_eq!(e.felder["hinweise"], json!([]));
    assert_eq!(param(&p, &format!("{id}:snare"), "snare.snappy"), 0.85);
    hin_und_zurueck(&vorher, &p);

    let e = ok(
        &mut p,
        json!({"tat":"geraetWerte","geraet":id,"werte":{"snare":{"snare.snappy":1.7},"kick":{"kick.tuneHz":20}},"pegelDb":{"kick":-80}}),
    );
    assert_eq!(e.satz, "Kerberos: 3 Werte");
    assert_eq!(e.felder["werte"]["snare"]["snare.snappy"], json!(1.0));
    assert_eq!(e.felder["werte"]["kick"]["kick.tuneHz"], json!(30.0));
    assert_eq!(e.felder["pegelDb"]["kick"], json!(-60.0));
    assert_eq!(
        e.felder["hinweise"],
        json!([
            "Kick: „Ton“ auf 30 begrenzt (erlaubt 30 bis 90).",
            "Snare: „Teppich“ auf 1 begrenzt (erlaubt 0 bis 1).",
            "Pegel von Kick auf \u{2212}60 dB begrenzt (erlaubt \u{2212}60 bis 0 dB)."
        ])
    );
    assert_eq!(spur(&p, &format!("{id}:kick")).channel.gain_db, -60.0);

    // Eine Kennung aus einer fremden Tafel ist eine Absage, nicht still verloren.
    let a = absage(
        &mut p,
        json!({"tat":"geraetWerte","geraet":id,"werte":{"snare":{"kick.tuneHz":50}}}),
    );
    assert_eq!(
        a.satz(),
        "Der Regler „kick.tuneHz“ gehört nicht zur Klangart drumsnare."
    );
    let a = absage(
        &mut p,
        json!({"tat":"geraetWerte","geraet":id,"werte":{"bass":{"filter.baseHz":300}}}),
    );
    assert_eq!(a.satz(), "Die Rolle „bass“ gehört nicht zu Kerberos.");
    assert!(matches!(
        absage(&mut p, json!({"tat":"geraetWerte","geraet":id})),
        Absage::Form(_)
    ));
}

/// Die frühere Kennung steht nur hier, im Testbau.
#[test]
fn eine_fruehere_presetkennung_gilt_als_die_heutige() {
    let mut p = sequenzerprojekt("geraet-frueher");
    let id = geraet_id(&ok(
        &mut p,
        json!({"tat":"geraetAnlegen","art":"acidbass","preset":"charon-wild"}),
    ));
    let mut b = lesen(&p).unwrap().unwrap();
    b.liste[0].preset.as_mut().unwrap().kennung = "charon-teufel".into();
    schreiben(&mut p, &b).unwrap();
    let herkunft = |p: &Project| lesen(p).unwrap().unwrap().liste[0].preset.clone().unwrap();
    // Der Presetwert selbst ist keine Abweichung: Die frühere Kennung findet das Preset.
    ok(
        &mut p,
        json!({"tat":"geraetWerte","geraet":id,"werte":{"bass":{"filter.resonance":0.9}}}),
    );
    assert!(!herkunft(&p).geaendert);
    // Kontrolle: Ein anderer Wert ist eine.
    ok(
        &mut p,
        json!({"tat":"geraetWerte","geraet":id,"werte":{"bass":{"filter.resonance":0.5}}}),
    );
    assert!(herkunft(&p).geaendert);
    let e = ok(
        &mut p,
        json!({"tat":"geraetPreset","geraet":id,"quelle":"werk","kennung":"charon-teufel"}),
    );
    assert_eq!(e.satz, "Charon: Preset Wild");
    assert_eq!(herkunft(&p).kennung, "charon-wild");
    assert!(!herkunft(&p).geaendert);
}

#[test]
fn geaendert_folgt_dem_vergleich_mit_dem_preset() {
    let mut p = sequenzerprojekt("geraet-geaendert");
    let id = geraet_id(&ok(&mut p, json!({"tat":"geraetAnlegen","art":"acidbass"})));
    let geaendert = |p: &Project| {
        lesen(p).unwrap().unwrap().liste[0]
            .preset
            .as_ref()
            .unwrap()
            .geaendert
    };
    assert!(!geaendert(&p));
    ok(
        &mut p,
        json!({"tat":"geraetWerte","geraet":id,"werte":{"bass":{"filter.resonance":0.9}}}),
    );
    assert!(geaendert(&p));
    // Zurück auf den Presetwert (das erste Werkspreset „Club Mitte“): wieder unverändert.
    ok(
        &mut p,
        json!({"tat":"geraetWerte","geraet":id,"werte":{"bass":{"filter.resonance":0.55}}}),
    );
    assert!(!geaendert(&p));
    ok(
        &mut p,
        json!({"tat":"geraetWerte","geraet":id,"pegelDb":{"bass":-3}}),
    );
    assert!(geaendert(&p));
    let vorher = p.clone();
    let e = ok(
        &mut p,
        json!({"tat":"geraetPreset","geraet":id,"quelle":"werk","kennung":"charon-grund"}),
    );
    assert_eq!(e.satz, "Charon: Preset Grund");
    assert!(!geaendert(&p));
    let grund = katalog::preset(GeraeteArt::AcidBass, "charon-grund").expect("Charon Grund");
    assert_eq!(
        e.felder["pegelDb"]["bass"],
        json!(presetpegel(grund, "bass"))
    );
    assert_ne!(
        e.felder["pegelDb"]["bass"],
        json!(-3.0),
        "Kontrolle: der Handpegel davor"
    );
    assert_eq!(e.felder["werte"]["bass"]["filter.resonance"], json!(0.78));
    hin_und_zurueck(&vorher, &p);
    let a = absage(
        &mut p,
        json!({"tat":"geraetPreset","geraet":id,"kennung":"kerberos-grund"}),
    );
    assert_eq!(
        a.satz(),
        "Das Preset „kerberos-grund“ gehört nicht zu Charon."
    );
}

#[test]
fn umbenennen_prueft_die_laenge_und_geht_zurueck() {
    let mut p = sequenzerprojekt("geraet-name");
    let id = geraet_id(&ok(
        &mut p,
        json!({"tat":"geraetAnlegen","art":"lightdrums"}),
    ));
    let vorher = p.clone();
    let e = ok(
        &mut p,
        json!({"tat":"geraetUmbenennen","geraet":id,"name":"  Schlafwandler  "}),
    );
    assert_eq!(e.satz, "Gerät umbenannt: Hypnos → Schlafwandler");
    hin_und_zurueck(&vorher, &p);
    let lang = "ä".repeat(NAME_MAX + 1);
    let a = absage(
        &mut p,
        json!({"tat":"geraetUmbenennen","geraet":id,"name":lang}),
    );
    assert_eq!(
        a.satz(),
        "Ein Gerätename hat 1 bis 40 Zeichen ohne Steuerzeichen."
    );
    // Genau 40 Zeichen mit Umlauten (mehr als 40 Byte) gehen.
    ok(
        &mut p,
        json!({"tat":"geraetUmbenennen","geraet":id,"name":"ä".repeat(NAME_MAX)}),
    );
}

#[test]
fn ein_deck_als_besitzer_und_eine_unbekannte_art_werden_abgewiesen() {
    let mut p = sequenzerprojekt("geraet-besitzer");
    let a = absage(
        &mut p,
        json!({"tat":"geraetAnlegen","art":"acidbass","besitzer":"deck:a"}),
    );
    assert_eq!(a.satz(), "Beatgeräte gibt es nur im globalen Sequenzer.");
    let a = absage(&mut p, json!({"tat":"geraetAnlegen","art":"hybriddrums"}));
    assert_eq!(
        a.satz(),
        "Die Geräteart „hybriddrums“ gibt es nicht; bekannt sind analogdrums, lightdrums, acidbass, monosynth, clubdrums, supersaw, transitionfx, choir, strings, brass, guitar, percussion, keys, wavetable, tutti, slicer, stringbass, phasesynth."
    );
    let a = absage(
        &mut p,
        json!({"tat":"geraetAnlegen","art":"acidbass","preset":"kerberos-grund"}),
    );
    assert_eq!(
        a.satz(),
        "Das Preset „kerberos-grund“ gehört nicht zu Charon."
    );
}

/// Die Spursaat ist `splitmix32(fnv1a(kennung) ^ rollenindex)`, nie 0, dieselbe Formel
/// wie `bausteine::spursaat` im Klangkern. Die Sollwerte sind unabhängig gerechnet;
/// weicht eine Konstante ab, fällt der Test.
#[test]
fn die_spursaat_ist_die_des_klangkerns() {
    assert_eq!(spursaat("geraet:4f2a9c1e", 0), 0xca93_b6bf);
    assert_eq!(spursaat("geraet:4f2a9c1e", 9), 0xdcc4_8bb7);
    assert_eq!(spursaat("geraet:4f2a9c1e", 10), 0x0de1_98d7);
    let mut p = sequenzerprojekt("saat");
    let e = ok(
        &mut p,
        json!({"tat":"geraetAnlegen","art":"analogdrums","besitzer":"global"}),
    );
    let b = lesen(&p).unwrap().unwrap();
    let hat_offen = e.felder["spuren"][9]["id"].as_str().unwrap();
    assert_eq!(
        saat_der_spur(&b, &ObjectId(hat_offen.into())),
        Some(("geraet:4f2a9c1e".into(), 0xdcc4_8bb7)),
        "Hat offen ist Rolle 9 des Kerberos"
    );
    assert_eq!(
        saat_der_spur(&b, &p.tracks[0].id),
        None,
        "eine alte Spur hat keine"
    );
}

#[test]
fn eine_verwaiste_rolle_setzt_den_rest_und_sagt_es() {
    let mut p = sequenzerprojekt("geraet-verwaist");
    let id = geraet_id(&ok(
        &mut p,
        json!({"tat":"geraetAnlegen","art":"analogdrums"}),
    ));
    // Die Snare-Spur trägt von Hand einen anderen Klang.
    let snare = format!("{id}:snare");
    match &mut p
        .tracks
        .iter_mut()
        .find(|t| t.id.0 == snare)
        .expect("Snare")
        .content
    {
        TrackContent::Instrument { instrument } => instrument.name = "kick".into(),
        _ => panic!("Instrument"),
    }
    let e = ok(
        &mut p,
        json!({"tat":"geraetWerte","geraet":id,
            "werte":{"snare":{"snare.snappy":0.85},"kick":{"kick.tuneHz":61}}}),
    );
    assert_eq!(param(&p, &format!("{id}:kick"), "kick.tuneHz"), 61.0);
    let hinweise = e.felder["hinweise"].as_array().expect("Hinweise");
    assert!(
        hinweise.iter().any(|h| h
            .as_str()
            .is_some_and(|s| s.contains("nicht mehr den Klang"))),
        "{hinweise:?}"
    );
    let a = absage(
        &mut p,
        json!({"tat":"geraetWerte","geraet":id,"werte":{"snare":{"snare.snappy":0.5}}}),
    );
    assert!(a.satz().contains("nicht mehr den Klang"), "{}", a.satz());
}

/// Loslassen hält den Handwert: `geraetWerte` mit `fahrtenAus` setzt den Wert und schaltet die Bahn des gezogenen
/// Reglers im selben Schritt aus — Rückgängig bringt beides bytegleich zurück, Punkte und Modus bleiben. Eine
/// Pegelbahn geht mit `pegelDb` aus. Kontrollen: ohne `fahrtenAus` bleibt die Bahn an; die Bahn eines anderen
/// Reglers ist eine Absage (Dokument unberührt); eine unbekannte Kennung bleibt still übrig.
#[test]
fn fahrt_aus_geht_mit_dem_wert_in_einem_schritt() {
    let mut p = sequenzerprojekt("geraet-fahrt-aus");
    let id = geraet_id(&ok(&mut p, json!({"tat":"geraetAnlegen","art":"acidbass"})));
    let bass = format!("{id}:bass");
    let muster = p.patterns[0].id.clone();
    let bahn = |bid: &str, parameter: &str, werte: &[f64]| crate::projekt::AutomationLane {
        id: ObjectId(bid.into()),
        target_id: ObjectId(bass.clone()),
        effect_id: None,
        parameter: parameter.into(),
        enabled: true,
        mode: crate::projekt::AutomationMode::Read,
        points: werte
            .iter()
            .enumerate()
            .map(|(i, &value)| crate::projekt::AutomationPoint {
                id: ObjectId(format!("{bid}:{i}")),
                at: crate::projekt::MusicalTime::ticks(i as i64 * 960),
                value,
                curve: "linear".into(),
            })
            .collect(),
        rhythmus: None,
    };
    let bahnen = vec![
        bahn("probe:filter", "filter.baseHz", &[300.0, 332.0, 280.0]),
        bahn("probe:pegel", "linearGain", &[0.2, 0.1]),
        bahn("probe:reso", "filter.resonance", &[0.3, 0.6]),
    ];
    let m = p
        .patterns
        .iter_mut()
        .find(|m| m.id == muster)
        .expect("Muster");
    m.automation_ids.extend(bahnen.iter().map(|b| b.id.clone()));
    p.automation.extend(bahnen);
    p.validate().expect("gueltig mit Bahnen");
    let an = |p: &Project, bid: &str| {
        p.automation
            .iter()
            .find(|b| b.id.0 == bid)
            .expect("Bahn")
            .enabled
    };
    // Kontrolle: ohne `fahrtenAus` bleibt die Bahn an.
    ok(
        &mut p,
        json!({"tat":"geraetWerte","geraet":id,"werte":{"bass":{"filter.baseHz":60}}}),
    );
    assert!(an(&p, "probe:filter"));
    let vorher = p.clone();
    let e = ok(
        &mut p,
        json!({"tat":"geraetWerte","geraet":id,"werte":{"bass":{"filter.baseHz":47}},
            "fahrtenAus":["probe:filter","probe:weg"]}),
    );
    assert_eq!(param(&p, &bass, "filter.baseHz"), 47.0);
    assert!(!an(&p, "probe:filter"), "die Fahrt des Reglers ist aus");
    assert!(
        an(&p, "probe:pegel") && an(&p, "probe:reso"),
        "andere Bahnen bleiben an"
    );
    assert_eq!(e.felder["fahrtenAus"], json!(["probe:filter"]));
    assert!(e.satz.ends_with("· Fahrt aus"), "{}", e.satz);
    let bahn_nachher = p
        .automation
        .iter()
        .find(|b| b.id.0 == "probe:filter")
        .unwrap();
    assert_eq!(bahn_nachher.points.len(), 3, "die Punkte bleiben");
    hin_und_zurueck(&vorher, &p);
    // Der Pegel nimmt seine Pegelbahn mit.
    let e = ok(
        &mut p,
        json!({"tat":"geraetWerte","geraet":id,"pegelDb":{"bass":-12},"fahrtenAus":["probe:pegel"]}),
    );
    assert!(!an(&p, "probe:pegel"));
    assert_eq!(e.felder["fahrtenAus"], json!(["probe:pegel"]));
    // Kontrolle: die Bahn eines anderen Reglers.
    let a = absage(
        &mut p,
        json!({"tat":"geraetWerte","geraet":id,"werte":{"bass":{"filter.baseHz":50}},"fahrtenAus":["probe:reso"]}),
    );
    assert!(a.satz().contains("probe:reso"), "{}", a.satz());
    // Schon aus: kein zweites Mal genannt.
    let e = ok(
        &mut p,
        json!({"tat":"geraetWerte","geraet":id,"werte":{"bass":{"filter.baseHz":52}},"fahrtenAus":["probe:filter"]}),
    );
    assert!(e.felder.get("fahrtenAus").is_none());
}

/// Ein mitgeschicktes `muster` legt keinen Klang je Muster an. Kontrollen: ohne `fahrtenAn` bleibt die Bahn aus; eine
/// Bahn, die schon an ist, ist eine Absage (kein leerer Schritt); `fahrtenAn` neben Werten, eine leere Liste und die Bahn
/// einer fremden Spur ebenso — das Dokument bleibt dabei unberührt.
#[test]
fn fahrt_an_schaltet_die_bahn_ohne_wert_wieder_ein() {
    let mut p = sequenzerprojekt("geraet-fahrt-an");
    let id = geraet_id(&ok(&mut p, json!({"tat":"geraetAnlegen","art":"acidbass"})));
    let bass = format!("{id}:bass");
    let fremd = p.tracks[0].id.0.clone();
    let muster = p.patterns[0].id.clone();
    let bahn =
        |bid: &str, ziel: &str, parameter: &str, werte: &[f64]| crate::projekt::AutomationLane {
            id: ObjectId(bid.into()),
            target_id: ObjectId(ziel.into()),
            effect_id: None,
            parameter: parameter.into(),
            enabled: true,
            mode: crate::projekt::AutomationMode::Read,
            points: werte
                .iter()
                .enumerate()
                .map(|(i, &value)| crate::projekt::AutomationPoint {
                    id: ObjectId(format!("{bid}:{i}")),
                    at: crate::projekt::MusicalTime::ticks(i as i64 * 960),
                    value,
                    curve: "linear".into(),
                })
                .collect(),
            rhythmus: None,
        };
    let bahnen = vec![
        bahn(
            "probe-b:filter",
            &bass,
            "filter.baseHz",
            &[300.0, 332.0, 280.0],
        ),
        bahn("probe-b:pegel", &bass, "linearGain", &[0.2, 0.1]),
        bahn("probe:fremd", &fremd, "filter.baseHz", &[300.0, 320.0]),
    ];
    let m = p
        .patterns
        .iter_mut()
        .find(|m| m.id == muster)
        .expect("Muster");
    m.automation_ids.extend(bahnen.iter().map(|b| b.id.clone()));
    p.automation.extend(bahnen);
    p.validate().expect("gueltig mit Bahnen");
    let an = |p: &Project, bid: &str| {
        p.automation
            .iter()
            .find(|b| b.id.0 == bid)
            .expect("Bahn")
            .enabled
    };
    // Loslassen hält den Handwert: Wert und Bahn aus, je in einem Schritt.
    ok(
        &mut p,
        json!({"tat":"geraetWerte","geraet":id,"werte":{"bass":{"filter.baseHz":47}},"fahrtenAus":["probe-b:filter"]}),
    );
    ok(
        &mut p,
        json!({"tat":"geraetWerte","geraet":id,"pegelDb":{"bass":-12},"fahrtenAus":["probe-b:pegel"]}),
    );
    // Kontrolle: Eine gewöhnliche Werte-Tat schaltet nichts wieder ein.
    ok(
        &mut p,
        json!({"tat":"geraetWerte","geraet":id,"werte":{"bass":{"filter.baseHz":48}}}),
    );
    assert!(!an(&p, "probe-b:filter") && !an(&p, "probe-b:pegel"));

    let vorher = p.clone();
    let e = ok(
        &mut p,
        json!({"tat":"geraetWerte","geraet":id,"muster":muster.0,"fahrtenAn":["probe-b:filter","probe-b:weg"]}),
    );
    assert!(an(&p, "probe-b:filter"), "die Fahrt ist wieder an");
    assert!(!an(&p, "probe-b:pegel"), "die Pegelbahn bleibt aus");
    assert_eq!(
        param(&p, &bass, "filter.baseHz"),
        48.0,
        "der Wert der Hand bleibt"
    );
    assert_eq!(e.felder["fahrtenAn"], json!(["probe-b:filter"]));
    assert!(e.satz.ends_with("wieder an"), "{}", e.satz);
    assert!(
        !musterklang::aktiv(&p),
        "ein muster legt keinen Klang je Muster an"
    );
    let mut nur_schalter = p.clone();
    nur_schalter
        .automation
        .iter_mut()
        .filter(|b| b.id.0 == "probe-b:filter")
        .for_each(|b| b.enabled = false);
    assert_eq!(inhalt(&nur_schalter), inhalt(&vorher), "kein Wert geändert");
    hin_und_zurueck(&vorher, &p);

    // Die Pegelbahn ebenso; der Pegel bleibt.
    let e = ok(
        &mut p,
        json!({"tat":"geraetWerte","geraet":id,"fahrtenAn":["probe-b:pegel"]}),
    );
    assert!(an(&p, "probe-b:pegel"));
    assert_eq!(e.felder["fahrtenAn"], json!(["probe-b:pegel"]));
    assert_eq!(spur(&p, &bass).channel.gain_db, -12.0, "der Pegel bleibt");

    // GEGENPROBEN.
    let a = absage(
        &mut p,
        json!({"tat":"geraetWerte","geraet":id,"fahrtenAn":["probe-b:filter"]}),
    );
    assert!(
        matches!(a, Absage::Nicht(_)) && a.satz().contains("schon an"),
        "{a:?}"
    );
    let a = absage(
        &mut p,
        json!({"tat":"geraetWerte","geraet":id,"werte":{"bass":{"filter.baseHz":50}},"fahrtenAn":["probe-b:filter"]}),
    );
    assert!(matches!(a, Absage::Form(_)), "{a:?}");
    let a = absage(
        &mut p,
        json!({"tat":"geraetWerte","geraet":id,"fahrtenAn":[]}),
    );
    assert!(matches!(a, Absage::Form(_)), "{a:?}");
    p.automation
        .iter_mut()
        .filter(|b| b.id.0 == "probe:fremd")
        .for_each(|b| b.enabled = false);
    let a = absage(
        &mut p,
        json!({"tat":"geraetWerte","geraet":id,"fahrtenAn":["probe:fremd"]}),
    );
    assert!(a.satz().contains("probe:fremd"), "{}", a.satz());
}

/// Das breite Pad: Eine Tat legt Makaria mit seinem Werkspreset an, dahinter in der seriellen Effektfolge die Bewegung
/// als Chorus II und den Send in den Clubhall; das Dokument ist gültig, hin und zurück ist ein Schritt. Kontrollen:
/// Ohne Vorlage trägt Makaria weder Effekt noch Send; ein eigenes Preset gilt vor dem der Vorlage; Charon bekommt sie
/// nicht.
#[test]
fn das_breite_pad_legt_elysion_mit_chorus_und_raum_in_einer_tat_an() {
    let vorher = sequenzerprojekt("geraet-breites-pad");
    let mut p = vorher.clone();
    let e = ok(
        &mut p,
        json!({"tat":"geraetAnlegen","art":"supersaw","vorlage":"breitespad"}),
    );
    let id = geraet_id(&e);
    let saw = format!("{id}:saw");
    assert_eq!(e.felder["geraet"]["name"], "Breites Pad");
    assert_eq!(e.felder["vorlage"], "breitespad");
    assert!(e.satz.contains("Chorus II"), "{}", e.satz);
    let b = lesen(&p).unwrap().unwrap();
    let herkunft = b.liste[0].preset.as_ref().expect("Preset");
    assert_eq!(herkunft.kennung, "elysion-breites-pad");
    assert!(!herkunft.geaendert, "das Preset klingt, wie es gebaut ist");
    let effekte = &spur(&p, &saw).channel.effects;
    assert_eq!(effekte.len(), 1);
    let bewegung = &effekte[0];
    assert_eq!(bewegung.kind, EffectKind::Movement);
    assert_eq!(bewegung.id.0, format!("{saw}:bewegung"));
    assert_eq!(bewegung.mix, 0.45);
    let werte = crate::projekt::effekt_parameter::bewegung_parameter(bewegung).unwrap();
    assert_eq!(
        (werte.stages, werte.rate_hz, werte.rate_beats),
        (2, 0.863, 0.0)
    );
    let mix = p
        .global_sequencer
        .as_ref()
        .unwrap()
        .state
        .mix
        .as_ref()
        .expect("Mix");
    let send = &mix.spuren[&saw];
    assert_eq!((send.raum, send.delay), (0.2, 0.0));
    assert_eq!(
        spur(&p, &saw).channel.effect_send,
        0.0,
        "nur ein Raum, nicht zwei"
    );
    assert_eq!(mix.regler["hp.hz"], 300.0);
    assert!(
        !mix.regler.contains_key("delay.timeBeats"),
        "das Taktdelay benutzt das Pad nicht"
    );
    p.validate().expect("gültiges Dokument");
    hin_und_zurueck(&vorher, &p);
    // Kontrollen.
    let mut ohne = vorher.clone();
    let e = ok(&mut ohne, json!({"tat":"geraetAnlegen","art":"supersaw"}));
    let saw_ohne = format!("{}:saw", geraet_id(&e));
    assert!(spur(&ohne, &saw_ohne).channel.effects.is_empty());
    assert!(ohne.global_sequencer.as_ref().unwrap().state.mix.is_none());
    let mut stab = vorher.clone();
    let e = ok(
        &mut stab,
        json!({"tat":"geraetAnlegen","art":"supersaw","vorlage":"breitespad","preset":"elysion-stab"}),
    );
    assert_eq!(e.felder["geraet"]["preset"]["kennung"], "elysion-stab");
    let a = absage(
        &mut p,
        json!({"tat":"geraetAnlegen","art":"acidbass","vorlage":"breitespad"}),
    );
    assert!(a.satz().contains("gehört zu Makaria"), "{}", a.satz());
}

/// Die Gitarrenwand: Eine Tat legt Tisiphone „Wand“ an, dahinter den Verzerrer mit Tief- und Höhenschnitt und den
/// Ausgang, der seinen Lautheitszuwachs zurücknimmt; das Preset gilt als unverändert, sein Raum kommt mit, das Dokument
/// ist gültig, hin und zurück ist ein Schritt. Kontrollen: Ohne Vorlage trägt Tisiphone keinen Effekt; ein eigenes
/// Preset gilt vor dem der Vorlage; Makaria bekommt sie nicht.
#[test]
fn die_gitarrenwand_legt_tisiphone_mit_verzerrer_und_ausgang_in_einer_tat_an() {
    let vorher = sequenzerprojekt("geraet-gitarrenwand");
    let mut p = vorher.clone();
    let e = ok(
        &mut p,
        json!({"tat":"geraetAnlegen","art":"guitar","vorlage":"gitarrenwand"}),
    );
    let gitarre = format!("{}:guitar", geraet_id(&e));
    assert_eq!(e.felder["geraet"]["name"], "Gitarrenwand");
    assert_eq!(e.felder["vorlage"], "gitarrenwand");
    let b = lesen(&p).unwrap().unwrap();
    let herkunft = b.liste[0].preset.as_ref().expect("Preset");
    assert_eq!(herkunft.kennung, "tisiphone-wand");
    assert!(!herkunft.geaendert, "das Preset selbst bleibt unverändert");
    let kanal = &spur(&p, &gitarre).channel;
    let arten: Vec<_> = kanal.effects.iter().map(|e| e.kind).collect();
    assert_eq!(
        arten,
        [EffectKind::DistortionChain, EffectKind::Compressor],
        "erst verzerren, dann den Pegel zurücknehmen"
    );
    assert_eq!(kanal.effects[0].parameters["toneHz"], 5_000.0);
    assert_eq!(kanal.effects[1].parameters["ratio"], 1.0);
    assert_eq!(kanal.effects[1].parameters["makeupDb"], -8.5);
    assert_eq!(
        Some(kanal.effect_send),
        katalog::preset_raum("tisiphone-wand"),
        "der Raum kommt aus dem Preset"
    );
    p.validate().expect("gültiges Dokument");
    hin_und_zurueck(&vorher, &p);
    // Kontrollen.
    let mut ohne = vorher.clone();
    let e = ok(&mut ohne, json!({"tat":"geraetAnlegen","art":"guitar"}));
    let gitarre = format!("{}:guitar", geraet_id(&e));
    assert!(spur(&ohne, &gitarre).channel.effects.is_empty());
    let mut lead = vorher.clone();
    let e = ok(
        &mut lead,
        json!({"tat":"geraetAnlegen","art":"guitar","vorlage":"gitarrenwand","preset":"tisiphone-lead"}),
    );
    assert_eq!(e.felder["geraet"]["preset"]["kennung"], "tisiphone-lead");
    let a = absage(
        &mut p,
        json!({"tat":"geraetAnlegen","art":"supersaw","vorlage":"gitarrenwand"}),
    );
    assert!(a.satz().contains("gehört zu Tisiphone"), "{}", a.satz());
}

/// Der Raum beim Presetwechsel: Ein neu angelegtes Gerät folgt dem Raum seiner Presets, auch zurück auf 0; von Hand
/// Gestelltes bleibt bei Lethe stehen. Ein Gerät aus einem älteren Stück (ohne Vermerk) behält seinen Send.
#[test]
fn der_raum_folgt_dem_preset_nur_wo_er_darf() {
    let mut p = sequenzerprojekt("geraet-raum");
    let e = ok(
        &mut p,
        json!({"tat":"geraetAnlegen","art":"monosynth","preset":"lethe-bass"}),
    );
    let id = geraet_id(&e);
    let synth = format!("{id}:synth");
    let wahl =
        |k: &str| json!({"tat":"geraetPreset","geraet":id.clone(),"quelle":"werk","kennung":k});
    let send = |p: &Project| spur(p, &synth).channel.effect_send;
    let lead = katalog::preset_raum("lethe-lead").expect("ein Lead bringt Raum mit");
    let pluck = katalog::preset_raum("lethe-zupf").unwrap();
    assert!(lead > 0.0 && lead != pluck, "Kontrolle");
    assert_eq!(send(&p), 0.0);
    let e = ok(&mut p, wahl("lethe-lead"));
    assert_eq!((send(&p), &e.felder["send"]["synth"]), (lead, &json!(lead)));
    ok(&mut p, wahl("lethe-bass"));
    assert_eq!(send(&p), 0.0, "ein Bass ohne Raum nimmt ihn wieder weg");
    // Von Hand gestellt: bleibt.
    let hand = |p: &mut Project, x: f64| {
        let t = p.tracks.iter_mut().find(|t| t.id.0 == synth).unwrap();
        t.channel.effect_send = x;
    };
    hand(&mut p, 0.7);
    let e = ok(&mut p, wahl("lethe-zupf"));
    assert_eq!((send(&p), e.felder.get("send")), (0.7, None));
    // Ein älteres Stück: Der Vermerk fehlt, der Send steht auf 0 und bleibt.
    let mut alt = p.clone();
    hand(&mut alt, 0.0);
    let mut b = lesen(&alt).unwrap().unwrap();
    assert_eq!(b.liste[0].rest.remove("raumFolgt"), Some(json!(true)));
    schreiben(&mut alt, &b).unwrap();
    ok(&mut alt, wahl("lethe-bass"));
    ok(&mut alt, wahl("lethe-lead"));
    assert_eq!(send(&alt), 0.0, "die fertige Mischung bleibt");
}

/// Die Säurespur: Eine Tat legt Charon im Club-Kern ohne eigenen Drive an, dahinter in seiner seriellen
/// Effektfolge den Verzerrer mit dem Rezept „Knurrend“, dazu die Sends in Clubhall und Taktdelay und die Busregler
/// (Taktdelay 3/16, Hochpass im Rücklauf 300 Hz), wo das Projekt keine trägt. Hin und zurück ist ein Schritt, und das
/// Gerät geht samt Spur wieder heraus (ihr Mixeintrag geht mit). Kontrollen: Ohne Vorlage trägt Charon weder
/// Effekt noch Send und behält den Drive seines Presets; ein gesetztes Taktdelay bleibt stehen und wird genannt; eine
/// fremde Art, eine unbekannte und eine falsch geformte Vorlage werden abgesagt.
#[test]
fn die_saeurespur_legt_charon_mit_verzerrer_und_sends_in_einer_tat_an() {
    use crate::projekt::seqmix::SeqMix;
    let vorher = sequenzerprojekt("geraet-saeurespur");
    assert!(
        vorher
            .global_sequencer
            .as_ref()
            .unwrap()
            .state
            .mix
            .is_none(),
        "das Ausgangsprojekt hat keinen Mix"
    );
    let mut p = vorher.clone();
    let e = ok(
        &mut p,
        json!({"tat":"geraetAnlegen","art":"acidbass","vorlage":"saeurespur"}),
    );
    let id = geraet_id(&e);
    let bass = format!("{id}:bass");
    assert_eq!(e.felder["geraet"]["name"], "Säurespur");
    assert_eq!(e.felder["vorlage"], "saeurespur");
    assert!(
        e.satz.starts_with("Säurespur eingesetzt (1 Spur"),
        "{}",
        e.satz
    );
    assert_eq!(param(&p, &bass, "acid.driveDb"), 0.0);
    assert_eq!(param(&p, &bass, "acid.kern"), 1.0);
    assert_eq!(param(&p, &bass, "filter.baseHz"), 615.6, "Club Mitte");
    let effekte = &spur(&p, &bass).channel.effects;
    assert_eq!(effekte.len(), 1);
    let kette = &effekte[0];
    assert_eq!(kette.kind, EffectKind::DistortionChain);
    assert_eq!(kette.id.0, format!("{bass}:verzerrer"));
    assert_eq!(kette.mix, 0.6);
    for (name, wert) in [
        ("distortionDb", 33.0),
        ("hardness", 0.6),
        ("toneHz", 4_500.0),
        ("splitHz", 150.0),
        ("bodyDb", 0.0),
    ] {
        assert_eq!(kette.parameters[name], json!(wert), "{name}");
    }
    assert_eq!(
        e.felder["spuren"][0]["channel"]["effects"][0]["kind"], "distortionChain",
        "die Quittung zeigt die Spur mit ihrer Kette"
    );
    let mix = p
        .global_sequencer
        .as_ref()
        .unwrap()
        .state
        .mix
        .as_ref()
        .expect("Mix");
    let send = &mix.spuren[&bass];
    assert_eq!((send.raum, send.delay, send.duck_db), (0.1, 0.2, 0.0));
    assert_eq!(mix.regler["delay.timeBeats"], 0.75);
    assert_eq!(mix.regler["hp.hz"], 300.0);
    let hinweise = e.felder["hinweise"].to_string();
    assert!(hinweise.contains("Hochpass im Rücklauf"), "{hinweise}");
    let b = lesen(&p).unwrap().unwrap();
    let herkunft = b.liste[0].preset.as_ref().expect("Preset");
    assert_eq!(herkunft.kennung, "charon-club-mitte");
    assert!(
        herkunft.geaendert,
        "Drive 0 statt 4 dB: nicht mehr genau das Preset"
    );
    hin_und_zurueck(&vorher, &p);
    // Samt Spur entfernt: der Sendeintrag geht mit (sonst wiese die Prüfung die Tat ab).
    let mut weg = p.clone();
    ok(
        &mut weg,
        json!({"tat":"geraetEntfernen","geraet":id,"spurenBehalten":false}),
    );
    let mix_weg = weg.global_sequencer.as_ref().unwrap().state.mix.as_ref();
    assert!(mix_weg.is_some_and(|m| !m.spuren.contains_key(&bass)));
    // Kontrolle: ohne Vorlage keine Kette, kein Send, Drive des Presets.
    let mut ohne = vorher.clone();
    let e = ok(&mut ohne, json!({"tat":"geraetAnlegen","art":"acidbass"}));
    let bass_ohne = format!("{}:bass", geraet_id(&e));
    assert!(spur(&ohne, &bass_ohne).channel.effects.is_empty());
    assert_eq!(param(&ohne, &bass_ohne, "acid.driveDb"), 4.0);
    assert!(ohne.global_sequencer.as_ref().unwrap().state.mix.is_none());
    assert_eq!(e.felder["geraet"]["name"], "Charon");
    // Kontrolle: Ein gesetztes Taktdelay bleibt, der freie Hochpass kommt; der zweite heisst „Säurespur 2“.
    let mut gesetzt = p.clone();
    gesetzt.global_sequencer.as_mut().unwrap().state.mix = Some(SeqMix {
        regler: std::collections::BTreeMap::from([("delay.timeBeats".to_string(), 0.5)]),
        ..SeqMix::default()
    });
    let e = ok(
        &mut gesetzt,
        json!({"tat":"geraetAnlegen","art":"acidbass","vorlage":"saeurespur"}),
    );
    assert_eq!(e.felder["geraet"]["name"], "Säurespur 2");
    let regler = &gesetzt
        .global_sequencer
        .as_ref()
        .unwrap()
        .state
        .mix
        .as_ref()
        .unwrap()
        .regler;
    assert_eq!((regler["delay.timeBeats"], regler["hp.hz"]), (0.5, 300.0));
    assert!(
        e.felder["hinweise"]
            .to_string()
            .contains("Taktdelay steht schon"),
        "{}",
        e.felder["hinweise"]
    );
    // Absagen: fremde Art, unbekannte Vorlage, falsche Form.
    let a = absage(
        &mut p,
        json!({"tat":"geraetAnlegen","art":"analogdrums","vorlage":"saeurespur"}),
    );
    assert!(a.satz().contains("gehört zu Charon"), "{}", a.satz());
    let a = absage(
        &mut p,
        json!({"tat":"geraetAnlegen","art":"acidbass","vorlage":"gibtsnicht"}),
    );
    assert!(a.satz().contains("saeurespur"), "{}", a.satz());
    assert!(matches!(
        absage(
            &mut p,
            json!({"tat":"geraetAnlegen","art":"acidbass","vorlage":3})
        ),
        Absage::Form(_)
    ));
}

// ── Eine einzelne Spur

/// Eine Pegelfahrt auf `spur`, die dem Muster `muster` gehört.
fn fahrt_anlegen(p: &mut Project, muster: &ObjectId, spur: &str, bid: &str) {
    let punkt = |i: i64, value: f64| crate::projekt::AutomationPoint {
        id: ObjectId(format!("{bid}:{i}")),
        at: crate::projekt::MusicalTime::ticks(i * 960),
        value,
        curve: "linear".into(),
    };
    p.automation.push(crate::projekt::AutomationLane {
        id: ObjectId(bid.into()),
        target_id: ObjectId(spur.into()),
        effect_id: None,
        parameter: "linearGain".into(),
        enabled: true,
        mode: crate::projekt::AutomationMode::Read,
        points: vec![punkt(0, 0.2), punkt(1, 0.1)],
        rhythmus: None,
    });
    let m = p.patterns.iter_mut().find(|m| &m.id == muster).unwrap();
    m.automation_ids.push(ObjectId(bid.into()));
}

fn globale_spuren(p: &Project) -> Vec<String> {
    let g = p.global_sequencer.as_ref().expect("globaler Sequenzer");
    g.track_ids.iter().map(|id| id.0.clone()).collect()
}

/// Eine Spur aus der Mitte geht ganz: samt Noten, Fahrt, Torquelle, Schwunganteil und Pausen. Die übrigen bleiben in
/// ihrer Reihenfolge, und ein Schritt zurück stellt alles Byte für Byte wieder her.
#[test]
fn eine_spur_aus_der_mitte_geht_samt_allem_was_auf_sie_zeigt() {
    let mut p = sequenzerprojekt("spur-entfernen");
    let spuren = globale_spuren(&p);
    let (weg, bleibt) = (spuren[1].clone(), spuren[2].clone());
    let muster = p.global_sequencer.as_ref().unwrap().state.pattern_ids[0].clone();
    fahrt_anlegen(&mut p, &muster, &weg, "f:weg");
    fahrt_anlegen(&mut p, &muster, &bleibt, "f:bleibt");
    // Auf der Nachbarspur hört ein Takttor auf den Anschlag der Spur.
    let mut parameter =
        crate::projekt::effekt_parameter::default_effekt_parameter(EffectKind::Gate);
    parameter.insert("sourceTrackId".into(), json!(weg));
    let nachbar = p.tracks.iter_mut().find(|t| t.id.0 == bleibt).unwrap();
    nachbar.channel.effects.push(Effect {
        id: ObjectId("fx:tor".into()),
        kind: EffectKind::Gate,
        enabled: true,
        bypassed: false,
        mix: 1.0,
        beats: 1.0,
        length: 0.5,
        damping: 0.5,
        parameters: parameter,
    });
    let stand = &mut p.global_sequencer.as_mut().unwrap().state;
    stand.groove.shuffle = Some(crate::projekt::Shuffle {
        on: true,
        amount: 0.6,
        grid: crate::projekt::ShuffleGrid::Sixteenth,
        tracks: [(weg.clone(), 0.5), (bleibt.clone(), 0.25)]
            .into_iter()
            .collect(),
    });
    let mut glied = crate::projekt::PatternRepeat::new(muster.clone(), 2);
    glied.pauses.push(crate::projekt::ChainPause {
        track_ids: vec![ObjectId(weg.clone())],
        from: crate::projekt::MusicalTime::ZERO,
        to: crate::projekt::MusicalTime::ticks(960),
    });
    stand.chain = vec![glied];
    p.validate().expect("gueltig mit allen Verweisen");
    let noten = |p: &Project, id: &str| {
        p.patterns
            .iter()
            .map(|m| m.notes.iter().filter(|n| n.track_id.0 == id).count())
            .sum::<usize>()
    };
    let (noten_weg, noten_bleibt) = (noten(&p, &weg), noten(&p, &bleibt));
    assert!(noten_weg > 0 && noten_bleibt > 0, "beide Spuren spielen");
    let vorher = p.clone();

    let e = ok(&mut p, json!({"tat":"seqSpurEntfernen","spur":weg}));
    assert_eq!(e.felder["noten"], json!(noten_weg));
    assert_eq!(e.felder["fahrten"], json!(1));
    assert!(e.satz.ends_with("1 Fahrt)"), "{}", e.satz);
    let mut erwartet = spuren.clone();
    erwartet.remove(1);
    assert_eq!(globale_spuren(&p), erwartet, "die übrigen rücken auf");
    assert_eq!(noten(&p, &weg), 0);
    assert_eq!(noten(&p, &bleibt), noten_bleibt);
    assert!(
        !bytes(&p).contains(&format!("\"{weg}\"")),
        "nichts im Dokument nennt die Spur noch"
    );
    assert_eq!(p.automation.len(), 1, "die fremde Fahrt bleibt");
    let g = &p.global_sequencer.as_ref().unwrap().state;
    assert_eq!(g.groove.shuffle.as_ref().unwrap().tracks.len(), 1);
    assert!(
        g.chain[0].pauses.is_empty(),
        "eine Pause ohne Spur geht mit"
    );
    hin_und_zurueck(&vorher, &p);
}

#[test]
fn umbenennen_ist_ein_schritt_und_prueft_den_namen() {
    let mut p = sequenzerprojekt("spur-umbenennen");
    let id = globale_spuren(&p)[2].clone();
    let alt = spur(&p, &id).name.clone();
    let vorher = p.clone();
    let e = ok(
        &mut p,
        json!({"tat":"seqSpurUmbenennen","spur":id,"name":"  Offbeat  "}),
    );
    assert_eq!(spur(&p, &id).name, "Offbeat");
    assert_eq!(e.satz, format!("Spur umbenannt: {alt} → Offbeat"));
    hin_und_zurueck(&vorher, &p);
    for name in ["", "   ", "Zeile\nzwei", &"x".repeat(NAME_MAX + 1)] {
        let a = absage(
            &mut p,
            json!({"tat":"seqSpurUmbenennen","spur":id,"name":name}),
        );
        assert!(a.satz().starts_with("Ein Spurname"), "{}", a.satz());
    }
    assert!(matches!(
        absage(&mut p, json!({"tat":"seqSpurUmbenennen","spur":id})),
        Absage::Form(_)
    ));
}

/// Eine Gerätespur geht mit ihrem Gerät, die letzte Spur bleibt, eine unbekannte ist eine Absage.
#[test]
fn geraetespur_letzte_und_fremde_spur_bleiben() {
    let mut p = sequenzerprojekt("spur-bleibt");
    let id = geraet_id(&ok(&mut p, json!({"tat":"geraetAnlegen","art":"acidbass"})));
    for tat in ["seqSpurEntfernen", "seqSpurUmbenennen"] {
        let a = absage(
            &mut p,
            json!({"tat":tat,"spur":format!("{id}:bass"),"name":"x"}),
        );
        assert!(a.satz().contains("gehört zu Charon"), "{}", a.satz());
        let a = absage(&mut p, json!({"tat":tat,"spur":"spur:weg","name":"x"}));
        assert!(a.satz().contains("nicht mehr"), "{}", a.satz());
    }
    ok(
        &mut p,
        json!({"tat":"geraetEntfernen","geraet":id,"spurenBehalten":false}),
    );
    for id in &globale_spuren(&p)[1..] {
        ok(&mut p, json!({"tat":"seqSpurEntfernen","spur":id}));
    }
    let letzte = globale_spuren(&p);
    assert_eq!(letzte.len(), 1);
    let a = absage(&mut p, json!({"tat":"seqSpurEntfernen","spur":letzte[0]}));
    assert!(a.satz().contains("letzte im Studio"), "{}", a.satz());
}

/// Ein Gerät mit gefahrenen Reglern lässt sich samt Spuren entfernen: Die Fahrten gehen mit, und ein Schritt zurück
/// bringt beides wieder.
#[test]
fn ein_geraet_geht_samt_seinen_fahrten() {
    let mut p = sequenzerprojekt("geraet-mit-fahrt");
    let id = geraet_id(&ok(&mut p, json!({"tat":"geraetAnlegen","art":"acidbass"})));
    let muster = p.global_sequencer.as_ref().unwrap().state.pattern_ids[0].clone();
    fahrt_anlegen(&mut p, &muster, &format!("{id}:bass"), "f:bass");
    p.validate().expect("gueltig mit Fahrt");
    let vorher = p.clone();
    let e = ok(
        &mut p,
        json!({"tat":"geraetEntfernen","geraet":id,"spurenBehalten":false}),
    );
    assert_eq!(e.felder["fahrten"], json!(1));
    assert!(p.automation.is_empty());
    assert!(p.patterns.iter().all(|m| m.automation_ids.is_empty()));
    hin_und_zurueck(&vorher, &p);
}

/// Jede Rolle bekommt beim Anlegen ihre Weite, in derselben Tat; Lethe geht nur mit einem Melodieklang auf. Kontrollen: Ein
/// Gerät mit eigenem Stereobild und ein Bass bekommen nichts, und der Weg zurück lässt keinen Rest.
#[test]
fn neue_trommeln_stehen_offen_und_die_kick_in_der_mitte() {
    let vorher = sequenzerprojekt("geraet-weite");
    let weiten = |wunsch: Value| {
        let mut p = vorher.clone();
        let e = ok(&mut p, wunsch);
        hin_und_zurueck(&vorher, &p);
        let id = format!("{}:", geraet_id(&e));
        let mix = p.global_sequencer.as_ref().unwrap().state.mix.clone();
        mix.unwrap_or_default()
            .spuren
            .into_iter()
            .map(|(spur, zug)| (spur.trim_start_matches(&id).to_string(), zug.weite))
            .collect::<std::collections::BTreeMap<String, f64>>()
    };
    let trommeln = weiten(json!({"tat":"geraetAnlegen","art":"clubdrums"}));
    for (rolle, weite) in [
        ("hatClosed", 0.4),
        ("hatOpen", 0.55),
        ("clap", 0.55),
        ("ride", 0.65),
        ("snare", 0.2),
    ] {
        assert_eq!(trommeln[rolle], weite, "{rolle}");
    }
    assert!(!trommeln.contains_key("kick") && !trommeln.contains_key("rumble"));
    let lethe =
        |preset: &str| weiten(json!({"tat":"geraetAnlegen","art":"monosynth","preset":preset}));
    assert_eq!(lethe("lethe-lead")["synth"], 0.5);
    assert!(lethe("lethe-rollend-fest").is_empty());
    for art in ["supersaw", "acidbass"] {
        assert!(
            weiten(json!({"tat":"geraetAnlegen","art":art})).is_empty(),
            "{art}"
        );
    }
}
