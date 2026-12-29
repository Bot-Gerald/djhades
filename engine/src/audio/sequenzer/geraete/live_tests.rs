//! Live-Regler der Geräte: Rampe der Live-Werte, Gruppen in einem Befehl, die Hand vor der Fahrt und Trommeln im
//! Ausklang — am Sequenzer, wie der Callback sie ruft.

use super::*;
use crate::audio::Stimme;
use crate::audio::sequenzer::{Herkunft, Klangart, NotenDauer, NotenInstanzId, Sequenzer};

const FS: f32 = 48_000.0;

fn id(event: u32) -> NotenInstanzId {
    NotenInstanzId {
        generation: 7,
        container: 9,
        event,
        occurrence: 0,
        loop_iteration: 0,
        sub_index: 0,
        reserved: 0,
    }
}

/// Ein Sequenzer mit Kerberos-Kick auf Spur 1 und -Snare auf Spur 2, Werte aus einem Satz.
fn trommeln() -> Sequenzer {
    let mut seq = Sequenzer::neu(FS);
    seq.setze_klang(Stimme::Kick, Klangart::Geraet(GeraeteStimme::DrumKick));
    seq.setze_klang(Stimme::Snare, Klangart::Geraet(GeraeteStimme::DrumSnare));
    let mut satz = GeraeteSatz::neu();
    assert!(satz.anhaengen(GeraeteEintrag::vorgabe(
        Stimme::Kick,
        GeraeteStimme::DrumKick
    )));
    assert!(satz.anhaengen(GeraeteEintrag::vorgabe(
        Stimme::Snare,
        GeraeteStimme::DrumSnare
    )));
    seq.setze_geraet_satz(&satz);
    seq
}

fn index(s: GeraeteStimme, kennung: &str) -> u8 {
    param_index(s, kennung).expect(kennung)
}

fn wert(seq: &Sequenzer, s: Stimme, i: u8) -> f32 {
    seq.geraet_werte(s).expect("Spur")[usize::from(i)]
}

/// Rendert `n` Frames über den einen Rechenweg und ruft `je_block` am Anfang jedes Blocks.
fn rendere(
    seq: &mut Sequenzer,
    n: usize,
    block: usize,
    mut je_block: impl FnMut(&mut Sequenzer),
) -> Vec<f32> {
    let mut aus = Vec::with_capacity(n);
    for k in 0..n {
        if k % block == 0 {
            je_block(seq);
        }
        aus.push(seq.naechstes());
    }
    aus
}

#[test]
fn ein_live_wert_gleitet_und_steht_dann_exakt() {
    let i = index(GeraeteStimme::DrumKick, "kick.colorHz");
    let mut seq = trommeln();
    let vorher = wert(&seq, Stimme::Kick, i);
    seq.setze_geraet_param_live(Stimme::Kick, i, 8_000.0);
    assert_eq!(
        wert(&seq, Stimme::Kick, i),
        vorher,
        "die Zeile springt nicht"
    );
    let mut spur = Vec::new();
    for _ in 0..1_500 {
        let _ = seq.naechstes();
        spur.push(wert(&seq, Stimme::Kick, i));
    }
    assert!(spur[100] > vorher && spur[100] < 8_000.0, "{}", spur[100]);
    assert!(spur.windows(2).all(|w| w[1] >= w[0]), "stetig steigend");
    assert_eq!(spur[1_439], 8_000.0, "nach 30 ms exakt das Ziel");
    // Geometrische Mitte nach der halben Rampe (Oktaven), auf den Kontrolltakt genau.
    let mitte = (vorher * 8_000.0).sqrt();
    assert!(
        (spur[703] / mitte - 1.0).abs() < 0.03,
        "{} gegen {mitte}",
        spur[703]
    );
    let mut sofort = trommeln();
    sofort.setze_geraet_param(Stimme::Kick, i, 8_000.0);
    assert_eq!(wert(&sofort, Stimme::Kick, i), 8_000.0);
}

/// Ohne Live-Wert ändert sich kein Bit: ein Satz mit denselben Werten und ein Live-Wert ohne Änderung an jedem
/// Blockanfang, während Kick und Snare klingen (Trommeln nehmen Werte im Ausklang).
#[test]
fn gleiche_werte_aendern_kein_bit() {
    for block in [128usize, 480, 1_024] {
        let mut a = trommeln();
        let mut b = trommeln();
        for seq in [&mut a, &mut b] {
            assert!(
                seq.starte_instanz(Stimme::Kick, id(1), 36, 110, NotenDauer::OneShot)
                    .is_some()
            );
            assert!(
                seq.starte_instanz(Stimme::Snare, id(2), 36, 127, NotenDauer::OneShot)
                    .is_some()
            );
        }
        let ohne = rendere(&mut a, 24_000, block, |_| {});
        let i = index(GeraeteStimme::DrumKick, "drum.decayT60Seconds");
        let mit = rendere(&mut b, 24_000, block, |seq| {
            let mut satz = GeraeteSatz::neu();
            assert!(satz.anhaengen(GeraeteEintrag::vorgabe(
                Stimme::Kick,
                GeraeteStimme::DrumKick
            )));
            seq.setze_geraet_satz(&satz);
            let jetzt = wert(seq, Stimme::Kick, i);
            seq.setze_geraet_param_live(Stimme::Kick, i, jetzt);
        });
        assert!(
            ohne.iter()
                .zip(&mit)
                .all(|(x, y)| x.to_bits() == y.to_bits()),
            "Block {block}"
        );
        assert!(ohne.iter().any(|x| *x != 0.0), "es klingt");
    }
}

/// Das Abklingen der Kick wirkt auf den klingenden Schlag — bis zur Änderung Bit für Bit gleich, danach klingt sie
/// länger. Die Stimmung (Wirkung `anschlag`) ändert den klingenden Schlag nicht (Kontrolle).
#[test]
fn die_kick_nimmt_das_abklingen_im_ausklang() {
    let lauf = |kennung: Option<(&str, f32)>| {
        let mut seq = trommeln();
        assert!(
            seq.starte_instanz(Stimme::Kick, id(1), 36, 110, NotenDauer::OneShot)
                .is_some()
        );
        let mut aus = rendere(&mut seq, 2_400, 480, |_| {});
        if let Some((k, w)) = kennung {
            seq.setze_geraet_param(Stimme::Kick, index(GeraeteStimme::DrumKick, k), w);
        }
        aus.extend(rendere(&mut seq, 72_000, 480, |_| {}));
        aus
    };
    let ohne = lauf(None);
    let lang = lauf(Some(("drum.decayT60Seconds", 2.0)));
    let ton = lauf(Some(("kick.tuneHz", 80.0)));
    assert_eq!(ohne[..2_400], lang[..2_400]);
    let energie = |x: &[f32]| x.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>();
    let spaet = 43_200..52_800; // 0,9 bis 1,1 s
    assert!(
        energie(&lang[spaet.clone()]) > 100.0 * energie(&ohne[spaet]),
        "der Ausklang wird länger"
    );
    assert!(
        ohne.iter()
            .zip(&ton)
            .all(|(x, y)| x.to_bits() == y.to_bits()),
        "die Stimmung wartet auf den nächsten Schlag"
    );
}

/// Ein Wert an mehrere Spuren in einem Ringeintrag; jede gleitet zu ihm.
#[test]
fn eine_maske_erreicht_alle_spuren() {
    let i = index(GeraeteStimme::DrumKick, "drum.accentAmount");
    assert_eq!(i, index(GeraeteStimme::DrumSnare, "drum.accentAmount"));
    let mut seq = trommeln();
    seq.setze_geraet_param_maske(0b11, i, 0.25);
    for _ in 0..1_440 {
        let _ = seq.naechstes();
    }
    assert_eq!(wert(&seq, Stimme::Kick, i), 0.25);
    assert_eq!(wert(&seq, Stimme::Snare, i), 0.25);
}

/// Greift die Hand an einen Regler, den eine Fahrt führt, beginnt die Zeile am Wert der Fahrt und die Hand
/// gilt; lässt sie los, führt die Fahrt wieder. `lasse_alle_griffe` (Verbindungsende) ebenso.
#[test]
fn die_hand_hat_vorrang_vor_der_fahrt() {
    let s = GeraeteStimme::DrumKick;
    let i = index(s, "kick.colorHz");
    let mut seq = trommeln();
    seq.starte_fahrt(
        Stimme::Kick,
        i,
        true,
        false,
        crate::projekt::planung::FAHRT_LINEAR,
        0,
        2_000.0,
        2_000.0,
        1.0,
        1.0,
    );
    assert_eq!(
        seq.geraet_werte_fuer(0, s)[usize::from(i)],
        2_000.0,
        "die Fahrt führt"
    );
    seq.setze_geraet_griff(1, i, true);
    assert_eq!(
        wert(&seq, Stimme::Kick, i),
        2_000.0,
        "die Hand beginnt am Wert der Fahrt"
    );
    seq.setze_geraet_param(Stimme::Kick, i, 6_000.0);
    assert_eq!(
        seq.geraet_werte_fuer(0, s)[usize::from(i)],
        6_000.0,
        "die Hand gilt"
    );
    seq.setze_geraet_griff(1, i, false);
    assert_eq!(
        seq.geraet_werte_fuer(0, s)[usize::from(i)],
        6_000.0,
        "beim Loslassen noch die Hand: kein Sprung"
    );
    rendere(&mut seq, 1_920, 480, |_| {});
    assert_eq!(
        seq.geraet_werte_fuer(0, s)[usize::from(i)],
        2_000.0,
        "nach der Übergabe führt die Fahrt wieder"
    );
    seq.setze_geraet_griff(1, i, true);
    seq.setze_geraet_param(Stimme::Kick, i, 6_000.0);
    assert_eq!(seq.geraet_werte_fuer(0, s)[usize::from(i)], 6_000.0);
    seq.lasse_alle_griffe();
    rendere(&mut seq, 1_920, 480, |_| {});
    assert_eq!(
        seq.geraet_werte_fuer(0, s)[usize::from(i)],
        2_000.0,
        "Verbindungsende lässt los"
    );
    // Kontrolle ohne Fahrt: Der Griff ändert nichts.
    let mut frei = trommeln();
    frei.setze_geraet_griff(1, i, true);
    assert_eq!(
        frei.geraet_werte_fuer(0, s),
        *frei.geraet_werte(Stimme::Kick).expect("Spur")
    );
}

/// Eine Herkunft aus dem Plan: Musterplatz, Auftrag des Plans, Fenster (Auftritt).
fn aus_plan(muster: u16, auftrag: u64, fenster: u32) -> Herkunft {
    Herkunft {
        muster,
        auftrag,
        lage: Herkunft::lage(fenster, 0),
    }
}

/// Eine stehende Fahrt auf Regler `i` der Kick-Spur mit dieser Herkunft.
fn fahrt_von(seq: &mut Sequenzer, i: u8, wert: f32, h: Herkunft) {
    seq.starte_fahrt_von(
        Stimme::Kick,
        i,
        true,
        false,
        crate::projekt::planung::FAHRT_LINEAR,
        0,
        wert,
        wert,
        1.0,
        1.0,
        h,
    );
}

/// Die Ruhe ist bahngenau: Die Fahrt eines anderen Musters auf demselben Regler gilt, und sie setzt nach der Ruhe
/// mit der Übergabe von der Hand ein (40 ms), nicht hart. Kontrollen: Das gewöhnliche Loslassen blendet die Fahrt
/// wieder ein; ohne Ruhe davor setzt eine Fahrt auf einem freien Regler hart ein.
#[test]
fn loslassen_mit_fahrt_aus_haelt_den_handwert_bahngenau() {
    let s = GeraeteStimme::DrumKick;
    let i = index(s, "kick.colorHz");
    let gilt = |seq: &Sequenzer| seq.geraet_werte_fuer(0, s)[usize::from(i)];
    let mut seq = trommeln();
    seq.sieh_auftrag(7);
    seq.muster_fenster(2, Herkunft::lage(1, 0));
    fahrt_von(&mut seq, i, 2_000.0, aus_plan(2, 7, 1));
    seq.setze_geraet_griff(1, i, true);
    seq.setze_geraet_param(Stimme::Kick, i, 6_000.0);
    seq.lasse_los_mit_fahrt_aus(1, i, 6_000.0, 2);
    assert_eq!(gilt(&seq), 6_000.0, "beim Loslassen die Hand");
    rendere(&mut seq, 1_920, 480, |_| {});
    assert_eq!(gilt(&seq), 6_000.0, "nach der Übergabezeit weiter die Hand");
    fahrt_von(&mut seq, i, 3_000.0, aus_plan(2, 7, 1));
    assert_eq!(
        gilt(&seq),
        6_000.0,
        "der laufende Plan führt die Bahn nicht wieder ein"
    );
    // Das nächste Muster fährt denselben Regler: Seine Fahrt gilt, sie beginnt an der Hand und führt nach 40 ms.
    fahrt_von(&mut seq, i, 1_000.0, aus_plan(3, 7, 2));
    assert_eq!(
        gilt(&seq),
        6_000.0,
        "die Fahrt des anderen Musters beginnt an der Hand"
    );
    rendere(&mut seq, 1_920, 480, |_| {});
    assert_eq!(gilt(&seq), 1_000.0, "und führt nach der Übergabe");
    // Kontrolle 1: Das gewöhnliche Loslassen blendet die Fahrt ein.
    let mut alt = trommeln();
    fahrt_von(&mut alt, i, 2_000.0, aus_plan(2, 7, 1));
    alt.setze_geraet_griff(1, i, true);
    alt.setze_geraet_param(Stimme::Kick, i, 6_000.0);
    alt.setze_geraet_griff(1, i, false);
    rendere(&mut alt, 1_920, 480, |_| {});
    assert_eq!(
        alt.geraet_werte_fuer(0, s)[usize::from(i)],
        2_000.0,
        "ohne „Fahrt aus“ führt die Fahrt wieder"
    );
    // Kontrolle 2: Ohne Ruhe davor setzt eine Fahrt auf einem freien Regler hart ein.
    let mut frei = trommeln();
    frei.setze_geraet_param(Stimme::Kick, i, 6_000.0);
    fahrt_von(&mut frei, i, 1_000.0, aus_plan(3, 7, 2));
    assert_eq!(
        frei.geraet_werte_fuer(0, s)[usize::from(i)],
        1_000.0,
        "ohne Ruhe keine Übergabe"
    );
}

/// Jede Ruhe hat ihre eigene Frist, und ihre Uhr läuft je Block (`ruhe_uhr_vor`, der Mixer ruft sie auch in der
/// Stille), nicht mit dem Rechnen — ein späteres Loslassen an einem anderen Regler verlängert die frühere Ruhe nicht.
/// Ein neuer Plan beendet die Ruhe sofort (Rückgängig), Stopp und Laufstart ebenso; die Pegelbahn ruht nur an der
/// genannten Stimme. Kontrollen: vor ihrer Frist und ohne neuen Plan verwirft die Ruhe.
#[test]
fn jede_ruhe_hat_ihre_frist_und_endet_mit_neuem_plan_stopp_und_start() {
    let s = GeraeteStimme::DrumKick;
    let farbe = index(s, "kick.colorHz");
    let abklingen = index(s, "drum.decayT60Seconds");
    let gilt = |seq: &Sequenzer, i: u8| seq.geraet_werte_fuer(0, s)[usize::from(i)];
    let sekunden = |t: f32| (FS * t) as u32;
    let p = aus_plan(2, 7, 0);
    let mut seq = trommeln();
    seq.sieh_auftrag(7);
    fahrt_von(&mut seq, farbe, 2_000.0, p);
    seq.lasse_los_mit_fahrt_aus(1, farbe, 2_000.0, 0);
    seq.ruhe_uhr_vor(sekunden(5.0));
    fahrt_von(&mut seq, abklingen, 0.5, p);
    seq.lasse_los_mit_fahrt_aus(1, abklingen, 0.5, 0);
    seq.ruhe_uhr_vor(sekunden(2.0));
    fahrt_von(&mut seq, farbe, 3_000.0, p);
    assert_eq!(
        gilt(&seq, farbe),
        2_000.0,
        "Kontrolle: in der Frist ruht die Bahn"
    );
    seq.ruhe_uhr_vor(sekunden(1.5));
    fahrt_von(&mut seq, farbe, 3_000.0, p);
    rendere(&mut seq, 1_920, 480, |_| {});
    assert_eq!(
        gilt(&seq, farbe),
        3_000.0,
        "nach ihrer Frist führt die Bahn wieder — das zweite Loslassen verlängert sie nicht"
    );
    fahrt_von(&mut seq, abklingen, 0.9, p);
    assert_eq!(gilt(&seq, abklingen), 0.5, "die zweite Ruhe läuft noch");
    // Ein neuer Plan beendet die Ruhe sofort: Nach Rückgängig klingt die wieder eingeschaltete Bahn.
    seq.sieh_auftrag(8);
    fahrt_von(&mut seq, abklingen, 0.9, aus_plan(2, 8, 0));
    rendere(&mut seq, 1_920, 480, |_| {});
    assert_eq!(
        gilt(&seq, abklingen),
        0.9,
        "ein neuer Plan beendet die Ruhe"
    );
    // Stopp und Laufstart ebenso.
    for ende in [Sequenzer::halte_an as fn(&mut Sequenzer), Sequenzer::starte] {
        let mut seq = trommeln();
        seq.sieh_auftrag(7);
        fahrt_von(&mut seq, farbe, 2_000.0, p);
        seq.lasse_los_mit_fahrt_aus(1, farbe, 2_000.0, 2);
        fahrt_von(&mut seq, farbe, 2_500.0, p);
        assert_eq!(gilt(&seq, farbe), 2_000.0, "Kontrolle: die Ruhe hält");
        ende(&mut seq);
        fahrt_von(&mut seq, farbe, 2_500.0, p);
        assert_eq!(
            gilt(&seq, farbe),
            2_500.0,
            "Stopp und Laufstart beenden die Ruhe"
        );
    }
    let mut seq = trommeln();
    assert!(!seq.pegelbahn_ruht(Stimme::Kick));
    seq.lasse_pegel_los_mit_fahrt_aus(1, 0.5, 2);
    assert!(seq.pegelbahn_ruht(Stimme::Kick) && !seq.pegelbahn_ruht(Stimme::Snare));
    seq.halte_an();
    assert!(
        !seq.pegelbahn_ruht(Stimme::Kick),
        "Stopp beendet die Ruhe der Pegelbahn"
    );
}

/// Das Ziel des geglätteten Spurpegels: der Glätter läuft, bis er steht.
fn pegel_ziel(seq: &mut Sequenzer, s: Stimme) -> f32 {
    let g = &mut seq.spur.stimme_gain[s.index()];
    for _ in 0..96_000 {
        if let Some(w) = g.fest() {
            return w;
        }
        g.naechstes();
    }
    panic!("der Spurpegel kommt nicht an");
}

/// Lässt die Hand den Pegel los, setzt der nächste Punkt wieder; Stopp und Verbindungsende lösen einen hängenden
/// Griff. Kontrolle: ohne Griff setzt derselbe Punkt den Pegel, und eine Stimme ausserhalb des Griffs folgt
/// ihrer Bahn.
#[test]
fn pegelgriff_haelt_den_pegel_gegen_die_bahn() {
    let p = aus_plan(2, 7, 0);
    let kick = 1u64 << Stimme::Kick.index();
    let nahe = |a: f32, b: f32| (a - b).abs() < 1e-6;
    let mut seq = trommeln();
    seq.setze_stimme_gain_hand(Stimme::Kick, 0.1);
    seq.setze_stimme_gain_aus_bahn(Stimme::Kick, 0.8, p);
    assert!(
        nahe(pegel_ziel(&mut seq, Stimme::Kick), 0.8),
        "Kontrolle: ohne Griff setzt der Punkt der Bahn den Pegel"
    );
    seq.setze_stimme_gain_hand(Stimme::Kick, 0.1);
    seq.setze_pegel_griff(kick, true);
    seq.setze_stimme_gain_aus_bahn(Stimme::Kick, 0.8, p);
    assert!(
        nahe(pegel_ziel(&mut seq, Stimme::Kick), 0.1),
        "im Griff hält die Hand den Pegel"
    );
    seq.setze_stimme_gain_aus_bahn(Stimme::Snare, 0.7, p);
    assert!(
        nahe(pegel_ziel(&mut seq, Stimme::Snare), 0.7),
        "Kontrolle: eine Stimme ausserhalb des Griffs folgt ihrer Bahn"
    );
    seq.setze_pegel_griff(kick, false);
    seq.setze_stimme_gain_aus_bahn(Stimme::Kick, 0.8, p);
    assert!(
        nahe(pegel_ziel(&mut seq, Stimme::Kick), 0.8),
        "nach dem Loslassen setzt der nächste Punkt"
    );
    for ende in [
        Sequenzer::halte_an as fn(&mut Sequenzer),
        Sequenzer::lasse_alle_griffe,
    ] {
        let mut seq = trommeln();
        seq.setze_pegel_griff(kick, true);
        ende(&mut seq);
        seq.setze_stimme_gain_aus_bahn(Stimme::Kick, 0.6, p);
        assert!(
            nahe(pegel_ziel(&mut seq, Stimme::Kick), 0.6),
            "ein hängender Griff hält nicht über Stopp und Verbindungsende"
        );
    }
}

#[test]
fn fahrt_aus_ohne_griff_gleitet_vom_gehoerten_wert() {
    let g = GeraeteStimme::AcidLadder;
    let i = index(g, "filter.baseHz");
    let k = usize::from(i);
    let bass = 1u64 << Stimme::Bass.index();
    let lauf = |p4: bool| {
        let mut seq = Sequenzer::neu(FS);
        seq.setze_klang(Stimme::Bass, Klangart::Geraet(g));
        // Die Zeile trägt den gespeicherten Satz, gehört wird die Fahrt.
        seq.setze_geraet_param(Stimme::Bass, i, 20_000.0);
        seq.starte_fahrt_von(
            Stimme::Bass,
            i,
            true,
            false,
            crate::projekt::planung::FAHRT_LINEAR,
            0,
            300.0,
            300.0,
            1.0,
            1.0,
            aus_plan(2, 0, 0),
        );
        assert_eq!(
            seq.geraet_werte_fuer(3, g)[k],
            300.0,
            "gehört wird die Fahrt"
        );
        if p4 {
            seq.setze_geraet_param_maske(bass, i, 400.0);
            seq.gib_fahrt_frei(Stimme::Bass, i);
        } else {
            seq.lasse_los_mit_fahrt_aus(bass, i, 400.0, 2);
        }
        let mut spur = vec![seq.geraet_werte_fuer(3, g)[k]];
        for _ in 0..2_400 {
            let _ = seq.naechstes();
            spur.push(seq.geraet_werte_fuer(3, g)[k]);
        }
        spur
    };
    let neu = lauf(false);
    let hoechster = neu.iter().copied().fold(0.0f32, f32::max);
    assert!(
        hoechster <= 400.0 * 1.001,
        "höchstens das Ziel: {hoechster} Hz"
    );
    assert!(
        neu.iter().all(|&w| w >= 300.0 * 0.999),
        "nie unter der gehörten Fahrt"
    );
    assert_eq!(neu.last().copied(), Some(400.0), "am Ende das Ziel");
    let alt = lauf(true);
    let hoch = alt.iter().copied().fold(0.0f32, f32::max);
    assert!(
        hoch > 1_000.0,
        "Kontrolle: die Reihenfolge wischt nach oben ({hoch} Hz)"
    );
}

#[test]
fn klingt_ein_anderes_muster_ruht_nur_die_bahn_des_bearbeiteten() {
    let s = GeraeteStimme::DrumKick;
    let i = index(s, "kick.colorHz");
    let k = usize::from(i);
    let gilt = |seq: &Sequenzer| seq.geraet_werte_fuer(0, s)[k];
    assert_ne!(
        vorgaben(s)[k],
        2_000.0,
        "die Zeile steht woanders als die Fahrten"
    );
    let lauf = |bearbeitet: u8| {
        let mut seq = trommeln();
        let mut platz = KlangPlatz::neu();
        assert!(platz.anhaengen(KlangEintrag {
            stimme: Stimme::Kick,
            art: s,
            werte: vorgaben(s),
            pegel: None,
        }));
        let tafel = KlangTafel {
            plaetze: vec![platz.clone(), platz.clone(), platz].into_boxed_slice(),
            sofort: false,
        };
        assert!(seq.setze_klang_tafel(Some(Box::new(tafel))).is_none());
        seq.sieh_auftrag(7);
        // Muster 3 klingt mit seiner Fahrt auf dem Regler.
        fahrt_von(&mut seq, i, 1_000.0, aus_plan(3, 7, 2));
        seq.muster_fenster(3, Herkunft::lage(2, 0));
        seq.lasse_los_mit_fahrt_aus(1, i, 6_000.0, bearbeitet);
        seq
    };
    let mut seq = lauf(2);
    rendere(&mut seq, 1_920, 480, |_| {});
    assert_eq!(
        gilt(&seq),
        1_000.0,
        "die Fahrt des klingenden Musters führt weiter"
    );
    assert_eq!(
        seq.geraet_werte(Stimme::Kick).expect("Spur")[k],
        vorgaben(s)[k],
        "der Wert der Hand geht nicht in die Zeile des klingenden Musters"
    );
    // Das Fenster von Muster 3 endet, Muster 2 kommt im alten Plan: Seine Bahn ruht bis zu seiner Freigabe.
    seq.gib_fahrt_frei_von(Stimme::Kick, i, aus_plan(3, 7, 2));
    fahrt_von(&mut seq, i, 2_000.0, aus_plan(2, 7, 3));
    seq.muster_fenster(2, Herkunft::lage(3, 0));
    assert_eq!(
        gilt(&seq),
        vorgaben(s)[k],
        "die ausgeschaltete Bahn ruht in ihrem Fenster"
    );
    fahrt_von(&mut seq, i, 2_500.0, aus_plan(2, 7, 3));
    assert_eq!(gilt(&seq), vorgaben(s)[k], "auch ihre nächste Strecke");
    // Die Schleife: Freigabe und dasselbe Muster von vorn, noch im alten Plan — die Bahn ruht weiter.
    seq.gib_fahrt_frei_von(Stimme::Kick, i, aus_plan(2, 7, 3));
    fahrt_von(&mut seq, i, 2_000.0, aus_plan(2, 7, 4));
    rendere(&mut seq, 1_920, 480, |_| {});
    assert_eq!(
        gilt(&seq),
        vorgaben(s)[k],
        "über die Schleife hinweg führt der alte Plan die ausgeschaltete Bahn nicht wieder ein"
    );
    // Ein neuer Plan, der die Bahn trägt (Rückgängig), führt sie sofort.
    seq.sieh_auftrag(8);
    fahrt_von(&mut seq, i, 2_000.0, aus_plan(2, 8, 4));
    rendere(&mut seq, 1_920, 480, |_| {});
    assert_eq!(
        gilt(&seq),
        2_000.0,
        "ein neuer Plan mit der Bahn führt wieder"
    );
    // Kontrolle: Klingt das bearbeitete Muster, gilt der Wert der Hand.
    let mut seq = lauf(3);
    rendere(&mut seq, 1_920, 480, |_| {});
    assert_eq!(gilt(&seq), 6_000.0, "im klingenden Muster gilt die Hand");
}

/// Nach einer Ruhe blendet die nächste Fahrt von der Zeile ein — ausser an einer Musterkante mit Klang je Muster. Die
/// Fahrt beginnt an der Kante wie an jeder Kante. Kontrolle: ohne Kante blendet sie von der Zeile ein, also vom Wert
/// der Hand.
#[test]
fn an_der_musterkante_blendet_die_fahrt_nicht_vom_satz_ein() {
    let s = GeraeteStimme::DrumKick;
    let i = index(s, "kick.colorHz");
    let k = usize::from(i);
    let mut werte = vorgaben(s);
    werte[k] = 12_000.0;
    let mut platz = KlangPlatz::neu();
    assert!(platz.anhaengen(KlangEintrag {
        stimme: Stimme::Kick,
        art: s,
        werte,
        pegel: None,
    }));
    let tafel = || KlangTafel {
        plaetze: vec![platz.clone(), platz.clone(), platz.clone()].into_boxed_slice(),
        sofort: false,
    };
    let lauf = |kante: bool| {
        let mut seq = trommeln();
        assert!(seq.setze_klang_tafel(Some(Box::new(tafel()))).is_none());
        seq.sieh_auftrag(7);
        fahrt_von(&mut seq, i, 2_000.0, aus_plan(2, 7, 1));
        seq.muster_fenster(2, Herkunft::lage(1, 0));
        seq.lasse_los_mit_fahrt_aus(1, i, 500.0, 2);
        rendere(&mut seq, 1_920, 480, |_| {});
        // Die Tat quittiert (neue Tafel), dann endet das Fenster des Musters 2.
        let _ = seq.setze_klang_tafel(Some(Box::new(tafel())));
        seq.gib_fahrt_frei_von(Stimme::Kick, i, aus_plan(2, 7, 1));
        if kante {
            // Wie der Mixer an der Kante: erst das neue Muster, dann sein Satz.
            seq.muster_fenster(3, Herkunft::lage(2, 0));
            seq.wende_klang_platz(2);
        }
        fahrt_von(&mut seq, i, 300.0, aus_plan(3, 7, 2));
        seq.geraet_werte_fuer(0, s)[k]
    };
    assert_eq!(
        lauf(true),
        300.0,
        "an der Kante beginnt die Fahrt ohne Umweg über den Satz"
    );
    assert_eq!(
        lauf(false),
        500.0,
        "Kontrolle: ohne Kante blendet sie vom Wert der Hand ein"
    );
}

fn bitgleich(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
}

/// Fahrten und Sätze erreichen einen klingenden Trommelschlag nicht — er bleibt Bit für Bit der ohne sie, auch die
/// Fahrt auf `drum.decayT60Seconds` der Thanatos-Kick. Kontrolle: derselbe Wert auf dem Weg der Hand ändert den
/// Ausklang.
#[test]
fn fahrten_und_saetze_wirken_auf_trommeln_erst_am_naechsten_schlag() {
    for g in [GeraeteStimme::DrumKick, GeraeteStimme::VcoKick] {
        let i = index(g, "drum.decayT60Seconds");
        let lauf = |weg: u8| {
            let mut seq = Sequenzer::neu(FS);
            seq.setze_klang(Stimme::Kick, Klangart::Geraet(g));
            let mut satz = GeraeteSatz::neu();
            assert!(satz.anhaengen(GeraeteEintrag::vorgabe(Stimme::Kick, g)));
            seq.setze_geraet_satz(&satz);
            let jetzt = wert(&seq, Stimme::Kick, i);
            assert!(
                seq.starte_instanz(Stimme::Kick, id(1), 36, 110, NotenDauer::OneShot)
                    .is_some()
            );
            let mut aus = rendere(&mut seq, 2_400, 480, |_| {});
            match weg {
                1 => seq.starte_fahrt(
                    Stimme::Kick,
                    i,
                    false,
                    false,
                    crate::projekt::planung::FAHRT_LINEAR,
                    24_000,
                    jetzt,
                    jetzt * 2.0,
                    0.0,
                    1.0,
                ),
                2 => {
                    let mut e = GeraeteEintrag::vorgabe(Stimme::Kick, g);
                    e.werte[usize::from(i)] = jetzt * 2.0;
                    let mut satz = GeraeteSatz::neu();
                    assert!(satz.anhaengen(e));
                    seq.setze_geraet_satz(&satz);
                }
                3 => seq.setze_geraet_param(Stimme::Kick, i, jetzt * 2.0),
                _ => {}
            }
            aus.extend(rendere(&mut seq, 48_000, 480, |_| {}));
            aus
        };
        let ohne = lauf(0);
        assert!(ohne.iter().any(|x| *x != 0.0), "{g:?} klingt");
        assert!(
            bitgleich(&ohne, &lauf(1)),
            "{g:?}: die Fahrt wartet auf den nächsten Schlag"
        );
        assert!(
            bitgleich(&ohne, &lauf(2)),
            "{g:?}: der Satz wartet auf den nächsten Schlag"
        );
        assert!(
            !bitgleich(&ohne, &lauf(3)),
            "{g:?}: Kontrolle, die Hand wirkt im Ausklang"
        );
    }
}

/// Wechselt die Spur ihre Gerätestimme, während eine Instanz der früheren noch klingt, bekommt diese die Zeile der
/// neuen nicht — sie liest an denselben Plätzen andere Regler. Kontrolle: dieselbe Hand an der eigenen Gerätestimme
/// ändert den Klang.
#[test]
fn eine_klingende_instanz_der_frueheren_stimme_bleibt_unberuehrt() {
    let lauf = |wechsel: bool, hand: bool| {
        let mut seq = Sequenzer::neu(FS);
        seq.setze_klang(Stimme::Bass, Klangart::Geraet(GeraeteStimme::AcidLadder));
        assert!(
            seq.starte_instanz(Stimme::Bass, id(1), 45, 100, NotenDauer::Gate)
                .is_some()
        );
        let mut aus = rendere(&mut seq, 2_400, 480, |_| {});
        let neu = if wechsel {
            seq.setze_klang(Stimme::Bass, Klangart::Geraet(GeraeteStimme::MonoOta));
            GeraeteStimme::MonoOta
        } else {
            GeraeteStimme::AcidLadder
        };
        if hand {
            seq.setze_geraet_param(Stimme::Bass, index(neu, "filter.baseHz"), 4_000.0);
        }
        aus.extend(rendere(&mut seq, 9_600, 480, |_| {}));
        aus
    };
    let still = lauf(true, false);
    assert!(still.iter().any(|x| *x != 0.0), "die Instanz klingt weiter");
    assert!(
        bitgleich(&still, &lauf(true, true)),
        "die frühere Instanz bleibt unberührt"
    );
    assert!(
        !bitgleich(&lauf(false, false), &lauf(false, true)),
        "Kontrolle: an der eigenen Stimme wirkt die Hand"
    );
}

/// Kontrollen: Mit dem Mischweg „sofort“ hört der gehaltene Ton die Fahrt und folgt ihr nach dem Loslassen
/// wieder; die Hand klingt mit und ohne ihn gleich.
#[test]
fn elysion_hoert_im_gehaltenen_ton_die_hand_und_fahrten_nur_mit_mischweg() {
    #[derive(Clone, Copy)]
    enum Tat {
        Nichts,
        Fahrt,
        Live,
        GriffHaelt,
        GriffLaesstLos,
    }
    let g = GeraeteStimme::SupersawPoly;
    let breite = index(g, "elysion.width");
    let mischweg = index(g, "elysion.mischweg");
    let spur = 1u64 << Stimme::Bass.index();
    let lauf = |sofort: bool, tat: Tat| {
        let mut seq = Sequenzer::neu(FS);
        seq.setze_klang(Stimme::Bass, Klangart::Geraet(g));
        seq.setze_geraet_param(Stimme::Bass, breite, 0.2);
        seq.setze_geraet_param(Stimme::Bass, mischweg, f32::from(u8::from(sofort)));
        assert!(
            seq.starte_instanz(Stimme::Bass, id(1), 57, 100, NotenDauer::Gate)
                .is_some()
        );
        let mut aus = rendere(&mut seq, 2_400, 480, |_| {});
        if matches!(tat, Tat::Fahrt | Tat::GriffHaelt | Tat::GriffLaesstLos) {
            seq.starte_fahrt(
                Stimme::Bass,
                breite,
                false,
                false,
                crate::projekt::planung::FAHRT_LINEAR,
                4_800,
                0.3,
                0.6,
                0.0,
                1.0,
            );
        }
        if matches!(tat, Tat::GriffHaelt | Tat::GriffLaesstLos) {
            seq.setze_geraet_griff(spur, breite, true);
        }
        if matches!(tat, Tat::Live | Tat::GriffHaelt | Tat::GriffLaesstLos) {
            seq.setze_geraet_param_live(Stimme::Bass, breite, 1.0);
        }
        aus.extend(rendere(&mut seq, 9_600, 480, |_| {}));
        if matches!(tat, Tat::GriffLaesstLos) {
            seq.setze_geraet_griff(spur, breite, false);
        }
        aus.extend(rendere(&mut seq, 9_600, 480, |_| {}));
        aus
    };
    let ruhig = lauf(false, Tat::Nichts);
    assert!(ruhig.iter().any(|x| *x != 0.0), "die Note klingt");
    assert!(
        bitgleich(&ruhig, &lauf(true, Tat::Nichts)),
        "der Mischweg allein ändert nichts"
    );
    assert!(
        bitgleich(&ruhig, &lauf(false, Tat::Fahrt)),
        "eine gespeicherte Spur hört die Fahrt erst am nächsten Anschlag"
    );
    assert!(
        !bitgleich(&ruhig, &lauf(true, Tat::Fahrt)),
        "Kontrolle: mit dem Mischweg hört der gehaltene Ton die Fahrt"
    );
    for tat in [Tat::Live, Tat::GriffHaelt] {
        let hand = lauf(false, tat);
        assert!(
            !bitgleich(&ruhig, &hand),
            "die Hand wirkt im gehaltenen Ton"
        );
        assert!(
            bitgleich(&hand, &lauf(true, tat)),
            "die Hand klingt mit und ohne Mischweg gleich"
        );
    }
    assert!(
        bitgleich(
            &lauf(false, Tat::GriffHaelt),
            &lauf(false, Tat::GriffLaesstLos)
        ),
        "nach dem Loslassen bleibt der gehaltene Ton am Handwert"
    );
    assert!(
        !bitgleich(
            &lauf(true, Tat::GriffHaelt),
            &lauf(true, Tat::GriffLaesstLos)
        ),
        "Kontrolle: mit dem Mischweg führt die Fahrt nach dem Loslassen wieder"
    );
}

/// Kontrollen: Dieselbe Reglerfahrt vor dem Schlag ist zu hören, und ein Live-Wert zieht den klingenden Ton mit.
#[test]
fn eine_klingende_styx_fahrt_hoert_nur_die_hand() {
    for g in [GeraeteStimme::FxSweep, GeraeteStimme::FxTone] {
        let ende = index(g, "filter.endHz");
        let fahrt = |seq: &mut Sequenzer| {
            seq.starte_fahrt(
                Stimme::Bass,
                ende,
                true,
                false,
                crate::projekt::planung::FAHRT_LINEAR,
                4_800,
                800.0,
                400.0,
                0.0,
                1.0,
            );
        };
        let lauf = |vor_dem_schlag: bool, im_ton: bool, hand: bool| {
            let mut seq = Sequenzer::neu(FS);
            seq.setze_klang(Stimme::Bass, Klangart::Geraet(g));
            seq.setze_geraet_param(Stimme::Bass, index(g, "styx.timeSeconds"), 1.0);
            if vor_dem_schlag {
                fahrt(&mut seq);
            }
            assert!(
                seq.starte_instanz(Stimme::Bass, id(1), 60, 100, NotenDauer::Gate)
                    .is_some()
            );
            let mut aus = rendere(&mut seq, 2_400, 480, |_| {});
            if im_ton {
                fahrt(&mut seq);
            }
            if hand {
                seq.setze_geraet_param_live(Stimme::Bass, ende, 400.0);
            }
            aus.extend(rendere(&mut seq, 19_200, 480, |_| {}));
            aus
        };
        let ruhig = lauf(false, false, false);
        assert!(ruhig.iter().any(|x| *x != 0.0), "{g:?}: der Ton klingt");
        assert!(
            bitgleich(&ruhig, &lauf(false, true, false)),
            "{g:?}: eine Reglerfahrt greift nicht in den klingenden Ton"
        );
        assert!(
            !bitgleich(&ruhig, &lauf(true, false, false)),
            "Kontrolle {g:?}: vor dem Schlag gilt sie"
        );
        assert!(
            !bitgleich(&ruhig, &lauf(false, false, true)),
            "Kontrolle {g:?}: die Hand zieht den klingenden Ton mit"
        );
    }
}

/// Lässt die Hand einen Regler los, den eine Fahrt führt, gleitet er über 40 ms in Oktaven zur Fahrt, statt in 5 ms
/// um bis zu zehn Oktaven zu springen: Kein Frame ändert ihn stärker als eine Live-Rampe über denselben Abstand (30
/// ms); am Ende gilt die Fahrt exakt. Kontrolle: ein gesetzter Wert springt in einem Frame.
#[test]
fn loslassen_uebergibt_an_die_fahrt_ohne_sprung() {
    let g = GeraeteStimme::AcidLadder;
    let i = index(g, "filter.baseHz");
    let k = usize::from(i);
    let bass = 1u64 << Stimme::Bass.index();
    let mut seq = Sequenzer::neu(FS);
    seq.setze_klang(Stimme::Bass, Klangart::Geraet(g));
    let (hand, fahrt) = (30.0f32, 16_000.0f32);
    seq.starte_fahrt(
        Stimme::Bass,
        i,
        true,
        false,
        crate::projekt::planung::FAHRT_LINEAR,
        0,
        fahrt,
        fahrt,
        1.0,
        1.0,
    );
    seq.setze_geraet_griff(bass, i, true);
    seq.setze_geraet_param(Stimme::Bass, i, hand);
    assert_eq!(seq.geraet_werte_fuer(3, g)[k], hand, "die Hand führt");
    seq.setze_geraet_griff(bass, i, false);
    let mut spur = vec![seq.geraet_werte_fuer(3, g)[k]];
    for _ in 0..2_400 {
        let _ = seq.naechstes();
        spur.push(seq.geraet_werte_fuer(3, g)[k]);
    }
    assert_eq!(spur[0], hand, "beim Loslassen kein Sprung");
    assert_eq!(spur[2_400], fahrt, "nach der Übergabe die Fahrt");
    let schritt = |s: &[f32]| {
        s.windows(2)
            .map(|w| (w[1].log2() - w[0].log2()).abs())
            .fold(0.0f32, f32::max)
    };
    let grenze = (fahrt / hand).log2() / (live_rampe_frames_min() as f32);
    assert!(
        schritt(&spur) <= grenze,
        "{} Oktaven je Frame, Live-Rampe {grenze}",
        schritt(&spur)
    );
    // Kontrolle: Der Melder findet einen Sprung.
    let mut sprung = Sequenzer::neu(FS);
    sprung.setze_klang(Stimme::Bass, Klangart::Geraet(g));
    sprung.setze_geraet_param(Stimme::Bass, i, hand);
    let a = sprung.geraet_werte_fuer(3, g)[k];
    sprung.setze_geraet_param(Stimme::Bass, i, fahrt);
    assert!(schritt(&[a, sprung.geraet_werte_fuer(3, g)[k]]) > grenze);
}

/// Die kürzeste Live-Rampe in Frames bei `FS` (30 ms).
fn live_rampe_frames_min() -> u32 {
    (0.030 * FS).round() as u32
}

#[test]
fn ein_haengender_griff_endet_bei_stopp_und_artwechsel() {
    let s = GeraeteStimme::DrumKick;
    let i = index(s, "kick.colorHz");
    let bit = 1u64 << i;
    let gegriffen = || {
        let mut seq = trommeln();
        seq.setze_geraet_griff(1, i, true);
        assert_eq!(seq.geraet_griff[0], bit);
        seq
    };
    let mut seq = gegriffen();
    let _ = seq.reset_instanzstimmen();
    assert_eq!(seq.geraet_griff[0], bit, "Schleifenpunkt: der Griff bleibt");
    seq.halte_an();
    assert_eq!(seq.geraet_griff[0], 0, "Stopp");
    let mut seq = gegriffen();
    seq.setze_klang(Stimme::Kick, Klangart::Geraet(GeraeteStimme::VcoKick));
    assert_eq!(seq.geraet_griff[0], 0, "Wechsel der Klangart");
    let satz_von = |g: GeraeteStimme| {
        let mut satz = GeraeteSatz::neu();
        assert!(satz.anhaengen(GeraeteEintrag::vorgabe(Stimme::Kick, g)));
        satz
    };
    let mut seq = gegriffen();
    seq.setze_geraet_satz(&satz_von(GeraeteStimme::VcoKick));
    assert_eq!(seq.geraet_griff[0], 0, "Satz mit anderer Gerätestimme");
    let mut seq = gegriffen();
    seq.setze_geraet_satz(&satz_von(s));
    assert_eq!(seq.geraet_griff[0], bit, "Satz derselben Gerätestimme");
}

/// Ein Satz (andere Tat, Preset, Folger) trägt für einen Regler, den die Hand hält, den alten Projektwert — der
/// Regler behält den Wert der Hand, die übrigen nehmen den Satz. Kontrolle: ohne Griff gilt der Satz.
#[test]
fn ein_satz_ueberspringt_gehaltene_regler() {
    let s = GeraeteStimme::DrumKick;
    let farbe = index(s, "kick.colorHz");
    let akzent = index(s, "drum.accentAmount");
    let mut seq = trommeln();
    seq.setze_geraet_griff(1, farbe, true);
    seq.setze_geraet_param(Stimme::Kick, farbe, 7_000.0);
    let mut e = GeraeteEintrag::vorgabe(Stimme::Kick, s);
    e.werte[usize::from(akzent)] = 0.1;
    let mut satz = GeraeteSatz::neu();
    assert!(satz.anhaengen(e));
    seq.setze_geraet_satz(&satz);
    assert_eq!(
        wert(&seq, Stimme::Kick, farbe),
        7_000.0,
        "die Hand behält ihren Wert"
    );
    assert_eq!(
        wert(&seq, Stimme::Kick, akzent),
        0.1,
        "der Rest nimmt den Satz"
    );
    seq.setze_geraet_griff(1, farbe, false);
    seq.setze_geraet_satz(&satz);
    assert_eq!(
        wert(&seq, Stimme::Kick, farbe),
        vorgaben(s)[usize::from(farbe)],
        "ohne Griff gilt der Satz"
    );
}

/// Ein Satz (die Tat an einem anderen Regler) nimmt der Pegelbahn den Pegel nicht weg, er gilt nach ihr. Die Hand
/// gewinnt und bleibt. Kontrolle: Im Fenster führt die Bahn wirklich.
#[test]
fn nach_der_pegelbahn_gilt_der_pegel_der_spur() {
    let p = aus_plan(2, 7, 0);
    let steht = |seq: &mut Sequenzer, soll: f32, was: &str| {
        let ist = pegel_ziel(seq, Stimme::Kick);
        assert!((ist - soll).abs() < 1e-6, "{was}: {ist} statt {soll}");
    };
    let mut seq = trommeln();
    seq.setze_stimme_gain(Stimme::Kick, 0.5);
    seq.setze_stimme_gain_aus_bahn(Stimme::Kick, 0.0, p);
    steht(&mut seq, 0.0, "Kontrolle: die Bahn führt");
    seq.setze_stimme_gain_aus_satz(Stimme::Kick, 0.7, false);
    steht(&mut seq, 0.0, "ein Satz unter der Bahn");
    seq.gib_pegel_frei(Stimme::Kick, p);
    steht(&mut seq, 0.7, "das Fensterende");
    seq.gib_pegel_frei(Stimme::Kick, p);
    steht(&mut seq, 0.7, "eine Freigabe ohne Bahn");
    seq.setze_stimme_gain_aus_bahn(Stimme::Kick, 0.1, p);
    seq.schleife_von_vorn();
    steht(&mut seq, 0.7, "der Schleifenpunkt");
    seq.setze_stimme_gain_aus_bahn(Stimme::Kick, 0.1, p);
    seq.setze_stimme_gain_hand(Stimme::Kick, 0.3);
    seq.gib_pegel_frei(Stimme::Kick, p);
    steht(&mut seq, 0.3, "die Hand");
}

/// Der Pegel bleibt, solange die Spur noch klingt, und steht danach wieder auf dem der Spur; ein neuer Ton spielt sofort
/// darin. Kontrolle: Der Ton klingt unter der Bahn noch, und mit der Freigabe des Schleifenpunkts an derselben Stelle
/// würde er laut.
#[test]
fn ein_stopp_macht_keine_ausgeblendete_spur_laut() {
    let p = aus_plan(2, 7, 0);
    let laufe = |ende: fn(&mut Sequenzer)| -> (f32, Sequenzer) {
        let mut seq = trommeln();
        seq.setze_stimme_gain_aus_bahn(Stimme::Kick, 0.0, p);
        assert!(
            seq.starte_instanz(Stimme::Kick, id(1), 36, 127, NotenDauer::OneShot)
                .is_some()
        );
        for _ in 0..2_400 {
            let (l, r) = seq.naechstes_stereo();
            assert!(l.abs().max(r.abs()) < 1e-4, "unter der Bahn ist Stille");
        }
        assert!(!seq.stimme_ruht(Stimme::Kick.index()), "der Ton läuft noch");
        ende(&mut seq);
        let mut spitze = 0.0f32;
        for n in 0..48_000u32 {
            if n % 480 == 0 {
                seq.ruhe_uhr_vor(480);
            }
            let (l, r) = seq.naechstes_stereo();
            spitze = spitze.max(l.abs()).max(r.abs());
        }
        (spitze, seq)
    };
    let (still, mut seq) = laufe(|seq| {
        let _ = seq.reset_instanzstimmen();
    });
    let (laut, _) = laufe(Sequenzer::schleife_von_vorn);
    assert!(still < 1e-4, "der Stopp macht {still} hörbar");
    assert!(laut > 0.01, "Kontrolle: ohne das Warten klänge {laut}");
    assert!((pegel_ziel(&mut seq, Stimme::Kick) - 1.0).abs() < 1e-6);

    // Ein neuer Ton, bevor der alte verklungen ist: Er spielt im Pegel der Spur.
    let mut seq = trommeln();
    seq.setze_stimme_gain_aus_bahn(Stimme::Kick, 0.0, p);
    let _ = seq.starte_instanz(Stimme::Kick, id(1), 36, 127, NotenDauer::OneShot);
    for _ in 0..480 {
        let _ = seq.naechstes_stereo();
    }
    let _ = seq.reset_instanzstimmen();
    let _ = seq.starte_instanz(Stimme::Kick, id(2), 36, 127, NotenDauer::OneShot);
    assert!((pegel_ziel(&mut seq, Stimme::Kick) - 1.0).abs() < 1e-6);
}
