//! Das Fundament neuer Geräte, geprüft am Probemodell ([`super::probemodell`]): Gewicht im Livebudget,
//! Stimmendeckel, grosser Zustand in der Leitung des Platzes, Stufe hinter der Stimmensumme — live und offline
//! dieselbe Rechnung, in jeder Blockgrösse.

use super::faecher::{Einzug, Faecher, Ring, ZUSTAND_WERTE_MAX};
use super::spurstufe::{Spurstufe, SpurstufenArt};
use super::*;
use crate::audio::Stimme;
use crate::audio::sequenzer::{Klangart, MAX_STIMMEN, NotenDauer, NotenInstanzId, Sequenzer};

const FS: f32 = 48_000.0;
const PROBE: Klangart = Klangart::Geraet(GeraeteStimme::Probe);

fn id(event: u32) -> NotenInstanzId {
    NotenInstanzId {
        generation: 3,
        container: 1,
        event,
        occurrence: 0,
        loop_iteration: 0,
        sub_index: 0,
        reserved: 0,
    }
}

/// Ein Sequenzer mit der Probe auf Spur 1, Grundpegel 1.
fn probe() -> Sequenzer {
    let mut seq = Sequenzer::neu(FS);
    seq.gain = 1.0;
    seq.setze_klang(Stimme::Kick, PROBE);
    seq
}

fn ton(seq: &mut Sequenzer, event: u32, note: u8) {
    assert!(
        seq.starte_instanz(Stimme::Kick, id(event), note, 110, NotenDauer::Gate)
            .is_some(),
        "Ton {event}"
    );
}

/// Der nächste Ton beginnt mit derselben Saat wie der erste: So lassen sich zwei Töne Bit für Bit vergleichen.
fn saat_von_vorn(seq: &mut Sequenzer) {
    seq.geraet_rausch[Stimme::Kick.index()] = 0;
}

fn laufe(seq: &mut Sequenzer, frames: usize) -> Vec<(f32, f32)> {
    (0..frames).map(|_| seq.naechstes_stereo()).collect()
}

fn gleich(a: &[(f32, f32)], b: &[(f32, f32)]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| x.0.to_bits() == y.0.to_bits() && x.1.to_bits() == y.1.to_bits())
}

fn spitze(a: &[(f32, f32)]) -> f32 {
    a.iter().fold(0.0, |m, w| m.max(w.0.abs()).max(w.1.abs()))
}

/// Der grösste Schritt zwischen zwei Folgewerten.
fn sprung(a: &[(f32, f32)]) -> f32 {
    a.windows(2).fold(0.0, |m, w| {
        m.max((w[1].0 - w[0].0).abs()).max((w[1].1 - w[0].1).abs())
    })
}

/// Ein Frame offline: der Abgriff je Ton auf dem Bus seiner Spur, danach die Stufen (`mustervorhoeren`).
fn offline(seq: &mut Sequenzer, stufen: bool) -> (f32, f32) {
    let mut busse = [(0.0f32, 0.0f32); MAX_STIMMEN];
    let mut abgriff = |_id: NotenInstanzId, spur: usize, roh: (f32, f32)| {
        busse[spur].0 += roh.0;
        busse[spur].1 += roh.1;
        0.0
    };
    let mut spuren = [0.0f32; MAX_STIMMEN];
    let _ = seq.naechstes_mit_spuren_und_mix(Some(&mut spuren), Some(&mut abgriff));
    if stufen {
        seq.wende_spurstufen_an(&mut busse);
    }
    busse[0]
}

/// Das Gewicht ist die aufgerundete Messung durch 62 ns, und jede Klangart trägt ihr festes Gewicht.
#[test]
fn das_gewicht_ist_die_aufgerundete_messung() {
    for (ns, gewicht) in [
        (0, 1),
        (1, 1),
        (62, 1),
        (63, 2),
        (124, 2),
        (125, 3),
        (521, 9),
        (5_000, GEWICHT_MAX),
    ] {
        assert_eq!(gewicht_aus_ns(ns), gewicht, "{ns} ns");
    }
    let schwer = [
        GeraeteStimme::DrumBell,
        GeraeteStimme::DrumCymbal,
        GeraeteStimme::DrumHat,
        GeraeteStimme::AcidLadder,
        GeraeteStimme::MonoOta,
        GeraeteStimme::VcoKick,
        GeraeteStimme::RoomClap,
    ];
    for s in GeraeteStimme::ALLE {
        let m = s.merkmale();
        // Threnos: Probenspieler mit Leitung, drei Einheiten je gehaltenem Ton.
        if s == GeraeteStimme::BankPoly {
            assert_eq!((m.gewicht, m.poly_deckel, m.leitung), (3, 8, true));
            continue;
        }
        // Phlegethon: Kamm, Vokal und die Läufe der Oszillatoren stehen in der Leitung; `gewicht` ist das eines
        // einfachen Tons, die Stimme meldet ihr wirkliches selbst.
        if s == GeraeteStimme::WavePoly {
            assert_eq!((m.gewicht, m.poly_deckel, m.leitung), (2, 8, true));
            continue;
        }
        // Hekate: drei Chöre in einem Ton.
        if s == GeraeteStimme::TuttiPoly {
            assert_eq!((m.gewicht, m.poly_deckel, m.leitung), (4, 8, true));
            continue;
        }
        // Kokytos: ein Ton je Taste, bis sechzehn zugleich.
        if s == GeraeteStimme::SlicePoly {
            assert_eq!((m.gewicht, m.poly_deckel, m.leitung), (2, 16, true));
            continue;
        }
        // Tantalos: eine Saite je Spur, ihre Moden stehen in der Leitung.
        if s == GeraeteStimme::TensionString {
            assert_eq!((m.gewicht, m.poly_deckel, m.leitung), (2, 1, true));
            continue;
        }
        // Empusa: `gewicht` ist das eines breiten Tons, ein schmaler meldet eine Einheit.
        if s == GeraeteStimme::PhasePoly {
            assert_eq!((m.gewicht, m.poly_deckel, m.leitung), (2, 8, true));
            continue;
        }
        assert_eq!(m.gewicht, if schwer.contains(&s) { 2 } else { 1 }, "{s:?}");
        let deckel = if s == GeraeteStimme::SupersawPoly {
            8
        } else {
            1
        };
        assert_eq!(m.poly_deckel, deckel, "{s:?}");
        assert_eq!(m.spurstufe, SpurstufenArt::Keine, "{s:?}");
        assert!(!m.leitung, "{s:?}");
    }
}

/// Das Livebudget zählt Töne mal Gewicht und die Stufe dazu; eine Abgabe macht das ganze Gewicht eines Tons frei.
#[test]
fn das_livebudget_rechnet_toene_mal_gewicht_plus_stufe() {
    let m = GeraeteStimme::Probe.merkmale();
    assert_eq!((m.gewicht, m.spurstufe.gewicht()), (3, 2), "Annahme");
    let mut seq = probe();
    seq.live_ein();
    assert_eq!(seq.live_zahl(), 0, "still zählt nichts");
    for k in 0..3 {
        ton(&mut seq, k, 48 + k as u8 * 4);
    }
    let _ = laufe(&mut seq, 2_000);
    assert_eq!(seq.live_zahl(), 3 * 3 + 2);
    // Dazu ein gebauter Klang im Raster: eine Einheit.
    seq.schlage_an(Stimme::Snare, 38, 1.0, 0);
    let _ = laufe(&mut seq, 1);
    assert_eq!(seq.live_zahl(), 3 * 3 + 2 + 1);
    let _ = laufe(&mut seq, 1_500);
    // Vier Einheiten verlangt: Die Snare (1) und ein Ton (3) reichen, oder zwei Töne; nie weniger als verlangt.
    let vorher = seq.live_zahl();
    let frei = seq.live_abgeben(4);
    assert!((4..=6).contains(&frei), "{frei}");
    let _ = laufe(&mut seq, 1);
    assert_eq!(
        seq.live_zahl(),
        vorher - frei,
        "die Zahl folgt genau der Abgabe"
    );
}

/// Der Deckel der Klangart begrenzt die Töne der Spur: Der siebte Ton nimmt den schwächsten, sechs klingen weiter.
#[test]
fn der_siebte_ton_nimmt_einen_platz_der_sechs() {
    let mut seq = probe();
    for k in 0..6 {
        ton(&mut seq, k, 40 + k as u8 * 3);
        let _ = laufe(&mut seq, 200);
    }
    assert_eq!(seq.instanzstimmen.aktive_stimmen(), 6);
    ton(&mut seq, 6, 72);
    assert_eq!(seq.instanzstimmen.aktive_stimmen(), 6, "Deckel");
}

/// Der Zustand liegt wirklich in der Leitung (Kontrolle: mitten im Ton vertauscht klingt anders), und ein Platz mit
/// fremden Resten — auch mit NaN — klingt wie ein frischer.
#[test]
fn ein_gebrauchter_platz_klingt_wie_ein_frischer() {
    let werte = vorgaben(GeraeteStimme::Probe);
    let spiele = |fuellung: f32, vertauscht: bool| {
        let mut zustand = GeraeteZustand::neu(GeraeteStimme::Probe, FS);
        zustand.anschlag(57, 100, &werte, 11, Metallquelle::OHNE);
        let mut leitung = vec![fuellung; super::super::pluck::PLUCK_LEITUNG];
        let mut fremd = vec![0.0f32; super::super::pluck::PLUCK_LEITUNG];
        (0..6_000)
            .map(|k| {
                if vertauscht && k == 3_000 {
                    core::mem::swap(&mut leitung, &mut fremd);
                }
                let platz: &mut [f32; super::super::pluck::PLUCK_LEITUNG] =
                    leitung.as_mut_slice().try_into().expect("Länge");
                zustand.naechstes_stereo_mit(platz)
            })
            .collect::<Vec<_>>()
    };
    let frisch = spiele(0.0, false);
    assert!(spitze(&frisch) > 0.05, "es klingt");
    assert!(gleich(&frisch, &spiele(0.75, false)), "fremde Reste");
    assert!(gleich(&frisch, &spiele(f32::NAN, false)), "NaN");
    assert!(
        !gleich(&frisch, &spiele(0.0, true)),
        "Kontrolle: Der Zustand liegt nicht in der Leitung"
    );
    // Und im Pool: Nach siebzig Tönen über alle Plätze klingt derselbe Ton wie auf einem frischen Sequenzer.
    let allein = |vorher: u32| {
        let mut seq = probe();
        for k in 0..vorher {
            ton(&mut seq, 1_000 + k, 36 + (k % 40) as u8);
            let _ = laufe(&mut seq, 40);
        }
        for k in 0..vorher {
            let _ = seq.beende_instanz(id(1_000 + k));
        }
        let _ = laufe(&mut seq, 48_000);
        assert!(seq.instanzstimmen.ruht(), "der Pool ist leer");
        seq.reset_instanzstimmen();
        ton(&mut seq, 1, 57);
        (0..5_000)
            .map(|_| offline(&mut seq, false))
            .collect::<Vec<_>>()
    };
    let a = allein(0);
    assert!(spitze(&a) > 0.05);
    assert!(gleich(&a, &allein(70)), "Pool");
}

/// Beim Klau zieht der alte Ton samt seiner Leitung in die Ausklangbank: Der neue klingt Bit für Bit wie allein, und
/// der Rest des alten läuft ohne Sprung aus.
#[test]
fn der_grosse_zustand_wandert_beim_stimmenklau_mit() {
    let lauf = |mit_klau: bool| {
        let mut seq = probe();
        // Das Spurlimit 1: Der zweite Ton nimmt dem ersten den Platz.
        seq.setze_instanzquellvertrag(Stimme::Kick, 48, 1);
        if mit_klau {
            ton(&mut seq, 1, 45);
        }
        let mut aus = Vec::new();
        for _ in 0..4_000 {
            aus.push(offline(&mut seq, false));
        }
        saat_von_vorn(&mut seq);
        ton(&mut seq, 2, 64);
        let mut neu = Vec::new();
        for _ in 0..4_000 {
            let w = offline(&mut seq, false);
            aus.push(w);
            neu.push(w);
        }
        (aus, neu)
    };
    let (_, allein) = lauf(false);
    let (summe, mit_altem) = lauf(true);
    let rest: Vec<(f32, f32)> = mit_altem
        .iter()
        .zip(&allein)
        .map(|(a, b)| (a.0 - b.0, a.1 - b.1))
        .collect();
    assert!(rest.iter().all(|w| w.0.is_finite() && w.1.is_finite()));
    assert!(spitze(&rest[..64]) > 0.01, "der alte Ton klingt aus");
    assert!(
        gleich(&allein[1_000..], &mit_altem[1_000..]),
        "nach dem Ausklang ist der neue Ton Bit für Bit der allein gespielte"
    );
    let ruhig = sprung(&summe[2_000..4_000]);
    assert!(
        sprung(&summe[3_990..4_600]) <= ruhig * 1.5 + 1e-4,
        "kein Sprung am Klau: {} gegen {ruhig}",
        sprung(&summe[3_990..4_600])
    );
}

/// Die Stufe rechnet einmal je Spur: Drei Töne durch eine Stufe klingen live und offline Bit für Bit gleich, und
/// anders als drei Stufen, je Ton eine (Kontrolle: Die Kennlinie ist nichtlinear).
#[test]
fn die_stufe_rechnet_einmal_je_spur_live_wie_offline() {
    let noten = [45u8, 52, 57];
    let drei = || {
        let mut seq = probe();
        for (k, note) in noten.iter().enumerate() {
            ton(&mut seq, k as u32, *note);
        }
        seq
    };
    let mut live = drei();
    let live = laufe(&mut live, 12_000);
    let mut render = drei();
    let render: Vec<_> = (0..12_000).map(|_| offline(&mut render, true)).collect();
    assert!(spitze(&live) > 0.05);
    assert!(gleich(&live, &render), "live gleich offline");
    let mut roh = drei();
    let roh: Vec<_> = (0..12_000).map(|_| offline(&mut roh, false)).collect();
    assert!(!gleich(&live, &roh));
    let mut je_ton = vec![(0.0f32, 0.0f32); 12_000];
    for (k, note) in noten.iter().enumerate() {
        let mut seq = probe();
        // Dieselbe Saat wie im Dreiklang: den Rauschstrom um `k` Schläge weiterstellen.
        for _ in 0..k {
            let _ = seq.naechste_geraet_saat(0);
        }
        ton(&mut seq, k as u32, *note);
        for (s, w) in je_ton.iter_mut().zip(laufe(&mut seq, 12_000)) {
            s.0 += w.0;
            s.1 += w.1;
        }
    }
    let abstand = live
        .iter()
        .zip(&je_ton)
        .fold(0.0f32, |m, (a, b)| m.max((a.0 - b.0).abs()));
    assert!(
        abstand > 1e-3,
        "je Ton gerechnet klänge es gleich: {abstand}"
    );
}

/// In jeder Blockgrösse dieselben Bits: Einmal je Block säubert der Callback, sonst rechnet alles je Frame.
#[test]
fn jede_blockgroesse_klingt_gleich() {
    let lauf = |block: usize| {
        let mut seq = probe();
        (0..30_000)
            .map(|k| {
                if k % block == 0 {
                    seq.saeubere();
                }
                match k {
                    0 => ton(&mut seq, 0, 45),
                    3_333 => ton(&mut seq, 1, 57),
                    9_999 => {
                        let _ = seq.beende_instanz(id(0));
                    }
                    15_000 => {
                        let _ = seq.beende_instanz(id(1));
                    }
                    _ => {}
                }
                seq.naechstes_stereo()
            })
            .collect::<Vec<_>>()
    };
    let bezug = lauf(480);
    assert!(spitze(&bezug) > 0.05);
    for block in [1usize, 31, 128, 1_024] {
        assert!(gleich(&bezug, &lauf(block)), "Block {block}");
    }
}

/// Im 16-Schritt-Raster hat die Spur eine Leitung: Ein neuer Ton übernimmt sie, während der alte noch klingt. Er
/// klingt Bit für Bit wie ein Ton auf einer freien Spur, und der Ausgang springt nicht.
#[test]
fn im_raster_stoert_der_alte_ton_den_neuen_nicht() {
    let i = Stimme::Kick.index();
    // Der gebaute Klang der Spur je Frame, ohne Haltewert und Stufe.
    let lauf = |vorher: bool, alter_weg: bool| {
        let mut seq = probe();
        let mut aus = Vec::new();
        if vorher {
            seq.schlage_an(Stimme::Kick, 45, 0.9, 40_000);
        }
        for _ in 0..4_000 {
            aus.push(seq.naechstes_stereo());
        }
        saat_von_vorn(&mut seq);
        if alter_weg {
            seq.loese_ab(i, false);
            seq.spur.klaenge[i] = seq.spur.klang_vorlagen[i];
        }
        seq.schlage_an(Stimme::Kick, 57, 0.9, 40_000);
        let mut neu = Vec::new();
        for _ in 0..4_000 {
            aus.push(seq.naechstes_stereo());
            neu.push(seq.spur.letzter[i]);
        }
        (aus, neu)
    };
    let (_, frei) = lauf(false, false);
    let (summe, uebernommen) = lauf(true, false);
    assert!(spitze(&frei) > 0.05);
    assert!(
        gleich(&frei, &uebernommen),
        "der neue Ton trägt nichts vom alten"
    );
    let ruhig = sprung(&summe[2_000..4_000]);
    let am_anschlag = sprung(&summe[3_990..4_100]);
    assert!(
        am_anschlag <= ruhig * 1.5 + 1e-4,
        "Sprung am Anschlag: {am_anschlag} gegen {ruhig}"
    );
    let (_, gestoert) = lauf(true, true);
    assert!(
        !gleich(&frei[1_000..], &gestoert[1_000..]),
        "Kontrolle: Der Vergleichsweg stört den neuen Ton nicht"
    );
}

/// Wechselt der Klang einer Spur mit Stufe, verschwinden ihre Töne, ihr letzter Wert klingt über acht Millisekunden
/// aus, und die Stufe ist danach frei: Die Spur ist wieder die ohne Stufe.
#[test]
fn ein_klangwechsel_mit_stufe_springt_nicht() {
    let mut seq = probe();
    ton(&mut seq, 0, 45);
    ton(&mut seq, 1, 52);
    let vorher = laufe(&mut seq, 6_000);
    let bit = 1u64 << Stimme::Kick.index();
    assert_ne!(seq.stufen_maske & bit, 0);
    seq.setze_klang(Stimme::Kick, Klangart::Kick);
    assert_eq!(seq.instanzstimmen.aktive_stimmen(), 0, "keine rohen Töne");
    let danach = laufe(&mut seq, 1_000);
    let mut naht = vorher[4_000..].to_vec();
    naht.extend_from_slice(&danach);
    assert!(vorher[5_999].0.abs() > 1e-3, "am Wechsel klingt etwas");
    assert!(
        sprung(&naht[1_990..]) <= sprung(&naht[..2_000]) * 1.5 + 1e-4,
        "Sprung am Wechsel"
    );
    assert_eq!(spitze(&danach[400..]), 0.0, "nach 8 ms still");
    seq.saeubere();
    assert_eq!(seq.stufen_maske & bit, 0, "die Stufe ist frei");
    assert!(seq.ruht());
    // Zurück auf die Probe: Die Stufe beginnt leer, wie auf einem frischen Sequenzer.
    seq.setze_klang(Stimme::Kick, PROBE);
    saat_von_vorn(&mut seq);
    ton(&mut seq, 2, 57);
    let mut frisch = probe();
    ton(&mut frisch, 2, 57);
    assert!(gleich(&laufe(&mut seq, 6_000), &laufe(&mut frisch, 6_000)));
}

/// Die Fahne der Stufe klingt aus, bevor der Sequenzer ruht; danach rechnet er nichts mehr.
#[test]
fn die_fahne_der_stufe_haelt_den_sequenzer_wach() {
    let mut seq = probe();
    ton(&mut seq, 0, 45);
    let _ = laufe(&mut seq, 6_000);
    assert!(seq.beende_instanz(id(0)));
    let mut toene_ruhen = None;
    let mut alles_ruht = None;
    for k in 0..60_000 {
        let _ = seq.naechstes_stereo();
        if toene_ruhen.is_none() && seq.instanzstimmen.ruht() {
            toene_ruhen = Some(k);
        }
        if seq.ruht() {
            alles_ruht = Some(k);
            break;
        }
    }
    let (toene, alles) = (toene_ruhen.expect("Töne"), alles_ruht.expect("alles"));
    assert!(alles > toene + 1_000, "Fahne: {toene} bis {alles}");
}

/// Die Stufe folgt den Reglern ihrer Spur wie die Töne: der Hand (Live-Wert) und einer Reglerfahrt.
#[test]
fn die_stufe_folgt_hand_und_fahrt() {
    let i = param_index(GeraeteStimme::Probe, "probe.resonanz").expect("Regler");
    let lauf = |wie: u8| {
        let mut seq = probe();
        ton(&mut seq, 0, 45);
        let mut aus = laufe(&mut seq, 3_000);
        match wie {
            1 => seq.setze_geraet_param_live(Stimme::Kick, i, 1.0),
            2 => seq.starte_fahrt(
                Stimme::Kick,
                i,
                false,
                false,
                crate::projekt::planung::FAHRT_LINEAR,
                4_800,
                0.5,
                1.0,
                0.0,
                1.0,
            ),
            _ => {}
        }
        aus.extend(laufe(&mut seq, 6_000));
        aus
    };
    let ohne = lauf(0);
    for (wie, name) in [(1, "Hand"), (2, "Fahrt")] {
        let mit = lauf(wie);
        assert!(
            gleich(&ohne[..3_000], &mit[..3_000]),
            "{name}: davor gleich"
        );
        assert!(!gleich(&ohne[3_000..], &mit[3_000..]), "{name}: wirkt");
        assert!(
            sprung(&mit) <= sprung(&ohne) * 1.6 + 1e-4,
            "{name}: ohne Sprung"
        );
    }
}

/// Wächst der Spurspeicher im Lauf, zieht die Stufe mit ihrem Zustand um: Bit für Bit der Lauf ohne Tausch.
#[test]
fn der_spurtausch_traegt_die_stufe_mit() {
    let lauf = |tausch: bool| {
        let mut seq = probe();
        ton(&mut seq, 0, 45);
        let mut aus = laufe(&mut seq, 3_000);
        if tausch {
            let alt = seq.tausche_spuren(Box::new(crate::audio::Spurspeicher::roh(24)));
            assert!(alt.spuren() < 24, "getauscht");
        }
        aus.extend(laufe(&mut seq, 6_000));
        aus
    };
    assert!(gleich(&lauf(false), &lauf(true)));
}

/// Der Speicher der Fächer: Eine zu kurze Leitung gibt nichts statt zu fallen, der Ring liest stetig und begrenzt.
#[test]
fn faecher_und_ring_halten_ihre_grenzen() {
    let mut kurz = [0.0f32; 10];
    let mut faecher = Faecher::neu(&mut kurz);
    assert!(faecher.nimm::<8>().is_some());
    assert!(faecher.nimm::<4>().is_none(), "nur zwei übrig");
    const { assert!(ZUSTAND_WERTE_MAX <= super::super::pluck::PLUCK_LEITUNG) };

    let mut platz = [0.0f32; 16];
    let mut ring = Ring::neu(&mut platz);
    // Über den Überlauf der Uhr hinweg.
    let beginn = u32::MAX - 20;
    for k in 0..40u32 {
        ring.schreibe(beginn.wrapping_add(k), k as f32);
    }
    let uhr = beginn.wrapping_add(39);
    assert_eq!(ring.lies(uhr, 0.0), 39.0);
    assert_eq!(ring.lies(uhr, 3.0), 36.0);
    assert_eq!(ring.lies(uhr, 3.25), 35.75);
    assert_eq!(ring.lies(uhr, -5.0), 39.0, "vor der Uhr: begrenzt");
    assert_eq!(ring.lies(uhr, 500.0), 25.0, "weiter als der Ring: begrenzt");
    assert_eq!(ring.lies(uhr, f32::NAN), 39.0);

    let mut einzug = Einzug::FRISCH;
    assert!(einzug.zieht_ein());
    assert!(!einzug.zieht_ein(), "genau einmal");
}

/// Eine Stufe ohne Klangart gibt jeden Wert unverändert zurück, auch −0,0.
#[test]
fn eine_leere_stufe_behaelt_jedes_bit() {
    let mut stufe = Spurstufe::leer(FS);
    for x in [0.0f32, -0.0, 0.25, -1.5, f32::MIN_POSITIVE] {
        let (l, r) = stufe.schritt(x, -x);
        assert_eq!((l.to_bits(), r.to_bits()), (x.to_bits(), (-x).to_bits()));
    }
    assert!(stufe.frei());
}
