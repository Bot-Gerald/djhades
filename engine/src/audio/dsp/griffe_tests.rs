//! Die Griffe: Ruhe ist bitgleich, nichts knackt, der Takt stimmt auf den Frame.

use super::*;
use std::hint::black_box;

const RATE: f32 = 48_000.0;
/// 174 BPM: ein Schlag ist keine ganze Zahl von Frames.
const SCHLAG: f64 = 48_000.0 * 60.0 / 174.0;

fn druck(griff: Griff) -> GriffDruck {
    GriffDruck {
        griff,
        staerke: 1.0,
        muster: 0,
        start: GriffStart::Sofort,
        schlaege: 0.0,
    }
}

fn sinus(n: usize) -> f32 {
    0.5 * (2.0 * PI * 220.0 * (n % 48_000) as f32 / RATE).sin()
}

/// Rauschen, das man an seinem Wert wiedererkennt.
fn rauschen(n: usize) -> f32 {
    let mut x = (n as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x1234_5678;
    x ^= x >> 29;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 32;
    (x as u32 as f32 / u32::MAX as f32) - 0.5
}

/// Ein Lauf ab Frame 0 (dort liegt eine Eins): drückt bei `an`, löst bei `aus`.
fn lauf(
    griffe: &mut Griffe,
    n: usize,
    ein: impl Fn(usize) -> f32,
    an: (usize, &[GriffDruck]),
    aus: usize,
) -> Vec<f32> {
    griffe.setze_takt(0.0, SCHLAG);
    (0..n)
        .map(|i| {
            if i == an.0 {
                for d in an.1 {
                    griffe.druecke(*d);
                }
            }
            if i == aus {
                griffe.loese_alle();
            }
            let x = ein(i);
            griffe.schritt(x, -x).0
        })
        .collect()
}

#[test]
fn griffe_ruhe_ist_bitgleich_und_kommt_wieder() {
    let mut g = Griffe::neu(RATE);
    for n in 0..20_000 {
        let (l, r) = (rauschen(n), rauschen(n + 7));
        let (a, b) = g.schritt(l, r);
        assert_eq!((a.to_bits(), b.to_bits()), (l.to_bits(), r.to_bits()));
    }
    for griff in Griff::ALLE {
        g.druecke(druck(griff));
        let mut anders = 0;
        for n in 0..60_000 {
            let x = rauschen(n);
            anders += usize::from(g.schritt(x, x).0 != x);
        }
        assert!(anders > 1_000, "{griff:?} hat nichts getan");
        g.loese(griff);
        assert_eq!(g.maske(), 0);
        let mut n = 0;
        while !g.ruht() {
            g.schritt(0.3, -0.3);
            n += 1;
            assert!(n < 48_000 * 12, "{griff:?} kommt nicht zur Ruhe");
        }
        for n in 0..500 {
            let x = rauschen(n);
            assert_eq!(g.schritt(x, x).0.to_bits(), x.to_bits(), "{griff:?}");
        }
    }
}

#[test]
fn griffe_beginn_und_ende_ohne_sprung() {
    // Der Sinus selbst bewegt sich um 0,0144 je Frame; ein Sprung über −30 dB wäre 0,0316.
    let grenze = 0.0316;
    for griff in Griff::ALLE {
        for an in [30_000usize, 33_103, 41_379] {
            for dauer in [900usize, 9_000, 40_000] {
                let mut g = Griffe::neu(RATE);
                let aus = an + dauer;
                let y = lauf(&mut g, aus + 30_000, sinus, (an, &[druck(griff)]), aus);
                for (i, w) in y.windows(2).enumerate() {
                    // Beim Zerlegen sind die Stufen der Klang, beim Drop Rauschen und Wirbel: Dort zählen nur Anfang und Ende selbst.
                    let gehalten = matches!(griff, Griff::Zerlegen | Griff::Drop)
                        && i > an + 24
                        && i + 24 < aus + 384;
                    let d = (w[1] - w[0]).abs();
                    assert!(
                        gehalten || d < grenze,
                        "{griff:?} an {an} dauer {dauer}: {d} bei {}",
                        i as i64 - an as i64
                    );
                }
                assert!(
                    y.iter().all(|x| x.is_finite() && x.abs() < 1.6),
                    "{griff:?}"
                );
            }
        }
    }
}

#[test]
fn griffe_stottern_liegt_auf_den_frame() {
    for (griff, teil) in [
        (Griff::Stottern4, 1.0),
        (Griff::Stottern8, 0.5),
        (Griff::Stottern16, 0.25),
        (Griff::Stottern32, 0.125),
        (Griff::Stottern8t, 1.0 / 3.0),
        (Griff::Stottern16t, 1.0 / 6.0),
    ] {
        let mut g = Griffe::neu(RATE);
        let an = 50_000usize;
        let n = an + 120_000;
        let y = lauf(&mut g, n, rauschen, (an, &[druck(griff)]), usize::MAX);
        let laenge = teil * SCHLAG;
        let erste = (an as f64 / laenge).floor();
        let start = (erste * laenge).round() as usize;
        for runde in 1..(110_000.0 / laenge) as usize {
            let von = ((erste + runde as f64) * laenge).round() as usize;
            // Schon der Anschlag auf der Grenze ist ganz.
            for k in 0..(laenge as usize - 200) {
                let (ist, soll) = (y[von + k], rauschen(start + k));
                assert!(
                    (ist - soll).abs() < 1e-5,
                    "{griff:?} Runde {runde} Frame {k}: {ist} statt {soll}"
                );
            }
        }
    }
}

#[test]
fn griffe_laengenwechsel_behaelt_den_anschlag() {
    // 1/4 ab 50000 gehalten, bei 90000 auf 1/8 gewechselt: dieselbe Scheibe, halb so lang.
    let mut g = Griffe::neu(RATE);
    g.setze_takt(0.0, SCHLAG);
    let (an, wechsel) = (50_000usize, 90_000usize);
    let start = ((an as f64 / SCHLAG).floor() * SCHLAG).round() as usize;
    let y: Vec<f32> = (0..160_000)
        .map(|i| {
            if i == an {
                g.druecke(druck(Griff::Stottern4));
            }
            if i == wechsel {
                g.loese(Griff::Stottern4);
                g.druecke(druck(Griff::Stottern8));
            }
            g.schritt(rauschen(i), 0.0).0
        })
        .collect();
    let laenge = SCHLAG * 0.5;
    for feld in (wechsel as f64 / laenge).ceil() as usize + 1..(155_000.0 / laenge) as usize {
        let von = (feld as f64 * laenge).round() as usize;
        for k in 0..laenge as usize - 200 {
            assert!(
                (y[von + k] - rauschen(start + k)).abs() < 1e-5,
                "Feld {feld} Frame {k}"
            );
        }
    }
}

/// So kommt ein Wechsel vom Server: Takt und Druck im selben Block, und erst am Blockanfang gilt der Takt. Was klingt,
/// blendet aus — mit und ohne vorheriges Loslassen.
#[test]
fn griffe_wechsel_mit_dem_takt_im_selben_block_springt_nicht() {
    let grenze = 0.0316;
    let paare = [
        (Griff::Stottern4, Griff::Stottern8),
        (Griff::Stottern8, Griff::Stottern16),
        (Griff::Stottern8, Griff::Rueckwaerts),
        (Griff::Stottern4, Griff::Bandstopp),
        (Griff::Rueckwaerts, Griff::Stottern8),
        (Griff::Anlauf, Griff::Stottern4),
        (Griff::Stottern8, Griff::Stottern8),
    ];
    for (erst, dann) in paare {
        for vorher_los in [false, true] {
            for wechsel in [71_003usize, 74_440, 79_991] {
                let mut g = Griffe::neu(RATE);
                let ab = g.ring.t;
                let druecke = |g: &mut Griffe, i: usize, griff: Griff| {
                    let lage = (i as f64 / SCHLAG).rem_euclid(TAKT);
                    g.setze_takt_bei(ab + i as u64, lage, SCHLAG);
                    g.druecke(druck(griff));
                    g.beginne_block(ab + i as u64);
                };
                let mut vor = 0.0f32;
                for i in 0..130_000usize {
                    if i == 41_379 {
                        druecke(&mut g, i, erst);
                    }
                    if i == wechsel {
                        if vorher_los || erst == dann {
                            g.loese(erst);
                        }
                        druecke(&mut g, i, dann);
                    }
                    let y = g.schritt(sinus(i), 0.0).0;
                    let d = (y - vor).abs();
                    assert!(
                        i == 0 || d < grenze,
                        "{erst:?} nach {dann:?} (los {vorher_los}) bei {wechsel}: {d} in Frame {i}"
                    );
                    vor = y;
                }
            }
        }
    }
}

/// Wer den Wechsel sofort wieder loslässt, hört am Ende das Original und keine hängende Scheibe.
#[test]
fn griffe_ein_kurzer_tipp_beim_wechsel_haengt_nicht() {
    let mut g = Griffe::neu(RATE);
    let ab = g.ring.t;
    for i in 0..120_000usize {
        if i == 41_379 {
            g.setze_takt_bei(ab + i as u64, (i as f64 / SCHLAG).rem_euclid(TAKT), SCHLAG);
            g.druecke(druck(Griff::Stottern8));
            g.beginne_block(ab + i as u64);
        }
        if i == 80_000 {
            g.loese(Griff::Stottern8);
            g.setze_takt_bei(ab + i as u64, (i as f64 / SCHLAG).rem_euclid(TAKT), SCHLAG);
            g.druecke(druck(Griff::Stottern16));
            g.beginne_block(ab + i as u64);
            g.loese(Griff::Stottern16);
        }
        let x = rauschen(i);
        let y = g.schritt(x, x).0;
        assert!(i < 82_000 || y.to_bits() == x.to_bits(), "Frame {i}");
    }
    assert!(g.ruht());
}

/// Würfe so schnell, wie ein Finger tippt: Keiner schneidet einem früheren hörbar den Schwanz ab.
#[test]
fn griffe_schnelle_wuerfe_klingen_aus() {
    // Ein tiefer Ton, damit ein Abriss steiler ist als alles, was die Mischung selbst tut.
    let ton = |n: usize| 0.5 * (2.0 * PI * 55.0 * n as f32 / RATE).sin();
    for ab in [50_000usize, 50_140, 50_290, 50_430, 50_570] {
        let mut g = Griffe::neu(RATE);
        g.setze_takt(0.0, SCHLAG);
        let mut vor = 0.0f32;
        for i in 0..100_000usize {
            for an in [0usize, 5_000, 10_000, 15_000].map(|k| ab + k) {
                if i == an {
                    g.druecke(druck(Griff::Echowurf));
                }
                if i == an + 2_000 {
                    g.loese(Griff::Echowurf);
                }
            }
            let y = g.schritt(ton(i), 0.0).0;
            let d = (y - vor).abs();
            assert!(i == 0 || d < 0.02, "ab {ab}: {d} in Frame {i}");
            vor = y;
        }
    }
}

/// Eine Scheibe, die länger gehalten wird, als der Ring reicht, hinterlässt eine Lücke. Was danach kommt, spielt dort
/// das Original weiter, statt auf null zu schalten; ein Echo wartet, bis es einen Schlag zu werfen hat.
#[test]
fn griffe_nach_langem_stottern_springt_nichts() {
    let lang = 300_000usize;
    for dann in [
        Griff::Rueckwaerts,
        Griff::Bandstopp,
        Griff::Anlauf,
        Griff::Echowurf,
        Griff::Stottern8,
    ] {
        let mut g = Griffe::neu(RATE);
        g.setze_takt(0.0, SCHLAG);
        let (an, wechsel) = (41_379usize, 41_379 + lang);
        let mut vor = 0.0f32;
        let mut leise = 0usize;
        for i in 0..wechsel + 120_000 {
            if i == an {
                g.druecke(druck(Griff::Stottern8));
            }
            if i == wechsel {
                assert!(g.ring.steht, "der Ring müsste stehen");
                g.loese(Griff::Stottern8);
                g.druecke(druck(dann));
            }
            let y = g.schritt(sinus(i), 0.0).0;
            let d = (y - vor).abs();
            // Das Echo mischt zwei Würfe und ein Original: etwas steiler als der Sinus allein.
            assert!(i == 0 || d < 0.05, "{dann:?}: {d} in Frame {i}");
            vor = y;
            // Im ersten Achtel danach ist etwas zu hören, kein Loch.
            if (wechsel + 1_000..wechsel + 7_000).contains(&i) {
                leise += usize::from(y.abs() < 1e-4);
            }
        }
        assert!(
            leise < 600,
            "{dann:?}: {leise} stille Frames nach dem Wechsel"
        );
    }
}

/// Ein kranker Frame im Vorbeigehen landet nicht im Ring, wo ihn ein Echo fände.
#[test]
fn griffe_ein_kranker_frame_vergiftet_kein_echo() {
    let mut g = Griffe::neu(RATE);
    g.setze_takt(0.0, SCHLAG);
    for i in 0..90_000usize {
        if i == 41_379 {
            g.druecke(druck(Griff::Echowurf));
        }
        let x = if i == 35_000 { f32::NAN } else { sinus(i) };
        let y = g.schritt(x, x).0;
        assert!(i == 35_000 || y.is_finite(), "Frame {i}");
    }
}

#[test]
fn griffe_rueckwaerts_und_anlauf_lesen_die_richtige_stelle() {
    let mut g = Griffe::neu(RATE);
    let an = 60_000usize;
    let y = lauf(
        &mut g,
        an + 9_000,
        rauschen,
        (an, &[druck(Griff::Rueckwaerts)]),
        usize::MAX,
    );
    for k in 1_000..6_000 {
        assert!((y[an + k] - rauschen(an - 1 - k)).abs() < 1e-5, "Frame {k}");
    }
    // Der Anlauf liegt danach genau einen Schlag zurück.
    let mut g = Griffe::neu(RATE);
    let y = lauf(
        &mut g,
        an + 90_000,
        sinus,
        (an, &[druck(Griff::Anlauf)]),
        usize::MAX,
    );
    let zurueck = SCHLAG.round() as usize;
    for (i, ist) in y[..an + 80_000].iter().enumerate().skip(an + 60_000) {
        let soll = sinus(i - zurueck);
        assert!((ist - soll).abs() < 1e-3, "Frame {i}: {ist} statt {soll}");
    }
}

#[test]
fn griffe_bezug_auf_den_geraeteframe() {
    let mut g = Griffe::neu(RATE);
    for n in 0..30_000 {
        g.schritt(rauschen(n), 0.0);
    }
    g.setze_takt_bei(1_000, 0.0, 6_000.0);
    g.druecke(GriffDruck {
        start: GriffStart::Schlag,
        ..druck(Griff::Stottern8)
    });
    g.beginne_block(1_700);
    // Der nächste Schlag liegt 5300 Frames nach dem Blockanfang; ab dann noch 3000 Original, dann die Wiederholung.
    let y: Vec<f32> = (30_000..45_000)
        .map(|n| g.schritt(rauschen(n), 0.0).0)
        .collect();
    for k in 0..2_700 {
        assert_eq!(y[5_300 + k], rauschen(35_300 + k), "Original {k}");
        assert!(
            (y[8_300 + k] - rauschen(35_300 + k)).abs() < 1e-5,
            "Runde 1, {k}"
        );
    }
}

#[test]
fn griffe_hoechstens_drei_und_loesen_sich_selbst() {
    let mut g = Griffe::neu(RATE);
    g.setze_takt(0.0, 24_000.0);
    for griff in [
        Griff::Takttor,
        Griff::Tauchgang,
        Griff::Zerlegen,
        Griff::Stottern8,
    ] {
        g.druecke(druck(griff));
        g.schritt(0.0, 0.0);
    }
    assert_eq!(g.maske().count_ones(), 3);
    assert_eq!(
        g.maske() >> Griff::Takttor as u32 & 1,
        0,
        "der älteste ging"
    );
    g.loese_alle();
    let mut g = Griffe::neu(RATE);
    g.setze_takt(0.0, 24_000.0);
    g.druecke(GriffDruck {
        schlaege: 2.0,
        ..druck(Griff::Takttor)
    });
    let mut n = 0;
    while g.maske() != 0 {
        g.schritt(0.1, 0.1);
        n += 1;
    }
    assert_eq!(n, 48_001, "gelöst im Frame 48000");
}

#[test]
fn griffe_tor_haelt_den_anschlag_ganz() {
    for muster in 0..TORMUSTER as u8 {
        let mut g = Griffe::neu(RATE);
        g.setze_takt(0.0, 24_000.0);
        g.druecke(GriffDruck {
            muster,
            ..druck(Griff::Takttor)
        });
        let y: Vec<f32> = (0..192_000).map(|_| g.schritt(0.5, 0.5).0).collect();
        let (zu, auf) = y.iter().skip(96_000).fold((0, 0), |(z, a), x| {
            (z + usize::from(*x < 0.01), a + usize::from(*x > 0.49))
        });
        assert!(
            zu > 10_000 && auf > 10_000,
            "Muster {}: zu {zu}, auf {auf}",
            muster + 1
        );
        for (i, stufe) in TORE[usize::from(muster)].0.iter().enumerate() {
            if *stufe == 1.0 {
                let x = y[96_000 + i * 6_000];
                assert!(x > 0.495, "Muster {} Schritt {}: {x}", muster + 1, i + 1);
            }
        }
    }
}

#[test]
fn griffe_eis_steht_und_bleibt_im_zaum() {
    let mut g = Griffe::neu(RATE);
    g.setze_takt(0.0, 22_500.0);
    g.druecke(druck(Griff::Hoehenflug));
    let mut pegel = Vec::new();
    for sekunde in 0..10 {
        let mut summe = 0.0f64;
        for n in 0..48_000 {
            let x = if sekunde < 3 { rauschen(n) } else { 0.0 };
            let y = g.schritt(x, x).0;
            assert!(y.is_finite() && y.abs() < 1.5);
            summe += f64::from(y * y);
        }
        pegel.push((summe / 48_000.0).sqrt());
    }
    assert!(pegel[5] > 0.005, "das Eis klingt: {pegel:?}");
    assert!(
        (pegel[9] / pegel[5] - 1.0).abs() < 0.3,
        "das Eis steht: {pegel:?}"
    );
}

/// Ein Griff, den jemand über Stille hält, rechnet nicht mit subnormalen Resten weiter.
#[test]
fn griffe_ueber_stille_hinterlassen_nichts_subnormales() {
    for griff in Griff::ALLE {
        for staerke in [0.0, 1.0] {
            let mut g = Griffe::neu(RATE);
            g.setze_takt(0.0, SCHLAG);
            g.druecke(GriffDruck {
                staerke,
                ..druck(griff)
            });
            for n in 0..36_000 {
                let x = if n < 6_000 { rauschen(n) } else { 0.0 };
                g.schritt(x, -x);
            }
            // Direkt nach dem Räumen: Es läuft alle 64 Frames.
            while g.ring.t & 63 != 1 {
                g.schritt(0.0, 0.0);
            }
            let filter = g.tief.iter().chain(&g.hoch).chain(&g.zerleger.vor);
            let zustaende = filter
                .flat_map(|f| f.a.into_iter().chain(f.b))
                .chain(
                    g.wuerfe
                        .iter()
                        .flat_map(|w| w.dunkel.into_iter().chain(w.duenn)),
                )
                .chain(
                    g.hall
                        .leitungen
                        .iter()
                        .flat_map(|l| l.puffer.iter().copied()),
                )
                .chain(g.hall.daempfer)
                .chain(g.halte.iter().map(|h| h.staerke))
                .chain([g.eis]);
            assert_eq!(
                zustaende.filter(|z| z.is_subnormal()).count(),
                0,
                "{griff:?}, Stärke {staerke}"
            );
        }
    }
    // Kontrolle: Ohne das Räumen bleibt in einem Filter ein Rest liegen.
    let w = Beiwert::neu(2_000.0, 0.72, RATE);
    let mut f = Filter::default();
    f.schritt([1.0, -1.0], w);
    let mut rest = false;
    for _ in 0..20_000 {
        f.schritt([0.0; 2], w);
        rest |= f.a.iter().chain(&f.b).any(|z| z.is_subnormal());
    }
    assert!(rest, "die Kontrolle zeigt keinen Rest");
    f.raeume();
    assert_eq!((f.a, f.b), ([0.0; 2], [0.0; 2]));
}

/// Messlauf: Nanosekunden je Frame in Ruhe, mit dem teuersten Griff und mit drei
/// Griffen. Von Hand mit `--ignored --nocapture`.
#[test]
#[ignore = "Messlauf"]
fn griffe_kosten() {
    let miss = |name: &str, griffe: &[Griff]| {
        let mut g = Griffe::neu(RATE);
        for griff in griffe {
            g.druecke(druck(*griff));
        }
        let n = 480_000;
        let start = std::time::Instant::now();
        let mut s = 0.0;
        for i in 0..n {
            s += g.schritt(black_box(sinus(i & 1023)), 0.1).0;
        }
        black_box(s);
        println!(
            "{name}: {:.1} ns je Frame",
            start.elapsed().as_nanos() as f64 / n as f64
        );
    };
    miss("Ruhe", &[]);
    for griff in Griff::ALLE {
        miss(&format!("{griff:?}"), &[griff]);
    }
    miss(
        "Stottern + Tauchgang + Höhenflug",
        &[Griff::Stottern8, Griff::Tauchgang, Griff::Hoehenflug],
    );
}

#[test]
fn griffe_rechnen_ohne_haufen() {
    let mut g = Griffe::neu(RATE);
    crate::haufenzaehler::nullen();
    for (i, griff) in Griff::ALLE.into_iter().enumerate() {
        g.setze_takt_bei(1_000, 0.5, 22_000.0);
        g.beginne_block(1_200);
        g.druecke(GriffDruck {
            schlaege: 0.5,
            ..druck(griff)
        });
        for n in 0..4_000 {
            g.schritt(sinus(n), sinus(n));
        }
        if i % 3 == 0 {
            g.loese_alle();
        }
        g.stille(480);
    }
    assert_eq!(
        (
            crate::haufenzaehler::rufe(),
            crate::haufenzaehler::freigegeben()
        ),
        (0, 0)
    );
}

/// Im Mixer: Ein Griff am Pult ändert die Summe, und danach steht dort wieder dasselbe wie ohne ihn.
#[test]
fn griffe_am_pult_im_mixer() {
    use crate::audio::engine::Mixer;
    use crate::commands::AudioBefehl;
    let mut mit = Mixer::neu(RATE);
    let mut ohne = Mixer::neu(RATE);
    for m in [&mut mit, &mut ohne] {
        assert!(m.befehl(AudioBefehl::TestTon(true)).is_none());
    }
    let mut a = vec![0.0f32; 960];
    let mut b = vec![0.0f32; 960];
    let mut groesste = [0.0f32; 3];
    for block in 0..400 {
        if block == 100 {
            let ort = GriffOrt::Pult;
            assert!(
                mit.befehl(AudioBefehl::GriffTaktFrei { ort, bpm: 128.0 })
                    .is_none()
            );
            assert!(
                mit.befehl(AudioBefehl::GriffDruecken(ort, druck(Griff::Takttor)))
                    .is_none()
            );
        }
        if block == 200 {
            assert_eq!(mit.griffmasken(), [0, 1 << Griff::Takttor as u16]);
            assert!(mit.befehl(AudioBefehl::GriffLoesen(None, None)).is_none());
            assert_eq!(mit.griffmasken(), [0, 0]);
        }
        mit.rendere(&mut a, 2);
        ohne.rendere(&mut b, 2);
        let teil = match block {
            0..100 => 0,
            100..200 => 1,
            _ => 2,
        };
        if !(200..300).contains(&block) {
            for (x, y) in a.iter().zip(&b) {
                groesste[teil] = groesste[teil].max((x - y).abs());
            }
        }
    }
    assert_eq!(groesste[0], 0.0, "ohne Griff bitgleich");
    assert!(groesste[1] > 0.05, "der Griff wirkt: {groesste:?}");
    assert!(groesste[2] < 1e-5, "danach wie ohne: {groesste:?}");
}
