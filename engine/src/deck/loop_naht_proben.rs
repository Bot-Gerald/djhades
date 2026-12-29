//! Echte Stereo-PCM-Proben für die freiwillige Nahtbehandlung. Keine Klanggarantie:
//! Geprüft werden Signalstetigkeit, Grenzen und Uhr.

use super::{BLENDE_FRAMES, Deck, DeckStreamQuelle};
use crate::decode::{GeteilterTrack, TrackPuffer};
use std::sync::Arc;

const VON: u64 = 1_024;
const LAENGE: u64 = 6_144;

fn quelle(rate: u32) -> GeteilterTrack {
    // Unterschiedliche Vorzeichen, Pegel und Kanäle. Beide Enden haben
    // eine ruhige Umgebung; ihr echter Unterschied sitzt an der Loopnaht.
    let mut pcm = Vec::new();
    for i in 0..12_000u64 {
        let x = ((i as f32 - VON as f32 - 1_024.0) / 4_096.0).clamp(0.0, 1.0);
        pcm.extend_from_slice(&[0.7 - 1.2 * x, -0.25 + 0.8 * x]);
    }
    Arc::new(TrackPuffer::fuer_test(
        pcm.into_boxed_slice(),
        2,
        rate,
        12_000,
    ))
}

fn deck(quelle: GeteilterTrack, keylock: bool, pitch: f64, sanft: bool) -> Deck {
    let mut d = Deck::neu(48_000.0);
    assert!(d.lade(quelle).is_none());
    d.setze_keylock(keylock);
    d.setze_pitch(pitch);
    d.suche(VON);
    d.setze_loop(VON, VON + LAENGE);
    d.setze_loop_naht(sanft);
    d.play();
    d.huelle.setze_sofort(1.0);
    d
}

fn spruenge(d: &mut Deck) -> [f32; 2] {
    for _ in 0..18_000 {
        d.naechster_frame();
    }
    let mut vor = d.naechster_frame();
    let mut max = [0.0f32; 2];
    for _ in 0..18_000 {
        let f = d.naechster_frame();
        max[0] = max[0].max((f.0 - vor.0).abs());
        max[1] = max[1].max((f.1 - vor.1).abs());
        assert!(f.0.is_finite() && f.1.is_finite());
        // Konvexe Mischung darf gegenüber diesem tatsächlichen Material
        // weder Kanäle tauschen noch einen neuen Vollausschlag erzeugen.
        assert!(f.0.abs() < 0.71 && f.1.abs() < 0.56);
        vor = f;
    }
    max
}

#[test]
fn sanfte_loopnaht_reduziert_den_echten_stereopegelsprung_auch_unter_keylock() {
    for keylock in [false, true] {
        let q = quelle(48_000);
        let aus = spruenge(&mut deck(Arc::clone(&q), keylock, 1.0, false));
        let sanft = spruenge(&mut deck(q, keylock, 1.0, true));
        for k in 0..2 {
            assert!(aus[k] > 0.002, "Gegenfall muss die Naht sehen: {aus:?}");
            assert!(
                sanft[k] < aus[k] * 0.65,
                "Keylock {keylock}, Kanal {k}: Sanft {sanft:?}, Aus {aus:?}"
            );
        }
    }
}

#[test]
fn sanfte_loopnaht_aendert_keine_grenze_kein_frame_der_uhr_und_keine_slipzeit() {
    for rate in [44_100, 48_000, 96_000] {
        for keylock in [false, true] {
            for pitch in [0.5, 1.0, 1.5] {
                let q = quelle(rate);
                let mut a = deck(Arc::clone(&q), keylock, pitch, false);
                let mut b = deck(q, keylock, pitch, true);
                a.setze_slip(true);
                b.setze_slip(true);
                let mut anders = false;
                for _ in 0..18_000 {
                    let x = a.naechster_frame();
                    let y = b.naechster_frame();
                    assert_eq!((a.pos, a.frac.to_bits()), (b.pos, b.frac.to_bits()));
                    assert_eq!(a.slip_position(), b.slip_position());
                    assert_eq!(b.loop_grenzen(), Some((VON, VON + LAENGE)));
                    assert!(y.0.is_finite() && y.1.is_finite());
                    anders |= x != y;
                }
                assert!(
                    anders,
                    "Rate {rate}, Keylock {keylock}, Pitch {pitch}: Wirkung fehlt"
                );
                assert_eq!(b.keylock_deckel(), 0);
                assert_eq!(b.stream_unterlaeufe(), 0);
            }
        }
    }
}

#[test]
fn aus_ist_bitgleich_zur_basis_und_laufende_blende_behaelt_ihren_vertrag() {
    for keylock in [false, true] {
        let q = quelle(48_000);
        let mut basis = deck(Arc::clone(&q), keylock, 1.0, false);
        let mut rueck = deck(q, keylock, 1.0, false);
        rueck.setze_loop_naht(true);
        rueck.setze_loop_naht(false);
        for _ in 0..18_000 {
            assert_eq!(basis.naechster_frame(), rueck.naechster_frame());
        }
    }
    let mut d = deck(quelle(48_000), false, 1.0, true);
    assert!(
        (0..LAENGE + 1).any(|_| {
            d.naechster_frame();
            d.position() == VON && d.blende_rest > 0
        }),
        "der reale Wrap muss erreicht werden"
    );
    assert_eq!(d.blende_laenge, 480);
    for _ in 0..17 {
        d.naechster_frame();
    }
    let vor = (d.blende_rest, d.blende_laenge, d.blende_sanft);
    d.setze_loop_naht(false);
    assert!(!d.loop_naht_sanft());
    assert_eq!(vor, (d.blende_rest, d.blende_laenge, d.blende_sanft));
    for _ in 0..LAENGE {
        d.naechster_frame();
    }
    assert_eq!(d.blende_laenge, BLENDE_FRAMES);
    assert!(!d.blende_sanft);
}

#[test]
fn kurze_loopnaht_vergroessert_den_bestehenden_boden_nicht() {
    for keylock in [false, true] {
        let q = quelle(48_000);
        let mut a = deck(Arc::clone(&q), keylock, 2.0, false);
        let mut b = deck(q, keylock, 2.0, true);
        a.setze_loop(VON, VON + 512);
        b.setze_loop(VON, VON + 512);
        for _ in 0..6_000 {
            assert_eq!(a.naechster_frame(), b.naechster_frame());
            assert!(b.blende_laenge <= BLENDE_FRAMES);
            assert!(b.wrap_laenge <= BLENDE_FRAMES);
        }
    }
}

#[test]
fn quellenwechsel_verwirft_den_nahtmodus_auch_resident_und_stream() {
    let mut d = deck(quelle(48_000), false, 1.0, true);
    assert!(d.loop_naht_sanft());
    assert!(d.lade(quelle(44_100)).is_some());
    assert!(!d.loop_naht_sanft());
    d.setze_loop_naht(true);
    assert!(d.entlade().is_some());
    assert!(!d.loop_naht_sanft());
    d.setze_loop_naht(true);
    assert!(!d.loop_naht_sanft(), "ohne Quelle kein Modus");
    let info = crate::ressourcen::pcm_stream::Quelleninfo {
        abtastrate: 48_000,
        kanaele: 2,
        frames: Some(12_000),
    };
    let vorhalt = crate::ressourcen::pcm_stream::StreamVorhalt::neu(0, info).unwrap();
    assert!(
        d.lade_stream(Box::new(DeckStreamQuelle::neu(
            1,
            48_000,
            12_000,
            vorhalt.momentaufnahme(),
        )))
        .is_none()
    );
    assert!(!d.loop_naht_sanft());
}

#[test]
fn sanfte_loopnaht_beruehrt_den_haufen_auch_an_ratengrenzen_nicht() {
    for keylock in [false, true] {
        let mut d = deck(quelle(96_000), keylock, 1.25, true);
        crate::haufenzaehler::nullen();
        let mut summe = 0.0;
        for n in 0..12_000 {
            if n == 6_000 {
                d.setze_loop_naht(false);
            }
            let f = d.naechster_frame();
            summe += f.0 + f.1;
        }
        std::hint::black_box(summe);
        assert_eq!(
            (
                crate::haufenzaehler::rufe(),
                crate::haufenzaehler::freigegeben()
            ),
            (0, 0)
        );
    }
}
