use super::*;
use crate::projekt::{Clip, Effect, Parameters};

fn quelle(ordner: &Path, pcm: &[f32]) -> Quellenhaltung {
    let pfad = ordner.join("original.wav");
    let mut w = crate::aufnahme::WavSchreiber::neu(&pfad, 8000, 2).unwrap();
    w.schreibe(pcm).unwrap();
    w.sichere().unwrap();
    drop(w);
    Quellenhaltung::nehmen(&pfad, &mut || false).unwrap()
}
fn plan(q: &Quellenhaltung, frames: u64) -> Plan {
    Plan {
        v: 1,
        projekt: "Umkehr".into(),
        revision: "r1".into(),
        edit_revision: 0,
        original_clip: ObjectId("original".into()),
        original_name: "Original".into(),
        quellname: "Stereoquelle".into(),
        quelle: ObjectId("quelle".into()),
        fassung: Renderfassung::aus(q.fassung()),
        von_frame: 0,
        bis_frame: frames,
        rate: 8000,
        kanaele: 2,
        kanal: ChannelSettings::default(),
        clip_gain: 1.0,
        bpm: 120.0,
        optionen: Optionen::default(),
        start_s: 1.0,
        frames,
    }
}
fn echo() -> Effect {
    Effect {
        id: ObjectId("echo".into()),
        kind: EffectKind::Echo,
        enabled: true,
        bypassed: false,
        mix: 1.0,
        beats: 0.125,
        length: 0.5,
        damping: 0.0,
        parameters: Parameters::new(),
    }
}
fn projekt(plan: &Plan) -> Project {
    let mut p = Project::with_id(ObjectId("umkehr".into()), "Umkehr".into());
    let track = ObjectId("spur".into());
    p.arrangements[0].length = MusicalTime::from_quarters(16.0).unwrap();
    p.arrangements[0].track_ids.push(track.clone());
    p.tracks.push(Track {
        id: track.clone(),
        name: "Original".into(),
        enabled: true,
        deck_id: None,
        color: 0,
        height: 80.0,
        content: TrackContent::Audio,
        channel: ChannelSettings::default(),
    });
    p.sources.push(Source {
        id: plan.quelle.clone(),
        name: "Original".into(),
        location: plan.fassung.pfad.to_string_lossy().into_owned(),
        previous_locations: Vec::new(),
        format: None,
        fingerprint: None,
        beatgrid: None,
        origin: SourceOrigin::Imported,
    });
    p.clips.push(Clip {
        id: plan.original_clip.clone(),
        name: "Original".into(),
        muted: false,
        color: None,
        arrangement_id: p.root_arrangement_id.clone(),
        track_id: track,
        start: MusicalTime::from_quarters(2.0).unwrap(),
        duration: MusicalTime::from_quarters(plan.frames as f64 / 4000.0).unwrap(),
        gain_db: 0.0,
        fades: Fades::default(),
        content: ClipContent::Audio {
            source_id: plan.quelle.clone(),
            source_start: SourceTime(0.0),
            source_duration: SourceTime(plan.frames as f64 / 8000.0),
            warp: Warp::default(),
        },
        processing: Vec::new(),
        polarity: false,
        offset_ms: 0.0,
        pitch_semitones: 0.0,
        pitch_mode: crate::projekt::PitchMode::Speed,
    });
    p.validate().unwrap();
    p
}

#[test]
fn umkehr_asymmetrisches_stereo_kehrt_nur_ganze_frames_um() {
    let o = crate::testordner::Testordner::neu("umkehr-stereo");
    let input = [0.25, -0.75, 0.0, -0.0, 1.25, -2.0];
    let q = quelle(&o, &input);
    let p = plan(&q, 3);
    let out = render::rechnen(&p, &q, &mut || false, &mut |_| {}).unwrap();
    let erwartet = [1.25f32, -2.0, 0.0, -0.0, 0.25, -0.75];
    assert_eq!(
        out.iter().map(|s| s.to_bits()).collect::<Vec<_>>(),
        erwartet.iter().map(|s| s.to_bits()).collect::<Vec<_>>()
    );
    let original = crate::ressourcen::wellenfenster::analyse_fenster(&q, 3, &mut || false).unwrap();
    assert_eq!(original.frame(0), (0.25, -0.75));
    assert_eq!(
        Renderfassung::aus(&q.anker().fassung_voll(&mut || false).unwrap()),
        p.fassung
    );
}
#[test]
fn umkehr_fuehrende_stille_bleibt_bei_umkehrung_am_ende() {
    let mut pcm = [0.0, 0.0, 0.0, 0.0, 0.25, -0.5];
    render::nachbereiten(&mut pcm, &Optionen::default(), &mut || false).unwrap();
    assert_eq!(pcm, [0.25, -0.5, 0.0, 0.0, 0.0, 0.0]);
}
#[test]
fn umkehr_blenden_sitzen_nach_umkehrung_ohne_normalisierung() {
    let mut pcm = [2.0, 4.0, 3.0, 6.0, 4.0, 8.0, 5.0, 10.0];
    let options = Optionen {
        einblend_frames: 2,
        ausblend_frames: 2,
        ..Optionen::default()
    };
    render::nachbereiten(&mut pcm, &options, &mut || false).unwrap();
    assert_eq!(pcm, [0.0, 0.0, 4.0, 8.0, 3.0, 6.0, 0.0, 0.0]);
}
fn bits(pcm: &[f32]) -> Vec<u32> {
    pcm.iter().map(|s| s.to_bits()).collect()
}
#[test]
fn umkehr_echo_nass_bewahrt_die_verzoegerung_und_die_fahne() {
    let o = crate::testordner::Testordner::neu("umkehr-echo");
    let q = quelle(&o, &[0.5, 0.0, 0.0, 0.0]);
    let mut p = plan(&q, 2);
    p.kanal.effects.push(echo());
    p.optionen.rueckwaerts = false;
    p.optionen.nur_nass = true;
    p.optionen.art = "echo".into();
    p.optionen.fahne_s = 0.5;
    p.frames += 4000;
    // Ein Impuls links in Frame 0. Echo bei 120 BPM und 0,125 Schlag: 0,0625 s, also 500
    // Frames bei 8 kHz; Rueckkopplung 0,5 (length), keine Daempfung.
    let links = |p: &Plan| {
        let out = render::rechnen(p, &q, &mut || false, &mut |_| {}).unwrap();
        assert!(
            out.as_chunks::<2>().0.iter().all(|f| f[1] == 0.0),
            "Kein Kanaltausch oder Uebersprechen"
        );
        out.as_chunks::<2>()
            .0
            .iter()
            .map(|f| f[0])
            .collect::<Vec<f32>>()
    };
    let nass = links(&p);
    assert_eq!(nass.len(), 4002, "Inhalt plus Fahne");
    let klingt: Vec<usize> = nass
        .iter()
        .enumerate()
        .filter(|(_, s)| s.abs() > 1e-6)
        .map(|(n, _)| n)
        .collect();
    assert_eq!(
        klingt,
        (1..=8).map(|k| k * 500).collect::<Vec<usize>>(),
        "es klingen genau die Wiederholungen im Abstand der Echozeit, bis ans Ende der Fahne"
    );
    assert!(
        nass[..500].iter().all(|s| *s == 0.0),
        "vor der ersten Wiederholung kein Nassanteil, auch nicht der Impuls in Frame 0"
    );
    assert!(nass[500] > 0.4 && nass[500] <= 0.5, "{}", nass[500]);
    for paar in klingt.windows(2) {
        let verhaeltnis = nass[paar[1]] / nass[paar[0]];
        assert!(
            (verhaeltnis - 0.5).abs() < 1e-6,
            "Rueckkopplung 0,5 je Wiederholung, gemessen {verhaeltnis}"
        );
    }
    // Kontrolle: Die doppelte Echozeit legt die erste Wiederholung auf Frame 1000 — gemessen
    // wird die Verzoegerung, keine feste Stelle.
    let mut doppelt = p.clone();
    doppelt.kanal.effects[0].beats = 0.25;
    assert_eq!(
        links(&doppelt).iter().position(|s| s.abs() > 1e-6),
        Some(1000)
    );
}
#[test]
fn umkehr_hall_echo_kombination_bleibt_endlich_und_haelt_exakte_fahnengrenze() {
    let o = crate::testordner::Testordner::neu("umkehr-hallecho");
    let q = quelle(&o, &[0.5, -0.25]);
    let mut p = projekt(&plan(&q, 1));
    // Lange Rueckkopplung: Am Ende der Fahne klingt es noch.
    let mut lang = echo();
    lang.length = 0.9;
    let mut hall = echo();
    hall.kind = EffectKind::Hall;
    hall.id = ObjectId("hall".into());
    p.tracks[0].channel.effects = vec![lang, hall];
    // Die Regel steht in `vorbereiten`: Inhalt plus round(fahne_s * Rate) Frames — die Fahne
    // ist eine gewaehlte Zahl, kein automatisch vollstaendiger Ausklang.
    let mit_fahne = |sekunden: f64| {
        let optionen = Optionen {
            art: "hallEcho".into(),
            rueckwaerts: false,
            fahne_s: sekunden,
            ..Optionen::default()
        };
        let w = serde_json::json!({"clip": "original", "optionen": optionen});
        let (plan, haltung, _) = vorbereiten(
            &p,
            "Umkehr",
            "r1",
            &w,
            &mut |p| Ok(p.to_path_buf()),
            &mut || false,
        )
        .unwrap();
        let out = render::rechnen(&plan, &haltung, &mut || false, &mut |_| {}).unwrap();
        (plan, out)
    };
    let (halb, out) = mit_fahne(0.5);
    assert_eq!(halb.bis_frame - halb.von_frame, 1);
    assert_eq!(halb.frames, 1 + 4000, "0,5 s Fahne bei 8 kHz");
    assert_eq!(
        out.len() as u64,
        halb.frames * 2,
        "die Datei endet genau an der Fahnengrenze"
    );
    assert!(out.iter().all(|s| s.is_finite()));
    assert!(
        out[out.len() - 2000..].iter().any(|s| s.abs() > 1e-4),
        "am Ende der Fahne klingt es noch: geschnitten wird an der Grenze, nicht am Ausklang"
    );
    // Kontrolle: Eine Viertelsekunde Fahne ist eine kuerzere Datei mit bitgleichem Anfang —
    // die Grenze schneidet nur, sie normalisiert und blendet nicht. Ohne Fahne bleibt der Inhalt.
    let (viertel, kurz) = mit_fahne(0.25);
    assert_eq!(viertel.frames, 1 + 2000);
    assert_eq!(kurz.len() as u64, viertel.frames * 2);
    assert_eq!(bits(&kurz), bits(&out[..kurz.len()]));
    let (ohne, nur_inhalt) = mit_fahne(0.0);
    assert_eq!(ohne.frames, 1);
    assert_eq!(nur_inhalt.len(), 2);
}
#[test]
fn umkehr_kurze_quelle_wird_nicht_still_aufgefuellt() {
    let o = crate::testordner::Testordner::neu("umkehr-kurz");
    let q = quelle(&o, &[0.5, -0.25]);
    let p = plan(&q, 2);
    assert!(render::rechnen(&p, &q, &mut || false, &mut |_| {}).is_err());
}
#[test]
fn umkehr_budget_und_blendengrenzen_vor_dsp() {
    let o = crate::testordner::Testordner::neu("umkehr-budget");
    let q = quelle(&o, &[0.0, 0.0]);
    let mut p = plan(&q, 1);
    p.optionen.einblend_frames = 2;
    assert!(render::budget(&p).is_err());
    p.optionen.einblend_frames = 0;
    p.bis_frame = 4_320_001;
    p.frames = p.bis_frame;
    assert!(render::budget(&p).is_err());
    p.bis_frame = 4_320_000;
    p.frames = p.bis_frame;
    p.rate = 192000;
    p.kanal.effects = vec![echo(); 32];
    assert!(render::budget(&p).is_err());
}
#[test]
fn umkehr_abbruch_vor_dem_decode_und_vor_umkehrung() {
    let o = crate::testordner::Testordner::neu("umkehr-abbruch");
    let q = quelle(&o, &[0.1, 0.2, 0.3, 0.4]);
    let p = plan(&q, 2);
    assert!(render::rechnen(&p, &q, &mut || true, &mut |_| {}).is_err());
    let mut pcm = [1.0, 2.0, 3.0, 4.0];
    assert!(render::nachbereiten(&mut pcm, &Optionen::default(), &mut || true).is_err());
    assert_eq!(pcm, [1.0, 2.0, 3.0, 4.0]);
}
#[test]
fn umkehr_aufbau_bindet_erlaubte_ziele_gemeinsam_und_lehnt_doppelte_ab() {
    let mut kanal = ChannelSettings::default();
    kanal.effects.push(echo());
    let ziel = types::AufbauZiel {
        effekt_id: ObjectId("echo".into()),
        parameter: "mix".into(),
        von: 0.0,
        bis: 1.0,
        kurve: "weich".into(),
    };
    let a = types::Aufbau {
        wert: 0.5,
        ziele: vec![ziel.clone()],
    };
    types::aufbau_anwenden(&mut kanal, &a).unwrap();
    assert_eq!(kanal.effects[0].mix, 0.5);
    assert!(
        types::aufbau_anwenden(
            &mut kanal,
            &types::Aufbau {
                ziele: vec![ziel.clone(), ziel.clone()],
                ..a.clone()
            }
        )
        .is_err()
    );
    assert!(
        types::aufbau_anwenden(
            &mut kanal,
            &types::Aufbau {
                ziele: vec![types::AufbauZiel {
                    parameter: "driveDb".into(),
                    ..ziel
                }],
                ..a
            }
        )
        .is_err()
    );
}
#[test]
fn umkehr_quellaenderung_ist_eine_andere_fassung_auch_unter_demselben_pfad() {
    let o = crate::testordner::Testordner::neu("umkehr-fassung");
    let q = quelle(&o, &[0.1, 0.2]);
    let alt = Renderfassung::aus(q.fassung());
    drop(q);
    let neu = quelle(&o, &[0.3, 0.4, 0.5, 0.6]);
    assert_ne!(alt, Renderfassung::aus(neu.fassung()));
    let mut p = projekt(&plan(&neu, 2));
    p.clips[0].gain_db = 12.0;
    let (gebunden, _, _) = vorbereiten(
        &p,
        "Umkehr",
        "r2",
        &serde_json::json!({"clip":"original"}),
        &mut |p| Ok(p.to_path_buf()),
        &mut || false,
    )
    .unwrap();
    assert!(
        (gebunden.clip_gain - 10.0f32.powf(12.0 / 20.0)).abs() < 1e-6,
        "Clippegel darf nicht am Spurfaderdeckel haengen"
    );
}
#[test]
fn umkehr_uebernahme_ist_ein_undo_schritt_und_laesst_original_bytes_stehen() {
    let o = crate::testordner::Testordner::neu("umkehr-commit");
    let q = quelle(&o, &[0.25, -0.75, 0.5, -0.1].repeat(512));
    let mut plan = plan(&q, 512);
    let p = projekt(&plan);
    let rev = schreibe_kanonisch_geprueft_in(&o, "Umkehr", &p, Some(REVISION_NEU)).unwrap();
    plan.revision = rev.clone();
    let pcm = render::rechnen(&plan, &q, &mut || false, &mut |_| {}).unwrap();
    let vorher = std::fs::read(&q.fassung().kanonischer_pfad).unwrap();
    let a = uebernehmen(
        &o.join("ableitungen"),
        &o,
        "Umkehr",
        &p,
        &plan,
        None,
        &pcm,
        &rev,
        Some(1170),
        &Job::default(),
        &mut || false,
    )
    .unwrap();
    assert_eq!(a.status(), StatusCode::OK);
    let stand = lies_kanonisch_in(&o, "Umkehr").unwrap().unwrap();
    assert_eq!(stand.projekt.clips.len(), 2);
    assert_eq!(stand.projekt.clips[0], p.clips[0]);
    assert_eq!(stand.projekt.tracks[1].channel, ChannelSettings::default());
    assert_eq!(bearbeitung::stats("Umkehr", Some(1170)).undo_groups, 1);
    let undo = bearbeitung::plan(
        "Umkehr",
        Some(1170),
        bearbeitung::Direction::Undo,
        &stand.revision,
        &stand.projekt,
    )
    .unwrap();
    let mut zurueck = stand.projekt;
    bearbeitung::apply(&mut zurueck, &undo.operations).unwrap();
    assert_eq!(zurueck.clips, p.clips);
    assert_eq!(zurueck.sources, p.sources);
    assert_eq!(zurueck.tracks, p.tracks);
    assert_eq!(
        std::fs::read(&q.fassung().kanonischer_pfad).unwrap(),
        vorher
    );
    bearbeitung::vergiss("Umkehr");
}
#[test]
fn umkehr_fremdes_sichern_publiziert_weder_clip_noch_teilprojekt() {
    let o = crate::testordner::Testordner::neu("umkehr-konflikt");
    let q = quelle(&o, &[0.25, -0.75].repeat(512));
    let mut plan = plan(&q, 512);
    let p = projekt(&plan);
    let rev = schreibe_kanonisch_geprueft_in(&o, "KonfliktUmkehr", &p, Some(REVISION_NEU)).unwrap();
    plan.revision = rev.clone();
    let mut fremd = p.clone();
    fremd.clips[0].name = "Fremde Arbeit".into();
    let neu = schreibe_kanonisch_geprueft_in(&o, "KonfliktUmkehr", &fremd, Some(&rev)).unwrap();
    // Kontrolle der Zaehlung: Ein Altbestand im selben Ordner ist sichtbar und bleibt unberuehrt.
    let basis = o.join("ableitungen");
    std::fs::create_dir_all(basis.join("umkehr-0-0-0")).unwrap();
    std::fs::write(basis.join("umkehr-0-0-0").join("ergebnis.wav"), b"alt").unwrap();
    let err = uebernehmen(
        &basis,
        &o,
        "KonfliktUmkehr",
        &p,
        &plan,
        None,
        &[0.25, -0.75].repeat(512),
        &rev,
        Some(1171),
        &Job::default(),
        &mut || false,
    )
    .unwrap_err();
    assert_eq!(err.0, StatusCode::CONFLICT);
    let stand = lies_kanonisch_in(&o, "KonfliktUmkehr").unwrap().unwrap();
    assert_eq!(stand.revision, neu);
    assert_eq!(stand.projekt.clips.len(), 1);
    assert_eq!(stand.projekt.clips[0].name, "Fremde Arbeit");
    assert_eq!(
        bearbeitung::stats("KonfliktUmkehr", Some(1171)).undo_groups,
        0
    );
    assert_eq!(umkehr_ordner(&basis), vec!["umkehr-0-0-0".to_string()]);
    assert_eq!(
        std::fs::read(basis.join("umkehr-0-0-0").join("ergebnis.wav")).unwrap(),
        b"alt"
    );
    assert!(
        !err.1.contains("erwaist") && !err.1.contains("ableitungen"),
        "nichts liegen geblieben, also kein Pfad: {}",
        err.1
    );
}

#[test]
fn umkehr_neuberechnung_bindet_neue_quelle_und_erhaelt_clip_identitaet() {
    let o = crate::testordner::Testordner::neu("umkehr-regeneration");
    let q = quelle(&o, &[0.25, -0.75, 0.5, -0.1].repeat(512));
    let p = projekt(&plan(&q, 512));
    let rev = schreibe_kanonisch_geprueft_in(&o, "NeuUmkehr", &p, Some(REVISION_NEU)).unwrap();
    let w = serde_json::json!({"tat":"ableitungPlanen","clip":"original"});
    let (plan, haltung, _) = vorbereiten(
        &p,
        "NeuUmkehr",
        &rev,
        &w,
        &mut |p| Ok(p.to_path_buf()),
        &mut || false,
    )
    .unwrap();
    let pcm = render::rechnen(&plan, &haltung, &mut || false, &mut |_| {}).unwrap();
    uebernehmen(
        &o.join("ableitungen"),
        &o,
        "NeuUmkehr",
        &p,
        &plan,
        None,
        &pcm,
        &rev,
        Some(1172),
        &Job::default(),
        &mut || false,
    )
    .unwrap();
    let stand = lies_kanonisch_in(&o, "NeuUmkehr").unwrap().unwrap();
    let id = stand.projekt.clips[1].id.clone();
    let alte_datei = stand.projekt.sources.last().unwrap().location.clone();
    let alte_bytes = std::fs::read(&alte_datei).unwrap();
    drop(haltung);
    drop(q);
    let neu = quelle(&o, &[0.1, -0.2, 0.6, -0.4].repeat(512));
    let w = serde_json::json!({"tat":"ableitungPlanen","clip":id,"regenerieren":true});
    let (neu_plan, neu_haltung, erneuern) = vorbereiten(
        &stand.projekt,
        "NeuUmkehr",
        &stand.revision,
        &w,
        &mut |p| Ok(p.to_path_buf()),
        &mut || false,
    )
    .unwrap();
    assert_ne!(plan.fassung, neu_plan.fassung);
    assert_eq!(erneuern.as_ref(), Some(&id));
    let pcm = render::rechnen(&neu_plan, &neu_haltung, &mut || false, &mut |_| {}).unwrap();
    uebernehmen(
        &o.join("ableitungen"),
        &o,
        "NeuUmkehr",
        &stand.projekt,
        &neu_plan,
        erneuern.as_ref(),
        &pcm,
        &stand.revision,
        Some(1172),
        &Job::default(),
        &mut || false,
    )
    .unwrap();
    let danach = lies_kanonisch_in(&o, "NeuUmkehr").unwrap().unwrap().projekt;
    assert_eq!(danach.clips.len(), 2);
    assert_eq!(danach.clips[1].id, id);
    assert_eq!(danach.clips[0], p.clips[0]);
    assert_ne!(danach.sources.last().unwrap().location, alte_datei);
    assert_eq!(std::fs::read(alte_datei).unwrap(), alte_bytes);
    assert_eq!(bearbeitung::stats("NeuUmkehr", Some(1172)).undo_groups, 2);
    drop(neu);
    bearbeitung::vergiss("NeuUmkehr");
}

#[test]
fn umkehr_bounce_und_abspielkopf_lesen_dieselbe_datei_bitgleich() {
    let o = crate::testordner::Testordner::neu("umkehr-bounce-spieler");
    let input = (0..8000)
        .flat_map(|n| {
            let x = (n as f32 * 0.17).sin() * 0.25;
            [x, -x * 0.5]
        })
        .collect::<Vec<_>>();
    let q = quelle(&o, &input);
    let p = plan(&q, 8000);
    let pcm = render::rechnen(&p, &q, &mut || false, &mut |_| {}).unwrap();
    let ziel = o.join("ableitung.wav");
    let mut w = crate::aufnahme::WavSchreiber::neu(&ziel, 8000, 2).unwrap();
    w.schreibe(&pcm).unwrap();
    w.sichere().unwrap();
    drop(w);
    let auftrag = crate::schnitt::Auftrag {
        tempo: 120.0,
        abtastrate: 8000,
        master_db: 0.0,
        clips: vec![crate::schnitt::Clip {
            pfad: ziel,
            start_takt: 0.0,
            laenge_takte: 0.5,
            quelle_start_s: 0.0,
            gain: 1.0,
            spur: 0,
            einblend_takte: 0.0,
            ausblend_takte: 0.0,
            einblend_kurve: None,
            ausblend_kurve: None,
            dehnung: 1.0,
            lokaler_warp: None,
        }],
        spuren: vec![crate::schnitt::Spur::default()],
    };
    let bounce = crate::schnitt::rendere(&auftrag).unwrap();
    assert!(bounce.spitze > 0.05);
    let liste = crate::schnitt_spieler::baue(&auftrag).unwrap();
    let quellen = liste
        .clips
        .iter()
        .map(|c| {
            crate::schnitt_spieler::Quelle::binde(
                c,
                Arc::new(crate::decode::lade(&c.pfad).unwrap()),
                8000,
            )
        })
        .collect::<Vec<_>>();
    let mut ketten = crate::schnitt_kette::Ketten::neu(&liste.ketten, 8000, 0);
    let mut live = vec![0.0; liste.frames * 2];
    for (n, block) in live.chunks_mut(1994).enumerate() {
        crate::schnitt_spieler::rendere_fenster(&liste, &quellen, n * 997, block, &mut ketten);
    }
    assert_eq!(
        live.iter().map(|s| s.to_bits()).collect::<Vec<_>>(),
        bounce.pcm.iter().map(|s| s.to_bits()).collect::<Vec<_>>()
    );
}

/// Die Eintraege eines Ableitungsordners, sortiert; ein fehlender Ordner ist leer.
fn umkehr_ordner(basis: &Path) -> Vec<String> {
    let Ok(liste) = std::fs::read_dir(basis) else {
        return Vec::new();
    };
    let mut namen: Vec<String> = liste
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    namen.sort();
    namen
}

/// Ein gesichertes Projekt und eine fertig gerechnete Ableitung: (Projekt, Plan, PCM, Revision).
fn gespeichert(o: &Path, name: &str) -> (Project, Plan, Vec<f32>, String) {
    let q = quelle(o, &[0.25, -0.75, 0.5, -0.1].repeat(512));
    let mut plan = plan(&q, 512);
    let p = projekt(&plan);
    let rev = schreibe_kanonisch_geprueft_in(o, name, &p, Some(REVISION_NEU)).unwrap();
    plan.revision = rev.clone();
    let pcm = render::rechnen(&plan, &q, &mut || false, &mut |_| {}).unwrap();
    (p, plan, pcm, rev)
}

#[test]
fn umkehr_jeder_abbruch_vor_dem_commit_raeumt_den_eigenen_ordner() {
    let o = crate::testordner::Testordner::neu("umkehr-abbruch-ordner");
    let (p, plan, pcm, rev) = gespeichert(&o, "AbbruchUmkehr");
    let basis = o.join("ableitungen");
    // Kontrolle der Zaehlung: Ein Altbestand im selben Ordner ist sichtbar und bleibt unberuehrt.
    std::fs::create_dir_all(basis.join("umkehr-0-0-0")).unwrap();
    std::fs::write(basis.join("umkehr-0-0-0").join("ergebnis.wav"), b"alt").unwrap();
    // Abbruch beim Schreiben (zweite Frage, `unvollstaendig.wav` liegt), nach Dateischluss
    // (dritte Frage) und nach dem Umbenennen (Auftrag schon abgebrochen: `ergebnis.wav` liegt).
    for (fragen, phase, satz) in [
        (1usize, 0u8, "Ableitung abgebrochen; nichts uebernommen"),
        (2, 0, "nach Dateischluss; nichts uebernommen"),
        (usize::MAX, 3, "Ableitung abgebrochen; nichts uebernommen"),
    ] {
        let job = Job::default();
        job.phase.store(phase, Ordering::Release);
        let mut gefragt = 0usize;
        let err = uebernehmen(
            &basis,
            &o,
            "AbbruchUmkehr",
            &p,
            &plan,
            None,
            &pcm,
            &rev,
            Some(1173),
            &job,
            &mut || {
                gefragt += 1;
                gefragt > fragen
            },
        )
        .unwrap_err();
        assert_eq!(err.0, StatusCode::UNPROCESSABLE_ENTITY, "{}", err.1);
        assert!(err.1.contains(satz), "{}", err.1);
        assert!(
            !err.1.contains("erwaist") && !err.1.contains("ableitungen"),
            "nichts liegen geblieben, also kein Pfad: {}",
            err.1
        );
        assert_eq!(umkehr_ordner(&basis), vec!["umkehr-0-0-0".to_string()]);
    }
    assert_eq!(
        std::fs::read(basis.join("umkehr-0-0-0").join("ergebnis.wav")).unwrap(),
        b"alt"
    );
    assert_eq!(
        lies_kanonisch_in(&o, "AbbruchUmkehr")
            .unwrap()
            .unwrap()
            .revision,
        rev
    );
    assert_eq!(
        bearbeitung::stats("AbbruchUmkehr", Some(1173)).undo_groups,
        0
    );
}

#[test]
fn umkehr_eigener_ordner_raeumt_nur_eigenes_und_nennt_den_rest() {
    let o = crate::testordner::Testordner::neu("umkehr-eigener-ordner");
    let pfad = o.join("umkehr-1-2-3");
    std::fs::create_dir(&pfad).unwrap();
    for name in EigenerOrdner::DATEIEN.into_iter().chain(["fremd.txt"]) {
        std::fs::write(pfad.join(name), b"x").unwrap();
    }
    let mut eigen = EigenerOrdner::neu(pfad.clone());
    let (status, satz) = eigen.verwerfen(StatusCode::CONFLICT, "Grund".into());
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        satz.starts_with("Grund; eigenes Ergebnis nicht vollstaendig entfernt: "),
        "{satz}"
    );
    assert!(satz.contains(&pfad.display().to_string()), "{satz}");
    assert_eq!(
        std::fs::read(pfad.join("fremd.txt")).unwrap(),
        b"x",
        "Fremdes bleibt"
    );
    for name in EigenerOrdner::DATEIEN {
        assert!(!pfad.join(name).exists(), "{name}");
    }
    std::fs::remove_file(pfad.join("fremd.txt")).unwrap();
    std::fs::write(pfad.join("ergebnis.wav"), b"x").unwrap();
    let mut eigen = EigenerOrdner::neu(pfad.clone());
    assert_eq!(
        eigen.verwerfen(StatusCode::CONFLICT, "Grund".into()).1,
        "Grund"
    );
    assert!(!pfad.exists());
    std::fs::create_dir(&pfad).unwrap();
    std::fs::write(pfad.join("ergebnis.wav"), b"x").unwrap();
    let mut behalten = EigenerOrdner::neu(pfad.clone());
    behalten.behalten();
    drop(behalten);
    assert!(pfad.join("ergebnis.wav").exists());
    drop(EigenerOrdner::neu(pfad.clone()));
    assert!(!pfad.exists());
}

#[test]
fn umkehr_plattenfehler_raeumt_nur_ohne_projektbezug() {
    let o = crate::testordner::Testordner::neu("umkehr-platte");
    let (p, plan, pcm, rev) = gespeichert(&o, "PlatteUmkehr");
    let basis = o.join("ableitungen");
    // Ein Schutz, der eine fehlende Musterkennung nennt, laesst die Ablage mit
    // `SchreibFehler::Platte` absagen, bevor sie schreibt.
    let mut vorher = p.clone();
    vorher.extensions.insert(
        "favoriteProtection".into(),
        serde_json::json!({"patternIds": ["fehlt"]}),
    );
    let err = uebernehmen(
        &basis,
        &o,
        "PlatteUmkehr",
        &vorher,
        &plan,
        None,
        &pcm,
        &rev,
        Some(1174),
        &Job::default(),
        &mut || false,
    )
    .unwrap_err();
    assert_eq!(err.0, StatusCode::INTERNAL_SERVER_ERROR, "{}", err.1);
    assert!(
        err.1.contains("Musterkennung") && !err.1.contains("es bleibt"),
        "{}",
        err.1
    );
    assert!(
        umkehr_ordner(&basis).is_empty(),
        "kein Projekt nennt die Datei: geraeumt"
    );
    assert_eq!(
        lies_kanonisch_in(&o, "PlatteUmkehr")
            .unwrap()
            .unwrap()
            .revision,
        rev
    );
    // Kontrolle: Ist der Projektordner nicht pruefbar, bleibt das Ergebnis — mit Pfad im Satz.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let gesperrt = o.join("Gesperrt.projekt.json");
        std::fs::write(&gesperrt, b"{}").unwrap();
        let griff = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&gesperrt)
            .unwrap();
        let err = uebernehmen(
            &basis,
            &o,
            "PlatteUmkehr",
            &vorher,
            &plan,
            None,
            &pcm,
            &rev,
            Some(1174),
            &Job::default(),
            &mut || false,
        )
        .unwrap_err();
        assert!(
            err.1.contains("nicht pruefbar") && err.1.contains("es bleibt"),
            "{}",
            err.1
        );
        let ordner = umkehr_ordner(&basis);
        assert_eq!(ordner.len(), 1, "{ordner:?}");
        assert!(basis.join(&ordner[0]).join("ergebnis.wav").exists());
        drop(griff);
    }
}

#[test]
fn umkehr_variante_eines_favoriten_ist_uebernommen_und_bleibt() {
    let o = crate::testordner::Testordner::neu("umkehr-variante");
    let q = quelle(&o, &[0.25, -0.75, 0.5, -0.1].repeat(512));
    let mut plan = plan(&q, 512);
    let mut p = projekt(&plan);
    p.extensions.insert(
        "favoriteProtection".into(),
        serde_json::json!({"project": true}),
    );
    let rev = schreibe_kanonisch_geprueft_in(&o, "FavUmkehr", &p, Some(REVISION_NEU)).unwrap();
    plan.revision = rev.clone();
    let pcm = render::rechnen(&plan, &q, &mut || false, &mut |_| {}).unwrap();
    let basis = o.join("ableitungen");
    let a = uebernehmen(
        &basis,
        &o,
        "FavUmkehr",
        &p,
        &plan,
        None,
        &pcm,
        &rev,
        Some(1175),
        &Job::default(),
        &mut || false,
    )
    .unwrap();
    assert_eq!(a.status(), StatusCode::OK);
    let variante = a.headers()["x-hades-projekt"].to_str().unwrap().to_string();
    assert!(variante.starts_with("FavUmkehr Variante "), "{variante}");
    // Der Favorit bleibt unveraendert; die Variante traegt Quelle und Clip.
    assert_eq!(
        lies_kanonisch_in(&o, "FavUmkehr")
            .unwrap()
            .unwrap()
            .projekt
            .clips
            .len(),
        1
    );
    let ordner = umkehr_ordner(&basis);
    assert_eq!(ordner.len(), 1, "{ordner:?}");
    let eigen = basis.join(&ordner[0]);
    assert!(
        eigen.join("ergebnis.wav").exists(),
        "uebernommen: die Datei bleibt"
    );
    assert_eq!(
        crate::server::abgeleitet_aufraeumen::ordner_erwaehnt(&o, &ordner[0]),
        Ok(true)
    );
    // Vor der Antwort sagt der Beleg „uebernommen“ mit dem Namen der Variante.
    let beleg: serde_json::Value =
        serde_json::from_slice(&std::fs::read(eigen.join("auftrag.json")).unwrap()).unwrap();
    assert_eq!(beleg["status"], "uebernommen");
    assert_eq!(beleg["projekt"], variante.as_str());
    assert_eq!(beleg["varianteVon"], "FavUmkehr");
    bearbeitung::vergiss(&variante);
    bearbeitung::vergiss("FavUmkehr");
}

#[test]
fn umkehr_planen_haelt_den_dokumentsockel_rendern_das_budget_seines_plans() {
    let o = crate::testordner::Testordner::neu("umkehr-bedarf");
    let q = quelle(&o, &[0.1, 0.2, 0.3, 0.4]);
    let p = plan(&q, 2);
    let planen = serde_json::json!({"tat": "ableitungPlanen", "clip": "original", "plan": p});
    assert_eq!(render::bedarf(&planen), render::PLANEN_BYTES);
    assert!(
        render::bedarf(&planen) < render::ARBEIT_BYTES,
        "Planen haelt nicht mehr die Renderpauschale"
    );
    let klein = render::bedarf(&serde_json::json!({"tat": "ableitungRendern", "plan": p}));
    assert_eq!(klein, render::budget(&p).unwrap());
    assert!(klein < render::ARBEIT_BYTES, "{klein}");
    // Kontrolle: Der Bedarf folgt dem Plan — 16 Echos bei 192 kHz kosten mehr.
    let mut gross = p.clone();
    gross.rate = 192_000;
    gross.kanal.effects = vec![echo(); 16];
    let viel = render::bedarf(&serde_json::json!({"tat": "ableitungRendern", "plan": gross}));
    assert_eq!(viel, render::budget(&gross).unwrap());
    assert!(viel > klein && viel <= render::ARBEIT_BYTES, "{viel}");
    // Ohne lesbaren Plan rendert nichts; dafuer genuegt der Planbedarf.
    assert_eq!(
        render::bedarf(&serde_json::json!({"tat": "ableitungRendern"})),
        render::PLANEN_BYTES
    );
    assert_eq!(
        render::bedarf(&serde_json::json!({"tat": "ableitungRendern", "plan": {"v": 1}})),
        render::PLANEN_BYTES
    );
}

#[test]
fn umkehr_zulassung_zaehlt_keine_absagen_und_vergisst_abgelaufene_folgen() {
    let mut liste = HashMap::new();
    let mut folgen = HashMap::new();
    let key = |sitzung: u32, nr: u32| ("G4".to_string(), sitzung, nr);
    // 64 laufende, gehaltene Auftraege fuellen die Jobliste.
    let laufend: Vec<Arc<Job>> = (0..JOBS_MAX as u32)
        .map(|s| zulassen(&mut liste, &mut folgen, key(s, 1)).unwrap())
        .collect();
    // 4097 weitere Sitzungen werden abgewiesen — und hinterlassen keine Folge.
    for s in 0..=FOLGEN_MAX as u32 {
        let Err(absage) = zulassen(&mut liste, &mut folgen, key(10_000 + s, 1)) else {
            panic!("die volle Jobliste nimmt nichts an (Sitzung {s})");
        };
        // Kontrolle: Die Absage ist ein echtes 503; der Test sieht es, wenn es da ist.
        assert_eq!(absage.0, StatusCode::SERVICE_UNAVAILABLE);
    }
    assert_eq!(folgen.len(), JOBS_MAX, "Absagen zaehlen nicht");
    // Die laufenden enden; ihr Status bleibt, bis er verdraengt wird.
    for job in &laufend {
        job.phase.store(2, Ordering::Release);
    }
    drop(laufend);
    // 4097 Ablaeufe nacheinander, jeder in eigener Sitzung: nie ein 503, auch nicht dauerhaft.
    for s in 0..=FOLGEN_MAX as u32 {
        let job = zulassen(&mut liste, &mut folgen, key(20_000 + s, 1))
            .unwrap_or_else(|e| panic!("Sitzung {s}: {e:?}"));
        job.phase.store(2, Ordering::Release);
    }
    assert!(folgen.len() <= FOLGEN_MAX && liste.len() <= JOBS_MAX);
    // Die Monotonie lebt, solange ein Status des Paares lebt.
    let erster = zulassen(&mut liste, &mut folgen, key(30_000, 5)).unwrap();
    erster.phase.store(2, Ordering::Release);
    let Err(rueckwaerts) = zulassen(&mut liste, &mut folgen, key(30_000, 3)) else {
        panic!("eine kleinere Nummer derselben Sitzung wird abgewiesen");
    };
    assert_eq!(rueckwaerts.0, StatusCode::CONFLICT);
    assert!(rueckwaerts.1.contains("steigen"), "{}", rueckwaerts.1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn umkehr_verbotener_name_wird_kein_tafelschluessel() {
    let (state, _lesegriff) = crate::server::ws::tests::zustand_mit_ring(32);
    let o = crate::testordner::Testordner::neu("umkehr-name");
    let sitzung = 4_000_001;
    let w = serde_json::json!({"tat": "ableitungRendern", "auftrag": 1, "clip": "original"});
    let boese = antwort(
        &state,
        o.to_path_buf(),
        "../Boese".into(),
        w.clone(),
        Some("r1".into()),
        Some(sitzung),
        false,
    )
    .await;
    assert_eq!(boese.status(), StatusCode::NOT_FOUND);
    assert!(
        !jobs()
            .keys()
            .any(|(n, s, _)| n == "../Boese" && *s == sitzung)
    );
    assert!(
        !folgen_tafel()
            .keys()
            .any(|(n, s)| n == "../Boese" && *s == sitzung)
    );
    // Kontrolle: Ein erlaubter Name wird Schluessel — die Pruefung oben saehe ihn.
    let erlaubt = antwort(
        &state,
        o.to_path_buf(),
        "G4Erlaubt".into(),
        w,
        Some("r1".into()),
        Some(sitzung),
        false,
    )
    .await;
    assert_eq!(
        erlaubt.status(),
        StatusCode::NOT_FOUND,
        "Projekt gibt es nicht"
    );
    assert!(jobs().contains_key(&("G4Erlaubt".to_string(), sitzung, 1)));
    assert_eq!(
        folgen_tafel().get(&("G4Erlaubt".to_string(), sitzung)),
        Some(&1)
    );
    jobs().retain(|(n, _, _), _| n != "G4Erlaubt");
    folgen_tafel().retain(|(n, _), _| n != "G4Erlaubt");
}
