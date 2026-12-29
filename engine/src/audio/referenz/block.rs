//! Kein verlorenes oder doppeltes Ereignis; keine 0-Strecke, Wiederholung oder Kante ohne vereinbarte Hülle. Zeitlage
//! höchstens 1 Frame.
//!
//! Wie die Blockgrenze auf das Ereignis fällt: Die Sitzung teilt einen Block, der über einen Eingriff hinwegliefe.
//! Ein Eingriff mit Befehlen (der Sprung, das Setzen der Schleife) legt sie auf den Frame; ein leerer Eingriff auf
//! dem Frame, an dem die Schleife wickelt, tut es für das Loopende. Das Ergebnis wird für vier Blockpläne verglichen
//! — 480 (10 ms bei 48 kHz), 127 (krumm), 1 024 und der wechselnde Plan — und muss Bit für Bit gleich sein.

use super::abgriff::Abgriffstelle;
use super::ergebnis::{Ergebnis, melde_gefallene};
use super::fixtures::{Fixture, q04_ton};
use super::gemeinsam::{kopf, pruefe_ehrlichen_lauf, setup_kanaele};
use super::messung::{differenz, seite};
use super::sitzung::{Aufbau, Aufnahme, Blockplan, Eingriff, Lauf, Sitzung, deck};
use super::vertrag::{NULL_MAX_FEHLER, RATE_HAUPT};
use crate::commands::AudioBefehl;

const RATE: u32 = RATE_HAUPT;
/// Die Blende des Decks in Frames (`BLENDE_FRAMES`, privat in `deck/player.rs`): die vereinbarte Hülle.
const BLENDE: usize = 128;
/// Der Frame des Sprungs und sein Ziel in der Quelle.
const SPRUNG_FRAME: usize = 24_000;
const SPRUNG_ZIEL: usize = 90_000;
/// Die Schleife: Anfang (zugleich der Frame, an dem sie gesetzt wird — der Zeiger steht dort genau) und Länge.
const SCHLEIFE_VON: usize = 12_000;
const SCHLEIFE_LAENGE: usize = 2_400;
const WRAPS: usize = 3;

fn neuer_fall(fall: &str) -> Ergebnis {
    Ergebnis::neu(
        "Blockprobe",
        fall,
        &format!("TONHOEHE-CB-G2-TRANSPARENT-{RATE}"),
    )
    .bereich("TONHOEHE")
}

/// Die vier Blockpläne des Vergleichs.
fn plaene() -> Vec<Blockplan> {
    vec![
        Blockplan::fest(480),
        Blockplan::fest(127),
        Blockplan::fest(1_024),
        Blockplan::wechselnd(),
    ]
}

/// Der Ton, den das Deck spielt: 997 Hz bei −6 dBFS, ein Sinus, der nie lange still ist.
fn quelle(frames: usize) -> Fixture {
    q04_ton(RATE, frames, 997.0, -6.0)
}

/// Ein Lauf des Decks im Produktions-Callback: Setup zeitlos (laden, Fader 0 dB, Play), dann die Eingriffe auf ihren
/// Frames. Abgegriffen wird hinter Trim, Isolator und Filter (`VorKanalfx`): bei neutralen Reglern ein bitgleicher
/// Durchgang.
fn lauf_mit(
    q: &Fixture,
    frames: usize,
    plan: &Blockplan,
    eingriffe: Vec<Eingriff>,
) -> (Aufnahme, Vec<f32>) {
    let aufbau = Aufbau::stereo(RATE);
    let mut s = Sitzung::neu(aufbau);
    s.befehle_anwenden(setup_kanaele(&[q]));
    let a = s.lauf(Lauf {
        frames,
        aktive_kanaele: 1,
        blockplan: plan,
        eingriffe,
    });
    let x = seite(a.rekorder.kanal(Abgriffstelle::VorKanalfx, 0), 0);
    (a, x)
}

/// Die längste Folge exakter Nullen in `x`.
pub(super) fn laengste_nullstrecke(x: &[f32]) -> usize {
    let (mut lauf, mut beste) = (0usize, 0usize);
    for &s in x {
        if s == 0.0 {
            lauf += 1;
            beste = beste.max(lauf);
        } else {
            lauf = 0;
        }
    }
    beste
}

/// Der kleinste Effektivwert über Fenster von 100 Frames — ein Aussetzer macht ein Fenster leise.
pub(super) fn leisestes_fenster(x: &[f32]) -> f64 {
    x.as_chunks::<100>()
        .0
        .iter()
        .map(|c| (c.iter().map(|&s| f64::from(s) * f64::from(s)).sum::<f64>() / 100.0).sqrt())
        .fold(f64::INFINITY, f64::min)
}

// ── Sprung ──────────────────────────────────────────────────────────────────────────

/// Die Erwartung für den Sprung, aus der Quelle gerechnet. `versatz` verschiebt das Ziel (die Kontrolle um einen
/// Frame), `hart` lässt die Blende weg (die Kontrolle der Kante ohne Hülle).
fn sprung_soll(quelle: &[f32], frames: usize, versatz: usize, hart: bool) -> Vec<f32> {
    (0..frames)
        .map(|n| {
            if n < SPRUNG_FRAME {
                return quelle[n];
            }
            let k = n - SPRUNG_FRAME;
            let neu = f64::from(quelle[SPRUNG_ZIEL + versatz + k]);
            if hart || k >= BLENDE {
                return neu as f32;
            }
            // Das Gewicht der alten Stelle sinkt von 1 auf 1/128: Der erste Frame nach dem Sprung ist noch ganz die alte
            // Stelle (der Zeiger läuft weiter), der 128. fast ganz die neue.
            let alt_gewicht = (BLENDE - k) as f64 / BLENDE as f64;
            let alt = f64::from(quelle[SPRUNG_FRAME + k]);
            (neu * (1.0 - alt_gewicht) + alt * alt_gewicht) as f32
        })
        .collect()
}

/// Ein Sprung auf einer Blockgrenze, bei einem Blockplan. Rückgabe: Ergebnis und der Ausgang (für den Planvergleich).
fn sprung_fall(plan: &Blockplan, versatz: usize, hart: bool) -> (Ergebnis, Vec<f32>) {
    let frames = SPRUNG_FRAME + 4_000;
    let q = quelle(SPRUNG_ZIEL + 8_000);
    let mut e = neuer_fall(&format!(
        "sprung_{}{}{}",
        plan.name(),
        if versatz > 0 {
            "_ziel_um_einen_frame_daneben"
        } else {
            ""
        },
        if hart { "_ohne_blende" } else { "" }
    ));
    e.quelle(&q.name, &q.hash_hex());
    let eingriffe = vec![Eingriff::neu(
        SPRUNG_FRAME,
        "DeckSuche (die Blockgrenze liegt genau hier)",
        vec![AudioBefehl::DeckSuche(deck(0), SPRUNG_ZIEL as u64)],
    )];
    let (a, x) = lauf_mit(&q, frames, plan, eingriffe);
    kopf(&mut e, &a, plan, 1);
    pruefe_ehrlichen_lauf(&mut e, &a);
    let quelle_links = q.kanal(0);
    let soll = sprung_soll(&quelle_links, frames, versatz, hart);
    let von = 8_000;
    // Vor dem Sprung: die Quelle, bitgleich.
    e.pruefe_wahr(
        "vor_dem_sprung_bitgleich_die_quelle",
        differenz(&x[von..SPRUNG_FRAME], &quelle_links[von..SPRUNG_FRAME]).bitgleich,
        "Zeitlage null Frames vor dem Ereignis",
    );
    // Hinter der Blende: die Quelle am Ziel, bitgleich (Zeitlage null Frames).
    let nach = SPRUNG_FRAME + BLENDE..frames;
    let d_nach = differenz(&x[nach.clone()], &soll[nach]);
    e.pruefe_wahr(
        "hinter_der_blende_bitgleich_die_quelle_am_ziel",
        d_nach.bitgleich,
        "Zeitlage null Frames nach dem Sprung",
    );
    let d_blende = differenz(
        &x[SPRUNG_FRAME..SPRUNG_FRAME + BLENDE],
        &soll[SPRUNG_FRAME..SPRUNG_FRAME + BLENDE],
    );
    e.pruefe_max(
        "blende_gegen_erwartung_max_fehler",
        d_blende.max_fehler,
        NULL_MAX_FEHLER,
        "",
    );
    // Keine Nullstrecke, kein Aussetzer.
    e.pruefe_max(
        "laengste_nullstrecke_frames",
        laengste_nullstrecke(&x[von..]) as f64,
        3.0,
        "Frames",
    );
    e.pruefe_min(
        "leisestes_fenster_rms",
        leisestes_fenster(&x[von..]),
        0.1,
        "",
    );
    (e, x)
}

#[test]
fn block_02_sprung_auf_der_blockgrenze_hat_zeitlage_null_und_eine_hoerbare_huelle() {
    let mut gefallen = Vec::new();
    let mut ausgaenge = Vec::new();
    for plan in plaene() {
        let (e, x) = sprung_fall(&plan, 0, false);
        e.sammle(&mut gefallen);
        ausgaenge.push((plan.name().to_string(), x));
    }
    melde_gefallene(&gefallen);
    for (name, x) in &ausgaenge[1..] {
        assert!(
            differenz(x, &ausgaenge[0].1).bitgleich,
            "Der Sprung hängt vom Blockzuschnitt ab: {name} gegen {}",
            ausgaenge[0].0
        );
    }
}

/// Kontrollen des Sprungs: Ein Ziel, das einen Frame daneben liegt, und eine Kante ohne Hülle müssen rot werden.
#[test]
fn block_02_gegenprobe_ein_frame_versatz_und_eine_kante_ohne_huelle_machen_den_sprung_rot() {
    let plan = Blockplan::fest(480);
    sprung_fall(&plan, 1, false)
        .0
        .erwarte_gefallen(&["hinter_der_blende_bitgleich_die_quelle_am_ziel"]);
    sprung_fall(&plan, 0, true)
        .0
        .erwarte_gefallen(&["blende_gegen_erwartung_max_fehler"]);
}

// ── Loopende ────────────────────────────────────────────────────────────────────────

/// Die Erwartung für die Schleife. `laenge` ist die Länge, mit der gerechnet wird (die Kontrolle um einen Frame).
/// Rückgabe: die Erwartung und, je Frame, ob er in einer Blende am Wrap liegt.
fn schleife_soll(quelle: &[f32], frames: usize, laenge: usize) -> (Vec<f32>, Vec<bool>) {
    let mut soll = Vec::with_capacity(frames);
    let mut in_blende = Vec::with_capacity(frames);
    for n in 0..frames {
        if n < SCHLEIFE_VON {
            soll.push(quelle[n]);
            in_blende.push(false);
            continue;
        }
        let p = n - SCHLEIFE_VON;
        let (umlauf, k) = (p / laenge, p % laenge);
        let neu = f64::from(quelle[SCHLEIFE_VON + k]);
        if umlauf >= 1 && k < BLENDE {
            // Der letzte Wert des Schleifenendes wird gehalten und in den Anfang ausgeblendet.
            let halt = f64::from(quelle[SCHLEIFE_VON + laenge - 1]);
            let alt_gewicht = (BLENDE - k) as f64 / BLENDE as f64;
            soll.push((neu * (1.0 - alt_gewicht) + halt * alt_gewicht) as f32);
            in_blende.push(true);
        } else {
            soll.push(neu as f32);
            in_blende.push(false);
        }
    }
    (soll, in_blende)
}

/// Eine Schleife, deren Wraps auf Blockgrenzen liegen, bei einem Blockplan.
fn schleife_fall(plan: &Blockplan, laenge_annahme: usize) -> (Ergebnis, Vec<f32>) {
    let frames = SCHLEIFE_VON + (WRAPS + 1) * SCHLEIFE_LAENGE;
    let q = quelle(frames + 4_000);
    let mut e = neuer_fall(&format!(
        "loopende_{}{}",
        plan.name(),
        if laenge_annahme == SCHLEIFE_LAENGE {
            ""
        } else {
            "_laenge_um_einen_frame_daneben"
        }
    ));
    e.quelle(&q.name, &q.hash_hex());
    let mut eingriffe = vec![Eingriff::neu(
        SCHLEIFE_VON,
        "DeckLoop (der Zeiger steht genau auf dem Anfang)",
        vec![AudioBefehl::DeckLoop(
            deck(0),
            SCHLEIFE_VON as u64,
            (SCHLEIFE_VON + SCHLEIFE_LAENGE) as u64,
        )],
    )];
    // Ein leerer Eingriff auf jedem Wrap legt die Blockgrenze genau dorthin.
    for j in 1..=WRAPS {
        eingriffe.push(Eingriff::neu(
            SCHLEIFE_VON + j * SCHLEIFE_LAENGE,
            "Loopende (die Blockgrenze liegt genau hier)",
            Vec::new(),
        ));
    }
    let (a, x) = lauf_mit(&q, frames, plan, eingriffe);
    kopf(&mut e, &a, plan, 1);
    pruefe_ehrlichen_lauf(&mut e, &a);
    let quelle_links = q.kanal(0);
    let (soll, in_blende) = schleife_soll(&quelle_links, frames, laenge_annahme);
    let von = 8_000;
    // Außerhalb der Blenden: die Quelle in der Schleife, bitgleich — kein verlorenes, kein doppeltes Wickeln.
    let (x_aus, soll_aus): (Vec<f32>, Vec<f32>) = (von..frames)
        .filter(|&n| !in_blende[n])
        .map(|n| (x[n], soll[n]))
        .unzip();
    e.pruefe_wahr(
        "ausserhalb_der_blenden_bitgleich_die_schleife",
        differenz(&x_aus, &soll_aus).bitgleich,
        "die Schleife wickelt auf den Frame genau, jeden Umlauf",
    );
    let (x_bl, soll_bl): (Vec<f32>, Vec<f32>) = (von..frames)
        .filter(|&n| in_blende[n])
        .map(|n| (x[n], soll[n]))
        .unzip();
    e.pruefe_min(
        "blendenframes_gesehen",
        x_bl.len() as f64,
        (WRAPS * BLENDE) as f64,
        "Frames",
    );
    e.pruefe_max(
        "blenden_gegen_erwartung_max_fehler",
        differenz(&x_bl, &soll_bl).max_fehler,
        NULL_MAX_FEHLER,
        "",
    );
    e.pruefe_max(
        "laengste_nullstrecke_frames",
        laengste_nullstrecke(&x[von..]) as f64,
        3.0,
        "Frames",
    );
    e.pruefe_min(
        "leisestes_fenster_rms",
        leisestes_fenster(&x[von..]),
        0.1,
        "",
    );
    (e, x)
}

#[test]
fn block_02_loopende_auf_der_blockgrenze_wickelt_auf_den_frame_genau() {
    let mut gefallen = Vec::new();
    let mut ausgaenge = Vec::new();
    for plan in plaene() {
        let (e, x) = schleife_fall(&plan, SCHLEIFE_LAENGE);
        e.sammle(&mut gefallen);
        ausgaenge.push((plan.name().to_string(), x));
    }
    melde_gefallene(&gefallen);
    for (name, x) in &ausgaenge[1..] {
        assert!(
            differenz(x, &ausgaenge[0].1).bitgleich,
            "Das Loopende hängt vom Blockzuschnitt ab: {name} gegen {}",
            ausgaenge[0].0
        );
    }
}

/// Kontrolle des Loopendes: Wird mit einer um einen Frame zu langen Schleife gerechnet, schlägt der Melder an.
#[test]
fn block_02_gegenprobe_eine_schleife_um_einen_frame_daneben_macht_das_loopende_rot() {
    schleife_fall(&Blockplan::fest(480), SCHLEIFE_LAENGE + 1)
        .0
        .erwarte_gefallen(&["ausserhalb_der_blenden_bitgleich_die_schleife"]);
}
