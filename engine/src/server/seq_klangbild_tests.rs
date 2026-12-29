//! Das Klangbild einer Spur: seine Marke, die Route und die offene Fassung. Der Vergleich mit dem, was im Lauf gemessen
//! wird, steht in `live_export_tests.rs`.

use super::*;
use crate::projekt::seqmix::{SeqMix, SeqMixSpur};
use crate::projekt::{AutomationMode, Effect};

const TAKT: i64 = 3_840;

/// Zwei Takte: Kick auf jedem Viertel, ein Bassgerät auf den Achteln dazwischen, das von ihr gepumpt wird und dessen Filter
/// von 150 Hz auf 6 kHz fährt.
struct Stand {
    p: Project,
    muster: ObjectId,
    kick: ObjectId,
    snare: ObjectId,
    bass: ObjectId,
    fahrt: ObjectId,
}

const ECKE: &str = "filter.baseHz";

/// Eine benannte Änderung am Projekt.
type Griff<'a> = (&'a str, &'a dyn Fn(&mut Project));

fn stand(name: &str) -> Stand {
    let mut p = crate::projekt::migration::migrate(
        &json!({"bpm":120.0,"laeuft":false,"stimmen":4,"muster":[[true],[],[],[]]}),
        name,
    )
    .unwrap();
    let vorher = p.tracks.len();
    crate::projekt::geraete::tat(
        &mut p,
        &json!({"tat":"geraetAnlegen","art":"monosynth","besitzer":"global"}),
        0x2499_0001,
    )
    .expect("Gerät");
    let bass = p.tracks[vorher].id.clone();
    // Ohne Hüllkurve am Filter steht seine Ecke genau auf der Fahrt.
    let TrackContent::Instrument { instrument } = &mut p.tracks[vorher].content else {
        panic!("Instrumentspur");
    };
    instrument
        .parameters
        .insert("lethe.envOctaves".into(), json!(0.0));
    let global = p.global_sequencer.as_mut().unwrap();
    let (kick, snare) = (global.track_ids[0].clone(), global.track_ids[1].clone());
    let muster = global.state.playing_pattern_id.clone();
    global.state.mix = Some(SeqMix {
        duck_quelle: Some(kick.clone()),
        spuren: std::collections::BTreeMap::from([(
            bass.0.clone(),
            SeqMixSpur {
                duck_db: 9.0,
                raum: 0.4,
                ..SeqMixSpur::default()
            },
        )]),
        ..SeqMix::default()
    });
    let blatt = p.patterns.iter_mut().find(|m| m.id == muster).unwrap();
    blatt.length = MusicalTime::ticks(2 * TAKT);
    let vorlage = blatt.notes[0].clone();
    blatt.notes.clear();
    for nr in 0..8i64 {
        for (spur, versatz, dauer, hoehe) in [(&kick, 0, 240, 36), (&bass, 480, 400, 40)] {
            let mut n = vorlage.clone();
            n.id = ObjectId(format!("klangbild-{versatz}-{nr}"));
            n.track_id = spur.clone();
            n.start = MusicalTime::ticks(nr * 960 + versatz);
            n.duration = MusicalTime::ticks(dauer);
            n.original_start = None;
            n.pitch = hoehe;
            n.velocity = 100;
            // Die Vorlage ist ein Trommelschlag. Der Bass hält seine Noten: Ein Einzelschlag ließe Lethe nie los.
            if spur == &bass {
                n.mode = crate::projekt::NoteMode::Gate;
            }
            blatt.notes.push(n);
        }
    }
    let punkt = |nr: u32, tick: i64, value: f64| AutomationPoint {
        id: ObjectId(format!("klangbild-punkt-{nr}")),
        at: MusicalTime::ticks(tick),
        value,
        curve: "exponentiell".into(),
    };
    let fahrt = AutomationLane {
        id: ObjectId("klangbild-fahrt".into()),
        target_id: bass.clone(),
        effect_id: None,
        parameter: ECKE.into(),
        enabled: true,
        mode: AutomationMode::Read,
        points: vec![punkt(0, 0, 150.0), punkt(1, 2 * TAKT - 1, 6_000.0)],
        rhythmus: None,
    };
    let kennung = fahrt.id.clone();
    blatt.automation_ids.push(kennung.clone());
    p.automation.push(fahrt);
    p.validate().unwrap();
    Stand {
        p,
        muster,
        kick,
        snare,
        bass,
        fahrt: kennung,
    }
}

fn blatt<'a>(p: &'a mut Project, muster: &ObjectId) -> &'a mut crate::projekt::Pattern {
    p.patterns.iter_mut().find(|m| &m.id == muster).unwrap()
}

fn fahrt(p: &mut Project) -> &mut AutomationLane {
    p.automation
        .iter_mut()
        .find(|b| b.parameter == ECKE)
        .unwrap()
}

fn spur<'a>(p: &'a mut Project, id: &ObjectId) -> &'a mut Track {
    p.tracks.iter_mut().find(|t| &t.id == id).unwrap()
}

/// Das Band, in dem eine Frequenz liegt.
fn band(hz: f64) -> usize {
    (160.0 * (hz / 20.0).ln() / 1_000f64.ln()) as usize
}

/// Das Bild ändert sich genau dann, wenn man es in der Spur hörte.
#[test]
fn die_marke_haengt_an_dem_was_man_in_der_spur_hoert() {
    let s = stand("klangbild-marke");
    let marke = |p: &Project| {
        ausschnitt(p, &s.muster, &s.bass, None)
            .unwrap()
            .unwrap()
            .marke
    };
    let ruhe = marke(&s.p);
    assert_eq!(ruhe, marke(&s.p.clone()));
    let mit = |tat: &dyn Fn(&mut Project)| {
        let mut p = s.p.clone();
        tat(&mut p);
        marke(&p)
    };
    let (kick, snare, bass, muster) = (&s.kick, &s.snare, &s.bass, &s.muster);
    let still: [Griff; 8] = [
        ("Name", &|p| spur(p, bass).name = "Tiefe".into()),
        ("Klang der Kick", &|p| spur(p, kick).channel.gain_db = -9.0),
        ("Stumm", &|p| spur(p, bass).channel.mute = true),
        ("Solo anderswo", &|p| spur(p, snare).channel.solo = true),
        ("Lautstärkeregler", &|p| {
            p.global_sequencer.as_mut().unwrap().state.gain_db = -20.0;
        }),
        ("Raum", &|p| {
            let mix = &mut p.global_sequencer.as_mut().unwrap().state.mix;
            mix.as_mut().unwrap().spuren.get_mut(&bass.0).unwrap().raum = 0.9;
        }),
        ("eine Snare", &|p| {
            let m = blatt(p, muster);
            let mut n = m.notes[0].clone();
            n.id = ObjectId("klangbild-snare".into());
            n.track_id = snare.clone();
            m.notes.push(n);
        }),
        ("Fahrt einer anderen Spur", &|p| {
            let mut bahn = fahrt(p).clone();
            bahn.id = ObjectId("klangbild-fremd".into());
            bahn.target_id = kick.clone();
            bahn.parameter = "linearGain".into();
            bahn.points[0].id = ObjectId("klangbild-fremd-0".into());
            bahn.points[0].value = 0.5;
            bahn.points.truncate(1);
            blatt(p, muster).automation_ids.push(bahn.id.clone());
            p.automation.push(bahn);
        }),
    ];
    for (was, tat) in still {
        assert_eq!(mit(tat), ruhe, "{was} ist in dieser Spur nicht zu hören");
    }
    let laut: [Griff; 6] = [
        ("Punkt der Fahrt", &|p| fahrt(p).points[1].value = 3_000.0),
        ("Kick, die sie pumpt", &|p| {
            blatt(p, muster).notes.retain(|n| n.start.tick != 0);
        }),
        ("Tempo", &|p| {
            p.global_sequencer.as_mut().unwrap().state.tempo_bpm = 138.0
        }),
        ("Spurpegel", &|p| spur(p, bass).channel.gain_db = -3.0),
        ("Pumptiefe", &|p| {
            let mix = &mut p.global_sequencer.as_mut().unwrap().state.mix;
            mix.as_mut()
                .unwrap()
                .spuren
                .get_mut(&bass.0)
                .unwrap()
                .duck_db = 3.0;
        }),
        ("Länge", &|p| {
            blatt(p, muster).length = MusicalTime::ticks(3 * TAKT)
        }),
    ];
    for (was, tat) in laut {
        assert_ne!(mit(tat), ruhe, "{was} ist zu hören");
    }
    let offen = ausschnitt(&s.p, muster, bass, Some(&s.fahrt))
        .unwrap()
        .unwrap();
    assert_ne!(offen.marke, ruhe, "die offene Fassung ist ein anderes Bild");
    // Sie hängt nicht an der Fahrt: Nach einem Zug an der Kurve gilt sie weiter.
    let mut gezogen = s.p.clone();
    fahrt(&mut gezogen).points[1].value = 900.0;
    let danach = ausschnitt(&gezogen, muster, bass, Some(&s.fahrt))
        .unwrap()
        .unwrap();
    assert_eq!(danach.marke, offen.marke);
}

/// Ohne Pumpen, Takttor und Würgegruppe klingt niemand sonst mit; jedes davon holt genau die Spur herein, auf deren Anschlag
/// es hört.
#[test]
fn von_den_anderen_bleibt_nur_wer_hier_etwas_ausloest() {
    let mut s = stand("klangbild-ausloeser");
    let mit = |p: &Project| {
        let a = ausschnitt(p, &s.muster, &s.bass, None).unwrap().unwrap();
        let m = a.projekt.patterns.iter().find(|m| m.id == s.muster);
        let mut ids: Vec<ObjectId> = m
            .unwrap()
            .notes
            .iter()
            .map(|n| n.track_id.clone())
            .collect();
        ids.sort();
        ids.dedup();
        ids
    };
    let folge = |mut ids: Vec<ObjectId>| {
        ids.sort();
        ids
    };
    assert_eq!(mit(&s.p), folge(vec![s.kick.clone(), s.bass.clone()]));
    let mut ohne = s.p.clone();
    ohne.global_sequencer.as_mut().unwrap().state.mix = None;
    assert_eq!(mit(&ohne), [s.bass.clone()]);
    // Dieselbe Würgegruppe: Der Anschlag der Kick schneidet den Bass ab.
    let mut gewuergt = ohne.clone();
    for id in [&s.kick, &s.bass] {
        let TrackContent::Instrument { instrument } = &mut spur(&mut gewuergt, id).content else {
            panic!("Instrumentspur");
        };
        instrument.choke_group = 3;
    }
    assert_eq!(mit(&gewuergt), folge(vec![s.kick.clone(), s.bass.clone()]));
    // Ein Takttor, das auf die Kick hört.
    let mut parameters =
        crate::projekt::effekt_parameter::default_effekt_parameter(EffectKind::Gate);
    parameters.insert("sourceTrackId".into(), json!(s.kick.0));
    spur(&mut ohne, &s.bass).channel.effects.push(Effect {
        id: ObjectId("klangbild-tor".into()),
        kind: EffectKind::Gate,
        enabled: true,
        bypassed: false,
        mix: 1.0,
        beats: 1.0,
        length: 0.5,
        damping: 0.5,
        parameters,
    });
    assert_eq!(mit(&ohne), folge(vec![s.kick.clone(), s.bass.clone()]));
    // Keine Note: kein Bild.
    let bass = s.bass.clone();
    blatt(&mut s.p, &s.muster)
        .notes
        .retain(|n| n.track_id != bass);
    assert!(
        ausschnitt(&s.p, &s.muster, &s.bass, None)
            .unwrap()
            .is_none()
    );
}

/// Das Filter geht im Bild auf, und die offene Fassung zeigt, was es dabei nimmt: im ersten Takt fast alles über 1 kHz,
/// am Ende kaum noch etwas.
#[test]
fn die_fahrt_steht_im_bild_und_die_offene_fassung_darueber() {
    let s = stand("klangbild-offen");
    let bild = |offen| bild_fuer_test(&s.p, &s.muster, &s.bass, offen).unwrap();
    let ((kopf, zu), (_, offen)) = (bild(None), bild(Some(&s.fahrt)));
    let spalten = kopf["spalten"].as_u64().unwrap() as usize;
    assert_eq!(spalten, 200, "zwei Takte bei 120 BPM sind vier Sekunden");
    assert_eq!(kopf["ticks"], 2 * TAKT);
    assert_eq!(kopf["frames"], 4 * RATE);
    assert_eq!(kopf["spur"], s.bass.0);
    assert_eq!(zu.len(), spalten * SPALTE_BYTES);
    assert_eq!(offen.len(), zu.len());
    // Der lauteste Wert von 1 bis 4 kHz im ersten und im letzten Viertel des Bildes, in Dezibel.
    let oben = |bild: &[u8], von: usize| {
        let staerkster = bild
            .chunks(SPALTE_BYTES)
            .skip(von)
            .take(spalten / 4)
            .flat_map(|s| &s[band(1_000.0)..band(4_000.0)])
            .max();
        f64::from(*staerkster.unwrap()) * 96.0 / 255.0
    };
    let (anfang, ende) = (oben(&zu, 0), oben(&zu, 3 * spalten / 4));
    assert!(ende > anfang + 18.0, "Anfang {anfang}, Ende {ende}");
    assert!(
        oben(&offen, 0) > anfang + 18.0,
        "offen {}, mit Fahrt {anfang}",
        oben(&offen, 0)
    );
}

/// Die Ecke eines Filter-Effekts geht genauso auf wie die des Geräts; eine Fahrt einer anderen Spur gibt es hier nicht.
#[test]
fn auch_ein_filter_effekt_steht_in_der_offenen_fassung_oben() {
    let mut s = stand("klangbild-effekt");
    let id = ObjectId("klangbild-filter".into());
    let mut parameters =
        crate::projekt::effekt_parameter::default_effekt_parameter(EffectKind::Filter);
    parameters.insert("cutoffHz".into(), json!(200.0));
    spur(&mut s.p, &s.bass).channel.effects.push(Effect {
        id: id.clone(),
        kind: EffectKind::Filter,
        enabled: true,
        bypassed: false,
        mix: 1.0,
        beats: 1.0,
        length: 0.5,
        damping: 0.5,
        parameters,
    });
    let bahn = fahrt(&mut s.p);
    bahn.effect_id = Some(id);
    bahn.parameter = "cutoffHz".into();
    s.p.validate().unwrap();
    let a = ausschnitt(&s.p, &s.muster, &s.bass, Some(&s.fahrt))
        .unwrap()
        .unwrap();
    let bahn = a.projekt.automation.iter().find(|b| b.id == s.fahrt);
    let punkte: Vec<f64> = bahn.unwrap().points.iter().map(|q| q.value).collect();
    assert_eq!(punkte, [20_000.0]);
    a.projekt.validate().unwrap();
    let fremd = ObjectId("klangbild-gibt-es-nicht".into());
    assert!(ausschnitt(&s.p, &s.muster, &s.bass, Some(&fremd)).is_err());
}

/// Ein eingefrorenes Muster nimmt den anderen ihr Bild nicht. Beim Einfrieren bleiben seine Fahrten im Projekt stehen, ohne
/// Muster, und eine solche Bahn muss ihr Ziel für sich allein haben.
#[test]
fn ein_eingefrorenes_muster_nimmt_den_anderen_ihr_bild_nicht() {
    let mut s = stand("klangbild-eingefroren");
    // Neben dem Filter des Basses fährt der Pegel der Kick.
    let mut pegel = fahrt(&mut s.p).clone();
    pegel.id = ObjectId("klangbild-pegel".into());
    pegel.target_id = s.kick.clone();
    pegel.parameter = "linearGain".into();
    pegel.points.truncate(1);
    pegel.points[0].id = ObjectId("klangbild-pegel-0".into());
    pegel.points[0].value = 0.5;
    let fremd = pegel.id.clone();
    blatt(&mut s.p, &s.muster)
        .automation_ids
        .push(fremd.clone());
    s.p.automation.push(pegel);
    // Ein zweites Muster mit denselben Noten und denselben beiden Fahrten.
    let neu = |id: &ObjectId| ObjectId(format!("{}:zweites", id.0));
    let mut zweites = blatt(&mut s.p, &s.muster).clone();
    zweites.id = neu(&s.muster);
    for n in zweites.notes.iter_mut() {
        n.id = neu(&n.id);
    }
    let mut bahnen: Vec<AutomationLane> =
        s.p.automation
            .iter()
            .filter(|b| zweites.automation_ids.contains(&b.id))
            .cloned()
            .collect();
    assert_eq!(bahnen.len(), 2);
    for bahn in &mut bahnen {
        bahn.id = neu(&bahn.id);
        for q in &mut bahn.points {
            q.id = neu(&q.id);
        }
    }
    zweites.automation_ids = bahnen.iter().map(|b| b.id.clone()).collect();
    let global = s.p.global_sequencer.as_mut().unwrap();
    global.state.pattern_ids.push(zweites.id.clone());
    let eingefroren = zweites.id.clone();
    s.p.patterns.push(zweites);
    s.p.automation.extend(bahnen);

    let bild = |p: &Project| bild_fuer_test(p, &s.muster, &s.bass, None).unwrap();
    let fest = crate::projekt::seq_freeze::freeze(
        &s.p,
        &eingefroren,
        None,
        "r",
        "klangbild.wav",
        96_000,
        "klangbild",
    )
    .unwrap();
    assert_eq!(bild(&fest), bild(&s.p));
    // Die Fahrt der Kick steht noch am Muster, dem Bass gehört sie trotzdem nicht.
    assert!(ausschnitt(&s.p, &s.muster, &s.bass, Some(&fremd)).is_err());
}

/// Ist der Leser fort, endet das Rechnen am nächsten Block.
#[test]
fn ein_abbruch_endet_mitten_im_bild() {
    let s = stand("klangbild-abbruch");
    let a = ausschnitt(&s.p, &s.muster, &s.bass, None).unwrap().unwrap();
    let auftrag = bildauftrag(a, &s.muster.0, &s.bass).unwrap();
    let mut fragen = 0;
    let mut pakete = 0;
    let ende = rechne(
        auftrag,
        &[],
        &mut || {
            fragen += 1;
            fragen > 200
        },
        &mut |_| {
            pakete += 1;
            Ok(())
        },
    );
    assert!(ende.is_err());
    assert!((1..7).contains(&pakete), "{pakete} von sieben Paketen");
}

/// 503 heißt: Frag noch einmal. Die Oberfläche tut das alle zwei Sekunden. Was nie passt oder abstürzt, darf darum nicht
/// so heißen.
#[test]
fn zum_wiederholen_laedt_nur_ein_was_von_selbst_vergeht() {
    let status = |fehler| absage(fehler).status();
    let voll = Brokerfehler::Abgewiesen(Ablehnung::KlassenwarteschlangeVoll);
    assert_eq!(status(voll), StatusCode::SERVICE_UNAVAILABLE);
    let zu_gross = Brokerfehler::Abgewiesen(Ablehnung::EinzelauftragZuGross);
    assert_eq!(status(zu_gross), StatusCode::UNPROCESSABLE_ENTITY);
    let fehlt = Brokerfehler::Arbeit("Die Datei fehlt".into());
    assert_eq!(status(fehlt), StatusCode::UNPROCESSABLE_ENTITY);
    let gestorben = Brokerfehler::Worker("abgestürzt".into());
    assert_eq!(status(gestorben), StatusCode::INTERNAL_SERVER_ERROR);
}

/// Der ganze Weg der Route: Bild mit Marke, dieselbe Marke wird nicht noch einmal gerechnet, eine leere Spur ist keine
/// unveränderte, und ein fremder Stand wird abgewiesen.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn die_route_schickt_das_bild_als_strom() {
    let name = format!("klangbild-route-{}", std::process::id());
    let s = stand(&name);
    let (zustand, _ring) = super::super::ws::tests::zustand_mit_ring(64);
    let ordner = super::super::projekte::ordner();
    let revision = super::super::projekte::anlegen_fuer_test(&ordner, &name, &s.p);
    let frage = |spur: &ObjectId, erwartet: &str| Frage {
        token: zustand.token.clone(),
        projekt: name.clone(),
        erwartet: erwartet.into(),
        muster: s.muster.0.clone(),
        spur: spur.0.clone(),
        offen: None,
    };
    let rufe =
        |frage: Frage, kopf: HeaderMap| lesen(State(Arc::clone(&zustand)), Query(frage), kopf);

    let antwort = rufe(frage(&s.bass, &revision), HeaderMap::new()).await;
    assert_eq!(antwort.status(), StatusCode::OK);
    let marke = antwort.headers()[header::ETAG].clone();
    let bytes = axum::body::to_bytes(antwort.into_body(), usize::MAX)
        .await
        .unwrap();
    let (kopf, spalten) = zerlege(&bytes);
    assert_eq!(marke.to_str().unwrap(), format!("{}", kopf["marke"]));
    let ganz = bild_fuer_test(&s.p, &s.muster, &s.bass, None).unwrap();
    assert_eq!(
        (kopf, spalten),
        ganz,
        "Strom und Rechnung sind dasselbe Bild"
    );

    let mut kennt = HeaderMap::new();
    let liste = format!("\"fremd\", {}", marke.to_str().unwrap());
    kennt.insert(header::IF_NONE_MATCH, liste.parse().unwrap());
    let wieder = rufe(frage(&s.bass, &revision), kennt).await;
    assert_eq!(wieder.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(wieder.headers()[header::ETAG], marke);

    let leer = rufe(frage(&s.snare, &revision), HeaderMap::new()).await;
    assert_eq!(leer.status(), StatusCode::NO_CONTENT);
    let alt = rufe(frage(&s.bass, "0000000000000000"), HeaderMap::new()).await;
    assert_eq!(alt.status(), StatusCode::CONFLICT);
    let mut fremd = frage(&s.bass, &revision);
    fremd.token = "falsch".into();
    let fremd = rufe(fremd, HeaderMap::new()).await;
    assert_eq!(fremd.status(), StatusCode::NOT_FOUND);
    let unbekannt = rufe(
        frage(&ObjectId("spur:fehlt".into()), &revision),
        HeaderMap::new(),
    );
    assert_eq!(unbekannt.await.status(), StatusCode::NO_CONTENT);

    let _ = std::fs::remove_file(ordner.join(format!("{name}.projekt.json")));
    crate::projekt::bearbeitung::vergiss(&name);
}
