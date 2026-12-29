use super::*;
use crate::projekt::{ClipContent, SourceOrigin, TrackContent, migration};
use serde_json::json;

fn projekt(pfad: &Path) -> Project {
    migration::migrate(&json!({
        "v": 2, "tempo": 123, "masterDb": -2,
        "spuren": [{"name":"Links", "db":-3, "pan":-0.25}, {"name":"Rechts", "db":-6}],
        "clips": [
            {"pfad":pfad,"startTakt":0,"laengeTakte":0.5,"quelleStartS":0,"gain":0.7,"spur":0},
            {"pfad":pfad,"startTakt":0.125,"laengeTakte":0.5,"quelleStartS":0.1,"gain":0.4,"spur":1}
        ]
    }), "regression").unwrap()
}

fn paket(p: &Project, tmp: &crate::testordner::Testordner) -> PathBuf {
    let plan = vorbereiten(p, &tmp.join(""), &mut || false).unwrap();
    schreiben(
        &plan,
        &tmp.join("aus"),
        "Pruefung",
        &mut || false,
        &mut |_, _| {},
        &mut || Ok(()),
    )
    .unwrap()
}

#[test]
fn paket_enthaelt_keine_benutzerpfade_auch_in_legacy_namen_und_erweiterungen() {
    let tmp = crate::testordner::Testordner::neu("datenschutz");
    let quelle = tmp.join("privater-ton.wav");
    fs::write(&quelle, b"Quelle").unwrap();
    let mut p = projekt(&quelle);
    p.sources[0].previous_locations = vec![r"C:\Users\GeheimerName\Alt\ton.wav".into()];
    p.sources[0].name = r"C:\Users\GeheimerName\Musik\Ton.wav".into();
    p.clips[0].name = "/home/PrivaterName/Musik/Clip.wav".into();
    p.extensions.insert(
        "fremd".into(),
        json!({
            "adresse":"C:/Users/GeheimerName/Alt/sicherung.json",
            "notiz":["Quelle", "/home/PrivaterName/Musik/Alt.wav"].join(" ")
        }),
    );
    let original = p.clone();
    let ort = paket(&p, &tmp);
    let text = fs::read_to_string(ort.join(PROJECT_FILE)).unwrap();
    for verboten in ["GeheimerName", "PrivaterName", &quelle.to_string_lossy()] {
        assert!(
            !text.contains(verboten),
            "Benutzerpfad reist mit: {verboten}"
        );
    }
    let portable: Project = serde_json::from_str(&text).unwrap();
    assert!(portable.sources[0].previous_locations.is_empty());
    assert_eq!(portable.sources[0].name, "Ton.wav");
    assert_eq!(portable.clips[0].name, "Clip.wav");
    assert_eq!(
        portable.legacy[0].content["clips"][0]["pfad"],
        "media/00000.wav"
    );
    assert_eq!(
        p, original,
        "Datenschutz ändert ausschließlich die Paketkopie"
    );
}

#[test]
fn jeder_import_erhaelt_eigene_kennungen_und_stellt_alle_quellreferenzen_um() {
    let tmp = crate::testordner::Testordner::neu("identitaeten");
    let quelle = tmp.join("ton.wav");
    fs::write(&quelle, b"Quelle").unwrap();
    let mut p = projekt(&quelle);
    let alt = p.sources[0].id.clone();
    p.decks[0].source_id = Some(alt.clone());
    let mut sample_spur = p.tracks[0].clone();
    sample_spur.id = ObjectId("sample-spur".into());
    sample_spur.content = TrackContent::Instrument {
        instrument: crate::projekt::Instrument {
            name: "sample".into(),
            sample_source_id: Some(alt.clone()),
            root_note: 60,
            voice_mode: crate::projekt::VoiceMode::Poly,
            note_mode: crate::projekt::NoteMode::Gate,
            voice_limit: 4,
            glide_ms: 0.0,
            choke_group: 0,
            parameters: Default::default(),
        },
    };
    p.arrangements[0].track_ids.push(sample_spur.id.clone());
    p.tracks.push(sample_spur);
    let mut abgeleitet = p.sources[0].clone();
    abgeleitet.id = ObjectId("derived".into());
    abgeleitet.origin = SourceOrigin::Derived {
        source_ids: vec![alt.clone()],
        operation: "kopie".into(),
        parameters: Default::default(),
        provider: None,
    };
    p.sources.push(abgeleitet);
    p.clips[0].processing.push(crate::projekt::Processing {
        id: ObjectId("processing".into()),
        kind: crate::projekt::ProcessingKind::Bounce,
        enabled: false,
        parameters: Default::default(),
        source_range: None,
        frequency_range_hz: None,
        result_source_id: Some(alt.clone()),
    });
    p.analyses.push(crate::projekt::Analysis {
        id: ObjectId("analysis".into()),
        kind: crate::projekt::AnalysisKind::Loudness,
        source_ids: vec![alt.clone()],
        result_source_ids: vec![p.sources[1].id.clone()],
        based_on_revision: 0,
        provider: None,
        source_regions: vec![],
        note_candidates: vec![],
        confidence: None,
        values: Default::default(),
    });
    let ort = paket(&p, &tmp);
    let a = lesen(&ort, &mut || false).unwrap();
    let b = lesen(&ort, &mut || false).unwrap();
    assert_ne!(a.id, p.id);
    assert_ne!(a.id, b.id);
    let neu = &a.sources[0].id;
    assert_ne!(neu, &alt);
    assert_ne!(neu, &b.sources[0].id);
    assert_eq!(a.decks[0].source_id.as_ref(), Some(neu));
    for clip in &a.clips {
        if let ClipContent::Audio { source_id, .. } = &clip.content {
            assert_eq!(source_id, neu);
        }
    }
    if let TrackContent::Instrument { instrument } = &a.tracks[2].content {
        assert_eq!(instrument.sample_source_id.as_ref(), Some(neu));
    } else {
        panic!("Instrument fehlt");
    }
    if let SourceOrigin::Derived { source_ids, .. } = &a.sources[1].origin {
        assert_eq!(source_ids.as_slice(), std::slice::from_ref(neu));
    } else {
        panic!("Herkunft fehlt");
    }
    assert_eq!(
        a.clips[0].processing[0].result_source_id.as_ref(),
        Some(neu)
    );
    assert_eq!(a.analyses[0].source_ids, vec![neu.clone()]);
    assert_eq!(
        a.analyses[0].result_source_ids,
        vec![a.sources[1].id.clone()]
    );
    let herkunft = &a.extensions["packageOrigin"];
    assert_eq!(herkunft["projectId"], json!(p.id));
    assert!(
        herkunft["sources"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| { s["sourceId"] == json!(alt) && s["importedSourceId"] == json!(neu) })
    );
    a.validate().unwrap();
}

#[test]
fn rueckgaengig_im_original_laesst_den_import_unberuehrt() {
    use crate::projekt::bearbeitung::{self, Direction, Recorded};
    let tmp = crate::testordner::Testordner::neu("historie");
    let quelle = tmp.join("ton.wav");
    fs::write(&quelle, b"Quelle").unwrap();
    let p = projekt(&quelle);
    let ort = paket(&p, &tmp);
    let import = lesen(&ort, &mut || false).unwrap();
    let vorher = import.clone();
    let mut bearbeitet = p.clone();
    bearbeitet.clips[0].gain_db = -9.0;
    let name = tmp.join("Original").to_string_lossy().into_owned();
    let importname = tmp.join("Import").to_string_lossy().into_owned();
    assert!(matches!(
        bearbeitung::record(&name, Some(875), &p, &bearbeitet, "r2"),
        Recorded::Gemerkt(_)
    ));
    assert!(bearbeitung::plan(&importname, Some(875), Direction::Undo, "r1", &import).is_err());
    let schritt = bearbeitung::plan(&name, Some(875), Direction::Undo, "r2", &bearbeitet).unwrap();
    bearbeitung::apply(&mut bearbeitet, &schritt.operations).unwrap();
    assert_eq!(bearbeitet.clips[0].gain_db, p.clips[0].gain_db);
    assert_eq!(import, vorher);
    bearbeitung::vergiss(&name);
}

fn render(p: &Project, rate: u32) -> Vec<f32> {
    use crate::ressourcen::pcm_stream::PcmQuelle;
    use crate::schnitt::arrangement::{self, AudioBereit};
    use crate::schnitt_spieler::Quellbasis;
    let plan = crate::projekt::planung::compile_arrangement_pattern_plan(p, rate).unwrap();
    let audio = arrangement::audio_abschnitte(p, rate)
        .unwrap()
        .into_iter()
        .map(|a| {
            let h = Quellenhaltung::nehmen(&a.clip.pfad, &mut || false).unwrap();
            let quelle = PcmQuelle::aus_haltung(&h, &mut || false)
                .unwrap()
                .mit_anker(std::sync::Arc::clone(h.anker()));
            AudioBereit::binde(a, Quellbasis::Blockweise(quelle), rate)
        })
        .collect();
    let pack =
        arrangement::rendere(p.clone(), plan, &[], audio, &[], false, &mut || false).unwrap();
    let auftrag = crate::schnitt::Auftrag {
        tempo: p.tempo.0[0].bpm,
        abtastrate: rate,
        master_db: p.master.channel.gain_db as f32,
        clips: vec![],
        spuren: vec![],
    };
    crate::schnitt::rendere_arrangement_vorhoeren(&pack, &auftrag, None, false, None, &mut || false)
        .unwrap()
        .pcm
}

#[test]
fn render_nulltest_original_gegen_umgezogenen_import_ist_bitgleich() {
    for rate in [44_100, 48_000] {
        let tmp = crate::testordner::Testordner::neu("render-nulltest");
        let quelle = tmp.join("ton.wav");
        let pcm: Vec<f32> = (0..rate * 2)
            .flat_map(|n| {
                [
                    (n as f32 * 0.037).sin() * 0.23,
                    (n as f32 * 0.061).cos() * 0.31,
                ]
            })
            .collect();
        let mut wav = crate::aufnahme::WavSchreiber::neu_mit_bits(&quelle, rate, 2, 32).unwrap();
        wav.schreibe(&pcm).unwrap();
        wav.sichere().unwrap();
        drop(wav);
        let mut p = projekt(&quelle);
        p.clips[0].polarity = true;
        p.clips[1].offset_ms = 3.0;
        let original = render(&p, rate);
        assert!(
            original.iter().any(|s| s.abs() > 0.01),
            "Nulltest braucht hörbaren Eingang"
        );
        let ort = paket(&p, &tmp);
        fs::remove_file(&quelle).unwrap();
        let moved = tmp.join("anderer-ort.hadespaket");
        fs::rename(ort, &moved).unwrap();
        let import = lesen(&moved, &mut || false).unwrap();
        let kopie = render(&import, rate);
        assert_eq!(original.len(), kopie.len());
        for (i, (a, b)) in original.iter().zip(&kopie).enumerate() {
            assert_eq!(
                a.to_bits(),
                b.to_bits(),
                "Render-Nulltest {rate} Hz, Sample {i}"
            );
        }
    }
}

#[test]
fn eingefrorenes_reist_mit_und_taut_am_anderen_ort_auf() {
    use crate::projekt::seq_freeze;
    let tmp = crate::testordner::Testordner::neu("paket-eingefroren");
    for datei in ["kick.wav", "freeze.wav"] {
        fs::write(tmp.join(datei), datei.as_bytes()).unwrap();
    }
    let mut p = migration::migrate(
        &json!({"sequenzer":{"stimmen":4,"bpm":120,
            "muster":[[true,false,false,false],[false,true,false,false],[false,false,true,false],[false,false,false,true]]}}),
        "paket-freeze",
    )
    .unwrap();
    let mut kick = projekt(&tmp.join("kick.wav")).sources.remove(0);
    kick.id = ObjectId("kick-sample".into());
    p.sources.push(kick);
    let m = p
        .global_sequencer
        .as_ref()
        .unwrap()
        .state
        .playing_pattern_id
        .clone();
    let spur = p.patterns.iter().find(|x| x.id == m).unwrap().notes[0]
        .track_id
        .clone();
    let t = p.tracks.iter_mut().find(|t| t.id == spur).unwrap();
    let TrackContent::Instrument { instrument } = &mut t.content else {
        panic!("Instrumentspur erwartet");
    };
    instrument.sample_source_id = Some(ObjectId("kick-sample".into()));
    let aufnahme = tmp.join("freeze.wav").to_string_lossy().into_owned();
    let fest = seq_freeze::freeze(&p, &m, Some(&spur), "r", &aufnahme, 96_000, "reise").unwrap();
    let import = lesen(&paket(&fest, &tmp), &mut || false).unwrap();
    assert_eq!(import.sources.len(), 2);
    seq_freeze::validate_new_records(&import).unwrap();
    let auf = seq_freeze::thaw(&import, &m).unwrap();
    let t = auf.tracks.iter().find(|t| t.id == spur).unwrap();
    let TrackContent::Instrument { instrument } = &t.content else {
        panic!("Instrumentspur erwartet");
    };
    let sample = instrument.sample_source_id.as_ref().unwrap();
    let quelle = auf.sources.iter().find(|s| &s.id == sample).unwrap();
    assert_eq!(fs::read(&quelle.location).unwrap(), b"kick.wav");
}

#[test]
fn entfernte_aufnahmen_bleiben_zurueck_und_fehlende_stehen_alle_im_satz() {
    let tmp = crate::testordner::Testordner::neu("paket-entfernt");
    let ton = tmp.join("ton.wav");
    fs::write(&ton, b"Quelle").unwrap();
    let mut p = projekt(&ton);
    let mut weg = p.sources[0].clone();
    weg.id = ObjectId("entfernt".into());
    weg.location = tmp.join("geloescht.wav").to_string_lossy().into_owned();
    p.sources.insert(0, weg);
    let import = lesen(&paket(&p, &tmp), &mut || false).unwrap();
    assert_eq!(import.sources.len(), 1);
    assert_eq!(fs::read(&import.sources[0].location).unwrap(), b"Quelle");

    // Das Ergebnis einer Analyse, dessen Datei fehlt, bleibt samt der Analyse zurück: Das Stück braucht es nicht.
    p.analyses.push(crate::projekt::Analysis {
        id: ObjectId("trennung".into()),
        kind: crate::projekt::AnalysisKind::Loudness,
        source_ids: vec![p.sources[1].id.clone()],
        result_source_ids: vec![ObjectId("entfernt".into())],
        based_on_revision: 0,
        provider: None,
        source_regions: vec![],
        note_candidates: vec![],
        confidence: None,
        values: Default::default(),
    });
    let schlank = nur_benutztes(&p, &|ort| Path::new(ort).is_file()).unwrap();
    assert_eq!((schlank.sources.len(), schlank.analyses.len()), (1, 0));

    let ClipContent::Audio { source_id, .. } = &mut p.clips[1].content else {
        panic!("Audioclip erwartet");
    };
    *source_id = ObjectId("entfernt".into());
    fs::remove_file(&ton).unwrap();
    let grund = vorbereiten(&p, &tmp.join(""), &mut || false).err().unwrap();
    for wort in [
        "„ton.wav“ (Spur „Links“)",
        "„geloescht.wav“ (Spur „Rechts“)",
    ] {
        assert!(grund.contains(wort), "{grund}");
    }
}
