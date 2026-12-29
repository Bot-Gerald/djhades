//! Pitch- und Tempowert treffen; Transienten bleiben lokalisierbar, L/R gekoppelt; Live- und gerenderte Warp-Kopie sind vergleichbar. Gate:
//! Tonhöhenfehler in stabilen Abschnitten höchstens 5 Cent, Dauerfehler höchstens 1 Zielframe; der Artefakt-Hörgate steht getrennt (die
//! Hörmappe, `hoermappe.rs`).
//!
//! Prüfling ist das Deck selbst (`deck/player.rs`: Lesezeiger, Wandlerkern, Dehner), Frame für Frame, mit demselben Material wie im
//! Betrieb. Der Mixer dahinter ist bei neutralen Reglern ein bitgleicher Durchgang; ein Blockzuschnitt spielt für das Deck keine Rolle.
//!
//! | Fall | Was gemessen wird |
//! |---|---|
//! | Tonhöhe | Bass (55 Hz mit Obertönen) und gehaltener Ton (440 Hz, auch 44,1 kHz an 48 kHz): die Frequenz einer stabilen Stelle gegen die Erwartung — Key-Lock an: die der Quelle, aus: die der Quelle mal Tempo |
//! | Dauer | Mit und ohne Key-Lock endet die nominelle Ausgabe auf den Frame genau; vorausgelesenes EOF, Anlauf und Ausklang sind getrennte Koordinaten. Die gerenderte Warp-Kopie hat genau `round(N · d)` Frames |
//! | Warp-Kopie | das Deck mit Key-Lock gegen `schnitt_warp::dehne` (derselbe Dehner, offline getrieben): im Inneren gleich |
//! | Klicks | Klickfolge und Transienten: kein verlorener Einsatz, Lage gegen die Erwartung, doppelte Einsätze benannt (WSOLA-Artefakt, nicht gemeinsam mit Aussetzern gezählt); L/R bleiben gekoppelt |
//! | Ambience | Stereo-Rauschen: die Korrelation der beiden Seiten bleibt |
//!
//! Pipeline-ID: `TONHOEHE-DECK-48000`.

use std::f64::consts::{PI, TAU};

use super::ergebnis::{Ergebnis, melde_gefallene};
use super::fixtures::{Fixture, Zufall};
use super::messung::{differenz, ereignisse, sinus_fit, spektrum};
use super::vertrag::{NULL_MAX_FEHLER, PITCH_FEHLER_CENT, RATE_HAUPT, SEED, ZEITFEHLER_FRAMES};
use crate::deck::Deck;
use crate::schnitt_warp::dehne;

/// Gerät und (soweit nicht anders gesagt) Quelle.
const RATE: u32 = RATE_HAUPT;
/// Länge der Quellen: Auch bei Tempo 2,0 bleiben 3 s Ausgang, und das Analysefenster passt hinein.
const QUELLE_S: f64 = 6.0;
/// Das Analysefenster der Tonhöhe: 0,34 s, eine Zweierpotenz (die FFT des Projekts).
pub(super) const FENSTER: usize = 16_384;
const HALB: usize = FENSTER / 2;
/// Ab hier gilt der Ausgang als eingeschwungen: Hülle (8 ms) und Anlauf des Dehners (1 024 Frames).
pub(super) const ANLAUF_S: f64 = 0.7;
/// Wie weit ein Einsatz im Ausgang vom erwarteten abweichen darf, mit Key-Lock: die Suchtoleranz des
/// Dehners (512) plus eine Sprungweite (512) plus Luft. Eine Grenze des Verfahrens.
const KLICK_DEHNER_MAX: f64 = 1_100.0;
/// Ohne Key-Lock (reiner Wandler) bleibt ein Einsatz auf acht Frames (0,17 ms) an der Erwartung. Ein Einsatz ist
/// die erste Überschreitung einer Schwelle: Ein Rauschstoß beginnt mit einem zufälligen Wert, und der gewandelte
/// Stoß ist eine Interpolation der Quelle. Das ist die Messunschärfe des Einsatzes, nicht des Wandlers: Er hat keine
/// Verzögerung.
const KLICK_WANDLER_MAX: f64 = 8.0;

fn neuer_fall(test_id: &'static str, fall: &str) -> Ergebnis {
    Ergebnis::neu(test_id, fall, &format!("TONHOEHE-DECK-{RATE}")).deck("TONHOEHE")
}

// ── Das Material (Q09 bis Q12, fester Seed) ─────────────────────────────────────────

fn stereo(
    id: &'static str,
    name: String,
    rate: u32,
    l: &[f32],
    r: &[f32],
    seed: Option<u64>,
) -> Fixture {
    let pcm: Vec<f32> = l.iter().zip(r).flat_map(|(&a, &b)| [a, b]).collect();
    Fixture {
        id,
        name,
        rate,
        pcm,
        seed,
    }
}

fn frames_von(rate: u32, sekunden: f64) -> usize {
    (f64::from(rate) * sekunden).round() as usize
}

/// Q09: Bass — 55 Hz mit zwei Obertönen (110 und 165 Hz); rechts ist 0,9 mal links.
pub(super) fn q09_bass(rate: u32, sekunden: f64) -> Fixture {
    let n = frames_von(rate, sekunden);
    let l: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f64 / f64::from(rate);
            (0.45 * (TAU * 55.0 * t).sin()
                + 0.2 * (TAU * 110.0 * t).sin()
                + 0.1 * (TAU * 165.0 * t).sin()) as f32
        })
        .collect();
    let r: Vec<f32> = l.iter().map(|x| x * 0.9).collect();
    stereo(
        "Q09",
        format!("Q09 Bass 55 Hz + 110 + 165 Hz, {rate} Hz, {n} Frames"),
        rate,
        &l,
        &r,
        None,
    )
}

/// Q10: ein lang gehaltener Ton, links gleich rechts.
pub(super) fn q10_ton(rate: u32, sekunden: f64, hz: f64) -> Fixture {
    let n = frames_von(rate, sekunden);
    let l: Vec<f32> = (0..n)
        .map(|i| (0.5 * (TAU * hz * i as f64 / f64::from(rate)).sin()) as f32)
        .collect();
    stereo(
        "Q10",
        format!("Q10 gehaltener Ton {hz} Hz, {rate} Hz, {n} Frames"),
        rate,
        &l,
        &l,
        None,
    )
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Einsatz {
    /// Ein 3-kHz-Klick, in 48 Frames abgeklungen.
    Klick,
    /// Ein Rauschstoß mit schnellem Abfall (96 Frames): ein Transient.
    Transient,
}

/// Q11: Einsätze an bekannten Stellen (Sekunden), links 0,8 und rechts −0,4 — ungleich hoch und mit
/// verschiedenem Vorzeichen, damit eine Kopplung der Seiten messbar bleibt. Dazwischen digitale Stille.
pub(super) fn einsaetze_b(
    rate: u32,
    sekunden: f64,
    stellen_s: &[f64],
    art: Einsatz,
    seed: u64,
) -> Fixture {
    let n = frames_von(rate, sekunden);
    let mut l = vec![0.0f32; n];
    let mut zufall = Zufall::neu(seed);
    for &s in stellen_s {
        let start = frames_von(rate, s);
        let laenge = if art == Einsatz::Klick { 48 } else { 96 };
        for j in 0..laenge {
            if start + j >= n {
                break;
            }
            let abfall = (-(j as f64) / if art == Einsatz::Klick { 10.0 } else { 14.0 }).exp();
            let ton = match art {
                Einsatz::Klick => (TAU * 3_000.0 * (j + 1) as f64 / f64::from(rate)).sin(),
                Einsatz::Transient => zufall.gleichverteilt(),
            };
            l[start + j] += (0.8 * abfall * ton) as f32;
        }
    }
    let r: Vec<f32> = l.iter().map(|x| x * -0.5).collect();
    stereo(
        "Q11",
        format!(
            "Q11 {art:?}e bei {stellen_s:?} s, links 0,8 / rechts −0,4, {rate} Hz, {n} Frames, Seed {seed:#x}"
        ),
        rate,
        &l,
        &r,
        Some(seed),
    )
}

/// Q12: Stereo-Ambience — ein gemeinsamer Anteil und je Seite ein eigener (Rauschen, einpolig tiefpassgefiltert),
/// so dass die Korrelation der Seiten bei rund 0,67 liegt.
pub(super) fn ambience_b(rate: u32, sekunden: f64, seed: u64) -> Fixture {
    let n = frames_von(rate, sekunden);
    let mut zufall = Zufall::neu(seed);
    let mut z = [0.0f64; 3];
    let (mut l, mut r) = (Vec::with_capacity(n), Vec::with_capacity(n));
    for _ in 0..n {
        for w in &mut z {
            *w = 0.9 * *w + 0.1 * zufall.gleichverteilt();
        }
        // Der Faktor 3 bringt den Pegel der gefilterten Rauschbasis in die Nähe von 0,3.
        l.push((3.0 * (0.5 * z[0] + 0.35 * z[1])) as f32);
        r.push((3.0 * (0.5 * z[0] + 0.35 * z[2])) as f32);
    }
    stereo(
        "Q12",
        format!("Q12 Stereo-Ambience, {rate} Hz, {n} Frames, Seed {seed:#x}"),
        rate,
        &l,
        &r,
        Some(seed),
    )
}

// ── Der Lauf ────────────────────────────────────────────────────────────────────────

pub(super) struct Lauf {
    pub(super) links: Vec<f32>,
    pub(super) rechts: Vec<f32>,
    /// Wie viele Ausgabeframes vergingen, bis das Deck das Dateiende erreichte (`am_ende`).
    pub(super) ende: usize,
    leser_ende: usize,
}

/// Spielt die Quelle auf einem frischen Deck von Anfang bis Ende und noch 4 096 Frames weiter. Tempo und Key-Lock
/// stehen vor Play, auf Frame 0.
pub(super) fn deck_lauf(q: &Fixture, keylock: bool, tempo: f64) -> Lauf {
    deck_lauf_mit_endpfad(q, keylock, tempo, false)
}

fn deck_lauf_mit_endpfad(q: &Fixture, keylock: bool, tempo: f64, alter_endpfad: bool) -> Lauf {
    let mut d = Deck::neu(RATE as f32);
    if alter_endpfad {
        d.keylock_ende_wie_vorher();
    }
    assert!(
        d.lade(q.track()).is_none(),
        "erstes Laden gibt nichts zurück"
    );
    d.setze_keylock(keylock);
    d.setze_pitch(tempo);
    d.play();
    let schritt = f64::from(q.rate) / f64::from(RATE) * tempo;
    let erwartet = (q.frames() as f64 / schritt).ceil() as usize;
    let grenze = erwartet + 8_192;
    let (mut links, mut rechts) = (Vec::with_capacity(grenze), Vec::with_capacity(grenze));
    let mut ende = None;
    let mut leser_ende = None;
    for k in 0..grenze {
        let (l, r) = d.naechster_frame();
        links.push(l);
        rechts.push(r);
        if leser_ende.is_none() && d.position() >= q.frames() as u64 {
            leser_ende = Some(k + 1);
        }
        if ende.is_none() && d.am_ende() {
            ende = Some(k + 1);
        }
        if ende.is_some_and(|e| k >= e + 4_096) {
            break;
        }
    }
    Lauf {
        links,
        rechts,
        ende: ende.expect("das Deck erreicht das Dateiende"),
        leser_ende: leser_ende.expect("der Leser erreicht das Dateiende"),
    }
}

/// Der Kopf jedes Ergebnisses: Material, Parameterfolge mit Framezeit, Lauf.
fn kopf(e: &mut Ergebnis, q: &Fixture, keylock: bool, tempo: f64, frames: usize) {
    e.quelle(&q.name, &q.hash_hex());
    e.lauf(RATE, 2, 1, "deck-frame-fuer-frame", frames, &[]);
    e.ereignis(
        0,
        &format!("DeckKeylock {}", if keylock { "an" } else { "aus" }),
    );
    e.ereignis(0, &format!("DeckPitch {tempo}"));
    e.ereignis(0, "DeckPlay");
}

fn winkel_falten(w: f64) -> f64 {
    let mut x = w % TAU;
    if x > PI {
        x -= TAU;
    } else if x <= -PI {
        x += TAU;
    }
    x
}

/// Die Frequenz einer stabilen Stelle: grob aus dem Spitzenbin, fein aus der Phasenänderung zwischen den
/// beiden Hälften (`sinus_fit` je Hälfte). Eine Abweichung von `δ` Hz dreht die Phase über `HALB` Frames um
/// `2π · δ · HALB / Rate` — eindeutig bis `Rate / (2 · HALB)` = 2,9 Hz um den groben Wert, der selbst auf 0,3 Hz
/// genau ist.
pub(super) fn schaetze_hz(x: &[f32]) -> f64 {
    assert_eq!(x.len(), FENSTER);
    let rate = f64::from(RATE);
    let grob = spektrum(x, rate, FENSTER).spitze_hz();
    let (_, p1) = sinus_fit(&x[..HALB], grob, rate);
    let (_, p2) = sinus_fit(&x[HALB..], grob, rate);
    let rest = winkel_falten(p2 - p1 - TAU * grob * HALB as f64 / rate);
    grob + rest / (TAU * HALB as f64) * rate
}

fn fenster(x: &[f32]) -> &[f32] {
    let a = frames_von(RATE, ANLAUF_S);
    &x[a..a + FENSTER]
}

pub(super) fn cent(ist_hz: f64, soll_hz: f64) -> f64 {
    1200.0 * (ist_hz / soll_hz).log2()
}

// ── Tonhöhe ─────────────────────────────────────────────────────────────────────────

/// Die Tonhöhe der Quelle gegen die Erwartung. `erwartet_keylock` ist die Annahme, mit der die Erwartung gerechnet
/// wird — gleich `keylock` im echten Fall, das Gegenteil in der Kontrolle (der Melder muss sie finden).
fn tonhoehe(
    q: &Fixture,
    hz: f64,
    keylock: bool,
    erwartet_keylock: bool,
    tempo: f64,
    gate: bool,
) -> Ergebnis {
    let mut e = neuer_fall(
        "PITCH-01",
        &format!(
            "tonhoehe_{}_{hz}hz_quelle{}_{}_{}",
            q.id.to_lowercase(),
            q.rate,
            if keylock { "keylock" } else { "varispeed" },
            tempo
        ),
    );
    let l = deck_lauf(q, keylock, tempo);
    kopf(&mut e, q, keylock, tempo, l.links.len());
    let soll_hz = if erwartet_keylock { hz } else { hz * tempo };
    let f = schaetze_hz(fenster(&l.links));
    let fehler = cent(f, soll_hz);
    e.protokoll("tonhoehe_hz", f, "Hz");
    e.protokoll("tonhoehe_soll_hz", soll_hz, "Hz");
    if gate {
        e.pruefe_max(
            "tonhoehenfehler_cent",
            fehler.abs(),
            PITCH_FEHLER_CENT,
            "Cent",
        );
    } else {
        // Ein Grenzfall: gemessen und protokolliert, nicht gegen die 5 Cent gehalten. Die grobe Plausibilität
        // fängt Unsinn (einen Oktavsprung, einen verlorenen Ton): Der Ton bleibt innerhalb eines Halbtons ein
        // Ton.
        e.protokoll("tonhoehenfehler_cent", fehler.abs(), "Cent");
        e.pruefe_max(
            "grenzfall_ton_bleibt_ein_ton_cent",
            fehler.abs(),
            100.0,
            "Cent",
        );
    }
    e
}

/// Die Einstellungen: Key-Lock aus und an, ±8 % und das Original — die Gate-Zellen.
pub(super) const GATE_ZELLEN: [(bool, f64); 6] = [
    (false, 0.92),
    (false, 1.0),
    (false, 1.08),
    (true, 0.92),
    (true, 1.0),
    (true, 1.08),
];
/// Darüber: die Grenzfälle.
const GRENZ_ZELLEN: [(bool, f64); 5] = [
    (true, 0.5),
    (true, 1.5),
    (true, 2.0),
    (false, 0.5),
    (false, 2.0),
];

#[test]
fn pitch_01_bass_und_gehaltener_ton_treffen_ihre_tonhoehe() {
    let bass = q09_bass(RATE, QUELLE_S);
    let ton = q10_ton(RATE, QUELLE_S, 440.0);
    // Der Ton auch von 44,1 kHz: Der Wandlerkern rechnet die Rate um, die Tonhöhe bleibt.
    let ton44 = q10_ton(44_100, QUELLE_S, 440.0);
    let mut gefallen = Vec::new();
    for (q, hz) in [(&bass, 55.0), (&ton, 440.0), (&ton44, 440.0)] {
        for (keylock, tempo) in GATE_ZELLEN {
            tonhoehe(q, hz, keylock, keylock, tempo, true).sammle(&mut gefallen);
        }
        for (keylock, tempo) in GRENZ_ZELLEN {
            tonhoehe(q, hz, keylock, keylock, tempo, false).sammle(&mut gefallen);
        }
    }
    melde_gefallene(&gefallen);
}

/// Die Kontrolle: Wird Key-Lock angenommen, obwohl das Deck varispeed spielt (und umgekehrt), muss der Melder
/// anschlagen — ein Ton um 8 % ist 133 Cent daneben.
#[test]
fn pitch_01_gegenprobe_die_falsche_erwartung_macht_den_fall_rot() {
    let ton = q10_ton(RATE, QUELLE_S, 440.0);
    tonhoehe(&ton, 440.0, false, true, 1.08, true).erwarte_gefallen(&["tonhoehenfehler_cent"]);
    tonhoehe(&ton, 440.0, true, false, 1.08, true).erwarte_gefallen(&["tonhoehenfehler_cent"]);
}

// ── Dauer ───────────────────────────────────────────────────────────────────────────

/// Wann das Deck das Dateiende erreicht, gegen die Rechnung. `tempo_annahme` ist das Tempo, mit dem gerechnet
/// wird — in der Kontrolle ein anderes als das gefahrene.
fn dauer(q: &Fixture, keylock: bool, tempo: f64, tempo_annahme: f64) -> Ergebnis {
    dauer_mit_endpfad(q, keylock, tempo, tempo_annahme, false)
}

fn dauer_mit_endpfad(
    q: &Fixture,
    keylock: bool,
    tempo: f64,
    tempo_annahme: f64,
    alter_endpfad: bool,
) -> Ergebnis {
    let mut e = neuer_fall(
        "PITCH-01",
        &format!(
            "dauer_{}_quelle{}_{}_{}",
            q.id.to_lowercase(),
            q.rate,
            if keylock { "keylock" } else { "varispeed" },
            tempo
        ),
    );
    let l = deck_lauf_mit_endpfad(q, keylock, tempo, alter_endpfad);
    kopf(&mut e, q, keylock, tempo, l.links.len());
    let schritt = f64::from(q.rate) / f64::from(RATE) * tempo_annahme;
    let ideal = (q.frames() as f64 / schritt).ceil();
    e.protokoll("ende_frames", l.ende as f64, "Frames");
    e.protokoll("ende_ideal_frames", ideal, "Frames");
    assert!(
        l.leser_ende <= l.ende,
        "Eingangs-EOF folgt nicht auf Ausgabe-EOF"
    );
    e.protokoll(
        "eingangsleser_eof_bei_ausgabeframe",
        l.leser_ende as f64,
        "Frames",
    );
    e.protokoll(
        "ausgabeframes_nach_vorgelesenem_eof",
        (l.ende - l.leser_ende) as f64,
        "Frames",
    );
    let erster = l
        .links
        .iter()
        .zip(&l.rechts)
        .position(|(a, b)| *a != 0.0 || *b != 0.0)
        .map_or(0, |n| n + 1);
    let letzter = l
        .links
        .iter()
        .zip(&l.rechts)
        .rposition(|(a, b)| *a != 0.0 || *b != 0.0)
        .map_or(0, |n| n + 1);
    e.protokoll("erster_nichtnull_ausgabeframe", erster as f64, "Frames");
    e.protokoll("letzter_nichtnull_ausgabeframe", letzter as f64, "Frames");
    e.protokoll(
        "deckausklang_nach_programmende",
        letzter.saturating_sub(l.ende) as f64,
        "Frames",
    );
    // Gezaehlt werden Zielframes, in beiden Modi. Anlauf, vorauslesender Eingang und
    // nachgelagerte Effektfahnen sind keine Luft.
    e.pruefe_max(
        "dauerfehler_zielframes",
        (l.ende as f64 - ideal).abs(),
        ZEITFEHLER_FRAMES,
        "Frames",
    );
    e
}

#[test]
fn pitch_01_dauer_mit_und_ohne_key_lock_auf_den_frame() {
    let ton = q10_ton(RATE, QUELLE_S, 440.0);
    let ton44 = q10_ton(44_100, QUELLE_S, 440.0);
    let mut gefallen = Vec::new();
    for q in [&ton, &ton44] {
        for (keylock, tempo) in GATE_ZELLEN.into_iter().chain(GRENZ_ZELLEN) {
            dauer(q, keylock, tempo, tempo).sammle(&mut gefallen);
        }
    }
    melde_gefallene(&gefallen);
}

/// Kontrolle: Ein falsches Tempo faellt in beiden Modi an der Dauer auf.
#[test]
fn pitch_01_gegenprobe_ein_falsches_tempo_macht_die_dauer_rot() {
    let ton = q10_ton(RATE, QUELLE_S, 440.0);
    dauer(&ton, false, 1.08, 1.0).erwarte_gefallen(&["dauerfehler_zielframes"]);
    dauer(&ton, true, 1.08, 1.0).erwarte_gefallen(&["dauerfehler_zielframes"]);
}

/// Kontrolle: Endet die Ausgabe schon am vorausgelesenen EOF, fehlen echte
/// Ausgabeframes, und die Dauer wird rot.
#[test]
fn gegenprobe_vorgelesenes_eof_verliert_echte_ausgabeframes() {
    let ton = q10_ton(RATE, QUELLE_S, 440.0);
    for tempo in [0.92, 1.0, 1.08] {
        dauer_mit_endpfad(&ton, true, tempo, tempo, true)
            .erwarte_gefallen(&["dauerfehler_zielframes"]);
    }
}

// ── Die gerenderte Warp-Kopie ───────────────────────────────────────────────────────

/// Die Warp-Kopie (`schnitt_warp::dehne`, der Dehner offline getrieben) gegen das Deck mit Key-Lock (derselbe Dehner,
/// live getrieben): `d` ist das Verhältnis Ausgabe- zu Quelllänge, das Deck spielt mit dem Tempo `1/d`.
fn warp_kopie(q: &Fixture, d_wunsch: f64, deck_d: f64) -> Ergebnis {
    let tempo = 1.0 / d_wunsch;
    let mut e = neuer_fall(
        "PITCH-01",
        &format!("warp_kopie_{}_d{d_wunsch}", q.id.to_lowercase()),
    );
    let track = q.track();
    // Genau das `d`, das das Deck aus seinem Tempo rechnet (`1 / tempo`): Beide Dehner bekommen dieselbe Zahl.
    let d = 1.0 / tempo;
    let kopie = dehne(&track, d);
    let live = deck_lauf(q, true, 1.0 / deck_d);
    kopf(&mut e, q, true, tempo, live.links.len());
    // Dauer: genau `round(N · d)` Frames.
    let soll_len = (q.frames() as f64 * d).round();
    e.pruefe_max(
        "dauerfehler_kopie_zielframes",
        (kopie.frames() as f64 - soll_len).abs(),
        ZEITFEHLER_FRAMES,
        "Frames",
    );
    // Tonhöhe der Kopie: wie live.
    let kopie_l: Vec<f32> = (0..kopie.frames()).map(|i| kopie.frame(i).0).collect();
    let a = frames_von(RATE, ANLAUF_S);
    let f = schaetze_hz(&kopie_l[a..a + FENSTER]);
    e.pruefe_max(
        "tonhoehenfehler_kopie_cent",
        cent(f, 440.0).abs(),
        PITCH_FEHLER_CENT,
        "Cent",
    );
    // Live gegen Kopie, im Inneren: ab dem Einrasten der Hülle (8 ms Zeitkonstante, 0,2 s sind 25) bis vor den Schwanz.
    let von = 9_600;
    let bis = live.ende.saturating_sub(2_048).min(kopie_l.len());
    let diff = differenz(&live.links[von..bis], &kopie_l[von..bis]);
    e.protokoll(
        "live_gegen_kopie_verglichene_frames",
        (bis - von) as f64,
        "Frames",
    );
    e.pruefe_max(
        "live_gegen_kopie_max_fehler",
        diff.max_fehler,
        NULL_MAX_FEHLER,
        "",
    );
    e.protokoll(
        "live_gegen_kopie_bitgleich",
        f64::from(u8::from(diff.bitgleich)),
        "",
    );
    e
}

#[test]
fn pitch_01_die_warp_kopie_ist_der_dehner_des_decks_offline_getrieben() {
    let ton = q10_ton(RATE, QUELLE_S, 440.0);
    let mut gefallen = Vec::new();
    // Beide Seiten der Grenze des Angleichs (±8 %, `schnitt_warp::ABWEICHUNG_MAX`): in der Binärdarstellung runde Werte.
    for d in [1.0625, 0.9375] {
        warp_kopie(&ton, d, d).sammle(&mut gefallen);
    }
    melde_gefallene(&gefallen);
}

/// Kontrolle: Spielt das Deck mit einem anderen Tempo als die Kopie, ist der Vergleich im Inneren rot.
#[test]
fn pitch_01_gegenprobe_ein_anderes_tempo_macht_live_gegen_kopie_rot() {
    let ton = q10_ton(RATE, QUELLE_S, 440.0);
    warp_kopie(&ton, 1.0625, 1.0575).erwarte_gefallen(&["live_gegen_kopie_max_fehler"]);
}

// ── Klicks und Transienten, L/R ─────────────────────────────────────────────────────

/// Was die Einsätze im Ausgang gegen die Erwartung ergeben.
struct Einsatzbefund {
    verloren: usize,
    doppelt: usize,
    groesste_abweichung: f64,
    gewertet: usize,
}

/// Vergleicht die Einsätze im Ausgang mit der Erwartung `Quelleinsatz / Schritt`. Gewertet werden die Einsätze,
/// deren erwartete Stelle hinter dem Anlauf und vor dem Schwanz liegt.
fn einsatzbefund(
    aus: &[f32],
    quelle: &[f32],
    schritt: f64,
    ende: usize,
    fenster_max: f64,
) -> Einsatzbefund {
    let schwelle = 0.05;
    let in_quelle = ereignisse(quelle, schwelle, 400);
    let im_ausgang = ereignisse(aus, schwelle, 400);
    let mut b = Einsatzbefund {
        verloren: 0,
        doppelt: 0,
        groesste_abweichung: 0.0,
        gewertet: 0,
    };
    for s in in_quelle {
        let erwartet = s as f64 / schritt;
        if !(2_000.0..=ende as f64 - 3_000.0).contains(&erwartet) {
            continue;
        }
        b.gewertet += 1;
        let nah: Vec<f64> = im_ausgang
            .iter()
            .map(|&o| o as f64 - erwartet)
            .filter(|d| d.abs() <= fenster_max.max(1_100.0))
            .collect();
        match nah.len() {
            0 => b.verloren += 1,
            n => {
                b.doppelt += n - 1;
                let beste = nah
                    .iter()
                    .fold(f64::INFINITY, |m, d| if d.abs() < m.abs() { *d } else { m });
                b.groesste_abweichung = b.groesste_abweichung.max(beste.abs());
            }
        }
    }
    b
}

/// Klickfolge oder Transienten bei einer Einstellung. `versatz` verschiebt die Erwartung (die Kontrolle).
fn einsaetze(q: &Fixture, keylock: bool, tempo: f64, versatz_frames: f64, gate: bool) -> Ergebnis {
    let mut e = neuer_fall(
        "PITCH-01",
        &format!(
            "einsaetze_{}_{}_{}",
            q.name
                .split_whitespace()
                .nth(1)
                .unwrap_or("q11")
                .to_lowercase(),
            if keylock { "keylock" } else { "varispeed" },
            tempo
        ),
    );
    let l = deck_lauf(q, keylock, tempo);
    kopf(&mut e, q, keylock, tempo, l.links.len());
    let schritt = f64::from(q.rate) / f64::from(RATE) * tempo;
    let quelle_links = q.kanal(0);
    let grenze = if keylock {
        KLICK_DEHNER_MAX
    } else {
        KLICK_WANDLER_MAX
    };
    let ende = l.ende;
    // Die verschobene Erwartung: dieselbe Rechnung, Einsätze um `versatz_frames` später erwartet.
    let verschoben: Vec<f32> = if versatz_frames == 0.0 {
        l.links.clone()
    } else {
        let v = versatz_frames as usize;
        let mut x = vec![0.0f32; v];
        x.extend_from_slice(&l.links);
        x
    };
    let b = einsatzbefund(&verschoben, &quelle_links, schritt, ende, grenze);
    e.protokoll("einsaetze_gewertet", b.gewertet as f64, "");
    e.pruefe_min("einsaetze_gewertet_mindestens", b.gewertet as f64, 4.0, "");
    // Die gemessene Lage steht immer im Protokoll (bei den Gate-Zellen zusätzlich als Gate unten).
    e.protokoll("lage_gemessen_frames", b.groesste_abweichung, "Frames");
    if gate {
        e.pruefe_gleich("verlorene_einsaetze", b.verloren as f64, 0.0, "");
        e.pruefe_max(
            "lage_groesste_abweichung_frames",
            b.groesste_abweichung,
            grenze,
            "Frames",
        );
    } else {
        e.protokoll(
            "verlorene_einsaetze_dehnungsartefakt",
            b.verloren as f64,
            "",
        );
        e.protokoll(
            "lage_groesste_abweichung_frames",
            b.groesste_abweichung,
            "Frames",
        );
    }
    // Doppelte Einsätze sind ein Dehnungsartefakt des Verfahrens (derselbe Einsatz in zwei überlappenden
    // Fenstern, an zwei Stellen), kein Aussetzer: Sie werden benannt und nicht in die Gates gezählt.
    e.protokoll("doppelte_einsaetze_dehnungsartefakt", b.doppelt as f64, "");
    // L/R gekoppelt: rechts ist −0,5 mal links, Frame für Frame (eine Skalierung mit 0,5 ist in Gleitkomma exakt).
    let kopplung = l
        .links
        .iter()
        .zip(&l.rechts)
        .map(|(&a, &r)| (f64::from(r) + 0.5 * f64::from(a)).abs())
        .fold(0.0f64, f64::max);
    e.pruefe_max("lr_kopplung_max_abweichung", kopplung, NULL_MAX_FEHLER, "");
    e
}

#[test]
fn pitch_01_klicks_und_transienten_bleiben_lokalisierbar_und_lr_gekoppelt() {
    let klicks = einsaetze_b(
        RATE,
        QUELLE_S,
        &[0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0, 4.5, 5.0],
        Einsatz::Klick,
        SEED,
    );
    // Transienten an unregelmäßigen Stellen (aus dem Seed).
    let mut z = Zufall::neu(SEED ^ 0x7e57);
    let stellen: Vec<f64> = (0..8)
        .map(|i| 0.5 + 0.65 * f64::from(i) + 0.2 * (z.gleichverteilt() + 1.0) / 2.0)
        .collect();
    let transienten = einsaetze_b(RATE, QUELLE_S, &stellen, Einsatz::Transient, SEED ^ 0x7e57);
    let mut gefallen = Vec::new();
    for q in [&klicks, &transienten] {
        for (keylock, tempo) in GATE_ZELLEN {
            einsaetze(q, keylock, tempo, 0.0, true).sammle(&mut gefallen);
        }
        for (keylock, tempo) in GRENZ_ZELLEN {
            einsaetze(q, keylock, tempo, 0.0, false).sammle(&mut gefallen);
        }
    }
    melde_gefallene(&gefallen);
}

/// Kontrolle: Erwartet der Melder die Einsätze zu spät (um 3 000 Frames verschoben), schlägt die Lage an.
#[test]
fn pitch_01_gegenprobe_eine_verschobene_erwartung_macht_die_lage_rot() {
    let klicks = einsaetze_b(
        RATE,
        QUELLE_S,
        &[0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0, 4.5, 5.0],
        Einsatz::Klick,
        SEED,
    );
    // Ohne Key-Lock (Grenze `KLICK_WANDLER_MAX`, 8 Frames): Mit dem Versatz verfehlt jeder Einsatz sein Fenster oder
    // seine Lage.
    einsaetze(&klicks, false, 1.08, 3_000.0, true).erwarte_gefallen(&["verlorene_einsaetze"]);
}

// ── Der Sprung unter Key-Lock: wie lange klingt die alte Stelle nach? ───────────────

/// Wie viele Ausgabeframes nach einem Sprung vergehen, bis die neue Stelle zu hören ist (Ausschlag über 0,25), bei
/// einem Deck im Lauf. Die Quelle ist still bis 3 s und trägt danach 440 Hz; das Deck läuft eine Sekunde in der
/// Stille und springt dann auf 4 s.
///
/// Ohne Key-Lock blendet der Sprung über 128 Frames von der alten in die neue Stelle.
fn sprung_latenz(keylock: bool, tempo: f64, cue_play: bool) -> usize {
    let n = frames_von(RATE, 8.0);
    let links: Vec<f32> = (0..n)
        .map(|i| {
            if i < 144_000 {
                0.0
            } else {
                (0.5 * (TAU * 440.0 * i as f64 / f64::from(RATE)).sin()) as f32
            }
        })
        .collect();
    let q = stereo(
        "Q13",
        format!("Q13 still bis 3 s, danach 440 Hz, {RATE} Hz, {n} Frames"),
        RATE,
        &links,
        &links,
        None,
    );
    let mut d = Deck::neu(RATE as f32);
    assert!(
        d.lade(q.track()).is_none(),
        "erstes Laden gibt nichts zurück"
    );
    d.setze_keylock(keylock);
    d.setze_pitch(tempo);
    d.play();
    for _ in 0..48_000 {
        let _ = d.naechster_frame();
    }
    if cue_play {
        d.pause();
        for _ in 0..4_800 {
            let _ = d.naechster_frame();
        }
    }
    d.suche(192_000);
    if cue_play {
        d.play();
    }
    for k in 0..8_000 {
        if d.naechster_frame().0.abs() > 0.25 {
            return k;
        }
    }
    8_000
}

/// Die Latenz des Sprungs, gemessen und benannt.
#[test]
fn pitch_01_ein_sprung_unter_key_lock_wirkt_um_den_vorlauf_des_dehners_spaeter() {
    let mut e = neuer_fall("PITCH-01", "sprung_latenz");
    e.lauf(RATE, 2, 1, "deck-frame-fuer-frame", 8_000, &[]);
    e.ereignis(48_000, "DeckSuche auf 192 000 (4 s)");
    let ohne = sprung_latenz(false, 1.0, false);
    e.protokoll("latenz_varispeed_frames", ohne as f64, "Frames");
    e.pruefe_max(
        "latenz_varispeed_hoechstens_blende_frames",
        ohne as f64,
        200.0,
        "Frames",
    );
    for tempo in [1.0, 1.08, 0.92] {
        let mit = sprung_latenz(true, tempo, false);
        e.protokoll(
            &format!("latenz_keylock_tempo_{tempo}_frames"),
            mit as f64,
            "Frames",
        );
        e.pruefe_max(
            &format!("latenz_keylock_tempo_{tempo}_hoechstens_anlauf_frames"),
            mit as f64,
            600.0,
            "Frames",
        );
    }
    // „Cue, Play“: ohne Key-Lock und mit.
    let cue_ohne = sprung_latenz(false, 1.0, true);
    e.protokoll("cue_play_varispeed_frames", cue_ohne as f64, "Frames");
    e.pruefe_max(
        "cue_play_varispeed_hoechstens_blende_frames",
        cue_ohne as f64,
        600.0,
        "Frames",
    );
    for tempo in [1.0, 1.08] {
        let cue_mit = sprung_latenz(true, tempo, true);
        e.protokoll(
            &format!("cue_play_keylock_tempo_{tempo}_frames"),
            cue_mit as f64,
            "Frames",
        );
        e.pruefe_max(
            &format!("cue_play_keylock_tempo_{tempo}_hoechstens_anlauf_frames"),
            cue_mit as f64,
            600.0,
            "Frames",
        );
    }
    e.erwarte_bestanden();
}

// ── Stereo-Ambience ─────────────────────────────────────────────────────────────────

/// Die Korrelation der beiden Seiten (Pearson, im Mittel nullfrei genug für Rauschen).
fn korrelation(l: &[f32], r: &[f32]) -> f64 {
    let (mut sll, mut srr, mut slr) = (0.0f64, 0.0f64, 0.0f64);
    for (&a, &b) in l.iter().zip(r) {
        let (a, b) = (f64::from(a), f64::from(b));
        sll += a * a;
        srr += b * b;
        slr += a * b;
    }
    slr / (sll * srr).sqrt()
}

fn ambience(q: &Fixture, keylock: bool, tempo: f64, gate: bool) -> Ergebnis {
    let mut e = neuer_fall(
        "PITCH-01",
        &format!(
            "ambience_{}_{}",
            if keylock { "keylock" } else { "varispeed" },
            tempo
        ),
    );
    let l = deck_lauf(q, keylock, tempo);
    kopf(&mut e, q, keylock, tempo, l.links.len());
    let a = frames_von(RATE, ANLAUF_S);
    let n = 4 * FENSTER;
    let aus = korrelation(&l.links[a..a + n], &l.rechts[a..a + n]);
    // Die Korrelation der ganzen Quelle: Bei einem anderen Tempo liest der Ausgang eine andere Strecke des Rauschens
    // als dieselben Frames der Quelle, und zwei Schätzungen über verschiedene Strecken streuen um rund 0,02 — die
    // der ganzen Quelle (288 000 Frames) um ein Viertel davon.
    let quelle = korrelation(&q.kanal(0), &q.kanal(1));
    e.protokoll("korrelation_quelle", quelle, "");
    e.protokoll("korrelation_ausgang", aus, "");
    let abweichung = (aus - quelle).abs();
    if gate {
        // Drei Standardabweichungen der Schätzung des Ausgangs (65 536 Frames, rund 0,01).
        e.pruefe_max("korrelation_abweichung", abweichung, 0.06, "");
    } else {
        e.protokoll("korrelation_abweichung", abweichung, "");
        e.pruefe_max("grenzfall_korrelation_bleibt_nah", abweichung, 0.15, "");
    }
    e
}

#[test]
fn pitch_01_die_stereo_ambience_behaelt_ihre_korrelation() {
    let q = ambience_b(RATE, QUELLE_S, SEED);
    let mut gefallen = Vec::new();
    for (keylock, tempo) in GATE_ZELLEN {
        ambience(&q, keylock, tempo, true).sammle(&mut gefallen);
    }
    for (keylock, tempo) in GRENZ_ZELLEN {
        ambience(&q, keylock, tempo, false).sammle(&mut gefallen);
    }
    melde_gefallene(&gefallen);
}

/// Kontrolle: Ein Deck, das die beiden Seiten gegeneinander verschöbe, würde die Korrelation zerstören — hier
/// gerechnet an der Quelle selbst: Um 40 Frames versetzt ist die Korrelation ein anderer Wert, und der Melder sieht es.
#[test]
fn pitch_01_gegenprobe_ein_seitenversatz_aendert_die_korrelation() {
    let q = ambience_b(RATE, QUELLE_S, SEED);
    let a = frames_von(RATE, ANLAUF_S);
    let n = 4 * FENSTER;
    let (l, r) = (q.kanal(0), q.kanal(1));
    let gleich = korrelation(&l[a..a + n], &r[a..a + n]);
    let versetzt = korrelation(&l[a..a + n], &r[a + 40..a + 40 + n]);
    assert!(
        (gleich - versetzt).abs() > 0.03,
        "der Melder sieht einen Seitenversatz von 40 Frames nicht: {gleich} gegen {versetzt}"
    );
}

/// Die Selbstprüfung des Materials: fester Seed, gleicher Hash, andere Seeds andere Hashes.
#[test]
fn das_material_ist_deterministisch_und_der_seed_wirkt() {
    assert_eq!(
        ambience_b(RATE, 1.0, SEED).hash(),
        ambience_b(RATE, 1.0, SEED).hash()
    );
    assert_ne!(
        ambience_b(RATE, 1.0, SEED).hash(),
        ambience_b(RATE, 1.0, SEED + 1).hash()
    );
    let b = q09_bass(RATE, 1.0);
    assert_eq!(b.frames(), RATE as usize);
    assert_eq!(b.hash(), q09_bass(RATE, 1.0).hash());
}
