//! Die Fälle der Referenzaufnahme.
//!
//! Jeder Fall läuft am Produktions-Callback (`sitzung`), liest die Abgriffe des Rekorders
//! und die beiden Puffer und misst gegen den Testvertrag v1 (`vertrag`). Der Name eines Tests
//! beginnt mit `au00_`, nennt die Prüffamilie (`null_01`, `sum_02`, …) und die Pipeline-ID
//! in Kurzform (`cb_g2_t_48000`: Callback, zwei Gerätekanäle, Master Transparent, Rate);
//! dieselbe ID in Langform steht im Ergebnis jedes Falls.
//!
//! Kontrollen sind eigene Tests derselben Messfunktion mit einer eingeschleusten
//! [`Stoerung`]: Der Fall muss an dem Messwert rot werden, für den die Störung gedacht ist
//! (`Ergebnis::erwarte_gefallen`). Eine Kontrolle, die grün bleibt oder an einem anderen
//! Messwert anschlägt, lässt den Test selbst fallen.

use std::ops::Range;

use super::abgriff::{Abgriffstelle, Frame};
use super::ergebnis::Ergebnis;
use super::fixtures::{
    Fixture, Klick, Q01Seiten, faktor_aus_dbfs, mit_pegel_b, q01, q02, q03, q04_ton, q05,
    standard_b,
};
use super::messung::{
    Differenz, dbfs, differenz, differenz_mit_versatz, ereignisse, erwartete_stille, max_abs, rms,
    rms_dbfs, schlimmer, seite, sinus_fit, spektrum, summe_f32, true_peak, verhaeltnis_db,
    versatz_erkennen, verschachtelt,
};
use super::sitzung::{
    Aufbau, Aufnahme, BEFEHLE_JE_BLOCK, Blockplan, Eingriff, Lauf, Sitzung, deck, deck_spielt,
    kanaele_setzen, offline_ein_block,
};
use super::vertrag::{
    KANALZAHLEN, NULL_MAX_FEHLER, NULL_RMS_REST_DBFS, RATE_HAUPT, RATEN, SEED,
    SUM_GAIN_ABWEICHUNG_DB, SUM_MAX_FEHLER, SUM_STILL_DBFS,
};
use crate::audio::dsp::Band;
use crate::audio::master::Mastermodus;
use crate::audio::{Effekttyp, Stimme};
use crate::commands::{AudioBefehl, SeqBefehl, Seqadresse};

/// Länge eines Laufs in Sekunden. Davon sind die ersten [`FENSTER_AB_S`] Einschwingzeit:
/// Fader (τ 10 ms), Deckhülle (8 ms) und Trim sind nach 9,2·τ ≈ 92 ms eingerastet.
const LAUF_S: f64 = 0.75;
/// Ab hier gilt ein Lauf als eingeschwungen.
const FENSTER_AB_S: f64 = 0.3;
/// Eine Quelle, die klingt, hat mindestens diesen Effektivwert (−40 dBFS; die Töne von Q01 und
/// Q03 liegen bei 0,08 bis 0,09). Ein Nulltest ohne Signal ist grün und sagt nichts: Jeder
/// Fall prüft deshalb, dass seine Quelle lebt.
const QUELLE_LEBT_RMS: f64 = 0.01;
/// Dasselbe für den Spitzenwert eines Sinus: Q01 steht auf −18 dBFS, das sind 0,126.
const SENTINEL_LEBT_AMPLITUDE: f64 = 0.1;
/// Die Decke der Masterstufe „Transparent": −1 dBFS, ein Sample-Schutz und kein
/// True-Peak-Limiter. Bewusst eine eigene Zahl im Test und nicht `master::DECKE`: Ändert sich
/// das Produkt, soll der Test das zeigen und nicht mitlaufen.
const MASTER_DECKE: f64 = 0.891;
/// Wie weit die Summe von Q05 von der bestellten Spitze abweichen darf.
const SPITZE_TOLERANZ: f64 = 0.03;

fn frames_aus(rate: u32, sekunden: f64) -> usize {
    (f64::from(rate) * sekunden).round() as usize
}

fn fenster(rate: u32) -> Range<usize> {
    frames_aus(rate, FENSTER_AB_S)..frames_aus(rate, LAUF_S)
}

/// Ein Eingriff, der der Referenz verborgen bleibt: Das Orakel weiß nichts davon, der
/// Produktionsweg schon — genau so sähe der Fehler im Betrieb aus.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Stoerung {
    Keine,
    /// Die zweite Quelle kommt einen Frame später an.
    EinFrameVersatz,
    /// Ein Kanal liefert nichts (Fader ganz zu).
    FehlenderKanal(usize),
    /// Ein Kanal bekommt heimlich einen Trim, in dB.
    VerdeckterGain(usize, f32),
    /// Links und rechts der Quelle sind vertauscht.
    Kanaltausch,
    /// Ein Eingriff liegt im Prüflauf einen Frame später als im Referenzlauf.
    EingriffEinFrameSpaeter,
    /// Der Booth-Pegel steht heimlich auf diesem Faktor statt auf 1,0.
    BoothVerdeckt(f32),
}

/// Der Kopf jedes Ergebnisses: Rate, Gerät, Blockplan, Länge, tatsächliche Blockverteilung.
fn kopf(e: &mut Ergebnis, a: &Aufnahme, plan: &Blockplan, kanaele: usize) {
    e.lauf(
        a.aufbau.rate,
        a.aufbau.geraet_kanaele,
        kanaele,
        plan.name(),
        a.frames,
        &a.bloecke,
    );
    for (frame, name) in &a.ereignisse {
        e.ereignis(*frame, name);
    }
}

/// Beide Seiten einer Summenspur.
fn beide(spur: &[Frame]) -> (Vec<f32>, Vec<f32>) {
    (seite(spur, 0), seite(spur, 1))
}

/// * Geprüft wird: Der Masterklang ist wirklich Transparent und die Stufe hat nicht
///   geregelt; der Ausgang ist die um die Leitung verzögerte Summe — Bit für Bit oder
///   innerhalb des Vertrags —, und davor ist es still; Gerätepuffer, Rekorder und
///   Dateipuffer sind dieselben Samples.
fn pruefe_produktionskette(e: &mut Ergebnis, a: &Aufnahme) {
    pruefe_ehrlichen_lauf(e, a);
    pruefe_ausgang_ist_verzoegerte_summe(e, a);
}

/// Der erste Teil von [`pruefe_produktionskette`]: War es ein ehrlicher Lauf des
/// Produktionswegs? Er gilt für jeden Fall, auch für die, in denen der Summenregler oder
/// der Limiter etwas ändern — dort fällt nur der zweite Teil weg.
fn pruefe_ehrlichen_lauf(e: &mut Ergebnis, a: &Aufnahme) {
    e.pruefe_wahr(
        "rekorder_hat_jeden_frame_und_alle_spuren_sind_gleich_lang",
        a.rekorder.frames() == a.frames && a.rekorder.pruefe_laengen().is_ok(),
        &format!(
            "Rekorder {} Frames, Lauf {} Frames; {:?}",
            a.rekorder.frames(),
            a.frames,
            a.rekorder.pruefe_laengen().err()
        ),
    );
    e.pruefe_gleich(
        "callbacks_gleich_bloecke",
        a.callbacks as f64,
        a.bloecke.len() as f64,
        "",
    );
    e.pruefe_gleich(
        "frames_der_bloecke_gleich_lauf",
        a.bloecke.iter().sum::<usize>() as f64,
        a.frames as f64,
        "Frames",
    );
    e.pruefe_gleich(
        "nicht_endliche_werte_im_geraetepuffer",
        a.nicht_endlich as f64,
        0.0,
        "",
    );
    e.pruefe_gleich(
        "aufnahme_verworfen",
        a.aufnahme_verworfen as f64,
        0.0,
        "Samples",
    );
    e.pruefe_wahr(
        "master_modus_ist_transparent",
        a.master_modus == Mastermodus::Transparent,
        &format!("Telemetrie meldet {:?}", a.master_modus),
    );
    // Dieselben Samples auf allen drei Wegen.
    let (nach_l, nach_r) = beide(a.rekorder.summe(Abgriffstelle::NachMaster));
    let (geraet_l, geraet_r) = a.master();
    let (datei_l, datei_r) = a.datei();
    e.pruefe_wahr(
        "geraetepuffer_ist_nach_master_bitgleich",
        differenz(&geraet_l, &nach_l).bitgleich && differenz(&geraet_r, &nach_r).bitgleich,
        "Gerätekanal 1/2 gegen den Abgriff nach der Ausgangsstufe",
    );
    e.pruefe_wahr(
        "dateipuffer_ist_geraetepuffer_bitgleich",
        differenz(&datei_l, &geraet_l).bitgleich && differenz(&datei_r, &geraet_r).bitgleich,
        "Inhalt des Aufnahmerings gegen den Gerätepuffer",
    );
}

/// Der zweite Teil von [`pruefe_produktionskette`]: Der Ausgang ist die um die Leitung
/// verzögerte Summe, und die Masterstufe hat nicht geregelt. Das gilt nur, solange nichts
/// zwischen Summe und Ausgang etwas ändern soll (Summenregler, Limiter, Farbmodus).
fn pruefe_ausgang_ist_verzoegerte_summe(e: &mut Ergebnis, a: &Aufnahme) {
    let leitung = a.aufbau.leitung();
    e.pruefe_max("limiter_reduktion_max", f64::from(a.reduktion_max), 0.0, "");
    let (vor_l, vor_r) = beide(a.rekorder.summe(Abgriffstelle::VorMaster));
    let (nach_l, nach_r) = beide(a.rekorder.summe(Abgriffstelle::NachMaster));
    // Davor ist es still: Die Leitung ist noch leer.
    let still = schlimmer(
        erwartete_stille(&nach_l, 0..leitung, NULL_RMS_REST_DBFS).dbfs,
        erwartete_stille(&nach_r, 0..leitung, NULL_RMS_REST_DBFS).dbfs,
    );
    e.pruefe_max("vor_der_leitung_stille", still, NULL_RMS_REST_DBFS, "dBFS");
    // Danach ist der Ausgang die um die Leitung verzögerte Summe.
    let dl = differenz_mit_versatz(&nach_l, &vor_l, leitung);
    let dr = differenz_mit_versatz(&nach_r, &vor_r, leitung);
    e.pruefe_max(
        "nach_master_gegen_vor_master_max_fehler",
        schlimmer(dl.max_fehler, dr.max_fehler),
        NULL_MAX_FEHLER,
        "",
    );
    e.pruefe_max(
        "nach_master_gegen_vor_master_rest_dbfs",
        schlimmer(dl.rms_rest_dbfs, dr.rms_rest_dbfs),
        NULL_RMS_REST_DBFS,
        "dBFS",
    );
    e.protokoll(
        "nach_master_gegen_vor_master_bitgleich",
        f64::from(u8::from(dl.bitgleich && dr.bitgleich)),
        "",
    );
}

/// Setup für `n` Kanäle: Kanalzahl, dann je Kanal laden, Fader auf 0 dB, spielen.
fn setup_kanaele(quellen: &[&Fixture]) -> Vec<AudioBefehl> {
    let mut setup = vec![kanaele_setzen(quellen.len())];
    for (i, q) in quellen.iter().enumerate() {
        setup.extend(deck_spielt(i, q));
    }
    setup
}

/// Läuft eine Sitzung mit Setup und Plan, ohne Eingriffe.
fn lauf_ohne_eingriffe(
    aufbau: Aufbau,
    setup: Vec<AudioBefehl>,
    kanaele: usize,
    plan: &Blockplan,
    frames: usize,
) -> Aufnahme {
    let mut s = Sitzung::neu(aufbau);
    s.befehle_anwenden(setup);
    s.lauf(Lauf {
        frames,
        aktive_kanaele: kanaele,
        blockplan: plan,
        eingriffe: Vec::new(),
    })
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Selbsttests des Fundaments: Ist der Prüfling wirklich der Produktionsweg, und messen die
// Abgriffe, was sie zu messen vorgeben?
// ═════════════════════════════════════════════════════════════════════════════════════

/// Die Pipeline-ID behauptet „Transparent“ — die Telemetrie des Callbacks belegt es. Und das
/// Setup ist zeitlos: Nach hundert Befehlen steht das Deck auf Frame 0 und läuft.
#[test]
fn selbsttest_die_pipeline_ist_wirklich_transparent_und_das_setup_zeitlos() {
    let aufbau = Aufbau::stereo(RATE_HAUPT);
    assert_eq!(aufbau.kennung(), "CALLBACK-CB-G2-TRANSPARENT-48000");
    assert_eq!(aufbau.kurz(), "cb_g2_t_48000");
    assert_eq!(
        Aufbau::mit_bussen(96_000).kennung(),
        "CALLBACK-CB-G6-TRANSPARENT-96000"
    );
    assert_eq!(aufbau.leitung(), 72, "1,5 ms bei 48 kHz");

    let mut s = Sitzung::neu(aufbau);
    let q = q03(RATE_HAUPT, 48_000, 0.2, SEED);
    let mut setup = vec![kanaele_setzen(2)];
    setup.extend(deck_spielt(0, &q));
    setup.extend(deck_spielt(1, &q));
    // Dazu über hundert Befehle, die nichts bewirken — mehr als drei Blöcke Deckel.
    for i in 0..100 {
        setup.push(AudioBefehl::TestFrequenz(200.0 + i as f32));
    }
    s.befehle_anwenden(setup);
    assert_eq!(s.befehle_im_ring(), 0, "der Ring ist nach dem Setup leer");
    assert!(s.mixer().deck(deck(0)).laeuft());
    assert_eq!(
        s.mixer().deck(deck(0)).position(),
        0,
        "das Setup ist zeitlos: Es ist keine Zeit vergangen"
    );

    let plan = Blockplan::fest(480);
    let a = s.lauf(Lauf {
        frames: 4_800,
        aktive_kanaele: 2,
        blockplan: &plan,
        eingriffe: Vec::new(),
    });
    assert_eq!(
        a.master_modus,
        Mastermodus::Transparent,
        "die Pipeline behauptet Transparent"
    );
    assert_eq!(
        s.mixer().deck(deck(0)).position(),
        4_800,
        "und der Lauf hat genau 4800 Frames gerechnet"
    );
}

/// Die Ereignisleitung hängt am Callback wie im Betrieb: Ihr Stand zählt die Frames, die der
/// Callback gerechnet hat. Das zeitlose Setup rechnet keinen Frame. Aktiv ist dabei keine
/// Zeitlinie: Dass Ereignisse selbst durch die Sitzung laufen, belegt dieser Test nicht.
#[test]
fn selbsttest_die_ereignisleitung_haengt_am_callback_und_zaehlt_die_frames() {
    let mut s = Sitzung::neu(Aufbau::stereo(RATE_HAUPT));
    let q = q03(RATE_HAUPT, 9_600, 0.2, SEED);
    s.befehle_anwenden(setup_kanaele(&[&q]));
    let vorher = s.ereignisdienst().stand().standbild();
    assert_eq!(
        vorher.geraeteframe, 0,
        "das zeitlose Setup rechnet keinen Frame"
    );

    let plan = Blockplan::wechselnd();
    let _ = s.lauf(Lauf {
        frames: 9_600,
        aktive_kanaele: 1,
        blockplan: &plan,
        eingriffe: Vec::new(),
    });
    let danach = s.ereignisdienst().stand().standbild();
    assert_eq!(
        danach.geraeteframe, 9_600,
        "der Callback ruft die Ereigniszeile in jedem Block"
    );
    assert_eq!(danach.plan_unterlaeufe, 0, "{danach:?}");
    assert_eq!(danach.planungsfehler, 0, "{danach:?}");
    assert!(!danach.dienst_beendet, "der Dienst läuft: {danach:?}");
}

/// Der Deckel von 32 Befehlen je Block steht in `callback.rs` als private Konstante. Die
/// Sitzung rechnet mit 32, weil ein Eingriff mit mehr Befehlen vom Blockplan abhinge — hier
/// wird gemessen, dass die Zahl stimmt.
#[test]
fn selbsttest_der_befehlsdeckel_ist_32() {
    let mut s = Sitzung::neu(Aufbau::stereo(RATE_HAUPT));
    for i in 0..40 {
        s.sende(AudioBefehl::TestFrequenz(100.0 + i as f32));
    }
    assert_eq!(s.befehle_im_ring(), 40);
    s.leerer_block();
    assert_eq!(
        s.befehle_im_ring(),
        40 - BEFEHLE_JE_BLOCK,
        "ein Block holt genau {BEFEHLE_JE_BLOCK} Befehle ab"
    );
}

/// Jeder Frame wird aufgenommen, jeder Callback gezählt, nichts bleibt unbeschrieben, und die
/// drei Wege (Gerätepuffer, Rekorder, Aufnahmering) tragen dieselben Samples — auf dem
/// Stereogerät wie auf dem Sechskanalgerät mit Cue und Booth.
#[test]
fn selbsttest_jeder_frame_wird_aufgenommen_und_die_ringe_stimmen() {
    for aufbau in [Aufbau::stereo(RATE_HAUPT), Aufbau::mit_bussen(RATE_HAUPT)] {
        for plan in [Blockplan::fest(480), Blockplan::wechselnd()] {
            let frames = 4_800;
            let q = q03(RATE_HAUPT, frames, 0.2, SEED);
            let mut e = Ergebnis::neu("SELBSTTEST", "ringe", &aufbau.kennung());
            let a = lauf_ohne_eingriffe(aufbau, setup_kanaele(&[&q, &q]), 2, &plan, frames);
            kopf(&mut e, &a, &plan, 2);
            pruefe_produktionskette(&mut e, &a);
            e.pruefe_min(
                "kanal_0_lebt_rms",
                rms(&seite(a.rekorder.kanal(Abgriffstelle::NachFader, 0), 0)),
                QUELLE_LEBT_RMS,
                "",
            );
            e.erwarte_bestanden();
        }
    }
}

/// Ein Eingriff wirkt auf seinem Frame — bei jedem Blockplan, auch dort, wo er mitten in
/// einen Block fiele. Gemessen am Kanalfader: Bis Frame 19 999 ist der Abgriff hinter dem
/// Fader bitgleich dem davor (Fader und Crossfader 1,0); auf Frame 20 000 beginnt die Rampe.
#[test]
fn selbsttest_ein_eingriff_wirkt_auf_seinem_frame_bei_jedem_blockplan() {
    const EINGRIFF: usize = 20_000;
    let rate = RATE_HAUPT;
    let frames = 24_000;
    let q = q03(rate, frames, 0.2, SEED);
    for plan in Blockplan::alle() {
        let mut s = Sitzung::neu(Aufbau::stereo(rate));
        s.befehle_anwenden(setup_kanaele(&[&q]));
        let eingriffe = vec![Eingriff::neu(
            EINGRIFF,
            "Fader auf -20 dB",
            vec![AudioBefehl::DeckGainDb(deck(0), -20.0)],
        )];
        let a = s.lauf(Lauf {
            frames,
            aktive_kanaele: 1,
            blockplan: &plan,
            eingriffe,
        });
        let vor = seite(a.rekorder.kanal(Abgriffstelle::VorKanalfx, 0), 0);
        let nach = seite(a.rekorder.kanal(Abgriffstelle::NachFader, 0), 0);
        assert!(
            vor[EINGRIFF] != 0.0,
            "{}: die Quelle steht auf dem Eingriffsframe still",
            plan.name()
        );
        // Erst ab dem eingeschwungenen Fader (er startet auf −6 dB und rampt auf 0 dB) gilt
        // „hinter dem Fader = davor“.
        let ab = frames_aus(rate, FENSTER_AB_S);
        let erste = (ab..frames).find(|&n| nach[n].to_bits() != vor[n].to_bits());
        assert_eq!(
            erste,
            Some(EINGRIFF),
            "{}: Der Eingriff muss auf Frame {EINGRIFF} wirken, nicht früher oder später \
             (Blöcke {:?})",
            plan.name(),
            &a.bloecke[..a.bloecke.len().min(12)]
        );
        // Und der Lauf ist wirklich in Blöcken gelaufen, von denen einer auf dem
        // Eingriffsframe beginnt.
        let mut beginn = 0usize;
        let mut anfaenge = vec![0usize];
        for b in &a.bloecke {
            beginn += b;
            anfaenge.push(beginn);
        }
        assert!(
            anfaenge.contains(&EINGRIFF),
            "{}: kein Block beginnt auf dem Eingriffsframe",
            plan.name()
        );
        assert_eq!(beginn, frames);
    }
}

/// Der Rekorder trägt die Ruhe nach.
#[test]
fn selbsttest_die_ruhe_wird_nachgetragen_und_gezaehlt() {
    let aufbau = Aufbau::stereo(RATE_HAUPT);
    let plan = Blockplan::fest(480);
    let a = lauf_ohne_eingriffe(aufbau, vec![kanaele_setzen(2)], 2, &plan, 4_800);
    assert_eq!(a.rekorder.frames(), 4_800);
    assert!(a.rekorder.pruefe_laengen().is_ok());
    assert_eq!(
        a.rekorder.ruhe_frames(),
        4_800,
        "nichts klang, nichts wurde gerechnet"
    );
    assert!(a.geraetepuffer.iter().all(|&x| x == 0.0));
    assert_eq!(a.nicht_endlich, 0);
    // Kontrolle: Mit einer Quelle gibt es keine Ruhe.
    let q = q03(RATE_HAUPT, 4_800, 0.2, SEED);
    let b = lauf_ohne_eingriffe(aufbau, setup_kanaele(&[&q]), 1, &plan, 4_800);
    assert_eq!(
        b.rekorder.ruhe_frames(),
        0,
        "mit laufendem Deck ruht der Mixer nie"
    );
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Zwei identische Quellen, die zweite invertiert, identische Route und Gains:
// vollständige Auslöschung. Kontrolle: ein Frame Versatz muss den Fall rot machen.

const M_NULL_VOR_MASTER: &str = "vor_master_rest_max_abs";
const M_NULL_VOR_MASTER_RMS: &str = "vor_master_rest_rms_dbfs";
const M_NULL_AUSGANG: &str = "ausgang_rest_max_abs";

fn null_02(rate: u32, stoerung: Stoerung) -> Ergebnis {
    let aufbau = Aufbau::stereo(rate);
    let mut e = Ergebnis::neu(
        "Nullprobe",
        &format!("ausloeschung_{stoerung:?}"),
        &aufbau.kennung(),
    );
    let frames = frames_aus(rate, LAUF_S);
    let a = q03(rate, frames, 0.2, SEED);
    let mut b = a.invertiert();
    if stoerung == Stoerung::EinFrameVersatz {
        b = b.verzoegert(1);
    }
    e.quelle(&a.name, &a.hash_hex());
    e.quelle(&b.name, &b.hash_hex());
    e.ereignis(
        0,
        "Setup: 2 Kanäle, Kanal 1 spielt Q03, Kanal 2 spielt Q03 invertiert",
    );
    let plan = Blockplan::fest(480);
    let lauf = lauf_ohne_eingriffe(aufbau, setup_kanaele(&[&a, &b]), 2, &plan, frames);
    kopf(&mut e, &lauf, &plan, 2);

    // Die Auslöschung selbst: Die Summe vor jeder Nichtlinearität und der Ausgang.
    let (vl, vr) = beide(lauf.rekorder.summe(Abgriffstelle::VorMaster));
    e.pruefe_max(
        M_NULL_VOR_MASTER,
        schlimmer(max_abs(&vl), max_abs(&vr)),
        NULL_MAX_FEHLER,
        "",
    );
    e.pruefe_max(
        M_NULL_VOR_MASTER_RMS,
        schlimmer(rms_dbfs(&vl), rms_dbfs(&vr)),
        NULL_RMS_REST_DBFS,
        "dBFS",
    );
    let (ml, mr) = lauf.master();
    e.pruefe_max(
        M_NULL_AUSGANG,
        schlimmer(max_abs(&ml), max_abs(&mr)),
        NULL_MAX_FEHLER,
        "",
    );
    e.protokoll(
        "vor_master_exakt_null",
        f64::from(u8::from(vl.iter().chain(&vr).all(|&x| x == 0.0))),
        "",
    );

    // Ohne diese Zeilen wäre ein Nulltest mit zwei stummen Decks ebenso grün: Die Quellen
    // leben, und die Kanäle sind genau gegenphasig.
    let k0 = seite(lauf.rekorder.kanal(Abgriffstelle::NachFader, 0), 0);
    let k1 = seite(lauf.rekorder.kanal(Abgriffstelle::NachFader, 1), 0);
    e.pruefe_min(
        "kanal_1_lebt_rms",
        rms(&k0[fenster(rate)]),
        QUELLE_LEBT_RMS,
        "",
    );
    e.pruefe_min(
        "kanal_2_lebt_rms",
        rms(&k1[fenster(rate)]),
        QUELLE_LEBT_RMS,
        "",
    );
    pruefe_produktionskette(&mut e, &lauf);
    e
}

#[test]
fn null_gegenphasige_decks_loeschen_sich_vollstaendig_aus() {
    null_02(RATE_HAUPT, Stoerung::Keine).erwarte_bestanden();
}

/// Die Auslöschung gilt auf allen drei Geräteraten.
#[test]
fn null_alle_raten_gegenphasige_decks_loeschen_sich_vollstaendig_aus() {
    for rate in super::vertrag::RATEN {
        null_02(rate, Stoerung::Keine).erwarte_bestanden();
    }
}

/// Kontrolle: Ein einziger Frame Versatz in der zweiten Quelle lässt die Auslöschung
/// scheitern — an der Summe, am Ausgang und am Rest in dBFS.
#[test]
fn null_gegenprobe_ein_frame_versatz_macht_den_test_rot_b() {
    for rate in super::vertrag::RATEN {
        null_02(rate, Stoerung::EinFrameVersatz).erwarte_gefallen(&[
            M_NULL_VOR_MASTER,
            M_NULL_VOR_MASTER_RMS,
            M_NULL_AUSGANG,
        ]);
    }
}

// ═════════════════════════════════════════════════════════════════════════════════════
// 2/4/8/16 Quellen, alle Fader 1, FX aus: Der Ausgang vor der ersten Nichtlinearität ist die
// Referenzsumme; kein versteckter Kanalteiler.
// ═════════════════════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Quellenart {
    /// Alle Kanäle dasselbe Signal.
    Korreliert,
    /// Jeder Kanal ein eigener Ton; die Frequenzen sind ganzzahlig und gerade, damit in
    /// einem Fenster von 0,5 s jede ganze Perioden hat und die Töne zueinander orthogonal sind.
    Unkorreliert,
}

/// Die Spitze einer Quelle: Die Summe von `n` Kanälen bleibt unter 0,45 und damit unter der
/// Decke von 0,891 (−1 dBFS) — der Fall misst die Summierung, nicht den Limiter.
fn quell_spitze(n: usize) -> f32 {
    0.45 / n as f32
}

fn quellen_c(rate: u32, frames: usize, n: usize, art: Quellenart) -> Vec<Fixture> {
    (0..n)
        .map(|i| match art {
            Quellenart::Korreliert => q03(rate, frames, quell_spitze(n), SEED),
            Quellenart::Unkorreliert => q04_ton(
                rate,
                frames,
                300.0 + 212.0 * i as f64,
                20.0 * f64::from(quell_spitze(n)).log10(),
            ),
        })
        .collect()
}

const M_SUM_REFERENZ: &str = "vor_master_gegen_referenzsumme_max_fehler";
const M_SUM_KANAL0_EINZEL: &str = "kanal_1_bitgleich_zum_einzellauf";

fn sum_01(rate: u32, n: usize, art: Quellenart, stoerung: Stoerung) -> Ergebnis {
    let aufbau = Aufbau::stereo(rate);
    let mut e = Ergebnis::neu(
        "Summenprobe",
        &format!("{n}_kanaele_{art:?}_{stoerung:?}"),
        &aufbau.kennung(),
    );
    let frames = frames_aus(rate, LAUF_S);
    let quellen = quellen_c(rate, frames, n, art);
    for q in &quellen {
        e.quelle(&q.name, &q.hash_hex());
    }
    let refs: Vec<&Fixture> = quellen.iter().collect();
    let mut setup = setup_kanaele(&refs);
    match stoerung {
        Stoerung::FehlenderKanal(k) => {
            e.ereignis(0, &format!("Störung: Kanal {} Fader ganz zu", k + 1));
            setup.push(AudioBefehl::DeckGainDb(deck(k), -120.0));
        }
        Stoerung::VerdeckterGain(k, db) => {
            e.ereignis(
                0,
                &format!(
                    "Störung: Kanal {} Trim {db:+} dB, dem Orakel verborgen",
                    k + 1
                ),
            );
            setup.push(AudioBefehl::DeckTrimDb(deck(k), db));
        }
        _ => {}
    }
    e.ereignis(
        0,
        &format!("Setup: {n} Kanäle spielen, alle Fader 0 dB, Crossfader Mitte"),
    );
    let plan = Blockplan::fest(480);
    let lauf = lauf_ohne_eingriffe(aufbau, setup, n, &plan, frames);
    kopf(&mut e, &lauf, &plan, n);

    let kanal: Vec<(Vec<f32>, Vec<f32>)> = (0..n)
        .map(|i| beide(lauf.rekorder.kanal(Abgriffstelle::NachFader, i)))
        .collect();
    let (vor_l, vor_r) = beide(lauf.rekorder.summe(Abgriffstelle::VorMaster));

    // 1. Die Mischschleife addiert, was sie abgreift: Σ nach_fader == vor_master, in
    //    derselben f32-Reihenfolge, und damit — ohne Störung — Bit für Bit.
    let spuren_l: Vec<&[f32]> = kanal.iter().map(|k| k.0.as_slice()).collect();
    let spuren_r: Vec<&[f32]> = kanal.iter().map(|k| k.1.as_slice()).collect();
    let dl = differenz(&vor_l, &summe_f32(&spuren_l));
    let dr = differenz(&vor_r, &summe_f32(&spuren_r));
    e.pruefe_max(
        "vor_master_gegen_summe_der_kanalabgriffe_max_fehler",
        schlimmer(dl.max_fehler, dr.max_fehler),
        SUM_MAX_FEHLER,
        "",
    );
    e.protokoll(
        "vor_master_gegen_summe_der_kanalabgriffe_bitgleich",
        f64::from(u8::from(dl.bitgleich && dr.bitgleich)),
        "",
    );

    // 2. Das unabhängige Orakel: Bei gleichen Kanälen ist die Referenzsumme `n` mal ein
    //    Kanal. Kein Teiler, kein verlorener Kanal, kein verborgener Gain darf das ändern.
    if art == Quellenart::Korreliert {
        let ref_l = summe_f32(&vec![kanal[0].0.as_slice(); n]);
        let ref_r = summe_f32(&vec![kanal[0].1.as_slice(); n]);
        let rl = differenz(&vor_l, &ref_l);
        let rr = differenz(&vor_r, &ref_r);
        e.pruefe_max(
            M_SUM_REFERENZ,
            schlimmer(rl.max_fehler, rr.max_fehler),
            SUM_MAX_FEHLER,
            "",
        );
    } else {
        // Zueinander orthogonale Töne: Die Leistungen addieren sich. Protokolliert, nicht
        // bewertet — der Vertrag nennt für „unkorreliert“ keine eigene Grenze.
        let f = fenster(rate);
        let summe_leistung: f64 = kanal.iter().map(|k| rms(&k.0[f.clone()]).powi(2)).sum();
        e.protokoll(
            "leistungssumme_abweichung_db",
            verhaeltnis_db(rms(&vor_l[f]).powi(2), summe_leistung),
            "dB",
        );
    }

    // 3. Kein Kanalteiler und kein Übersprechen: Kanal 1 klingt in der vollen Sitzung wie
    //    allein auf dem Mixer — bitgleich, mit nur einem aktiven Kanal.
    if stoerung == Stoerung::Keine || matches!(stoerung, Stoerung::VerdeckterGain(k, _) if k != 0) {
        let einzel = lauf_ohne_eingriffe(aufbau, setup_kanaele(&[refs[0]]), 1, &plan, frames);
        let ez = beide(einzel.rekorder.kanal(Abgriffstelle::NachFader, 0));
        let d = differenz(&kanal[0].0, &ez.0);
        let d2 = differenz(&kanal[0].1, &ez.1);
        e.pruefe_wahr(
            M_SUM_KANAL0_EINZEL,
            d.bitgleich && d2.bitgleich,
            &format!("größter Unterschied {} / {}", d.max_fehler, d2.max_fehler),
        );
    }

    // 4. Die Quelle lebt, und der Weg Fader → Crossfader ist bei 0 dB neutral.
    let f = fenster(rate);
    let vor0 = seite(lauf.rekorder.kanal(Abgriffstelle::VorKanalfx, 0), 0);
    e.pruefe_min(
        "kanal_1_lebt_rms",
        rms(&kanal[0].0[f.clone()]),
        QUELLE_LEBT_RMS,
        "",
    );
    e.pruefe_max(
        "fader_und_crossfader_gain_abweichung_db",
        verhaeltnis_db(rms(&kanal[0].0[f.clone()]), rms(&vor0[f.clone()])).abs(),
        SUM_GAIN_ABWEICHUNG_DB,
        "dB",
    );

    // 5. Betrag und Phase je Stufe — protokolliert (Korreliert: bekannte Töne von Q03).
    if art == Quellenart::Korreliert {
        let hz = 1003.0;
        let quelle_l = quellen[0].kanal(0);
        let (a_q, p_q) = sinus_fit(&quelle_l[f.clone()], hz, f64::from(rate));
        let (a_k, p_k) = sinus_fit(&vor0[f.clone()], hz, f64::from(rate));
        let (a_f, p_f) = sinus_fit(&kanal[0].0[f.clone()], hz, f64::from(rate));
        let (a_s, p_s) = sinus_fit(&vor_l[f.clone()], hz, f64::from(rate));
        let nach = seite(lauf.rekorder.summe(Abgriffstelle::NachMaster), 0);
        let (a_m, p_m) = sinus_fit(&nach[f], hz, f64::from(rate));
        let grad = |p: f64, q: f64| ((p - q).to_degrees() + 540.0).rem_euclid(360.0) - 180.0;
        e.protokoll(
            "stufe_quelle_zu_vor_kanalfx_gain_db_1003hz",
            verhaeltnis_db(a_k, a_q),
            "dB",
        );
        e.protokoll(
            "stufe_quelle_zu_vor_kanalfx_phase_grad_1003hz",
            grad(p_k, p_q),
            "°",
        );
        e.protokoll(
            "stufe_vor_kanalfx_zu_nach_fader_gain_db_1003hz",
            verhaeltnis_db(a_f, a_k),
            "dB",
        );
        e.protokoll(
            "stufe_vor_kanalfx_zu_nach_fader_phase_grad_1003hz",
            grad(p_f, p_k),
            "°",
        );
        e.protokoll(
            "stufe_nach_fader_zu_vor_master_gain_db_1003hz",
            verhaeltnis_db(a_s, a_f),
            "dB",
        );
        e.protokoll(
            "stufe_vor_master_zu_nach_master_gain_db_1003hz",
            verhaeltnis_db(a_m, a_s),
            "dB",
        );
        e.protokoll(
            "stufe_vor_master_zu_nach_master_phase_grad_1003hz",
            grad(p_m, p_s),
            "°",
        );
    }

    pruefe_produktionskette(&mut e, &lauf);
    e
}

#[test]
fn summe_referenzsumme_bei_2_4_8_16_kanaelen() {
    for n in KANALZAHLEN {
        for art in [Quellenart::Korreliert, Quellenart::Unkorreliert] {
            sum_01(RATE_HAUPT, n, art, Stoerung::Keine).erwarte_bestanden();
        }
    }
}

/// Kontrolle 1: Ein Kanal, der nichts liefert (Fader ganz zu), fällt an der
/// Referenzsumme auf — nicht an der Summe der Abgriffe, die ist in sich stimmig.
#[test]
fn summe_gegenprobe_fehlender_kanal_macht_den_test_rot() {
    for n in [2, 4, 16] {
        sum_01(
            RATE_HAUPT,
            n,
            Quellenart::Korreliert,
            Stoerung::FehlenderKanal(1),
        )
        .erwarte_gefallen(&[M_SUM_REFERENZ]);
    }
}

/// Kontrolle 2: Eine verdeckte Gainänderung — 0,1 dB Trim auf Kanal 2, dem Orakel nicht
/// gesagt — fällt ebenfalls an der Referenzsumme auf.
#[test]
fn summe_gegenprobe_verdeckte_gainaenderung_macht_den_test_rot() {
    for n in [2, 4, 16] {
        sum_01(
            RATE_HAUPT,
            n,
            Quellenart::Korreliert,
            Stoerung::VerdeckterGain(1, 0.1),
        )
        .erwarte_gefallen(&[M_SUM_REFERENZ]);
    }
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Stereo-Sentinel: nur links 997 Hz, nur rechts 1499 Hz; Kanäle zuschalten, mute, PFL,
// Booth. Kein Tausch, kein Übersprechen, kein Verlust unbeteiligter Kanäle; PFL und der
// Summenregler verändern den jeweils anderen Bus nicht.

const SUM02_S: f64 = 1.5;
/// Fensterlänge der Frequenzzuordnung: 8192 Frames, ein Bin ist 5,9 Hz breit.
const FFT_N: usize = 8_192;

fn fenster_s(rate: u32, von: f64, bis: f64) -> Range<usize> {
    frames_aus(rate, von)..frames_aus(rate, bis)
}

/// Die Frequenz der größten Linie eines Ausschnitts (die ersten [`FFT_N`] Samples).
fn dominante_hz(x: &[f32], rate: u32) -> f64 {
    spektrum(&x[..FFT_N], f64::from(rate), FFT_N).spitze_hz()
}

/// `k0` und `k1` sind die Quellen der beiden beteiligten Kanäle (oder `None`: nicht geladen);
/// `stumme` liegen auf den Kanälen ab dem dritten, spielen und sind stumm geschaltet.
struct Sum02Lauf<'a> {
    rate: u32,
    n: usize,
    k0: Option<&'a Fixture>,
    k1: Option<&'a Fixture>,
    stumme: &'a [Fixture],
    /// Mit dem Ereignisplan: Kanal 2 startet stumm und wird bei 0,5 s zugeschaltet, Kanal 1
    /// wird bei 1,0 s stumm geschaltet. Ohne ihn spielen beide Kanäle durchgehend.
    mit_eingriffen: bool,
    trim_k1_db: Option<f32>,
}

fn lauf_mit_stummen(p: &Sum02Lauf<'_>) -> Aufnahme {
    let aufbau = Aufbau::stereo(p.rate);
    let frames = frames_aus(p.rate, SUM02_S);
    let mut setup = vec![kanaele_setzen(p.n)];
    if let Some(q) = p.k0 {
        setup.extend(deck_spielt(0, q));
    }
    if let Some(q) = p.k1 {
        setup.extend(deck_spielt(1, q));
        if p.mit_eingriffen {
            setup.push(AudioBefehl::DeckGainDb(deck(1), -120.0));
        }
        if let Some(db) = p.trim_k1_db {
            setup.push(AudioBefehl::DeckTrimDb(deck(1), db));
        }
    }
    for (i, q) in p.stumme.iter().enumerate() {
        setup.extend(deck_spielt(2 + i, q));
        setup.push(AudioBefehl::DeckGainDb(deck(2 + i), -120.0));
    }
    let eingriffe = if p.mit_eingriffen {
        vec![
            Eingriff::neu(
                frames_aus(p.rate, 0.5),
                "Kanal 2 zugeschaltet (Fader 0 dB)",
                vec![AudioBefehl::DeckGainDb(deck(1), 0.0)],
            ),
            Eingriff::neu(
                frames_aus(p.rate, 1.0),
                "Kanal 1 stummgeschaltet (Fader ganz zu)",
                vec![AudioBefehl::DeckGainDb(deck(0), -120.0)],
            ),
        ]
    } else {
        Vec::new()
    };
    let plan = Blockplan::fest(480);
    let mut s = Sitzung::neu(aufbau);
    s.befehle_anwenden(setup);
    s.lauf(Lauf {
        frames,
        aktive_kanaele: p.n,
        blockplan: &plan,
        eingriffe,
    })
}

const PROBE_P1_RECHTS_STILL: &str = "p1_rechts_still_dbfs";
const PROBE_P1_LINKS_BIN: &str = "p1_links_abstand_zu_997hz_in_hz";
const PROBE_P2_LINKS_EINZEL: &str = "p2_links_bitgleich_zum_einzellauf_kanal_1";
const PROBE_P2_RECHTS_EINZEL: &str = "p2_rechts_bitgleich_zum_einzellauf_kanal_2";
const KANAELE_UNABHAENGIG: &str = "kanalabgriffe_bitgleich_ohne_die_unbeteiligten";

fn sum_02(n: usize, stoerung: Stoerung) -> Ergebnis {
    let rate = RATE_HAUPT;
    let aufbau = Aufbau::stereo(rate);
    let mut e = Ergebnis::neu(
        "Summenprobe",
        &format!("{n}_kanaele_{stoerung:?}"),
        &aufbau.kennung(),
    );
    let frames = frames_aus(rate, SUM02_S);
    let links = q01(rate, frames, Q01Seiten::NurLinks);
    let rechts = q01(rate, frames, Q01Seiten::NurRechts);
    let (q0, q1) = if stoerung == Stoerung::Kanaltausch {
        (&rechts, &links)
    } else {
        (&links, &rechts)
    };
    let stumme: Vec<Fixture> = (2..n)
        .map(|_| mit_pegel_b(rate, frames, Q01Seiten::Beide, -30.0))
        .collect();
    let trim = match stoerung {
        Stoerung::VerdeckterGain(1, db) => Some(db),
        _ => None,
    };
    for q in [&links, &rechts] {
        e.quelle(&q.name, &q.hash_hex());
    }
    e.ereignis(
        0,
        &format!(
            "Setup: {n} Kanäle; Kanal 1 und 2 spielen, Kanal 2 stumm; {} weitere spielen stumm",
            n - 2
        ),
    );
    if let Some(db) = trim {
        e.ereignis(
            0,
            &format!("Störung: Kanal 2 Trim {db:+} dB, nur im Prüfling"),
        );
    }
    if stoerung == Stoerung::Kanaltausch {
        e.ereignis(
            0,
            "Störung: Quellen von Kanal 1 und 2 vertauscht, nur im Prüfling",
        );
    }

    // Der Prüfling: alle Kanäle, mit Ereignisplan. Der Vergleichslauf ohne die unbeteiligten
    // Kanäle.
    let x = lauf_mit_stummen(&Sum02Lauf {
        rate,
        n,
        k0: Some(q0),
        k1: Some(q1),
        stumme: &stumme,
        mit_eingriffen: true,
        trim_k1_db: trim,
    });
    let y = lauf_mit_stummen(&Sum02Lauf {
        rate,
        n: 2,
        k0: Some(q0),
        k1: Some(q1),
        stumme: &[],
        mit_eingriffen: true,
        trim_k1_db: trim,
    });
    let allein_1 = lauf_mit_stummen(&Sum02Lauf {
        rate,
        n: 1,
        k0: Some(&links),
        k1: None,
        stumme: &[],
        mit_eingriffen: false,
        trim_k1_db: None,
    });
    let allein_2 = lauf_mit_stummen(&Sum02Lauf {
        rate,
        n: 2,
        k0: None,
        k1: Some(&rechts),
        stumme: &[],
        mit_eingriffen: false,
        trim_k1_db: None,
    });
    let plan = Blockplan::fest(480);
    kopf(&mut e, &x, &plan, n);

    let (w1, w2, w3) = (
        fenster_s(rate, 0.2, 0.5),
        fenster_s(rate, 0.7, 1.0),
        fenster_s(rate, 1.2, 1.5),
    );
    let (xl, xr) = x.master();
    let (al, _) = allein_1.master();
    let (_, br) = allein_2.master();
    let bin_hz = f64::from(rate) / FFT_N as f64;

    // Rechts ist still, links trägt 997 Hz — und nur die.
    e.pruefe_max(
        PROBE_P1_RECHTS_STILL,
        dbfs(max_abs(&xr[w1.clone()])),
        SUM_STILL_DBFS,
        "dBFS",
    );
    e.pruefe_max(
        PROBE_P1_LINKS_BIN,
        (dominante_hz(&xl[w1.start..], rate) - 997.0).abs(),
        bin_hz,
        "Hz",
    );
    // Jede Seite ist bitgleich dem Kanal allein.
    let d_l = differenz(&xl[w2.clone()], &al[w2.clone()]);
    let d_r = differenz(&xr[w2.clone()], &br[w2.clone()]);
    e.pruefe_wahr(
        PROBE_P2_LINKS_EINZEL,
        d_l.bitgleich,
        &format!("größter Unterschied {:e}", d_l.max_fehler),
    );
    e.pruefe_wahr(
        PROBE_P2_RECHTS_EINZEL,
        d_r.bitgleich,
        &format!("größter Unterschied {:e}", d_r.max_fehler),
    );
    e.pruefe_max(
        "p2_rechts_abstand_zu_1499hz_in_hz",
        (dominante_hz(&xr[w2.start..], rate) - 1499.0).abs(),
        bin_hz,
        "Hz",
    );
    // Links ist still, rechts unverändert.
    e.pruefe_max(
        "p3_links_still_dbfs",
        dbfs(max_abs(&xl[w3.clone()])),
        SUM_STILL_DBFS,
        "dBFS",
    );
    e.pruefe_wahr(
        "p3_rechts_bitgleich_zum_einzellauf_kanal_2",
        differenz(&xr[w3.clone()], &br[w3.clone()]).bitgleich,
        "Kanal 2 klingt weiter, wie er allein klänge",
    );

    // Nicht adressierte Kanäle: Die Kanalzüge der beiden beteiligten Kanäle sind bitgleich,
    // ob daneben vierzehn weitere Kanäle laufen oder keiner.
    let mut gleich = true;
    let mut groesster = 0.0f64;
    for k in 0..2 {
        for stelle in [Abgriffstelle::VorKanalfx, Abgriffstelle::NachFader] {
            let d = differenz(
                &verschachtelt(x.rekorder.kanal(stelle, k)),
                &verschachtelt(y.rekorder.kanal(stelle, k)),
            );
            gleich &= d.bitgleich;
            groesster = groesster.max(d.max_fehler);
        }
    }
    e.pruefe_wahr(
        KANAELE_UNABHAENGIG,
        gleich,
        &format!("größter Unterschied {groesster:e}"),
    );
    // Die unbeteiligten Kanäle sind wirklich stumm — und das heißt exakt, nicht fast.
    if n > 2 {
        let mut lautester = 0.0f64;
        for k in 2..n {
            let spur = verschachtelt(x.rekorder.kanal(Abgriffstelle::NachFader, k));
            lautester = lautester.max(max_abs(&spur[w1.start * 2..]));
        }
        e.pruefe_max(
            "unbeteiligte_kanaele_still_dbfs",
            dbfs(lautester),
            SUM_STILL_DBFS,
            "dBFS",
        );
    } else {
        e.protokoll("unbeteiligte_kanaele", 0.0, "Stück");
    }
    // Betrag je Stufe: protokolliert.
    let hz_l = sinus_fit(&xl[w1.clone()], 997.0, f64::from(rate)).0;
    let soll_l = sinus_fit(&links.kanal(0)[w1.clone()], 997.0, f64::from(rate)).0;
    e.protokoll(
        "p1_links_gain_997hz_quelle_zu_ausgang_db",
        verhaeltnis_db(hz_l, soll_l),
        "dB",
    );
    let hz_r = sinus_fit(&xr[w2.clone()], 1499.0, f64::from(rate)).0;
    let soll_r = sinus_fit(&rechts.kanal(1)[w2], 1499.0, f64::from(rate)).0;
    e.protokoll(
        "p2_rechts_gain_1499hz_quelle_zu_ausgang_db",
        verhaeltnis_db(hz_r, soll_r),
        "dB",
    );

    pruefe_produktionskette(&mut e, &x);
    e
}

#[test]
fn summe_stereo_sentinel_bei_2_4_8_16_kanaelen() {
    for n in KANALZAHLEN {
        sum_02(n, Stoerung::Keine).erwarte_bestanden();
    }
}

/// Kontrolle 1: Vertauschte Quellen der beiden Kanäle — Kanal 1 trägt jetzt das Material
/// der rechten Seite — fallen dort auf, wo ein Kanal allein klingt.
///
/// Was sie nicht kann, steht hier ausdrücklich: Klingen beide Kanäle, ist der Tausch am
/// Summenausgang nicht zu sehen — zwei gleich eingestellte Kanalzüge mit vertauschtem
/// Material ergeben dieselbe Summe.
#[test]
fn summe_gegenprobe_kanaltausch_macht_den_test_rot() {
    for n in [2, 16] {
        sum_02(n, Stoerung::Kanaltausch).erwarte_gefallen(&[
            PROBE_P1_RECHTS_STILL,
            PROBE_P1_LINKS_BIN,
            "p3_links_still_dbfs",
        ]);
    }
}

/// Kontrolle 2: Eine verdeckte Gainänderung auf einem Kanal — 0,1 dB Trim, dem
/// Einzellauf-Orakel verborgen — bricht die Bitgleichheit mit dem Kanal allein.
#[test]
fn summe_gegenprobe_verdeckte_gainaenderung_macht_den_test_rot_b() {
    for n in [2, 16] {
        sum_02(n, Stoerung::VerdeckterGain(1, 0.1)).erwarte_gefallen(&[PROBE_P2_RECHTS_EINZEL]);
    }
}

// ── PFL und Booth ───────────────────────────────────────────────────────────────────

/// Ein Lauf auf dem Sechskanalgerät: Kanal 1 spielt nur links, Kanal 2 nur rechts; der Cue
/// steht auf „nur Cue“ bei Kopfhörerpegel 1,0, der Booth bei `booth_faktor`. Mit `pfl` ist
/// PFL auf Kanal 2 gedrückt, mit `summenregler` fällt der Summenregler bei 0,5 s auf −6 dB.
fn pfl_lauf(pfl: bool, summenregler: bool, booth_faktor: f32) -> Aufnahme {
    let rate = RATE_HAUPT;
    let aufbau = Aufbau::mit_bussen(rate);
    let frames = frames_aus(rate, 1.0);
    let links = q01(rate, frames, Q01Seiten::NurLinks);
    let rechts = q01(rate, frames, Q01Seiten::NurRechts);
    let mut setup = setup_kanaele(&[&links, &rechts]);
    setup.push(AudioBefehl::CueMix(0.0));
    setup.push(AudioBefehl::CuePegel(1.0));
    setup.push(AudioBefehl::BoothPegel(booth_faktor));
    if pfl {
        setup.push(AudioBefehl::Pfl(deck(1), true));
    }
    let eingriffe = if summenregler {
        vec![Eingriff::neu(
            frames_aus(rate, 0.5),
            "Summenregler auf -6 dB",
            vec![AudioBefehl::MasterGainDb(-6.0)],
        )]
    } else {
        Vec::new()
    };
    let plan = Blockplan::fest(480);
    let mut s = Sitzung::neu(aufbau);
    s.befehle_anwenden(setup);
    s.lauf(Lauf {
        frames,
        aktive_kanaele: 2,
        blockplan: &plan,
        eingriffe,
    })
}

fn vergleiche_verzoegert_ab(ist: &[f32], soll: &[f32], versatz: usize, ab: usize) -> Differenz {
    differenz(&ist[ab..], &soll[ab - versatz..soll.len() - versatz])
}

const M_PFL_BOOTH: &str = "booth_paar_ist_vor_master_verzoegert_max_fehler";

fn pfl_booth(stoerung: Stoerung) -> Ergebnis {
    let rate = RATE_HAUPT;
    let aufbau = Aufbau::mit_bussen(rate);
    let mut e = Ergebnis::neu(
        "Summenprobe",
        &format!("pfl_booth_{stoerung:?}"),
        &aufbau.kennung(),
    );
    let booth = match stoerung {
        Stoerung::BoothVerdeckt(f) => f,
        _ => 1.0,
    };
    let a = pfl_lauf(false, false, booth);
    let b = pfl_lauf(true, false, booth);
    let c = pfl_lauf(true, true, booth);
    let plan = Blockplan::fest(480);
    kopf(&mut e, &b, &plan, 2);
    e.ereignis(0, "Lauf A: PFL aus · Lauf B: PFL auf Kanal 2 · Lauf C: wie B, Summenregler bei 0,5 s auf -6 dB");
    let leitung = aufbau.leitung();
    let ab = frames_aus(rate, 0.3);

    // PFL verändert den Master nicht — kein Bit.
    let (al, ar) = a.master();
    let (bl, br) = b.master();
    e.pruefe_wahr(
        "master_paar_mit_pfl_gleich_ohne_pfl_bitgleich",
        differenz(&al, &bl).bitgleich && differenz(&ar, &br).bitgleich,
        "Gerätekanal 1/2 in Lauf A gegen Lauf B",
    );
    // Ohne PFL ist der Cue still; mit PFL auf Kanal 2 trägt er nur dessen Seite, vor dem Fader.
    let (cal, car) = a.cue();
    e.pruefe_max(
        "cue_paar_ohne_pfl_still_dbfs",
        schlimmer(dbfs(max_abs(&cal)), dbfs(max_abs(&car))),
        SUM_STILL_DBFS,
        "dBFS",
    );
    let (cbl, cbr) = b.cue();
    e.pruefe_max(
        "cue_links_ohne_beitrag_still_dbfs",
        dbfs(max_abs(&cbl[ab..])),
        SUM_STILL_DBFS,
        "dBFS",
    );
    let k2_vor = seite(b.rekorder.kanal(Abgriffstelle::VorKanalfx, 1), 1);
    let d_cue = vergleiche_verzoegert_ab(&cbr, &k2_vor, leitung, ab);
    e.pruefe_max(
        "cue_rechts_ist_kanal_2_vor_fader_verzoegert_max_fehler",
        d_cue.max_fehler,
        NULL_MAX_FEHLER,
        "",
    );
    e.protokoll(
        "cue_rechts_ist_kanal_2_vor_fader_bitgleich",
        f64::from(u8::from(d_cue.bitgleich)),
        "",
    );
    // Der Booth ist die Summe vor dem Summenregler, verzögert um die Leitung.
    let (bol, bor) = b.booth();
    let (vl, vr) = (
        seite(b.rekorder.summe(Abgriffstelle::VorMaster), 0),
        seite(b.rekorder.summe(Abgriffstelle::VorMaster), 1),
    );
    let d_bl = differenz_mit_versatz(&bol, &vl, leitung);
    let d_br = differenz_mit_versatz(&bor, &vr, leitung);
    e.pruefe_max(
        M_PFL_BOOTH,
        schlimmer(d_bl.max_fehler, d_br.max_fehler),
        NULL_MAX_FEHLER,
        "",
    );
    // Der Summenregler wirkt am Master — und nur dort.
    let (cl, _) = c.master();
    let w = fenster_s(rate, 0.8, 1.0);
    e.pruefe_max(
        "summenregler_minus_6_db_abweichung_db",
        (verhaeltnis_db(rms(&cl[w.clone()]), rms(&bl[w])) + 6.0).abs(),
        SUM_GAIN_ABWEICHUNG_DB,
        "dB",
    );
    let (cbo_l, cbo_r) = c.booth();
    e.pruefe_wahr(
        "booth_paar_haengt_nicht_am_summenregler_bitgleich",
        differenz(&cbo_l, &bol).bitgleich && differenz(&cbo_r, &bor).bitgleich,
        "Gerätekanal 5/6 in Lauf C gegen Lauf B",
    );
    let (ccl, ccr) = c.cue();
    e.pruefe_wahr(
        "cue_paar_haengt_nicht_am_summenregler_bitgleich",
        differenz(&ccl, &cbl).bitgleich && differenz(&ccr, &cbr).bitgleich,
        "Gerätekanal 3/4 in Lauf C gegen Lauf B",
    );

    // Ein ehrlicher Lauf in allen dreien; die Kette hinter der Summe gilt dort, wo der
    // Summenregler nichts ändern soll.
    pruefe_ehrlichen_lauf(&mut e, &a);
    pruefe_produktionskette(&mut e, &b);
    pruefe_ehrlichen_lauf(&mut e, &c);
    e
}

#[test]
fn summe_pfl_und_booth_haengen_an_ihren_punkten() {
    pfl_booth(Stoerung::Keine).erwarte_bestanden();
}

/// Kontrolle: Ein heimlich abgesenkter Booth-Pegel (0,9 statt 1,0) bricht den Booth als
/// „Summe vor dem Summenregler“.
#[test]
fn summe_gegenprobe_verdeckter_booth_gain_macht_den_test_rot() {
    pfl_booth(Stoerung::BoothVerdeckt(0.9)).erwarte_gefallen(&[M_PFL_BOOTH]);
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Ein Stereoimpuls plus leiser Mehrton; gleicher neutraler Pfad einmal live blockweise, einmal
// offline: nach bekanntem Latenzversatz identische Quelle, Länge, L/R und PCM.
// ═════════════════════════════════════════════════════════════════════════════════════

const NULL01_S: f64 = 1.3;

/// Q02 (Klicks) plus Q03 (Mehrton bei 0,05) — „ein Stereoimpuls plus leiser Mehrton“.
fn quelle_b(rate: u32) -> (Fixture, Vec<Klick>) {
    let frames = frames_aus(rate, NULL01_S);
    let (klicks, plan) = standard_b(rate, frames);
    let ton = q03(rate, frames, 0.05, SEED);
    let name = format!("{} + {}", klicks.name, ton.name);
    (klicks.plus(&ton, &name), plan)
}

const QUELLE_B: &str = "schnitt_ausgang_gegen_quelle_max_fehler";
const AUSGANG_B: &str = "ausgang_gegen_um_leitung_verzoegerte_quelle_max_fehler";
const LIVE_OFFLINE: &str = "live_gegen_offline_max_fehler";

/// Der Schnitt-Pfad hat ein exaktes Orakel: Der Abspielkopf gibt seine Blöcke 1:1 aus (mit
/// Hülle und Master auf 1,0), und am Ausgang steht — Transparent, unter der Decke — die um die
/// Leitung verzögerte Summe. Quelle, Länge, L/R, Klickzahl und Klickposition sind bekannt.
fn schnitt_b(rate: u32, plan: &Blockplan, stoerung: Stoerung) -> Ergebnis {
    let aufbau = Aufbau::stereo(rate);
    let mut e = Ergebnis::neu(
        "Nullprobe",
        &format!("schnitt_pfad_{}_{stoerung:?}", plan.name()),
        &aufbau.kennung(),
    );
    let frames = frames_aus(rate, NULL01_S);
    let (quelle, klicks) = quelle_b(rate);
    e.quelle(&quelle.name, &quelle.hash_hex());
    // Die Quelle des Prüflings; die Störung verändert nur sie, nicht das Orakel.
    let pruefling = if stoerung == Stoerung::EinFrameVersatz {
        quelle.verzoegert(1)
    } else {
        quelle.clone()
    };
    let mut s = Sitzung::neu(aufbau);
    s.schnitt_quelle(&pruefling);
    s.befehle_anwenden([
        AudioBefehl::SchnittFrames(frames as u64),
        AudioBefehl::SchnittPlay(true),
    ]);
    e.ereignis(0, "Setup: Schnitt-Abspielkopf spielt Q02+Q03 ab Frame 0");
    // Die Vorgabe sind zwei Kanäle; keiner ist belegt, nur der Schnitt klingt.
    let a = s.lauf(Lauf {
        frames,
        aktive_kanaele: 2,
        blockplan: plan,
        eingriffe: Vec::new(),
    });
    kopf(&mut e, &a, plan, 2);
    let leitung = aufbau.leitung();
    let ab = frames_aus(rate, FENSTER_AB_S);

    // Orakel 1: Der Abgriff am Schnitt-Ausgang ist die Quelle — im eingeschwungenen Teil.
    let (sl, sr) = beide(a.rekorder.summe(Abgriffstelle::SchnittAusgang));
    let (ql, qr) = (quelle.kanal(0), quelle.kanal(1));
    let d1l = differenz(&sl[ab..], &ql[ab..]);
    let d1r = differenz(&sr[ab..], &qr[ab..]);
    e.pruefe_max(
        QUELLE_B,
        schlimmer(d1l.max_fehler, d1r.max_fehler),
        NULL_MAX_FEHLER,
        "",
    );
    e.protokoll(
        "schnitt_ausgang_gegen_quelle_bitgleich",
        f64::from(u8::from(d1l.bitgleich && d1r.bitgleich)),
        "",
    );
    // Und die Summe ist nichts als der Schnitt: Testton, Sequenzer und Mikrofon tragen nichts bei.
    let (vl, vr) = beide(a.rekorder.summe(Abgriffstelle::VorMaster));
    e.pruefe_wahr(
        "vor_master_ist_schnitt_ausgang_bitgleich",
        differenz(&vl, &sl).bitgleich && differenz(&vr, &sr).bitgleich,
        "die Summe enthält außer dem Schnitt nichts",
    );
    // Orakel 2: Der Ausgang ist die Quelle, um die bekannte Leitung verzögert.
    let (ml, mr) = a.master();
    let d2l = differenz(&ml[ab + leitung..], &ql[ab..frames - leitung]);
    let d2r = differenz(&mr[ab + leitung..], &qr[ab..frames - leitung]);
    e.pruefe_max(
        AUSGANG_B,
        schlimmer(d2l.max_fehler, d2r.max_fehler),
        NULL_MAX_FEHLER,
        "",
    );
    e.pruefe_max(
        "ausgang_gegen_um_leitung_verzoegerte_quelle_rest_dbfs",
        schlimmer(d2l.rms_rest_dbfs, d2r.rms_rest_dbfs),
        NULL_RMS_REST_DBFS,
        "dBFS",
    );
    e.protokoll(
        "ausgang_gegen_quelle_bitgleich",
        f64::from(u8::from(d2l.bitgleich && d2r.bitgleich)),
        "",
    );
    // Länge und Kanäle.
    e.pruefe_gleich(
        "laenge_ausgang_gleich_quelle",
        ml.len() as f64,
        quelle.frames() as f64,
        "Frames",
    );
    // Die Verzögerung wird erkannt — nie korrigiert — und stimmt mit der bekannten überein.
    let f = ab..frames - leitung;
    let erkannt = versatz_erkennen(&ml[f.clone()], &ql[f], 2 * leitung).map(|(v, _)| v);
    e.pruefe_wahr(
        "erkannter_versatz_ist_der_bekannte",
        erkannt == Some(leitung as isize),
        &format!("erkannt {erkannt:?}, bekannt {leitung}"),
    );
    // Die Klicks: Zahl, Ort, Seite und Vorzeichen.
    let orte: Vec<usize> = ereignisse(&ml, 0.1, 100);
    let soll: Vec<usize> = klicks.iter().map(|k| k.frame + leitung).collect();
    e.pruefe_gleich("klickzahl", orte.len() as f64, klicks.len() as f64, "Stück");
    e.pruefe_wahr(
        "klickpositionen_sind_bekannt_plus_leitung",
        orte == soll,
        &format!("gefunden {orte:?}, erwartet {soll:?}"),
    );
    e.pruefe_wahr(
        "klick_links_positiv_rechts_negativ",
        soll.iter().all(|&o| ml[o] > 0.3 && mr[o] < -0.15),
        "links 0,5, rechts −0,25 auf jedem Klickframe",
    );
    e.pruefe_gleich(
        "schnitt_unterlauf",
        a.schnitt_unterlauf as f64,
        0.0,
        "Frames",
    );
    pruefe_produktionskette(&mut e, &a);
    e
}

#[test]
fn null_alle_raten_schnitt_pfad_ist_die_um_die_leitung_verzoegerte_quelle() {
    for rate in RATEN {
        for plan in [Blockplan::fest(480), Blockplan::wechselnd()] {
            schnitt_b(rate, &plan, Stoerung::Keine).erwarte_bestanden();
        }
    }
}

/// Kontrolle: Verschiebt man die Quelle des Prüflings um einen Frame, bleibt das Orakel
/// beim alten — und der Fall wird rot: am Schnitt-Abgriff, am Ausgang, an der Klickposition.
#[test]
fn null_gegenprobe_ein_frame_versatz_macht_den_test_rot() {
    schnitt_b(RATE_HAUPT, &Blockplan::fest(480), Stoerung::EinFrameVersatz).erwarte_gefallen(&[
        QUELLE_B,
        AUSGANG_B,
        "klickpositionen_sind_bekannt_plus_leitung",
    ]);
}

/// Der Deck-Pfad: derselbe neutrale Pfad einmal live in Blöcken durch den Callback, einmal offline
/// in einem einzigen Aufruf über die ganze Länge — gleiche Operationsreihenfolge, also Bit für Bit
/// gleich. Das Orakel „Quelle verzögert“ gilt hier ebenfalls: Ein neutrales Deck geht am Isolator
/// vorbei. Geprüft wird das in `phase.rs`; die beiden `*_befund`-Werte sind hier nur Protokoll.
fn deck_e(rate: u32, plan: &Blockplan) -> Ergebnis {
    let aufbau = Aufbau::stereo(rate);
    let mut e = Ergebnis::neu(
        "Nullprobe",
        &format!("deck_pfad_{}", plan.name()),
        &aufbau.kennung(),
    );
    let frames = frames_aus(rate, NULL01_S);
    let (quelle, klicks) = quelle_b(rate);
    e.quelle(&quelle.name, &quelle.hash_hex());
    e.ereignis(0, "Setup: Deck A spielt Q02+Q03, alles neutral");
    let live = lauf_ohne_eingriffe(aufbau, setup_kanaele(&[&quelle]), 1, plan, frames);
    kopf(&mut e, &live, plan, 1);
    let offline = offline_ein_block(rate, setup_kanaele(&[&quelle]), frames);

    let (ll, lr) = live.master();
    let (ol, or) = (
        offline.iter().step_by(2).copied().collect::<Vec<f32>>(),
        offline
            .iter()
            .skip(1)
            .step_by(2)
            .copied()
            .collect::<Vec<f32>>(),
    );
    let dl = differenz(&ll, &ol);
    let dr = differenz(&lr, &or);
    e.pruefe_max(
        LIVE_OFFLINE,
        schlimmer(dl.max_fehler, dr.max_fehler),
        NULL_MAX_FEHLER,
        "",
    );
    e.pruefe_max(
        "live_gegen_offline_rest_dbfs",
        schlimmer(dl.rms_rest_dbfs, dr.rms_rest_dbfs),
        NULL_RMS_REST_DBFS,
        "dBFS",
    );
    e.protokoll(
        "live_gegen_offline_bitgleich",
        f64::from(u8::from(dl.bitgleich && dr.bitgleich)),
        "",
    );
    e.pruefe_gleich(
        "laenge_live_gleich_offline",
        ll.len() as f64,
        ol.len() as f64,
        "Frames",
    );
    // Die Quelle lebt — dafür stehen die fünf Klicks über der Schwelle (`klickzahl_live`); der
    // Effektivwert einer Klickfolge sagt darüber nichts und wird nur mitgeschrieben. Und die
    // Klicks stehen dort, wo sie im Offline-Weg stehen.
    e.protokoll("ausgang_rms_befund", rms(&ll[fenster(rate)]), "");
    let leitung = aufbau.leitung();
    let orte_live: Vec<usize> = ereignisse(&ll, 0.1, 100);
    let orte_offline: Vec<usize> = ereignisse(&ol, 0.1, 100);
    e.pruefe_gleich(
        "klickzahl_live",
        orte_live.len() as f64,
        klicks.len() as f64,
        "Stück",
    );
    e.pruefe_wahr(
        "klickpositionen_live_gleich_offline",
        orte_live == orte_offline,
        &format!("live {orte_live:?}, offline {orte_offline:?}"),
    );
    // Protokoll (kein Gate): der neutrale Deck-Pfad gegen die um die Leitung verzögerte Quelle.
    let (ql, qr) = (quelle.kanal(0), quelle.kanal(1));
    let ab = frames_aus(rate, FENSTER_AB_S);
    let vl = differenz(&ll[ab + leitung..], &ql[ab..frames - leitung]);
    let vr = differenz(&lr[ab + leitung..], &qr[ab..frames - leitung]);
    e.protokoll(
        "deck_neutral_gegen_quelle_max_fehler_befund",
        schlimmer(vl.max_fehler, vr.max_fehler),
        "",
    );
    e.protokoll(
        "deck_neutral_gegen_quelle_rest_dbfs_befund",
        schlimmer(vl.rms_rest_dbfs, vr.rms_rest_dbfs),
        "dBFS",
    );
    e.hinweis(
        "Ein neutrales Deck geht am Isolator vorbei; die beiden *_befund-Werte sind protokolliert, das Gate steht in der Nullprobe (`phase.rs`).",
    );
    e
}

#[test]
fn null_alle_raten_deck_pfad_live_blockweise_gleich_offline_ein_block() {
    for rate in RATEN {
        for plan in [Blockplan::fest(480), Blockplan::wechselnd()] {
            deck_e(rate, &plan).erwarte_bestanden();
        }
    }
}

/// Kontrolle: Würde der Offline-Weg einen Frame versetzt rechnen, schlüge der Vergleich
/// an. Hier wird die Offline-Quelle um einen Frame verschoben — dasselbe Messverfahren muss
/// den Unterschied finden.
#[test]
fn null_gegenprobe_offline_mit_einem_frame_versatz_macht_den_test_rot() {
    let rate = RATE_HAUPT;
    let aufbau = Aufbau::stereo(rate);
    let frames = frames_aus(rate, NULL01_S);
    let (quelle, _) = quelle_b(rate);
    let live = lauf_ohne_eingriffe(
        aufbau,
        setup_kanaele(&[&quelle]),
        1,
        &Blockplan::fest(480),
        frames,
    );
    let verschoben = quelle.verzoegert(1);
    let offline = offline_ein_block(rate, setup_kanaele(&[&verschoben]), frames);
    let (ll, lr) = live.master();
    let ol: Vec<f32> = offline.iter().step_by(2).copied().collect();
    let or: Vec<f32> = offline.iter().skip(1).step_by(2).copied().collect();
    let mut e = Ergebnis::neu("Nullprobe", "gegenprobe_offline_versatz", &aufbau.kennung());
    kopf(&mut e, &live, &Blockplan::fest(480), 1);
    e.pruefe_max(
        LIVE_OFFLINE,
        schlimmer(
            differenz(&ll, &ol).max_fehler,
            differenz(&lr, &or).max_fehler,
        ),
        NULL_MAX_FEHLER,
        "",
    );
    e.erwarte_gefallen(&[LIVE_OFFLINE]);
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Gleiche Quellen, auf absolute Frames geplante Eingriffe; Blocklängen 1/31/64/127/
// 128/256/480/512/1024 und ein fester wechselnder Plan: Das PCM hängt von der Framezeit ab, nicht
// vom Callbackzuschnitt.
// ═════════════════════════════════════════════════════════════════════════════════════

const BLOCK01_S: f64 = 1.0;
/// Der Referenzlauf: Die Blöcke sind so lang wie zwischen zwei Eingriffen möglich.
const REFERENZ_BLOCK: usize = 4_096;

/// Die Quellen der gemischten Sitzung: Kanal 1 der Sentinel Q01 (Kanalfolge), die übrigen je
/// ein Q03 mit eigenem Seed. Die Summe bleibt unter der Decke der Masterstufe.
fn quellen_b(rate: u32, frames: usize, n: usize) -> Vec<Fixture> {
    (0..n)
        .map(|i| {
            if i == 0 {
                mit_pegel_b(rate, frames, Q01Seiten::Beide, -18.0)
            } else {
                q03(rate, frames, 0.3 / n as f32, SEED + i as u64)
            }
        })
        .collect()
}

/// Das Setup der gemischten Sitzung: alle Kanäle spielen, dazu der globale Sequenzer mit einer
/// Kick auf jedem zweiten Schritt, 128 bpm, leise.
fn setup_b(quellen: &[Fixture]) -> Vec<AudioBefehl> {
    let refs: Vec<&Fixture> = quellen.iter().collect();
    let mut setup = setup_kanaele(&refs);
    let global = |b: SeqBefehl| b.an(Seqadresse::Global);
    for schritt in (0..16u8).step_by(2) {
        setup.push(global(SeqBefehl::Schritt(Stimme::Kick, schritt, true)));
    }
    setup.push(global(SeqBefehl::GainDb(-18.0)));
    setup.push(global(SeqBefehl::Bpm(128.0)));
    setup.push(global(SeqBefehl::Start));
    setup
}

/// Die Eingriffe auf absoluten Frames — absichtlich auch auf krummen: 14 537, 28 831, 33 333
/// fallen in keinem der Blockpläne auf eine Blockgrenze. `versatz` verschiebt den zweiten
/// um so viele Frames (nur für die Kontrolle).
fn eingriffe_b(versatz: isize) -> Vec<Eingriff> {
    let zweiter = (14_537isize + versatz) as usize;
    vec![
        Eingriff::neu(
            9_600,
            "Kanal 1: Fader auf -12 dB",
            vec![AudioBefehl::DeckGainDb(deck(0), -12.0)],
        ),
        Eingriff::neu(
            zweiter,
            "Crossfader: A 1,0 / B 0,25",
            vec![AudioBefehl::Crossfader { a: 1.0, b: 0.25 }],
        ),
        Eingriff::neu(
            19_200,
            "Kanal 1: Bass-Kill",
            vec![AudioBefehl::DeckEqGain(deck(0), Band::Tief, 0.0)],
        ),
        Eingriff::neu(
            24_000,
            "Master-Echo an (0,1 s, Send 0,6)",
            vec![AudioBefehl::EffektSetzen {
                typ: Effekttyp::Echo,
                send: 0.6,
                zeit_s: 0.1,
                laenge: 0.5,
                daempfung: 0.3,
            }],
        ),
        Eingriff::neu(
            28_831,
            "Summenregler auf -3 dB",
            vec![AudioBefehl::MasterGainDb(-3.0)],
        ),
        Eingriff::neu(
            33_333,
            "Kanal 1: Filter auf -0,5",
            vec![AudioBefehl::DeckFilter(deck(0), -0.5, 1.0)],
        ),
        Eingriff::neu(
            40_000,
            "Kanal 1: Fader zurück auf 0 dB",
            vec![AudioBefehl::DeckGainDb(deck(0), 0.0)],
        ),
    ]
}

fn lauf_b(n: usize, plan: &Blockplan, versatz: isize) -> Aufnahme {
    let rate = RATE_HAUPT;
    let frames = frames_aus(rate, BLOCK01_S);
    let quellen = quellen_b(rate, frames, n);
    let mut s = Sitzung::neu(Aufbau::stereo(rate));
    s.befehle_anwenden(setup_b(&quellen));
    s.lauf(Lauf {
        frames,
        aktive_kanaele: n,
        blockplan: plan,
        eingriffe: eingriffe_b(versatz),
    })
}

const M_B01_PCM: &str = "pcm_gegen_referenzplan_max_fehler";

fn block_01(n: usize, plan: &Blockplan, referenz: &Aufnahme, stoerung: Stoerung) -> Ergebnis {
    let aufbau = Aufbau::stereo(RATE_HAUPT);
    let mut e = Ergebnis::neu(
        "Blockprobe",
        &format!("gemischt_{n}_kanaele_{}_{stoerung:?}", plan.name()),
        &aufbau.kennung(),
    );
    let versatz = if stoerung == Stoerung::EingriffEinFrameSpaeter {
        1
    } else {
        0
    };
    let lauf = lauf_b(n, plan, versatz);
    kopf(&mut e, &lauf, plan, n);
    for q in quellen_b(RATE_HAUPT, lauf.frames, n) {
        e.quelle(&q.name, &q.hash_hex());
    }
    e.hinweis(format!(
        "Referenz: Plan fest-{REFERENZ_BLOCK}, an den Eingriffen geteilt ({} Blöcke)",
        referenz.bloecke.len()
    ));
    pruefe_ehrlichen_lauf(&mut e, &lauf);

    // Das Gate: Dasselbe PCM wie im Referenzlauf, beide Seiten, ganze Länge.
    let (l, r) = lauf.master();
    let (rl, rr) = referenz.master();
    let dl = differenz(&l, &rl);
    let dr = differenz(&r, &rr);
    e.pruefe_max(
        M_B01_PCM,
        schlimmer(dl.max_fehler, dr.max_fehler),
        NULL_MAX_FEHLER,
        "",
    );
    e.pruefe_max(
        "pcm_gegen_referenzplan_rest_dbfs",
        schlimmer(dl.rms_rest_dbfs, dr.rms_rest_dbfs),
        NULL_RMS_REST_DBFS,
        "dBFS",
    );
    e.protokoll(
        "pcm_gegen_referenzplan_bitgleich",
        f64::from(u8::from(dl.bitgleich && dr.bitgleich)),
        "",
    );
    e.pruefe_gleich(
        "laenge_gleich_referenz",
        l.len() as f64,
        rl.len() as f64,
        "Samples",
    );
    // Dieselbe Aufnahme heißt auch: dieselben Kanalzüge.
    let kanal_gleich = (0..n).all(|k| {
        differenz(
            &verschachtelt(lauf.rekorder.kanal(Abgriffstelle::NachFader, k)),
            &verschachtelt(referenz.rekorder.kanal(Abgriffstelle::NachFader, k)),
        )
        .bitgleich
    });
    e.protokoll(
        "kanalzuege_bitgleich_zur_referenz",
        f64::from(u8::from(kanal_gleich)),
        "",
    );
    // Die Kanalfolge: Der Sentinel auf Kanal 1 hat links 997 Hz und rechts 1499 Hz — gleich
    // gemessen wie im Referenzlauf.
    let fs = fenster_s(RATE_HAUPT, 0.1, 0.2);
    let sentinel = |a: &Aufnahme| {
        let k = a.rekorder.kanal(Abgriffstelle::VorKanalfx, 0);
        (
            sinus_fit(&seite(k, 0)[fs.clone()], 997.0, f64::from(RATE_HAUPT)).0,
            sinus_fit(&seite(k, 1)[fs.clone()], 1499.0, f64::from(RATE_HAUPT)).0,
        )
    };
    let (ist_l, ist_r) = sentinel(&lauf);
    let (soll_l, soll_r) = sentinel(referenz);
    e.pruefe_gleich(
        "sentinel_links_997hz_amplitude_gleich_referenz",
        ist_l,
        soll_l,
        "",
    );
    e.pruefe_gleich(
        "sentinel_rechts_1499hz_amplitude_gleich_referenz",
        ist_r,
        soll_r,
        "",
    );
    e.pruefe_min(
        "sentinel_lebt",
        ist_l.min(ist_r),
        SENTINEL_LEBT_AMPLITUDE,
        "",
    );
    e.protokoll(
        "limiter_reduktion_max_befund",
        f64::from(lauf.reduktion_max),
        "",
    );
    e
}

#[test]
fn blockgroesse_pcm_haengt_nicht_vom_callbackzuschnitt_ab() {
    for n in KANALZAHLEN {
        let referenz = lauf_b(n, &Blockplan::fest(REFERENZ_BLOCK), 0);
        for plan in Blockplan::alle() {
            block_01(n, &plan, &referenz, Stoerung::Keine).erwarte_bestanden();
        }
    }
}

#[test]
fn blockgroesse_gegenprobe_eingriff_ein_frame_spaeter_macht_den_test_rot() {
    for n in [2, 16] {
        let referenz = lauf_b(n, &Blockplan::fest(REFERENZ_BLOCK), 0);
        for plan in [
            Blockplan::fest(480),
            Blockplan::wechselnd(),
            Blockplan::fest(1),
        ] {
            block_01(n, &plan, &referenz, Stoerung::EingriffEinFrameSpaeter)
                .erwarte_gefallen(&[M_B01_PCM]);
        }
    }
}

/// Notenzahl, Rampendauer und Echozeit — die Kennzahlen, an denen man sieht, was vom
/// Zuschnitt abhinge, wenn das PCM abwiche. Jeder Fall ist klein und hat ein eigenes Signal.
#[derive(Debug, PartialEq)]
struct Kennzahlen {
    /// Frames, an denen eine Kick beginnt (Sequenzer allein, 128 bpm, jeder zweite Schritt).
    kicks: Vec<usize>,
    /// Frames vom Eingriff bis die Fader-Rampe ihre halbe Strecke geschafft hat.
    rampe_halb_frames: usize,
    /// Abstand zwischen Klick und erstem Echo in Frames.
    echo_abstand_frames: usize,
}

fn kennzahlen(plan: &Blockplan) -> Kennzahlen {
    let rate = RATE_HAUPT;
    let aufbau = Aufbau::stereo(rate);
    let frames = frames_aus(rate, BLOCK01_S);

    // Notenzahl: Der Sequenzer allein.
    let mut setup = vec![kanaele_setzen(2)];
    for schritt in (0..16u8).step_by(2) {
        setup.push(SeqBefehl::Schritt(Stimme::Kick, schritt, true).an(Seqadresse::Global));
    }
    setup.push(SeqBefehl::GainDb(-6.0).an(Seqadresse::Global));
    setup.push(SeqBefehl::Bpm(128.0).an(Seqadresse::Global));
    setup.push(SeqBefehl::Start.an(Seqadresse::Global));
    let a = lauf_ohne_eingriffe(aufbau, setup, 2, plan, frames);
    let (l, _) = a.master();
    // Eine Kick klingt lange aus; ein fester Pegel als Schwelle sähe nur die erste. Die Hälfte
    // der Spitze ist erst wieder unterschritten, wenn der Kick wirklich vorbei ist.
    let kicks = ereignisse(&l, (0.5 * max_abs(&l)) as f32, 3_000);

    // Rampendauer: Fader von Kanal 1 auf -12 dB bei Frame 20 000, am Sentinel gemessen.
    let q = mit_pegel_b(rate, frames, Q01Seiten::NurLinks, -18.0);
    let mut s = Sitzung::neu(aufbau);
    s.befehle_anwenden(setup_kanaele(&[&q]));
    let eingriff = 20_000usize;
    let a = s.lauf(Lauf {
        frames,
        aktive_kanaele: 1,
        blockplan: plan,
        eingriffe: vec![Eingriff::neu(
            eingriff,
            "Fader auf -12 dB",
            vec![AudioBefehl::DeckGainDb(deck(0), -12.0)],
        )],
    });
    let vor = seite(a.rekorder.kanal(Abgriffstelle::VorKanalfx, 0), 0);
    let nach = seite(a.rekorder.kanal(Abgriffstelle::NachFader, 0), 0);
    let mitte = (1.0 + faktor_aus_dbfs(-12.0)) / 2.0;
    let rampe_halb_frames = (eingriff..frames)
        .find(|&n| vor[n].abs() > 0.05 && f64::from(nach[n] / vor[n]) <= mitte)
        .map_or(usize::MAX, |n| n - eingriff);

    // Echozeit: ein Klick, Echo 0,1 s mit Rückkopplung 0,5.
    let klick = Klick {
        frame: frames_aus(rate, 0.3),
        links: 0.5,
        rechts: -0.25,
    };
    let k = q02(rate, frames, &[klick]);
    let mut s = Sitzung::neu(aufbau);
    s.befehle_anwenden(setup_kanaele(&[&k]));
    let a = s.lauf(Lauf {
        frames,
        aktive_kanaele: 1,
        blockplan: plan,
        eingriffe: vec![Eingriff::neu(
            100,
            "Master-Echo an (0,1 s, Send 1,0)",
            vec![AudioBefehl::EffektSetzen {
                typ: Effekttyp::Echo,
                send: 1.0,
                zeit_s: 0.1,
                laenge: 0.5,
                daempfung: 0.0,
            }],
        )],
    });
    let (l, _) = a.master();
    let orte = ereignisse(&l, 0.02, 200);
    let echo_abstand_frames = orte
        .get(1)
        .zip(orte.first())
        .map_or(usize::MAX, |(e, k)| e - k);
    Kennzahlen {
        kicks,
        rampe_halb_frames,
        echo_abstand_frames,
    }
}

#[test]
fn blockgroesse_notenzahl_rampendauer_und_echozeit_sind_planunabhaengig() {
    let referenz = kennzahlen(&Blockplan::fest(REFERENZ_BLOCK));
    // Kontrolle der Kennzahlen selbst.
    assert_eq!(
        referenz.kicks.len(),
        5,
        "fünf Kicks in einer Sekunde bei 128 bpm: {referenz:?}"
    );
    assert!(
        referenz.rampe_halb_frames > 100 && referenz.rampe_halb_frames < 2_000,
        "Rampe: {referenz:?}"
    );
    assert!(
        referenz.echo_abstand_frames > 4_000 && referenz.echo_abstand_frames < 5_600,
        "Echo: {referenz:?}"
    );
    println!("CALLBACK Blockprobe Kennzahlen des Referenzplans: {referenz:?}");
    for plan in Blockplan::alle() {
        assert_eq!(kennzahlen(&plan), referenz, "Plan {}", plan.name());
    }
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Q05 — Summenspitzen unter und über 0 dBFS
// ═════════════════════════════════════════════════════════════════════════════════════

/// Das Material Q05 durch den Produktionsweg: Die Summe von vier korrelierten Kanälen erreicht
/// die bestellte Spitze (Toleranz ±2 %). Unter der Decke bleibt der Ausgang die verzögerte
/// Summe, darüber regelt die Masterstufe und hält die Decke. Protokolliert wird auch der
/// True-Peak — als Messung, nicht als Gate.
#[test]
fn messer_summenspitzen_am_produktionsweg_vor_und_nach_der_masterstufe() {
    let rate = RATE_HAUPT;
    let aufbau = Aufbau::stereo(rate);
    let frames = frames_aus(rate, 0.5);
    for ziel in [0.5f32, 0.8, 1.2, 2.0] {
        let q = q05(rate, frames, 4, ziel);
        let a = lauf_ohne_eingriffe(
            aufbau,
            setup_kanaele(&[&q, &q, &q, &q]),
            4,
            &Blockplan::fest(480),
            frames,
        );
        let (vl, vr) = beide(a.rekorder.summe(Abgriffstelle::VorMaster));
        let (ml, mr) = a.master();
        let f = frames_aus(rate, 0.2)..frames;
        let spitze_vor = max_abs(&vl[f.clone()]);
        let spitze_nach = max_abs(&ml[f.clone()]).max(max_abs(&mr[f.clone()]));
        let tp = true_peak(&ml[f.clone()], &mr[f]);
        println!(
            "CALLBACK Q05 Ziel {ziel}: Summe vor Master {spitze_vor:.4}, Ausgang {spitze_nach:.4}, \
             True-Peak {:.4}, Reduktion {:.4}",
            tp.true_peak[0], a.reduktion_max
        );
        // Das neutrale Deck geht am Isolator vorbei, die Summe ist die Quelle mal vier.
        assert!(
            (spitze_vor / f64::from(ziel) - 1.0).abs() < SPITZE_TOLERANZ,
            "Ziel {ziel}: Summe {spitze_vor}"
        );
        assert!(max_abs(&vr) > 0.0);
        if ziel < 0.85 {
            // Unter der Decke von −1 dBFS: nichts regelt, der Ausgang ist die verzögerte Summe.
            assert_eq!(a.reduktion_max, 0.0, "Ziel {ziel}");
            let mut e = Ergebnis::neu("CLIP-PRE", &format!("spitze_{ziel}"), &aufbau.kennung());
            kopf(&mut e, &a, &Blockplan::fest(480), 4);
            pruefe_ehrlichen_lauf(&mut e, &a);
            pruefe_ausgang_ist_verzoegerte_summe(&mut e, &a);
            e.erwarte_bestanden();
        } else {
            // Darüber regelt der Spitzenschutz und hält die Decke.
            assert!(
                a.reduktion_max > 0.0,
                "Ziel {ziel}: kein Eingriff der Masterstufe"
            );
            assert!(
                spitze_nach <= MASTER_DECKE + 1e-6,
                "Ziel {ziel}: Ausgang {spitze_nach}"
            );
        }
    }
}

/// Die Fixtures laufen am Produktionsweg, ohne etwas anderes als die Quelle zu sein: Ein
/// Einzelton aus Q04 klingt am Ausgang als derselbe Ton (Pegel innerhalb von 0,5 dB), und der
/// Sweep erreicht das Gerät unversehrt (kein NaN, Spitze unter der Decke). Hier steht nur,
/// dass das Material taugt.
#[test]
fn messer_einzelton_und_sweep_laufen_unversehrt_durch() {
    let rate = RATE_HAUPT;
    let aufbau = Aufbau::stereo(rate);
    let frames = frames_aus(rate, 0.6);
    for hz in [1_000.0, 10_000.0, 18_000.0] {
        let q = q04_ton(rate, frames, hz, -6.0);
        let a = lauf_ohne_eingriffe(
            aufbau,
            setup_kanaele(&[&q]),
            1,
            &Blockplan::fest(480),
            frames,
        );
        let (ml, _) = a.master();
        let f = frames_aus(rate, 0.3)..frames - aufbau.leitung();
        let (amp, _) = sinus_fit(&ml[f], hz, f64::from(rate));
        let db = verhaeltnis_db(amp, faktor_aus_dbfs(-6.0));
        println!("CALLBACK Q04 {hz} Hz: Ausgang gegen Quelle {db:+.3} dB");
        assert!(db.abs() < 0.5, "{hz} Hz: {db} dB");
        assert_eq!(a.nicht_endlich, 0);
    }
    let s = super::fixtures::q04_sweep(rate, frames, 20.0, 20_000.0, -6.0);
    let a = lauf_ohne_eingriffe(
        aufbau,
        setup_kanaele(&[&s]),
        1,
        &Blockplan::fest(480),
        frames,
    );
    assert_eq!(a.nicht_endlich, 0);
    assert!(max_abs(&a.master().0) < MASTER_DECKE);
}
