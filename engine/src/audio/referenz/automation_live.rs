//! Live, Bounce und Freeze hören dieselbe Fahrt — am Produktionspfad des Abspielkopfs.
//!
//! Die Fälle in `automation.rs` vergleichen den Bounce mit `schnitt_spieler::rendere_fenster`, der Rechnung, die der
//! Renderer-Thread je Block ruft. Hier spielen Renderer und Abspielkopf mit den echten Funktionen
//! ([`crate::schnitt_renderer::gleichschritt`]), in Callbacks wechselnder Größe von 1 bis 7 777 Frames, und das
//! Ergebnis wird Frame für Frame gegen den Bounce gehalten — dieselbe Fläche, dasselbe Material, dieselbe absolute
//! Zeitleiste.
//!
//! Der Vertrag:
//!
//! * Nach dem Anlauf der Hülle (der Start rampt 5 ms, eingerastet nach höchstens [`ANLAUF_MAX`] Frames) ist jeder
//!   gespielte Frame Bit für Bit der Frame des Bounce an derselben Position.

use super::export::{neuer_ordner, schreibe_quelle};
use super::fixtures::{Fixture, q03, q04_ton};
use super::messung::{dbfs, kanal_aus, rms_dbfs, sinus_fit, verhaeltnis_db};
use super::vertrag::{
    AUTO_PEGELFEHLER_DB, BLOCKGROESSEN, RATE_HAUPT, SEED, SUM_STILL_DBFS, WECHSELPLAN,
    ZEITFEHLER_FRAMES,
};
use crate::projekt::automation::Kurve;
use crate::schnitt::{self, Auftrag, BahnPunkt, Clip, PegelHand, Pegelbahn, Spur};
use crate::schnitt_renderer::gleichschritt::{self, CALLBACKS_GEMISCHT, Lauf};
use crate::schnitt_spieler::{Quelle, baue};

const RATE: u32 = RATE_HAUPT;
/// 240 BPM: ein Takt ist eine Sekunde (48 000 Frames).
const TEMPO: f64 = 240.0;
/// Die Fläche: vier Takte.
const TAKTE: f64 = 4.0;
const TON_HZ: f64 = 1_000.0;
const TON_DBFS: f64 = -6.0;
/// Bis hierhin darf die Hülle des Starts rampen; danach muss jeder Frame bitgleich sein. Die Hülle hat 5 ms
/// Zeitkonstante und rastet nach rund 2 200 Frames ein (`audio/schnitt.rs`); dazu kommt höchstens ein Block Wartezeit
/// auf den ersten Block der Epoche (Position steht, zählt nicht).
const ANLAUF_MAX: usize = 3_000;

fn je_takt() -> f64 {
    schnitt::samples_je_takt(TEMPO, RATE).expect("ein brauchbares Tempo")
}

fn flaeche_frames() -> usize {
    (TAKTE * je_takt()).round() as usize
}

fn punkt(takt: f64, wert: f32, kurve: Kurve) -> BahnPunkt {
    BahnPunkt { takt, wert, kurve }
}

/// 1 → 0,25 → 1, dann bis Stille (2,5 bis 3,25) und zurück auf 1 bei 3,75.
fn fahrt_auto01() -> Pegelbahn {
    let l = Kurve::Linear;
    Pegelbahn::neu([
        punkt(0.0, 1.0, l),
        punkt(1.0, 0.25, l),
        punkt(2.0, 1.0, l),
        punkt(2.5, 0.0, l),
        punkt(3.25, 0.0, l),
        punkt(3.75, 1.0, l),
    ])
    .expect("eine Fahrt")
}

/// Das Soll der Fahrt [`fahrt_auto01`] als Funktion der Zeit, von Hand.
fn soll_auto01(takt: f64) -> f64 {
    let stueck = |t: f64, a: (f64, f64), b: (f64, f64)| a.1 + (b.1 - a.1) * (t - a.0) / (b.0 - a.0);
    match takt {
        t if t < 1.0 => stueck(t, (0.0, 1.0), (1.0, 0.25)),
        t if t < 2.0 => stueck(t, (1.0, 0.25), (2.0, 1.0)),
        t if t < 2.5 => stueck(t, (2.0, 1.0), (2.5, 0.0)),
        t if t < 3.25 => 0.0,
        t if t < 3.75 => stueck(t, (3.25, 0.0), (3.75, 1.0)),
        _ => 1.0,
    }
}

/// Gehaltene Sprünge genau auf Grenzen der Renderblöcke (2 048 Frames): Frame 49 152 (Block 24), 98 304 (Block 48)
/// und 147 456 (Block 72). Dazu ein linearer Schluss, der quer über Callbackgrenzen läuft.
fn fahrt_blockgrenzen() -> Pegelbahn {
    let g = Kurve::Gehalten;
    let je = je_takt();
    Pegelbahn::neu([
        punkt(0.0, 1.0, g),
        punkt(49_152.0 / je, 0.25, g),
        punkt(98_304.0 / je, 0.5, g),
        punkt(147_456.0 / je, 0.0, g),
        punkt(3.5, 0.0, Kurve::Linear),
        punkt(4.0, 1.0, Kurve::Linear),
    ])
    .expect("eine Fahrt")
}

/// Die Fahrt mit einer Hand darin (Touch von Takt 0,5 bis 1,0 auf 0,6) — die Hand ist Teil der Bahn und läuft
/// denselben Weg.
fn fahrt_mit_hand() -> Pegelbahn {
    fahrt_auto01().mit_hand(PegelHand::neu(0.6, 0.5, Some(1.0)).expect("eine Strecke"))
}

fn quelle() -> Fixture {
    q04_ton(RATE, flaeche_frames(), TON_HZ, TON_DBFS)
}

fn clip(pfad: std::path::PathBuf, spur: usize) -> Clip {
    Clip {
        pfad,
        start_takt: 0.0,
        laenge_takte: TAKTE,
        quelle_start_s: 0.0,
        gain: 1.0,
        spur,
        einblend_takte: 0.0,
        ausblend_takte: 0.0,
        einblend_kurve: None,
        ausblend_kurve: None,
        dehnung: 1.0,
        lokaler_warp: None,
    }
}

/// Zwei Spuren aus derselben Quelle: Spur 1 hart links, ohne Fahrt (die Kontrolle: links muss die Quelle
/// bleiben), Spur 2 hart rechts mit der Fahrt.
fn auftrag(pfad: &std::path::Path, fahrt: Option<Pegelbahn>, fahrt_an: usize) -> Auftrag {
    let mut spuren = vec![
        Spur {
            pan: -1.0,
            ..Spur::default()
        },
        Spur {
            pan: 1.0,
            ..Spur::default()
        },
    ];
    if let Some(f) = fahrt {
        spuren[fahrt_an].pegelbahn = f;
    }
    Auftrag {
        tempo: TEMPO,
        abtastrate: RATE,
        clips: vec![clip(pfad.to_path_buf(), 0), clip(pfad.to_path_buf(), 1)],
        spuren,
        master_db: 0.0,
    }
}

/// Der Live-Lauf: dieselbe Fläche, wie der Handler sie baut (`schnitt_spieler::baue`), durch Renderer und Spieler.
/// `quellen_je_spur`: das Material je Spur (beim Freeze ist es auf der eingefrorenen Spur der Stem).
fn live(
    a: &Auftrag,
    quellen_je_spur: &[&Fixture],
    schleife: Option<(u64, u64)>,
    frames: usize,
) -> Lauf {
    let liste = baue(a).expect("die Fläche ließ sich bauen");
    let quellen: Vec<Quelle> = liste
        .clips
        .iter()
        .map(|c| Quelle::binde(c, quellen_je_spur[c.spur].track(), RATE))
        .collect();
    gleichschritt::spiele(liste, quellen, &CALLBACKS_GEMISCHT, frames, schleife)
}

#[derive(Debug, Default)]
struct Vergleich {
    /// Frames, deren Position vorrückte (gespielt).
    gespielt: usize,
    /// Davon im Anlauf (nicht bitgleich verlangt): bis hinter den letzten abweichenden der ersten [`ANLAUF_MAX`].
    im_anlauf: usize,
    /// Im Anlauf lauter als der Bounce (die Hülle steigt von null, also nie) — nur in den Positivfällen geprüft.
    anlauf_lauter: usize,
    /// Davon mit Bitgleichheit verglichen.
    verglichen: usize,
    /// Größte Abweichung eines verglichenen Samples vom Bounce.
    groesste_abweichung: f32,
    nicht_bitgleich: usize,
    sprungfehler: usize,
    naehte: usize,
}

/// Hält den Lauf Frame für Frame gegen `bounce` (Stereo verschachtelt, ab Position 0). Der Anlauf endet hinter dem
/// letzten nicht bitgleichen Frame unter den ersten [`ANLAUF_MAX`] gespielten (ein Nulldurchgang des Tons ist auch im
/// Anlauf zufällig bitgleich und beendet ihn nicht); danach muss jeder Frame bitgleich sein.
fn vergleiche(lauf: &Lauf, bounce: &[f32], schleife: Option<(u64, u64)>) -> Vergleich {
    let mut v = Vergleich::default();
    let mut erwartet: Option<u64> = None;
    // (l, r, Bounce l, Bounce r) je gespieltem Frame, in Spielreihenfolge.
    let mut gespielt: Vec<(f32, f32, f32, f32)> = Vec::with_capacity(lauf.ausgabe.len());
    for &(vor, nach, l, r) in &lauf.ausgabe {
        if nach == vor {
            continue; // Warten auf den ersten Block oder hinter dem Ende: nichts gespielt.
        }
        let pos = nach - 1;
        if let Some(e) = erwartet
            && pos != e
        {
            match schleife {
                Some((von, bis)) if e == bis && pos == von => v.naehte += 1,
                _ => v.sprungfehler += 1,
            }
        }
        erwartet = Some(nach);
        gespielt.push((l, r, bounce[pos as usize * 2], bounce[pos as usize * 2 + 1]));
    }
    let bitgleich = |&(l, r, bl, br): &(f32, f32, f32, f32)| {
        l.to_bits() == bl.to_bits() && r.to_bits() == br.to_bits()
    };
    let anlauf = gespielt
        .iter()
        .take(ANLAUF_MAX)
        .rposition(|f| !bitgleich(f))
        .map_or(0, |k| k + 1);
    v.gespielt = gespielt.len();
    v.im_anlauf = anlauf;
    for &(l, r, bl, br) in &gespielt[..anlauf] {
        if l.abs() > bl.abs() + 1e-7 || r.abs() > br.abs() + 1e-7 {
            v.anlauf_lauter += 1;
        }
    }
    for f in &gespielt[anlauf..] {
        v.verglichen += 1;
        let (l, r, bl, br) = *f;
        v.groesste_abweichung = v
            .groesste_abweichung
            .max((l - bl).abs().max((r - br).abs()));
        if !bitgleich(f) {
            v.nicht_bitgleich += 1;
        }
    }
    v
}

/// Ein ganzer Lauf über die Fläche.
fn ganzer_lauf() -> usize {
    flaeche_frames() + 8_192
}

/// Die Amplitude des Tons im 40-ms-Fenster um `takt`, gegen die Quelle, in dB — am rechten Kanal des Laufs (dort
/// klingt die Spur mit der Fahrt). Die Ausgabe wird dafür auf ihre Positionen gelegt (Stereo verschachtelt).
fn pegel_am_lauf_db(lauf: &Lauf, quelle_rechts: &[f32], takt: f64) -> f64 {
    let rechts = lauf_nach_position(lauf, 1);
    let mitte = (takt * je_takt()).round() as usize;
    let halb = (0.02 * f64::from(RATE)).round() as usize;
    let w = mitte - halb..mitte + halb;
    let (a, _) = sinus_fit(&rechts[w.clone()], TON_HZ, f64::from(RATE));
    let (q, _) = sinus_fit(&quelle_rechts[w], TON_HZ, f64::from(RATE));
    verhaeltnis_db(a, q)
}

/// Ein Kanal des Laufs, nach Position geordnet (die letzte Runde gewinnt bei einer Schleife).
fn lauf_nach_position(lauf: &Lauf, kanal: usize) -> Vec<f32> {
    let mut aus = vec![0.0f32; flaeche_frames()];
    for &(vor, nach, l, r) in &lauf.ausgabe {
        if nach != vor && (nach as usize) <= aus.len() {
            aus[nach as usize - 1] = if kanal == 0 { l } else { r };
        }
    }
    aus
}

/// Das Soll im 40-ms-Fenster: der Mittelwert der Hüllkurve (am Knick der V-Form liegt er über dem Wert auf dem Knick,
/// siehe `automation.rs::erwartet_gain_im_fenster`).
fn soll_im_fenster(soll: impl Fn(f64) -> f64, takt: f64) -> f64 {
    let je = je_takt();
    let mitte = (takt * je).round() as usize;
    let halb = (0.02 * f64::from(RATE)).round() as usize;
    let n = (2 * halb) as f64;
    (mitte - halb..mitte + halb)
        .map(|f| soll(f as f64 / je))
        .sum::<f64>()
        / n
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Live gegen Bounce
// ═════════════════════════════════════════════════════════════════════════════════════

#[test]
fn live_der_abspielkopf_spielt_die_fahrt_bit_fuer_bit_wie_der_bounce() {
    let q = quelle();
    let ordner = neuer_ordner("live");
    let pfad = ordner.join("quelle.wav");
    schreibe_quelle(&pfad, &q);
    let quelle_links = q.kanal(0);
    let quelle_rechts = q.kanal(1);
    for (name, fahrt) in [
        ("auto01", fahrt_auto01()),
        ("blockgrenzen", fahrt_blockgrenzen()),
        ("hand", fahrt_mit_hand()),
    ] {
        let a = auftrag(&pfad, Some(fahrt), 1);
        let bounce = schnitt::rendere(&a).expect("der Bounce").pcm;
        assert_eq!(
            bounce.len(),
            flaeche_frames() * 2,
            "{name}: Länge des Bounce"
        );
        let lauf = live(&a, &[&q, &q], None, ganzer_lauf());
        let v = vergleiche(&lauf, &bounce, None);
        eprintln!(
            "AUTOMATION live ({name}): {v:?}, Unterlauf {}",
            lauf.unterlauf
        );
        assert_eq!(
            v.gespielt,
            flaeche_frames(),
            "{name}: jede Position genau einmal"
        );
        assert_eq!(v.sprungfehler, 0, "{name}: kein Loch, kein doppelter Frame");
        assert_eq!(lauf.unterlauf, 0, "{name}: der Renderer kommt nach");
        assert_eq!(
            v.anlauf_lauter, 0,
            "{name}: im Anlauf lauter als der Bounce"
        );
        assert!(
            v.im_anlauf > 0,
            "{name}: der Start rampt (sonst misst der Anlauf nichts)"
        );
        assert_eq!(
            v.nicht_bitgleich, 0,
            "{name}: {} Samples weichen vom Bounce ab (größte {:.3e})",
            v.nicht_bitgleich, v.groesste_abweichung
        );
        assert_eq!(v.verglichen + v.im_anlauf, v.gespielt);
        // Die richtige Spur: links (Spur 1, ohne Fahrt) ist nach dem Anlauf Sample für Sample die Quelle — bis vor die
        // 5-ms-Randhülle am Ende des Clips (der Klickschutz an der echten Außenkante gehört zum Bounce wie zum Kopf).
        let links = lauf_nach_position(&lauf, 0);
        let (ab, bis) = (ANLAUF_MAX, flaeche_frames() - 600);
        assert!(
            links[ab..bis]
                .iter()
                .zip(&quelle_links[ab..bis])
                .all(|(x, y)| x.to_bits() == y.to_bits()),
            "{name}: die Spur ohne Fahrt weicht von der Quelle ab — die Fahrt liegt an der falschen Spur"
        );
    }

    let a = auftrag(&pfad, Some(fahrt_auto01()), 1);
    let lauf = live(&a, &[&q, &q], None, ganzer_lauf());
    for takt in [0.5, 1.0, 1.5, 3.5] {
        let soll = dbfs(soll_im_fenster(soll_auto01, takt));
        let ist = pegel_am_lauf_db(&lauf, &quelle_rechts, takt);
        eprintln!(
            "AUTOMATION live Fahrtprobe: Takt {takt}: Soll {soll:.3} dB, gemessen {ist:.3} dB"
        );
        assert!(
            (ist - soll).abs() <= AUTO_PEGELFEHLER_DB,
            "Takt {takt}: Soll {soll:.3} dB, am Abspielkopf {ist:.3} dB"
        );
    }
    let rechts = lauf_nach_position(&lauf, 1);
    for takt in [2.75, 3.0] {
        let mitte = (takt * je_takt()).round() as usize;
        let still = rms_dbfs(&rechts[mitte - 960..mitte + 960]);
        eprintln!("AUTOMATION live Fahrtprobe: Takt {takt}: {still:.1} dBFS");
        assert!(
            still <= SUM_STILL_DBFS,
            "Takt {takt}: die Fahrt bis Stille lässt am Abspielkopf {still:.1} dBFS durch"
        );
    }
}

/// Kontrollen des Melders: Er findet (1) die Fahrt, die nicht ankommt, und (2) die Fahrt an der falschen
/// Spur. Beide Läufe gehen durch denselben Produktionspfad; verglichen wird mit dem Bounce der richtigen
/// Fläche.
#[test]
fn live_gegenprobe_fehlende_fahrt_und_falsche_spur_werden_rot() {
    let q = quelle();
    let ordner = neuer_ordner("live-gegen");
    let pfad = ordner.join("quelle.wav");
    schreibe_quelle(&pfad, &q);
    let richtig = schnitt::rendere(&auftrag(&pfad, Some(fahrt_auto01()), 1))
        .expect("der Bounce")
        .pcm;
    // (1) Ohne Fahrt: der Abspielkopf hört den vollen Ton.
    let ohne = live(&auftrag(&pfad, None, 1), &[&q, &q], None, ganzer_lauf());
    let v = vergleiche(&ohne, &richtig, None);
    assert!(
        v.nicht_bitgleich > 100_000 && v.groesste_abweichung > 0.3,
        "ohne Fahrt muss der Melder rot werden: {v:?}"
    );
    let rechts = q.kanal(1);
    let fehler =
        (pegel_am_lauf_db(&ohne, &rechts, 1.0) - dbfs(soll_im_fenster(soll_auto01, 1.0))).abs();
    assert!(
        fehler > 10.0,
        "am Ton fehlen die −11,8 dB: Fehler {fehler:.2} dB"
    );
    // (2) Die Fahrt an Spur 1 statt Spur 2: links weicht von der Quelle ab, rechts folgt der Fahrt nicht.
    let falsch = live(
        &auftrag(&pfad, Some(fahrt_auto01()), 0),
        &[&q, &q],
        None,
        ganzer_lauf(),
    );
    let v = vergleiche(&falsch, &richtig, None);
    assert!(
        v.nicht_bitgleich > 100_000,
        "falsche Spur muss rot werden: {v:?}"
    );
    let links = lauf_nach_position(&falsch, 0);
    let quelle_links = q.kanal(0);
    let mitte = je_takt() as usize;
    assert!(
        (links[mitte] - quelle_links[mitte]).abs() > 1e-3
            || (links[mitte + 12] - quelle_links[mitte + 12]).abs() > 1e-3,
        "die Fahrt an der falschen Spur muss links zu sehen sein"
    );
}

/// Jeder gespielte Frame ist der Frame des Bounce an seiner Position: Die Fahrt folgt der absoluten Zeit der
/// Fläche, an der Naht beginnt sie wieder bei Takt 0,75. Die Naht ist ungerampt (der Ton läuft weiter, wo er aufhörte),
/// also auch dort Bit für Bit.
#[test]
fn live_die_fahrt_folgt_der_schleife_bit_fuer_bit() {
    let q = quelle();
    let ordner = neuer_ordner("live-schleife");
    let pfad = ordner.join("quelle.wav");
    schreibe_quelle(&pfad, &q);
    let a = auftrag(&pfad, Some(fahrt_auto01()), 1);
    let bounce = schnitt::rendere(&a).expect("der Bounce").pcm;
    let je = je_takt();
    let (von, bis) = ((0.75 * je).round() as u64, (1.25 * je).round() as u64);
    let runde = (bis - von) as usize;
    let frames = bis as usize + 3 * runde + 4_096;
    let lauf = live(&a, &[&q, &q], Some((von, bis)), frames);
    let v = vergleiche(&lauf, &bounce, Some((von, bis)));
    eprintln!(
        "AUTOMATION live Schleife {von}..{bis}: {v:?}, Unterlauf {}",
        lauf.unterlauf
    );
    assert!(v.naehte >= 3, "drei Runden über die Naht: {}", v.naehte);
    assert_eq!(v.sprungfehler, 0, "kein Loch und kein doppelter Frame");
    assert_eq!(lauf.unterlauf, 0);
    assert_eq!(
        v.nicht_bitgleich, 0,
        "über die Schleife weichen {} Samples vom Bounce ab (größte {:.3e})",
        v.nicht_bitgleich, v.groesste_abweichung
    );
    // Kontrolle des Maßes: Eine Fahrt, die an der Naht die Zeit der Runde statt der Fläche nähme, hörte am Anfang
    // jeder weiteren Runde den Wert von Takt 0 (1,0) statt den von Takt 0,75 (0,4375); ein Viertel Periode hinter der
    // Naht (Scheitel des Tons, 0,5 Spitze) sind das 0,28 — die Bitgleichheit oben sähe es in jeder Runde.
    assert!((soll_auto01(0.0) - soll_auto01(0.75)).abs() > 0.5);
    let scheitel = (von as usize + 12) * 2 + 1;
    assert!(
        q.pcm[scheitel].abs() > 0.4,
        "ein Viertel Periode hinter der Naht steht der Ton am Scheitel: {}",
        q.pcm[scheitel]
    );
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Freeze am Abspielkopf: die Fahrt genau einmal
// ═════════════════════════════════════════════════════════════════════════════════════

/// Live, Bounce und Freeze identisch; die Fahrt genau einmal: Die Spur mit der Fahrt wird eingefroren — ihr Stem
/// ist der Bounce dieser Spur allein (`nur_spur`), Pegel, Panorama und Fahrt eingebacken. Die eingefrorene Fläche
/// trägt die Fahrt weiter in ihrer Spur (das Dokument behält die Bahn; hier der ungünstigste Fall, die Oberfläche
/// schickt sie dort gar nicht). Am Abspielkopf klingt sie wie der Bounce der ungefrorenen Fläche (höchstens 1e-6
/// je Sample) und wie ihr eigener Bounce.
#[test]
fn live_eingefroren_hoert_die_fahrt_genau_einmal() {
    let q = quelle();
    let ordner = neuer_ordner("live-frost");
    let pfad = ordner.join("quelle.wav");
    schreibe_quelle(&pfad, &q);
    let a = auftrag(&pfad, Some(fahrt_auto01()), 1);
    let ungefroren = schnitt::rendere(&a).expect("der Bounce").pcm;
    let stem_pcm = schnitt::rendere_ausschnitt(
        &a,
        schnitt::Wahl {
            bereich: None,
            nur_spur: Some(1),
        },
    )
    .expect("der Stem der Spur")
    .pcm;
    assert_eq!(stem_pcm.len(), ungefroren.len());
    let stem = Fixture {
        id: "Q04",
        name: "Stem der Spur 2 (Fahrt eingebacken)".into(),
        rate: RATE,
        pcm: stem_pcm,
        seed: None,
    };
    let stem_pfad = ordner.join("stem.wav");
    schreibe_quelle(&stem_pfad, &stem);

    let mut gefroren = a.clone();
    gefroren.clips[1] = clip(stem_pfad.clone(), 1);
    gefroren.spuren[1].eingefroren = true;
    assert!(
        !gefroren.spuren[1].pegelbahn.ist_leer(),
        "die Fahrt steht weiter in der Spur"
    );
    let bounce_gefroren = schnitt::rendere(&gefroren).expect("Bounce eingefroren").pcm;
    let lauf = live(&gefroren, &[&q, &stem], None, ganzer_lauf());
    let gegen_ungefroren = vergleiche(&lauf, &ungefroren, None);
    let gegen_eigenen = vergleiche(&lauf, &bounce_gefroren, None);
    eprintln!(
        "AUTOMATION live Freeze: gegen ungefroren {gegen_ungefroren:?}; gegen den eigenen Bounce {gegen_eigenen:?}"
    );
    assert_eq!(
        gegen_eigenen.nicht_bitgleich, 0,
        "live gleich dem Bounce der eingefrorenen Fläche"
    );
    assert_eq!(gegen_eigenen.sprungfehler, 0);
    assert_eq!(lauf.unterlauf, 0);
    assert!(
        gegen_ungefroren.groesste_abweichung <= 1e-6,
        "eingefroren klingt live anders als ungefroren: {:.3e}",
        gegen_ungefroren.groesste_abweichung
    );

    // Kontrolle: der Stem als gewöhnlicher Clip unter derselben Fahrt.
    let mut doppelt = gefroren.clone();
    doppelt.spuren[1].eingefroren = false;
    let lauf_doppelt = live(&doppelt, &[&q, &stem], None, ganzer_lauf());
    let rechts = q.kanal(1);
    let ist = pegel_am_lauf_db(&lauf_doppelt, &rechts, 1.0);
    let soll = dbfs(soll_im_fenster(soll_auto01, 1.0));
    eprintln!(
        "AUTOMATION live Freeze, Kontrolle doppelte Fahrt: Takt 1: {ist:.2} dB statt {soll:.2} dB"
    );
    assert!(
        (ist - soll).abs() > 6.0,
        "die doppelte Fahrt muss das Maß sehen: {ist:.2} dB gegen {soll:.2} dB"
    );
}

/// Selbsttest des Vergleichs: Ein Lauf, der genau einen Frame hinter dem Anlauf anders hat als der Bounce, meldet
/// genau einen nicht bitgleichen Frame; einer mit einem doppelten Frame einen Sprungfehler; ein fehlerfreier keinen.
#[test]
fn live_selbsttest_der_vergleich_findet_einen_einzelnen_falschen_frame() {
    // Ein Lauf, der genau einen Frame anders hat als der Bounce, muss genau einen nicht bitgleichen Frame melden; einer
    // mit einem doppelten Frame einen Sprungfehler.
    let bounce: Vec<f32> = (0..20_000)
        .map(|n| ((n % 97) as f32 - 48.0) / 100.0)
        .collect();
    let frames = bounce.len() / 2;
    let mut ausgabe: Vec<gleichschritt::Ausgabeframe> = (0..frames as u64)
        .map(|p| (p, p + 1, bounce[p as usize * 2], bounce[p as usize * 2 + 1]))
        .collect();
    let gut = Lauf {
        ausgabe: ausgabe.clone(),
        unterlauf: 0,
    };
    let v = vergleiche(&gut, &bounce, None);
    assert_eq!(
        (v.nicht_bitgleich, v.sprungfehler, v.gespielt),
        (0, 0, frames)
    );
    ausgabe[5_000].2 += 1e-6;
    let v = vergleiche(
        &Lauf {
            ausgabe: ausgabe.clone(),
            unterlauf: 0,
        },
        &bounce,
        None,
    );
    assert_eq!(v.nicht_bitgleich, 1, "ein falscher Frame: {v:?}");
    ausgabe[7_000] = ausgabe[6_999];
    let v = vergleiche(
        &Lauf {
            ausgabe,
            unterlauf: 0,
        },
        &bounce,
        None,
    );
    assert!(v.sprungfehler >= 1, "ein doppelter Frame: {v:?}");
    assert_eq!(kanal_aus(&bounce, 2, 0).len(), frames);
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Automationspunkt genau auf der Blockgrenze
// ═════════════════════════════════════════════════════════════════════════════════════

/// Die Sprünge der Grenzfahrt als `(Frame, alter Wert, neuer Wert)`. Jeder Frame ist mit Absicht gewählt,
/// etwa 24 576 = 12 · 2 048: Grenze eines Renderblocks und jeder Callbacklänge 1, 64, 128 …
const GRENZSPRUENGE: [(usize, f32, f32); 6] = [
    (24_576, 1.0, 0.25),
    (39_370, 0.25, 0.5),
    (47_340, 0.5, 0.75),
    (61_710, 0.75, 0.3),
    (122_880, 0.3, 0.6),
    (147_456, 0.6, 0.2),
];

/// Die Fahrt der Grenzsprünge: jeder Sprung gehalten, ab Takt 3,5 linear auf 1,0 am Flächenende. `versatz` schiebt den
/// ersten Sprung um so viele Frames (nur die Kontrolle). Der Takt eines Punkts ist `Frame / je_takt` — dieselbe
/// Division, mit der `Pegelbahn::faktor_bei` den Frame liest; der Sprung fällt also genau auf den Frame.
fn fahrt_grenzpunkte(versatz: usize) -> Pegelbahn {
    let g = Kurve::Gehalten;
    let je = je_takt();
    let mut punkte = vec![punkt(0.0, 1.0, g)];
    for (i, &(frame, _, neu)) in GRENZSPRUENGE.iter().enumerate() {
        let f = if i == 0 { frame + versatz } else { frame };
        punkte.push(punkt(f as f64 / je, neu, g));
    }
    punkte.push(punkt(3.5, 0.2, Kurve::Linear));
    punkte.push(punkt(TAKTE, 1.0, Kurve::Linear));
    Pegelbahn::neu(punkte).expect("eine Fahrt")
}

/// Die Quelle der Grenzprüfung.
fn quelle_grenze() -> Fixture {
    q03(RATE, flaeche_frames(), 0.5, SEED + 11)
}

/// Die Callbackpläne der Grenzprüfung: die neun Längen des Vertrags, der wechselnde Plan, die gemischten Größen und
/// die zwei Längen, deren Grenzen mit denen der Renderblöcke zusammenfallen.
fn grenzplaene() -> Vec<(String, Vec<usize>)> {
    let mut p: Vec<(String, Vec<usize>)> = BLOCKGROESSEN
        .iter()
        .map(|&g| (format!("fest-{g}"), vec![g]))
        .collect();
    p.push(("wechselnd-v1".to_string(), WECHSELPLAN.to_vec()));
    p.push(("gemischt-au03".to_string(), CALLBACKS_GEMISCHT.to_vec()));
    p.push(("fest-2048".to_string(), vec![2_048]));
    p.push(("fest-4096".to_string(), vec![4_096]));
    p
}

fn callbackanfaenge(lauf: &Lauf, bloecke: &[usize]) -> std::collections::BTreeSet<u64> {
    let mut anfaenge = std::collections::BTreeSet::new();
    let (mut i, mut k) = (0usize, 0usize);
    while i < lauf.ausgabe.len() {
        anfaenge.insert(lauf.ausgabe[i].0);
        i += bloecke[k % bloecke.len()];
        k += 1;
    }
    anfaenge
}

/// Wo der Sprung `(frame, alt, neu)` im rechten Kanal tatsächlich liegt. `None`, wenn kein solcher Frame existiert
/// (keine saubere Kante).
fn sprunglage(
    rechts: &[f32],
    quelle: &[f32],
    (frame, alt, neu): (usize, f32, f32),
) -> Option<isize> {
    let passt =
        |f: usize, w: f32| quelle[f].abs() < 1e-3 || (rechts[f] - w * quelle[f]).abs() <= 1e-6;
    let (von, bis) = (frame - 8, frame + 8);
    (von..=bis)
        .find(|&s| {
            quelle[s].abs() >= 1e-3
                && (von..s).all(|f| passt(f, alt))
                && (s..=bis).all(|f| passt(f, neu))
        })
        .map(|s| s as isize - frame as isize)
}

/// Kein verlorenes oder doppeltes Ereignis; keine 0-Strecke, Wiederholung oder Kante ohne vereinbarte Hülle; Zeitlage
/// ≤ 1 Frame. Sechs gehaltene Sprünge liegen genau auf Grenzen der Renderblöcke und der Callbacks (welche, steht an
/// [`GRENZSPRUENGE`]); der Lauf geht durch Renderer und Spieler mit den echten Funktionen in dreizehn Callbackplänen.
#[test]
fn block_02_automationspunkt_genau_auf_der_blockgrenze() {
    let q = quelle_grenze();
    let ordner = neuer_ordner("block-auto");
    let pfad = ordner.join("quelle.wav");
    schreibe_quelle(&pfad, &q);
    let quelle_rechts = q.kanal(1);
    let a = auftrag(&pfad, Some(fahrt_grenzpunkte(0)), 1);
    let bounce = schnitt::rendere(&a).expect("der Bounce").pcm;
    assert_eq!(bounce.len(), flaeche_frames() * 2, "Länge des Bounce");
    // Der Bounce selbst springt am Frame jedes Punkts (sonst prüfte der Vergleich gegen eine falsche Vorlage).
    let bounce_rechts = kanal_aus(&bounce, 2, 1);
    for s in GRENZSPRUENGE {
        assert_eq!(
            sprunglage(&bounce_rechts, &quelle_rechts, s),
            Some(0),
            "Bounce: der Sprung bei {} liegt nicht auf seinem Frame",
            s.0
        );
    }
    let mut auf_grenze_je_punkt = [0usize; GRENZSPRUENGE.len()];
    let mut zeilen = Vec::new();
    for (name, bloecke) in grenzplaene() {
        let liste = baue(&a).expect("die Fläche ließ sich bauen");
        let quellen: Vec<Quelle> = liste
            .clips
            .iter()
            .map(|c| Quelle::binde(c, q.track(), RATE))
            .collect();
        let lauf = gleichschritt::spiele(liste, quellen, &bloecke, ganzer_lauf(), None);
        let v = vergleiche(&lauf, &bounce, None);
        assert_eq!(
            v.gespielt,
            flaeche_frames(),
            "{name}: jede Position genau einmal"
        );
        assert_eq!(v.sprungfehler, 0, "{name}: kein Loch, kein doppelter Frame");
        assert_eq!(lauf.unterlauf, 0, "{name}: der Renderer kommt nach");
        assert_eq!(
            v.nicht_bitgleich, 0,
            "{name}: {} Samples weichen vom Bounce ab (größte {:.3e})",
            v.nicht_bitgleich, v.groesste_abweichung
        );
        let rechts = lauf_nach_position(&lauf, 1);
        let anfaenge = callbackanfaenge(&lauf, &bloecke);
        let mut auf_grenze = Vec::new();
        for (i, &s) in GRENZSPRUENGE.iter().enumerate() {
            let lage = sprunglage(&rechts, &quelle_rechts, s);
            let fehler = lage.map_or(f64::INFINITY, |d| d.unsigned_abs() as f64);
            assert!(
                fehler <= ZEITFEHLER_FRAMES,
                "{name}: der Sprung bei Frame {} liegt bei {lage:?} Frames daneben (Grenze {ZEITFEHLER_FRAMES})",
                s.0
            );
            if anfaenge.contains(&(s.0 as u64)) {
                auf_grenze_je_punkt[i] += 1;
                auf_grenze.push(s.0);
            }
        }
        assert!(
            !auf_grenze.is_empty(),
            "{name}: kein Punkt lag auf einer Callbackgrenze — die Blockprobe hätte nichts geprüft"
        );
        zeilen.push(format!(
            "{name}: verglichen {}, Anlauf {}, Punkte auf Callbackgrenze {auf_grenze:?}",
            v.verglichen, v.im_anlauf
        ));
    }
    eprintln!(
        "TONHOEHE Blockprobe Automationspunkt auf der Blockgrenze:\n{}\nje Punkt Pläne mit Grenze: {auf_grenze_je_punkt:?}",
        zeilen.join("\n")
    );
    assert!(
        auf_grenze_je_punkt.iter().all(|&n| n > 0),
        "{auf_grenze_je_punkt:?}"
    );
    assert_eq!(
        GRENZSPRUENGE.iter().filter(|s| s.0 % 2_048 == 0).count(),
        3,
        "Renderblockgrenzen"
    );
}

/// Kontrolle: Liegt der erste Sprung im Prüfling zwei Frames später (24 578 statt 24 576), wird der Lauf rot —
/// der Vergleich mit dem Bounce der richtigen Fahrt findet die Frames, und die Zeitlage misst +2 gegen die Grenze 1. Ein
/// Frame später liegt noch in der Grenze („Zeitlage ≤ 1 Frame“), wird aber vom Bitvergleich gefunden.
#[test]
fn block_02_gegenprobe_punkt_zwei_frames_neben_der_grenze_wird_rot() {
    let q = quelle_grenze();
    let ordner = neuer_ordner("block-auto-gegen");
    let pfad = ordner.join("quelle.wav");
    schreibe_quelle(&pfad, &q);
    let quelle_rechts = q.kanal(1);
    let richtig = auftrag(&pfad, Some(fahrt_grenzpunkte(0)), 1);
    let bounce = schnitt::rendere(&richtig).expect("der Bounce").pcm;
    for (versatz, lage_soll) in [(2usize, 2isize), (1, 1)] {
        let a = auftrag(&pfad, Some(fahrt_grenzpunkte(versatz)), 1);
        let liste = baue(&a).expect("die Fläche ließ sich bauen");
        let quellen: Vec<Quelle> = liste
            .clips
            .iter()
            .map(|c| Quelle::binde(c, q.track(), RATE))
            .collect();
        let lauf = gleichschritt::spiele(liste, quellen, &[2_048], ganzer_lauf(), None);
        let v = vergleiche(&lauf, &bounce, None);
        assert!(
            v.nicht_bitgleich >= versatz,
            "Versatz {versatz}: der Bitvergleich fand nur {} Samples",
            v.nicht_bitgleich
        );
        let rechts = lauf_nach_position(&lauf, 1);
        let lage = sprunglage(&rechts, &quelle_rechts, GRENZSPRUENGE[0]);
        eprintln!(
            "TONHOEHE Blockprobe Kontrolle: Versatz {versatz} Frames, Zeitlage {lage:?}, {} Samples nicht bitgleich",
            v.nicht_bitgleich
        );
        assert_eq!(
            lage,
            Some(lage_soll),
            "Versatz {versatz}: die Zeitlage misst falsch"
        );
        let rot = lage.is_none_or(|d| d.unsigned_abs() as f64 > ZEITFEHLER_FRAMES);
        assert_eq!(rot, versatz > 1, "Versatz {versatz}: Zeitlage-Urteil");
    }
}
