//! Prüfvektoren von Empusa: Der volle Biss spiegelt nichts, der Grundton steht, während der Biss fällt, jeder Anschlag
//! reißt auf, der Schuss kommt an, der Nachbiss läuft im Takt, der Zahn bleibt im Ton. Alles im Speicher, keine
//! Hördatei.

use super::empusa::{self, Empusa, ZAEHNE, zahnplatz};
use super::*;
use crate::analyze::fft::fft;

const FS: f32 = 48_000.0;
const PHASE: GeraeteStimme = GeraeteStimme::PhasePoly;
type Regler = [f32; GERAET_PARAM_MAX];

/// Die Vorgaben der Tafel mit einzelnen Werten nach Kennung.
fn werte_mit(paare: &[(&str, f32)]) -> Regler {
    let mut w = vorgaben(PHASE);
    for (kennung, wert) in paare {
        let i = param_index(PHASE, kennung).unwrap_or_else(|| panic!("{kennung} fehlt"));
        w[usize::from(i)] = *wert;
    }
    w
}

/// Eine Bahn, Filter offen, der Biss voll und stehend: das Spektrum, in dem man jede fremde Linie sieht.
fn nackt(paare: &[(&str, f32)]) -> Regler {
    let mut alle = vec![
        ("empusa.width", 0.0),
        ("empusa.bite", 1.0),
        ("empusa.decaySeconds", 8.0),
        ("filter.baseHz", 17_000.0),
        ("filter.resonance", 0.0),
    ];
    alle.extend_from_slice(paare);
    werte_mit(&alle)
}

fn takt(bpm: f64) -> Takt {
    Takt::neu(bpm, f64::from(FS), 0)
}

/// Ein Ton in seiner Leitung.
struct Ton {
    e: Empusa,
    leitung: Vec<f32>,
}

impl Ton {
    fn neu(fs: f32, w: &Regler, note: u8, anschlag: u8, saat: u32) -> Self {
        let mut e = Empusa::neu(fs, saat);
        e.anschlag(note, anschlag, w, takt(138.0));
        Self {
            e,
            leitung: vec![0.7; empusa::PLATZ],
        }
    }

    fn laufe(&mut self, frames: usize) -> (Vec<f32>, Vec<f32>) {
        (0..frames)
            .map(|_| self.e.naechstes_stereo(&mut self.leitung))
            .unzip()
    }

    /// Halbtöne des klingenden Tons über der Note. Das Gerät nennt denselben Abstand selbst: Daraus weiß das Bild mitten im
    /// Schuss und im Gleiten, welche Note gemeint ist.
    fn ueber(&self, note: u8) -> f32 {
        let innen = self.e.innen();
        let ueber = 12.0 * (innen.ton_hz / 440.0).log2() + 69.0 - f32::from(note);
        assert!(
            (innen.eigen[2] - ueber).abs() < 1.0e-3,
            "{ueber}, genannt {}",
            innen.eigen[2]
        );
        ueber
    }
}

fn hertz(note: u8) -> f64 {
    440.0 * ((f64::from(note) - 69.0) / 12.0).exp2()
}

/// Leistung je Frequenzfach über das ganze Stück (Blackman-Harris).
fn leistung(x: &[f32]) -> Vec<f64> {
    let n = x.len();
    let mut re: Vec<f64> = x
        .iter()
        .enumerate()
        .map(|(i, x)| {
            let p = core::f64::consts::TAU * i as f64 / n as f64;
            let fenster = 0.358_75 - 0.488_29 * p.cos() + 0.141_28 * (2.0 * p).cos()
                - 0.011_68 * (3.0 * p).cos();
            f64::from(*x) * fenster
        })
        .collect();
    let mut im = vec![0.0; n];
    fft(&mut re, &mut im);
    (0..=n / 2).map(|i| re[i] * re[i] + im[i] * im[i]).collect()
}

/// Alles zwischen 20 Hz und 20 kHz, was nicht auf einem Vielfachen des halben Grundtons liegt, gegen das Ganze in dB. Die
/// Höhen zählen voll, der Bass weniger (ein Hochpass erster Ordnung bei 1 kHz, grob wie das Ohr).
fn fremd_db(x: &[f32], note: u8) -> f64 {
    let p = leistung(x);
    let fach = f64::from(FS) / x.len() as f64;
    let raster = 0.5 * hertz(note);
    let (mut ganz, mut rest) = (0.0, 0.0);
    for (i, p) in p.iter().enumerate() {
        let hz = i as f64 * fach;
        if !(20.0..=20_000.0).contains(&hz) {
            continue;
        }
        let q = p * hz * hz / (hz * hz + 1.0e6);
        ganz += q;
        if (hz - (hz / raster).round() * raster).abs() > 7.0 * fach + 2.0e-5 * hz {
            rest += q;
        }
    }
    10.0 * (rest.max(1.0e-30) / ganz).log10()
}

/// Scheitel des Grundtons in dBFS.
fn grundton_db(x: &[f32], note: u8) -> f64 {
    let (mut a, mut b, mut f) = (0.0f64, 0.0f64, 0.0f64);
    for (n, w) in x.iter().enumerate() {
        let fenster = 0.5 - 0.5 * (core::f64::consts::TAU * n as f64 / x.len() as f64).cos();
        let phase = core::f64::consts::TAU * hertz(note) * n as f64 / f64::from(FS);
        a += f64::from(*w) * fenster * phase.cos();
        b += f64::from(*w) * fenster * phase.sin();
        f += fenster;
    }
    20.0 * (2.0 * (a * a + b * b).sqrt() / f).log10()
}

/// Was auf den ungeraden Vielfachen des halben Grundtons liegt, gegen das Ganze in dB: die Unteroktave eines halben Zahns.
fn halbe_db(x: &[f32], note: u8) -> f64 {
    let fach = f64::from(FS) / x.len() as f64;
    let (mut ganz, mut halb) = (0.0, 1.0e-30);
    for (i, p) in leistung(x).iter().enumerate() {
        let n = i as f64 * fach / (0.5 * hertz(note));
        ganz += p;
        if (n - n.round()).abs() < 0.2 && n.round() % 2.0 == 1.0 {
            halb += p;
        }
    }
    10.0 * (halb / ganz).log10()
}

/// Schwerpunkt des Betrags in Hertz: wie hell es klingt.
fn hell(x: &[f32]) -> f64 {
    let fach = f64::from(FS) / x.len() as f64;
    let p = leistung(x);
    let (a, b) = p
        .iter()
        .enumerate()
        .skip(1)
        .fold((0.0, 1.0e-30), |(a, b), (i, p)| {
            (a + i as f64 * fach * p.sqrt(), b + p.sqrt())
        });
    a / b
}

/// Der volle Biss spiegelt nichts. Glatt und rau, sechs Zähne, vier Lagen, Anschlag 127, stehend gemessen: Alles neben
/// den Teiltönen liegt unter −60 dB. Kontrolle: Eine einzelne Linie bei −50 dB neben den Teiltönen findet der Melder.
#[test]
fn der_volle_biss_spiegelt_nichts() {
    let klang = |zahn: f32, rau: f32, note: u8| {
        let w = nackt(&[
            ("empusa.tooth", zahn),
            ("empusa.rough", rau),
            ("empusa.body", 0.6),
        ]);
        let mut t = Ton::neu(FS, &w, note, 127, 5);
        t.e.halte_riss();
        t.laufe(2_400);
        t.laufe(32_768).0
    };
    for zahn in [1.0, 2.0, 3.0, 3.25, 3.5, 14.0] {
        for rau in [0.0, 1.0] {
            for note in [45, 57, 72, 88] {
                let db = fremd_db(&klang(zahn, rau, note), note);
                assert!(
                    db < -60.0,
                    "Zahn {zahn}, Rauheit {rau}, Note {note}: {db:.1} dB"
                );
            }
        }
    }
    let mut x = klang(3.0, 0.0, 57);
    let laut = x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32;
    let amplitude = (2.0 * laut).sqrt() * 10f32.powf(-50.0 / 20.0);
    for (i, x) in x.iter_mut().enumerate() {
        *x += amplitude * (core::f32::consts::TAU * 3_333.0 * i as f32 / FS).sin();
    }
    assert!(fremd_db(&x, 57) > -56.0, "der Melder ist taub");
}

/// Der Druck steht, während der Biss fällt.
#[test]
fn der_grundton_steht_waehrend_der_biss_faellt() {
    let spanne = |zahn: f32, note: u8| {
        let w = nackt(&[
            ("empusa.tooth", zahn),
            ("empusa.bite", 0.8),
            ("empusa.biteSeconds", 0.4),
            ("empusa.rough", 0.3),
            ("empusa.body", 0.4),
        ]);
        let pegel = [5, 10, 20, 40, 80, 160, 300].map(|ms| {
            let mut t = Ton::neu(FS, &w, note, 100, 5);
            t.laufe(48 * ms);
            t.e.halte_riss();
            t.laufe(2_400);
            grundton_db(&t.laufe(24_000).0, note)
        });
        let (min, max) = pegel
            .iter()
            .fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
        max - min
    };
    for zahn in [1.0, 2.0, 3.0, 3.5] {
        let db = spanne(zahn, 33);
        assert!(db < 0.7, "Zahn {zahn}: {db:.2} dB");
    }
    let mitte = spanne(3.0, 69);
    assert!(mitte > 6.0, "{mitte:.2} dB");
}

/// Jeder Anschlag reißt auf und fällt, hart weiter als leise. Der Schwerpunkt der Vorgabe liegt kurz nach dem Anschlag
/// mindestens eine Oktave über dem Rest; ohne Biss bei offenem Filter bewegt er sich kaum (Kontrolle).
#[test]
fn jeder_anschlag_reisst_auf_und_faellt() {
    let weg = |w: &Regler, anschlag: u8| {
        let x = Ton::neu(FS, w, 57, anschlag, 5).laufe(8_192).0;
        (hell(&x[256..1_280]), hell(&x[6_144..7_168]))
    };
    let w = vorgaben(PHASE);
    let [leise, normal, hart] = [60, 100, 127].map(|a| weg(&w, a));
    assert!(normal.0 > 2.0 * normal.1, "{normal:?}");
    assert!(
        normal.0 > 1.3 * leise.0 && hart.0 > 1.15 * normal.0,
        "{leise:?} {normal:?} {hart:?}"
    );
    let glatt = weg(
        &werte_mit(&[
            ("empusa.bite", 0.0),
            ("empusa.width", 0.0),
            ("filter.baseHz", 17_000.0),
        ]),
        100,
    );
    assert!((glatt.0 / glatt.1).log2().abs() < 0.2, "{glatt:?}");
}

/// Der Schuss beginnt um seine Halbtöne daneben und kommt an, auch wenn der Biss steht. Er ändert nichts am Ende.
#[test]
fn der_schuss_kommt_an() {
    for (schuss, bisszeit) in [(24.0f32, 0.12), (-12.0, 0.12), (24.0, 4.0)] {
        let w = werte_mit(&[
            ("empusa.shotSemitones", schuss),
            ("empusa.biteSeconds", bisszeit),
        ]);
        let mut t = Ton::neu(FS, &w, 57, 100, 5);
        t.laufe(16);
        let anfang = t.ueber(57);
        assert!(
            (anfang - schuss).abs() < 0.2 * schuss.abs(),
            "{anfang} statt {schuss}"
        );
        t.laufe(24_000);
        assert!(t.ueber(57).abs() < 0.05, "{}", t.ueber(57));
    }
}

/// Jeder Riss in den nächsten `bloecke` mal 16 Frames: der Frame seines Gipfels und dessen Höhe. `davor` dreht vor jedem
/// Block am Ton.
fn risse(t: &mut Ton, bloecke: usize, mut davor: impl FnMut(&mut Ton, usize)) -> Vec<(usize, f32)> {
    let verlauf: Vec<f32> = (0..bloecke)
        .map(|i| {
            davor(t, i);
            t.laufe(16);
            t.e.innen().filterhuelle
        })
        .collect();
    (1..verlauf.len() - 1)
        .filter(|&i| verlauf[i] > verlauf[i - 1] && verlauf[i] >= verlauf[i + 1])
        .map(|i| (16 * i, verlauf[i]))
        .collect()
}

/// Eine gehaltene Note beißt im Takt neu. Bei 138 BPM und 1/16 liegen die Risse 108,7 ms auseinander, die auf dem Schlag
/// stehen höher als die dazwischen. Aus heißt aus; mitten im Ton eingeschaltet trifft er dasselbe Raster, und ein kurzer Ton
/// stirbt nicht vor dem nächsten Biss.
#[test]
fn der_nachbiss_laeuft_im_takt() {
    let risse = |stufe: f32, abfall: f32, ab: usize| {
        let w = |stufe| werte_mit(&[("empusa.rebite", stufe), ("empusa.decaySeconds", abfall)]);
        let mut t = Ton::neu(FS, &w(if ab == 0 { stufe } else { 0.0 }), 57, 100, 5);
        let r = risse(&mut t, 3_000, |t, i| {
            if i == ab {
                t.e.setze_werte(&w(stufe));
            }
        });
        r.into_iter()
            .map(|(frame, hoehe)| (frame as f32 / FS, hoehe))
            .collect::<Vec<_>>()
    };
    let sechzehntel = 60.0 / 138.0 / 4.0;
    let r = risse(5.0, 8.0, 0);
    assert!(
        (9..=10).contains(&r.len()),
        "{} Risse in einer Sekunde",
        r.len()
    );
    for (i, (s, hoehe)) in r.iter().enumerate() {
        let bei = i as f32 * sechzehntel;
        assert!((s - bei).abs() < 0.002, "Riss {i} bei {s}, erwartet {bei}");
        let soll = if i % 4 == 0 { 0.99 } else { 0.79 };
        assert!((hoehe - soll).abs() < 0.03, "Riss {i}: {hoehe}");
    }
    assert_eq!(risse(0.0, 8.0, 0).len(), 1);
    assert_eq!(
        risse(5.0, 8.0, 1_000)[1..],
        r[4..],
        "mitten im Ton eingeschaltet"
    );
    assert_eq!(risse(1.0, 0.03, 0).len(), 3, "Viertel mit kurzem Abfall");
}

/// Der Nachbiss hält sich ans Stück, nicht an die Taste. Auf der Eins von Takt 3 fallen vier Finger: einer darauf, zwei 10
/// und 25 ms danach, einer 10 ms zu früh. Hinter dem Anschlag beißen alle auf denselben Sechzehnteln, auf dem Schlag am
/// höchsten, und der zu frühe reißt auf der Eins nicht noch einmal.
#[test]
fn der_nachbiss_haelt_sich_ans_stueck() {
    let musiktakt = 240.0 * f64::from(FS) / 138.0;
    let spiele = |stufe: f32, lage: Takt, takte: f64| {
        let w = werte_mit(&[
            ("empusa.rebite", stufe),
            ("empusa.decaySeconds", 8.0),
            ("empusa.width", 0.0),
        ]);
        let mut e = Empusa::neu(FS, 5);
        e.anschlag(57, 100, &w, lage);
        let mut t = Ton {
            e,
            leitung: vec![0.7; empusa::PLATZ],
        };
        risse(&mut t, (takte * musiktakt / 16.0) as usize, |_, _| {})
    };
    let eins = (2.0 * musiktakt).round() as u64;
    let punktiert = 16.0 / 3.0;
    // Stufe, Bisse je Takt, Frames neben der Eins, Takte, der erste Biss nach dem Anschlag (gezählt ab dem Anfang).
    for (stufe, je, neben, takte, erster) in [
        (5.0, 16.0, 0i64, 2.0, 33.0),
        (5.0, 16.0, 480, 2.0, 33.0),
        (5.0, 16.0, 1_200, 2.0, 33.0),
        (5.0, 16.0, -480, 2.0, 33.0),
        (2.0, punktiert, 0, 16.0, 12.0),
    ] {
        let seit = eins.saturating_add_signed(neben);
        let r = spiele(stufe, Takt::neu(138.0, f64::from(FS), seit), takte);
        let wo = format!("Stufe {stufe}, {neben} Frames neben der Eins");
        assert!(r.len() as f64 > takte * je - 1.5, "{wo}: {}", r.len());
        for (i, (frame, hoehe)) in r.iter().skip(1).enumerate() {
            let biss = erster + i as f64;
            // Der Gipfel steht 1,3 ms hinter seinem Schlag: So lange öffnet der Riss.
            let daneben = (seit + *frame as u64) as f64 - biss * musiktakt / je;
            assert!(
                (0.0..=64.0).contains(&daneben),
                "{wo}: Biss {i} liegt {daneben:.0} Frames daneben"
            );
            let schlag = biss * 4.0 / je;
            let soll = if (schlag - schlag.round()).abs() < 1.0e-6 {
                0.99
            } else {
                0.79
            };
            assert!((hoehe - soll).abs() < 0.03, "{wo}, Biss {i}: {hoehe}");
        }
    }
    let frei = spiele(5.0, Takt::OHNE, 1.0);
    let abstand = 0.125 * FS;
    assert!(
        (0.0..=64.0).contains(&(frei[1].0 as f32 - abstand)),
        "{frei:?}"
    );
}

/// Mit Gleiten bindet eine überlappende Note: Der Ton gleitet hinüber, beißt neu und springt nicht. Ohne Gleiten bindet
/// keine.
#[test]
fn gebunden_gleitet_und_beisst_neu() {
    let w = werte_mit(&[("glide.seconds", 0.06), ("empusa.decaySeconds", 8.0)]);
    let mut t = Ton::neu(FS, &w, 57, 100, 5);
    let vorher = t.laufe(14_400).0;
    assert!(t.e.gleitet());
    assert!(t.e.innen().filterhuelle < 0.1);
    t.e.binde(64, 100, &w, takt(138.0));
    let mut unterwegs = Vec::new();
    let mut danach = Vec::new();
    for _ in 0..60 {
        danach.extend(t.laufe(48).0);
        unterwegs.push(t.ueber(64));
    }
    assert!(unterwegs[1] < -5.0, "{}", unterwegs[1]);
    assert!(
        unterwegs.windows(2).all(|p| p[1] >= p[0] - 1.0e-3),
        "stetig hinauf"
    );
    t.laufe(12_000);
    assert!(t.ueber(64).abs() < 0.02, "{}", t.ueber(64));
    let sprung = |x: &[f32]| {
        x.windows(2)
            .map(|p| (p[1] - p[0]).abs())
            .fold(0.0, f32::max)
    };
    let naht = (danach[0] - vorher[vorher.len() - 1]).abs();
    let anriss = sprung(&Ton::neu(FS, &w, 64, 100, 5).laufe(2_880).0);
    assert!(
        naht.max(sprung(&danach)) < 1.5 * anriss,
        "{naht} und {} gegen {anriss}",
        sprung(&danach)
    );
    assert!(!Ton::neu(FS, &vorgaben(PHASE), 57, 100, 5).e.gleitet());
}

/// Schmal ist jede Note Bit für Bit dieselbe; breit verstreut die Saat die äußeren Bahnen, und die Seiten unterscheiden sich.
#[test]
fn schmal_klingt_gleich_und_breit_lebt() {
    let klang = |breite: f32, saat: u32| {
        let w = werte_mit(&[("empusa.width", breite)]);
        Ton::neu(FS, &w, 45, 100, saat).laufe(4_800)
    };
    let (a, b) = (klang(0.0, 1), klang(0.0, 2));
    assert!(
        a.0.iter()
            .zip(&b.0)
            .all(|(a, b)| a.to_bits() == b.to_bits())
    );
    assert_eq!(a.0, a.1, "schmal ist die Mitte");
    let (a, b) = (klang(0.5, 1), klang(0.5, 2));
    assert_ne!(a.0, b.0);
    assert_ne!(a.0, a.1);
}

/// Ein tiefer Ton räumt den losgelassenen tiefen weg; ein gehaltener und ein hoher bleiben.
#[test]
fn ein_tiefer_ton_raeumt_den_losgelassenen_weg() {
    let rest = |note: u8, los: bool| {
        let w = werte_mit(&[("empusa.decaySeconds", 2.0), ("empusa.width", 0.0)]);
        let mut t = Ton::neu(FS, &w, note, 100, 5);
        t.laufe(4_800);
        if los {
            t.e.loslassen();
        }
        t.e.daempfe();
        t.laufe(1_920);
        t.e.innen().huelle
    };
    assert!(rest(33, true) < 0.001, "{}", rest(33, true));
    assert!(rest(33, false) > 0.7);
    assert!(rest(69, true) > 0.3, "{}", rest(69, true));
    let tief = |note| Ton::neu(FS, &vorgaben(PHASE), note, 100, 5).e.daempft();
    assert!(tief(33) && !tief(57));
}

/// 512 gewürfelte Ecken der Tafel, drei Raten, gebunden, losgelassen, mit einer Leitung voller NaN: alles endlich und unter
/// Vollpegel mal drei, und am Ende ist es still.
#[test]
fn an_allen_reglerenden_bleibt_es_ruhig() {
    let mut saat = 77u32;
    let mut wurf = || {
        saat = bausteine::splitmix32(saat);
        saat >> 8
    };
    for lauf in 0..512u32 {
        let mut w = vorgaben(PHASE);
        for (w, p) in w.iter_mut().zip(tafel(PHASE)) {
            *w = (if wurf() & 1 == 0 { p.min } else { p.max }) as f32;
        }
        let fs = [44_100.0, 48_000.0, 96_000.0][lauf as usize % 3];
        let mut t = Ton::neu(fs, &w, (wurf() % 128) as u8, 127, lauf);
        t.leitung.fill(f32::NAN);
        let pruefe = |t: &mut Ton, frames| {
            let (l, r) = t.laufe(frames);
            for x in l.iter().chain(&r) {
                assert!(
                    x.is_finite() && x.abs() < 3.0,
                    "Lauf {lauf}: {x} bei {:?}",
                    &w[..12]
                );
            }
        };
        pruefe(&mut t, 1_500);
        t.e.binde((wurf() % 128) as u8, 90, &w, takt(174.0));
        pruefe(&mut t, 1_000);
        t.e.loslassen();
        pruefe(&mut t, 96_000);
        assert!(t.e.ruht(), "Lauf {lauf} klingt nach");
        assert_eq!(t.e.naechstes_stereo(&mut t.leitung), (0.0, 0.0));
    }
}

/// Wie weit das hellste 1-ms-Fenster über seiner Umgebung liegt. Die achte Differenz lässt nur die obersten Höhen übrig, wo
/// der Ton fast nichts mehr hat: Ein Knackser ist dort ein einzelnes lautes Fenster.
fn knackser(x: &[f32]) -> f64 {
    let mut d: Vec<f64> = x.iter().map(|x| f64::from(*x)).collect();
    for _ in 0..8 {
        for i in (1..d.len()).rev() {
            d[i] -= d[i - 1];
        }
    }
    let f: Vec<f64> = d
        .chunks(48)
        .map(|c| c.iter().map(|x| x * x).sum::<f64>().sqrt())
        .collect();
    (20..f.len() - 20)
        .map(|i| {
            let mut umgebung = f[i - 20..i + 20].to_vec();
            umgebung.sort_by(f64::total_cmp);
            // Mit einem halben Zahn kommt die steile Stelle nur jeden zweiten Umlauf: vier Fenster von vierzig.
            f[i] / (umgebung[36] + 1.0e-3)
        })
        .fold(0.0, f64::max)
}

/// Kein Regler knackst in der Fahrt. Jeder läuft unter einem gehaltenen Ton in zwei Sekunden von unten nach oben und
/// zurück, in den 10-ms-Schritten des Callbacks. Kontrolle: Ein Sprung um ein Fünfzigstel im ruhenden Ton fällt auf.
#[test]
fn kein_regler_knackst_in_der_fahrt() {
    let ruhig = werte_mit(&[
        ("empusa.width", 0.0),
        ("empusa.bite", 0.5),
        ("empusa.biteSeconds", 4.0),
        ("empusa.decaySeconds", 8.0),
    ]);
    let fahre = |regler: Option<usize>| {
        let mut w = ruhig;
        let mut t = Ton::neu(FS, &w, 57, 100, 3);
        let mut x = Vec::new();
        for i in 0..200 {
            if let Some(k) = regler {
                let p = &tafel(PHASE)[k];
                let a = 1.0 - (f64::from(i) / 100.0 - 1.0).abs();
                let wert = if p.kurve == katalog::Kurve::Log {
                    p.min * (p.max / p.min).powf(a)
                } else {
                    p.min + (p.max - p.min) * a
                };
                w[k] = wert as f32;
                t.e.setze_werte(&w);
            }
            x.extend(t.laufe(480).0);
        }
        x
    };
    for (i, p) in tafel(PHASE).iter().enumerate() {
        let k = knackser(&fahre(Some(i)));
        println!("{:<24} {k:.2}-fach", p.kennung);
        // Fünf Bahnen blitzen von selbst auf, wenn sie übereinander laufen: bis 5-fach, auch ohne Fahrt.
        let grenze = if i == empusa::BREITE { 6.0 } else { 2.0 };
        assert!(k < grenze, "{}: {k:.1}-fach", p.kennung);
    }
    let mut x = fahre(None);
    assert!(knackser(&x) < 1.1, "{:.2}", knackser(&x));
    for x in &mut x[48_000..] {
        *x += 0.02;
    }
    assert!(knackser(&x) > 2.5, "{:.1}", knackser(&x));
}

/// Bei 44,1, 48 und 96 kHz klingt dieselbe Note gleich laut (0,4 dB) und gleich hoch.
#[test]
fn die_rate_aendert_den_klang_nicht() {
    let laut = |fs: f32| {
        let mut e = Empusa::neu(fs, 5);
        e.anschlag(
            57,
            100,
            &vorgaben(PHASE),
            Takt::neu(138.0, f64::from(fs), 0),
        );
        let mut leitung = vec![0.0; empusa::PLATZ];
        let n = (0.3 * fs) as usize;
        let p: f64 = (0..n)
            .map(|_| f64::from(e.naechstes_stereo(&mut leitung).0).powi(2))
            .sum();
        10.0 * (p / n as f64).log10()
    };
    let bezug = laut(48_000.0);
    for fs in [44_100.0, 96_000.0] {
        assert!(
            (laut(fs) - bezug).abs() < 0.4,
            "{fs}: {} gegen {bezug}",
            laut(fs)
        );
    }
}

/// Eine Filterfahrt ändert die Farbe, nicht den Pegel.
#[test]
fn oben_wird_die_filterfahrt_nicht_lauter() {
    let laut = |hz: f32, resonanz: f32| {
        let klang = werte_mit(&[
            ("filter.baseHz", hz),
            ("filter.resonance", resonanz),
            ("empusa.decaySeconds", 8.0),
        ]);
        let mut e = Empusa::neu(48_000.0, 5);
        e.anschlag(57, 100, &klang, Takt::neu(138.0, 48_000.0, 0));
        let mut leitung = vec![0.0; empusa::PLATZ];
        // Erst wenn der Riss vorbei ist: Sein Schub gehört zum Anschlag.
        let p: f64 = (0..43_200)
            .map(|_| f64::from(e.naechstes_stereo(&mut leitung).0).powi(2))
            .skip(28_800)
            .sum();
        10.0 * (p / 14_400.0).log10()
    };
    for resonanz in [0.0, 0.5, 1.0] {
        let hub = laut(17_000.0, resonanz) - laut(7_400.0, resonanz);
        assert!(hub.abs() < 1.5, "Resonanz {resonanz}: {hub} dB lauter");
    }
}

/// Auch an einem Ausgang mit wenig Bandbreite reißt jeder Anschlag auf. Verglichen wird der Gipfel, denn die Höhen oberhalb
/// der halben Rate fehlen dort zu Recht.
#[test]
fn auch_bei_kleiner_rate_reisst_der_anschlag_auf() {
    let gipfel = |fs: f32| {
        let mut e = Empusa::neu(fs, 5);
        let klang = nackt(&[("empusa.rough", 0.0)]);
        e.anschlag(45, 100, &klang, Takt::neu(138.0, f64::from(fs), 0));
        let mut leitung = vec![0.0; empusa::PLATZ];
        (0..(0.05 * fs) as usize)
            .map(|_| e.naechstes_stereo(&mut leitung).0.abs())
            .fold(0.0_f32, f32::max)
    };
    let bezug = gipfel(48_000.0);
    assert!(bezug > 0.05, "{bezug}");
    for fs in [8_000.0, 16_000.0, 22_050.0, 24_000.0, 32_000.0] {
        let hier = 20.0 * (gipfel(fs) / bezug).log10();
        assert!(hier.abs() < 2.0, "{fs}: {hier} dB neben 48 kHz");
    }
}

/// Um jeden Zahn liegt eine reine Zone. Ein Drittel des Wegs neben Zahn 3 klingt noch keiner der halben Zähne daneben mit;
/// sonst läge unter dem Ton seine Unteroktave. Kontrolle: Auf halbem Weg trägt sie.
#[test]
fn neben_einem_zahn_klingt_kein_halber_mit() {
    let unten = |zahn: f32| {
        let w = nackt(&[
            ("empusa.tooth", zahn),
            ("empusa.body", 0.5),
            ("empusa.rough", 0.3),
        ]);
        let mut t = Ton::neu(FS, &w, 57, 100, 5);
        t.e.halte_riss();
        t.laufe(2_400);
        halbe_db(&t.laufe(32_768).0, 57)
    };
    for zahn in [2.83, 3.0, 3.15] {
        let db = unten(zahn);
        assert!(db < -70.0, "Zahn {zahn}: {db:.1} dB");
    }
    let mitte = unten(3.24);
    assert!(mitte > -12.0, "{mitte:.1} dB");
}

/// Jeder Zahn der Tafel sitzt auf seinem Platz, der Zweierlogarithmus daneben stimmt, und dazwischen steigt der Platz stetig.
#[test]
fn jeder_zahn_sitzt_auf_seinem_platz() {
    for (i, m) in ZAEHNE.iter().enumerate() {
        let r = 0.5 * *m as f32;
        assert!(
            (zahnplatz(r) - i as f32).abs() < 1.0e-4,
            "Zahn {r}: {}",
            zahnplatz(r)
        );
        assert!((empusa::ZAHN_OKT[i] - r.log2()).abs() < 1.0e-5);
    }
    let mut vorher = -1.0;
    for i in 0..=1_000 {
        let platz = zahnplatz(0.5 * 32f32.powf(i as f32 / 1_000.0));
        assert!(platz > vorher && platz <= (ZAEHNE.len() - 1) as f32);
        vorher = platz;
    }
}

/// Ohne Leitung schweigt er, statt zu stören.
#[test]
fn ohne_leitung_schweigt_er() {
    let mut e = Empusa::neu(FS, 1);
    e.anschlag(57, 100, &vorgaben(PHASE), takt(138.0));
    assert_eq!(e.naechstes_stereo(&mut []), (0.0, 0.0));
    assert!(e.ruht());
}
