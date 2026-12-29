//! Prüfungen von Hekate. Die Klangbänke sind Prüfbänke aus einem Sägezahn (`klangbank::pruefbank_fuer`): Hier steht, was
//! für jede Aufnahme gilt. Den Klang mit den echten Bänken misst ein Render, kein Test.

use super::hekate::{BAENKE, Hekate, KOPF, SCHWELLEN, chorpegel, spieler};
use super::katalog::{
    GeraeteArt, GeraeteStimme, baenke_der_werte, param_index, preset_raum, tafel, vorgaben,
};
use super::probenspiel::Quelle;
use super::{GeraeteZustand, Metallquelle, Takt};
use crate::audio::klangbank::{self, BankKennung};

const FS: f32 = 48_000.0;
type Werte = [f32; super::GERAET_PARAM_MAX];

fn werte(liste: &[(&str, f32)]) -> Werte {
    let mut w = vorgaben(GeraeteStimme::TuttiPoly);
    for (kennung, wert) in liste {
        w[usize::from(param_index(GeraeteStimme::TuttiPoly, kennung).expect(kennung))] = *wert;
    }
    w
}

fn lade() {
    for b in BAENKE {
        klangbank::wuensche(b);
    }
}

/// Ein Takt von zwei Sekunden (120 BPM), `lage` Takte nach dem Anfang des Laufs.
fn im_takt(lage: f64) -> Metallquelle {
    Metallquelle {
        takt: Takt {
            frames: 2.0 * FS,
            lage,
        },
        ..Metallquelle::OHNE
    }
}

fn effektiv(x: &[(f32, f32)]) -> f32 {
    (x.iter().map(|(l, r)| l * l + r * r).sum::<f32>() / (2 * x.len()).max(1) as f32).sqrt()
}

fn sprung(x: &[(f32, f32)]) -> f32 {
    x.windows(2)
        .map(|p| (p[1].0 - p[0].0).abs().max((p[1].1 - p[0].1).abs()))
        .fold(0.0, f32::max)
}

#[test]
fn ein_ton_klingt_und_endet_nach_dem_loslassen() {
    lade();
    let w = werte(&[("amp.releaseSeconds", 0.4), ("amp.attackSeconds", 0.01)]);
    let mut z = GeraeteZustand::neu(GeraeteStimme::TuttiPoly, FS);
    z.anschlag(60, 100, &w, 7, Metallquelle::OHNE);
    let mut leitung = vec![0.0f32; KOPF];
    let mut ton = Vec::new();
    for i in 0..96_000 {
        if i == 48_000 {
            // Die Live-Ansicht sieht die drei Chöre einzeln und die Ecke des Filters.
            let innen = z.innen_aus(&leitung, None);
            assert_eq!(innen.eigen, chorpegel(&leitung));
            assert!(innen.eigen.iter().all(|p| *p > 0.001), "{innen:?}");
            assert!(
                (20.0..20_500.0).contains(&innen.filter_hz) && innen.huelle > 0.3,
                "{innen:?}"
            );
            z.loslassen();
        }
        ton.push(z.naechstes_stereo_mit(&mut leitung));
    }
    assert!(ton.iter().all(|(l, r)| l.is_finite() && r.is_finite()));
    assert!(z.innen_aus(&leitung, None).huelle.is_nan());
    let gehalten = effektiv(&ton[24_000..48_000]);
    assert!(gehalten > 0.01, "gehalten {gehalten}");
    assert!(z.ruht() && ton[95_000..].iter().all(|x| *x == (0.0, 0.0)));
    // Mehrstimmig: Eine neue Note bindet nie und nimmt keine klingende Instanz.
    assert!(!z.bindet(true) && !z.uebernimmt());
}

/// Fehlt eine Bank, spielen die übrigen; kommt sie im Ton dazu, blendet sie weich ein. Fehlen alle, verfällt der Ton.
#[test]
fn ohne_eine_bank_spielt_der_rest() {
    lade();
    let alle = BAENKE.map(|b| klangbank::bereit(b).map(|(bank, kerne)| Quelle { bank, kerne }));
    assert!(alle.iter().all(Option::is_some));
    let w = werte(&[("sample.motion", 0.0), ("hekate.impact", 0.0)]);
    let pegel = |quellen: [Option<Quelle>; 3], takte: usize| {
        let mut h = Hekate::neu(FS, 3);
        h.starte_mit(60, 100, &w, Takt::OHNE);
        let mut leitung = vec![0.0f32; KOPF];
        for _ in 0..takte {
            assert!(h.takt_mit(&mut leitung, &quellen));
        }
        chorpegel(&leitung)
    };
    let voll = pegel(alle, 1_500);
    assert!(voll.iter().all(|p| *p > 0.001), "{voll:?}");
    for fehlt in 0..3 {
        let mut quellen = alle;
        quellen[fehlt] = None;
        let p = pegel(quellen, 1_500);
        for (c, x) in p.iter().enumerate() {
            if c == fehlt {
                assert_eq!(*x, 0.0, "die fehlende Bank schweigt");
            } else {
                assert_eq!(
                    x.to_bits(),
                    voll[c].to_bits(),
                    "die übrigen klingen wie sonst"
                );
            }
        }
    }

    // Die dritte Bank lädt noch und kommt nach einer halben Sekunde dazu: kein Knack.
    let mut h = Hekate::neu(FS, 3);
    h.starte_mit(60, 100, &w, Takt::OHNE);
    let mut leitung = vec![0.0f32; KOPF];
    let mut ton = Vec::new();
    for takt in 0..6_000 {
        let quellen = if takt < 1_500 {
            [alle[0], alle[1], None]
        } else {
            alle
        };
        assert!(h.takt_mit(&mut leitung, &quellen));
        let puffer = &leitung[KOPF - 32..];
        ton.extend((0..16).map(|i| (puffer[2 * i], puffer[2 * i + 1])));
    }
    let ruhig = sprung(&ton[16_000..23_000]);
    let kommt = sprung(&ton[23_900..32_000]);
    assert!(kommt < 2.5 * ruhig, "Sprung {kommt} gegen {ruhig}");
    assert!(chorpegel(&leitung)[2] > 0.001);

    // Ohne jede Bank: Der gehaltene Ton wartet und verfällt, der losgelassene sofort.
    let mut h = Hekate::neu(FS, 3);
    h.starte_mit(60, 100, &w, Takt::OHNE);
    for _ in 0..200_000 {
        assert!(!h.takt_mit(&mut leitung, &[None; 3]));
    }
    assert!(h.ruht());
}

/// Die drei Pegel sind drei Chöre: In jeder Ecke des Dreiecks klingt genau einer, und die Mitte ist so laut wie eine
/// Ecke (leistungsgleich).
#[test]
fn jede_ecke_ist_ein_chor() {
    lade();
    let miss = |p: [f32; 3]| {
        let w = werte(&[
            ("hekate.choir", p[0]),
            ("hekate.strings", p[1]),
            ("hekate.brass", p[2]),
            ("sample.motion", 0.0),
            // Der zweite Spieler läse dieselbe Prüfaufnahme leicht verstimmt: Der Pegel schwebte.
            ("sample.players", 0.0),
        ]);
        let mut z = GeraeteZustand::neu(GeraeteStimme::TuttiPoly, FS);
        z.anschlag(60, 100, &w, 11, Metallquelle::OHNE);
        let mut leitung = vec![0.0f32; KOPF];
        for _ in 0..24_000 {
            z.naechstes_stereo_mit(&mut leitung);
        }
        chorpegel(&leitung)
    };
    for c in 0..3 {
        let mut p = [0.0; 3];
        p[c] = 1.0;
        let gemessen = miss(p);
        for (i, x) in gemessen.iter().enumerate() {
            assert_eq!(*x > 0.001, i == c, "Ecke {c}: {gemessen:?}");
        }
    }
    let mitte = miss([0.577; 3]);
    let ecke = miss([1.0, 0.0, 0.0])[0];
    let summe = mitte.iter().map(|x| x * x).sum::<f32>().sqrt();
    assert!(
        (summe / ecke - 1.0).abs() < 0.1,
        "Mitte {summe}, Ecke {ecke}"
    );
}

/// Jeder Spieler hat seine Stimmung, seinen Einsatz und sein Schweben: 8 bis 15 Cent daneben (tief bis 21), 0 bis 50 ms
/// später, nie zwei im selben Tempo. Dieselbe Saat gibt denselben Satz, eine andere einen anderen.
#[test]
fn jeder_spieler_ist_fuer_sich() {
    lade();
    let satz = |note: u8, saat: u32, spielart: f32| {
        let w = werte(&[("hekate.articulation", spielart)]);
        let mut h = Hekate::neu(FS, saat);
        h.starte_mit(note, 100, &w, Takt::OHNE);
        let mut leitung = vec![0.0f32; KOPF];
        h.naechstes_stereo(&mut leitung);
        let mut alle = Vec::new();
        for c in 0..3 {
            for i in 0..4 {
                alle.extend(spieler(&leitung, FS, c, i).map(|s| (i, s)));
            }
        }
        alle
    };
    let mut summe = 0.0f32;
    let mut viele = 0;
    for saat in 0..200u32 {
        for note in [36u8, 60, 72] {
            let alle = satz(note, saat, 0.0);
            assert!(alle.len() >= 9, "{note}: {}", alle.len());
            for (i, [cent, spaeter, langsam, schnell]) in &alle {
                let weit = cent.abs();
                if *i == 0 {
                    assert!(
                        weit <= 4.1 && *spaeter <= 10.0,
                        "Haupt {cent} Cent, {spaeter} ms"
                    );
                } else {
                    assert!((7.9..=20.4).contains(&weit), "{cent} Cent");
                    assert!((8.0..=50.0).contains(spaeter), "{spaeter} ms");
                }
                assert!((0.8..=1.2).contains(langsam) && (0.8..=1.2).contains(schnell));
                summe += cent;
                viele += 1;
            }
            // Keine zwei Spieler schweben im selben Tempo.
            for (n, (_, a)) in alle.iter().enumerate() {
                assert!(alle[..n].iter().all(|(_, b)| a[2] != b[2] && a[3] != b[3]));
            }
            assert_eq!(alle, satz(note, saat, 0.0), "dieselbe Saat, derselbe Satz");
        }
    }
    assert!(
        (summe / viele as f32).abs() < 1.0,
        "im Mittel stimmt der Satz: {summe} / {viele}"
    );
    assert_ne!(satz(60, 1, 0.0), satz(60, 2, 0.0));
    // Kurze Töne setzen höchstens 14 ms auseinander ein.
    assert!(satz(60, 5, 2.0).iter().all(|(_, s)| s[1] <= 14.0));
}

/// Die Schwelle wächst über ihre Takte und liegt im Raster: Ein Akkord in der Mitte der Spanne setzt dort ein, wo der
/// erste gerade steht; am Ende ist der Ton so laut wie ohne Schwelle.
#[test]
fn die_schwelle_waechst_ueber_takte() {
    lade();
    let laut = |stufe: f32, lage: f64, ab: usize, n: usize| {
        let w = werte(&[
            ("hekate.swellBars", stufe),
            ("hekate.swellDepth", 1.0),
            ("sample.motion", 0.0),
            // Zwei verstimmte Leser derselben Prüfaufnahme schweben gegeneinander; das wäre kein Pegel der Schwelle.
            ("sample.players", 0.0),
            ("hekate.impact", 0.0),
        ]);
        let mut z = GeraeteZustand::neu(GeraeteStimme::TuttiPoly, FS);
        z.anschlag(60, 100, &w, 5, im_takt(lage));
        let mut leitung = vec![0.0f32; KOPF];
        let ton: Vec<(f32, f32)> = (0..ab + n)
            .map(|_| z.naechstes_stereo_mit(&mut leitung))
            .collect();
        effektiv(&ton[ab..])
    };
    // Zwei Takte sind vier Sekunden.
    let stufe = SCHWELLEN.iter().position(|n| *n == 2.0).unwrap() as f32;
    let (anfang, mitte, ende) = (
        laut(stufe, 0.0, 12_000, 4_800),
        laut(stufe, 0.0, 96_000, 4_800),
        laut(stufe, 0.0, 192_000, 4_800),
    );
    // Leise, dann 6 dB mehr, am Ende noch einmal 13 dB: Der größte Zuwachs liegt vor dem Ziel.
    assert!(
        anfang * 1.8 < mitte && mitte * 3.0 < ende,
        "{anfang} {mitte} {ende}"
    );
    let ohne = laut(0.0, 0.0, 192_000, 4_800);
    assert!((ende / ohne - 1.0).abs() < 0.02, "{ende} statt {ohne}");
    // Ein Anschlag nach einem Takt steht in der Mitte der Spanne, einer knapp vor dem nächsten Raster an ihrem Anfang.
    let dazu = laut(stufe, 5.0, 12_000, 4_800);
    assert!(dazu > 1.8 * anfang, "{dazu} gegen {anfang}");
    let knapp = laut(stufe, 3.99, 12_000, 4_800);
    assert!(
        (knapp / anfang - 1.0).abs() < 0.05,
        "{knapp} statt {anfang}"
    );
}

/// Oktaven, zweiter Spieler, Pegel und Vokal wirken im gehaltenen Ton, ohne zu knacken, und kosten nur, wenn sie klingen.
#[test]
fn regler_wirken_im_ton_ohne_knack() {
    lade();
    let grund = werte(&[("sample.players", 0.0), ("sample.motion", 0.0)]);
    let mut h = Hekate::neu(FS, 9);
    h.starte_mit(60, 100, &grund, Takt::OHNE);
    let mut leitung = vec![0.0f32; KOPF];
    let mut ton = Vec::new();
    let mut spiele = |h: &mut Hekate, n: usize| {
        let ab = ton.len();
        ton.extend((0..n).map(|_| h.naechstes_stereo(&mut leitung)));
        sprung(&ton[ab.max(1) - 1..])
    };
    spiele(&mut h, 12_000);
    let ruhig = spiele(&mut h, 12_000);
    // Die Prüfbank hat eine Ebene und einen Vokal: ein Leser je Spieler.
    assert_eq!(h.leser(), 3);
    for (kennung, wert) in [
        ("hekate.octaveDown", 1.0),
        ("hekate.octaveUp", 1.0),
        ("sample.players", 1.0),
        ("hekate.brass", 0.0),
        ("sample.color", 1.0),
    ] {
        let mut jetzt = grund;
        jetzt[usize::from(param_index(GeraeteStimme::TuttiPoly, kennung).unwrap())] = wert;
        h.setze_werte(&jetzt);
        let s = spiele(&mut h, 12_000);
        assert!(s < 6.0 * ruhig, "{kennung}: Sprung {s} gegen {ruhig}");
        let leser = match kennung {
            "hekate.brass" => 2,
            "sample.color" => 3,
            _ => 6,
        };
        assert_eq!(h.leser(), leser, "{kennung}");
    }
    h.loslassen();
    spiele(&mut h, 192_000);
    assert!(h.ruht());
}

/// Ein hoher Ton bringt den Chor nicht über seinen Umfang: Er singt ihn eine Oktave tiefer, Streicher und Blech spielen
/// ihn, wo er steht. Oktaven außerhalb des Umfangs bleiben weg.
#[test]
fn der_chor_bleibt_in_seinem_umfang() {
    lade();
    let leser_bei = |note: u8| {
        let w = werte(&[
            ("sample.players", 0.0),
            ("hekate.octaveDown", 1.0),
            ("hekate.octaveUp", 1.0),
            ("sample.motion", 0.0),
        ]);
        let mut h = Hekate::neu(FS, 1);
        h.starte_mit(note, 100, &w, Takt::OHNE);
        let mut leitung = vec![0.0f32; KOPF];
        for _ in 0..9_600 {
            let (l, r) = h.naechstes_stereo(&mut leitung);
            assert!(l.is_finite() && r.is_finite());
        }
        h.leser()
    };
    assert_eq!(leser_bei(60), 9, "in der Mitte alle Oktaven");
    assert_eq!(leser_bei(80), 7, "die 92 spielen nur die Streicher");
    for note in [0, 12, 100, 127] {
        assert!(
            leser_bei(note) >= 3,
            "jeder Chor findet seine Oktave: {note}"
        );
    }
}

#[test]
fn der_zustand_bleibt_klein_und_die_tafel_passt() {
    assert!(
        std::mem::size_of::<Hekate>() <= 240,
        "{}",
        std::mem::size_of::<Hekate>()
    );
    let w = vorgaben(GeraeteStimme::TuttiPoly);
    let braucht: Vec<BankKennung> = baenke_der_werte(GeraeteStimme::TuttiPoly, &w).collect();
    assert_eq!(braucht, BAENKE);
    let eine: Vec<BankKennung> =
        baenke_der_werte(GeraeteStimme::BankPoly, &vorgaben(GeraeteStimme::BankPoly)).collect();
    assert_eq!(eine, [BankKennung::Chor]);
    assert_eq!(baenke_der_werte(GeraeteStimme::DrumKick, &w).count(), 0);
    let schwellen = tafel(GeraeteStimme::TuttiPoly)
        .iter()
        .find(|p| p.kennung == "hekate.swellBars")
        .and_then(|p| p.stufen)
        .unwrap();
    assert_eq!(schwellen.len(), SCHWELLEN.len());
}

/// Jeder Werksklang klingt, bleibt endlich, endet nach dem Loslassen und bringt seinen Raum mit; alle Ecken der Tafel
/// ebenso.
#[test]
fn jeder_werksklang_klingt_und_endet() {
    lade();
    let def = GeraeteArt::Tutti.def();
    assert!(def.presets.len() >= 8);
    let mut faelle: Vec<(String, Werte)> = def
        .presets
        .iter()
        .map(|p| {
            assert!(preset_raum(p.kennung).is_some(), "{}", p.kennung);
            (p.kennung.to_owned(), p.werte_fuer("tutti").unwrap())
        })
        .collect();
    let grund = vorgaben(GeraeteStimme::TuttiPoly);
    for (i, p) in tafel(GeraeteStimme::TuttiPoly).iter().enumerate() {
        for ecke in [p.min, p.max] {
            let mut w = grund;
            w[i] = ecke as f32;
            faelle.push((format!("{} = {ecke}", p.kennung), w));
        }
    }
    for (name, w) in faelle {
        let mut z = GeraeteZustand::neu(GeraeteStimme::TuttiPoly, FS);
        z.anschlag(57, 110, &w, 3, im_takt(1.5));
        let mut leitung = vec![0.0f32; KOPF];
        let mut laut = 0.0f32;
        for _ in 0..48_000 {
            let (l, r) = z.naechstes_stereo_mit(&mut leitung);
            assert!(l.is_finite() && r.is_finite(), "{name}");
            laut = laut.max(l.abs()).max(r.abs());
        }
        assert!(laut < 4.0, "{name}: {laut}");
        if name.starts_with("hekate-") {
            assert!(laut > 1.0e-4, "{name}: {laut}");
        }
        z.loslassen();
        for _ in 0..(16 * 48_000) {
            z.naechstes_stereo_mit(&mut leitung);
            if z.ruht() {
                break;
            }
        }
        assert!(z.ruht(), "{name} endet nicht");
    }
}
