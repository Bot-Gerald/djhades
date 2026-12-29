//! | Fall | Weg | Was gehalten wird |
//! |---|---|---|
//! | Solo im Pult | PFL am Cue-Bus (Gerät 3/4), Insert-Echo und Send aktiv | der Cue trägt genau den Kanal hinter dem Insert, vor dem Fader — trocken einmal, das Insert-Echo, keinen Send-Rücklauf, keinen anderen Kanal; die Summe ist mit und ohne PFL bitgleich |
//! | Solo bei Fader 0 | dasselbe, Fader von Anfang an zu | der Cue bleibt bitgleich (vor dem Fader); die Summe verliert den Kanal samt Insert und Send, der andere Kanal bleibt bitgleich |
//! | Solo der Schnittspur | Bounce, beide Spuren mit aktiver Kette | Solo lässt die andere Spur samt Kette weg und hält die eigene Kette (kein trockener Zweitweg) |
//! | Mute ≠ Fader 0 | Schnittspur, auch eingefroren | Mute und Fader-Fuß machen eine Spur still; an einer eingefrorenen Spur bleibt der Fader-Fuß wirkungslos (der Pegel steckt im Stem), Mute nicht |
//!
//! Mute im Pult: Der Kanalzug des Pults hat keinen Mute-Schalter (kein Befehl, kein Bedienelement). Im Pult ist „Kanal still“ nur der Fader-Fuß
//! (`DeckGainDb −120`) — der ist in `fx.rs` gefahren. Mute getrennt von Fader 0 wird darum dort geprüft, wo es beide Schalter gibt: an der
//! Schnittspur.
//!
//! Pipeline-ID: `SUMME-CB-G6-TRANSPARENT-48000` (Pult, Sechskanalgerät) und der Bounce (Schnitt).

use std::path::{Path, PathBuf};

use super::abgriff::Abgriffstelle;
use super::ergebnis::Ergebnis;
use super::fixtures::{Fixture, Klick, q02};
use super::gemeinsam::{beide, kopf, neuer_fall, pruefe_ehrlichen_lauf};
use super::messung::{differenz, schlimmer};
use super::sitzung::{
    Aufbau, Aufnahme, Blockplan, Lauf, Sitzung, deck, deck_spielt, kanaele_setzen,
};
use super::vertrag::{RATE_HAUPT, SUM_MAX_FEHLER};
use crate::audio::Effekttyp;
use crate::commands::AudioBefehl;
use crate::schnitt::{Auftrag, Clip, Spur, rendere};
use crate::schnitt_kette::Kette;

// ═════════════════════════════════════════════════════════════════════════════════════
// Solo im Pult: PFL mit aktivem Insert und Send
// ═════════════════════════════════════════════════════════════════════════════════════

/// Kanal 1 klickt hier (0,1 s), Kanal 2 eine Viertelsekunde später.
const KLICK: [usize; 2] = [4_800, 16_800];
/// Höhen (links, rechts), Zweierbrüche: jede Rechnung in `f32` exakt.
const HOEHEN: [[f32; 2]; 2] = [[0.25, -0.125], [0.5, 0.25]];
/// Insert auf Kanal 1: Echo 0,125 s (6000 Frames), Anteil 0,5.
const INSERT: (f32, usize, f32) = (0.125, 6_000, 0.5);
/// Master-Echo 0,25 s (12 000 Frames), Rückkopplung 0.
const MASTER_ECHO: (f32, usize) = (0.25, 12_000);
/// Sends in den Master-Slot: Kanal 1 halb, Kanal 2 ganz.
const SENDS: [f32; 2] = [0.5, 1.0];
const LAUF_FRAMES: usize = 36_000;

fn quelle(k: usize) -> Fixture {
    q02(
        RATE_HAUPT,
        LAUF_FRAMES,
        &[Klick {
            frame: KLICK[k],
            links: HOEHEN[k][0],
            rechts: HOEHEN[k][1],
        }],
    )
}

/// Ein Pultlauf auf dem Sechskanalgerät: zwei Kanäle, Insert auf 1, Sends auf beide; Cue „nur Cue“ bei Pegel 1,0.
fn pult_lauf(pfl: bool, fader_zu: bool) -> Aufnahme {
    let aufbau = Aufbau::mit_bussen(RATE_HAUPT);
    let mut setup = vec![kanaele_setzen(2)];
    for k in 0..2 {
        setup.extend(deck_spielt(k, &quelle(k)));
    }
    setup.push(AudioBefehl::KanalEffektSetzen {
        deck: deck(0),
        typ: Effekttyp::Echo,
        anteil: INSERT.2,
        zeit_s: INSERT.0,
        laenge: 0.0,
        daempfung: 0.0,
        umgangen: false,
    });
    for (k, send) in SENDS.iter().enumerate() {
        setup.push(AudioBefehl::DeckSendGain(deck(k), *send));
    }
    setup.push(AudioBefehl::EffektSetzen {
        typ: Effekttyp::Echo,
        send: 1.0,
        zeit_s: MASTER_ECHO.0,
        laenge: 0.0,
        daempfung: 0.0,
    });
    setup.push(AudioBefehl::CueMix(0.0));
    setup.push(AudioBefehl::CuePegel(1.0));
    if pfl {
        setup.push(AudioBefehl::Pfl(deck(0), true));
    }
    if fader_zu {
        setup.push(AudioBefehl::DeckGainDb(deck(0), -120.0));
    }
    let mut s = Sitzung::neu(aufbau);
    s.befehle_anwenden(setup);
    let plan = Blockplan::fest(480);
    s.lauf(Lauf {
        frames: LAUF_FRAMES,
        aktive_kanaele: 2,
        blockplan: &plan,
        eingriffe: Vec::new(),
    })
}

/// Eine dünne Frameliste als zwei Spuren der Lauflänge.
fn spuren(ereignisse: &[(usize, [f32; 2])]) -> [Vec<f32>; 2] {
    let mut s = [vec![0.0f32; LAUF_FRAMES], vec![0.0f32; LAUF_FRAMES]];
    for (frame, wert) in ereignisse {
        for (spur, w) in s.iter_mut().zip(wert) {
            spur[*frame] += w;
        }
    }
    s
}

fn mal(a: [f32; 2], f: f32) -> [f32; 2] {
    [a[0] * f, a[1] * f]
}

/// Was der Cue tragen soll: Kanal 1 hinter dem Insert und vor dem Fader — der trockene Klick einmal, das Insert-Echo,
/// sonst nichts —, um die Leitung des Cue-Paars verzögert. `insert_im_cue = false` ist die falsche Erwartung „PFL vor
/// dem Insert“ (Kontrolle).
fn cue_erwartung(leitung: usize, insert_im_cue: bool) -> [Vec<f32>; 2] {
    let mut e = vec![(KLICK[0] + leitung, HOEHEN[0])];
    if insert_im_cue {
        e.push((KLICK[0] + INSERT.1 + leitung, mal(HOEHEN[0], INSERT.2)));
    }
    spuren(&e)
}

/// Was die Summe (`vor_master`) tragen soll: beide Kanäle trocken, Insert-Echo, Sends ins Master-Echo — Kanal 1 nur,
/// wenn sein Fader offen ist.
fn summe_erwartung(fader_zu: bool) -> [Vec<f32>; 2] {
    let mut e = Vec::new();
    if !fader_zu {
        let echo = mal(HOEHEN[0], INSERT.2);
        e.push((KLICK[0], HOEHEN[0]));
        e.push((KLICK[0] + INSERT.1, echo));
        e.push((KLICK[0] + MASTER_ECHO.1, mal(HOEHEN[0], SENDS[0])));
        e.push((KLICK[0] + INSERT.1 + MASTER_ECHO.1, mal(echo, SENDS[0])));
    }
    e.push((KLICK[1], HOEHEN[1]));
    e.push((KLICK[1] + MASTER_ECHO.1, mal(HOEHEN[1], SENDS[1])));
    spuren(&e)
}

const M_CUE: &str = "cue_paar_gegen_kanal_1_hinter_insert_vor_fader_max_fehler";
const M_SUMME: &str = "summe_gegen_erwartung_max_fehler";

fn vergleiche(e: &mut Ergebnis, name: &str, ist: &(Vec<f32>, Vec<f32>), soll: &[Vec<f32>; 2]) {
    let dl = differenz(&ist.0, &soll[0]);
    let dr = differenz(&ist.1, &soll[1]);
    e.pruefe_max(
        name,
        schlimmer(dl.max_fehler, dr.max_fehler),
        SUM_MAX_FEHLER,
        "",
    );
    e.protokoll(
        &format!("{name}_bitgleich"),
        f64::from(u8::from(dl.bitgleich && dr.bitgleich)),
        "",
    );
}

/// Ein Solo-Fall im Pult. `stoerung` schleust einen Fehler ein, den das Orakel nicht kennt (Kontrolle).
fn solo_pult(fader_zu: bool, stoerung: PultStoerung) -> Ergebnis {
    let aufbau = Aufbau::mit_bussen(RATE_HAUPT);
    let mut e = neuer_fall(
        "Effektprobe",
        &format!(
            "solo_pfl_insert_send_{}_{stoerung:?}",
            if fader_zu { "fader_zu" } else { "fader_offen" }
        ),
        aufbau,
    );
    for k in 0..2 {
        let q = quelle(k);
        e.quelle(&q.name, &q.hash_hex());
    }
    e.ereignis(
        0,
        "Setup: Kanal 1 Insert-Echo 0,125 s / 0,5 und Send 0,5; Kanal 2 Send 1,0; Master-Echo 0,25 s; PFL auf Kanal 1; Cue-Mix 0, Cue-Pegel 1",
    );
    let a = pult_lauf(true, fader_zu);
    let ohne_pfl = pult_lauf(false, fader_zu);
    let plan = Blockplan::fest(480);
    kopf(&mut e, &a, &plan, 2);
    pruefe_ehrlichen_lauf(&mut e, &a);
    let leitung = aufbau.leitung();
    e.protokoll("leitung_cue_frames", leitung as f64, "Frames");

    // 1. Der Cue: Kanal 1 hinter dem Insert, vor dem Fader — sonst nichts.
    let mut cue = a.cue();
    if stoerung == PultStoerung::DoppelterTrockenwegImCue {
        cue.0[KLICK[0] + leitung] += HOEHEN[0][0];
        cue.1[KLICK[0] + leitung] += HOEHEN[0][1];
    }
    let insert_im_cue = stoerung != PultStoerung::ErwartungPflVorDemInsert;
    vergleiche(&mut e, M_CUE, &cue, &cue_erwartung(leitung, insert_im_cue));
    // 2. Die Summe: was sie ohne PFL trüge — und ohne PFL ist sie bitgleich.
    vergleiche(
        &mut e,
        M_SUMME,
        &beide(a.rekorder.summe(Abgriffstelle::VorMaster)),
        &summe_erwartung(fader_zu),
    );
    let (ml, mr) = a.master();
    let (ol, or) = ohne_pfl.master();
    e.pruefe_wahr(
        "master_paar_mit_pfl_gleich_ohne_pfl_bitgleich",
        differenz(&ml, &ol).bitgleich && differenz(&mr, &or).bitgleich,
        "Gerätekanal 1/2 mit und ohne PFL, Insert und Send aktiv",
    );
    let (k2, k2_ohne) = (
        beide(a.rekorder.kanal(Abgriffstelle::NachFader, 1)),
        beide(ohne_pfl.rekorder.kanal(Abgriffstelle::NachFader, 1)),
    );
    e.pruefe_wahr(
        "kanal_2_mit_pfl_auf_kanal_1_unveraendert_bitgleich",
        differenz(&k2.0, &k2_ohne.0).bitgleich && differenz(&k2.1, &k2_ohne.1).bitgleich,
        "nach_fader Kanal 2",
    );
    e
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PultStoerung {
    Keine,
    /// Der Cue trägt den trockenen Klick ein zweites Mal.
    DoppelterTrockenwegImCue,
    /// Das Orakel erwartet PFL vor dem Insert (ohne Insert-Echo im Cue).
    ErwartungPflVorDemInsert,
}

/// Solo im Pult = PFL mit aktivem Insert und Send: Der Cue hört Kanal 1 hinter seinem Insert (Echo dabei), vor dem
/// Fader, ohne Send-Rücklauf und ohne Kanal 2; die Summe ist dieselbe wie ohne PFL.
#[test]
fn effekt_solo_pfl_hoert_den_kanal_hinter_dem_insert_ohne_send_und_ohne_andere() {
    solo_pult(false, PultStoerung::Keine).erwarte_bestanden();
}

/// Solo bei Fader 0: PFL greift vor dem Fader — der Cue bleibt, die Summe verliert Kanal 1 samt Insert-Echo und
/// beiden Send-Fahnen, Kanal 2 bleibt.
#[test]
fn effekt_solo_pfl_bei_fader_0_bleibt_im_cue_und_fehlt_in_der_summe() {
    solo_pult(true, PultStoerung::Keine).erwarte_bestanden();
}

/// Kontrollen: ein doppelter Trockenweg im Cue und die falsche Erwartung „PFL vor dem Insert“ machen den Cue rot.
#[test]
fn effekt_gegenproben_doppelter_trockenweg_und_pfl_vor_dem_insert_machen_den_cue_rot() {
    solo_pult(false, PultStoerung::DoppelterTrockenwegImCue).erwarte_gefallen(&[M_CUE]);
    solo_pult(false, PultStoerung::ErwartungPflVorDemInsert).erwarte_gefallen(&[M_CUE]);
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Schnittspur: Solo im FX-Weg (aktive Kette) und Mute getrennt vom Fader-Fuß
// ═════════════════════════════════════════════════════════════════════════════════════

const SCHNITT_FRAMES: usize = 48_000;
/// Bei 120 BPM ist ein Takt 2 s: eine Sekunde ist ein halber Takt.
const SCHNITT_TAKTE: f64 = 0.5;
/// Aktive Kette: Mitte +3 dB, Höhen zurück (keine neutrale — sonst würde sie umgangen).
const KETTE_A: [f32; 3] = [0.5, 0.75, 0.4];
const KETTE_B: [f32; 3] = [0.0, 0.5, 0.75];

fn kette(baender: [f32; 3]) -> Kette {
    Kette {
        baender,
        ..Kette::default()
    }
}

/// Schreibt eine Klick-WAV (32-Bit-Float, der Schreiber des Projekts) mit einem Klick auf `frame`.
fn klick_wav(ordner: &Path, name: &str, frame: usize, hoehe: [f32; 2]) -> PathBuf {
    let pfad = ordner.join(name);
    let mut pcm = vec![0.0f32; SCHNITT_FRAMES * 2];
    pcm[frame * 2] = hoehe[0];
    pcm[frame * 2 + 1] = hoehe[1];
    let mut w = crate::aufnahme::WavSchreiber::neu(&pfad, RATE_HAUPT, 2).expect("WAV anlegen");
    w.schreibe(&pcm).expect("WAV schreiben");
    w.sichere().expect("WAV sichern");
    pfad
}

fn clip(pfad: PathBuf, spur: usize) -> Clip {
    Clip {
        pfad,
        start_takt: 0.0,
        laenge_takte: SCHNITT_TAKTE,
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

fn bounce(clips: Vec<Clip>, spuren: Vec<Spur>) -> Vec<f32> {
    rendere(&Auftrag {
        tempo: 120.0,
        abtastrate: RATE_HAUPT,
        clips,
        spuren,
        master_db: 0.0,
    })
    .expect("Bounce")
    .pcm
}

fn gleich(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
}

fn groesster_fehler(a: &[f32], b: &[f32]) -> f32 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f32::max)
}

/// Solo der Schnittspur im FX-Weg: Zwei Spuren mit aktiver Kette, B auf Solo. Der Bounce ist bitgleich dem
/// Bounce mit B allein (A samt Kette weg, B nicht doppelt) — und nicht dem Bounce von B mit neutraler Kette: Solo
/// hält die Kette der Solo-Spur. Kontrolle im Test: Das Maß sieht A, wenn Solo fehlt.
#[test]
fn effekt_solo_der_schnittspur_haelt_die_eigene_kette_und_nimmt_die_andere_ganz_weg() {
    let ordner = crate::testordner::Testordner::neu("solo");
    let a = klick_wav(&ordner, "a.wav", 12_000, [0.25, -0.125]);
    let b = klick_wav(&ordner, "b.wav", 24_000, [0.5, 0.25]);
    let spur_a = Spur {
        kette: kette(KETTE_A),
        ..Spur::default()
    };
    let spur_b = Spur {
        kette: kette(KETTE_B),
        ..Spur::default()
    };
    let solo_b = Spur {
        solo: true,
        ..spur_b
    };
    let beide_clips = vec![clip(a.clone(), 0), clip(b.clone(), 1)];
    let ist = bounce(beide_clips.clone(), vec![spur_a, solo_b]);
    let nur_b = bounce(vec![clip(b.clone(), 1)], vec![spur_a, spur_b]);
    let b_neutral = bounce(vec![clip(b.clone(), 1)], vec![spur_a, Spur::default()]);
    let ohne_solo = bounce(beide_clips, vec![spur_a, spur_b]);
    println!(
        "SCHNITT SOLO: gegen B allein {:.3e}, gegen B neutral {:.3e}, ohne Solo gegen B allein {:.3e}",
        groesster_fehler(&ist, &nur_b),
        groesster_fehler(&ist, &b_neutral),
        groesster_fehler(&ohne_solo, &nur_b)
    );
    assert!(
        gleich(&ist, &nur_b),
        "Solo B ist nicht bitgleich B allein mit Kette"
    );
    assert!(
        groesster_fehler(&ist, &b_neutral) > 1e-3,
        "Solo hat die Kette der Solo-Spur nicht gehalten"
    );
    // Kontrolle: ohne Solo klingt A mit — das Maß sieht den Unterschied.
    assert!(
        groesster_fehler(&ohne_solo, &nur_b) > 1e-3,
        "das Maß sieht die andere Spur nicht"
    );
}

/// Mute getrennt vom Fader-Fuß: An einer gewöhnlichen Spur machen beide sie still (bitgleich „ohne die Spur“). An
/// einer eingefrorenen Spur trennen sie sich: Der Fader-Fuß (−60 dB) wirkt nicht — der Pegel steckt im Stem —,
/// Mute schon. Der Stem ist der Bounce der Spur mit ihrer Kette.
#[test]
fn effekt_mute_und_fader_fuss_sind_getrennte_schalter() {
    let ordner = crate::testordner::Testordner::neu("mute");
    let a = klick_wav(&ordner, "a.wav", 12_000, [0.25, -0.125]);
    let b = klick_wav(&ordner, "b.wav", 24_000, [0.5, 0.25]);
    let spur_a = Spur {
        kette: kette(KETTE_A),
        ..Spur::default()
    };
    let spur_b = Spur::default();
    let clips = vec![clip(a.clone(), 0), clip(b.clone(), 1)];
    let ohne_a = bounce(vec![clip(b.clone(), 1)], vec![spur_a, spur_b]);
    let mit_a = bounce(clips.clone(), vec![spur_a, spur_b]);
    let stumm = bounce(
        clips.clone(),
        vec![
            Spur {
                stumm: true,
                ..spur_a
            },
            spur_b,
        ],
    );
    let fuss = bounce(
        clips.clone(),
        vec![
            Spur {
                db: -60.0,
                ..spur_a
            },
            spur_b,
        ],
    );
    assert!(
        groesster_fehler(&mit_a, &ohne_a) > 1e-3,
        "A klingt im Bounce"
    );
    assert!(gleich(&stumm, &ohne_a), "Mute lässt A nicht ganz weg");
    assert!(
        gleich(&fuss, &ohne_a),
        "der Fader-Fuß lässt A nicht ganz weg"
    );

    // Eingefroren: der Stem von A (Bounce der Spur mit ihrer Kette), gespielt auf der eingefrorenen Spur.
    let stem = bounce(vec![clip(a, 0)], vec![spur_a]);
    let stem_pfad = ordner.join("a-stem.wav");
    {
        let mut w =
            crate::aufnahme::WavSchreiber::neu(&stem_pfad, RATE_HAUPT, 2).expect("Stem anlegen");
        w.schreibe(&stem).expect("Stem schreiben");
        w.sichere().expect("Stem sichern");
    }
    let eingefroren = Spur {
        eingefroren: true,
        ..spur_a
    };
    let gefroren_clips = vec![clip(stem_pfad, 0), clip(b, 1)];
    let gefroren_fuss = bounce(
        gefroren_clips.clone(),
        vec![
            Spur {
                db: -60.0,
                ..eingefroren
            },
            spur_b,
        ],
    );
    let gefroren_stumm = bounce(
        gefroren_clips,
        vec![
            Spur {
                stumm: true,
                ..eingefroren
            },
            spur_b,
        ],
    );
    println!(
        "SCHNITT MUTE: eingefroren mit Fader-Fuß gegen ohne A {:.3e}, gegen mit A {:.3e}; eingefroren stumm gegen ohne A {:.3e}",
        groesster_fehler(&gefroren_fuss, &ohne_a),
        groesster_fehler(&gefroren_fuss, &mit_a),
        groesster_fehler(&gefroren_stumm, &ohne_a)
    );
    assert!(
        groesster_fehler(&gefroren_fuss, &ohne_a) > 1e-3,
        "der Fader-Fuß macht eine eingefrorene Spur still — er sollte nicht wirken"
    );
    assert!(
        gleich(&gefroren_stumm, &ohne_a),
        "Mute macht die eingefrorene Spur nicht still"
    );
}
