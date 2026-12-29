use super::*;
use crate::audio::deck_rest::RestGrund;
use crate::decode::TrackPuffer;

fn quelle(frames: usize, rate: u32) -> GeteilterTrack {
    Arc::new(TrackPuffer::fuer_test(
        vec![0.25; frames * 2].into_boxed_slice(),
        2,
        rate,
        frames,
    ))
}
fn deck(frames: usize, rate: u32, geraet: f32, keylock: bool, tempo: f64) -> Deck {
    let mut d = Deck::neu(geraet);
    assert!(d.lade(quelle(frames, rate)).is_none());
    d.setze_keylock(keylock);
    d.setze_pitch(tempo);
    d.play();
    d
}
fn bis_ende(d: &mut Deck) -> u64 {
    let mut n = 0;
    while !d.am_ende() {
        let _ = d.naechster_frame();
        n += 1;
        assert!(n < 100_000, "echtes EOF muss erreicht werden");
    }
    n
}
#[test]
fn rest_entspricht_echtem_deck_eof_ueber_raten_tempi_keylock_und_bruchteile() {
    for (rate, geraet) in [
        (44_100, 48_000.0),
        (48_000, 48_000.0),
        (96_000, 48_000.0),
        (48_000, 44_100.0),
        (48_000, 96_000.0),
    ] {
        for keylock in [false, true] {
            for tempo in [0.5, 1.08, 2.0] {
                for prefix in [0, 127, 511] {
                    let mut d = deck(4_093, rate, geraet, keylock, tempo);
                    for _ in 0..prefix {
                        let _ = d.naechster_frame();
                    }
                    let rest = d.rest_ausgabe_frames().unwrap();
                    let echt = bis_ende(&mut d);
                    assert!(
                        rest.abs_diff(echt) <= 1,
                        "Rate{rate}/Gerät{geraet}/Tempo{tempo}/Keylock{keylock}/Prefix{prefix}: {rest}/{echt}"
                    );
                }
            }
        }
    }
}
#[test]
fn vorgelesenes_keylock_eof_und_neues_tempo_behalten_582_echte_restausgaben() {
    let mut d = deck(4_093, 48_000, 48_000.0, true, 1.0);
    for _ in 0..3_001 {
        let _ = d.naechster_frame();
    }
    assert!(d.keylock_quellende.is_some());
    assert_eq!(
        d.position(),
        4_093,
        "Anzeige ist bereits am EOF und kein Restorakel"
    );
    d.setze_pitch(2.0);
    assert_eq!(d.rest_ausgabe_frames(), Ok(582));
    assert_eq!(bis_ende(&mut d), 582);
}
#[test]
fn pause_loop_slip_seek_und_pcm_warten_sind_ausdruecklich_ungueltig() {
    let mut d = deck(4_093, 48_000, 48_000.0, true, 1.0);
    for _ in 0..100 {
        let _ = d.naechster_frame();
    }
    let vorher = d.rest_ausgabe_frames().unwrap();
    d.pause();
    assert_eq!(d.rest_ausgabe_frames(), Err(RestGrund::Pause));
    d.play();
    assert_eq!(d.rest_ausgabe_frames(), Ok(vorher));
    d.setze_loop(0, 2_000);
    assert_eq!(d.rest_ausgabe_frames(), Err(RestGrund::Loop));
    d.loop_aus();
    d.setze_slip(true);
    assert_eq!(d.rest_ausgabe_frames(), Err(RestGrund::Slip));
    d.setze_slip(false);
    // Gezielter lokaler Übergangszustand: kein Ziel wird als schon gehörte Position benutzt.
    d.sprung_ziel = Some(2_000);
    assert_eq!(d.rest_ausgabe_frames(), Err(RestGrund::Seek));
    d.sprung_ziel = None;
    d.luecke_frames = 1;
    assert_eq!(d.rest_ausgabe_frames(), Err(RestGrund::PcmWarten));
    d.luecke_frames = 0;
    d.suche(1_025);
    assert!(d.rest_ausgabe_frames().unwrap() > 0);
    let echt = bis_ende(&mut d);
    assert!(echt > 0);
    assert_eq!(d.rest_ausgabe_frames(), Err(RestGrund::Ende));
}
fn stream(generation: u64, epoche: u64) -> Box<DeckStreamQuelle> {
    use crate::ressourcen::pcm_stream::{Quelleninfo, StreamVorhalt};
    let info = Quelleninfo {
        abtastrate: 48_000,
        kanaele: 2,
        frames: Some(96_000),
    };
    let mut vorhalt = StreamVorhalt::neu(0, info).unwrap();
    while vorhalt.steuerung_mut().epoche() < epoche {
        let p = vorhalt.steuerung_mut().springen(0);
        vorhalt.plan_uebernehmen(&p);
    }
    Box::new(DeckStreamQuelle::neu(
        generation,
        48_000,
        96_000,
        vorhalt.momentaufnahme(),
    ))
}
#[test]
fn quellenepoche_wechselt_auch_bei_gleicher_laenge_nur_fuer_angewendete_quellen() {
    let mut d = deck(4_093, 48_000, 48_000.0, false, 1.0);
    let a = d.quellen_epoche();
    drop(d.lade(quelle(4_093, 48_000)));
    assert_ne!(d.quellen_epoche(), a);
    drop(d.lade_stream(stream(1, 0)));
    let b = d.quellen_epoche();
    drop(d.aktualisiere_stream(stream(1, 1)));
    assert_eq!(d.quellen_epoche(), b);
    drop(d.lade_stream(stream(1, 2)));
    assert_eq!(
        d.quellen_epoche(),
        b,
        "veraltete Quelle wird nicht angewendet"
    );
    d.play();
    assert_eq!(d.rest_ausgabe_frames(), Err(RestGrund::PcmWarten));
    let _ = d.naechster_frame();
    assert_eq!(d.rest_ausgabe_frames(), Err(RestGrund::PcmWarten));
    drop(d.entlade());
    assert_ne!(d.quellen_epoche(), b);
    assert_eq!(d.rest_ausgabe_frames(), Err(RestGrund::KeineQuelle));
}
#[test]
fn restzugriff_und_wsola_restblock_beruehren_den_haufen_nicht() {
    let mut d = deck(4_093, 44_100, 48_000.0, true, 1.08);
    for _ in 0..128 {
        let _ = d.naechster_frame();
    }
    crate::haufenzaehler::nullen();
    for _ in 0..1_024 {
        let _ = std::hint::black_box(d.rest_ausgabe_frames());
        let _ = d.naechster_frame();
    }
    assert_eq!(
        (
            crate::haufenzaehler::rufe(),
            crate::haufenzaehler::freigegeben()
        ),
        (0, 0)
    );
}
