use super::*;
use crate::projekt::bearbeitung::{Direction, inhalt, plan, record_mit_titel, stats, wahl};
use crate::projekt::{ObjectId, SequencerState};

const NAME: &str = "Stück";

/// Acht Muster, vier Stimmen, eine Note.
fn projekt(name: &str) -> Project {
    let mut alle = vec![vec![vec![false; 16]; 4]; 8];
    alle[0][0][0] = true;
    crate::projekt::migration::migrate(
        &serde_json::json!({"sequenzer":{"stimmen":4,"bpm":120,"musterAlle":alle}}),
        name,
    )
    .expect("Sequenzerprojekt")
}

fn global(p: &mut Project) -> &mut SequencerState {
    &mut p.global_sequencer.as_mut().expect("global").state
}

fn schritt_von(alt: &Project, neu: &Project, marke: &str) -> Arc<Entry> {
    let weg = wahl::ohne_wahl(difference(alt, neu).expect("ausdrückbar"));
    let art = art(&weg);
    Arc::new(Entry::gemessen(
        marke.into(),
        art,
        weg.forward,
        weg.backward,
    ))
}

struct Probe {
    chronik: Chronik,
    stand: Project,
}

impl Probe {
    fn neu() -> Self {
        Self {
            chronik: Chronik::default(),
            stand: projekt(NAME),
        }
    }

    fn tu(&mut self, marke: &str, aendern: impl FnOnce(&mut Project)) -> Arc<Entry> {
        let alt = self.stand.clone();
        aendern(&mut self.stand);
        self.stand.edit_revision += 1;
        let schritt = schritt_von(&alt, &self.stand, marke);
        let nummern = Nummern::von(&alt, &self.stand);
        let getan = Some((Arc::clone(&schritt), false));
        self.chronik.schreibe(NAME, nummern, getan);
        schritt
    }

    /// Strg+Z.
    fn zurueck(&mut self, schritt: &Arc<Entry>) {
        let alt = self.stand.clone();
        apply(&mut self.stand, &schritt.backward).expect("zurück");
        self.stand.edit_revision += 1;
        let nummern = Nummern::von(&alt, &self.stand);
        let bewegt = Some((Arc::clone(schritt), true));
        self.chronik.schreibe(NAME, nummern, bewegt);
    }

    /// Der Stand mit der Nummer von `damals`.
    fn zu(&self, damals: &Project) -> Result<Project, EditError> {
        let schritte = self
            .chronik
            .rueckweg(NAME, damals.edit_revision, self.stand.edit_revision)
            .map_err(Luecke::absage)?;
        zurueckrechnen(&self.stand, &schritte)
    }
}

#[test]
fn jeder_moment_kommt_ganz_zurueck_auch_aus_einem_verworfenen_zweig() {
    let mut l = Probe::neu();
    let anfang = l.stand.clone();
    l.tu("filter", |p| global(p).gain_db = -3.0);
    let nach_filter = l.stand.clone();
    let note = l.tu("note", |p| p.patterns[0].notes[0].pitch = 41);
    let mit_note = l.stand.clone();
    l.zurueck(&note);
    let ohne_note = l.stand.clone();
    let lauter = l.tu("lauter", |p| global(p).gain_db = -1.0);
    let heute = l.stand.clone();

    for (damals, was) in [
        (&anfang, "vor allem"),
        (&nach_filter, "nach dem ersten Griff"),
        (&mit_note, "der verworfene Zweig"),
        (&ohne_note, "nach dem Zurück"),
        (&heute, "jetzt"),
    ] {
        let stand = l.zu(damals).unwrap_or_else(|e| panic!("{was}: {e}"));
        assert_eq!(inhalt(&stand), inhalt(damals), "{was}");
    }

    let mut stapel = heute.clone();
    apply(&mut stapel, &lauter.backward).unwrap();
    assert_ne!(inhalt(&stapel), inhalt(&mit_note), "Kontrolle");
}

/// Eine Musterwahl zählt keine Nummer hoch, ein Schreiben ohne Änderung schon: Beide reißen die Kette nicht.
#[test]
fn ein_schreiben_ohne_schritt_haelt_die_kette() {
    let mut l = Probe::neu();
    let mut soll = l.stand.clone();
    l.tu("filter", |p| global(p).gain_db = -3.0);
    let vor = l.stand.edit_revision;
    l.stand.edit_revision += 1;
    let nummern = Nummern { vor, nach: vor + 1 };
    l.chronik.schreibe(NAME, nummern, None);
    let vier = global(&mut l.stand).pattern_ids[4].clone();
    global(&mut l.stand).playing_pattern_id = vier.clone();
    l.tu("tempo", |p| global(p).tempo_bpm = 142.0);
    let stand = l.zu(&soll).unwrap();
    global(&mut soll).playing_pattern_id = vier;
    assert_eq!(inhalt(&stand), inhalt(&soll), "die Wahl bleibt");
}

/// Mitten im Stück, als erste überhaupt und hinter einem Bruch: Jedes Mal steht danach die Reihenfolge der Datei da, und
/// der nächste Griff schließt an.
#[test]
fn nachzuegler_finden_ihren_platz() {
    for davor in ["nichts", "bruch", "griff"] {
        for reihenfolge in [[1, 0, 2], [2, 1, 0], [2, 0, 1], [1, 2, 0]] {
            let was = format!("{davor}, {reihenfolge:?}");
            let mut l = Probe::neu();
            match davor {
                "bruch" => l.chronik.bruch(NAME),
                "griff" => {
                    l.tu("davor", |p| p.patterns[0].notes[0].pitch = 40);
                }
                _ => {}
            }
            let mut staende = vec![l.stand.clone()];
            for gain in [-3.0, -6.0, -9.0] {
                let mut p = l.stand.clone();
                global(&mut p).gain_db = gain;
                p.edit_revision += 1;
                staende.push(p.clone());
                l.stand = p;
            }
            for i in reihenfolge {
                let (alt, neu) = (&staende[i], &staende[i + 1]);
                let getan = Some((schritt_von(alt, neu, "lauter"), false));
                l.chronik.schreibe(NAME, Nummern::von(alt, neu), getan);
            }
            l.tu("danach", |p| global(p).tempo_bpm = 140.0);
            for damals in &staende {
                let stand = l.zu(damals).unwrap_or_else(|e| panic!("{was}: {e}"));
                assert_eq!(inhalt(&stand), inhalt(damals), "{was}");
            }
        }
    }
}

/// Wo ein Glied fehlt, gibt es keinen halben Stand, sondern den Grund.
#[test]
fn eine_luecke_ist_eine_absage_mit_grund() {
    let satz = |e: Result<Project, EditError>| e.unwrap_err().message;

    // Ein anderes Programm hat dazwischen geschrieben: Die Nummer springt.
    let mut l = Probe::neu();
    let anfang = l.stand.clone();
    l.tu("filter", |p| global(p).gain_db = -3.0);
    global(&mut l.stand).tempo_bpm = 90.0;
    l.stand.edit_revision += 1;
    assert!(satz(l.zu(&anfang)).contains("anderes Programm"));
    let fremd = l.stand.clone();
    l.tu("note", |p| p.patterns[0].notes[0].pitch = 41);
    assert!(satz(l.zu(&anfang)).contains("anderes Programm"));
    let stand = l.zu(&fremd).expect("hinter der Lücke geht es");
    assert_eq!(inhalt(&stand), inhalt(&fremd));

    // Eine Änderung, die der Verlauf nicht kennt.
    let mut l = Probe::neu();
    let anfang = l.stand.clone();
    l.chronik.bruch(NAME);
    l.chronik.bruch(NAME);
    assert_eq!(
        l.chronik.eintraege.len(),
        1,
        "zwei hintereinander sind einer"
    );
    l.stand.edit_revision += 1;
    let danach = l.stand.clone();
    l.tu("filter", |p| global(p).gain_db = -3.0);
    assert!(satz(l.zu(&anfang)).contains("nicht zurückrechnen"));
    assert_eq!(inhalt(&l.zu(&danach).unwrap()), inhalt(&danach));

    // Der Platz reicht nicht so weit zurück; die Einträge eines anderen Stücks zählen mit.
    let mut l = Probe::neu();
    let anfang = l.stand.clone();
    l.tu("filter", |p| global(p).gain_db = -3.0);
    let mitte = l.stand.clone();
    l.tu("lauter", |p| global(p).gain_db = 0.0);
    for i in 1..EINTRAEGE_MAX as u64 {
        let nummern = Nummern {
            vor: i,
            nach: i + 1,
        };
        l.chronik.schreibe("Anderes", nummern, None);
    }
    assert!(satz(l.zu(&anfang)).contains("zu weit zurück"));
    assert_eq!(inhalt(&l.zu(&mitte).unwrap()), inhalt(&mitte));
}

/// Sieht ein Teil des Stücks anders aus, als der Schritt ihn hinterließ, nennt die Absage den Schritt.
#[test]
fn ein_schritt_der_nicht_traegt_steht_mit_namen_in_der_absage() {
    let mut l = Probe::neu();
    let anfang = l.stand.clone();
    l.tu("Filter gedreht", |p| global(p).gain_db = -3.0);
    global(&mut l.stand).gain_db = -7.0;
    let grund = l.zu(&anfang).unwrap_err();
    assert_eq!(grund.code, EditErrorCode::NotApplicable);
    assert!(
        grund.message.contains("„Filter gedreht“"),
        "{}",
        grund.message
    );
}

/// Ein Griff dazwischen trennt sie, und ein Sprung genau ins Jetzt lässt nichts zurück.
#[test]
fn springen_ist_ein_schritt_und_ein_zurueck_fuehrt_ins_jetzt() {
    let name = "chronik-springen";
    let sitzung = Some(2477);
    let damals = projekt(name);
    let mut jetzt = damals.clone();
    global(&mut jetzt).gain_db = -3.0;
    jetzt.edit_revision += 1;
    record_mit_titel(name, sitzung, &damals, &jetzt, "r1", None);

    let holen = |von: &Project, revision: &str, gain: f64, muster: usize| {
        let mut ziel = damals.clone();
        ziel.edit_revision = von.edit_revision + 1;
        global(&mut ziel).gain_db = gain;
        let id: ObjectId = global(&mut ziel).pattern_ids[muster].clone();
        global(&mut ziel).playing_pattern_id = id;
        merke_geholten_stand(name, sitzung, von, &ziel, revision, "So war es");
        ziel
    };
    let eins = holen(&jetzt, "r2", 0.0, 5);
    assert_eq!(stats(name, sitzung).undo_groups, 2);
    let zwei = holen(&eins, "r3", -9.0, 6);
    let stand = stats(name, sitzung);
    assert_eq!(stand.undo_groups, 2, "der zweite löst den ersten ab");
    assert_eq!(stand.undo_label.as_deref(), Some("So war es"));

    let schritt = plan(name, sitzung, Direction::Undo, "r3", &zwei).expect("zurück");
    let mut zurueck = zwei.clone();
    apply(&mut zurueck, &schritt.operations).unwrap();
    assert_eq!(
        inhalt(&zurueck),
        inhalt(&jetzt),
        "ein Zurück führt ins Jetzt"
    );

    // Ein Griff danach trennt: Der nächste Sprung legt sich darauf.
    let mut gedreht = zwei.clone();
    global(&mut gedreht).tempo_bpm = 128.0;
    gedreht.edit_revision += 1;
    record_mit_titel(name, sitzung, &zwei, &gedreht, "r4", None);
    let drei = holen(&gedreht, "r5", -1.0, 5);
    assert_eq!(stats(name, sitzung).undo_groups, 4);

    let mut heim = gedreht.clone();
    heim.edit_revision = drei.edit_revision + 1;
    merke_geholten_stand(name, sitzung, &drei, &heim, "r6", "So war es");
    assert_eq!(
        stats(name, sitzung).undo_groups,
        3,
        "der Sprung ist aufgehoben"
    );
    holen(&heim, "r7", -2.0, 5);
    assert_eq!(stats(name, sitzung).undo_groups, 4);
    vergiss(name);
}
