//! Prüfvektoren der Metallbank und die Kosten der Trommeln. Die Tabellen je
//! Halbton, das Becken und die Pegel der Trommelpresets prüft `trommeln_tests.rs`.
//! Alles im Speicher, keine Hördatei.

use super::bausteine::{Filterart, betrag, koeffizienten, spursaat};
use super::metallbank::{Bank, Metalltabellen};
use super::*;
use crate::audio::Stimme;
use crate::audio::sequenzer::{NotenDauer, NotenInstanzId, Sequenzer};

const FS: f32 = 48_000.0;

fn id(event: u32) -> NotenInstanzId {
    NotenInstanzId {
        generation: 4,
        container: 9,
        event,
        occurrence: 0,
        loop_iteration: 0,
        sub_index: 0,
        reserved: 0,
    }
}

fn tabellen() -> &'static Metalltabellen {
    Metalltabellen::fuer(FS)
}

fn bits(v: &[f32]) -> Vec<u32> {
    v.iter().map(|x| x.to_bits()).collect()
}

#[test]
fn metall_bandpass_mitten() {
    for fs in [44_100.0, 48_000.0, 96_000.0] {
        for (fc, q) in [(3440.0, 2.1), (7100.0, 2.5), (760.0, 1.4)] {
            let k = koeffizienten(Filterart::Bandpass, fs, fc, q);
            let h = betrag(&k, fs, fc);
            assert!(
                (h - 1.0).abs() < 1e-12,
                "Fs {fs}, fc {fc}, Q {q}: |H| = {h:.15}"
            );
        }
    }
}

/// Die Phase kommt aus dem absoluten Frame. Eine Bank, die bei Frame `n` beginnt
/// und `k` Frames läuft, ist Frame für Frame die Bank, die bei `n + k` beginnt —
/// auch über den Umlauf von 2³² Frames.
#[test]
fn die_phase_kommt_aus_dem_absoluten_frame() {
    for (start, lauf) in [
        (0u64, 7_919u64),
        (123_456_789, 48_000),
        ((1u64 << 32) - 5, 10),
    ] {
        for (von, stimmung) in [(0usize, 1.0f32), (0, 1.5), (4, 0.75)] {
            let mut frueh = Bank::neu(tabellen(), stimmung, von, start);
            for _ in 0..lauf {
                let _ = frueh.naechstes();
            }
            let mut spaet = Bank::neu(tabellen(), stimmung, von, start + lauf);
            for n in 0..256 {
                assert_eq!(
                    frueh.naechstes().to_bits(),
                    spaet.naechstes().to_bits(),
                    "Start {start}, Lauf {lauf}, Bank ab {von}, Frame {n}"
                );
            }
        }
    }
    // Ein anderer Frame ist eine andere Lage.
    let mut a = Bank::neu(tabellen(), 1.0, 0, 1_000);
    let mut b = Bank::neu(tabellen(), 1.0, 0, 1_001);
    assert_ne!(a.naechstes().to_bits(), b.naechstes().to_bits());
}

/// Ein Sequenzer mit Hat offen (Kick-Spur), Hat geschlossen (Snare), Becken
/// (HiHat) und Cowbell (Bass), Werte aus `kerberos-grund`.
fn metall_sequenzer(choke: bool) -> Sequenzer {
    let mut seq = Sequenzer::neu(FS);
    let grund = preset(GeraeteArt::AnalogDrums, "kerberos-grund").unwrap();
    let mut satz = GeraeteSatz::neu();
    for (stimme, rolle, art, rollenindex) in [
        (Stimme::Kick, "hatOpen", GeraeteStimme::DrumHat, 9u8),
        (Stimme::Snare, "hatClosed", GeraeteStimme::DrumHat, 10),
        (Stimme::HiHat, "cymbal", GeraeteStimme::DrumCymbal, 8),
        (Stimme::Bass, "bell", GeraeteStimme::DrumBell, 7),
    ] {
        seq.setze_klang(stimme, crate::audio::sequenzer::Klangart::Geraet(art));
        let mut e = GeraeteEintrag::vorgabe(stimme, art);
        e.werte = grund.werte_fuer(rolle).unwrap();
        e.saat = spursaat("geraet:metall", rollenindex);
        assert!(satz.anhaengen(e));
    }
    seq.setze_geraet_satz(&satz);
    if choke {
        seq.setze_choke(Stimme::Kick, 1);
        seq.setze_choke(Stimme::Snare, 1);
    }
    seq
}

/// Rendert die vier Spuren einzeln über den Instanzpool.
fn spuren(seq: &mut Sequenzer, frames: usize, aus: &mut [Vec<f32>; 4]) {
    for n in 0..frames {
        let mut summen = [0.0f32; crate::audio::MAX_STIMMEN];
        let _ = seq
            .instanzstimmen
            .naechste_summen(&seq.spur.clips, &mut summen);
        for (spur, ziel) in aus.iter_mut().enumerate() {
            ziel.push(summen[spur]);
        }
        if (n + 1).is_multiple_of(480) {
            seq.instanzstimmen.saeubere();
        }
    }
}

fn setze_wert(seq: &mut Sequenzer, stimme: Stimme, art: GeraeteStimme, kennung: &str, wert: f32) {
    let i = param_index(art, kennung).unwrap();
    seq.setze_geraet_param(stimme, i, wert);
}

/// Die Cowbell ändert die Hat nicht — weder ihr Schlag noch ihre Stimmung —, der
/// Metallregler der Hat dagegen schon.
#[test]
fn cowbell_aus_hat_gleich_metall_aendert_die_hat() {
    let lauf = |mit_cowbell: bool, cowbell_ht: f32, metall_ht: f32| {
        let mut seq = metall_sequenzer(false);
        setze_wert(
            &mut seq,
            Stimme::Bass,
            GeraeteStimme::DrumBell,
            "drum.tuneSemitones",
            cowbell_ht,
        );
        setze_wert(
            &mut seq,
            Stimme::Kick,
            GeraeteStimme::DrumHat,
            "metal.tuneSemitones",
            metall_ht,
        );
        seq.setze_ereignisframe(96_000);
        let _ = seq.starte_instanz(Stimme::Kick, id(1), 36, 100, NotenDauer::OneShot);
        if mit_cowbell {
            let _ = seq.starte_instanz(Stimme::Bass, id(2), 36, 100, NotenDauer::OneShot);
        }
        let mut aus: [Vec<f32>; 4] = Default::default();
        spuren(&mut seq, 9_600, &mut aus);
        aus
    };
    let allein = lauf(false, 0.0, 0.0);
    let mit = lauf(true, 0.0, 0.0);
    let verstimmt = lauf(true, 7.0, 0.0);
    let metall = lauf(false, 0.0, 1.0);
    assert!(
        allein[0].iter().any(|x| x.abs() > 1e-3),
        "die Hat ist still"
    );
    assert!(
        mit[3].iter().any(|x| x.abs() > 1e-3),
        "die Cowbell ist still"
    );
    assert_eq!(
        bits(&allein[0]),
        bits(&mit[0]),
        "die Cowbell ändert die Hat"
    );
    assert_eq!(
        bits(&allein[0]),
        bits(&verstimmt[0]),
        "die Stimmung der Cowbell ändert die Hat"
    );
    assert_ne!(
        bits(&allein[0]),
        bits(&metall[0]),
        "der Metallregler ändert die Hat nicht"
    );
    assert_ne!(
        bits(&mit[3]),
        bits(&verstimmt[3]),
        "die Cowbell hört ihre Stimmung nicht"
    );
}

/// Zwei Hats gleicher Stimmung hören dieselbe Quelle: Schlägt die geschlossene
/// später an, ist ihr Rechteckmittel Frame für Frame das der offenen. Geprüft an
/// zwei Bänken aus den Frames der Schläge.
#[test]
fn zwei_hats_gleicher_stimmung_hoeren_dieselbe_quelle() {
    let mut offen = Bank::neu(tabellen(), 1.0, 0, 48_000);
    for _ in 0..4_800 {
        let _ = offen.naechstes();
    }
    let mut zu = Bank::neu(tabellen(), 1.0, 0, 52_800);
    for n in 0..4_800 {
        assert_eq!(
            offen.naechstes().to_bits(),
            zu.naechstes().to_bits(),
            "Frame {n}"
        );
    }
}

/// Hat offen, 100 ms später Hat geschlossen in derselben Gruppe, 48 kHz: Ab Frame
/// 4896 (4800 plus die 2-ms-Kosinusrampe) kein Signal der offenen. Das Becken in
/// keiner Gruppe klingt unverändert weiter.
#[test]
fn choke_hat_offen_geschlossen() {
    let lauf = |choke: bool| {
        let mut seq = metall_sequenzer(choke);
        seq.setze_ereignisframe(10_000);
        let _ = seq.starte_instanz(Stimme::Kick, id(1), 36, 100, NotenDauer::OneShot);
        let _ = seq.starte_instanz(Stimme::HiHat, id(2), 36, 100, NotenDauer::OneShot);
        let mut aus: [Vec<f32>; 4] = Default::default();
        spuren(&mut seq, 4_800, &mut aus);
        seq.setze_ereignisframe(14_800);
        let _ = seq.starte_instanz(Stimme::Snare, id(3), 36, 100, NotenDauer::OneShot);
        spuren(&mut seq, 4_800, &mut aus);
        aus
    };
    let mit = lauf(true);
    let ohne = lauf(false);
    let n = (0.002 * FS).round() as usize;
    assert_eq!(n, 96);
    assert_eq!(bits(&mit[0][..4_800]), bits(&ohne[0][..4_800]));
    // Ab 4896 nichts mehr von der offenen.
    for (k, x) in mit[0].iter().enumerate().skip(4_800 + n) {
        assert_eq!(*x, 0.0, "Frame {k}: die offene Hat klingt noch");
    }
    assert!(mit[0][4_800 + n - 1].abs() > 0.0, "die Rampe endet zu früh");
    // Kontrolle: ohne Gruppe klingt die offene dort weiter.
    assert!(
        ohne[0][4_800 + n..].iter().any(|x| x.abs() > 1e-4),
        "ohne Gruppe wäre die offene Hat dort still: die Prüfung sähe nichts"
    );
    // Das Becken liegt in keiner Gruppe und wird nicht gedämpft.
    assert_eq!(bits(&mit[2]), bits(&ohne[2]), "das Becken wurde gedämpft");
    assert!(mit[2][4_896..].iter().any(|x| x.abs() > 1e-4));
    // Die geschlossene klingt.
    assert!(mit[1][4_800..].iter().any(|x| x.abs() > 1e-3));
}

fn mq(frame: u64) -> Metallquelle {
    Metallquelle {
        frame,
        takt: super::Takt::OHNE,
        tabellen: Some(tabellen()),
        thanatos: None,
    }
}

#[test]
#[ignore = "Messung im Release"]
fn kosten_je_stimme() {
    use std::time::Instant;
    let mut tabelle = Vec::new();
    for s in GeraeteStimme::ALLE {
        // Charon und Lethe messen ihre eigenen Prüfvektoren.
        if s.hat_tonhoehe() {
            continue;
        }
        let mut werte = vorgaben(s);
        // Lange Zeiten, damit jeder Block eine klingende Stimme misst.
        match s {
            GeraeteStimme::DrumKick => werte[2] = 3.0,
            GeraeteStimme::DrumHat => werte[2] = 1.8,
            GeraeteStimme::DrumClap => werte[2] = 0.8,
            GeraeteStimme::DrumSnare => werte[4] = 3.0,
            GeraeteStimme::DrumCymbal => werte[3] = 2.0,
            _ => werte[2] = 2.5,
        }
        let mut z = GeraeteZustand::neu(s, FS);
        let mut senke = 0.0f32;
        let mut zeiten = Vec::new();
        for runde in 0..200u64 {
            if runde % 20 == 0 {
                z.anschlag(36, 127, &werte, 7 + runde as u32, mq(runde * 480));
            }
            let t = Instant::now();
            for _ in 0..480 {
                senke += z.naechstes();
            }
            z.saeubere();
            zeiten.push(t.elapsed().as_secs_f64() * 1e6);
        }
        std::hint::black_box(senke);
        zeiten.sort_by(f64::total_cmp);
        let median = zeiten[zeiten.len() / 2];
        let p99 = zeiten[zeiten.len() * 99 / 100];
        println!(
            "Kosten {:<12} Median {median:6.2} µs, p99 {p99:6.2} µs je 480er-Block",
            s.name()
        );
        let grenze = match s {
            GeraeteStimme::DrumHat | GeraeteStimme::DrumCymbal | GeraeteStimme::DrumBell => 45.0,
            _ => 25.0,
        };
        tabelle.push((s, median, grenze));
    }
    for (s, median, grenze) in tabelle {
        assert!(
            median <= grenze,
            "{}: {median:.2} µs über {grenze} µs",
            s.name()
        );
    }
}

/// Die Metallstimmen, Charon und Lethe zählen im Livebudget doppelt, die übrigen
/// Trommeln einfach; die metallische HiHat bleibt schwer.
#[test]
fn die_metallstimmen_zaehlen_im_livebudget_doppelt() {
    use crate::audio::sequenzer::Klangart;
    use crate::audio::sequenzer::livebudget::gewicht;
    for s in GeraeteStimme::ALLE {
        let schwer = matches!(
            s,
            GeraeteStimme::DrumHat
                | GeraeteStimme::DrumCymbal
                | GeraeteStimme::DrumBell
                | GeraeteStimme::AcidLadder
                | GeraeteStimme::MonoOta
                | GeraeteStimme::VcoKick
                | GeraeteStimme::RoomClap
                | GeraeteStimme::WavePoly
        );
        let erwartet = match s {
            GeraeteStimme::BankPoly => 3,
            GeraeteStimme::TuttiPoly => 4,
            GeraeteStimme::SlicePoly => 2,
            GeraeteStimme::TensionString => 2,
            GeraeteStimme::PhasePoly => 2,
            _ => 1 + u8::from(schwer),
        };
        assert_eq!(gewicht(Klangart::Geraet(s)), erwartet, "{s:?}");
    }
    assert_eq!(gewicht(Klangart::MetalHat), 2);
    assert_eq!(gewicht(Klangart::Kick), 1);
}

#[test]
fn groesse_der_metallstimmen() {
    use super::metallbank::{Becken, Cowbell, Hat};
    use std::mem::size_of;
    let (hat, becken, cowbell) = (size_of::<Hat>(), size_of::<Becken>(), size_of::<Cowbell>());
    let geraet = size_of::<GeraeteZustand>();
    let ganz = size_of::<crate::audio::sequenzer::Klangzustand>();
    println!(
        "Größe Metall: Hat {hat} B, Becken {becken} B, Cowbell {cowbell} B, GeraeteZustand {geraet} B, Klangzustand {ganz} B"
    );
    for (name, n) in [
        ("Hat", hat),
        ("Becken", becken),
        ("Cowbell", cowbell),
        ("GeraeteZustand", geraet),
        ("Klangzustand", ganz),
    ] {
        // Höchstens 384 B (das feste Feld).
        assert!(n <= 384, "{name} {n} B");
    }
}
