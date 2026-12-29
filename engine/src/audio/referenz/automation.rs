//! Die Pegelfahrt der Schnittbahn ist hörbar — Bounce und Live-Fenster, am PCM gegen ein unabhängiges Soll (die
//! Hüllkurve, von Hand gerechnet), nicht gegeneinander.
//!
//! Die Spur trägt die Fahrt (`Spur::pegelbahn`), und Bounce wie Abspielkopf multiplizieren sie aus derselben Zeile
//! (`Pegelbahn::faktor_bei`).
//!
//! Der Pfad des Drahts (`SchnittSpur::pegel_bahn` → `Pegelbahn`) ist in `server/ws.rs` getestet.

use std::path::PathBuf;

use super::ergebnis::{Ergebnis, melde_gefallene};
use super::export::{neuer_ordner, schreibe_quelle};
use super::fixtures::{Fixture, faktor_aus_dbfs, q04_ton};
use super::messung::{dbfs, kanal_aus, rms_dbfs, sinus_fit, verhaeltnis_db};
use super::vertrag::{AUTO_PEGELFEHLER_DB, RATE_HAUPT, SUM_STILL_DBFS};
use crate::projekt::automation::wert_zur_zeit;
use crate::projekt::{AutomationLane, AutomationMode, AutomationPoint, MusicalTime, ObjectId};
use crate::schnitt::{self, Auftrag, Clip, Pegelbahn, Spur};
use crate::schnitt_kette::Ketten;
use crate::schnitt_spieler::{Quelle, baue, rendere_fenster};

const RATE: u32 = RATE_HAUPT;
/// 240 BPM: ein Takt ist eine Sekunde, die Fahrt in Takten ist die Fahrt in Sekunden.
const TEMPO: f64 = 240.0;
/// Länge des Clips und der Fläche in Takten.
const TAKTE: f64 = 2.0;
/// Der Prüfton: 1 kHz, −6 dBFS — 40 ms davon sind 40 ganze Perioden.
const TON_HZ: f64 = 1_000.0;
const TON_DBFS: f64 = -6.0;
const FENSTER_S: f64 = 0.04;

fn je_takt() -> f64 {
    schnitt::samples_je_takt(TEMPO, RATE).expect("ein brauchbares Tempo")
}

/// Welcher Weg die Hüllkurve rechnet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Weg {
    /// `schnitt::rendere`: der Renderkern des Exports.
    Bounce,
    /// `schnitt_spieler::baue` und `rendere_fenster`: das, was der Abspielkopf liest.
    Fenster,
}

impl Weg {
    fn name(self) -> &'static str {
        match self {
            Self::Bounce => "bounce",
            Self::Fenster => "fenster",
        }
    }
}

// ── Die Fahrt ───────────────────────────────────────────────────────────────────────

/// Eine Fahrt, wie die Bahn sie schreibt.
#[derive(Debug, Clone)]
struct Fahrt {
    name: &'static str,
    /// Takt ab Flächenanfang, Wert 0 bis 1 (linearer Spurpegel), Kurve des Stücks zum nächsten Punkt.
    punkte: Vec<(f64, f64, &'static str)>,
    /// Probezeiten in Takten.
    proben: Vec<f64>,
}

fn fahrt_linear() -> Fahrt {
    Fahrt {
        name: "linear",
        punkte: vec![
            (0.0, 1.0, "linear"),
            (1.0, 0.25, "linear"),
            (2.0, 1.0, "linear"),
        ],
        proben: vec![0.5, 1.0, 1.5],
    }
}

/// Dieselbe Fahrt mit der Kurve „gehalten“: Der Wert bleibt stehen und springt am nächsten Punkt.
fn fahrt_gehalten() -> Fahrt {
    Fahrt {
        name: "gehalten",
        punkte: vec![
            (0.0, 1.0, "gehalten"),
            (1.0, 0.25, "gehalten"),
            (2.0, 1.0, "gehalten"),
        ],
        proben: vec![0.5, 1.25, 1.75],
    }
}

/// 1 → 0 → 1 mit einer Strecke Stille in der Mitte (0,5 bis 1,5 Takte).
fn fahrt_bis_stille() -> Fahrt {
    Fahrt {
        name: "bis_stille",
        punkte: vec![
            (0.0, 1.0, "linear"),
            (0.5, 0.0, "linear"),
            (1.5, 0.0, "linear"),
            (2.0, 1.0, "linear"),
        ],
        proben: vec![0.25, 0.75, 1.0, 1.25, 1.75],
    }
}

/// Ein konstanter Pegel von 0,25 (`Spur::db`): der Kontrollfall.
fn fahrt_konstant() -> Fahrt {
    Fahrt {
        name: "konstant",
        punkte: vec![(0.0, 0.25, "linear"), (2.0, 0.25, "linear")],
        proben: vec![0.5, 1.0, 1.5],
    }
}

/// Die erwartete Hüllkurve, von Hand gerechnet: linear, gehalten oder exponentiell zwischen zwei Punkten,
/// vor dem ersten und hinter dem letzten Punkt der Wert des Randes (die Regel der Projektauswertung). Die
/// Exponentialform ist die normierte Rampe des Dokuments, `(e^(4t) − 1) / (e^4 − 1)`: beide Enden exakt. Wer
/// eine andere Skala für `spurPegel` wählt, ändert genau diese Funktion.
fn erwartet_gain(f: &Fahrt, takt: f64) -> f64 {
    let p = &f.punkte;
    let (erster, letzter) = (p[0], p[p.len() - 1]);
    if takt <= erster.0 {
        return erster.1;
    }
    if takt >= letzter.0 {
        return letzter.1;
    }
    for w in p.windows(2) {
        if (w[0].0..w[1].0).contains(&takt) {
            let anteil = (takt - w[0].0) / (w[1].0 - w[0].0);
            return match w[0].2 {
                "gehalten" => w[0].1,
                "exponentiell" => {
                    let form = (4.0 * anteil).exp_m1() / 4.0f64.exp_m1();
                    w[0].1 + (w[1].1 - w[0].1) * form
                }
                _ => w[0].1 + (w[1].1 - w[0].1) * anteil,
            };
        }
    }
    letzter.1
}

/// Die Fahrt als Spur des Dokuments: Parameter `spurPegel`, Ziel die Spur — so schreibt sie
/// `schnitt-automation.js`.
fn lane_aus(f: &Fahrt) -> AutomationLane {
    AutomationLane {
        effect_id: None,
        rhythmus: None,
        id: ObjectId("spur0:auto:spurPegel".into()),
        target_id: ObjectId("spur0".into()),
        parameter: "spurPegel".into(),
        enabled: true,
        mode: AutomationMode::Read,
        points: f
            .punkte
            .iter()
            .enumerate()
            .map(|(i, (takt, wert, kurve))| AutomationPoint {
                id: ObjectId(format!("p{i}")),
                at: MusicalTime::from_quarters(takt * 4.0).expect("Zeit im Bereich"),
                value: *wert,
                curve: (*kurve).to_string(),
            })
            .collect(),
    }
}

// ── Der Auftrag, und die Stelle, an der die Fahrt ankommt ───────────────────────────

/// Ein Auftrag mit einem Clip über die ganze Fläche; `spur_db` ist der konstante Spurpegel (der
/// Kontrollfall), ohne ihn gibt es keine Spurliste.
fn auftrag(pfad: PathBuf, spur_db: Option<f32>) -> Auftrag {
    Auftrag {
        tempo: TEMPO,
        abtastrate: RATE,
        clips: vec![Clip {
            pfad,
            start_takt: 0.0,
            laenge_takte: TAKTE,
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
        spuren: spur_db
            .map(|db| {
                vec![Spur {
                    db,
                    ..Spur::default()
                }]
            })
            .unwrap_or_default(),
        master_db: 0.0,
    }
}

/// Hier bekommt der Auftrag die Fahrt: Spur 0 mit der `Pegelbahn`, die aus der Spur des Dokuments gebaut ist ([`lane_aus`],
/// `Pegelbahn::aus_lane`) — dieselben Punkte, Zeiten und Kurven, die die Bahn der Oberfläche ins Projekt schreibt.
fn mit_fahrt(mut auftrag: Auftrag, fahrt: &Fahrt) -> Auftrag {
    let pegelbahn =
        Pegelbahn::aus_lane(&lane_aus(fahrt)).expect("die Fahrt hat Punkte und ist eingeschaltet");
    auftrag.spuren = vec![Spur {
        pan: -1.0,
        pegelbahn,
        ..Spur::default()
    }];
    auftrag
}

// ── Messen ──────────────────────────────────────────────────────────────────────────

/// Der linke Kanal des Weges bei dieser Quelle.
fn hole_links(weg: Weg, q: &Fixture, a: &Auftrag) -> Vec<f32> {
    match weg {
        Weg::Bounce => {
            let g = schnitt::rendere(a).expect("der Bounce muss gelingen");
            kanal_aus(&g.pcm, 2, 0)
        }
        Weg::Fenster => {
            let liste = baue(a).expect("die Fläche ließ sich bauen");
            let quellen: Vec<Quelle> = liste
                .clips
                .iter()
                .map(|c| Quelle::binde(c, q.track(), RATE))
                .collect();
            let mut ketten = Ketten::neu(&liste.ketten, liste.abtastrate, 0);
            let mut ziel = vec![0.0f32; liste.frames * 2];
            rendere_fenster(&liste, &quellen, 0, &mut ziel, &mut ketten);
            kanal_aus(&ziel, 2, 0)
        }
    }
}

fn fenster_um(takt: f64) -> std::ops::Range<usize> {
    let mitte = (takt * je_takt()).round() as usize;
    let halb = (FENSTER_S / 2.0 * f64::from(RATE)).round() as usize;
    mitte - halb..mitte + halb
}

/// [`pegel_gegen_quelle_db`] misst die Amplitude eines Sinus über ganze Perioden, und die ist der Mittelwert der
/// Hüllkurve im Fenster. Auf einem glatten Stück ist er der Wert an der Probezeit (bis auf die zweite Ordnung); am
/// Knick der V-Form — dem tiefsten Punkt der linearen Fahrt — liegt er darüber: 0,2575 statt 0,25, das sind +0,26 dB.
fn erwartet_gain_im_fenster(f: &Fahrt, takt: f64) -> f64 {
    let w = fenster_um(takt);
    let je = je_takt();
    let n = w.len() as f64;
    w.map(|frame| erwartet_gain(f, frame as f64 / je))
        .sum::<f64>()
        / n
}

/// Der Pegel des Prüftons im Fenster gegen den der Quelle im selben Fenster, in dB.
fn pegel_gegen_quelle_db(aus: &[f32], quelle: &[f32], takt: f64) -> f64 {
    let w = fenster_um(takt);
    let (a, _) = sinus_fit(&aus[w.clone()], TON_HZ, f64::from(RATE));
    let (q, _) = sinus_fit(&quelle[w], TON_HZ, f64::from(RATE));
    verhaeltnis_db(a, q)
}

fn quelle() -> Fixture {
    q04_ton(
        RATE,
        (f64::from(RATE) * TAKTE * 60.0 * 4.0 / TEMPO).round() as usize,
        TON_HZ,
        TON_DBFS,
    )
}

/// Ein Fall: dieselbe Quelle, derselbe Auftrag (mit der Fahrt, soweit der Auftrag sie tragen kann), die
/// Hüllkurve an den Probezeiten gegen die erwartete.
fn auto_01(weg: Weg, fahrt: &Fahrt, spur_db: Option<f32>) -> Ergebnis {
    let mut e = Ergebnis::neu(
        "Fahrtprobe",
        &format!("{}_{}", fahrt.name, weg.name()),
        &format!(
            "AUTOMATION-AUTO-{}-{}-{RATE}",
            weg.name().to_uppercase(),
            fahrt.name.to_uppercase()
        ),
    )
    .exportweg("AUTOMATION");
    let q = quelle();
    e.lauf(RATE, 2, 1, weg.name(), q.frames(), &[]);
    e.quelle(&q.name, &q.hash_hex());
    e.ereignis(
        0,
        &format!(
            "Fahrt {}: {:?} (Takt, Wert, Kurve), Probezeiten {:?}",
            fahrt.name, fahrt.punkte, fahrt.proben
        ),
    );

    // Das Orakel stimmt mit der Projektauswertung überein — sonst misst der Fall eine Fahrt, die das
    // Dokument gar nicht beschreibt.
    let lane = lane_aus(fahrt);
    let mut orakel_abweichung = 0.0f64;
    for &t in &fahrt.proben {
        let at = MusicalTime::from_quarters(t * 4.0).expect("Zeit im Bereich");
        let aus_dokument = wert_zur_zeit(&lane.points, at).expect("die Bahn hat Punkte");
        orakel_abweichung = orakel_abweichung.max((aus_dokument - erwartet_gain(fahrt, t)).abs());
    }
    e.pruefe_max(
        "orakel_gleich_projektauswertung_max_fehler",
        orakel_abweichung,
        1e-9,
        "",
    );

    let ordner = neuer_ordner(&format!("probe-{}-{}", weg.name(), fahrt.name));
    let pfad = ordner.join("quelle.wav");
    schreibe_quelle(&pfad, &q);
    // Mit konstantem Spurpegel (der Kontrollfall und seine Kontrolle) trägt der Auftrag keine Fahrt: Der
    // Pegel steht dort schon in `spur_db`, und die Fahrt gälte ein zweites Mal — das Orakel rechnet die Fahrt, der
    // Auftrag soll sie dann nicht haben (die Kontrolle wird an den richtigen Stellen rot).
    let a = if spur_db.is_some() {
        auftrag(pfad, spur_db)
    } else {
        mit_fahrt(auftrag(pfad, None), fahrt)
    };
    let links = hole_links(weg, &q, &a);
    e.pruefe_gleich(
        "frames_gleich_flaeche",
        links.len() as f64,
        q.frames() as f64,
        "Frames",
    );

    let quelle_links = q.kanal(0);
    for &t in &fahrt.proben {
        // Das Soll ist der Fensterwert der Hüllkurve (siehe `erwartet_gain_im_fenster`); Stille ist null im ganzen
        // Fenster.
        let gain = erwartet_gain_im_fenster(fahrt, t);
        if gain <= 0.0 {
            // Stille ist das Stillziel: nichts darf mehr durch.
            e.pruefe_max(
                &format!("stille_bei_takt_{t}_dbfs"),
                rms_dbfs(&links[fenster_um(t)]),
                SUM_STILL_DBFS,
                "dBFS",
            );
        } else {
            let soll = dbfs(gain);
            let ist = pegel_gegen_quelle_db(&links, &quelle_links, t);
            e.protokoll(&format!("erwartet_bei_takt_{t}_db"), soll, "dB");
            e.protokoll(&format!("gemessen_bei_takt_{t}_db"), ist, "dB");
            e.pruefe_max(
                &format!("pegelfehler_bei_takt_{t}_db"),
                (ist - soll).abs(),
                AUTO_PEGELFEHLER_DB,
                "dB",
            );
        }
    }
    e
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Der Kontrollfall: ein konstanter Spurpegel
// ═════════════════════════════════════════════════════════════════════════════════════

/// Kontrollfall, grün: Ein *konstanter* Spurpegel von 0,25 (−12,04 dB, `Spur::db`) wird von beiden
/// Wegen an allen Probezeiten richtig gelesen. Der Messaufbau kann also „ok“ melden.
#[test]
fn auto_01_kontrolle_konstanter_spurpegel_wird_an_den_probezeiten_richtig_gelesen() {
    let mut gefallen = Vec::new();
    for weg in [Weg::Bounce, Weg::Fenster] {
        auto_01(weg, &fahrt_konstant(), Some(konstanter_pegel_db())).sammle(&mut gefallen);
    }
    melde_gefallene(&gefallen);
}

/// Der Spurpegel in dB, der genau den Faktor 0,25 ergibt: −12,04 dB. Die Spur des Kontrollfalls steht in
/// der Mitte, und die Mitte ist neutral.
fn konstanter_pegel_db() -> f32 {
    (20.0 * 0.25f64.log10()) as f32
}

/// Kontrolle der Messung: Derselbe konstante Pegel, gegen die Fahrt 1 → 0,25 → 1 gehalten, ist an den
/// Probezeiten, an denen die Fahrt anders steht (Takt 0,5 und 1,5), rot.
#[test]
fn auto_01_gegenprobe_konstanter_pegel_gegen_die_fahrt_wird_an_den_richtigen_stellen_rot() {
    let fahrt = fahrt_linear();
    for weg in [Weg::Bounce, Weg::Fenster] {
        let e = auto_01(weg, &fahrt, Some(konstanter_pegel_db()));
        let fehler = |takt: &str| -> f64 {
            e.wert(&format!("pegelfehler_bei_takt_{takt}_db"))
                .expect("der Messwert steht im Ergebnis")
        };
        let (eins, halb, anderthalb) = (fehler("1"), fehler("0.5"), fehler("1.5"));
        // Der Melder meldet nicht einfach immer rot — und nicht überall gleich: An Takt 1 weicht der konstante Pegel nur
        // um den Fensterwert des Knicks ab (0,26 dB), an Takt 0,5 und 1,5 um fast 8 dB (0,625 gegen 0,25).
        assert!(
            eins < 0.3,
            "{}: bei Takt 1 weichen Fahrt und konstanter Pegel nur um den Fensterwert des Knicks ab, gemessen {eins} dB",
            weg.name()
        );
        assert!(
            halb > 3.0 && anderthalb > 3.0,
            "{}: bei Takt 0,5 und 1,5 muss der Melder die Fahrt vom konstanten Pegel trennen, gemessen {halb} und {anderthalb} dB",
            weg.name()
        );
        e.erwarte_gefallen(&["pegelfehler_bei_takt_0.5_db", "pegelfehler_bei_takt_1.5_db"]);
    }
}

/// Bounce, 1 → 0,25 → 1 linear.
#[test]
fn auto_01_bounce_linear_1_025_1() {
    auto_01(Weg::Bounce, &fahrt_linear(), None).erwarte_bestanden();
}

/// Live-Fenster, dieselbe Fahrt.
#[test]
fn auto_01_fenster_linear_1_025_1() {
    auto_01(Weg::Fenster, &fahrt_linear(), None).erwarte_bestanden();
}

/// Bounce, 1 → 0,25 → 1 gehalten.
#[test]
fn auto_01_bounce_gehalten_1_025_1() {
    auto_01(Weg::Bounce, &fahrt_gehalten(), None).erwarte_bestanden();
}

/// Live-Fenster, dieselbe gehaltene Fahrt.
#[test]
fn auto_01_fenster_gehalten_1_025_1() {
    auto_01(Weg::Fenster, &fahrt_gehalten(), None).erwarte_bestanden();
}

/// Bounce, 1 → 0 → 1 mit Stille von Takt 0,5 bis 1,5.
#[test]
fn auto_01_bounce_bis_stille() {
    auto_01(Weg::Bounce, &fahrt_bis_stille(), None).erwarte_bestanden();
}

/// Live-Fenster, dieselbe Fahrt bis auf Stille.
#[test]
fn auto_01_fenster_bis_stille() {
    auto_01(Weg::Fenster, &fahrt_bis_stille(), None).erwarte_bestanden();
}

/// Exponentiell: 1 → 0 über eine Sekunde (Orakel: die normierte Rampe, beide Enden exakt), dann linear zurück. Die
/// dritte Kurve des Dokuments (`linear`, `gehalten`, `exponentiell`) am Ton.
#[test]
fn auto_01_bounce_und_fenster_exponentiell() {
    for weg in [Weg::Bounce, Weg::Fenster] {
        auto_01(weg, &fahrt_exponentiell(), None).erwarte_bestanden();
    }
}

/// 1 → 0,3 über eine Sekunde exponentiell, dann linear zurück: der tiefste Punkt ist nicht Stille, und die Probezeiten
/// liegen auf der Krümmung (nicht auf den Stützstellen und nicht in der Mitte).
fn fahrt_exponentiell() -> Fahrt {
    Fahrt {
        name: "exponentiell",
        punkte: vec![
            (0.0, 1.0, "exponentiell"),
            (1.0, 0.3, "linear"),
            (2.0, 1.0, "linear"),
        ],
        proben: vec![0.25, 0.5, 0.75, 1.5],
    }
}

/// Live und Export hören dieselbe Fahrt: Der Bounce und das Live-Fenster, Frame für Frame, für jede Fahrt.
/// Beide rechnen den Faktor aus derselben Zeile (`Pegelbahn::faktor_bei`) in derselben Reihenfolge der
/// Multiplikationen; erwartet ist der Höchstfehler des Testvertrags (1e-6), gemessen wird der exakte Wert.
#[test]
fn auto_01_fenster_und_bounce_sind_gleich() {
    let q = quelle();
    let ordner = neuer_ordner("bitgleich");
    let pfad = ordner.join("quelle.wav");
    schreibe_quelle(&pfad, &q);
    for fahrt in [
        fahrt_linear(),
        fahrt_gehalten(),
        fahrt_bis_stille(),
        fahrt_exponentiell(),
    ] {
        let a = mit_fahrt(auftrag(pfad.clone(), None), &fahrt);
        let bounce = hole_links(Weg::Bounce, &q, &a);
        let fenster = hole_links(Weg::Fenster, &q, &a);
        assert_eq!(bounce.len(), fenster.len(), "{}: gleiche Länge", fahrt.name);
        let schlimmster = bounce
            .iter()
            .zip(&fenster)
            .map(|(x, y)| (x - y).abs())
            .fold(0.0f32, f32::max);
        eprintln!(
            "({}): Bounce gegen Fenster, größter Unterschied {schlimmster:.3e} über {} Frames",
            fahrt.name,
            bounce.len()
        );
        assert!(
            schlimmster <= 1e-6,
            "{}: Live und Export weichen ab: {schlimmster:.3e}",
            fahrt.name
        );
        // Positivkontrolle: Die Fahrt ist da (ohne sie wäre der Vergleich zweier gleicher Töne trivial).
        let ohne = hole_links(
            Weg::Bounce,
            &q,
            &Auftrag {
                spuren: vec![Spur {
                    pan: -1.0,
                    ..Spur::default()
                }],
                ..a.clone()
            },
        );
        let unterschied = bounce
            .iter()
            .zip(&ohne)
            .map(|(x, y)| (x - y).abs())
            .fold(0.0f32, f32::max);
        assert!(
            unterschied > 0.05,
            "{}: Die Fahrt ändert den Ton nicht (größter Unterschied zur Fläche ohne Fahrt {unterschied})",
            fahrt.name
        );
    }
}

/// Die Fahrt hängt nicht vom Blockzuschnitt ab: Der Abspielkopf rechnet in Fenstern, und ein Fenster, das
/// irgendwo beginnt, klingt wie ein Lauf von Frame 0. Verglichen wird das Live-Fenster in Stücken (31, 480, 2
/// 048, 7 777 Frames — keine davon teilt die andere) mit dem Fenster in einem Zug, Bit für Bit.
#[test]
fn auto_01_die_fahrt_haengt_nicht_vom_blockzuschnitt_ab() {
    let q = quelle();
    let ordner = neuer_ordner("bloecke");
    let pfad = ordner.join("quelle.wav");
    schreibe_quelle(&pfad, &q);
    let fahrt = fahrt_exponentiell();
    let a = mit_fahrt(auftrag(pfad, None), &fahrt);
    let ganz = hole_links(Weg::Fenster, &q, &a);
    let liste = baue(&a).expect("die Fläche ließ sich bauen");
    let quellen: Vec<Quelle> = liste
        .clips
        .iter()
        .map(|c| Quelle::binde(c, q.track(), RATE))
        .collect();
    for stueck in [31usize, 480, 2_048, 7_777] {
        let mut ketten = Ketten::neu(&liste.ketten, liste.abtastrate, 0);
        let mut alles = vec![0.0f32; liste.frames * 2];
        let mut ab = 0;
        while ab < liste.frames {
            let n = stueck.min(liste.frames - ab);
            rendere_fenster(
                &liste,
                &quellen,
                ab,
                &mut alles[ab * 2..(ab + n) * 2],
                &mut ketten,
            );
            ab += n;
        }
        let in_stuecken = kanal_aus(&alles, 2, 0);
        assert!(
            ganz.iter()
                .zip(&in_stuecken)
                .all(|(x, y)| x.to_bits() == y.to_bits()),
            "Stücke zu {stueck} Frames klingen anders als ein Lauf in einem Zug"
        );
    }
}

/// Ein Bereichsexport rechnet an derselben Stelle denselben Wert wie der volle: Ein Ausschnitt ab Takt 0,75 bis
/// 1,25 (um den tiefsten Punkt der Fahrt) ist der Ausschnitt des vollen Exports, Bit für Bit — die Fahrt kommt aus
/// der absoluten Zeit der Fläche, nicht aus der des Ausschnitts.
#[test]
fn auto_01_ein_bereich_ist_der_ausschnitt_des_vollen_exports() {
    let q = quelle();
    let ordner = neuer_ordner("bereich");
    let pfad = ordner.join("quelle.wav");
    schreibe_quelle(&pfad, &q);
    let a = mit_fahrt(auftrag(pfad, None), &fahrt_exponentiell());
    let voll = schnitt::rendere(&a).expect("der volle Bounce");
    let teil = schnitt::rendere_ausschnitt(
        &a,
        schnitt::Wahl {
            bereich: Some(schnitt::Bereich {
                von_takt: 0.75,
                bis_takt: 1.25,
            }),
            nur_spur: None,
        },
    )
    .expect("der Bereich");
    let von = (0.75 * je_takt()).round() as usize;
    let n = teil.pcm.len() / 2;
    assert!(
        n as f64 > 0.4 * je_takt(),
        "der Bereich ist ein halber Takt lang (eine halbe Sekunde): {n} Frames"
    );
    let gleich = (0..n * 2).all(|i| voll.pcm[von * 2 + i].to_bits() == teil.pcm[i].to_bits());
    assert!(
        gleich,
        "ein Bereichsexport weicht vom Ausschnitt des vollen Exports ab"
    );
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Selbsttests
// ═════════════════════════════════════════════════════════════════════════════════════

/// Das Orakel rechnet die Fahrten, wie die Bahn sie beschreibt: die Stützstellen, die Mitte, den
/// gehaltenen Wert und den Rand.
#[test]
fn selbsttest_das_orakel_rechnet_linear_und_gehalten() {
    let l = fahrt_linear();
    assert!((erwartet_gain(&l, 0.0) - 1.0).abs() < 1e-12);
    assert!((erwartet_gain(&l, 0.5) - 0.625).abs() < 1e-12);
    assert!((erwartet_gain(&l, 1.0) - 0.25).abs() < 1e-12);
    assert!((erwartet_gain(&l, 1.5) - 0.625).abs() < 1e-12);
    assert!((erwartet_gain(&l, 2.0) - 1.0).abs() < 1e-12);
    assert!(
        (erwartet_gain(&l, 5.0) - 1.0).abs() < 1e-12,
        "hinter dem letzten Punkt gilt sein Wert"
    );
    let g = fahrt_gehalten();
    assert!(
        (erwartet_gain(&g, 0.99) - 1.0).abs() < 1e-12,
        "bis zum nächsten Punkt bleibt der Wert"
    );
    assert!((erwartet_gain(&g, 1.25) - 0.25).abs() < 1e-12);
    assert!((erwartet_gain(&g, 1.75) - 0.25).abs() < 1e-12);
    let s = fahrt_bis_stille();
    assert_eq!(erwartet_gain(&s, 1.0), 0.0);
    assert!((erwartet_gain(&s, 0.25) - 0.5).abs() < 1e-12);
    // Der Fensterwert: auf einem geraden Stück der Wert in der Mitte, am Knick der V-Form darüber (+0,26 dB). Die
    // Mitte des Fensters (1 920 Frames ab `mitte − 960`) liegt einen halben Frame vor der Probezeit — bei der Steigung
    // 0,75 je Takt sind das 7,8e-6.
    assert!((erwartet_gain_im_fenster(&l, 0.5) - 0.625).abs() < 1e-4);
    assert!(
        (erwartet_gain_im_fenster(&l, 1.0) - 0.2575).abs() < 1e-4,
        "am Knick sieht das Fenster {}, nicht 0,25",
        erwartet_gain_im_fenster(&l, 1.0)
    );
    assert_eq!(
        erwartet_gain_im_fenster(&s, 1.0),
        0.0,
        "mitten in der Stille"
    );
    // Dasselbe in dB.
    assert!((dbfs(0.625) + 4.0824).abs() < 1e-3);
    assert!((dbfs(0.25) + 12.0412).abs() < 1e-3);
    assert!((dbfs(faktor_aus_dbfs(-6.0)) + 6.0).abs() < 1e-9);
}

/// Die Messung findet eine bekannte Hüllkurve: Ein Ton, den der Test selbst mit 0,625 multipliziert,
/// misst sich als −4,08 dB — an jeder Stelle.
#[test]
fn selbsttest_der_pegelmesser_findet_eine_bekannte_huellkurve() {
    let q = quelle();
    let links = q.kanal(0);
    let leiser: Vec<f32> = links.iter().map(|x| x * 0.625).collect();
    for takt in [0.5, 1.0, 1.5] {
        let db = pegel_gegen_quelle_db(&leiser, &links, takt);
        assert!((db + 4.0824).abs() < 1e-3, "Takt {takt}: {db} dB");
    }
    // Und gleich bleibt gleich: 0 dB.
    assert!(pegel_gegen_quelle_db(&links, &links, 1.0).abs() < 1e-9);
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Die Fahrt als Wert: dieselbe Auswertung wie das Dokument, und was keine Fahrt ist
// ═════════════════════════════════════════════════════════════════════════════════════

/// Die Auswertung der Engine ist die des Dokuments (`projekt::automation::wert_zur_zeit`): Über vier Takte in
/// Schritten von 1/3 840 Takt (genau ein Tick, damit die Zeit des Dokuments und die der Fahrt denselben Wert tragen),
/// auf den Stützstellen, dazwischen und dahinter, für alle drei Kurven — der Unterschied bleibt unter 1e-6 (Rundung
/// auf `f32`). Ohne diese Probe könnte die Fahrt, die man hört, eine andere sein als die, die man gezeichnet hat.
#[test]
fn die_auswertung_ist_die_des_dokuments() {
    // (Takt, Wert), alle auf dem Tick-Raster.
    let punkte = [
        (0.0, 1.0),
        (0.3125, 0.2),
        (0.34375, 0.9),
        (1.0, 0.0),
        (1.703125, 0.55),
        (2.0, 1.0),
        (3.5, 0.4),
    ];
    for kurve in ["linear", "gehalten", "exponentiell"] {
        let lane = AutomationLane {
            id: ObjectId("spur0:auto:spurPegel".into()),
            target_id: ObjectId("spur0".into()),
            effect_id: None,
            rhythmus: None,
            parameter: "spurPegel".into(),
            enabled: true,
            mode: AutomationMode::Read,
            points: punkte
                .iter()
                .enumerate()
                .map(|(i, (takt, wert))| AutomationPoint {
                    id: ObjectId(format!("p{i}")),
                    at: MusicalTime::from_quarters(takt * 4.0).expect("Zeit im Bereich"),
                    value: *wert,
                    curve: kurve.to_string(),
                })
                .collect(),
        };
        let bahn = Pegelbahn::aus_lane(&lane).expect("eine Fahrt");
        let mut schlimmster = 0.0f64;
        for k in 0..=(3_840 * 4) {
            let takt = f64::from(k) / 3_840.0;
            let at = MusicalTime::from_quarters(takt * 4.0).expect("Zeit im Bereich");
            let im_dokument = wert_zur_zeit(&lane.points, at).expect("die Bahn hat Punkte");
            schlimmster = schlimmster.max((f64::from(bahn.faktor(takt)) - im_dokument).abs());
        }
        eprintln!("({kurve}): Fahrt gegen Dokument, größter Unterschied {schlimmster:.2e}");
        assert!(
            schlimmster < 1e-6,
            "{kurve}: Die Fahrt der Engine weicht vom Dokument ab: {schlimmster:.2e}"
        );
    }
    // Eine ausgeschaltete Spur und ein fremder Parameter bestimmen nichts.
    let mut aus = lane_aus(&fahrt_linear());
    aus.enabled = false;
    assert!(Pegelbahn::aus_lane(&aus).is_none(), "ausgeschaltet");
    let mut fremd = lane_aus(&fahrt_linear());
    fremd.parameter = "fader".into();
    assert!(Pegelbahn::aus_lane(&fremd).is_none(), "fremder Parameter");
}

/// Was keine Fahrt ist, wird abgewiesen — nicht stumm verworfen — und was eine ist, wird geordnet und geklemmt:
/// keine Punkte, ein Takt oder Wert ohne endliche Zahl, mehr als 256 Punkte; unsortierte Punkte werden nach Takt
/// geordnet, auf demselben Takt gewinnt der letzte, Werte außerhalb von 0 bis 1 werden geklemmt. Eine Spur ohne
/// Fahrt hat den Faktor 1, und auf einer eingefrorenen Spur gilt die Fahrt nicht (der Stem trägt sie).
#[test]
fn die_fahrt_weist_ab_was_keine_ist_und_ordnet_was_eine_ist() {
    use crate::schnitt::{BAHN_PUNKTE_MAX, BahnPunkt, spurbahn};
    let linear = crate::projekt::automation::Kurve::Linear;
    let punkt = |takt: f64, wert: f32| BahnPunkt {
        takt,
        wert,
        kurve: linear,
    };
    assert!(Pegelbahn::neu([]).is_err(), "keine Punkte");
    assert!(Pegelbahn::neu([punkt(f64::NAN, 1.0)]).is_err(), "Takt NaN");
    assert!(
        Pegelbahn::neu([punkt(0.0, f32::INFINITY)]).is_err(),
        "Wert unendlich"
    );
    let zu_viele: Vec<BahnPunkt> = (0..=BAHN_PUNKTE_MAX)
        .map(|i| punkt(i as f64, 0.5))
        .collect();
    assert!(Pegelbahn::neu(zu_viele).is_err(), "257 Punkte");
    let genau: Vec<BahnPunkt> = (0..BAHN_PUNKTE_MAX).map(|i| punkt(i as f64, 0.5)).collect();
    assert_eq!(
        Pegelbahn::neu(genau).expect("256 gehen").punkte().len(),
        BAHN_PUNKTE_MAX
    );

    // Geordnet, der letzte auf demselben Takt gewinnt, geklemmt.
    let bahn = Pegelbahn::neu([
        punkt(2.0, 7.0),
        punkt(1.0, 0.25),
        punkt(1.0, 0.5),
        punkt(0.0, -3.0),
    ])
    .expect("eine Fahrt");
    let takte: Vec<f64> = bahn.punkte().iter().map(|p| p.takt).collect();
    assert_eq!(takte, [0.0, 1.0, 2.0], "nach Takt geordnet, ohne Doppelten");
    assert_eq!(bahn.punkte()[1].wert, 0.5, "der letzte auf Takt 1 gewinnt");
    assert_eq!(bahn.punkte()[0].wert, 0.0, "−3 wird auf 0 geklemmt");
    assert_eq!(bahn.punkte()[2].wert, 1.0, "7 wird auf 1 geklemmt");

    // Keine Fahrt ist der Faktor 1; eine eingefrorene Spur bekommt keine.
    assert_eq!(Pegelbahn::default().faktor(0.5), 1.0);
    let spur = Spur {
        pegelbahn: bahn,
        ..Spur::default()
    };
    assert!(spurbahn(&spur).is_some(), "die Spur fährt");
    assert!(
        spurbahn(&Spur {
            eingefroren: true,
            ..spur
        })
        .is_none(),
        "eine eingefrorene Spur fährt nicht"
    );
    assert!(spurbahn(&Spur::default()).is_none(), "ohne Fahrt keine");
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Hand und Fahrt zugleich — genau ein Schreiber, der Istwert springt nicht
// ═════════════════════════════════════════════════════════════════════════════════════

/// Was gilt? Der Vertrag: genau ein Schreiber zu jeder Zeit — die Hand in ihrer Strecke, die Fahrt sonst —, der
/// Istwert springt nicht (er gleitet über [`HAND_RAMPE_FRAMES`]), und Bounce und Abspielkopf rechnen es aus
/// derselben Funktion (`Pegelbahn::wirksam`). Die Modi (Read, Touch, Latch, Write) bleiben beim `Aufzeichner`
/// des Dokuments; die Wiedergabe kennt nur seine Strecken.
mod auto_02 {
    use super::*;
    use crate::projekt::automation::{Aufzeichner, Zustaendigkeit};
    use crate::schnitt::{HAND_MUTANT, HAND_RAMPE_FRAMES, PegelHand, PegelSchreiber};

    /// Die Fahrt 1 → 0,25 → 1 (linear) als Bahn der Spur, mit oder ohne Hand.
    fn bahn_mit(hand: Option<PegelHand>) -> Pegelbahn {
        let bahn = Pegelbahn::aus_lane(&lane_aus(&fahrt_linear())).expect("die Fahrt hat Punkte");
        match hand {
            Some(h) => bahn.mit_hand(h),
            None => bahn,
        }
    }

    /// Die Hand der Probe: Wert 0,6 von Takt 0,5 bis Takt 1,0 (Touch).
    fn touch_hand() -> PegelHand {
        PegelHand::neu(0.6, 0.5, Some(1.0)).expect("eine Strecke")
    }

    /// `faktor_bei` ist `Pegelbahn::faktor` an `frame / je_takt`, der Schreiber ist die Fahrt, Soll gleich Ist.
    #[test]
    fn ohne_hand_ist_die_fahrt_bit_fuer_bit_wie_vorher() {
        let je = je_takt();
        let bahn = bahn_mit(None);
        for n in (0..2 * je as usize).step_by(7) {
            let w = bahn.wirksam(n, je);
            assert_eq!(
                bahn.faktor_bei(n, je).to_bits(),
                bahn.faktor(n as f64 / je).to_bits(),
                "Frame {n}: ohne Hand weicht der Faktor von der Fahrt ab"
            );
            assert_eq!(w.schreiber, PegelSchreiber::Fahrt, "Frame {n}");
            assert_eq!(w.soll.to_bits(), w.ist.to_bits(), "Frame {n}");
        }
    }

    fn lauf_der_hand(mutant: u8) -> (usize, f32) {
        HAND_MUTANT.with(|m| m.set(mutant));
        let je = je_takt();
        let bahn = bahn_mit(Some(touch_hand()));
        let (von, bis) = ((0.5 * je) as usize, (1.0 * je) as usize);
        let mut falsche = 0usize;
        let mut groesster = 0.0f32;
        let mut vorher = bahn.wirksam(0, je);
        for n in 1..(2.0 * je) as usize {
            let w = bahn.wirksam(n, je);
            let soll_hand = (von..bis).contains(&n);
            if (w.schreiber == PegelSchreiber::Hand) != soll_hand {
                falsche += 1;
            }
            groesster = groesster.max((w.ist - vorher.ist).abs());
            vorher = w;
        }
        HAND_MUTANT.with(|m| m.set(0));
        (falsche, groesster)
    }

    /// Genau ein Schreiber, und der Istwert springt nicht: In der Strecke schreibt die Hand — und nur dort —, und
    /// über die Ränder der Strecke ändert sich der Faktor je Frame höchstens um die Rampe (0,35 Unterschied zwischen
    /// Hand und Fahrt am Ende, geteilt durch 960 Frames, dazu der Anstieg der Fahrt: 4e-4; die Grenze 5e-4).
    #[test]
    fn genau_ein_schreiber_und_der_istwert_springt_nicht() {
        let (falsche, groesster) = lauf_der_hand(0);
        eprintln!(
            "(Touch 0,5 bis 1,0, Wert 0,6): falsche Schreiber {falsche}, größter Schritt des Istwerts {groesster:.3e} (Rampe {HAND_RAMPE_FRAMES} Frames)"
        );
        assert_eq!(
            falsche, 0,
            "Der Schreiber ist nicht genau die Hand in ihrer Strecke"
        );
        assert!(
            groesster <= 5e-4,
            "Der Istwert springt: größter Schritt {groesster:.3e}"
        );
        let (_, ohne_rampe) = lauf_der_hand(1);
        assert!(
            ohne_rampe > 0.3,
            "Mutant ohne Rampe: Der Istwert muss am Rand springen (0,35), gemessen {ohne_rampe}"
        );
        let (fahrt_gewinnt, _) = lauf_der_hand(2);
        assert!(
            fahrt_gewinnt > 20_000,
            "Mutant Fahrt gewinnt: Die Hand darf nie schreiben, falsche Schreiber {fahrt_gewinnt}"
        );
    }

    /// Eine Geste, wie die Hand sie macht: berühren bei Takt 0,5, ändern bei 0,75, loslassen bei 1,0, der Transport
    /// hält bei 2,0 — und die Strecken, in denen der `Aufzeichner` die Hand zuständig nennt, je Modus. Die Regel
    /// kommt aus `projekt::automation`, nicht aus einer Kopie.
    fn strecken_aus_der_geste(modus: AutomationMode) -> Vec<(f64, Option<f64>)> {
        #[derive(Clone, Copy)]
        enum Schritt {
            Zeit,
            Beruehre(f64),
            Aendere(f64),
            Loslassen,
            Stopp,
        }
        let geste = [
            (0.0, Schritt::Zeit),
            (0.5, Schritt::Beruehre(0.8)),
            (0.75, Schritt::Aendere(0.6)),
            (1.0, Schritt::Loslassen),
            (2.0, Schritt::Stopp),
        ];
        let at = |t: f64| MusicalTime::from_quarters(t * 4.0).expect("Zeit im Bereich");
        let mut a = Aufzeichner::neu(modus);
        let mut strecken = Vec::new();
        let mut seit: Option<f64> = None;
        for (t, schritt) in geste {
            match schritt {
                Schritt::Zeit => a.zeit(at(t)),
                Schritt::Beruehre(w) => a.beruehre(at(t), w),
                Schritt::Aendere(w) => a.aendere(at(t), w),
                Schritt::Loslassen => a.loslassen(at(t)),
                Schritt::Stopp => a.transport_stop(),
            }
            let manuell = a.zustaendigkeit() == Zustaendigkeit::Manuell;
            match (seit, manuell) {
                (None, true) => seit = Some(t),
                (Some(von), false) => {
                    strecken.push((von, Some(t)));
                    seit = None;
                }
                _ => {}
            }
        }
        if let Some(von) = seit {
            strecken.push((von, None));
        }
        strecken
    }

    /// Die vier Modi, bis in den Ton: Dieselbe Geste ergibt je Modus eine andere Strecke.
    #[test]
    fn die_vier_modi_werden_strecken_und_die_wiedergabe_folgt_ihnen() {
        let je = je_takt();
        // (Modus, erwartete Strecken, Schreiber bei Takt 0,25 / 0,75 / 1,5)
        let faelle = [
            (AutomationMode::Read, vec![], [false, false, false]),
            (
                AutomationMode::Touch,
                vec![(0.5, Some(1.0))],
                [false, true, false],
            ),
            (
                AutomationMode::Latch,
                vec![(0.5, Some(2.0))],
                [false, true, true],
            ),
            (
                AutomationMode::Write,
                vec![(0.0, Some(2.0))],
                [true, true, true],
            ),
        ];
        for (modus, soll_strecken, hand_bei) in faelle {
            let strecken = strecken_aus_der_geste(modus);
            assert_eq!(
                strecken, soll_strecken,
                "{modus:?}: die Strecken der Zuständigkeit"
            );
            let mut bahn = bahn_mit(None);
            if let Some(&(von, bis)) = strecken.first() {
                bahn = bahn.mit_hand(PegelHand::neu(0.6, von, bis).expect("eine Strecke"));
            }
            for (t, soll_hand) in [0.25, 0.75, 1.5].into_iter().zip(hand_bei) {
                let w = bahn.wirksam((t * je) as usize, je);
                assert_eq!(
                    w.schreiber == PegelSchreiber::Hand,
                    soll_hand,
                    "{modus:?} bei Takt {t}: der Schreiber"
                );
                let erwartet = if soll_hand {
                    0.6
                } else {
                    erwartet_gain(&fahrt_linear(), t) as f32
                };
                assert!(
                    (w.ist - erwartet).abs() < 1e-5,
                    "{modus:?} bei Takt {t}: Istwert {} statt {erwartet}",
                    w.ist
                );
            }
        }
    }

    /// Live und Export hören dieselbe Hand: Bounce und Live-Fenster, Frame für Frame, und das Fenster in Stücken zu
    /// 31, 480 und 2 048 Frames — Bit für Bit. Dazu der Pegel am PCM gegen das Soll: Bei Takt 0,25 die Fahrt
    /// (0,8125), bei 0,75 in der Strecke die Hand (0,6, die Fahrt wäre 0,4375), bei 1,5 wieder die Fahrt (0,625).
    #[test]
    fn live_und_export_hoeren_dieselbe_hand_und_sie_gewinnt_in_ihrer_strecke() {
        let q = quelle();
        let ordner = neuer_ordner("hand");
        let pfad = ordner.join("quelle.wav");
        schreibe_quelle(&pfad, &q);
        let mut a = mit_fahrt(auftrag(pfad, None), &fahrt_linear());
        a.spuren[0].pegelbahn = a.spuren[0].pegelbahn.mit_hand(touch_hand());

        let bounce = hole_links(Weg::Bounce, &q, &a);
        let fenster = hole_links(Weg::Fenster, &q, &a);
        assert_eq!(bounce.len(), fenster.len());
        let schlimmster = bounce
            .iter()
            .zip(&fenster)
            .map(|(x, y)| (x - y).abs())
            .fold(0.0f32, f32::max);
        eprintln!(
            "Bounce gegen Fenster, größter Unterschied {schlimmster:.3e} über {} Frames",
            bounce.len()
        );
        assert!(
            schlimmster <= 1e-6,
            "Live und Export weichen ab: {schlimmster:.3e}"
        );

        // Der Pegel am PCM gegen das Soll (die Fahrt von Hand gerechnet, die Hand ihr Wert).
        let quelle_links = q.kanal(0);
        let proben = [
            (0.25, 1.0 - 0.75 * 0.25),
            (0.75, 0.6),
            (1.5, 0.25 + 0.75 * 0.5),
        ];
        for (t, gain) in proben {
            let ist = pegel_gegen_quelle_db(&bounce, &quelle_links, t);
            let soll = dbfs(gain);
            eprintln!("Takt {t}: erwartet {soll:.4} dB, gemessen {ist:.4} dB");
            assert!(
                (ist - soll).abs() <= AUTO_PEGELFEHLER_DB,
                "Takt {t}: erwartet {soll:.4} dB, gemessen {ist:.4} dB"
            );
        }

        // Das Fenster in Stücken ist das Fenster in einem Zug.
        let liste = baue(&a).expect("die Fläche ließ sich bauen");
        let quellen: Vec<Quelle> = liste
            .clips
            .iter()
            .map(|c| Quelle::binde(c, q.track(), RATE))
            .collect();
        for stueck in [31usize, 480, 2_048] {
            let mut ketten = Ketten::neu(&liste.ketten, liste.abtastrate, 0);
            let mut alles = vec![0.0f32; liste.frames * 2];
            let mut ab = 0;
            while ab < liste.frames {
                let n = stueck.min(liste.frames - ab);
                rendere_fenster(
                    &liste,
                    &quellen,
                    ab,
                    &mut alles[ab * 2..(ab + n) * 2],
                    &mut ketten,
                );
                ab += n;
            }
            let in_stuecken = kanal_aus(&alles, 2, 0);
            assert!(
                fenster
                    .iter()
                    .zip(&in_stuecken)
                    .all(|(x, y)| x.to_bits() == y.to_bits()),
                "Stücke zu {stueck} Frames klingen anders als ein Lauf in einem Zug"
            );
        }

        HAND_MUTANT.with(|m| m.set(2));
        let mutant = hole_links(Weg::Bounce, &q, &a);
        HAND_MUTANT.with(|m| m.set(0));
        let fehler = (pegel_gegen_quelle_db(&mutant, &quelle_links, 0.75) - dbfs(0.6)).abs();
        eprintln!("(Mutant, die Fahrt gewinnt): Pegelfehler bei Takt 0,75: {fehler:.3} dB");
        assert!(
            fehler > 2.0,
            "Der Mutant (die Fahrt gewinnt) müsste die Hand überhören: {fehler} dB"
        );
    }
}
