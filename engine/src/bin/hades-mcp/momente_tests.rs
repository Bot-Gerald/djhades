use super::*;
use crate::testhilfe::{Puppenleitung, Puppenmotor, alle_rechte, bild_mit, rufe, rufe_text};
use crate::verlauf::Sparte;
use crate::ws::{Bild, Leitung, LeitungsFehler};

const ICH: u64 = 4711;
const ER: u64 = 7;

fn frage(zeit_ms: u64, schreiben: Option<(&str, Option<u64>)>) -> Frage {
    Frage {
        projekt: "Set".into(),
        zeit_ms,
        schreiben: schreiben.map(|(r, s)| (r.to_string(), s)),
    }
}

fn sagt(revision: &str, nummer: u64, marke: &str) -> Auskunft {
    Auskunft {
        revision: revision.into(),
        nummer,
        marke: Some(marke.into()),
        ..Default::default()
    }
}

/// Gesehen seit 0 s mit Stand 5; der Benutzer setzt bei 10 s eine Note, der Agent stellt bei 20 s
/// ein Filter.
fn buch() -> Buch {
    let mut b = Buch {
        eigene: ICH,
        ..Default::default()
    };
    b.trage_ein("Set", &[frage(0, None)], &sagt("r1", 5, ""));
    let er = frage(10_000, Some(("r2", Some(ER))));
    b.trage_ein("Set", &[er], &sagt("r2", 6, "Note gesetzt"));
    let ich = frage(20_000, Some(("r3", Some(ICH))));
    b.trage_ein("Set", &[ich], &sagt("r3", 7, "Filter geändert"));
    b
}

fn wer_danach(m: &Moment) -> Vec<Wer> {
    m.danach.iter().map(|x| x.wer).collect()
}

#[test]
fn moment_ist_der_stand_der_damals_galt() {
    let b = buch();
    for (vor_s, nummer, danach) in [
        (25, 5, vec![Wer::Mensch, Wer::Du]),
        (15, 6, vec![Wer::Du]),
        (1, 7, vec![]),
    ] {
        let m = b.vor("Set", vor_s * 1000, 30_000).expect("bekannt");
        assert_eq!(
            (m.nummer, wer_danach(&m)),
            (nummer, danach),
            "vor {vor_s} s"
        );
        assert_eq!(m.vor_ms, vor_s * 1000);
    }
    let zu_weit = b.vor("Set", 31_000, 30_000).unwrap_err();
    assert!(
        zu_weit.contains("So weit reicht das Gedächtnis"),
        "{zu_weit}"
    );
    assert!(
        b.vor("Fremd", 1_000, 30_000)
            .unwrap_err()
            .contains("noch keinen Moment")
    );
    // Dieselbe Auskunft über die Nummer.
    assert_eq!(wer_danach(&b.nummer("Set", 6, 30_000).unwrap()), [Wer::Du]);
    assert!(b.nummer("Set", 99, 30_000).is_err());
    let liste = b.liste("Set", 2, 30_000);
    assert_eq!(
        liste,
        [
            json!({ "vorS": 10.0, "wer": "du", "was": "Filter geändert", "nummer": 7 }),
            json!({ "vorS": 20.0, "wer": "mensch", "was": "Note gesetzt", "nummer": 6 }),
        ]
    );
}

/// Eine Musterwahl schreibt, ohne dass sich das Stück ändert. Und kommen zwei Schreiben so dicht, dass die Engine nur noch das zweite
/// nennt, gilt für das erste dessen Stand; vergessen ist es nicht.
#[test]
fn moment_kennt_die_musterwahl_nicht_und_verliert_kein_ueberholtes_schreiben() {
    let mut b = buch();
    let wahl = frage(22_000, Some(("r3b", Some(ER))));
    b.trage_ein("Set", &[wahl], &sagt("r3b", 7, "Filter geändert"));
    assert!(b.vor("Set", 1_000, 30_000).unwrap().danach.is_empty());
    assert_eq!(b.stuecke["Set"].revision, "r3b");
    let zwei = [
        frage(40_000, Some(("r4", Some(ER)))),
        frage(40_050, Some(("r5", Some(ICH)))),
    ];
    b.trage_ein("Set", &zwei, &sagt("r5", 9, "Pegel geändert"));
    let ueberholt = zeile(&b.stuecke["Set"].staende[3], 50_000);
    assert_eq!(ueberholt, json!({ "vorS": 10.0, "wer": "mensch" }));
    let mitten = b.vor("Set", 9_980, 50_000).unwrap();
    assert_eq!((mitten.nummer, mitten.danach.len()), (9, 0));
    let davor = b.vor("Set", 15_000, 50_000).unwrap();
    assert_eq!(
        (davor.nummer, wer_danach(&davor)),
        (7, vec![Wer::Mensch, Wer::Du])
    );
}

#[test]
fn moment_aus_einer_luecke_im_draht_wird_nicht_erfunden() {
    for (nummer, luecke) in [(8, true), (7, false)] {
        let mut b = buch();
        b.stuecke.get_mut("Set").unwrap().fort_seit = Some(30_000);
        b.trage_ein("Set", &[frage(40_000, None)], &sagt("r8", nummer, ""));
        let mitten = b.vor("Set", 15_000, 50_000);
        assert_eq!(mitten.is_err(), luecke, "{mitten:?}");
        let danach = b.vor("Set", 25_000, 50_000).unwrap().danach;
        assert_eq!(danach.len(), usize::from(luecke));
        assert!(danach.iter().all(|x| x.wer == Wer::Unbekannt));
    }
}

#[test]
fn moment_nennt_ein_zurueck_beim_namen_dessen_was_zurueckging() {
    let mut b = buch();
    let a = Auskunft {
        marke_vor: Some("Note gesetzt".into()),
        wiederholen: 1,
        ..sagt("r4", 8, "Tempo geändert")
    };
    b.trage_ein("Set", &[frage(25_000, Some(("r4", Some(ER))))], &a);
    let liste = b.liste("Set", 1, 30_000);
    assert_eq!(liste[0]["was"], "zurückgenommen: Note gesetzt");
}

/// Die Ereignisse des Drahts werden Fragen, eine je Stück und Schwung, im Verlauf dessen, der geschrieben hat.
#[test]
fn moment_faden_fragt_nach_dem_letzten_stand() {
    struct Engine(Mutex<Vec<String>>);
    impl Motor for Engine {
        fn hole(&self, pfad: &str) -> crate::http::MotorErgebnis {
            schloss(&self.0).push(pfad.to_string());
            Ok(crate::http::Antwort {
                status: 200,
                rumpf: json!({ "revision": "r2", "marke": "Note gesetzt" }).to_string(),
                nummer: Some(6),
                ..Default::default()
            })
        }
        fn setze(&self, _: &str, _: &str) -> crate::http::MotorErgebnis {
            unreachable!("Das Gedächtnis schreibt nie")
        }
    }
    let (g, fragen) = Gedaechtnis::ohne_faden(4711);
    let zeitlinie = json!({ "adresse": 255, "projekt": "Set", "muster": "m1", "spielend": true });
    g.ereignis("seqZeitlinie", &zeitlinie);
    g.ereignis(
        "projektGeschrieben",
        &json!({ "projekt": "Set", "revision": "r2", "sessionId": ER }),
    );
    // Ein Deck, ein Name mit Pfad: nichts zu merken.
    g.ereignis(
        "seqZeitlinie",
        &json!({ "adresse": 3, "projekt": "Deck", "spielend": true }),
    );
    g.ereignis(
        "projektGeschrieben",
        &json!({ "projekt": "../x", "revision": "r" }),
    );
    let (buch, engine) = (Arc::clone(&g.buch), Engine(Mutex::default()));
    drop(g);
    frage_nach(&engine, &buch, &fragen);
    assert_eq!(
        *schloss(&engine.0),
        ["/projekt?name=Set&format=bearbeitung&sitzung=7"]
    );
    let buch = schloss(&buch);
    let m = buch.vor("Set", 0, 60_000).unwrap();
    assert_eq!((m.nummer, m.klang), (6, Some(Some("m1".to_string()))));
}

/// Eine Leitung, die zusieht.
struct Zuseher(Puppenleitung, Arc<Gedaechtnis>);

impl Leitung for Zuseher {
    fn gedaechtnis(&self) -> Option<Arc<Gedaechtnis>> {
        Some(Arc::clone(&self.1))
    }
    fn bild(&self) -> Result<Bild, LeitungsFehler> {
        self.0.bild()
    }
    fn befehl(&self, t: &str, f: Value, a: &[&str], d: Duration) -> Result<Value, LeitungsFehler> {
        self.0.befehl(t, f, a, d)
    }
    fn warte(&self, bis: &dyn Fn(&Bild) -> bool, d: Duration) -> Result<Bild, LeitungsFehler> {
        self.0.warte(bis, d)
    }
    fn verlauf(&self, m: Option<&str>, s: Option<Sparte>, max: usize) -> Value {
        self.0.verlauf(m, s, max)
    }
}

/// Der Dienst nach einer Minute Zusehen: das Buch von oben, im Studio klingt Muster m1.
fn dienst(revision: &str) -> (Dienst, Arc<Puppenmotor>) {
    dienst_mit_bild(revision, bild_mit(2))
}

fn dienst_mit_bild(revision: &str, bild: Bild) -> (Dienst, Arc<Puppenmotor>) {
    let mut buch = buch();
    buch.klang_merken(Klang {
        zeit_ms: 0,
        projekt: "Set".into(),
        muster: Some("m1".into()),
        spielt: true,
    });
    let g = Gedaechtnis {
        start: Instant::now() - Duration::from_secs(60),
        buch: Arc::new(Mutex::new(buch)),
        fragen: mpsc::channel().0,
    };
    let motor = Arc::new(Puppenmotor::default());
    let antwort = json!({ "revision": revision, "schritt": "So war es vor 0:45", "schritte": 1,
        "aenderung": { "felder": {} } });
    motor.antwortet("format=bearbeitung", 200, &antwort.to_string());
    let leitung = Zuseher(Puppenleitung::neu(bild), Arc::new(g));
    let d = Dienst::neu(motor.clone(), Arc::new(leitung), alle_rechte(), 4711);
    (d, motor)
}

fn geschrieben(motor: &Puppenmotor) -> Vec<Value> {
    let rufe = schloss(&motor.rufe);
    let puts = rufe.iter().filter(|(m, _, _)| m == "PUT");
    puts.map(|(_, _, r)| serde_json::from_str(r).unwrap())
        .collect()
}

#[test]
fn moment_holen_schreibt_einen_schritt_wenn_nur_der_agent_seither_schrieb() {
    let (d, motor) = dienst("r3");
    // Vor 45 s: 15 s nach dem Anfang, nach der Note des Benutzers und vor dem Filter
    // des Agenten.
    let (r, fehler) = rufe(&d, "rueckgaengig", json!({ "projekt": "Set", "vorS": 45 }));
    assert!(!fehler, "{r}");
    assert_eq!(r["status"], "geholt");
    assert_eq!(r["danach"][0]["was"], "Filter geändert");
    assert!(
        r.get("aenderung").is_none(),
        "das ganze Stück geht den Agenten nichts an: {r}"
    );
    let tat = &geschrieben(&motor)[0];
    assert_eq!(
        (&tat["tat"], &tat["nummer"], &tat["muster"], &tat["kette"]),
        (&json!("standHolen"), &json!(6), &json!("m1"), &json!(false))
    );
    // Seit eben hat niemand etwas geändert: nichts zu tun.
    let (r, fehler) = rufe(&d, "rueckgaengig", json!({ "projekt": "Set", "vorS": 5 }));
    assert!(!fehler);
    assert_eq!(
        (&r["status"], &r["muster"], geschrieben(&motor).len()),
        (&json!("nichts"), &json!("m1"), 1)
    );
}

#[test]
fn moment_holen_sichert_erst_was_gerade_klingt() {
    for (muster, wahl) in [
        (
            json!("m2"),
            json!({ "tat": "musterWahl", "seqDeck": null, "kette": false, "spielt": "m2" }),
        ),
        (
            json!(null),
            json!({ "tat": "musterWahl", "seqDeck": null, "kette": true }),
        ),
    ] {
        let mut bild = bild_mit(2);
        bild.zeitlinien = vec![json!({
            "adresse": 255, "aktiv": true, "spielend": true, "projekt": "Set", "muster": muster
        })];
        let (d, motor) = dienst_mit_bild("r3", bild);
        // Der Sprung bindet sich an den Stand nach der Musterwahl.
        motor.antwortet_vorrang("erwartet=r3b", 200, r#"{"revision":"r4"}"#);
        motor.antwortet_vorrang("erwartet=r3&", 200, r#"{"revision":"r3b"}"#);
        let (r, fehler) = rufe(&d, "rueckgaengig", json!({ "projekt": "Set", "vorS": 45 }));
        assert!(!fehler, "{r}");
        assert_eq!(r["revision"], "r4");
        let hinaus = geschrieben(&motor);
        assert_eq!(hinaus.len(), 2);
        assert_eq!(hinaus[0], wahl);
        assert_eq!(
            (&hinaus[1]["tat"], &hinaus[1]["muster"]),
            (&json!("standHolen"), &json!("m1"))
        );
    }
}

#[test]
fn moment_holen_fragt_wenn_der_mensch_dazwischen_geschrieben_hat() {
    let (d, motor) = dienst("r3");
    let args = json!({ "projekt": "Set", "nummer": 5 });
    let (r, fehler) = rufe(&d, "rueckgaengig", args.clone());
    assert!(fehler, "{r}");
    assert_eq!(r["status"], "mensch_dazwischen");
    assert_eq!(r["danach"].as_array().unwrap().len(), 2);
    let text = rufe_text(&d, "rueckgaengig", args.clone());
    assert!(
        text.starts_with("Seit diesem Moment kam eine Änderung nicht von dir."),
        "{text}"
    );
    assert!(geschrieben(&motor).is_empty());
    let mut gefragt = args;
    gefragt["aktion"] = json!("momentHolen");
    let (r, fehler) = rufe(&d, "ueberschreiben", gefragt);
    assert!(!fehler, "{r}");
    assert_eq!(geschrieben(&motor)[0]["nummer"], 5);
}

/// Steht in der Datei schon mehr, als das Buch weiß, hat eben jemand geschrieben: Der Sprung nähme es ungefragt mit.
#[test]
fn moment_holen_wartet_bis_das_buch_den_letzten_stand_kennt() {
    let (d, motor) = dienst("r4");
    let (r, fehler) = rufe(&d, "rueckgaengig", json!({ "projekt": "Set", "vorS": 45 }));
    assert!(fehler, "{r}");
    assert_eq!(r["status"], "konflikt");
    assert!(geschrieben(&motor).is_empty());
}

#[test]
fn moment_holen_nennt_was_fehlt_und_schreibt_nichts() {
    let (d, motor) = dienst("r3");
    for (args, status) in [
        (
            json!({ "projekt": "Set", "vorS": 5, "nummer": 5 }),
            "unvollstaendig",
        ),
        (json!({ "projekt": "Set", "vorS": 0 }), "ungueltig"),
        (json!({ "vorS": 5 }), "unvollstaendig"),
        (json!({ "projekt": "Set", "vorS": 70 }), "unbekannt"),
        (json!({ "projekt": "Set", "nummer": 99 }), "unbekannt"),
    ] {
        let (r, fehler) = rufe(&d, "rueckgaengig", args.clone());
        assert!(fehler, "{args}: {r}");
        assert_eq!(r["status"], status, "{args}: {r}");
    }
    assert!(geschrieben(&motor).is_empty());
}
