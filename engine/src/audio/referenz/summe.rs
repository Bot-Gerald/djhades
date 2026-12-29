//! Was die Kurven tun:
//!
//! | Kurve | Mitte (`p = 0`) | zwei korrelierte Kanäle | zwei unkorrelierte Kanäle |
//! |---|---|---|---|
//! | Mix (additiv, Vorgabe) | beide Seiten 1,0 | +6,02 dB | +3,01 dB |
//! | Club (konstante Leistung) | beide 0,7071 (−3,01 dB) | +3,01 dB | ±0,00 dB |
//! | Cut (Exponent 1000) | beide 0,7071, schon knapp daneben eine Seite 0 | +3,01 dB | ±0,00 dB |
//!
//! Das ist die Kurve — kein versteckter Kanalteiler (+24,08 dB bei 16 korrelierten Kanälen), und der
//! Schutz (die Decke der Ausgangsstufe) greift erst darüber. Wer in der Mitte zwei gleichlaute, gleiche
//! Spuren auf `Mix` hat, hört +6 dB: Das ist der „Worst Case“ aus `engine.rs`, keine Panne.
//!
//! Pipeline-ID: `SUMME-CB-G2-TRANSPARENT-48000`.

use std::ops::Range;

use super::abgriff::Abgriffstelle;
use super::ergebnis::{Ergebnis, melde_gefallene};
use super::fixtures::{Fixture, q03, q04_ton};
use super::gemeinsam::{
    beide, frames_aus, isolator_uebertragung, kopf, neuer_fall,
    pruefe_ausgang_ist_verzoegerte_summe, pruefe_ehrlichen_lauf, setup_kanaele,
};
use super::messung::{dbfs, differenz, max_abs, schlimmer, seite, sinus_fit};
use super::sitzung::{Aufbau, Aufnahme, Blockplan, Eingriff, Lauf, Sitzung, deck};
use super::vertrag::{RATE_HAUPT, SEED, SUM_GAIN_ABWEICHUNG_DB, SUM_STILL_DBFS};
use crate::audio::Effekttyp;
use crate::audio::dsp::{Band, Form, Kurve, TRENNUNG_1_HZ, TRENNUNG_2_HZ, gains_form};
use crate::audio::master::{Mastermodus, Masterqualitaet};
use crate::commands::AudioBefehl;
use crate::server::XfadeSeite;

/// Der Ton, an dem gemessen wird: 1000 Hz sind bei 48 kHz genau 48 Frames je Periode, und die
/// Echozeiten der Matrix (0,125 s und 0,25 s) sind ganze Vielfache davon — die Fahne eines Echos
/// ohne Rückkopplung liegt damit gleichphasig auf dem trockenen Signal.
const TON_HZ: f64 = 1000.0;

// ═════════════════════════════════════════════════════════════════════════════════════
// Die Kurventabelle — das Orakel für die Crossfader-Gains
// ═════════════════════════════════════════════════════════════════════════════════════

/// `(Kurve, Position, Gain A, Gain B)`. Sie steht hier ein zweites Mal, weil sie das Orakel ist:
/// Der Prüfling schickt `gains_form(..)` über den Befehlsring, und was im Ton ankommt, wird gegen
/// diese Zahlen gehalten.
#[allow(clippy::approx_constant)]
const KURVENWERTE: [(Kurve, f32, f32, f32); 27] = [
    (Kurve::Mix, -1.0, 1.0, 0.0),
    (Kurve::Mix, -0.75, 1.0, 2.5e-1),
    (Kurve::Mix, -0.5, 1.0, 5e-1),
    (Kurve::Mix, -0.25, 1.0, 7.5e-1),
    (Kurve::Mix, 0.0, 1.0, 1.0),
    (Kurve::Mix, 0.25, 7.5e-1, 1.0),
    (Kurve::Mix, 0.5, 5e-1, 1.0),
    (Kurve::Mix, 0.75, 2.5e-1, 1.0),
    (Kurve::Mix, 1.0, 0.0, 1.0),
    (Kurve::Club, -1.0, 1.0, 0.0),
    (Kurve::Club, -0.75, 9.994_801e-1, 3.224_129_2e-2),
    (Kurve::Club, -0.5, 9.899_494_6e-1, 1.414_213_6e-1),
    (Kurve::Club, -0.25, 9.312_427_6e-1, 3.643_993_4e-1),
    (Kurve::Club, 0.0, 7.071_067_7e-1, 7.071_067_7e-1),
    (Kurve::Club, 0.25, 3.643_993_4e-1, 9.312_427_6e-1),
    (Kurve::Club, 0.5, 1.414_213_6e-1, 9.899_494_6e-1),
    (Kurve::Club, 0.75, 3.224_129_2e-2, 9.994_801e-1),
    (Kurve::Club, 1.0, 0.0, 1.0),
    (Kurve::Cut, -1.0, 1.0, 0.0),
    (Kurve::Cut, -0.75, 1.0, 0.0),
    (Kurve::Cut, -0.5, 1.0, 0.0),
    (Kurve::Cut, -0.25, 1.0, 0.0),
    (Kurve::Cut, 0.0, 7.071_067_7e-1, 7.071_067_7e-1),
    (Kurve::Cut, 0.25, 0.0, 1.0),
    (Kurve::Cut, 0.5, 0.0, 1.0),
    (Kurve::Cut, 0.75, 0.0, 1.0),
    (Kurve::Cut, 1.0, 0.0, 1.0),
];

/// Die Gains der Tabelle für eine Kurve an einer Position der Tabelle.
fn kurvenwert(kurve: Kurve, p: f32) -> (f32, f32) {
    KURVENWERTE
        .iter()
        .find(|(k, q, _, _)| *k == kurve && *q == p)
        .map(|&(_, _, a, b)| (a, b))
        .unwrap_or_else(|| panic!("{kurve:?} bei {p} steht nicht in der Tabelle"))
}

fn kurve_kurz(k: Kurve) -> &'static str {
    match k {
        Kurve::Mix => "mix",
        Kurve::Club => "club",
        Kurve::Cut => "cut",
    }
}

fn seite_kurz(s: XfadeSeite) -> &'static str {
    match s {
        XfadeSeite::A => "a",
        XfadeSeite::B => "b",
        XfadeSeite::Durch => "durch",
    }
}

/// Der Faktor, den ein Kanal von den zwei Crossfader-Gains bekommt: A bekommt `a`, B bekommt `b`,
/// „durch“ bleibt vom Fader unberührt (1,0) — das ist die Abwesenheit einer Kurve.
fn gain_der_seite(s: XfadeSeite, a: f32, b: f32) -> f32 {
    match s {
        XfadeSeite::A => a,
        XfadeSeite::B => b,
        XfadeSeite::Durch => 1.0,
    }
}

fn amplitude(spur: &[f32], fenster: &Range<usize>, hz: f64, rate: u32) -> f64 {
    sinus_fit(&spur[fenster.clone()], hz, f64::from(rate)).0
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Gains am Crossfader, Kurve × Position × Zuweisung
// ═════════════════════════════════════════════════════════════════════════════════════

const SUM03_S: f64 = 0.6;
const EINGRIFF_S: f64 = 0.05;
/// Die Amplitude jeder Quelle: −26 dBFS. Drei Kanäle summieren sich höchstens auf 0,15.
const DBFS: f64 = -26.0;

fn fenster_b(rate: u32) -> Range<usize> {
    frames_aus(rate, 0.3)..frames_aus(rate, SUM03_S)
}

const TABELLE_B: &str = "gains_form_gegen_tabelle_max_abweichung";
const SUMME_C: &str = "summe_gain_abweichung_db";

/// Ein Lauf: drei Kanäle mit derselben Quelle auf den Seiten `seiten`, der Crossfader fährt bei
/// 0,05 s auf `(a, b)`.
fn lauf_drei_kanaele(
    rate: u32,
    quellen: [&Fixture; 3],
    seiten: [XfadeSeite; 3],
    a: f32,
    b: f32,
) -> Aufnahme {
    let aufbau = Aufbau::stereo(rate);
    let mut setup = setup_kanaele(&quellen);
    for (k, s) in seiten.iter().enumerate() {
        setup.push(AudioBefehl::XfadeSeite(deck(k), *s));
    }
    let mut sitzung = Sitzung::neu(aufbau);
    sitzung.befehle_anwenden(setup);
    let plan = Blockplan::fest(480);
    sitzung.lauf(Lauf {
        frames: frames_aus(rate, SUM03_S),
        aktive_kanaele: 3,
        blockplan: &plan,
        eingriffe: vec![Eingriff::neu(
            frames_aus(rate, EINGRIFF_S),
            "Crossfader auf die Gains der Tabelle",
            vec![AudioBefehl::Crossfader { a, b }],
        )],
    })
}

fn sum_03(kurve: Kurve, p: f32, seiten: [XfadeSeite; 3]) -> Ergebnis {
    let rate = RATE_HAUPT;
    let aufbau = Aufbau::stereo(rate);
    let name = format!(
        "{}_p{:+.2}_{}",
        kurve_kurz(kurve),
        p,
        seiten.map(seite_kurz).join("")
    );
    let mut e = neuer_fall("Summenprobe", &name, aufbau);
    let q = q04_ton(rate, frames_aus(rate, SUM03_S), TON_HZ, DBFS);
    e.quelle(&q.name, &q.hash_hex());
    let (ea, eb) = kurvenwert(kurve, p);
    // Die Kurve selbst (Steuerpfad) stimmt mit der Tabelle überein — sonst misst der Fall unten
    // die falsche Zahl.
    let (ga, gb) = gains_form(p, Form::fest(kurve));
    e.pruefe_max(
        TABELLE_B,
        f64::from((ga - ea).abs().max((gb - eb).abs())),
        1e-6,
        "",
    );
    e.ereignis(
        frames_aus(rate, EINGRIFF_S),
        &format!("Crossfader {kurve:?} bei {p:+.2}: A {ea:.6}, B {eb:.6}"),
    );
    let a = lauf_drei_kanaele(rate, [&q, &q, &q], seiten, ga, gb);
    let plan = Blockplan::fest(480);
    kopf(&mut e, &a, &plan, 3);
    pruefe_ehrlichen_lauf(&mut e, &a);
    pruefe_ausgang_ist_verzoegerte_summe(&mut e, &a);

    let f = fenster_b(rate);
    let quelle = amplitude(&q.kanal(0), &f, TON_HZ, rate);
    let mut erwartete_summe = 0.0f64;
    for (k, s) in seiten.iter().enumerate() {
        let soll = f64::from(gain_der_seite(*s, ea, eb));
        erwartete_summe += soll;
        for (seitenname, kanalseite) in [("links", 0usize), ("rechts", 1)] {
            let vor = seite(a.rekorder.kanal(Abgriffstelle::VorKanalfx, k), kanalseite);
            let nach = seite(a.rekorder.kanal(Abgriffstelle::NachFader, k), kanalseite);
            let name = format!("kanal_{}_{seitenname}", k + 1);
            if soll == 0.0 {
                // Gain null heißt Stille — nicht „klein“: exakt, unter −110 dBFS.
                e.pruefe_max(
                    &format!("{name}_still_dbfs"),
                    dbfs(max_abs(&nach[f.clone()])),
                    SUM_STILL_DBFS,
                    "dBFS",
                );
            } else {
                let gemessen =
                    amplitude(&nach, &f, TON_HZ, rate) / amplitude(&vor, &f, TON_HZ, rate);
                e.pruefe_max(
                    &format!("{name}_gain_abweichung_db"),
                    (20.0 * (gemessen / soll).log10()).abs(),
                    SUM_GAIN_ABWEICHUNG_DB,
                    "dB",
                );
                if seitenname == "links" {
                    e.protokoll(&format!("{name}_gain_db"), 20.0 * gemessen.log10(), "dB");
                }
            }
        }
    }
    // Die Summe vor jeder Nichtlinearität: gleiche (korrelierte) Kanäle addieren ihre Gains.
    let vor_master = seite(a.rekorder.summe(Abgriffstelle::VorMaster), 0);
    let gemessen = amplitude(&vor_master, &f, TON_HZ, rate) / quelle;
    e.pruefe_max(
        SUMME_C,
        (20.0 * (gemessen / erwartete_summe).log10()).abs(),
        SUM_GAIN_ABWEICHUNG_DB,
        "dB",
    );
    e.protokoll(
        "summe_gain_db_gegen_einem_kanal",
        20.0 * gemessen.log10(),
        "dB",
    );
    e
}

#[test]
fn summe_gains_entsprechen_den_kurvenwerten_kurve_mal_position() {
    let mut gefallen = Vec::new();
    for kurve in [Kurve::Mix, Kurve::Club, Kurve::Cut] {
        for p in [-1.0f32, -0.75, -0.5, -0.25, 0.0, 0.25, 0.5, 0.75, 1.0] {
            sum_03(kurve, p, [XfadeSeite::A, XfadeSeite::B, XfadeSeite::Durch])
                .sammle(&mut gefallen);
        }
    }
    melde_gefallene(&gefallen);
}

/// Dieselben Gains mit vertauschten Seiten: A bekommt `a`, B bekommt `b` — auf dem Kanal, der
/// gerade auf A oder B liegt, nicht auf einem festen. Und alle drei „durch“: der Fader ist weg.
#[test]
fn summe_zuweisung_durch_a_b_folgt_dem_kanal() {
    let mut gefallen = Vec::new();
    for kurve in [Kurve::Mix, Kurve::Club, Kurve::Cut] {
        for p in [-0.5f32, 0.75] {
            sum_03(kurve, p, [XfadeSeite::B, XfadeSeite::A, XfadeSeite::Durch])
                .sammle(&mut gefallen);
            sum_03(
                kurve,
                p,
                [XfadeSeite::Durch, XfadeSeite::Durch, XfadeSeite::Durch],
            )
            .sammle(&mut gefallen);
        }
    }
    melde_gefallene(&gefallen);
}

/// Kontrolle: Ein Crossfader-Gain, der heimlich um 0,05 dB danebenliegt (der Prüfling bekommt
/// `a · 0,9943`, das Orakel nicht), wird an der Abweichung erkannt — die Schranke von 0,01 dB ist
/// scharf genug, und eine vertauschte Seite schlägt ohnehin an.
#[test]
fn summe_gegenprobe_verdeckter_gain_und_vertauschte_seite_machen_den_test_rot() {
    let rate = RATE_HAUPT;
    let aufbau = Aufbau::stereo(rate);
    let q = q04_ton(rate, frames_aus(rate, SUM03_S), TON_HZ, DBFS);
    let (ea, eb) = kurvenwert(Kurve::Club, -0.5);
    // 0,9943 sind −0,05 dB.
    let verdeckt = lauf_drei_kanaele(
        rate,
        [&q, &q, &q],
        [XfadeSeite::A, XfadeSeite::B, XfadeSeite::Durch],
        ea * 0.9943,
        eb,
    );
    let mut e = neuer_fall("Summenprobe", "gegenprobe_verdeckter_gain", aufbau);
    let plan = Blockplan::fest(480);
    kopf(&mut e, &verdeckt, &plan, 3);
    let f = fenster_b(rate);
    let vor = seite(verdeckt.rekorder.kanal(Abgriffstelle::VorKanalfx, 0), 0);
    let nach = seite(verdeckt.rekorder.kanal(Abgriffstelle::NachFader, 0), 0);
    let gemessen = amplitude(&nach, &f, TON_HZ, rate) / amplitude(&vor, &f, TON_HZ, rate);
    e.pruefe_max(
        "kanal_1_links_gain_abweichung_db",
        (20.0 * (gemessen / f64::from(ea)).log10()).abs(),
        SUM_GAIN_ABWEICHUNG_DB,
        "dB",
    );
    e.erwarte_gefallen(&["kanal_1_links_gain_abweichung_db"]);

    // Vertauschte Seite: Das Orakel erwartet B auf Kanal 2, im Prüfling liegt es auf A.
    let vertauscht = lauf_drei_kanaele(
        rate,
        [&q, &q, &q],
        [XfadeSeite::A, XfadeSeite::A, XfadeSeite::Durch],
        ea,
        eb,
    );
    let mut e = neuer_fall("Summenprobe", "gegenprobe_vertauschte_seite", aufbau);
    kopf(&mut e, &vertauscht, &plan, 3);
    let vor = seite(vertauscht.rekorder.kanal(Abgriffstelle::VorKanalfx, 1), 0);
    let nach = seite(vertauscht.rekorder.kanal(Abgriffstelle::NachFader, 1), 0);
    let gemessen = amplitude(&nach, &f, TON_HZ, rate) / amplitude(&vor, &f, TON_HZ, rate);
    e.pruefe_max(
        "kanal_2_links_gain_abweichung_db",
        (20.0 * (gemessen / f64::from(eb)).log10()).abs(),
        SUM_GAIN_ABWEICHUNG_DB,
        "dB",
    );
    e.erwarte_gefallen(&["kanal_2_links_gain_abweichung_db"]);
}

// ── Korrelierte und unkorrelierte Mitte ─────────────────────────────────────────────

/// Die benannten Zahlen der Mitte: `(Kurve, korreliert in dB, unkorreliert in dB)` für zwei Kanäle
/// gleicher Höhe, einer auf A, einer auf B, gegen einen Kanal bei vollem Gain. Gerechnet aus den
/// Tabellengains: korreliert `20·log10(a + b)`, unkorreliert `10·log10(a² + b²)`.
fn benannte_mitte(kurve: Kurve) -> (f64, f64) {
    let (a, b) = kurvenwert(kurve, 0.0);
    let (a, b) = (f64::from(a), f64::from(b));
    (20.0 * (a + b).log10(), 10.0 * (a * a + b * b).log10())
}

/// Die Mitte, korreliert (dieselbe Quelle auf A und B) und unkorreliert (zwei Töne, die sich nicht
/// auslöschen können), jeweils gegen die benannten Zahlen der Tabelle.
fn mitte_b(kurve: Kurve) -> Ergebnis {
    let rate = RATE_HAUPT;
    let aufbau = Aufbau::stereo(rate);
    let mut e = neuer_fall(
        "Summenprobe",
        &format!("mitte_{}", kurve_kurz(kurve)),
        aufbau,
    );
    let frames = frames_aus(rate, SUM03_S);
    let (ea, eb) = kurvenwert(kurve, 0.0);
    let (ga, gb) = gains_form(0.0, Form::fest(kurve));
    let f = fenster_b(rate);
    let plan = Blockplan::fest(480);

    // Korreliert: dieselbe Quelle auf A und B (und „durch“ nichts — ein dritter Kanal mit Stille).
    let ton = q04_ton(rate, frames, TON_HZ, DBFS);
    let leer = Fixture {
        id: "Q04",
        name: "Stille".to_string(),
        rate,
        pcm: vec![0.0; frames * 2],
        seed: None,
    };
    let korreliert = lauf_drei_kanaele(
        rate,
        [&ton, &ton, &leer],
        [XfadeSeite::A, XfadeSeite::B, XfadeSeite::Durch],
        ga,
        gb,
    );
    kopf(&mut e, &korreliert, &plan, 3);
    let quelle = amplitude(&ton.kanal(0), &f, TON_HZ, rate);
    let vm = seite(korreliert.rekorder.summe(Abgriffstelle::VorMaster), 0);
    let korr_db = 20.0 * (amplitude(&vm, &f, TON_HZ, rate) / quelle).log10();

    let t1 = q04_ton(rate, frames, 1000.0, DBFS);
    let t2 = q04_ton(rate, frames, 1500.0, DBFS);
    let unkorreliert = lauf_drei_kanaele(
        rate,
        [&t1, &t2, &leer],
        [XfadeSeite::A, XfadeSeite::B, XfadeSeite::Durch],
        ga,
        gb,
    );
    let vm_u = seite(unkorreliert.rekorder.summe(Abgriffstelle::VorMaster), 0);
    let a_a = amplitude(&vm_u, &f, 1000.0, rate) / amplitude(&t1.kanal(0), &f, 1000.0, rate);
    let a_b = amplitude(&vm_u, &f, 1500.0, rate) / amplitude(&t2.kanal(0), &f, 1500.0, rate);
    // Jeder Ton kommt mit dem Gain seiner Seite an; die Leistung ist die Summe der Quadrate.
    e.pruefe_max(
        "unkorreliert_ton_a_gain_abweichung_db",
        (20.0 * (a_a / f64::from(ea)).log10()).abs(),
        SUM_GAIN_ABWEICHUNG_DB,
        "dB",
    );
    e.pruefe_max(
        "unkorreliert_ton_b_gain_abweichung_db",
        (20.0 * (a_b / f64::from(eb)).log10()).abs(),
        SUM_GAIN_ABWEICHUNG_DB,
        "dB",
    );
    let unkorr_db = 10.0 * (a_a * a_a + a_b * a_b).log10();
    let (soll_korr, soll_unkorr) = benannte_mitte(kurve);
    e.pruefe_max(
        "korreliert_mitte_abweichung_gegen_tabelle_db",
        (korr_db - soll_korr).abs(),
        SUM_GAIN_ABWEICHUNG_DB,
        "dB",
    );
    e.pruefe_max(
        "unkorreliert_mitte_abweichung_gegen_tabelle_db",
        (unkorr_db - soll_unkorr).abs(),
        SUM_GAIN_ABWEICHUNG_DB,
        "dB",
    );
    e.protokoll("mitte_korreliert_db_gegen_einem_kanal", korr_db, "dB");
    e.protokoll("mitte_unkorreliert_db_gegen_einem_kanal", unkorr_db, "dB");
    // Die benannten Zahlen als Vertrag: Mix +6,02/+3,01, Club +3,01/0,00, Cut +3,01/0,00. Ändert
    // jemand eine Kurve, fällt dieser Test.
    let (vertrag_korr, vertrag_unkorr) = match kurve {
        Kurve::Mix => (6.0206, 3.0103),
        Kurve::Club | Kurve::Cut => (3.0103, 0.0),
    };
    e.pruefe_max(
        "korreliert_mitte_gegen_vertrag_db",
        (korr_db - vertrag_korr).abs(),
        0.02,
        "dB",
    );
    e.pruefe_max(
        "unkorreliert_mitte_gegen_vertrag_db",
        (unkorr_db - vertrag_unkorr).abs(),
        0.02,
        "dB",
    );
    e
}

#[test]
fn summe_mitte_korreliert_und_unkorreliert_sind_benannt() {
    let mut gefallen = Vec::new();
    for kurve in [Kurve::Mix, Kurve::Club, Kurve::Cut] {
        mitte_b(kurve).sammle(&mut gefallen);
    }
    melde_gefallene(&gefallen);
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Der Gainaufbau je Abgriff, 2/4/8/16 Kanäle — Produkt der benannten Faktoren
// ═════════════════════════════════════════════════════════════════════════════════════

/// Länge eines Matrixlaufs: Die Fahne des Master-Echos (0,25 s) ist nach 0,3 s da.
const MATRIX_S: f64 = 0.9;

fn matrix_fenster(rate: u32) -> Range<usize> {
    frames_aus(rate, 0.55)..frames_aus(rate, MATRIX_S)
}

/// Der Zustand eines Matrixlaufs. Alle Kanäle sind gleich eingestellt und spielen dieselbe Quelle
/// (korreliert), damit die Gains vor der Summe einfach multiplizieren.
#[derive(Debug, Clone)]
struct Mischung {
    name: String,
    n: usize,
    trim_db: f32,
    fader_db: f32,
    kurve: Kurve,
    position: f32,
    seiten: Vec<XfadeSeite>,
    /// Die drei Bandfaktoren des Isolators auf jedem Kanal; `None` ist neutral (Bypass).
    eq: Option<[f32; 3]>,
    /// Anteil des Insert-Echos (0,125 s, ohne Rückkopplung) auf jedem Kanal.
    insert: Option<f32>,
    /// Send des Master-Echos (0,25 s, ohne Rückkopplung); die Kanal-Sends bleiben auf der Vorgabe 1,0.
    send: Option<f32>,
    master: Mastermodus,
}

impl Mischung {
    /// Die Vorgabe: alles neutral, Crossfader Mix in der Mitte, Kanal 1 auf A, Kanal 2 auf B, der
    /// Rest „durch“ (wie der frische Mixer sie legt).
    fn basis(n: usize) -> Self {
        Self {
            name: "basis".to_string(),
            n,
            trim_db: 0.0,
            fader_db: 0.0,
            kurve: Kurve::Mix,
            position: 0.0,
            seiten: (0..n)
                .map(|i| match i {
                    0 => XfadeSeite::A,
                    1 => XfadeSeite::B,
                    _ => XfadeSeite::Durch,
                })
                .collect(),
            eq: None,
            insert: None,
            send: None,
            master: Mastermodus::Transparent,
        }
    }

    fn benannt(mut self, name: &str) -> Self {
        self.name = name.to_string();
        self
    }
}

/// Die Bandfaktoren der EQ-Probe: Mitte +3 dB (die Reglerstellung 0,75 des Isolators).
fn eq_probe() -> [f32; 3] {
    let g = |u| {
        crate::audio::dsp::knopf_zu_gain(
            u,
            true,
            crate::audio::dsp::MAX_BOOST_DB,
            crate::audio::dsp::MIN_EQ_DB,
        )
    };
    [g(0.5), g(0.75), g(0.5)]
}

/// Die Gains, die das Orakel für diesen Zustand erwartet, je Abgriff, relativ zur Quelle.
#[derive(Debug, Clone)]
struct Erwartung {
    vor_kanalfx: f64,
    /// Je Kanal: hinter Insert, Fader und Crossfader.
    nach_fader: Vec<f64>,
    vor_master: f64,
}

fn db_zu_faktor(db: f32) -> f64 {
    10f64.powf(f64::from(db) / 20.0)
}

fn erwarte(m: &Mischung, rate: u32) -> Erwartung {
    let (ga, gb) = kurvenwert(m.kurve, m.position);
    let h_eq = m.eq.map_or(1.0, |g| {
        isolator_uebertragung(
            f64::from(rate),
            f64::from(TRENNUNG_1_HZ),
            f64::from(TRENNUNG_2_HZ),
            g.map(f64::from),
            TON_HZ,
        )
        .betrag()
    });
    let vor = db_zu_faktor(m.trim_db) * h_eq;
    let insert = 1.0 + m.insert.map_or(0.0, f64::from);
    let fader = db_zu_faktor(m.fader_db);
    let nach: Vec<f64> = m
        .seiten
        .iter()
        .map(|s| vor * insert * fader * f64::from(gain_der_seite(*s, ga, gb)))
        .collect();
    // Das Master-Echo hängt hinter Fader und Crossfader (post), mit dem Kanal-Send 1,0 — und seine
    // Fahne liegt gleichphasig auf dem trockenen Signal.
    let send = m.send.map_or(0.0, f64::from);
    let summe: f64 = nach.iter().map(|x| x * (1.0 + send)).sum();
    Erwartung {
        vor_kanalfx: vor,
        nach_fader: nach,
        vor_master: summe,
    }
}

fn matrix_lauf(m: &Mischung, quelle: &Fixture) -> Aufnahme {
    let rate = quelle.rate;
    let aufbau = Aufbau::stereo(rate);
    let quellen: Vec<&Fixture> = (0..m.n).map(|_| quelle).collect();
    let mut setup = setup_kanaele(&quellen);
    for k in 0..m.n {
        setup.push(AudioBefehl::XfadeSeite(deck(k), m.seiten[k]));
        if m.trim_db != 0.0 {
            setup.push(AudioBefehl::DeckTrimDb(deck(k), m.trim_db));
        }
        if m.fader_db != 0.0 {
            setup.push(AudioBefehl::DeckGainDb(deck(k), m.fader_db));
        }
        if let Some(g) = m.eq {
            for (band, faktor) in [Band::Tief, Band::Mitte, Band::Hoch].into_iter().zip(g) {
                setup.push(AudioBefehl::DeckEqGain(deck(k), band, faktor));
            }
        }
        if let Some(anteil) = m.insert {
            setup.push(AudioBefehl::KanalEffektSetzen {
                deck: deck(k),
                typ: Effekttyp::Echo,
                anteil,
                zeit_s: 0.125,
                laenge: 0.0,
                daempfung: 0.0,
                umgangen: false,
            });
        }
    }
    let (ga, gb) = gains_form(m.position, Form::fest(m.kurve));
    setup.push(AudioBefehl::Crossfader { a: ga, b: gb });
    if let Some(send) = m.send {
        setup.push(AudioBefehl::EffektSetzen {
            typ: Effekttyp::Echo,
            send,
            zeit_s: 0.25,
            laenge: 0.0,
            daempfung: 0.0,
        });
    }
    if m.master != Mastermodus::Transparent {
        setup.push(AudioBefehl::MasterAusgang(
            m.master,
            1.0,
            Masterqualitaet::Standard,
        ));
    }
    let mut sitzung = Sitzung::neu(aufbau);
    sitzung.befehle_anwenden(setup);
    let plan = Blockplan::fest(480);
    sitzung.lauf(Lauf {
        frames: frames_aus(rate, MATRIX_S),
        aktive_kanaele: m.n,
        blockplan: &plan,
        eingriffe: Vec::new(),
    })
}

fn modus_kurz(m: Mastermodus) -> &'static str {
    match m {
        Mastermodus::Transparent => "transparent",
        Mastermodus::Saturator => "saturator",
        Mastermodus::Clipper => "clipper",
        Mastermodus::Legacy => "legacy",
    }
}

const M_G_VOR_KANALFX: &str = "vor_kanalfx_gain_abweichung_db";
const M_G_NACH_FADER: &str = "nach_fader_gain_abweichung_db";
const M_G_VOR_MASTER: &str = "vor_master_gain_abweichung_db";

fn gainaufbau(m: &Mischung) -> Ergebnis {
    let rate = RATE_HAUPT;
    let aufbau = Aufbau::stereo(rate);
    let mut e = neuer_fall(
        "Summenprobe",
        &format!("gainaufbau_{}_{}_kanaele", m.name, m.n),
        aufbau,
    );
    // Die Quelle: 1000 Hz, die Summe aller Kanäle bleibt auch im ungünstigsten Zustand unter der
    // Decke der Ausgangsstufe (0,891) — „erwartete Summe ohne Schutzübersteuerung“.
    let a0 = 0.12 / m.n as f32;
    let dbfs_quelle = 20.0 * f64::from(a0).log10();
    let q = q04_ton(rate, frames_aus(rate, MATRIX_S), TON_HZ, dbfs_quelle);
    e.quelle(&q.name, &q.hash_hex());
    e.ereignis(
        0,
        &format!(
            "{}: Trim {:+} dB, Fader {:+} dB, {:?} bei {:+.1}, EQ {:?}, Insert {:?}, Send {:?}, Master {:?}",
            m.name, m.trim_db, m.fader_db, m.kurve, m.position, m.eq.is_some(), m.insert, m.send, m.master
        ),
    );
    let a = matrix_lauf(m, &q);
    let plan = Blockplan::fest(480);
    kopf(&mut e, &a, &plan, m.n);
    pruefe_ehrlichen_lauf(&mut e, &a);

    let f = matrix_fenster(rate);
    let soll = erwarte(m, rate);
    let quelle = amplitude(&q.kanal(0), &f, TON_HZ, rate);
    let gain = |spur: &[f32]| amplitude(spur, &f, TON_HZ, rate) / quelle;
    let abweichung_db = |ist: f64, soll: f64| (20.0 * (ist / soll).log10()).abs();

    // Vor dem Insert-Slot: Trim und Isolator.
    let mut schlimmste = 0.0f64;
    for k in 0..m.n {
        let spur = seite(a.rekorder.kanal(Abgriffstelle::VorKanalfx, k), 0);
        schlimmste = schlimmste.max(abweichung_db(gain(&spur), soll.vor_kanalfx));
    }
    e.pruefe_max(M_G_VOR_KANALFX, schlimmste, SUM_GAIN_ABWEICHUNG_DB, "dB");
    // Hinter Fader und Crossfader: der Summand, der in die Summe geht.
    let mut schlimmste = 0.0f64;
    let mut still = f64::NEG_INFINITY;
    for k in 0..m.n {
        let spur = seite(a.rekorder.kanal(Abgriffstelle::NachFader, k), 0);
        if soll.nach_fader[k] == 0.0 {
            still = still.max(dbfs(max_abs(&spur[f.clone()])));
        } else {
            schlimmste = schlimmste.max(abweichung_db(gain(&spur), soll.nach_fader[k]));
        }
    }
    e.pruefe_max(M_G_NACH_FADER, schlimmste, SUM_GAIN_ABWEICHUNG_DB, "dB");
    if still.is_finite() {
        e.pruefe_max(
            "nach_fader_gain_null_ist_still_dbfs",
            still,
            SUM_STILL_DBFS,
            "dBFS",
        );
    }
    // Die Summe: kein Kanalteiler, keine stille Korrektur.
    let vm = seite(a.rekorder.summe(Abgriffstelle::VorMaster), 0);
    e.pruefe_max(
        M_G_VOR_MASTER,
        abweichung_db(gain(&vm), soll.vor_master),
        SUM_GAIN_ABWEICHUNG_DB,
        "dB",
    );
    e.protokoll(
        "vor_master_gain_db_gegen_einem_kanal_quelle",
        20.0 * gain(&vm).log10(),
        "dB",
    );
    e.protokoll(
        "vor_master_gain_db_erwartet",
        20.0 * soll.vor_master.log10(),
        "dB",
    );
    e.protokoll(
        "vor_kanalfx_gain_db_erwartet",
        20.0 * soll.vor_kanalfx.log10(),
        "dB",
    );

    // Hinter der Ausgangsstufe: Im Grundschutz ist es die verzögerte Summe, und die Stufe greift nicht.
    let nm = seite(a.rekorder.summe(Abgriffstelle::NachMaster), 0);
    let nach_master_db = 20.0 * (gain(&nm) / gain(&vm)).log10();
    if m.master == Mastermodus::Transparent {
        pruefe_ausgang_ist_verzoegerte_summe(&mut e, &a);
        e.pruefe_max(
            "nach_master_gegen_vor_master_gain_abweichung_db",
            nach_master_db.abs(),
            SUM_GAIN_ABWEICHUNG_DB,
            "dB",
        );
    } else {
        // Ein gestalteter Klang (Sättigung, Clipper, Legacy) ändert den Pegel — benannt, nicht
        // bewertet: Er ist ein gewählter Zustand, keine stille Korrektur.
        e.protokoll(
            &format!(
                "nach_master_{}_gain_db_gegen_vor_master",
                modus_kurz(m.master)
            ),
            nach_master_db,
            "dB",
        );
        e.hinweis(format!(
            "Master {:?}: gestalteter Zustand, der Pegelunterschied hinter der Stufe ist protokolliert",
            m.master
        ));
    }
    e
}

/// Die Variationen eines Kanalzahl-Satzes: jede eine Änderung gegen die Vorgabe, dazu eine
/// Kombination aus allem.
fn variationen(n: usize, vollstaendig: bool) -> Vec<Mischung> {
    let basis = || Mischung::basis(n);
    let mut v = vec![basis()];
    let club = || Mischung {
        kurve: Kurve::Club,
        ..basis().benannt("club_mitte")
    };
    let eq = || Mischung {
        eq: Some(eq_probe()),
        ..basis().benannt("eq_mitte_plus_3_db")
    };
    let send = || Mischung {
        send: Some(0.5),
        ..basis().benannt("send_0_5")
    };
    let alles = || Mischung {
        trim_db: 6.0,
        kurve: Kurve::Club,
        eq: Some(eq_probe()),
        insert: Some(0.25),
        send: Some(0.5),
        ..basis().benannt("trim_club_eq_insert_send")
    };
    if vollstaendig {
        v.extend([
            Mischung {
                trim_db: 6.0,
                ..basis().benannt("trim_plus_6_db")
            },
            Mischung {
                fader_db: -6.0,
                ..basis().benannt("fader_minus_6_db")
            },
            club(),
            Mischung {
                kurve: Kurve::Cut,
                ..basis().benannt("cut_mitte")
            },
            Mischung {
                position: -1.0,
                ..basis().benannt("mix_links")
            },
            Mischung {
                position: 1.0,
                ..basis().benannt("mix_rechts")
            },
            Mischung {
                position: 1.0,
                seiten: vec![XfadeSeite::Durch; n],
                ..basis().benannt("mix_rechts_alle_durch")
            },
            eq(),
            Mischung {
                insert: Some(0.5),
                ..basis().benannt("insert_0_5")
            },
            send(),
            Mischung {
                master: Mastermodus::Saturator,
                ..basis().benannt("master_saturator")
            },
            Mischung {
                master: Mastermodus::Clipper,
                ..basis().benannt("master_clipper")
            },
            Mischung {
                master: Mastermodus::Legacy,
                ..basis().benannt("master_legacy")
            },
        ]);
    } else {
        v.extend([club(), eq(), send()]);
    }
    v.push(alles());
    v
}

#[test]
fn summe_gainaufbau_je_abgriff_bei_2_und_4_kanaelen() {
    let mut gefallen = Vec::new();
    for n in [2usize, 4] {
        for m in variationen(n, true) {
            gainaufbau(&m).sammle(&mut gefallen);
        }
    }
    melde_gefallene(&gefallen);
}

#[test]
fn summe_gainaufbau_je_abgriff_bei_8_und_16_kanaelen() {
    let mut gefallen = Vec::new();
    for n in [8usize, 16] {
        for m in variationen(n, false) {
            gainaufbau(&m).sammle(&mut gefallen);
        }
    }
    melde_gefallene(&gefallen);
}

/// Kontrolle: Ein Kanalteiler, den das Orakel nicht kennt (Trim −0,1 dB auf allen Kanälen, nur
/// im Prüfling), wird am Gainaufbau erkannt — an dem Abgriff, hinter dem er sitzt, und an allen
/// dahinter.
#[test]
fn summe_gegenprobe_ein_verdeckter_trim_macht_den_gainaufbau_rot() {
    let rate = RATE_HAUPT;
    let aufbau = Aufbau::stereo(rate);
    let orakel = Mischung::basis(4);
    let pruefling = Mischung {
        trim_db: -0.1,
        ..Mischung::basis(4)
    };
    let a0: f64 = 0.12 / 4.0;
    let q = q04_ton(rate, frames_aus(rate, MATRIX_S), TON_HZ, 20.0 * a0.log10());
    let a = matrix_lauf(&pruefling, &q);
    let mut e = neuer_fall("Summenprobe", "gegenprobe_verdeckter_trim", aufbau);
    let plan = Blockplan::fest(480);
    kopf(&mut e, &a, &plan, 4);
    let f = matrix_fenster(rate);
    let soll = erwarte(&orakel, rate);
    let quelle = amplitude(&q.kanal(0), &f, TON_HZ, rate);
    let vor = seite(a.rekorder.kanal(Abgriffstelle::VorKanalfx, 0), 0);
    e.pruefe_max(
        M_G_VOR_KANALFX,
        (20.0 * (amplitude(&vor, &f, TON_HZ, rate) / quelle / soll.vor_kanalfx).log10()).abs(),
        SUM_GAIN_ABWEICHUNG_DB,
        "dB",
    );
    let vm = seite(a.rekorder.summe(Abgriffstelle::VorMaster), 0);
    e.pruefe_max(
        M_G_VOR_MASTER,
        (20.0 * (amplitude(&vm, &f, TON_HZ, rate) / quelle / soll.vor_master).log10()).abs(),
        SUM_GAIN_ABWEICHUNG_DB,
        "dB",
    );
    e.erwarte_gefallen(&[M_G_VOR_KANALFX, M_G_VOR_MASTER]);
}

/// Hier steht jede Kombination: Insert/Send (keins, Insert 0,5, Send 0,5, beides) × Crossfader (Mix links, Mitte,
/// rechts) × Trim/EQ (neutral, Trim +6 dB, EQ Mitte +3 dB, beides) × Mastermodus (Transparent, Saturator, Clipper,
/// Legacy) — 192 Zellen je Kanalzahl, 768 insgesamt, jede gegen das Produkt der benannten Faktoren ([`erwarte`]) an
/// drei Abgriffen, und im Grundschutz zusätzlich hinter der Ausgangsstufe. Die gestalteten Mastermodi ändern den Pegel
/// hinter der Stufe benannt (protokolliert, nicht bewertet, wie in [`gainaufbau`]); vor der Stufe gilt auch dort ≤
/// 0,01 dB. Die lauteste Zelle (Mix Mitte, Trim, EQ, Insert und Send) summiert sich auf 0,12 · 2 · 1,41 · 1,5 · 1,5 ≈
/// 0,76 und bleibt unter der Decke der Ausgangsstufe (0,891).
fn gekreuzt(n: usize) -> Vec<Mischung> {
    let mut v = Vec::with_capacity(192);
    for (fx, insert, send) in [
        ("ohne_fx", None, None),
        ("insert", Some(0.5f32), None),
        ("send", None, Some(0.5f32)),
        ("insert_send", Some(0.5), Some(0.5)),
    ] {
        for (xf, position) in [("links", -1.0f32), ("mitte", 0.0), ("rechts", 1.0)] {
            for (te, trim_db, eq) in [
                ("neutral", 0.0f32, None),
                ("trim", 6.0, None),
                ("eq", 0.0, Some(eq_probe())),
                ("trim_eq", 6.0, Some(eq_probe())),
            ] {
                for master in [
                    Mastermodus::Transparent,
                    Mastermodus::Saturator,
                    Mastermodus::Clipper,
                    Mastermodus::Legacy,
                ] {
                    let name = format!("x_{fx}_{xf}_{te}_{}", modus_kurz(master));
                    v.push(Mischung {
                        trim_db,
                        position,
                        eq,
                        insert,
                        send,
                        master,
                        ..Mischung::basis(n).benannt(&name)
                    });
                }
            }
        }
    }
    v
}

fn gekreuzte_matrix(n: usize) {
    let zellen = gekreuzt(n);
    assert_eq!(
        zellen.len(),
        4 * 3 * 4 * 4,
        "die Matrix ist nicht vollständig"
    );
    let mut gefallen = Vec::new();
    for m in &zellen {
        gainaufbau(m).sammle(&mut gefallen);
    }
    eprintln!(
        "SUMME gekreuzte Matrix, {n} Kanäle: {} Zellen, {} gefallen",
        zellen.len(),
        gefallen.len()
    );
    melde_gefallene(&gefallen);
}

#[test]
fn summe_gekreuzte_matrix_2_kanaele() {
    gekreuzte_matrix(2);
}

#[test]
fn summe_gekreuzte_matrix_4_kanaele() {
    gekreuzte_matrix(4);
}

#[test]
fn summe_gekreuzte_matrix_8_kanaele() {
    gekreuzte_matrix(8);
}

#[test]
fn summe_gekreuzte_matrix_16_kanaele() {
    gekreuzte_matrix(16);
}

/// Kontrolle der gekreuzten Matrix: ein Orakel, das den Master-Send vor den Crossfader legt (der Send nähme
/// dann auch den zugezogenen Kanal mit). In der Mitte des Mix-Faders sind beide Orakel gleich — die Einzelvariation
/// `send_0_5` kann den Fehler nicht sehen —, erst die gekreuzte Zelle „Send × Crossfader links“ trennt sie: dort wird
/// das falsche Orakel rot, das richtige bleibt grün. Gemessen am Prüfling, nicht am Orakel.
#[test]
fn summe_gegenprobe_der_gekreuzten_matrix_falsches_send_orakel_wird_rot() {
    let rate = RATE_HAUPT;
    let n = 4;
    let falsch = |m: &Mischung| -> f64 {
        let soll = erwarte(m, rate);
        let send = f64::from(m.send.unwrap_or(0.0));
        let trocken: f64 = soll.nach_fader.iter().sum();
        // Der Send vor dem Crossfader: jeder Kanal mit Trim, EQ, Insert und Fader, ohne Kurve.
        let vor_xf = soll.vor_kanalfx
            * (1.0 + f64::from(m.insert.unwrap_or(0.0)))
            * db_zu_faktor(m.fader_db);
        trocken + send * vor_xf * n as f64
    };
    let a0 = 0.12 / n as f32;
    let q = q04_ton(
        rate,
        frames_aus(rate, MATRIX_S),
        TON_HZ,
        20.0 * f64::from(a0).log10(),
    );
    let f = matrix_fenster(rate);
    let quelle = amplitude(&q.kanal(0), &f, TON_HZ, rate);
    for (xf, position, faellt) in [
        ("mitte", 0.0f32, false),
        ("links", -1.0, true),
        ("rechts", 1.0, true),
    ] {
        let m = Mischung {
            send: Some(0.5),
            position,
            ..Mischung::basis(n).benannt(&format!("gegenprobe_send_{xf}"))
        };
        let a = matrix_lauf(&m, &q);
        let mut e = neuer_fall("Summenprobe", &m.name, Aufbau::stereo(rate));
        let plan = Blockplan::fest(480);
        kopf(&mut e, &a, &plan, n);
        let vm = seite(a.rekorder.summe(Abgriffstelle::VorMaster), 0);
        let ist = amplitude(&vm, &f, TON_HZ, rate) / quelle;
        let richtig_db = (20.0 * (ist / erwarte(&m, rate).vor_master).log10()).abs();
        let falsch_db = (20.0 * (ist / falsch(&m)).log10()).abs();
        eprintln!(
            "SUMME Kontrolle gekreuzte Matrix, Send x Crossfader {xf}: richtiges Orakel {richtig_db:.4} dB, \
             falsches (Send vor dem Crossfader) {falsch_db:.4} dB"
        );
        // Das richtige Orakel hält in jeder Zelle — sonst bewiese das Rotwerden des falschen nichts.
        assert!(
            richtig_db <= SUM_GAIN_ABWEICHUNG_DB,
            "Send x Crossfader {xf}: das richtige Orakel weicht {richtig_db:.4} dB ab"
        );
        e.pruefe_max(M_G_VOR_MASTER, richtig_db, SUM_GAIN_ABWEICHUNG_DB, "dB");
        e.pruefe_max(
            "vor_master_gegen_falsches_send_orakel_db",
            falsch_db,
            SUM_GAIN_ABWEICHUNG_DB,
            "dB",
        );
        if faellt {
            e.erwarte_gefallen(&["vor_master_gegen_falsches_send_orakel_db"]);
        } else {
            // In der Mitte sind beide Orakel gleich: Die Einzelvariation hätte den Fehler nicht gesehen.
            e.erwarte_bestanden();
        }
    }
}

/// Ein Lauf über den Abspielkopf des Schnitts: Der Summenregler steht auf −6 dB, auf Frame 0,3 s
/// kommen `boese` Werte (nicht endlich oder absurd groß).
fn schnitt_master_lauf(boese: Vec<AudioBefehl>) -> Aufnahme {
    let rate = RATE_HAUPT;
    let frames = frames_aus(rate, 0.8);
    let quelle = q03(rate, frames, 0.2, SEED);
    let mut s = Sitzung::neu(Aufbau::stereo(rate));
    s.schnitt_quelle(&quelle);
    s.befehle_anwenden([
        AudioBefehl::SchnittFrames(frames as u64),
        AudioBefehl::SchnittPlay(true),
        AudioBefehl::SchnittMasterDb(-6.0),
    ]);
    let eingriffe = if boese.is_empty() {
        Vec::new()
    } else {
        vec![Eingriff::neu(
            frames_aus(rate, 0.3),
            "Schnitt-Summenregler: nicht endliche und absurde Werte",
            boese,
        )]
    };
    let plan = Blockplan::fest(480);
    s.lauf(Lauf {
        frames,
        aktive_kanaele: 2,
        blockplan: &plan,
        eingriffe,
    })
}

/// `AudioBefehl::SchnittMasterDb` kommt ohne Prüfung vom Draht (`ws.rs`: „durchgereicht, nicht
/// geprüft“). Ein `NaN` oder `+∞` vergiftete über den Schnitt die ganze Summe; hier steht, dass
/// der Callback-Arm sie verwirft und der Zustand stehen bleibt — und dass ein absurd großer, aber
/// endlicher Wert den Faktor nicht ins Unendliche treibt (er wird auf die obere Klemme +6 dB
/// gelegt, die auch der Bounce kennt).
#[test]
fn schnitt_master_db_nan_und_unendlich_werden_verworfen_absurd_gross_wird_geklemmt() {
    let ohne = schnitt_master_lauf(Vec::new());
    let (vl, vr) = beide(ohne.rekorder.summe(Abgriffstelle::VorMaster));
    assert!(
        vl.iter().chain(&vr).all(|x| x.is_finite()),
        "der Referenzlauf selbst ist nicht endlich"
    );
    assert!(max_abs(&vl) > 0.01, "die Quelle lebt nicht");

    // NaN und ±∞: verworfen — bitgleich der Lauf ohne sie.
    let boese = schnitt_master_lauf(vec![
        AudioBefehl::SchnittMasterDb(f32::NAN),
        AudioBefehl::SchnittMasterDb(f32::INFINITY),
        AudioBefehl::SchnittMasterDb(f32::NEG_INFINITY),
    ]);
    let (bl, br) = beide(boese.rekorder.summe(Abgriffstelle::VorMaster));
    assert!(
        bl.iter().chain(&br).all(|x| x.is_finite()),
        "NaN/unendlich haben die Summe vergiftet (größter Betrag {})",
        schlimmer(max_abs(&bl), max_abs(&br))
    );
    assert_eq!(boese.nicht_endlich, 0, "der Gerätepuffer ist nicht endlich");
    assert_eq!(
        (bl.as_slice(), br.as_slice()),
        (vl.as_slice(), vr.as_slice()),
        "NaN und ±∞ müssen den Summenregler unverändert lassen"
    );

    // Kontrolle: Ein anderer gültiger Wert ändert den Ausgang wirklich — sonst misste der Test nichts.
    let anders = schnitt_master_lauf(vec![AudioBefehl::SchnittMasterDb(-20.0)]);
    let (al, _) = beide(anders.rekorder.summe(Abgriffstelle::VorMaster));
    assert!(
        differenz(&al, &vl).max_fehler > 1e-3,
        "ein gültiger anderer Wert hat nichts geändert"
    );

    // Absurd groß, aber endlich: endlich bleiben, und genau wie die obere Klemme (+6 dB) klingen.
    let gross = schnitt_master_lauf(vec![AudioBefehl::SchnittMasterDb(1.0e30)]);
    let klemme = schnitt_master_lauf(vec![AudioBefehl::SchnittMasterDb(6.0)]);
    let (gl, gr) = beide(gross.rekorder.summe(Abgriffstelle::VorMaster));
    assert!(
        gl.iter().chain(&gr).all(|x| x.is_finite()),
        "ein absurd großer endlicher Wert hat die Summe vergiftet"
    );
    let (kl, kr) = beide(klemme.rekorder.summe(Abgriffstelle::VorMaster));
    assert_eq!(
        (gl.as_slice(), gr.as_slice()),
        (kl.as_slice(), kr.as_slice()),
        "1e30 dB müssen wie die obere Klemme +6 dB klingen"
    );
}

/// Ein Lauf mit dem Testton (440 Hz, −20 dB) über den echten Befehlsring; auf Frame 0,3 s kommen
/// `boese` Befehle.
fn testton_lauf(boese: Vec<AudioBefehl>) -> Aufnahme {
    let rate = RATE_HAUPT;
    let frames = frames_aus(rate, 0.8);
    let mut s = Sitzung::neu(Aufbau::stereo(rate));
    s.befehle_anwenden([
        AudioBefehl::TestFrequenz(440.0),
        AudioBefehl::TestGainDb(-20.0),
        AudioBefehl::TestTon(true),
    ]);
    let eingriffe = if boese.is_empty() {
        Vec::new()
    } else {
        vec![Eingriff::neu(
            frames_aus(rate, 0.3),
            "Testton: nicht endliche und absurde Werte",
            boese,
        )]
    };
    let plan = Blockplan::fest(480);
    s.lauf(Lauf {
        frames,
        aktive_kanaele: 2,
        blockplan: &plan,
        eingriffe,
    })
}

/// Der Arm verwirft NaN und ±∞ und lässt den Zustand stehen (bitgleich der Lauf ohne sie); ein
/// endlicher, absurd grosser Pegel klemmt auf die obere Grenze 0 dB, statt als Faktor ∞ zu enden.
/// Dieselbe Regel wie bei `SchnittMasterDb`.
#[test]
fn testton_nan_und_unendlich_werden_verworfen_absurd_gross_wird_geklemmt() {
    let ohne = testton_lauf(Vec::new());
    let (vl, vr) = beide(ohne.rekorder.summe(Abgriffstelle::VorMaster));
    assert!(
        vl.iter().chain(&vr).all(|x| x.is_finite()),
        "der Referenzlauf selbst ist nicht endlich"
    );
    assert!(max_abs(&vl) > 0.01, "der Testton lebt nicht");

    // NaN und ±∞, Frequenz und Pegel: verworfen — bitgleich der Lauf ohne sie.
    let boese = testton_lauf(vec![
        AudioBefehl::TestFrequenz(f32::NAN),
        AudioBefehl::TestFrequenz(f32::INFINITY),
        AudioBefehl::TestFrequenz(f32::NEG_INFINITY),
        AudioBefehl::TestGainDb(f32::NAN),
        AudioBefehl::TestGainDb(f32::INFINITY),
        AudioBefehl::TestGainDb(f32::NEG_INFINITY),
    ]);
    let (bl, br) = beide(boese.rekorder.summe(Abgriffstelle::VorMaster));
    assert!(
        bl.iter().chain(&br).all(|x| x.is_finite()),
        "NaN/unendlich haben die Summe vergiftet (größter Betrag {})",
        schlimmer(max_abs(&bl), max_abs(&br))
    );
    assert_eq!(boese.nicht_endlich, 0, "der Gerätepuffer ist nicht endlich");
    assert_eq!(
        (bl.as_slice(), br.as_slice()),
        (vl.as_slice(), vr.as_slice()),
        "NaN und ±∞ müssen Frequenz und Pegel des Testtons unverändert lassen"
    );

    // Kontrolle: Ein gültiger anderer Wert ändert den Ausgang wirklich — sonst misste der Test nichts.
    let leiser = testton_lauf(vec![AudioBefehl::TestGainDb(-40.0)]);
    let (ll, _) = beide(leiser.rekorder.summe(Abgriffstelle::VorMaster));
    assert!(
        differenz(&ll, &vl).max_fehler > 1e-3,
        "ein gültiger anderer Pegel hat nichts geändert"
    );

    // Absurd gross, aber endlich: endlich bleiben. Der Pegel klingt wie die obere Grenze (0 dB), die
    // Frequenz klemmt der Oszillator selbst.
    let gross = testton_lauf(vec![AudioBefehl::TestGainDb(1.0e30)]);
    let grenze = testton_lauf(vec![AudioBefehl::TestGainDb(0.0)]);
    let (gl, gr) = beide(gross.rekorder.summe(Abgriffstelle::VorMaster));
    assert!(
        gl.iter().chain(&gr).all(|x| x.is_finite()),
        "ein absurd großer endlicher Pegel hat die Summe vergiftet"
    );
    let (kl, kr) = beide(grenze.rekorder.summe(Abgriffstelle::VorMaster));
    assert_eq!(
        (gl.as_slice(), gr.as_slice()),
        (kl.as_slice(), kr.as_slice()),
        "1e30 dB müssen wie die obere Grenze 0 dB klingen"
    );
    let hoch = testton_lauf(vec![AudioBefehl::TestFrequenz(1.0e30)]);
    let (hl, hr) = beide(hoch.rekorder.summe(Abgriffstelle::VorMaster));
    assert!(
        hl.iter().chain(&hr).all(|x| x.is_finite()),
        "eine absurd große endliche Frequenz hat die Summe vergiftet"
    );
}

/// Ein Lauf mit dem Testton (440 Hz, −20 dB), dessen Befehle zu verschiedenen Zeiten kommen:
/// `stufen` ist eine Folge aus (Sekunde, Befehle).
fn testton_lauf_in_stufen(stufen: Vec<(f64, Vec<AudioBefehl>)>) -> Aufnahme {
    let rate = RATE_HAUPT;
    let frames = frames_aus(rate, 1.0);
    let mut s = Sitzung::neu(Aufbau::stereo(rate));
    s.befehle_anwenden([
        AudioBefehl::TestFrequenz(440.0),
        AudioBefehl::TestGainDb(-20.0),
        AudioBefehl::TestTon(true),
    ]);
    let eingriffe = stufen
        .into_iter()
        .map(|(sekunde, befehle)| {
            Eingriff::neu(
                frames_aus(rate, sekunde),
                "Testton: absurde endliche Frequenzen in Folge",
                befehle,
            )
        })
        .collect();
    let plan = Blockplan::fest(480);
    s.lauf(Lauf {
        frames,
        aktive_kanaele: 2,
        blockplan: &plan,
        eingriffe,
    })
}

/// `is_finite` allein schützt ihn nicht: Der Glätter rechnet `ziel − aktuell`, und `+3e38`,
/// gefolgt von `−3e38`, ergibt `−6e38` — in `f32` `−∞`; im nächsten Frame `−∞ + ∞ = NaN`. Der
/// Oszillator klemmt die Frequenz erst hinter dem Glätter und lässt `NaN` stehen, der Testton
/// steht in der Summe, und von da an ist jede Summe `NaN` (die Masterstufe nullt sie, bis der
/// Testton ausgeschaltet wird).
///
/// Darum klemmt der Arm das Ziel auf 0 bis 24 000 Hz: Der Lauf mit `±3e38` ist bitgleich dem
/// Lauf mit den Klemmwerten `24000` und `0`.
#[test]
fn testton_frequenz_absurde_werte_in_folge_vergiften_den_glaetter_nicht() {
    let in_folge = |a: f32, b: f32| {
        vec![
            (0.2, vec![AudioBefehl::TestFrequenz(a)]),
            (0.5, vec![AudioBefehl::TestFrequenz(b)]),
        ]
    };
    let boese = testton_lauf_in_stufen(in_folge(3.0e38, -3.0e38));
    let (bl, br) = beide(boese.rekorder.summe(Abgriffstelle::VorMaster));
    assert!(
        bl.iter().chain(&br).all(|x| x.is_finite()),
        "±3e38 in Folge haben die Summe vergiftet (größter Betrag {})",
        schlimmer(max_abs(&bl), max_abs(&br))
    );
    assert!(max_abs(&bl) > 0.01, "der Testton lebt nicht");

    let klemme = testton_lauf_in_stufen(in_folge(24_000.0, 0.0));
    let (kl, kr) = beide(klemme.rekorder.summe(Abgriffstelle::VorMaster));
    assert_eq!(
        (bl.as_slice(), br.as_slice()),
        (kl.as_slice(), kr.as_slice()),
        "±3e38 müssen wie die Klemmwerte 24000 und 0 klingen"
    );

    // Kontrolle: Ein anderer gültiger Wert ändert den Ausgang wirklich.
    let anders = testton_lauf_in_stufen(in_folge(1_000.0, 2_000.0));
    let (al, _) = beide(anders.rekorder.summe(Abgriffstelle::VorMaster));
    assert!(
        differenz(&al, &kl).max_fehler > 1e-3,
        "ein anderer gültiger Wert hat nichts geändert"
    );
}

#[cfg(test)]
mod selbsttests {
    use super::*;

    /// Die Tabelle ist die der Kurven: Sie stimmt mit `gains_form` überein (auf einen Millionstel).
    #[test]
    fn die_tabelle_ist_die_der_kurven() {
        for (kurve, p, a, b) in KURVENWERTE {
            let (ga, gb) = gains_form(p, Form::fest(kurve));
            assert!(
                (ga - a).abs() < 1e-6 && (gb - b).abs() < 1e-6,
                "{kurve:?} {p}: {ga} {gb} gegen {a} {b}"
            );
        }
        assert_eq!(KURVENWERTE.len(), 27);
    }

    /// Die benannten Zahlen der Mitte folgen aus der Tabelle: Mix +6,02/+3,01, Club +3,01/0,00.
    #[test]
    fn die_benannten_zahlen_der_mitte_folgen_aus_der_tabelle() {
        let (k, u) = benannte_mitte(Kurve::Mix);
        assert!(
            (k - 6.0206).abs() < 1e-3 && (u - 3.0103).abs() < 1e-3,
            "{k} {u}"
        );
        let (k, u) = benannte_mitte(Kurve::Club);
        assert!((k - 3.0103).abs() < 1e-3 && u.abs() < 1e-3, "{k} {u}");
    }

    /// Das Orakel der Matrix rechnet das Produkt der Faktoren.
    #[test]
    fn die_erwartung_ist_das_produkt_der_benannten_faktoren() {
        let m = Mischung {
            trim_db: 6.0,
            fader_db: -6.0,
            insert: Some(0.5),
            send: Some(0.5),
            ..Mischung::basis(2)
        };
        let e = erwarte(&m, 48_000);
        let trim = db_zu_faktor(6.0);
        let fader = db_zu_faktor(-6.0);
        // Mix in der Mitte: beide Kanäle voll.
        assert!((e.vor_kanalfx - trim).abs() < 1e-12);
        assert!((e.nach_fader[0] - trim * 1.5 * fader).abs() < 1e-12);
        assert!((e.vor_master - 2.0 * trim * 1.5 * fader * 1.5).abs() < 1e-12);
    }
}
