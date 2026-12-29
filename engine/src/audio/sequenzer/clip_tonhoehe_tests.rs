//! Die Tonhoehe eines Clips auf einer Sequenzer-Stimme.
//!
//! Eigene Datei und nicht im grossen Testmodul von `mod.rs`: Was hier steht, prueft
//! eine Eigenschaft ueber drei Ebenen.

use super::clip::Clip;
use super::*;
use crate::decode::{GeteilterTrack, TrackPuffer};
use std::sync::Arc;

const RATE: u32 = 48_000;

/// Ein Sinus als Mono-Clip, Amplitude 0,5.
fn sinus(hz: f64, frames: usize, rate: u32) -> GeteilterTrack {
    let pcm: Vec<f32> = (0..frames)
        .map(|n| (0.5 * (std::f64::consts::TAU * hz * n as f64 / f64::from(rate)).sin()) as f32)
        .collect();
    Arc::new(TrackPuffer::fuer_test(
        pcm.into_boxed_slice(),
        1,
        rate,
        frames,
    ))
}

fn referenz_von_frueher(clip: &GeteilterTrack, geraete_rate: f64, ton: f64, gain: f32) -> Vec<f32> {
    let basis = f64::from(clip.abtastrate()) / geraete_rate;
    let schritt = basis * ton.clamp(0.05, 20.0);
    let mut pos = 0.0_f64;
    let mut aus = Vec::new();
    loop {
        let i = pos as usize;
        if i >= clip.frames() {
            return aus;
        }
        let bruch = (pos - i as f64) as f32;
        let (a_l, a_r) = clip.frame(i);
        let (b_l, b_r) = clip.frame(i + 1);
        let a = (a_l + a_r) * 0.5;
        let b = (b_l + b_r) * 0.5;
        aus.push((a + (b - a) * bruch) * gain);
        pos += schritt;
    }
}

/// Ein ganzer Schuss, bis der Clip ruht.
fn schuss(clip: &mut Clip, staerke: f32, ton: f64) -> Vec<f32> {
    clip.anschlag(staerke, ton);
    let mut aus = Vec::new();
    while !clip.ruht() && aus.len() < 2_000_000 {
        aus.push(clip.naechstes());
    }
    // Der letzte Ruf stellt nur noch fest, dass der Puffer zu Ende ist.
    assert_eq!(aus.pop(), Some(0.0), "der Schuss muss von selbst enden");
    aus
}

fn bits(werte: &[f32]) -> Vec<u32> {
    werte.iter().map(|w| w.to_bits()).collect()
}

fn fingerabdruck(werte: &[f32]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for wert in werte {
        for byte in wert.to_bits().to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x100_0000_01b3);
        }
    }
    hash
}

fn muster_von_frueher() -> Sequenzer {
    let mut s = Sequenzer::neu(RATE as f32);
    s.setze_bpm(120.0);
    s.setze_schritt(Stimme::Kick, 0, true);
    s.setze_schritt(Stimme::Kick, 8, true);
    assert!(
        s.setze_clip(Stimme::Kick, Some(sinus(220.0, 9_000, RATE)))
            .is_none()
    );
    assert!(
        s.setze_clip(Stimme::Bass, Some(sinus(330.0, 5_000, 44_100)))
            .is_none()
    );
    for (schritt, note) in [(0_usize, 36_u8), (4, 43), (8, 48), (12, 31)] {
        s.setze_schritt(Stimme::Bass, schritt, true);
        s.setze_schritt_note(Stimme::Bass, schritt, note);
    }
    s
}

fn ein_takt(s: &mut Sequenzer) -> Vec<f32> {
    s.starte();
    (0..96_000).map(|_| s.naechstes()).collect()
}

#[test]
fn der_clip_liest_bit_fuer_bit_wie_vor() {
    // Drei Lagen: Originalrate und Grundnote (der Bruch ist immer 0),
    // fremde Dateirate (0,919 Frames je Ausgabeframe) und eine Quinte
    // darueber - die beiden letzten interpolieren wirklich.
    for (rate, ton) in [
        (RATE, 1.0),
        (44_100, 1.0),
        (44_100, (2.0_f64).powf(7.0 / 12.0)),
        (RATE, 0.5),
    ] {
        let puffer = sinus(311.0, 4_000, rate);
        let mut clip = Clip::default();
        assert!(
            clip.setze(Some(Arc::clone(&puffer)), f64::from(RATE))
                .is_none()
        );
        let gehoert = schuss(&mut clip, 0.75, ton);
        let erwartet = referenz_von_frueher(&puffer, f64::from(RATE), ton, 0.75);
        assert!(gehoert.len() > 1_000, "die Kontrolle: es klingt ueberhaupt");
        assert_eq!(
            bits(&gehoert),
            bits(&erwartet),
            "Dateirate {rate}, Tonfaktor {ton}"
        );
    }
}

/// Der Fingerabdruck eines ganzen Taktes - gedruckt, nicht eingebrannt.
#[test]
fn fingerabdruck_eines_musters_von_frueher() {
    let takt = ein_takt(&mut muster_von_frueher());
    assert!(
        takt.iter().any(|w| w.abs() > 0.05),
        "die Kontrolle: das Muster klingt"
    );
    println!(
        "Fingerabdruck: {:016x} ueber {} Frames",
        fingerabdruck(&takt),
        takt.len()
    );
}

/// Die Frequenz aus den aufsteigenden Nulldurchgaengen; wo der Durchgang
/// zwischen zwei Frames liegt, wird linear geschaetzt.
fn frequenz(signal: &[f32], rate: f64) -> f64 {
    let mut zeiten: Vec<f64> = Vec::new();
    for i in 1..signal.len() {
        let (a, b) = (f64::from(signal[i - 1]), f64::from(signal[i]));
        if a < 0.0 && b >= 0.0 {
            zeiten.push((i - 1) as f64 + a / (a - b));
        }
    }
    assert!(
        zeiten.len() >= 8,
        "zu wenige Nulldurchgaenge fuer eine Frequenz: {}",
        zeiten.len()
    );
    (zeiten.len() - 1) as f64 / (zeiten[zeiten.len() - 1] - zeiten[0]) * rate
}

fn hoerbar_bis(signal: &[f32]) -> usize {
    signal
        .iter()
        .rposition(|w| w.abs() > 1e-6)
        .map_or(0, |i| i + 1)
}

/// Die Umrechnung selbst: gleichstufig, `2^(n/12)`.
#[test]
fn der_tonfaktor_ist_bei_null_genau_eins_und_haelt_an_den_grenzen() {
    assert_eq!(clip_tonfaktor(0.0).to_bits(), 1.0_f64.to_bits());
    assert_eq!(clip_tonfaktor(-0.0).to_bits(), 1.0_f64.to_bits());
    for unsinn in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(clip_tonfaktor(unsinn), 1.0, "{unsinn} zaehlt als 0");
    }
    assert_eq!(clip_tonfaktor(12.0), 2.0);
    assert_eq!(clip_tonfaktor(-12.0), 0.5);
    assert_eq!(clip_tonfaktor(CLIP_TONHOEHE_MAX), 4.0);
    assert_eq!(clip_tonfaktor(-CLIP_TONHOEHE_MAX), 0.25);
    // Jenseits der Grenze bleibt der Faktor an ihr stehen.
    assert_eq!(clip_tonfaktor(99.0), 4.0);
    assert_eq!(clip_tonfaktor(-99.0), 0.25);
    // Ein Halbton: die zwoelfte Wurzel aus zwei.
    assert!((clip_tonfaktor(1.0) - 1.059_463_094_359_295_3).abs() < 1e-9);
    // Und die Kontrolle zur Null: Ein Cent ist nicht eins.
    assert!(clip_tonfaktor(0.01) > 1.0 && clip_tonfaktor(-0.01) < 1.0);
}

/// Der Kern des Samplens: +12 klingt eine Oktave hoeher und ist halb so
/// lang, -12 eine tiefer und doppelt so lang.
#[test]
fn zwoelf_halbtoene_sind_eine_oktave_und_die_laenge_aendert_sich_mit() {
    let frames = 24_000;
    let mut clip = Clip::default();
    assert!(
        clip.setze(Some(sinus(220.0, frames, RATE)), f64::from(RATE))
            .is_none()
    );

    // Die Kontrolle zuerst: Ohne Stimmung sind es 220 Hz und die ganze
    // Laenge - das Messgeraet kann also 220 von 440 unterscheiden.
    let original = schuss(&mut clip, 1.0, 1.0);
    assert_eq!(original.len(), frames);
    let hz = frequenz(&original, f64::from(RATE));
    assert!((hz - 220.0).abs() < 0.05, "Originallage: {hz} Hz");

    for (halbtoene, erwartet_hz, erwartet_frames) in [
        (12.0_f32, 440.0, 12_000_usize),
        (-12.0, 110.0, 48_000),
        (24.0, 880.0, 6_000),
        (-24.0, 55.0, 96_000),
    ] {
        clip.setze_stimmung(clip_tonfaktor(halbtoene));
        let gehoert = schuss(&mut clip, 1.0, 1.0);
        let hz = frequenz(&gehoert, f64::from(RATE));
        assert!(
            (hz / erwartet_hz - 1.0).abs() < 1e-3,
            "{halbtoene} Halbtoene: {hz} Hz statt {erwartet_hz}"
        );
        assert!(
            gehoert.len().abs_diff(erwartet_frames) <= 1,
            "{halbtoene} Halbtoene: {} Frames statt {erwartet_frames}",
            gehoert.len()
        );
    }
}

/// Gebrochene Halbtoene sind Cent: 50 Cent liegen zwischen zwei Tasten.
#[test]
fn fuenfzig_cent_sind_ein_viertelton() {
    let mut clip = Clip::default();
    assert!(
        clip.setze(Some(sinus(220.0, 24_000, RATE)), f64::from(RATE))
            .is_none()
    );
    clip.setze_stimmung(clip_tonfaktor(0.5));
    let hz = frequenz(&schuss(&mut clip, 1.0, 1.0), f64::from(RATE));
    let viertelton = 220.0 * (2.0_f64).powf(0.5 / 12.0);
    assert!((hz - viertelton).abs() < 0.05, "{hz} Hz statt {viertelton}");
    // Die Kontrolle: weder die Originallage noch der ganze Halbton
    // (233,08 Hz) - beide liegen mehr als 6 Hz daneben.
    assert!((hz - 220.0).abs() > 6.0 && (hz - 233.08).abs() > 6.0);
}

/// Tonhoehe 0 gestellt klingt wie nie gestellt - auf dem ganzen Sequenzer, mit
/// Kanalzug, Fader und zwei Clips.
#[test]
fn tonhoehe_null_ist_auf_dem_sequenzer_kein_bit_unterschied() {
    let unberuehrt = ein_takt(&mut muster_von_frueher());

    let mut gestellt = muster_von_frueher();
    for i in 0..STARTSPUREN {
        gestellt.setze_clip_tonhoehe(Stimme::von_index(i), 0.0);
    }
    assert_eq!(bits(&ein_takt(&mut gestellt)), bits(&unberuehrt));

    // Hin und zurueck: Wer verstimmt und wieder auf 0 stellt, ist wieder
    // genau dort - der Faktor ist eine Konstante, kein Rechenergebnis.
    let mut zurueck = muster_von_frueher();
    zurueck.setze_clip_tonhoehe(Stimme::Bass, 7.0);
    zurueck.setze_clip_tonhoehe(Stimme::Bass, 0.0);
    assert_eq!(bits(&ein_takt(&mut zurueck)), bits(&unberuehrt));

    // Ohne sie bestuende der Test auch, wenn der Setter gar nichts taete.
    let mut verstimmt = muster_von_frueher();
    verstimmt.setze_clip_tonhoehe(Stimme::Bass, 0.01);
    assert_ne!(bits(&ein_takt(&mut verstimmt)), bits(&unberuehrt));
}

/// Ein Takt mit einem Schlag eines Sinus-Clips auf dem Bass.
fn ein_schlag(tonhoehe: f32, note: u8) -> Vec<f32> {
    let mut s = Sequenzer::neu(RATE as f32);
    s.setze_bpm(120.0);
    s.setze_schritt(Stimme::Bass, 0, true);
    s.setze_schritt_note(Stimme::Bass, 0, note);
    assert!(
        s.setze_clip(Stimme::Bass, Some(sinus(220.0, 9_000, RATE)))
            .is_none()
    );
    s.setze_clip_tonhoehe(Stimme::Bass, tonhoehe);
    ein_takt(&mut s)
}

/// Aus einem Sample wird eine Melodie: Die Schrittnote verschiebt relativ zur
/// Grundnote, und die Tonhoehe der Stimme legt sich darueber.
#[test]
fn tonhoehe_und_schrittnote_addieren_sich() {
    // +12 gestimmt und auf der Grundnote gespielt ist dasselbe wie
    // ungestimmt eine Oktave hoeher gespielt - Bit fuer Bit.
    let gestimmt = ein_schlag(12.0, BASIS_NOTE);
    let gespielt = ein_schlag(0.0, BASIS_NOTE + 12);
    assert_eq!(bits(&gestimmt), bits(&gespielt));

    // Die Kontrolle: Die Originallage ist etwas anderes, und sie steht bei
    // 220 Hz ueber die ganzen 9000 Frames.
    let original = ein_schlag(0.0, BASIS_NOTE);
    assert_ne!(bits(&gestimmt), bits(&original));
    let ende = hoerbar_bis(&original);
    assert!(ende.abs_diff(9_000) <= 2, "Originallage: {ende} Frames");
    let hz = frequenz(&original[..ende], f64::from(RATE));
    assert!((hz - 220.0).abs() < 0.1, "Originallage: {hz} Hz");

    // Eine Oktave hoeher: 440 Hz, 4500 Frames.
    let ende = hoerbar_bis(&gestimmt);
    assert!(ende.abs_diff(4_500) <= 2, "+12: {ende} Frames");
    let hz = frequenz(&gestimmt[..ende], f64::from(RATE));
    assert!((hz - 440.0).abs() < 0.5, "+12: {hz} Hz");

    // Eine Oktave tiefer: 110 Hz, 18000 Frames.
    let tief = ein_schlag(-12.0, BASIS_NOTE);
    let ende = hoerbar_bis(&tief);
    assert!(ende.abs_diff(18_000) <= 2, "-12: {ende} Frames");
    let hz = frequenz(&tief[..ende], f64::from(RATE));
    assert!((hz - 110.0).abs() < 0.1, "-12: {hz} Hz");

    // Beides zusammen: gestimmt und hoeher gespielt sind zwei Oktaven.
    let beides = ein_schlag(12.0, BASIS_NOTE + 12);
    let ende = hoerbar_bis(&beides);
    assert!(ende.abs_diff(2_250) <= 2, "+12 und +12: {ende} Frames");
    let hz = frequenz(&beides[..ende], f64::from(RATE));
    assert!((hz - 880.0).abs() < 1.0, "+12 und +12: {hz} Hz");
}

/// Der zweite Weg zum Clip: die Noteninstanz der Ereignisleitung (Piano
/// Roll, Klaviatur). Sie liest dieselbe Zahl aus demselben Clip.
#[test]
fn die_noteninstanz_der_ereignisleitung_ist_ebenso_gestimmt() {
    let spiele = |tonhoehe: f32| {
        let mut s = Sequenzer::neu(RATE as f32);
        assert!(
            s.setze_clip(Stimme::Kick, Some(sinus(220.0, 9_000, RATE)))
                .is_none()
        );
        s.setze_clip_tonhoehe(Stimme::Kick, tonhoehe);
        assert!(
            s.starte_instanz(
                Stimme::Kick,
                NotenInstanzId::legacy(Stimme::Kick.index()),
                BASIS_NOTE,
                127,
                NotenDauer::OneShot,
            )
            .is_some(),
            "die Instanz muss starten"
        );
        (0..30_000).map(|_| s.naechstes()).collect::<Vec<f32>>()
    };
    for (tonhoehe, erwartet_hz, erwartet_frames) in [
        (0.0_f32, 220.0, 9_000_usize),
        (12.0, 440.0, 4_500),
        (-12.0, 110.0, 18_000),
    ] {
        let gehoert = spiele(tonhoehe);
        let ende = hoerbar_bis(&gehoert);
        assert!(
            ende.abs_diff(erwartet_frames) <= 2,
            "{tonhoehe} Halbtoene: {ende} Frames statt {erwartet_frames}"
        );
        let hz = frequenz(&gehoert[..ende], f64::from(RATE));
        assert!(
            (hz / erwartet_hz - 1.0).abs() < 2e-3,
            "{tonhoehe} Halbtoene: {hz} Hz statt {erwartet_hz}"
        );
    }
}

/// Raster und Noteninstanz lesen einen gestimmten Clip Bit fuer Bit gleich,
/// und ein Gleiten auf eine andere Note nimmt die Stimmung mit.
#[test]
fn raster_und_noteninstanz_lesen_denselben_gestimmten_clip() {
    let mut clip = Clip::default();
    assert!(
        clip.setze(Some(sinus(311.0, 6_000, 44_100)), f64::from(RATE))
            .is_none()
    );
    clip.setze_stimmung(clip_tonfaktor(7.0));
    clip.anschlag(0.8, 1.0);
    let mut cursor = clip.neuer_abspieler(0.8, 1.0).expect("ein Clip liegt auf");
    for n in 0..2_000 {
        assert_eq!(
            clip.naechstes().to_bits(),
            clip.naechstes_fuer(&mut cursor).to_bits(),
            "Frame {n}"
        );
    }
    // Gleiten auf die Quinte: Der Schritt ist Dateirate mal Note mal Stimmung.
    cursor.setze_tonfaktor(1.5);
    let vorher = cursor.position();
    let _ = clip.naechstes_fuer(&mut cursor);
    let schritt = cursor.position() - vorher;
    let erwartet = 44_100.0 / 48_000.0 * 1.5 * clip_tonfaktor(7.0);
    assert!(
        (schritt - erwartet).abs() < 1e-9,
        "Schritt {schritt} statt {erwartet}"
    );
    // Die Kontrolle: Ohne Stimmung waere es Dateirate mal 1,5.
    assert!((schritt - 44_100.0 / 48_000.0 * 1.5).abs() > 0.1);
}

/// Die Zahl gehoert der Stimme, nicht dem Puffer - wie ihr Pegel.
#[test]
fn die_tonhoehe_ueberdauert_den_clipwechsel_und_wirkt_ab_dem_naechsten_anschlag() {
    let mut s = Sequenzer::neu(RATE as f32);
    assert_eq!(s.clip_tonfaktor_von(Stimme::Kick), 1.0, "die Vorgabe");
    s.setze_clip_tonhoehe(Stimme::Kick, 12.0);
    assert_eq!(s.clip_tonfaktor_von(Stimme::Kick), 2.0);
    assert_eq!(
        s.clip_tonfaktor_von(Stimme::Snare),
        1.0,
        "nur die genannte Stimme"
    );
    assert!(
        s.setze_clip(Stimme::Kick, Some(sinus(220.0, 1_000, RATE)))
            .is_none()
    );
    assert_eq!(s.clip_tonfaktor_von(Stimme::Kick), 2.0, "nach dem Auflegen");
    assert!(s.setze_clip(Stimme::Kick, None).is_some());
    assert_eq!(s.clip_tonfaktor_von(Stimme::Kick), 2.0, "nach dem Abnehmen");

    // Ein laufender Schuss behaelt seine Lage.
    let mut clip = Clip::default();
    assert!(
        clip.setze(Some(sinus(220.0, 4_000, RATE)), f64::from(RATE))
            .is_none()
    );
    clip.anschlag(1.0, 1.0);
    let _ = clip.naechstes();
    clip.setze_stimmung(clip_tonfaktor(12.0));
    let mut laenge = 1;
    while !clip.ruht() {
        let _ = clip.naechstes();
        laenge += 1;
    }
    assert!(
        (4_000_usize..=4_002).contains(&laenge),
        "der laufende Schuss lief {laenge} Frames, erwartet die Originallaenge 4000"
    );
}
