//! Insert und Send am Produktionsweg — nur Tests.
//!
//! Der Aufbau. Vier Kanäle, jeder bekommt einen Klick auf seinem eigenen Frame (alle 0,5 s),
//! mit dyadischen Höhen, damit jede Rechnung in `f32` exakt ist: Echozeiten sind ganze Frames
//! (0,125 s = 6000, 0,0625 s = 3000, 0,25 s = 12000 bei 48 kHz), Rückkopplung null (oder ein halb),
//! Anteile Zweierbrüche. Die Erwartung ist deshalb eine dünne Frameliste („auf Frame x steht y“),
//! und alles andere ist exakt null — ein doppelter Trocken-Pfad, ein verschobenes Echo, eine
//! unerwartete Fahne fallen sofort auf.
//!
//! | Kanal | Insert (im Kanalzug, vor dem Fader) | Send in den Master-Slot (nach Fader und Crossfader) |
//! |---|---|---|
//! | 1 | Echo 0,125 s, Anteil 0,5 | 0 |
//! | 2 | — | 0,5 |
//! | 3 | Echo 0,0625 s, Anteil 0,25 | 1,0 |
//! | 4 | — (Kontrolle) | 0 |
//!
//! Master-Slot: Echo 0,25 s, Rückkopplung 0, Send 1,0.

use super::abgriff::Abgriffstelle;
use super::ergebnis::Ergebnis;
use super::fixtures::{Fixture, Klick, q02, q04_ton};
use super::gemeinsam::{
    beide, frames_aus, groesster_schritt, kopf, neuer_fall, pruefe_ehrlichen_lauf,
};
use super::messung::{differenz, schlimmer, summe_f32};
use super::sitzung::{
    Aufbau, Aufnahme, Blockplan, Eingriff, Lauf, Sitzung, deck, deck_spielt, kanaele_setzen,
};
use super::vertrag::{RATE_HAUPT, SUM_MAX_FEHLER};
use crate::audio::Effekttyp;
use crate::commands::AudioBefehl;
use crate::server::XfadeSeite;

const KANAELE: usize = 4;
/// Der Frame des ersten Klicks: 0,1 s — Fader und Hülle sind eingeschwungen.
const KLICK_0: usize = 4_800;
/// Abstand der Klicks: 0,5 s, mehr als jede Fahne dauert (12 000 + 3 000 Frames).
const KLICK_ABSTAND: usize = 24_000;
/// Länge des Laufs: 1,75 s.
const LAUF_FRAMES: usize = 84_000;
/// Höhen der Klicks (links, rechts) — Zweierbrüche, verschieden je Kanal und je Seite.
const HOEHEN: [[f32; 2]; KANAELE] = [
    [0.25, -0.125],
    [0.375, 0.1875],
    [0.125, 0.0625],
    [0.5, -0.25],
];
/// Insert auf Kanal 1: Zeit in Sekunden und Frames, Anteil.
const INSERT_0: (f32, usize, f32) = (0.125, 6_000, 0.5);
/// Insert auf Kanal 3.
const INSERT_2: (f32, usize, f32) = (0.0625, 3_000, 0.25);
/// Master-Echo: Zeit in Sekunden und Frames.
const MASTER_ECHO: (f32, usize) = (0.25, 12_000);
/// Kanal-Sends in den Master-Slot.
const SENDS: [f32; KANAELE] = [0.0, 0.5, 1.0, 0.0];

fn klick(k: usize) -> usize {
    KLICK_0 + k * KLICK_ABSTAND
}

/// Q02 mit dem einen Klick von Kanal `k`.
fn quelle(k: usize) -> Fixture {
    q02(
        RATE_HAUPT,
        LAUF_FRAMES,
        &[Klick {
            frame: klick(k),
            links: HOEHEN[k][0],
            rechts: HOEHEN[k][1],
        }],
    )
}

/// Alles `false` ist das Grundszenario.
#[derive(Debug, Clone, Default)]
struct Szenario {
    name: &'static str,
    /// Die Insert-Slots sind umgangen (Anteil und Zeit stehen weiter).
    insert_umgangen: bool,
    /// Kanal von Anfang an mit Fader ganz zu (mute).
    stumm: [bool; KANAELE],
    /// Fader ganz zu, 100 Frames nach dem Klick — bevor das Insert-Echo ankommt.
    fader_zu_nach_klick: [bool; KANAELE],
    /// Stopp des Decks 100 Frames nach dem Klick (der Track bleibt geladen).
    stop_nach_klick: [bool; KANAELE],
    /// Crossfader ganz nach links: Kanal 2 liegt auf B und ist damit weg.
    crossfader_links: bool,
}

/// Ein erwartetes Ereignis: auf `frame` steht `wert` (links, rechts).
#[derive(Debug, Clone, Copy)]
struct Ereignis {
    frame: usize,
    wert: [f32; 2],
}

/// Eine dünne Frameliste als zwei Spuren der Lauflänge.
fn spuren(ereignisse: &[Ereignis]) -> [Vec<f32>; 2] {
    let mut s = [vec![0.0f32; LAUF_FRAMES], vec![0.0f32; LAUF_FRAMES]];
    for e in ereignisse {
        for (seite, wert) in e.wert.iter().enumerate() {
            assert_eq!(
                s[seite][e.frame], 0.0,
                "zwei Ereignisse auf Frame {}",
                e.frame
            );
            s[seite][e.frame] = *wert;
        }
    }
    s
}

fn mal(a: [f32; 2], faktor: f32) -> [f32; 2] {
    [a[0] * faktor, a[1] * faktor]
}

/// Was das Orakel für `vor_master` und je Kanal für `nach_fader` erwartet — aus den benannten
/// Regeln, nicht aus einem Lauf: trocken einmal; Insert-Echo hinter dem Insert und vor dem Fader;
/// Fader und Crossfader multiplizieren; der Send nimmt das Signal hinter beiden und füttert das
/// Master-Echo, das seine Fahne `MASTER_ECHO` Frames später legt.
///
/// `nur` beschränkt auf einen Kanal (der isolierte Referenzlauf).
fn erwartung(s: &Szenario, nur: Option<usize>) -> (Vec<Vec<Ereignis>>, Vec<Ereignis>) {
    let mut je_kanal: Vec<Vec<Ereignis>> = vec![Vec::new(); KANAELE];
    let mut master: Vec<Ereignis> = Vec::new();
    for k in 0..KANAELE {
        if nur.is_some_and(|n| n != k) {
            continue;
        }
        // Fader beim Klick und am Ausgang des Inserts (später): ganz zu, wenn gemutet; nach dem Klick
        // zugezogen gilt nur für das spätere Echo.
        let fader_klick = if s.stumm[k] { 0.0f32 } else { 1.0 };
        let fader_spaeter = if s.stumm[k] || s.fader_zu_nach_klick[k] {
            0.0f32
        } else {
            1.0
        };
        // Kanal 2 liegt auf B: Mit dem Crossfader ganz links ist er weg.
        let x = if s.crossfader_links && k == 1 {
            0.0f32
        } else {
            1.0
        };
        let trocken = mal(mal(HOEHEN[k], fader_klick), x);
        je_kanal[k].push(Ereignis {
            frame: klick(k),
            wert: trocken,
        });
        master.push(Ereignis {
            frame: klick(k),
            wert: trocken,
        });
        // Der Send: Summand mal Kanal-Send, mal Master-Send 1,0 — das Echo kommt `MASTER_ECHO.1` später.
        let send = SENDS[k];
        if send > 0.0 {
            master.push(Ereignis {
                frame: klick(k) + MASTER_ECHO.1,
                wert: mal(trocken, send),
            });
        }
        // Der Insert: Echo hinter dem Insert, danach Fader und Crossfader.
        let insert = match k {
            0 => Some(INSERT_0),
            2 => Some(INSERT_2),
            _ => None,
        };
        if let (Some((_, frames, anteil)), false) = (insert, s.insert_umgangen) {
            let echo_frame = klick(k) + frames;
            let echo = mal(mal(mal(HOEHEN[k], anteil), fader_spaeter), x);
            je_kanal[k].push(Ereignis {
                frame: echo_frame,
                wert: echo,
            });
            master.push(Ereignis {
                frame: echo_frame,
                wert: echo,
            });
            // Und der Send nimmt auch das Insert-Echo (post-Insert, post-Fader, post-Crossfader).
            if send > 0.0 {
                master.push(Ereignis {
                    frame: echo_frame + MASTER_ECHO.1,
                    wert: mal(echo, send),
                });
            }
        }
    }
    (je_kanal, master)
}

/// Die Befehle, die FX und Sends einstellen — für alle Kanäle, auch für die, die in einem isolierten
/// Lauf nicht spielen.
fn einstellung(s: &Szenario) -> Vec<AudioBefehl> {
    let mut b = Vec::new();
    for (k, (zeit, _, anteil)) in [(0usize, INSERT_0), (2, INSERT_2)] {
        b.push(AudioBefehl::KanalEffektSetzen {
            deck: deck(k),
            typ: Effekttyp::Echo,
            anteil,
            zeit_s: zeit,
            laenge: 0.0,
            daempfung: 0.0,
            umgangen: s.insert_umgangen,
        });
    }
    for (k, send) in SENDS.iter().enumerate() {
        b.push(AudioBefehl::DeckSendGain(deck(k), *send));
    }
    b.push(AudioBefehl::EffektSetzen {
        typ: Effekttyp::Echo,
        send: 1.0,
        zeit_s: MASTER_ECHO.0,
        laenge: 0.0,
        daempfung: 0.0,
    });
    for k in 0..KANAELE {
        if s.stumm[k] {
            b.push(AudioBefehl::DeckGainDb(deck(k), -120.0));
        }
    }
    if s.crossfader_links {
        b.push(AudioBefehl::Crossfader { a: 1.0, b: 0.0 });
    }
    b
}

fn eingriffe(s: &Szenario) -> Vec<Eingriff> {
    let mut e = Vec::new();
    for k in 0..KANAELE {
        if s.fader_zu_nach_klick[k] {
            e.push(Eingriff::neu(
                klick(k) + 100,
                &format!("Kanal {}: Fader ganz zu", k + 1),
                vec![AudioBefehl::DeckGainDb(deck(k), -120.0)],
            ));
        }
        if s.stop_nach_klick[k] {
            e.push(Eingriff::neu(
                klick(k) + 100,
                &format!("Kanal {}: Stopp", k + 1),
                vec![AudioBefehl::DeckStop(deck(k))],
            ));
        }
    }
    e.sort_by_key(|x| x.frame);
    e
}

/// Ein Lauf des Szenarios; `nur` lädt und spielt nur diesen Kanal (die anderen sind eingestellt, aber
/// leer).
fn lauf(s: &Szenario, nur: Option<usize>) -> Aufnahme {
    let aufbau = Aufbau::stereo(RATE_HAUPT);
    let mut setup = vec![kanaele_setzen(KANAELE)];
    for k in 0..KANAELE {
        if nur.is_none_or(|n| n == k) {
            setup.extend(deck_spielt(k, &quelle(k)));
        }
    }
    // Die Seiten: Kanal 1 auf A, Kanal 2 auf B, der Rest durch (die Vorgabe des frischen Mixers).
    setup.push(AudioBefehl::XfadeSeite(deck(0), XfadeSeite::A));
    setup.push(AudioBefehl::XfadeSeite(deck(1), XfadeSeite::B));
    setup.extend(einstellung(s));
    let mut sitzung = Sitzung::neu(aufbau);
    sitzung.befehle_anwenden(setup);
    let plan = Blockplan::fest(480);
    sitzung.lauf(Lauf {
        frames: LAUF_FRAMES,
        aktive_kanaele: KANAELE,
        blockplan: &plan,
        eingriffe: eingriffe(s),
    })
}

const M_VOR_MASTER: &str = "vor_master_gegen_erwartung_max_fehler";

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

/// Ein Szenario am Produktionsweg gegen die Erwartung — am Summenabgriff, an jedem Kanalabgriff, und
/// die Summe isolierter Läufe gegen den gemeinsamen.
fn fall(s: &Szenario) -> Ergebnis {
    let aufbau = Aufbau::stereo(RATE_HAUPT);
    let mut e = neuer_fall("Effektprobe", s.name, aufbau);
    for k in 0..KANAELE {
        let q = quelle(k);
        e.quelle(&q.name, &q.hash_hex());
    }
    let a = lauf(s, None);
    let plan = Blockplan::fest(480);
    kopf(&mut e, &a, &plan, KANAELE);
    pruefe_ehrlichen_lauf(&mut e, &a);
    e.pruefe_gleich("limiter_reduktion_max", f64::from(a.reduktion_max), 0.0, "");

    let (je_kanal, master) = erwartung(s, None);
    // 1. Am Summenabgriff: genau die erwarteten Ereignisse, sonst nichts.
    vergleiche(
        &mut e,
        M_VOR_MASTER,
        &beide(a.rekorder.summe(Abgriffstelle::VorMaster)),
        &spuren(&master),
    );
    // 2. Je Kanal hinter Insert, Fader und Crossfader.
    for (k, ereignisse) in je_kanal.iter().enumerate().take(KANAELE) {
        vergleiche(
            &mut e,
            &format!("nach_fader_kanal_{}_gegen_erwartung_max_fehler", k + 1),
            &beide(a.rekorder.kanal(Abgriffstelle::NachFader, k)),
            &spuren(ereignisse),
        );
    }
    // 3. Isolierte Kanalreferenzen: Jeder Kanal allein, mit denselben FX, summiert sich zum
    //    gemeinsamen Lauf — und die Kanalzüge davor sind bitgleich (andere Kanäle unverändert).
    let isoliert: Vec<Aufnahme> = (0..KANAELE).map(|k| lauf(s, Some(k))).collect();
    let (l, r): (Vec<Vec<f32>>, Vec<Vec<f32>>) = isoliert
        .iter()
        .map(|i| beide(i.rekorder.summe(Abgriffstelle::VorMaster)))
        .unzip();
    let summe_l = summe_f32(&l.iter().map(Vec::as_slice).collect::<Vec<_>>());
    let summe_r = summe_f32(&r.iter().map(Vec::as_slice).collect::<Vec<_>>());
    vergleiche(
        &mut e,
        "isolierte_summe_gegen_gemeinsamen_lauf_max_fehler",
        &beide(a.rekorder.summe(Abgriffstelle::VorMaster)),
        &[summe_l, summe_r],
    );
    let mut unveraendert = true;
    for (k, iso) in isoliert.iter().enumerate() {
        for stelle in [Abgriffstelle::VorKanalfx, Abgriffstelle::NachFader] {
            let (gl, gr) = beide(a.rekorder.kanal(stelle, k));
            let (il, ir) = beide(iso.rekorder.kanal(stelle, k));
            unveraendert &= differenz(&gl, &il).bitgleich && differenz(&gr, &ir).bitgleich;
        }
    }
    e.pruefe_wahr(
        "kanalzuege_im_gemeinsamen_lauf_bitgleich_dem_isolierten_lauf",
        unveraendert,
        "vor_kanalfx und nach_fader jedes Kanals, gemeinsam gegen allein",
    );
    e
}

#[test]
fn effekt_einzelimpuls_je_kanal_insert_und_send_getrennt_und_zusammen() {
    fall(&Szenario {
        name: "grundszenario",
        ..Szenario::default()
    })
    .erwarte_bestanden();
}

/// Bypass: Die Insert-Slots sind umgangen, Anteil und Zeit stehen weiter.
#[test]
fn effekt_bypass_laesst_keinen_insert_klang_durch() {
    fall(&Szenario {
        name: "insert_umgangen",
        insert_umgangen: true,
        ..Szenario::default()
    })
    .erwarte_bestanden();
}

/// Stop: Das Deck stoppt 100 Frames nach dem Klick (der Track bleibt geladen). Die Fahnen —
/// Insert und Master-Slot — laufen aus, als wäre nichts: Der Stopp schneidet keinen Tail.
#[test]
fn effekt_stop_laesst_die_fahnen_ausklingen() {
    fall(&Szenario {
        name: "stop_nach_klick",
        stop_nach_klick: [true, true, true, false],
        ..Szenario::default()
    })
    .erwarte_bestanden();
}

/// Mute / Fader 0 von Anfang an: Der gemutete Kanal trägt nichts bei — weder trocken noch ins
/// Insert-Echo noch in den Send (post-Fader). Die anderen Kanäle bleiben bitgleich.
#[test]
fn effekt_mute_nimmt_den_kanal_aus_summe_insert_und_send() {
    fall(&Szenario {
        name: "mute_kanal_1_2_3",
        stumm: [true, true, true, false],
        ..Szenario::default()
    })
    .erwarte_bestanden();
}

/// Fader 0 nach dem Klick: Der Fader macht zu, bevor die Fahnen ankommen. Das Insert-Echo
/// (vor dem Fader erzeugt, hinter ihm ausgegeben) verstummt mit dem Fader; die Fahne im
/// Master-Slot, die schon läuft, bleibt — „Echo-Out“ funktioniert am Master, nicht im Kanal.
#[test]
fn effekt_fader_zu_nach_dem_klick_schneidet_den_insert_aber_nicht_die_master_fahne() {
    fall(&Szenario {
        name: "fader_zu_nach_klick",
        fader_zu_nach_klick: [true, true, false, false],
        ..Szenario::default()
    })
    .erwarte_bestanden();
}

/// Post-Crossfader: Der Crossfader ganz links nimmt Kanal 2 (auf B) aus der Summe und aus dem
/// Send — der Send greift hinter dem Crossfader ab. Kanal 1 (auf A) bleibt.
#[test]
fn effekt_crossfader_weg_nimmt_den_kanal_auch_aus_dem_send() {
    fall(&Szenario {
        name: "crossfader_links",
        crossfader_links: true,
        ..Szenario::default()
    })
    .erwarte_bestanden();
}

/// Kontrollen, jede an einem eingeschleusten Fehler, den das Orakel nicht kennt:
///
/// 1. ein doppelter Trocken-Pfad — die Summe trägt den Klick von Kanal 2 ein zweites Mal;
/// 2. ein verschobenes Echo — das Master-Echo von Kanal 2 liegt einen Frame später;
/// 3. eine Fahne, die niemand bestellt hat — ein kleiner Rest hinter dem letzten Ereignis.
#[test]
fn effekt_gegenproben_doppelter_dry_pfad_verschobenes_echo_und_fremde_fahne_machen_den_test_rot() {
    let s = Szenario {
        name: "Kontrolle",
        ..Szenario::default()
    };
    let aufbau = Aufbau::stereo(RATE_HAUPT);
    let a = lauf(&s, None);
    let (_, master) = erwartung(&s, None);
    let soll = spuren(&master);
    let plan = Blockplan::fest(480);
    let (vl, vr) = beide(a.rekorder.summe(Abgriffstelle::VorMaster));

    let fall_mit = |name: &str, aendere: &dyn Fn(&mut Vec<f32>, &mut Vec<f32>)| {
        let (mut l, mut r) = (vl.clone(), vr.clone());
        aendere(&mut l, &mut r);
        let mut e = neuer_fall("Effektprobe", name, aufbau);
        kopf(&mut e, &a, &plan, KANAELE);
        vergleiche(&mut e, M_VOR_MASTER, &(l, r), &soll);
        e.erwarte_gefallen(&[M_VOR_MASTER]);
    };
    let k2 = klick(1);
    fall_mit("doppelter_dry_pfad", &|l, r| {
        l[k2] += HOEHEN[1][0];
        r[k2] += HOEHEN[1][1];
    });
    let echo2 = klick(1) + MASTER_ECHO.1;
    fall_mit("verschobenes_echo", &|l, r| {
        l[echo2 + 1] = l[echo2];
        l[echo2] = 0.0;
        r[echo2 + 1] = r[echo2];
        r[echo2] = 0.0;
    });
    fall_mit("fremde_fahne", &|l, _| l[LAUF_FRAMES - 1] = 1e-4);
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Rückkopplung: der definierte Tail eines Echos
// ═════════════════════════════════════════════════════════════════════════════════════

/// Insert-Echo mit Rückkopplung ½ ohne Dämpfung: Die Wiederholungen liegen auf `k · 6000` Frames und
/// haben die Höhe `Anteil · A · ½^(k−1)` — exakt, weil alles Zweierbrüche sind. Danach ist null.
#[test]
fn effekt_die_rueckkopplung_legt_eine_geometrische_fahne_ohne_rest() {
    let aufbau = Aufbau::stereo(RATE_HAUPT);
    let mut e = neuer_fall("Effektprobe", "insert_rueckkopplung_halb", aufbau);
    let frames = klick(0) + 6 * INSERT_0.1 + 3_000;
    let q = q02(
        RATE_HAUPT,
        frames,
        &[Klick {
            frame: klick(0),
            links: HOEHEN[0][0],
            rechts: HOEHEN[0][1],
        }],
    );
    e.quelle(&q.name, &q.hash_hex());
    let mut setup = vec![kanaele_setzen(1)];
    setup.extend(deck_spielt(0, &q));
    setup.push(AudioBefehl::KanalEffektSetzen {
        deck: deck(0),
        typ: Effekttyp::Echo,
        anteil: INSERT_0.2,
        zeit_s: INSERT_0.0,
        laenge: 0.5,
        daempfung: 0.0,
        umgangen: false,
    });
    let mut sitzung = Sitzung::neu(aufbau);
    sitzung.befehle_anwenden(setup);
    let plan = Blockplan::fest(480);
    let a = sitzung.lauf(Lauf {
        frames,
        aktive_kanaele: 1,
        blockplan: &plan,
        eingriffe: Vec::new(),
    });
    kopf(&mut e, &a, &plan, 1);
    pruefe_ehrlichen_lauf(&mut e, &a);

    let mut soll = [vec![0.0f32; frames], vec![0.0f32; frames]];
    for (seite, wert) in HOEHEN[0].iter().enumerate() {
        soll[seite][klick(0)] = *wert;
        let mut hoehe = wert * INSERT_0.2;
        for wiederholung in 1..=6 {
            soll[seite][klick(0) + wiederholung * INSERT_0.1] = hoehe;
            hoehe *= 0.5;
        }
    }
    let (nl, nr) = beide(a.rekorder.kanal(Abgriffstelle::NachFader, 0));
    for (name, ist, soll) in [("links", &nl, &soll[0]), ("rechts", &nr, &soll[1])] {
        let d = differenz(ist, soll);
        e.pruefe_max(
            &format!("nach_fader_{name}_gegen_geometrische_fahne_max_fehler"),
            d.max_fehler,
            SUM_MAX_FEHLER,
            "",
        );
        e.protokoll(
            &format!("nach_fader_{name}_bitgleich"),
            f64::from(u8::from(d.bitgleich)),
            "",
        );
    }
    e.erwarte_bestanden();
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Hall: Beginn und Ende des Tails
// ═════════════════════════════════════════════════════════════════════════════════════

/// Der Hall im Insert-Slot: Der Beginn der Fahne ist der kürzeste Kammfilter (Freeverb, 1116
/// Samples bei 44,1 kHz, mit `fs/44100` skaliert) — hier aus der Tabelle der Quelle gerechnet, nicht
/// aus dem Prüfling —, der Trocken-Klick steht einmal, das Ende liegt vor dem Ende des Laufs,
/// und zwei Läufe sind bitgleich.
#[test]
fn effekt_hall_beginnt_nach_dem_kuerzesten_kamm_und_endet() {
    let aufbau = Aufbau::stereo(RATE_HAUPT);
    let mut e = neuer_fall("Effektprobe", "insert_hall_tail", aufbau);
    let frames = frames_aus(RATE_HAUPT, 5.0);
    let q = q02(
        RATE_HAUPT,
        frames,
        &[Klick {
            frame: KLICK_0,
            links: HOEHEN[0][0],
            rechts: HOEHEN[0][1],
        }],
    );
    e.quelle(&q.name, &q.hash_hex());
    let lauf_hall = || {
        let mut setup = vec![kanaele_setzen(1)];
        setup.extend(deck_spielt(0, &q));
        setup.push(AudioBefehl::KanalEffektSetzen {
            deck: deck(0),
            typ: Effekttyp::Hall,
            anteil: 1.0,
            zeit_s: 0.0,
            laenge: 0.5,
            daempfung: 0.5,
            umgangen: false,
        });
        let mut sitzung = Sitzung::neu(aufbau);
        sitzung.befehle_anwenden(setup);
        let plan = Blockplan::fest(480);
        sitzung.lauf(Lauf {
            frames,
            aktive_kanaele: 1,
            blockplan: &plan,
            eingriffe: Vec::new(),
        })
    };
    let a = lauf_hall();
    let b = lauf_hall();
    let plan = Blockplan::fest(480);
    kopf(&mut e, &a, &plan, 1);
    pruefe_ehrlichen_lauf(&mut e, &a);

    let (nl, nr) = beide(a.rekorder.kanal(Abgriffstelle::NachFader, 0));
    // Trocken genau einmal.
    e.pruefe_wahr(
        "trocken_steht_einmal_auf_dem_klickframe",
        nl[KLICK_0] == HOEHEN[0][0] && nr[KLICK_0] == HOEHEN[0][1],
        "der Klick ohne Hall-Anteil auf demselben Frame",
    );
    // Beginn: Davor ist alles null, auf dem Beginn steht die erste Fahne (links 1116, rechts 1116+23
    // Samples bei 44,1 kHz, skaliert und abgerundet — wie die Tabelle der Quelle es verlangt).
    let skaliert = |samples: f64| (samples * f64::from(RATE_HAUPT) / 44_100.0) as usize;
    let beginn_l = KLICK_0 + skaliert(1116.0);
    let beginn_r = KLICK_0 + skaliert(1116.0 + 23.0);
    let erster = |spur: &[f32]| (KLICK_0 + 1..spur.len()).find(|&n| spur[n] != 0.0);
    e.pruefe_gleich(
        "hall_beginn_links_frames_nach_dem_klick",
        erster(&nl).map_or(f64::NAN, |n| (n - KLICK_0) as f64),
        (beginn_l - KLICK_0) as f64,
        "Frames",
    );
    e.pruefe_gleich(
        "hall_beginn_rechts_frames_nach_dem_klick",
        erster(&nr).map_or(f64::NAN, |n| (n - KLICK_0) as f64),
        (beginn_r - KLICK_0) as f64,
        "Frames",
    );
    // Ende: Nach dem letzten Betrag über −120 dBFS ist Schluss, und das liegt vor dem Ende des Laufs.
    let letzter = (0..frames)
        .rev()
        .find(|&n| nl[n].abs() > 1e-6 || nr[n].abs() > 1e-6)
        .unwrap_or(0);
    e.protokoll(
        "hall_ende_sekunden_nach_dem_klick",
        (letzter - KLICK_0) as f64 / f64::from(RATE_HAUPT),
        "s",
    );
    e.pruefe_max(
        "hall_ende_liegt_vor_dem_laufende",
        letzter as f64,
        (frames - 2_400) as f64,
        "Frames",
    );
    // Reproduzierbar: ein zweiter Lauf ist bitgleich.
    let (bl, br) = beide(b.rekorder.kanal(Abgriffstelle::NachFader, 0));
    e.pruefe_wahr(
        "zweiter_lauf_ist_bitgleich",
        differenz(&nl, &bl).bitgleich && differenz(&nr, &br).bitgleich,
        "Hall ist deterministisch (kein Zufall im Freeverb)",
    );
    e.erwarte_bestanden();
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Bypass klickt nicht; Entladen schneidet keinen Tail
// ═════════════════════════════════════════════════════════════════════════════════════

/// Die Frequenz des Tons im Bypass-Test. Mit 997 Hz (teilerfremd zu 48 000) ist das kleinste Sample
/// 6,5e-6 — nie unter der Schwelle von 1e-7.
const BYPASS_TON_HZ: f64 = 997.0;

/// Wann der Insert umgangen wird: Der Frame liegt so, dass das Echo (6000 Frames später) auf dem
/// Spitzenwert des Tons steht — dort ist ein hartes Abschneiden der Einspeisung am lautesten.
const BYPASS_FRAME: usize = 23_988;

/// Der Insert-Bypass mitten im Ton: Wird die Einspeisung ins Echo hart abgeschnitten, bricht die
/// Fahne `6000` Frames später ab — ein Sprung im Ausgang. Das Gate ist die Form: der größte Schritt
/// zwischen zwei Frames im Fenster um den Abbruch liegt unter dem, den der Ton selbst (trocken und
/// mit Fahne) erzeugt.
fn bypass_lauf(stoerung: bool) -> Ergebnis {
    let aufbau = Aufbau::stereo(RATE_HAUPT);
    let mut e = neuer_fall(
        "Blockprobe",
        if stoerung {
            "insert_bypass_mitten_im_ton_gegenprobe"
        } else {
            "insert_bypass_mitten_im_ton"
        },
        aufbau,
    );
    let frames = frames_aus(RATE_HAUPT, 1.0);
    let ton = q04_ton(RATE_HAUPT, frames, BYPASS_TON_HZ, -20.0);
    e.quelle(&ton.name, &ton.hash_hex());
    let eintritt = |umgangen: bool| AudioBefehl::KanalEffektSetzen {
        deck: deck(0),
        typ: Effekttyp::Echo,
        anteil: 0.5,
        zeit_s: INSERT_0.0,
        laenge: 0.0,
        daempfung: 0.0,
        umgangen,
    };
    let fahre = |mit_bypass: bool| {
        let mut setup = vec![kanaele_setzen(1)];
        setup.extend(deck_spielt(0, &ton));
        setup.push(eintritt(false));
        let eingriffe = if mit_bypass {
            vec![Eingriff::neu(
                BYPASS_FRAME,
                "Insert umgangen",
                vec![eintritt(true)],
            )]
        } else {
            Vec::new()
        };
        let mut sitzung = Sitzung::neu(aufbau);
        sitzung.befehle_anwenden(setup);
        let plan = Blockplan::fest(480);
        sitzung.lauf(Lauf {
            frames,
            aktive_kanaele: 1,
            blockplan: &plan,
            eingriffe,
        })
    };
    let mit = fahre(true);
    let ohne = fahre(false);
    let plan = Blockplan::fest(480);
    kopf(&mut e, &mit, &plan, 1);
    pruefe_ehrlichen_lauf(&mut e, &mit);

    let (mut x_mit, _) = beide(mit.rekorder.kanal(Abgriffstelle::NachFader, 0));
    let (x_ohne, _) = beide(ohne.rekorder.kanal(Abgriffstelle::NachFader, 0));
    // Der trockene Ton allein (Fader und Crossfader sind 1,0): so klingt der Kanal ohne Fahne.
    let trocken = ton.kanal(0);
    let abbruch = BYPASS_FRAME + INSERT_0.1;
    // Die Voraussetzung: Kurz vor dem Abbruch steht die Fahne noch an. Ohne sie bewiese ein
    // kleiner Schritt nichts (er wäre auch klein, wenn die Fahne längst weg wäre).
    let fahne_vor_dem_abbruch = f64::from(x_mit[abbruch - 1] - trocken[abbruch - 1]).abs();
    e.protokoll(
        "fahne_betrag_kurz_vor_dem_abbruch",
        fahne_vor_dem_abbruch,
        "",
    );
    e.pruefe_min(
        "fahne_steht_am_abbruch_noch_an",
        fahne_vor_dem_abbruch,
        0.04,
        "",
    );
    if stoerung {
        // Ein harter Abbruch der Fahne, aus den Läufen zusammengesetzt: ab dem Abbruchframe fehlt das
        // Echo (der Ton selbst bleibt) — so sähe das harte Abschneiden der Einspeisung aus.
        e.ereignis(
            abbruch,
            "Störung: Echo bricht hart ab (aus dem Lauf ohne Bypass)",
        );
        let ende = x_mit.len();
        x_mit[abbruch..ende].copy_from_slice(&trocken[abbruch..ende]);
    }
    let fenster = abbruch.saturating_sub(240)..abbruch + 240;
    // Das Maß: der größte Schritt, den der Ton mit Fahne (Lauf ohne Bypass) und der trockene Ton für
    // sich erzeugen.
    let ist = groesster_schritt(&x_mit, fenster.start, fenster.end);
    let grenze =
        1.25 * groesster_schritt(&x_ohne, fenster.start, fenster.end).max(groesster_schritt(
            &trocken,
            fenster.start,
            fenster.end,
        )) + 0.005;
    e.pruefe_max(
        "schritt_um_den_abbruch_der_fahne_gegen_grenze",
        ist,
        grenze,
        "",
    );
    e.protokoll("schritt_um_den_abbruch_der_fahne_ist", ist, "");
    e.protokoll("schritt_um_den_abbruch_der_fahne_grenze", grenze, "");
    e
}

#[test]
fn blockgroesse_insert_bypass_mitten_im_ton_schneidet_die_fahne_nicht_hart_ab() {
    bypass_lauf(false).erwarte_bestanden();
}

/// Kontrolle: Das harte Abschneiden der Fahne (aus den Läufen zusammengesetzt) schlägt am
/// Schritt an — das Gate sieht genau den Fehler, den der Bypass ohne Rampe hätte.
#[test]
fn blockgroesse_gegenprobe_ein_hartes_abschneiden_macht_den_test_rot() {
    bypass_lauf(true).erwarte_gefallen(&["schritt_um_den_abbruch_der_fahne_gegen_grenze"]);
}

/// Entladen: Das Deck wird entladen, kurz nachdem sein Klick vorbei ist; im Master-Slot läuft das
/// Echo (0,25 s, Send 1,0), und sonst klingt nichts. Ruhe ist „nichts klingt und nichts ist
/// unterwegs“ — ein Echo, das noch im Puffer des Slots ist, ist unterwegs. Erwartet: Die Fahne kommt
/// auf ihrem Frame an.
#[test]
fn effekt_entladen_schneidet_die_fahne_im_master_slot_nicht_ab() {
    let aufbau = Aufbau::stereo(RATE_HAUPT);
    let mut e = neuer_fall("Effektprobe", "entladen_nach_dem_klick", aufbau);
    let frames = klick(0) + MASTER_ECHO.1 + 4_800;
    let q = q02(
        RATE_HAUPT,
        frames,
        &[Klick {
            frame: klick(0),
            links: HOEHEN[0][0],
            rechts: HOEHEN[0][1],
        }],
    );
    e.quelle(&q.name, &q.hash_hex());
    let mut setup = vec![kanaele_setzen(1)];
    setup.extend(deck_spielt(0, &q));
    setup.push(AudioBefehl::DeckSendGain(deck(0), 1.0));
    setup.push(AudioBefehl::EffektSetzen {
        typ: Effekttyp::Echo,
        send: 1.0,
        zeit_s: MASTER_ECHO.0,
        laenge: 0.0,
        daempfung: 0.0,
    });
    let mut sitzung = Sitzung::neu(aufbau);
    sitzung.befehle_anwenden(setup);
    let plan = Blockplan::fest(480);
    let a = sitzung.lauf(Lauf {
        frames,
        aktive_kanaele: 1,
        blockplan: &plan,
        eingriffe: vec![Eingriff::neu(
            klick(0) + 100,
            "Deck 1 entladen",
            vec![AudioBefehl::DeckEntlade(deck(0))],
        )],
    });
    kopf(&mut e, &a, &plan, 1);
    pruefe_ehrlichen_lauf(&mut e, &a);
    let (vl, vr) = beide(a.rekorder.summe(Abgriffstelle::VorMaster));
    let echo = klick(0) + MASTER_ECHO.1;
    e.pruefe_gleich(
        "master_echo_links_auf_seinem_frame",
        f64::from(vl[echo]),
        f64::from(HOEHEN[0][0]),
        "",
    );
    e.pruefe_gleich(
        "master_echo_rechts_auf_seinem_frame",
        f64::from(vr[echo]),
        f64::from(HOEHEN[0][1]),
        "",
    );
    e.erwarte_bestanden();
}

/// Entladen mit Hall im Master-Slot: dieselbe Lage, der Hall statt des Echos. Seine erste Fahne
/// kommt nach dem kürzesten Kamm (1214 Frames bei 48 kHz, links).
#[test]
fn effekt_entladen_schneidet_den_hall_im_master_slot_nicht_ab() {
    let aufbau = Aufbau::stereo(RATE_HAUPT);
    let mut e = neuer_fall("Effektprobe", "entladen_nach_dem_klick_hall", aufbau);
    let frames = klick(0) + 6_000;
    let q = q02(
        RATE_HAUPT,
        frames,
        &[Klick {
            frame: klick(0),
            links: HOEHEN[0][0],
            rechts: HOEHEN[0][1],
        }],
    );
    e.quelle(&q.name, &q.hash_hex());
    let mut setup = vec![kanaele_setzen(1)];
    setup.extend(deck_spielt(0, &q));
    setup.push(AudioBefehl::DeckSendGain(deck(0), 1.0));
    setup.push(AudioBefehl::EffektSetzen {
        typ: Effekttyp::Hall,
        send: 1.0,
        zeit_s: 0.0,
        laenge: 0.5,
        daempfung: 0.5,
    });
    let mut sitzung = Sitzung::neu(aufbau);
    sitzung.befehle_anwenden(setup);
    let plan = Blockplan::fest(480);
    let a = sitzung.lauf(Lauf {
        frames,
        aktive_kanaele: 1,
        blockplan: &plan,
        eingriffe: vec![Eingriff::neu(
            klick(0) + 100,
            "Deck 1 entladen",
            vec![AudioBefehl::DeckEntlade(deck(0))],
        )],
    });
    kopf(&mut e, &a, &plan, 1);
    pruefe_ehrlichen_lauf(&mut e, &a);
    let (vl, _) = beide(a.rekorder.summe(Abgriffstelle::VorMaster));
    // Die erste Fahne links: 1116 Samples bei 44,1 kHz, auf 48 kHz skaliert und abgerundet.
    let beginn = klick(0) + (1116.0 * f64::from(RATE_HAUPT) / 44_100.0) as usize;
    e.pruefe_wahr(
        "hall_steht_auf_seinem_ersten_frame_an",
        vl[beginn] != 0.0,
        &format!("links auf Frame {beginn}, Wert {}", vl[beginn]),
    );
    e.erwarte_bestanden();
}

/// Bypass direkt nach dem Klick lässt die Fahne ausklingen: Ein Insert-Echo mit Rückkopplung 0,5
/// bekommt einen Klick, und 100 Frames später wird der Slot umgangen. Die Einspeisung ist dann zu
/// (das Tor gleitet), aber der Inhalt, der schon im Puffer ist, ist unterwegs: Die erste
/// Wiederholung kommt 6000 Frames nach dem Klick, die zweite mit halber Höhe 6000 später, die dritte
/// mit einem Viertel. `KanalFx` meldet „ruht“, sobald das Tor zu ist und `Echo::ruht()` es sagt.
#[test]
fn effekt_bypass_direkt_nach_dem_klick_laesst_die_fahne_ausklingen() {
    let aufbau = Aufbau::stereo(RATE_HAUPT);
    let mut e = neuer_fall("Effektprobe", "bypass_nach_dem_klick_fahne", aufbau);
    let frames = klick(0) + 3 * 6_000 + 4_800;
    let q = q02(
        RATE_HAUPT,
        frames,
        &[Klick {
            frame: klick(0),
            links: HOEHEN[0][0],
            rechts: HOEHEN[0][1],
        }],
    );
    e.quelle(&q.name, &q.hash_hex());
    let insert = |umgangen: bool| AudioBefehl::KanalEffektSetzen {
        deck: deck(0),
        typ: Effekttyp::Echo,
        anteil: 1.0,
        zeit_s: 0.125,
        laenge: 0.5,
        daempfung: 0.0,
        umgangen,
    };
    let mut setup = vec![kanaele_setzen(1)];
    setup.extend(deck_spielt(0, &q));
    setup.push(insert(false));
    let mut sitzung = Sitzung::neu(aufbau);
    sitzung.befehle_anwenden(setup);
    let plan = Blockplan::fest(480);
    let a = sitzung.lauf(Lauf {
        frames,
        aktive_kanaele: 1,
        blockplan: &plan,
        eingriffe: vec![Eingriff::neu(
            klick(0) + 100,
            "Insert umgangen",
            vec![insert(true)],
        )],
    });
    kopf(&mut e, &a, &plan, 1);
    pruefe_ehrlichen_lauf(&mut e, &a);
    let (nl, nr) = beide(a.rekorder.kanal(Abgriffstelle::NachFader, 0));
    for (k, faktor) in [(1usize, 1.0f32), (2, 0.5), (3, 0.25)] {
        let frame = klick(0) + k * 6_000;
        e.pruefe_gleich(
            &format!("wiederholung_{k}_links"),
            f64::from(nl[frame]),
            f64::from(HOEHEN[0][0] * faktor),
            "",
        );
        e.pruefe_gleich(
            &format!("wiederholung_{k}_rechts"),
            f64::from(nr[frame]),
            f64::from(HOEHEN[0][1] * faktor),
            "",
        );
    }
    e.erwarte_bestanden();
}

/// Die Zeitpunkte des Ruhe-Falls, in Sekunden.
const RUHE_TON_ENDE_S: f64 = 2.0;
const RUHE_ENTLADEN_S: f64 = 2.1;
const RUHE_ZEIT_AENDERN_S: f64 = 5.0;
const RUHE_WECKEN_S: f64 = 5.5;
const RUHE_ENDE_S: f64 = 6.5;

/// Ein Lauf des Ruhe-Falls bis `ende_s`. Mit `ton` spielt Deck 1 zuerst zwei Sekunden Ton in den
/// Master-Slot (Echo 0,125 s, Send 1,0, keine Rückkopplung); ohne `ton` ist der Slot leer — die
/// Referenz. Eingriffe, die erst nach `ende_s` kämen, entfallen: So lässt sich die Ruhe vor und nach
/// der Zeitänderung getrennt zählen.
fn ruhe_lauf(ton: bool, ende_s: f64) -> (Aufnahme, Fixture) {
    let aufbau = Aufbau::stereo(RATE_HAUPT);
    let ton_quelle = q04_ton(
        RATE_HAUPT,
        frames_aus(RATE_HAUPT, RUHE_TON_ENDE_S),
        BYPASS_TON_HZ,
        -20.0,
    );
    let klick_quelle = q02(
        RATE_HAUPT,
        4_800,
        &[Klick {
            frame: 100,
            links: 0.5,
            rechts: -0.25,
        }],
    );
    let master_echo = |zeit_s: f32| AudioBefehl::EffektSetzen {
        typ: Effekttyp::Echo,
        send: 1.0,
        zeit_s,
        laenge: 0.0,
        daempfung: 0.0,
    };
    let mut setup = vec![kanaele_setzen(2)];
    if ton {
        setup.extend(deck_spielt(0, &ton_quelle));
        setup.push(AudioBefehl::DeckSendGain(deck(0), 1.0));
    }
    setup.push(master_echo(0.125));
    let mut sitzung = Sitzung::neu(aufbau);
    sitzung.befehle_anwenden(setup);
    let plan = Blockplan::fest(480);
    let frames = frames_aus(RATE_HAUPT, ende_s);
    let mut eingriffe = Vec::new();
    if ton {
        eingriffe.push(Eingriff::neu(
            frames_aus(RATE_HAUPT, RUHE_ENTLADEN_S),
            "Deck 1 entladen",
            vec![AudioBefehl::DeckEntlade(deck(0))],
        ));
    }
    eingriffe.push(Eingriff::neu(
        frames_aus(RATE_HAUPT, RUHE_ZEIT_AENDERN_S),
        "Master-Echo auf 1,9 s",
        vec![master_echo(1.9)],
    ));
    // Deck 2 hat keinen Send in den Slot: Es trägt nur seinen trockenen Klick bei.
    let mut wecken = vec![AudioBefehl::DeckSendGain(deck(1), 0.0)];
    wecken.extend(deck_spielt(1, &klick_quelle));
    eingriffe.push(Eingriff::neu(
        frames_aus(RATE_HAUPT, RUHE_WECKEN_S),
        "Deck 2 weckt den Mixer",
        wecken,
    ));
    eingriffe.retain(|e| e.frame < frames);
    let a = sitzung.lauf(Lauf {
        frames,
        aktive_kanaele: 2,
        blockplan: &plan,
        eingriffe,
    });
    (a, ton_quelle)
}

/// Zeit verlängern im Ruhezustand — am Mixer: Das Master-Echo hat den Ring mit zwei Sekunden Ton
/// gefüllt, der Mixer ruht, die Zeit wird auf 1,9 s verlängert, und ein zweites Deck weckt den Mixer.
/// Erwartet: (1) der Mixer ruht weiter, auch nach der Zeitänderung — ein Echo, das durch sie
/// wieder „unterwegs“ wäre, hielte ihn für immer wach; (2) nach dem Wecken steht auf dem Summenabgriff
/// nichts als der trockene Klick: kein Geisterecho aus dem Puffer, den der Mixer beim Einschlafen
/// eingefroren hat.
///
/// Die Ruhe nach der Zeitänderung wird aus der Differenz zweier Läufe gezählt, die bei 5,5 s und
/// bei 5,0 s enden.
#[test]
fn effekt_zeit_verlaengern_im_ruhezustand_weckt_kein_geisterecho() {
    let aufbau = Aufbau::stereo(RATE_HAUPT);
    let mut e = neuer_fall("Effektprobe", "zeit_verlaengern_im_ruhezustand", aufbau);
    let (mit_ton, ton) = ruhe_lauf(true, RUHE_ENDE_S);
    let (ohne_ton, _) = ruhe_lauf(false, RUHE_ENDE_S);
    let (bis_aenderung, _) = ruhe_lauf(true, RUHE_ZEIT_AENDERN_S);
    let (bis_wecken, _) = ruhe_lauf(true, RUHE_WECKEN_S);
    e.quelle(&ton.name, &ton.hash_hex());
    let plan = Blockplan::fest(480);
    kopf(&mut e, &mit_ton, &plan, 2);
    pruefe_ehrlichen_lauf(&mut e, &mit_ton);

    let (vl, vr) = beide(mit_ton.rekorder.summe(Abgriffstelle::VorMaster));
    let wecken = frames_aus(RATE_HAUPT, RUHE_WECKEN_S);
    let ton_spitze = vl[..frames_aus(RATE_HAUPT, RUHE_TON_ENDE_S)]
        .iter()
        .fold(0.0f32, |a, x| a.max(x.abs()));
    e.pruefe_min("ton_stand_im_slot_an", f64::from(ton_spitze), 0.05, "");

    // (2) Kein Geisterecho: von dem Wecken an gleicht der Lauf mit Ton dem ohne Ton.
    let (rl, rr) = beide(ohne_ton.rekorder.summe(Abgriffstelle::VorMaster));
    let dl = differenz(&vl[wecken..], &rl[wecken..]);
    let dr = differenz(&vr[wecken..], &rr[wecken..]);
    e.pruefe_max(
        "nach_dem_wecken_gegen_referenz_ohne_ton_max_fehler",
        schlimmer(dl.max_fehler, dr.max_fehler),
        SUM_MAX_FEHLER,
        "",
    );

    // Ein Echo, das die längere Zeit wieder „unterwegs“ sähe, hielte den Mixer dort wach (null
    // Ruheframes); verlangt wird mehr als 0,4 s.
    let ruhe_danach = bis_wecken
        .rekorder
        .ruhe_frames()
        .saturating_sub(bis_aenderung.rekorder.ruhe_frames());
    e.protokoll(
        "ruhe_frames_vor_der_aenderung",
        bis_aenderung.rekorder.ruhe_frames() as f64,
        "Frames",
    );
    e.pruefe_min(
        "ruhe_frames_zwischen_zeitaenderung_und_wecken",
        ruhe_danach as f64,
        frames_aus(RATE_HAUPT, 0.4) as f64,
        "Frames",
    );
    e.erwarte_bestanden();
}

// ═════════════════════════════════════════════════════════════════════════════════════
//
// Nicht endliche Werte am Master-Effekt.

/// Der Frame des NaN-Impulses.
const NAN_FRAME: usize = 1_000;
/// Der Ton im Schnitt endet nach 0,5 s; danach wird der Schnitt angehalten.
const NAN_TON_S: f64 = 0.5;
const NAN_SCHNITT_STOP_S: f64 = 0.6;
/// Die Länge des Laufs: Der Ring des Echos braucht nach dem letzten hörbaren Schreibwert zwei
/// Sekunden, bis er ruht; dazu eine Sekunde, in der der Mixer ruhen darf.
const NAN_LAUF_S: f64 = 3.5;

/// Ein Lauf mit Master-Effekt `typ` (Echo 0,125 s ohne Rückkopplung; Hall kleinster Raum), einem
/// Ton im Schnitt und — je nach Flag — `NaN` oder `0,0` auf Frame [`NAN_FRAME`] der Quelle sowie
/// nicht endlichen Werten in `EffektSetzen` (NaN, +∞, −∞ nacheinander, immer mit demselben Typ).
fn nan_master_lauf(
    typ: Effekttyp,
    nan_in_quelle: bool,
    nan_in_befehlen: bool,
) -> (Aufnahme, Fixture) {
    let aufbau = Aufbau::stereo(RATE_HAUPT);
    let ton_frames = frames_aus(RATE_HAUPT, NAN_TON_S);
    let mut quelle = q04_ton(RATE_HAUPT, ton_frames, 440.0, -20.0);
    let wert = if nan_in_quelle { f32::NAN } else { 0.0 };
    quelle.pcm[NAN_FRAME * 2] = wert;
    quelle.pcm[NAN_FRAME * 2 + 1] = wert;
    let (laenge, daempfung) = match typ {
        Effekttyp::Echo => (0.0, 0.0),
        Effekttyp::Hall => (0.0, 0.5),
    };
    let mut sitzung = Sitzung::neu(aufbau);
    sitzung.schnitt_quelle(&quelle);
    sitzung.befehle_anwenden([
        AudioBefehl::SchnittFrames(ton_frames as u64),
        AudioBefehl::SchnittPlay(true),
        AudioBefehl::EffektSetzen {
            typ,
            send: 1.0,
            zeit_s: 0.125,
            laenge,
            daempfung,
        },
    ]);
    let mut eingriffe = Vec::new();
    if nan_in_befehlen {
        for (sekunde, boese) in [
            (0.20, f32::NAN),
            (0.25, f32::INFINITY),
            (0.30, f32::NEG_INFINITY),
        ] {
            eingriffe.push(Eingriff::neu(
                frames_aus(RATE_HAUPT, sekunde),
                &format!("EffektSetzen mit {boese}"),
                vec![AudioBefehl::EffektSetzen {
                    typ,
                    send: boese,
                    zeit_s: boese,
                    laenge: boese,
                    daempfung: boese,
                }],
            ));
        }
    }
    eingriffe.push(Eingriff::neu(
        frames_aus(RATE_HAUPT, NAN_SCHNITT_STOP_S),
        "Schnitt angehalten",
        vec![AudioBefehl::SchnittPlay(false)],
    ));
    let plan = Blockplan::fest(480);
    let a = sitzung.lauf(Lauf {
        frames: frames_aus(RATE_HAUPT, NAN_LAUF_S),
        aktive_kanaele: 2,
        blockplan: &plan,
        eingriffe,
    });
    (a, quelle)
}

/// Der Fall: Der Lauf mit der bösen Quelle bzw. den bösen Befehlen klingt bitgleich wie sein
/// sauberer Zwilling, der Effekt klingt nach dem Impuls (die Summe ist nicht stumm geschaltet), und
/// — mit `ruhe_pruefen` — der Mixer findet in die Ruhe, genauso früh wie der Zwilling.
///
/// Die Ruhe des Mixers wird nur beim Echo gemessen. Der Mixer ruht erst, wenn die Verzögerungs-
/// leitung der Masterstufe exakt null ist (`Masterausgang::ruht`), und die Fahne des Halls klingt
/// rechnerisch bis in den subnormalen Bereich aus — bei der kleinsten Raumgröße rund 8,6 s nach dem
/// letzten Ton, länger als dieser Lauf.
fn nan_master_fall(
    typ: Effekttyp,
    name: &str,
    nan_in_quelle: bool,
    nan_in_befehlen: bool,
    ruhe_pruefen: bool,
) {
    let aufbau = Aufbau::stereo(RATE_HAUPT);
    let mut e = neuer_fall("Effektprobe", name, aufbau);
    let (boese, quelle) = nan_master_lauf(typ, nan_in_quelle, nan_in_befehlen);
    let (gut, _) = nan_master_lauf(typ, false, false);
    e.quelle(&quelle.name, &quelle.hash_hex());
    let plan = Blockplan::fest(480);
    kopf(&mut e, &boese, &plan, 2);
    pruefe_ehrlichen_lauf(&mut e, &boese);

    // Voraussetzung: Der Zwilling klingt — Ton und Fahne —, sonst bewiese Gleichheit nichts.
    let (gl, gr) = gut.master();
    let nach_dem_ton = frames_aus(RATE_HAUPT, NAN_TON_S) + 400..frames_aus(RATE_HAUPT, 0.6);
    let fahne = schlimmer(
        gl[nach_dem_ton.clone()]
            .iter()
            .fold(0.0f64, |a, x| a.max(f64::from(x.abs()))),
        gr[nach_dem_ton]
            .iter()
            .fold(0.0f64, |a, x| a.max(f64::from(x.abs()))),
    );
    e.pruefe_min("zwilling_klingt_nach_dem_ton_die_fahne", fahne, 1e-4, "");

    // Gleich dem Zwilling, Frame für Frame — am Gerätepuffer und an der Summe vor dem Master.
    let (bl, br) = boese.master();
    let dl = differenz(&bl, &gl);
    let dr = differenz(&br, &gr);
    e.pruefe_max(
        "geraetepuffer_gegen_zwilling_max_fehler",
        schlimmer(dl.max_fehler, dr.max_fehler),
        0.0,
        "",
    );
    e.protokoll(
        "geraetepuffer_gegen_zwilling_bitgleich",
        f64::from(u8::from(dl.bitgleich && dr.bitgleich)),
        "",
    );

    // Der Mixer findet in die Ruhe — und zwar so früh wie der Zwilling.
    if ruhe_pruefen {
        e.pruefe_min(
            "mixer_findet_in_die_ruhe_frames",
            boese.rekorder.ruhe_frames() as f64,
            frames_aus(RATE_HAUPT, 0.5) as f64,
            "Frames",
        );
        e.pruefe_gleich(
            "ruhe_frames_gegen_zwilling",
            boese.rekorder.ruhe_frames() as f64,
            gut.rekorder.ruhe_frames() as f64,
            "Frames",
        );
    }
    e.erwarte_bestanden();
}

/// Ein NaN im Master-Echo vergiftet den Ring nicht: Der Lauf klingt wie der mit 0,0.
#[test]
fn effekt_nan_im_eingang_vergiftet_das_master_echo_nicht() {
    nan_master_fall(Effekttyp::Echo, "nan_im_master_echo", true, false, true);
}

/// Ein NaN im Master-Hall vergiftet die Kämme nicht: Der Lauf klingt wie der mit 0,0.
#[test]
fn effekt_nan_im_eingang_vergiftet_den_master_hall_nicht() {
    nan_master_fall(Effekttyp::Hall, "nan_im_master_hall", true, false, false);
}

#[test]
fn effekt_effekt_setzen_mit_nicht_endlichen_werten_laesst_das_echo_stehen() {
    nan_master_fall(
        Effekttyp::Echo,
        "effekt_setzen_nicht_endlich_echo",
        false,
        true,
        true,
    );
}

#[test]
fn effekt_effekt_setzen_mit_nicht_endlichen_werten_laesst_den_hall_stehen() {
    nan_master_fall(
        Effekttyp::Hall,
        "effekt_setzen_nicht_endlich_hall",
        false,
        true,
        false,
    );
}

/// Kontrolle des Maßes: Ein gültiger, anderer `EffektSetzen`-Wert ändert den Lauf — der Fall
/// oben misst also etwas. Das Echo bekommt 0,25 s statt 0,125 s: Die Fahne steht woanders.
#[test]
fn effekt_gegenprobe_ein_gueltiger_effektwert_aendert_den_lauf() {
    let (gut, _) = nan_master_lauf(Effekttyp::Echo, false, false);
    let aufbau = Aufbau::stereo(RATE_HAUPT);
    let ton_frames = frames_aus(RATE_HAUPT, NAN_TON_S);
    let quelle = q04_ton(RATE_HAUPT, ton_frames, 440.0, -20.0);
    let mut sitzung = Sitzung::neu(aufbau);
    sitzung.schnitt_quelle(&quelle);
    sitzung.befehle_anwenden([
        AudioBefehl::SchnittFrames(ton_frames as u64),
        AudioBefehl::SchnittPlay(true),
        AudioBefehl::EffektSetzen {
            typ: Effekttyp::Echo,
            send: 1.0,
            zeit_s: 0.25,
            laenge: 0.0,
            daempfung: 0.0,
        },
    ]);
    let plan = Blockplan::fest(480);
    let anders = sitzung.lauf(Lauf {
        frames: frames_aus(RATE_HAUPT, NAN_LAUF_S),
        aktive_kanaele: 2,
        blockplan: &plan,
        eingriffe: vec![Eingriff::neu(
            frames_aus(RATE_HAUPT, NAN_SCHNITT_STOP_S),
            "Schnitt angehalten",
            vec![AudioBefehl::SchnittPlay(false)],
        )],
    });
    let (al, _) = anders.master();
    let (gl, _) = gut.master();
    assert!(
        differenz(&al, &gl).max_fehler > 0.01,
        "ein gültiger anderer Wert hat nichts geändert"
    );
}

#[cfg(test)]
mod selbsttests {
    use super::*;

    /// Die Klickframes sind verschieden und alle Ereignisse des Grundszenarios liegen auf
    /// verschiedenen Frames — `spuren` panikt sonst.
    #[test]
    fn die_ereignisse_des_grundszenarios_liegen_auf_verschiedenen_frames() {
        let (je_kanal, master) = erwartung(&Szenario::default(), None);
        let _ = spuren(&master);
        // Kanal 1: Klick und Insert-Echo; Kanal 2: nur der Klick; Kanal 3: Klick, Insert-Echo, zwei
        // Master-Echos; Kanal 4: nur der Klick.
        assert_eq!(
            je_kanal.iter().map(Vec::len).collect::<Vec<_>>(),
            vec![2, 1, 2, 1]
        );
        assert_eq!(master.len(), 2 + 2 + 4 + 1);
        assert!(klick(3) + 100 < LAUF_FRAMES);
    }

    /// Alle Zeiten sind ganze Frames bei 48 kHz — sonst ist die Erwartung nicht exakt.
    #[test]
    fn echozeiten_sind_ganze_frames() {
        for (zeit, frames) in [
            (INSERT_0.0, INSERT_0.1),
            (INSERT_2.0, INSERT_2.1),
            (MASTER_ECHO.0, MASTER_ECHO.1),
        ] {
            assert_eq!(f64::from(zeit) * 48_000.0, frames as f64);
        }
    }
}
