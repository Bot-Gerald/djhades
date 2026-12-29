//! Was von einer Projektdatei übrig ist, wenn das Schreiben an irgendeiner Stelle abreißt.
//!
//! Die Regel, die hier jeder Test prüft: Zu jedem Zeitpunkt steht unter dem Namen der Hauptdatei ein vollständiger Stand,
//! der alte oder der neue, und ein vorhandener Vorgänger ist ebenfalls vollständig. Nachgestellt wird mit den Haken
//! ([`Abriss`]), die nichts wegräumen, und einmal wirklich: Ein eigener Prozess schreibt, bis er abgeschossen wird.

use super::*;
use crate::projekt::{Note, NoteMode, ObjectId};
use serde_json::json;

/// Ein Sequenzerprojekt mit so vielen Noten, dass der Streuwert auf einem zweiten Faden läuft
/// ([`STREUWERT_NEBENHER_AB`]) — die Bauart großer Projekte.
fn grosses_projekt() -> Project {
    let mut alle = vec![vec![vec![false; 16]; 4]; 8];
    for muster in &mut alle {
        muster[0][0] = true;
    }
    let mut p = migration::migrate(
        &json!({"sequenzer":{"stimmen":4,"bpm":137,"musterAlle":alle}}),
        "Absturz",
    )
    .unwrap();
    for (m, muster) in p.patterns.iter_mut().enumerate() {
        let vorlage: Note = muster.notes[0].clone();
        let neue: Vec<Note> = (0..700)
            .map(|i| Note {
                id: ObjectId(format!("note:absturz-{m}-{i}")),
                pitch: 30 + (i % 60) as u8,
                velocity: 1 + (i % 127) as u8,
                mode: if i % 2 == 0 {
                    NoteMode::Gate
                } else {
                    NoteMode::OneShot
                },
                ..vorlage.clone()
            })
            .collect();
        muster.notes.extend(neue);
    }
    p.validate().unwrap();
    p
}

fn mit_nummer(p: &Project, nummer: u64) -> Project {
    let mut q = p.clone();
    q.edit_revision = nummer;
    q.patterns[0].notes[0].pitch = 30 + (nummer % 60) as u8;
    q
}

/// Schreibt wie der Betrieb: Der Schreiber kennt seine Hauptdatei und lässt sie zum Vorgänger werden.
fn schreibe(
    path: &Path,
    neu: &Project,
    alt: Option<(&Project, &str)>,
    abriss: Abriss,
) -> Result<Geschrieben, String> {
    save_impl(
        path,
        neu,
        alt.map(|(project, revision)| Vorgaenger {
            revision,
            project,
            bytes: None,
            dauerhaft: true,
        }),
        abriss,
    )
}

/// Beide Namen vollständig lesbar; zurück kommen die Bearbeitungsnummern von Hauptdatei und Vorgänger.
fn nummern(path: &Path) -> (u64, Option<u64>) {
    let haupt = load(path, "x").unwrap();
    assert_eq!(
        haupt.origin,
        LoadOrigin::Primary,
        "die Hauptdatei ist ganz: {:?}",
        haupt.notices
    );
    let vorher = previous_path(path);
    let vorgaenger = vorher.exists().then(|| {
        let text = fs::read_to_string(&vorher).unwrap();
        migration::decode(&text, "x").unwrap().edit_revision
    });
    (haupt.project.edit_revision, vorgaenger)
}

fn vorlaeufige(ordner: &Path) -> usize {
    fs::read_dir(ordner)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
        .count()
}

/// Der gewöhnliche Lauf: Die eigene Hauptdatei wird selbst zum Vorgänger, gelesen wird nichts, geschrieben genau einmal.
/// Kontrolle: Ohne Wissen über die Datei liest und schreibt derselbe Weg beides.
#[test]
fn der_vorgaenger_wird_verwiesen_statt_noch_einmal_geschrieben() {
    let o = crate::testordner::Testordner::neu("ablage-verweis");
    let path = o.join("p.projekt.json");
    let p0 = grosses_projekt();
    let p1 = mit_nummer(&p0, 1);
    let p2 = mit_nummer(&p0, 2);
    let g1 = schreibe(&path, &p1, None, Abriss::Nie).unwrap();
    assert!(g1.text.len() > STREUWERT_NEBENHER_AB, "großer Fall");
    assert_eq!(g1.revision, revision_bytes(g1.text.as_bytes()));
    assert_eq!(g1.modell.as_ref(), Some(&p1), "bewiesenes Modell");

    let vorher = plattenarbeit::stand();
    let g2 = schreibe(&path, &p2, Some((&p1, &g1.revision)), Abriss::Nie).unwrap();
    let arbeit = plattenarbeit::stand().seit(vorher);
    if arbeit.verweise == 1 {
        assert_eq!((arbeit.gelesen, arbeit.geschrieben), (0, 1), "{arbeit:?}");
    } else {
        eprintln!("Datenträger ohne Verweise: die Kopie gilt");
    }
    assert_eq!(nummern(&path), (2, Some(1)));
    assert_eq!(
        fs::read(previous_path(&path)).unwrap(),
        g1.text.as_bytes(),
        "der Vorgänger trägt genau die alten Bytes"
    );

    // Kontrolle: ohne Vorgänger wird gelesen und zweimal geschrieben.
    let vorher = plattenarbeit::stand();
    schreibe(&path, &mit_nummer(&p0, 3), None, Abriss::Nie).unwrap();
    let arbeit = plattenarbeit::stand().seit(vorher);
    assert_eq!(
        (arbeit.gelesen, arbeit.geschrieben, arbeit.verweise),
        (1, 2, 0)
    );
    assert_eq!(nummern(&path), (3, Some(2)));
    assert_eq!(revision_bytes(g2.text.as_bytes()), g2.revision);
    assert_eq!(vorlaeufige(o.pfad()), 0);
}

/// Absturz, bevor der Vorgänger ersetzt ist. Danach geht das nächste Schreiben, als wäre nichts gewesen.
#[test]
fn absturz_vor_dem_vorgaengertausch() {
    let o = crate::testordner::Testordner::neu("ablage-absturz-1");
    let path = o.join("p.projekt.json");
    let p0 = grosses_projekt();
    let (p1, p2, p3) = (mit_nummer(&p0, 1), mit_nummer(&p0, 2), mit_nummer(&p0, 3));
    let g1 = schreibe(&path, &p1, None, Abriss::Nie).unwrap();
    let g2 = schreibe(&path, &p2, Some((&p1, &g1.revision)), Abriss::Nie).unwrap();
    assert!(
        schreibe(
            &path,
            &p3,
            Some((&p2, &g2.revision)),
            Abriss::AbsturzVorDemVorgaenger
        )
        .is_err()
    );
    assert_eq!(vorlaeufige(o.pfad()), 1, "der Absturz räumt nichts weg");
    assert_eq!(nummern(&path), (2, Some(1)));
    schreibe(&path, &p3, Some((&p2, &g2.revision)), Abriss::Nie).unwrap();
    assert_eq!(nummern(&path), (3, Some(2)));
}

/// Absturz zwischen Vorgänger und Austausch. Der nächste Schreiber trifft darauf in allen Fassungen — mit und ohne Wissen
/// über die Datei —, und nie reißt er beide mit.
#[test]
fn absturz_zwischen_vorgaenger_und_austausch() {
    let p0 = grosses_projekt();
    let (p1, p2, p3) = (mit_nummer(&p0, 1), mit_nummer(&p0, 2), mit_nummer(&p0, 3));
    for kennt_die_datei in [true, false] {
        let o = crate::testordner::Testordner::neu(&format!("ablage-absturz-2-{kennt_die_datei}"));
        let path = o.join("p.projekt.json");
        let g1 = schreibe(&path, &p1, None, Abriss::Nie).unwrap();
        let g2 = schreibe(&path, &p2, Some((&p1, &g1.revision)), Abriss::Nie).unwrap();
        for _ in 0..2 {
            // Zweimal hintereinander: Beim zweiten Mal zeigen beide Namen schon auf dieselbe Datei.
            assert!(
                schreibe(
                    &path,
                    &p3,
                    Some((&p2, &g2.revision)),
                    Abriss::AbsturzVorDemAustausch
                )
                .is_err()
            );
            assert_eq!(nummern(&path), (2, Some(2)), "beide Namen, der alte Stand");
        }
        let alt = kennt_die_datei.then_some((&p2, g2.revision.as_str()));
        schreibe(&path, &p3, alt, Abriss::Nie).unwrap();
        assert_eq!(nummern(&path), (3, Some(2)), "kennt={kennt_die_datei}");
        assert_eq!(fs::read(previous_path(&path)).unwrap(), g2.text.as_bytes());
    }
}

/// Der Absturz zwischen dem zweiten Namen und seinem Tausch lässt einen vorläufigen Verweis liegen. Er stört niemanden, und
/// wird er weggeräumt, verschwindet nur der Name, nie der Inhalt.
#[test]
fn ein_liegengebliebener_verweis_schadet_nicht() {
    let o = crate::testordner::Testordner::neu("ablage-absturz-3");
    let path = o.join("p.projekt.json");
    let p0 = grosses_projekt();
    let (p1, p2) = (mit_nummer(&p0, 1), mit_nummer(&p0, 2));
    let g1 = schreibe(&path, &p1, None, Abriss::Nie).unwrap();
    let rest = vorlaeufiger_name(&previous_path(&path)).unwrap();
    if fs::hard_link(&path, &rest).is_err() {
        return;
    }
    assert!(
        owned_temp_name(
            "p.projekt.json",
            &rest.file_name().unwrap().to_string_lossy()
        ),
        "das Aufräumen erkennt ihn als eigenen Rest"
    );
    assert_eq!(nummern(&path), (1, None));
    schreibe(&path, &p2, Some((&p1, &g1.revision)), Abriss::Nie).unwrap();
    assert_eq!(nummern(&path), (2, Some(1)));
    fs::remove_file(&rest).unwrap();
    assert_eq!(nummern(&path), (2, Some(1)), "nur der Name ist fort");
}

/// Kennt der Datenträger keine Verweise, entsteht der Vorgänger als Kopie.
#[test]
fn ohne_verweise_gilt_die_kopie() {
    let o = crate::testordner::Testordner::neu("ablage-ohne-verweis");
    let path = o.join("p.projekt.json");
    let p0 = grosses_projekt();
    let (p1, p2) = (mit_nummer(&p0, 1), mit_nummer(&p0, 2));
    let g1 = schreibe(&path, &p1, None, Abriss::Nie).unwrap();
    plattenarbeit::OHNE_VERWEISE.set(true);
    let vorher = plattenarbeit::stand();
    schreibe(&path, &p2, Some((&p1, &g1.revision)), Abriss::Nie).unwrap();
    plattenarbeit::OHNE_VERWEISE.set(false);
    let arbeit = plattenarbeit::stand().seit(vorher);
    assert_eq!(
        (arbeit.gelesen, arbeit.geschrieben, arbeit.verweise),
        (1, 2, 0)
    );
    assert_eq!(nummern(&path), (2, Some(1)));
    assert_eq!(fs::read(previous_path(&path)).unwrap(), g1.text.as_bytes());
}

/// Ein Stand, der sich nicht wieder laden ließe, wird nie geschrieben: Beide alten Dateien bleiben Byte für Byte.
#[test]
fn unlesbares_wird_nicht_geschrieben() {
    let o = crate::testordner::Testordner::neu("ablage-unlesbar");
    let path = o.join("p.projekt.json");
    let p0 = grosses_projekt();
    let (p1, p2) = (mit_nummer(&p0, 1), mit_nummer(&p0, 2));
    let g1 = schreibe(&path, &p1, None, Abriss::Nie).unwrap();
    let g2 = schreibe(&path, &p2, Some((&p1, &g1.revision)), Abriss::Nie).unwrap();
    let mut kaputt = mit_nummer(&p0, 3);
    kaputt.tracks[0].height = f64::NAN;
    assert!(schreibe(&path, &kaputt, Some((&p2, &g2.revision)), Abriss::Nie).is_err());
    assert_eq!(fs::read(&path).unwrap(), g2.text.as_bytes());
    assert_eq!(fs::read(previous_path(&path)).unwrap(), g1.text.as_bytes());
    assert_eq!(vorlaeufige(o.pfad()), 0);
}

/// Eine fremde Änderung fällt auf, auch wenn sie gleich lang ist und das Werkzeug die Schreibzeit zurückstellt — an der
/// ChangeTime. Kontrolle: Unberührt bleibt der Stempel derselbe.
#[test]
fn fremde_aenderung_mit_zurueckgestellter_schreibzeit_faellt_auf() {
    let o = crate::testordner::Testordner::neu("ablage-stempel");
    let path = o.join("p.projekt.json");
    let p = mit_nummer(&grosses_projekt(), 1);
    let g = schreibe(&path, &p, None, Abriss::Nie).unwrap();
    let Some(unser) = g.stempel else {
        eprintln!("Datenträger ohne ChangeTime: es wird immer gelesen");
        return;
    };
    assert_eq!(stempel(&path), Some(unser), "Kontrolle: unberührt");
    // Das Lesen allein bewegt ihn nicht.
    let mut bytes = fs::read(&path).unwrap();
    assert_eq!(stempel(&path), Some(unser));
    let stelle = bytes.len() - 2;
    bytes[stelle] = b' ';
    fs::write(&path, &bytes).unwrap();
    let datei = OpenOptions::new().write(true).open(&path).unwrap();
    datei.set_modified(unser.geschrieben).unwrap();
    drop(datei);
    let jetzt = stempel(&path).unwrap();
    assert_eq!(jetzt.laenge, unser.laenge);
    assert_eq!(jetzt.geschrieben, unser.geschrieben, "zurückgestellt");
    assert_ne!(jetzt, unser, "die ChangeTime verrät es");
}

const KIND_ORDNER: &str = "HADES_ABSTURZ_KIND";

/// Der Schreiber für [`abgeschossen_mitten_im_schreiben`]: schreibt ohne Pause, bis ihn jemand beendet. Ohne die Umgebung
/// des Elternprozesses tut er nichts.
#[test]
#[ignore = "nur als Kindprozess von abgeschossen_mitten_im_schreiben"]
fn kind_schreibt_bis_es_stirbt() {
    use std::io::Write as _;
    let Some(ordner) = std::env::var_os(KIND_ORDNER).map(PathBuf::from) else {
        return;
    };
    let path = ordner.join("p.projekt.json");
    let vorlage = grosses_projekt();
    let mut alt = load(&path, "x").unwrap().project;
    let mut revision = revision_bytes(&fs::read(&path).unwrap());
    // Höchstens eine Minute: Stirbt der Elternprozess, endet auch dieser.
    let beginn = Instant::now();
    while beginn.elapsed() < Duration::from_secs(60) {
        let neu = mit_nummer(&vorlage, alt.edit_revision + 1);
        let g = schreibe(&path, &neu, Some((&alt, &revision)), Abriss::Nie).unwrap();
        let mut aus = std::io::stdout().lock();
        writeln!(aus, "\nQUITTUNG {}", neu.edit_revision).unwrap();
        aus.flush().unwrap();
        (alt, revision) = (neu, g.revision);
    }
}

/// Wirklich abgeschossen, zwölfmal, jedes Mal nach einer anderen Zahl von Schreibungen und ein paar Millisekunden:
/// Danach ist die Hauptdatei ganz, mindestens so neu wie die letzte Quittung und höchstens eine Schreibung weiter; der
/// Vorgänger ist ganz. Der nächste Prozess schreibt auf genau dem weiter, was er findet.
#[test]
fn abgeschossen_mitten_im_schreiben() {
    use std::io::BufRead as _;
    let o = crate::testordner::Testordner::neu("ablage-abschuss");
    let path = o.join("p.projekt.json");
    schreibe(&path, &mit_nummer(&grosses_projekt(), 1), None, Abriss::Nie).unwrap();
    let mut stand = 1;
    for runde in 0..12u64 {
        let mut kind = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "projekt::ablage::absturz_tests::kind_schreibt_bis_es_stirbt",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(KIND_ORDNER, o.pfad())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let mut zeilen = std::io::BufReader::new(kind.stdout.take().unwrap()).lines();
        let mut quittiert = 0;
        let mut merke = |zeile: std::io::Result<String>| {
            if let Ok(zeile) = zeile
                && let Some(n) = zeile.strip_prefix("QUITTUNG ")
            {
                quittiert = n.trim().parse::<u64>().unwrap();
                return true;
            }
            false
        };
        let mut gesehen = 0;
        while gesehen <= runde % 3 {
            gesehen += u64::from(merke(zeilen.next().expect("das Kind lebt")));
        }
        std::thread::sleep(Duration::from_micros(runde * 1_700));
        kind.kill().unwrap();
        kind.wait().unwrap();
        for zeile in zeilen {
            merke(zeile);
        }
        let (haupt, vorgaenger) = nummern(&path);
        assert!(
            haupt == quittiert || haupt == quittiert + 1,
            "Runde {runde}: Datei {haupt}, quittiert {quittiert}"
        );
        assert!(quittiert > stand, "Runde {runde}: das Kind hat geschrieben");
        let vorgaenger = vorgaenger.expect("ein Vorgänger");
        assert!(
            vorgaenger == haupt || vorgaenger + 1 == haupt,
            "Runde {runde}: Vorgänger {vorgaenger} zu {haupt}"
        );
        stand = haupt;
    }
}
