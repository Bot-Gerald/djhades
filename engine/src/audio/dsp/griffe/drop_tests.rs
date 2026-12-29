//! Der Drop: Er landet auf dem Frame der Eins, davor ist es still, danach steht das Original.

use super::super::{Griff, GriffDruck, GriffStart, Griffe};
use super::*;

const RATE: f32 = 48_000.0;
/// 142 BPM: Ein Schlag ist keine ganze Zahl von Frames.
const SCHLAG: f64 = 48_000.0 * 60.0 / 142.0;
/// Danach ist jede Blende vorbei.
const BLENDE: usize = 900;

fn druck(start: GriffStart, staerke: f32) -> GriffDruck {
    GriffDruck {
        griff: Griff::Drop,
        staerke,
        muster: 0,
        start,
        schlaege: 0.0,
    }
}

/// Rauschen, das man an seinem Wert wiedererkennt.
fn rauschen(n: usize) -> f32 {
    let mut x = (n as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x1234_5678;
    x ^= x >> 29;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 32;
    (x as u32 as f32 / u32::MAX as f32) - 0.5
}

/// Je Schlag eine Kick: ein fallender Ton mit der Anfangsphase `phase`.
fn kick(n: usize, phase: f32) -> f32 {
    let s = (n as f64 % SCHLAG) as f32 / RATE;
    0.8 * (phase + 2.0 * PI * (50.0 * s + 3.0 * (1.0 - (-s / 0.03).exp()))).sin()
        * (-s / 0.12).exp()
}

/// Frame 0 liegt auf einer Eins. Gedrückt wird bei `an`, gelandet bei `los` (beides in Schlägen).
fn lauf(
    g: &mut Griffe,
    n: usize,
    ein: impl Fn(usize) -> f32,
    staerke: f32,
    an: f64,
    los: f64,
) -> Vec<f32> {
    g.setze_takt(0.0, SCHLAG);
    let bei = |lage: f64| (lage * SCHLAG).round() as usize;
    (0..n)
        .map(|i| {
            if i == bei(an) {
                g.druecke(druck(GriffStart::Sofort, staerke));
            }
            if i == bei(los) {
                g.druecke(druck(GriffStart::Takt, staerke));
            }
            let x = ein(i);
            g.schritt(x, x).0
        })
        .collect()
}

/// Die Eins, auf der ein Loslassen bei `los` landet.
fn eins_nach(los: f64) -> usize {
    (((los + FRIST) / TAKT - 1e-6).ceil() * TAKT * SCHLAG).round() as usize
}

/// Hundert Lagen des Loslassens über mehr als einen Takt. Mit Stärke null schlägt nichts ein: Dann muss vom Frame der Eins an
/// jedes Bit das Original sein, und davor ist es still.
#[test]
fn drop_landet_auf_dem_frame_der_eins() {
    let auf = (AUF_MS * RATE / 1000.0) as usize + 1;
    let zu = (ZU_MS * RATE / 1000.0) as usize + 2;
    for i in 0..100 {
        let los = 0.7 + f64::from(i) * 0.0431;
        let eins = eins_nach(los);
        let losgelassen = (los * SCHLAG).round() as usize;
        let mut g = Griffe::neu(RATE);
        let y = lauf(&mut g, eins + 3_000, rauschen, 0.0, 0.31, los);
        let still = (eins - SCHLAG.round() as usize).max(losgelassen + zu);
        assert!(eins - losgelassen >= (FRIST * SCHLAG) as usize - 1);
        for (n, x) in y.iter().enumerate().take(eins - auf).skip(still + 1) {
            assert!(
                x.abs() < 0.001,
                "Lage {los:.3}: {x} in Frame {n}, Eins {eins}"
            );
        }
        assert!(
            y[losgelassen.saturating_sub(400)..losgelassen]
                .iter()
                .any(|x| x.abs() > 0.02),
            "Lage {los:.3}: vor dem Loslassen klingt etwas"
        );
        for (n, x) in y.iter().enumerate().skip(eins) {
            assert_eq!(
                x.to_bits(),
                rauschen(n).to_bits(),
                "Lage {los:.3} Frame {n}, Eins {eins}"
            );
        }
        assert_eq!(g.maske(), 0);
    }
}

/// Andere Geräte und andere Tempi: Auch dort stimmt der Frame, und auch nach zehn Takten Halten, wenn der Ring längst steht.
#[test]
fn drop_landet_bei_jeder_rate_und_jedem_tempo() {
    for (rate, bpm, takte) in [
        (44_100.0f32, 62.0f64, 1.0),
        (44_100.0, 128.0, 1.0),
        (96_000.0, 199.0, 1.0),
        (96_000.0, 128.0, 1.0),
        (48_000.0, 142.0, 10.0),
    ] {
        let schlag = f64::from(rate) * 60.0 / bpm;
        let bei = |lage: f64| (lage * schlag).round() as usize;
        let eins = bei(4.0 * takte + 4.0);
        let mut g = Griffe::neu(rate);
        g.setze_takt(0.0, schlag);
        for n in 0..eins + 2_000 {
            if n == bei(0.3) {
                g.druecke(druck(GriffStart::Sofort, 0.0));
            }
            if n == bei(4.0 * takte + 2.4) {
                g.druecke(druck(GriffStart::Takt, 0.0));
            }
            let x = rauschen(n);
            let y = g.schritt(x, x).0;
            if n > bei(4.0 * takte + 3.1) && n + (rate * 0.003) as usize <= eins {
                assert!(y.abs() < 0.001, "{rate} Hz, {bpm} BPM: {y} in Frame {n}");
            }
            if n >= eins {
                assert_eq!(y.to_bits(), x.to_bits(), "{rate} Hz, {bpm} BPM, Frame {n}");
            }
        }
        assert_eq!(g.maske(), 0);
    }
}

/// Unter 60 BPM rechnen die Griffe mit halben Schlägen. Gelandet wird trotzdem auf der Eins: Der letzte halbe Schlag davor ist
/// still, und erst dann steht das Original. Auf der Drei gelandet wäre dort schon wieder Musik.
#[test]
fn drop_landet_an_einem_langsamen_deck_auf_der_eins() {
    let schlag = f64::from(RATE) * 60.0 / 56.0;
    let bei = |lage: f64| (lage * schlag).round() as usize;
    for i in 0..16 {
        let los = 0.9 + f64::from(i) * 0.25;
        let eins = bei(((los + FRIST / 2.0) / TAKT - 1e-6).ceil() * TAKT);
        let still = (eins - bei(0.5)).max(bei(los) + (ZU_MS * RATE / 1000.0) as usize + 2);
        let mut g = Griffe::neu(RATE);
        g.setze_takt(0.0, schlag);
        for n in 0..eins + 2_000 {
            if n == bei(0.3) {
                g.druecke(druck(GriffStart::Sofort, 0.0));
            }
            if n == bei(los) {
                g.druecke(druck(GriffStart::Takt, 0.0));
            }
            let x = rauschen(n);
            let y = g.schritt(x, x).0;
            if n > still + 1 && n + (RATE * 0.003) as usize <= eins {
                assert!(y.abs() < 0.001, "Lage {los}: {y} in Frame {n}, Eins {eins}");
            }
            if n >= eins {
                assert_eq!(y.to_bits(), x.to_bits(), "Lage {los}, Frame {n}");
            }
        }
        assert_eq!(g.maske(), 0);
    }
}

/// Mit voller Stärke klingt der Einschlag ab der Eins, und nach [`EINSCHLAG_S`] ist die Summe wieder Bit für Bit das Original.
#[test]
fn drop_schlaegt_ein_und_ist_dann_vorbei() {
    let eins = eins_nach(5.2);
    let vorbei = eins + (EINSCHLAG_S * RATE) as usize + 1;
    let mut g = Griffe::neu(RATE);
    let y = lauf(&mut g, vorbei + 4_000, rauschen, 1.0, 0.31, 5.2);
    let anders = |von: usize, bis: usize| {
        (von..bis)
            .filter(|n| (y[*n] - rauschen(*n)).abs() > 0.01)
            .count()
    };
    assert!(anders(eins, eins + 480) > 200, "der Schlag");
    assert!(anders(eins + 24_000, eins + 30_000) > 500, "das Ausklingen");
    for (n, x) in y.iter().enumerate().skip(vorbei) {
        assert_eq!(x.to_bits(), rauschen(n).to_bits(), "Frame {n}");
    }
    assert!(g.ruht());
}

/// Die Spitze der Musik ist die Decke, beim Aufbau wie beim Einschlag.
#[test]
fn drop_bleibt_unter_der_spitze_der_musik() {
    let mut g = Griffe::neu(RATE);
    let ein = |n: usize| kick(n, 0.0) + 0.05 * rauschen(n);
    let y = lauf(&mut g, (28.0 * SCHLAG) as usize, ein, 1.0, 3.8, 22.3);
    let spitze = |v: &mut dyn Iterator<Item = f32>| v.fold(0.0f32, |m, x| m.max(x.abs()));
    let musik = spitze(&mut (0..(4.0 * SCHLAG) as usize).map(ein));
    let drop = spitze(&mut y.iter().copied());
    assert!(drop <= musik * 1.02, "{drop} über {musik}");
}

/// Der Bass ist sofort weg, und der Aufbau wird dichter: je Schlag 1, 2, 4 und beim Landen 8 Hiebe.
#[test]
fn drop_nimmt_den_bass_und_verdichtet_sich() {
    let mut g = Griffe::neu(RATE);
    let bass = |n: usize| 0.5 * (2.0 * PI * 50.0 * (n % 48_000) as f32 / RATE).sin();
    let y = lauf(&mut g, 30_000, bass, 0.0, 0.3, 99.0);
    let rms = |v: &[f32]| (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt();
    assert!(rms(&y[9_000..14_000]) < 0.03, "50 ms nach dem Druck");

    // Ein Knacks je Schlag; Stärke null, damit nur die Scheibe zu hören ist.
    let knacks = |n: usize| {
        let s = n as f64 % SCHLAG;
        if s < 48.0 {
            0.7 * (1.0 - s as f32 / 48.0)
        } else {
            0.0
        }
    };
    let mut g = Griffe::neu(RATE);
    let y = lauf(&mut g, (24.0 * SCHLAG) as usize, knacks, 0.0, 0.0, 17.2);
    let hiebe = |schlag: f64| {
        let (von, bis) = (
            (schlag * SCHLAG) as usize,
            ((schlag + 1.0) * SCHLAG) as usize,
        );
        let mut n = von + 200;
        let mut zahl = 0;
        while n < bis + 200 {
            if y[n].abs() > 0.1 {
                zahl += 1;
                n += 1_500;
            }
            n += 1;
        }
        zahl
    };
    assert_eq!(
        [1.0, 6.0, 9.0, 13.0, 17.5].map(hiebe),
        [1, 1, 2, 4, 8],
        "Hiebe je Schlag"
    );
}

/// Wer abbricht, hört weder Stille noch Einschlag: im Aufbau, im Endlauf und mitten in der Stille.
#[test]
fn drop_abbruch_ohne_einschlag() {
    for (los, abbruch) in [(99.0, 3.3), (99.0, 14.1), (5.1, 5.9), (5.1, 7.4)] {
        for alle in [false, true] {
            let mut g = Griffe::neu(RATE);
            g.setze_takt(0.0, SCHLAG);
            let bei = |lage: f64| (lage * SCHLAG).round() as usize;
            for n in 0..bei(16.5) {
                if n == bei(0.3) {
                    g.druecke(druck(GriffStart::Sofort, 1.0));
                }
                if n == bei(los) {
                    g.druecke(druck(GriffStart::Takt, 1.0));
                }
                if n == bei(abbruch) {
                    if alle {
                        g.loese_alle();
                    } else {
                        g.loese(Griff::Drop);
                    }
                    assert_eq!(g.maske(), 0);
                }
                let x = rauschen(n);
                let y = g.schritt(x, x).0;
                if n > bei(abbruch) + BLENDE {
                    assert_eq!(y.to_bits(), x.to_bits(), "Abbruch {abbruch}, Frame {n}");
                }
            }
            assert!(g.ruht());
        }
    }
}

/// Nach dem Loslassen wieder gegriffen: Es landet nichts, bis die Hand noch einmal loslässt. Und wer landet, ohne zu halten, tut
/// nichts.
#[test]
fn drop_wieder_gegriffen_haelt_weiter() {
    let bei = |lage: f64| (lage * SCHLAG).round() as usize;
    for wieder in [6.2, 7.3] {
        let mut g = Griffe::neu(RATE);
        g.setze_takt(0.0, SCHLAG);
        let mut vor = 0.0f32;
        for n in 0..bei(13.0) {
            if n == bei(0.3) || n == bei(wieder) {
                g.druecke(druck(GriffStart::Sofort, 0.0));
            }
            if n == bei(5.5) || n == bei(10.2) {
                g.druecke(druck(GriffStart::Takt, 0.0));
            }
            let x = 0.5 * (2.0 * PI * 500.0 * (n % 48_000) as f32 / RATE).sin();
            let y = g.schritt(x, x).0;
            assert!((y - vor).abs() < 0.12, "Sprung in Frame {n}");
            vor = y;
            if n == bei(9.0) {
                assert_eq!(g.maske(), 1 << Griff::Drop as u16, "gehalten über die Eins");
            }
        }
        assert_eq!(g.maske(), 0, "beim zweiten Mal gelandet");
    }
    let mut g = Griffe::neu(RATE);
    g.druecke(druck(GriffStart::Takt, 1.0));
    assert_eq!(g.maske(), 0);
    assert!(g.ruht());
}

/// Läuft die Dauer ab (so greift der Agent), landet er von selbst.
#[test]
fn drop_landet_wenn_seine_dauer_um_ist() {
    let mut g = Griffe::neu(RATE);
    g.setze_takt(0.0, SCHLAG);
    g.druecke(GriffDruck {
        schlaege: 6.0,
        ..druck(GriffStart::Sofort, 0.0)
    });
    let eins = (8.0 * SCHLAG).round() as usize;
    for n in 0..eins + 500 {
        let x = rauschen(n);
        let y = g.schritt(x, x).0;
        if (eins - 10_000..eins - 200).contains(&n) {
            assert!(y.abs() < 0.001, "still in Frame {n}");
        }
        if n >= eins {
            assert_eq!(y.to_bits(), x.to_bits(), "Frame {n}");
        }
    }
}

/// Der Takt, der mit dem Loslassen kommt, gilt.
#[test]
fn drop_landet_im_neuen_takt() {
    let mut g = Griffe::neu(RATE);
    g.setze_takt(0.0, SCHLAG);
    let neu = 48_000.0 * 60.0 / 150.0;
    // Bei Frame 100000 beginnt im neuen Tempo ein Takt; losgelassen wird 30000 später, gelandet drei Schläge vor dem Ende.
    let eins = 100_000 + (4.0 * neu) as usize;
    for n in 0..eins + 200 {
        if n == 10_000 {
            g.druecke(druck(GriffStart::Sofort, 0.0));
        }
        if n == 130_000 {
            g.setze_takt_bei(7_000, 30_000.0 / neu, neu);
            g.druecke(druck(GriffStart::Takt, 0.0));
            g.beginne_block(7_000);
        }
        let x = rauschen(n);
        let y = g.schritt(x, x).0;
        if n + 200 > eins && n + 100 < eins {
            assert!(y.abs() < 0.001, "still in Frame {n}");
        }
        if n >= eins {
            assert_eq!(y.to_bits(), x.to_bits(), "Frame {n}");
        }
    }
}

/// Ein kurzer Tipp, während die Seite hakt: Druck und Loslassen kommen im selben Block an, beide mit einem Takt, der erst an
/// dessen erstem Frame gilt. Dann setzt der Griff dort noch einmal ein, und das Loslassen darf dabei nicht verloren gehen. Ein
/// Abbruch und ein neuer Zugriff danach gelten genauso.
#[test]
fn drop_landet_auch_wenn_druck_und_loslassen_in_einem_block_liegen() {
    // Bei Frame 20000 stehen 2,2 Schläge im Takt.
    let (ab, eins) = (20_000, 20_000 + (1.8 * SCHLAG).round() as usize);
    let takt = |g: &mut Griffe| g.setze_takt_bei(7_000, 2.2, SCHLAG);
    let lauf = |danach: &dyn Fn(&mut Griffe)| {
        let mut g = Griffe::neu(RATE);
        g.setze_takt(1.3, 48_000.0 * 60.0 / 128.0);
        let mut y = vec![];
        for n in 0..eins + 2_000 {
            if n == ab {
                takt(&mut g);
                g.druecke(druck(GriffStart::Sofort, 0.0));
                takt(&mut g);
                g.druecke(druck(GriffStart::Takt, 0.0));
                danach(&mut g);
                g.beginne_block(7_000);
            }
            let x = rauschen(n);
            y.push(g.schritt(x, x).0);
        }
        (y, g.maske() != 0)
    };
    let gleich =
        |y: &[f32], von: usize| (von..y.len()).all(|n| y[n].to_bits() == rauschen(n).to_bits());

    let (y, haelt) = lauf(&|_| {});
    assert!(!haelt, "der Drop hängt");
    assert!(gleich(&y, eins), "ab der Eins steht das Original");
    let still = &y[eins - 5_000..eins - 200];
    assert!(still.iter().all(|y| y.abs() < 0.001), "davor ist es still");

    let (y, haelt) = lauf(&|g| g.loese(Griff::Drop));
    assert!(
        !haelt && gleich(&y, ab + BLENDE),
        "abgebrochen ist abgebrochen"
    );
    let (_, haelt) = lauf(&|g| g.druecke(druck(GriffStart::Sofort, 0.0)));
    assert!(haelt, "wieder zugegriffen: Die Hand hält");
}

/// Der Ton des Einschlags hilft der Kick, in welcher Phase sie auch beginnt. Ohne das Hinhören nähme er ihr bei einem Teil der
/// Lagen den Bass.
#[test]
fn drop_gibt_der_kick_bass_dazu() {
    for i in 0..8 {
        let phase = i as f32 * PI / 4.0;
        let mut g = Griffe::neu(RATE);
        let eins = eins_nach(10.2);
        let y = lauf(&mut g, eins + 20_000, |n| kick(n, phase), 1.0, 5.4, 10.2);
        let tief = |f: &dyn Fn(usize) -> f32| {
            let (mut a, mut b, mut summe) = (0.0f32, 0.0f32, 0.0f64);
            for n in eins..eins + 16_800 {
                a += (f(n) - a) * 0.016;
                b += (a - b) * 0.016;
                summe += f64::from(b * b);
            }
            summe
        };
        let (mit, ohne) = (tief(&|n| y[n]), tief(&|n| kick(n, phase)));
        assert!(mit > 1.1 * ohne, "Phase {phase:.2}: {:.2}", mit / ohne);
    }
}

/// Wo nichts klingt, klingt auch der Drop nicht; und verstummt die Musik unter ihm, verstummt er.
#[test]
fn drop_ohne_musik_schweigt() {
    let mut g = Griffe::neu(RATE);
    let y = lauf(&mut g, 200_000, |_| 0.0, 1.0, 0.3, 5.2);
    assert!(y.iter().all(|x| x.abs() < 1e-5));

    let mut g = Griffe::neu(RATE);
    let halt = (6.0 * SCHLAG) as usize;
    let y = lauf(
        &mut g,
        (24.0 * SCHLAG) as usize,
        |n| if n < halt { kick(n, 0.0) } else { 0.0 },
        1.0,
        0.3,
        21.2,
    );
    let spaet = (16.0 * SCHLAG) as usize;
    let laut = y[spaet..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(laut < 0.01, "zehn Schläge nach dem Ende der Musik: {laut}");
}

/// Die Anzeige: Die vier Takte zählen auf die Eins hin, nach dem Loslassen die Sekunden.
#[test]
fn drop_nennt_seinen_stand() {
    let mut g = Griffe::neu(RATE);
    g.setze_takt(2.0, 24_000.0);
    assert_eq!(g.dropstand(), None);
    g.druecke(druck(GriffStart::Sofort, 0.0));
    for _ in 0..24_000 {
        g.schritt(0.1, 0.1);
    }
    let s = g.dropstand().expect("gehalten");
    assert!((s.schlaege - 3.0).abs() < 1e-3, "{s:?}");
    assert_eq!((s.schlag_s, s.eins_s), (0.5, None));
    g.druecke(druck(GriffStart::Takt, 0.0));
    g.schritt(0.1, 0.1);
    let s = g.dropstand().expect("landet");
    assert!(
        (s.eins_s.expect("Zeit bis zur Eins") - 0.5).abs() < 1e-3,
        "{s:?}"
    );
    for _ in 0..24_000 {
        g.schritt(0.1, 0.1);
    }
    assert_eq!(g.dropstand(), None);
}

#[test]
fn drop_rechnet_ohne_haufen() {
    let mut g = Griffe::neu(RATE);
    g.setze_takt(0.0, SCHLAG);
    crate::haufenzaehler::nullen();
    for n in 0..(26.0 * SCHLAG) as usize {
        if n == 5_000 {
            g.druecke(druck(GriffStart::Sofort, 1.0));
        }
        if n == (21.3 * SCHLAG) as usize {
            g.druecke(druck(GriffStart::Takt, 1.0));
        }
        let x = kick(n, 0.0);
        g.schritt(x, x);
    }
    assert_eq!(
        (
            crate::haufenzaehler::rufe(),
            crate::haufenzaehler::freigegeben()
        ),
        (0, 0)
    );
}

/// Nach dem Räumen steht in keinem Zustand ein subnormaler Rest.
#[test]
fn drop_ueber_stille_hinterlaesst_nichts_subnormales() {
    for staerke in [0.0, 1.0] {
        let mut g = Griffe::neu(RATE);
        g.setze_takt(0.0, SCHLAG);
        g.druecke(druck(GriffStart::Sofort, staerke));
        for n in 0..(24.0 * SCHLAG) as usize {
            if n == (18.0 * SCHLAG) as usize {
                g.druecke(druck(GriffStart::Takt, staerke));
            }
            let x = if n < 6_000 { rauschen(n) } else { 0.0 };
            g.schritt(x, -x);
            if n & 63 == 0 {
                let d = &g.drop;
                let filter = d.hoch.iter().chain(&d.becken).chain([&d.band, &d.fell]);
                let mut zustaende = filter
                    .flat_map(|f| f.a.into_iter().chain(f.b))
                    .chain(d.hall.daempfer)
                    .chain(d.kurz)
                    .chain(
                        [d.kick_ton, d.einschlag.ton]
                            .into_iter()
                            .flat_map(|t| [t.tief, t.huelle]),
                    )
                    .chain([d.spitze, d.laut, d.hall.pegel]);
                assert!(!zustaende.any(|z| z.is_subnormal()), "Frame {n}");
            }
        }
    }
}
