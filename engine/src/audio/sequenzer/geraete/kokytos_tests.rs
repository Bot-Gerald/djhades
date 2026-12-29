//! Prüfungen von Kokytos an gerechneten Aufnahmen: Sinus, Klicks und die Kunststimme des Stimmkerns.

use std::sync::Arc;

use super::katalog::{GeraeteArt, GeraeteStimme, param_index, preset_raum, tafel, vorgaben};
use super::kokytos::{ERSTE_TASTE, Kokytos, LEITUNG, SCHLEIFENTAKTE, STOTTERSTUFEN, von_selbst};
use super::kokytos_gut::{self, Material, Schnipselgut};
use super::{GERAET_PARAM_MAX, GeraeteZustand, Metallquelle, Takt};
use crate::audio::Stimme;
use crate::audio::sequenzer::{Klangart, Klangzustand, NotenDauer, NotenInstanzId, Sequenzer};
use crate::decode::{GeteilterTrack, TrackPuffer};

const FS: f32 = 48_000.0;
/// Ein Takt bei 120 BPM.
const TAKT_120: usize = 96_000;
type Werte = [f32; GERAET_PARAM_MAX];

fn werte(liste: &[(&str, f32)]) -> Werte {
    let mut w = vorgaben(GeraeteStimme::SlicePoly);
    for (kennung, wert) in liste {
        w[usize::from(param_index(GeraeteStimme::SlicePoly, kennung).expect(kennung))] = *wert;
    }
    w
}

fn sinus(frames: usize, hz: f64) -> Vec<[f32; 2]> {
    (0..frames)
        .map(|i| {
            let w = std::f64::consts::TAU * hz * i as f64 / f64::from(FS);
            [(0.5 * w.sin()) as f32, (0.25 * w.cos()) as f32]
        })
        .collect()
}

fn gut_aus(stereo: &[[f32; 2]], grenzen: &[u32]) -> Schnipselgut {
    let m = Material::aus_abschnitt(stereo, FS as u32, grenzen).unwrap();
    Schnipselgut::neu(Arc::new(m), FS)
}

/// `teile` gleiche Stücke.
fn gleich(frames: usize, teile: u32) -> Vec<u32> {
    (0..teile).map(|i| i * (frames as u32 / teile)).collect()
}

fn tempo(frames: f32) -> Takt {
    Takt { frames, lage: 0.0 }
}

/// Ein Ton samt Leitung.
struct Lauf {
    k: Kokytos,
    leitung: Vec<f32>,
}

impl Lauf {
    fn neu(note: u8, w: &Werte, takt: f32) -> Self {
        let mut k = Kokytos::neu(FS, 11);
        k.starte_mit(note, 100, w, tempo(takt));
        Self {
            k,
            leitung: vec![0.0; LEITUNG],
        }
    }

    fn weiter(&mut self, gut: Option<&Schnipselgut>, n: usize) -> Vec<(f32, f32)> {
        (0..n)
            .map(|_| self.k.naechstes_stereo(&mut self.leitung, gut))
            .collect()
    }
}

fn sprung(x: &[(f32, f32)]) -> f32 {
    x.windows(2)
        .map(|p| (p[1].0 - p[0].0).abs().max((p[1].1 - p[0].1).abs()))
        .fold(0.0, f32::max)
}

fn effektiv(x: &[(f32, f32)]) -> f32 {
    (x.iter().map(|(l, r)| l * l + r * r).sum::<f32>() / (2 * x.len()).max(1) as f32).sqrt()
}

/// Steigende Nulldurchgänge links je Sekunde.
fn hz(x: &[(f32, f32)]) -> f32 {
    let n = x
        .windows(2)
        .filter(|p| p[0].0 <= 0.0 && p[1].0 > 0.0)
        .count();
    n as f32 * FS / x.len() as f32
}

fn gleicht(aus: &[(f32, f32)], soll: impl Fn(usize) -> [f32; 2], genau: f32, was: &str) {
    for (i, (l, r)) in aus.iter().enumerate() {
        let s = soll(i);
        assert!(
            (l - s[0]).abs() < genau && (r - s[1]).abs() < genau,
            "{was}: Frame {i}: ({l}, {r}) statt {s:?}"
        );
    }
}

/// Eine Schleife im eigenen Tempo ist die Aufnahme selbst: an den Schnitten der acht Teile und am Umlauf.
#[test]
fn die_schleife_im_eigenen_tempo_ist_die_aufnahme() {
    let x = sinus(TAKT_120, 220.0);
    let gut = gut_aus(&x, &gleich(TAKT_120, 8));
    assert_eq!(gut.material().schnipsel().len(), 8);
    for wiedergabe in [0.0, 1.0] {
        let w = werte(&[("slice.mode", 2.0), ("slice.stretch", wiedergabe)]);
        let mut lauf = Lauf::neu(ERSTE_TASTE, &w, TAKT_120 as f32);
        let aus = lauf.weiter(Some(&gut), 2 * TAKT_120 + 9_600);
        // Der Pegel des Anschlags 100 liegt 0,03 % über eins.
        gleicht(&aus[64..], |i| x[(i + 64) % TAKT_120], 1.0e-3, "Schleife");
        lauf.k.loslassen();
        let ende = lauf.weiter(Some(&gut), 12_000);
        assert!(lauf.k.ruht() && ende[11_000..].iter().all(|x| *x == (0.0, 0.0)));
        assert!(sprung(&ende) < 0.02, "das Loslassen knackt nicht");
    }
}

/// Die Taste einer Schleife wählt, bei welchem Schnipsel sie beginnt.
#[test]
fn die_taste_waehlt_den_anfang_der_schleife() {
    let x = sinus(TAKT_120, 220.0);
    let gut = gut_aus(&x, &gleich(TAKT_120, 8));
    let w = werte(&[("slice.mode", 2.0)]);
    let mut lauf = Lauf::neu(ERSTE_TASTE + 3, &w, TAKT_120 as f32);
    let aus = lauf.weiter(Some(&gut), 30_000);
    gleicht(
        &aus[96..],
        |i| x[(36_000 + 96 + i) % TAKT_120],
        1.0e-3,
        "ab dem vierten Schnipsel",
    );
}

/// 64 Takte in fremdem Tempo, mit einem Tempowechsel in der Mitte: Jeder Schlag fällt auf seine Zeit.
#[test]
fn die_schleife_bleibt_ueber_64_takte_im_takt() {
    // Ein Klick je Achtel, 72 Frames hinter dem Anfang seines Schnipsels.
    let mut x = vec![[0.0f32; 2]; TAKT_120];
    for i in 0..8 {
        for (k, f) in x[i * 12_000 + 72..][..48].iter_mut().enumerate() {
            *f = [0.8 * (1.0 - k as f32 / 48.0); 2];
        }
    }
    let grenzen = gleich(TAKT_120, 8);
    let gut = gut_aus(&x, &grenzen);
    for (stretch, vorn) in [(1.0, 72.0), (0.0, 72.0)] {
        let w = werte(&[("slice.mode", 2.0), ("slice.stretch", stretch)]);
        // 138,7 BPM, ab Takt 32 dann 96,3 BPM.
        let (schnell, langsam) = (240.0 * FS / 138.7, 240.0 * FS / 96.3);
        let mut lauf = Lauf::neu(ERSTE_TASTE, &w, schnell);
        let bis = (32.0 * f64::from(schnell)) as usize;
        let mut anfang = 0usize;
        let mut geprueft = 0;
        for (takt, je) in [
            (schnell, bis),
            (langsam, (32.0 * f64::from(langsam)) as usize),
        ] {
            if anfang > 0 {
                lauf.k.tempo(tempo(takt));
            }
            let aus = lauf.weiter(Some(&gut), je);
            let achtel = f64::from(takt) / 8.0;
            let s = TAKT_120 as f64 / f64::from(takt);
            for n in [1usize, 2, 7, 100, 128, 200, 254] {
                let weg = if stretch == 0.0 { vorn / s } else { vorn };
                let soll = n as f64 * achtel + weg;
                let ab = (soll - 400.0) as usize;
                let hoch = aus[ab..ab + 900]
                    .iter()
                    .enumerate()
                    .max_by(|a, b| a.1.0.abs().total_cmp(&b.1.0.abs()))
                    .unwrap();
                assert!(hoch.1.0.abs() > 0.4, "Achtel {n}: {}", hoch.1.0);
                let ist = (ab + hoch.0) as f64;
                assert!((ist - soll).abs() < 24.0, "Achtel {n}: {ist} statt {soll}");
                geprueft += 1;
            }
            anfang += je;
        }
        assert_eq!(geprueft, 14);
    }
}

/// Acht Schnipsel, Taste für Taste im Takt der Aufnahme gespielt: am Schnitt weder Lücke noch Knack.
#[test]
fn schnipsel_auf_tasten_reihen_sich_ohne_knack() {
    let x = sinus(TAKT_120, 220.0);
    let gut = gut_aus(&x, &gleich(TAKT_120, 8));
    let w = werte(&[("slice.hold", 1.0)]);
    let mut summe = vec![(0.0f32, 0.0f32); TAKT_120];
    for i in 0..8 {
        let mut lauf = Lauf::neu(ERSTE_TASTE + i as u8, &w, TAKT_120 as f32);
        // Jeder Schnipsel endet von selbst, gleich hinter seinem Schnitt; seinen Platz gibt er wenig später frei.
        let aus = lauf.weiter(Some(&gut), 14_000);
        assert!(aus[12_200..].iter().all(|x| *x == (0.0, 0.0)), "Taste {i}");
        assert!(lauf.k.ruht(), "Taste {i} gibt ihren Platz frei");
        for (z, a) in summe[i * 12_000..].iter_mut().zip(&aus) {
            z.0 += a.0;
            z.1 += a.1;
        }
    }
    gleicht(
        &summe[64..TAKT_120 - 200],
        |i| x[i + 64],
        1.0e-3,
        "acht Tasten",
    );
    // Und die Tasten darüber beginnen wieder von vorn.
    let mut lauf = Lauf::neu(ERSTE_TASTE + 8, &w, TAKT_120 as f32);
    let aus = lauf.weiter(Some(&gut), 4_000);
    gleicht(&aus[64..], |i| x[i + 64], 1.0e-3, "neunte Taste");
}

/// Spielart „Ton“: Die Taste gibt die Tonhöhe, die Länge bleibt; auf Band wird der Ton mit der Höhe kürzer.
#[test]
fn ein_ton_folgt_der_taste_und_haelt_seine_laenge() {
    let x = sinus(48_000, 220.0);
    let gut = gut_aus(&x, &[0]);
    let ton = gut.material().schnipsel()[0].ton;
    assert!((ton - 57.0).abs() < 0.1, "erkannt: {ton}");
    for (note, soll) in [(57u8, 220.0f32), (64, 329.63), (69, 440.0), (50, 146.83)] {
        let w = werte(&[("slice.mode", 1.0), ("slice.hold", 1.0)]);
        let mut lauf = Lauf::neu(note, &w, TAKT_120 as f32);
        let aus = lauf.weiter(Some(&gut), 60_000);
        let ist = hz(&aus[4_800..43_200]);
        assert!(
            (ist / soll - 1.0).abs() < 0.02,
            "Taste {note}: {ist} Hz statt {soll}"
        );
        let klingt = aus.iter().rposition(|x| x.0.abs() > 0.02).unwrap();
        assert!(
            (46_000..48_400).contains(&klingt),
            "Taste {note}: {klingt} Frames"
        );
        // Der Pegel bleibt über die Sprünge hinweg stehen.
        let (a, b) = (
            effektiv(&aus[4_800..24_000]),
            effektiv(&aus[24_000..43_200]),
        );
        assert!((a / b - 1.0).abs() < 0.05, "Taste {note}: {a} und {b}");

        let band = werte(&[
            ("slice.mode", 1.0),
            ("slice.hold", 1.0),
            ("slice.stretch", 0.0),
        ]);
        let mut lauf = Lauf::neu(note, &band, TAKT_120 as f32);
        let aus = lauf.weiter(Some(&gut), 80_000);
        let klingt = aus.iter().rposition(|x| x.0.abs() > 0.02).unwrap() as f32;
        let laenge = 48_000.0 * 220.0 / soll;
        assert!(
            (klingt / laenge - 1.0).abs() < 0.02,
            "Band, Taste {note}: {klingt} statt {laenge}"
        );
    }
}

#[test]
fn rueckwaerts_liest_die_aufnahme_von_hinten() {
    let x = sinus(24_000, 330.0);
    let gut = gut_aus(&x, &[0]);
    let w = werte(&[("slice.reverse", 1.0), ("slice.hold", 1.0)]);
    let mut lauf = Lauf::neu(ERSTE_TASTE, &w, TAKT_120 as f32);
    let aus = lauf.weiter(Some(&gut), 24_000);
    // Der Rand der Aufnahme (80 Frames) bleibt für die Blende frei.
    gleicht(
        &aus[96..23_600],
        |i| x[24_000 - 80 - 96 - i],
        1.0e-3,
        "rückwärts",
    );
    assert!(lauf.k.ruht() || lauf.weiter(Some(&gut), 200).last() == Some(&(0.0, 0.0)));
}

/// Stottern: Jede Zelle beginnt wieder an derselben Stelle; ausgeschaltet läuft die Aufnahme weiter, als wäre nichts.
#[test]
fn stottern_wiederholt_dieselbe_stelle_im_takt() {
    let x = sinus(TAKT_120, 221.3);
    let gut = gut_aus(&x, &[0]);
    let sechzehntel = STOTTERSTUFEN.iter().position(|s| *s == 0.0625).unwrap() as f32;
    let aus_w = werte(&[("slice.hold", 1.0)]);
    let an_w = werte(&[("slice.hold", 1.0), ("slice.stutter", sechzehntel)]);
    // Von Anfang an: jede Zelle von 6000 Frames ist die erste.
    let mut lauf = Lauf::neu(ERSTE_TASTE, &an_w, TAKT_120 as f32);
    let aus = lauf.weiter(Some(&gut), 30_000);
    for zelle in 1..4 {
        let ab = zelle * 6_000;
        gleicht(&aus[ab + 80..ab + 5_900], |i| x[i + 80], 1.0e-3, "Zelle");
    }
    // Mitten im Ton ein und wieder aus.
    let mut lauf = Lauf::neu(ERSTE_TASTE, &aus_w, TAKT_120 as f32);
    let mut aus = lauf.weiter(Some(&gut), 14_400);
    lauf.k.setze_werte(&an_w);
    aus.extend(lauf.weiter(Some(&gut), 14_400));
    lauf.k.setze_werte(&aus_w);
    aus.extend(lauf.weiter(Some(&gut), 14_400));
    // Die Zelle ab 12000 läuft zu Ende, die nächsten beginnen bei 12000. Die Blende dorthin beginnt einen Kontrolltakt
    // vor der Zelle: An ihrem Anfang steht der neue Kopf genau auf ihrem ersten Frame.
    gleicht(
        &aus[64..17_984],
        |i| x[i + 64],
        1.0e-3,
        "bis zur ersten Zelle",
    );
    gleicht(
        &aus[18_080..23_900],
        |i| x[12_080 + i],
        1.0e-3,
        "zweite Zelle",
    );
    gleicht(
        &aus[24_080..28_800],
        |i| x[12_080 + i],
        1.0e-3,
        "dritte Zelle",
    );
    gleicht(
        &aus[28_900..43_000],
        |i| x[28_900 + i],
        1.0e-3,
        "wieder frei",
    );
    assert!(sprung(&aus) < 0.06, "Sprung {}", sprung(&aus));
}

/// Wieder aus läuft eine Wiederholung weiter, als wäre nie gestottert worden, auch nach einem Tempowechsel.
#[test]
fn nach_dem_stottern_bleibt_die_wiederholung_im_raster() {
    let x = sinus(24_000, 221.3);
    let gut = gut_aus(&x, &[0]);
    let sechzehntel = STOTTERSTUFEN.iter().position(|s| *s == 0.0625).unwrap() as f32;
    let aus_w = werte(&[("slice.hold", 2.0)]);
    let an_w = werte(&[("slice.hold", 2.0), ("slice.stutter", sechzehntel)]);
    let spiele = |gestottert: bool| {
        let mut lauf = Lauf::neu(ERSTE_TASTE, &aus_w, TAKT_120 as f32);
        let mut aus = lauf.weiter(Some(&gut), 14_400);
        if gestottert {
            lauf.k.setze_werte(&an_w);
        }
        aus.extend(lauf.weiter(Some(&gut), 19_200));
        lauf.k.tempo(tempo(80_000.0));
        aus.extend(lauf.weiter(Some(&gut), 14_400));
        lauf.k.setze_werte(&aus_w);
        aus.extend(lauf.weiter(Some(&gut), 60_000));
        aus
    };
    let (ohne, mit) = (spiele(false), spiele(true));
    assert!(mit[20_000..47_000] != ohne[20_000..47_000], "es stottert");
    gleicht(
        &mit[48_200..],
        |i| [ohne[48_200 + i].0, ohne[48_200 + i].1],
        1.0e-3,
        "nach dem Stottern",
    );
}

/// Das Tor schließt nach seinem Teil der Zelle und öffnet mit der nächsten.
#[test]
fn das_tor_schliesst_im_takt() {
    let x = sinus(TAKT_120, 220.0);
    let gut = gut_aus(&x, &gleich(TAKT_120, 8));
    let w = werte(&[("slice.mode", 2.0), ("slice.gate", 0.5)]);
    let mut lauf = Lauf::neu(ERSTE_TASTE, &w, TAKT_120 as f32);
    let aus = lauf.weiter(Some(&gut), 48_000);
    for achtel in 0..4 {
        let ab = achtel * 12_000;
        assert!(
            effektiv(&aus[ab + 200..ab + 5_800]) > 0.2,
            "Achtel {achtel} offen"
        );
        assert!(
            effektiv(&aus[ab + 6_300..ab + 11_900]) < 1.0e-6,
            "Achtel {achtel} zu"
        );
    }
}

/// Fehlt die Aufnahme, bleibt der Ton still und gibt seinen Platz frei; wechselt sie im Klingen, endet er ohne Knack.
#[test]
fn eine_fehlende_oder_gewechselte_aufnahme_bricht_nichts() {
    let w = werte(&[]);
    let mut lauf = Lauf::neu(ERSTE_TASTE, &w, TAKT_120 as f32);
    assert_eq!(lauf.weiter(None, 4), [(0.0, 0.0); 4]);
    assert!(lauf.k.ruht());

    let x = sinus(48_000, 220.0);
    let (eine, andere) = (gut_aus(&x, &[0]), gut_aus(&x, &[0, 24_000]));
    for danach in [None, Some(&andere)] {
        let mut lauf = Lauf::neu(ERSTE_TASTE, &w, TAKT_120 as f32);
        // Mitten auf einem Scheitel.
        let mut aus = lauf.weiter(Some(&eine), 9_600 + 55);
        aus.extend(lauf.weiter(danach, 2_000));
        assert!(lauf.k.ruht(), "der Ton endet");
        assert!(sprung(&aus) < 0.03, "Sprung {}", sprung(&aus));
        assert_eq!(aus.last(), Some(&(0.0, 0.0)));
    }
    // Eine zu kurze Leitung schweigt, statt zu brechen.
    let mut k = Kokytos::neu(FS, 1);
    k.starte_mit(ERSTE_TASTE, 100, &w, Takt::OHNE);
    assert_eq!(k.naechstes_stereo(&mut [0.0; 8], Some(&eine)), (0.0, 0.0));
    assert!(k.ruht());
}

/// Tonhöhe ohne Kehle und Kehle ohne Tonhöhe: der Stimmkern in der Leitung, an der Kunststimme.
#[test]
fn die_stimme_singt_die_taste() {
    let verschachtelt =
        crate::analyze::stimme::tests::kunststimme(&[(57.0, 0.9), (60.0, 0.9)], 0.0);
    let x: Vec<[f32; 2]> = verschachtelt.as_chunks::<2>().0.to_vec();
    let gut = gut_aus(&x, &[0, 43_200]);
    let w = werte(&[
        ("slice.mode", 1.0),
        ("slice.stretch", 2.0),
        ("slice.hold", 1.0),
    ]);
    // Ohne Stimmspur dehnt er wie sonst; mit ihr singt der nächste Ton.
    let mut lauf = Lauf::neu(57, &w, TAKT_120 as f32);
    let gedehnt = lauf.weiter(Some(&gut), 24_000);
    assert!(effektiv(&gedehnt[6_000..]) > 0.01 && lauf.k.gewicht() <= 3);
    gut.bereite_stimme();
    assert!(gut.stimme().is_some());
    for (note, soll) in [(57u8, 220.0f32), (64, 329.6)] {
        let mut lauf = Lauf::neu(note, &w, TAKT_120 as f32);
        let aus = lauf.weiter(Some(&gut), 40_000);
        assert_eq!(lauf.k.gewicht(), 4, "der Stimmkern singt");
        assert!(aus.iter().all(|x| x.0.is_finite() && x.1.is_finite()));
        let laut = effektiv(&aus[12_000..36_000]);
        assert!(laut > 0.01, "Taste {note}: {laut}");
        // Die Grundfrequenz aus der Autokorrelation: Die Welle trägt drei Formanten.
        let mono: Vec<f32> = aus[16_000..20_096].iter().map(|x| x.0).collect();
        let guete = |l: usize| -> f32 {
            mono.iter().zip(&mono[l..]).map(|(a, b)| a * b).sum::<f32>() / (mono.len() - l) as f32
        };
        let p = FS / soll;
        let bester = ((0.8 * p) as usize..(1.25 * p) as usize)
            .max_by(|a, b| guete(*a).total_cmp(&guete(*b)))
            .unwrap();
        let ist = FS / bester as f32;
        assert!(
            (ist / soll - 1.0).abs() < 0.03,
            "Taste {note}: {ist} Hz statt {soll}"
        );
        let mut rest = 0;
        while !lauf.k.ruht() && rest < 40 {
            lauf.weiter(Some(&gut), 4_800);
            rest += 1;
        }
        assert!(lauf.k.ruht(), "der Gesang endet");
    }
}

/// Ohne Stimmspur dehnt er wie sonst.
#[test]
fn der_synth_spricht_auf_jeder_taste_gleich_laut() {
    let verschachtelt = crate::analyze::stimme::tests::kunststimme(&[(57.0, 0.9)], 0.0);
    let x: Vec<[f32; 2]> = verschachtelt.as_chunks::<2>().0.to_vec();
    let gut = gut_aus(&x, &[0]);
    let mit = |hauch: f32| {
        werte(&[
            ("slice.mode", 1.0),
            ("slice.stretch", 3.0),
            ("slice.hold", 1.0),
            ("voice.breath", hauch),
        ])
    };
    let mut lauf = Lauf::neu(57, &mit(0.03), TAKT_120 as f32);
    assert!(effektiv(&lauf.weiter(Some(&gut), 24_000)[6_000..]) > 0.01);
    assert!(lauf.k.gewicht() <= 3, "ohne Stimmspur");
    gut.bereite_stimme();
    let spiele = |note: u8, hauch: f32| {
        let mut lauf = Lauf::neu(note, &mit(hauch), TAKT_120 as f32);
        let aus = lauf.weiter(Some(&gut), 34_000);
        assert_eq!(lauf.k.gewicht(), 4, "der Stimmkern spricht");
        assert!(aus.iter().all(|x| x.0.is_finite() && x.1.is_finite()));
        aus
    };
    let laut: Vec<f32> = (41u8..=77)
        .step_by(6)
        .map(|note| 20.0 * effektiv(&spiele(note, 0.03)[9_600..33_600]).log10())
        .collect();
    let leiseste = laut.iter().copied().fold(f32::MAX, f32::min);
    let lauteste = laut.iter().copied().fold(f32::MIN, f32::max);
    assert!(
        leiseste > -40.0 && lauteste - leiseste <= 3.5,
        "Lautheit je Taste {laut:?}"
    );
    // Wie sehr sich die Welle nach einer Periode der Taste wiederholt.
    let periodisch = |hauch: f32| {
        let aus = spiele(57, hauch);
        let mono: Vec<f32> = aus[16_000..24_192].iter().map(|x| x.0).collect();
        let p = (FS / 220.0).round() as usize;
        let summe = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
        let n = mono.len() - p;
        summe(&mono[..n], &mono[p..]) / summe(&mono[..n], &mono[..n]).max(1.0e-12)
    };
    let (ton, hauch) = (periodisch(0.03), periodisch(1.0));
    assert!(ton > 0.6 && hauch < 0.4, "Synth {ton}, Flüstern {hauch}");
}

/// Die Kehle „Chor“ im ganzen Sequenzer: Der Regler holt seine Klangbank, und in jeder Blockgröße klingen dieselben
/// Bits, live wie in der Datei.
#[test]
fn der_chor_holt_seine_bank_und_klingt_in_jeder_blockgroesse_gleich() {
    use super::katalog::{baenke_der_werte, bank_des_reglers, spielt_ohne_bank, wert_pruefen};
    use crate::audio::klangbank::BankKennung;
    let kokytos = GeraeteStimme::SlicePoly;
    assert_eq!(
        bank_des_reglers("slice.stretch", 4.0),
        Some(BankKennung::Chor)
    );
    let braucht = |kehle: f32| -> Vec<BankKennung> {
        baenke_der_werte(kokytos, &werte(&[("slice.stretch", kehle)])).collect()
    };
    assert_eq!(braucht(4.0), [BankKennung::Chor]);
    assert!(braucht(3.0).is_empty() && spielt_ohne_bank(kokytos));

    let verschachtelt = crate::analyze::stimme::tests::kunststimme(&[(57.0, 0.5)], 0.0);
    let clip = als_clip(verschachtelt.as_chunks::<2>().0, &[0]);
    crate::audio::klangbank::wuensche(BankKennung::Chor);
    clip.schnipselgut().unwrap().bereite_stimme();
    let spiele = |block: usize| {
        let mut seq = Sequenzer::neu(FS);
        seq.gain = 1.0;
        seq.live_ein();
        seq.setze_klang(Stimme::Kick, Klangart::Geraet(kokytos));
        assert!(
            seq.setze_clip(Stimme::Kick, Some(Arc::clone(&clip)))
                .is_none()
        );
        for (regler, wert) in [
            ("slice.mode", 1.0),
            ("slice.stretch", 4.0),
            ("slice.mono", 0.0),
        ] {
            let (i, wert, _) = wert_pruefen(kokytos, regler, wert).unwrap();
            seq.setze_geraet_param(Stimme::Kick, i, wert);
        }
        for (event, note) in [(1u32, 57u8), (2, 64)] {
            assert!(
                seq.starte_instanz(Stimme::Kick, id(event), note, 100, NotenDauer::Gate)
                    .is_some()
            );
        }
        let mut aus = Vec::new();
        for n in 0..12_000 {
            if n % block == 0 {
                seq.saeubere();
            }
            aus.push(seq.naechstes_stereo());
        }
        let innen = seq.innen(Stimme::Kick.index());
        assert_eq!(innen.eigen[2], 1.0, "der Chor singt, nicht die Sägen");
        aus
    };
    let (grob, fein) = (spiele(1_024), spiele(64));
    assert!(effektiv(&grob[6_000..]) > 0.01);
    assert!(
        grob.iter()
            .zip(&fein)
            .all(|(a, b)| a.0.to_bits() == b.0.to_bits() && a.1.to_bits() == b.1.to_bits()),
        "die Blockgröße ändert kein Bit"
    );
}

/// Auf null bleibt er, wie er gesungen ist, und Grundton und Leiter ändern keinen Wert.
#[test]
fn der_tonfang_zieht_einen_schnipsel_auf_die_leiter() {
    // 0,4 Halbtöne über dem A der kleinen Oktave: In C-Dur ist A der nächste Ton, in C-Moll das B.
    let verschachtelt = crate::analyze::stimme::tests::kunststimme(&[(57.4, 0.9)], 0.0);
    let x: Vec<[f32; 2]> = verschachtelt.as_chunks::<2>().0.to_vec();
    let gut = gut_aus(&x, &[0]);
    gut.bereite_stimme();
    let spiele = |fang: f32, grund: f32, leiter: f32, hoch: f32| {
        let w = werte(&[
            ("slice.stretch", 2.0),
            ("slice.hold", 1.0),
            ("voice.tune", fang),
            ("voice.root", grund),
            ("voice.scale", leiter),
            ("pitch.transposeSemitones", hoch),
        ]);
        let mut lauf = Lauf::neu(ERSTE_TASTE, &w, TAKT_120 as f32);
        let aus = lauf.weiter(Some(&gut), 34_000);
        assert_eq!(lauf.k.gewicht(), 4, "der Stimmkern singt");
        aus
    };
    // Die Tonhöhe aus der Autokorrelation, auf Bruchteile eines Frames genau.
    let ton = |aus: &[(f32, f32)]| -> f32 {
        let mono: Vec<f32> = aus[16_000..24_192].iter().map(|x| x.0).collect();
        let guete = |l: usize| -> f32 {
            mono.iter().zip(&mono[l..]).map(|(a, b)| a * b).sum::<f32>() / (mono.len() - l) as f32
        };
        let bester = (150usize..260)
            .max_by(|a, b| guete(*a).total_cmp(&guete(*b)))
            .unwrap();
        let (a, b, c) = (guete(bester - 1), guete(bester), guete(bester + 1));
        let p = bester as f32 + 0.5 * (a - c) / (a - 2.0 * b + c);
        69.0 + 12.0 * (FS / p / 440.0).log2()
    };
    for (fang, grund, leiter, hoch, soll) in [
        (0.0f32, 0.0f32, 1.0f32, 0.0f32, 57.4f32),
        (1.0, 0.0, 1.0, 0.0, 57.0),
        (1.0, 0.0, 0.0, 0.0, 58.0),
        // Einen Halbton höher bleibt es C-Dur: 58,4 wird zum H. Ohne verschobenen Grundton käme das B heraus.
        (1.0, 0.0, 1.0, 1.0, 59.0),
        (1.0, 1.0, 1.0, 0.0, 58.0),
    ] {
        let ist = ton(&spiele(fang, grund, leiter, hoch));
        // Ohne Tonfang bleibt das Vibrato der Kunststimme: Dann liegt nur die Mitte fest.
        assert!(
            (ist - soll).abs() < if fang > 0.0 { 0.12 } else { 0.25 },
            "Tonfang {fang}, Grundton {grund}, Leiter {leiter}, Tonhöhe {hoch}: {ist} statt {soll}"
        );
    }
    let bits = |x: &[(f32, f32)]| {
        x.iter()
            .map(|x| (x.0.to_bits(), x.1.to_bits()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        bits(&spiele(0.0, 0.0, 0.0, 3.0)),
        bits(&spiele(0.0, 7.0, 4.0, 3.0)),
        "ohne Tonfang bleibt alles beim Alten"
    );
}

/// Ohne Vibrato ändert sein Tempo keinen Wert.
#[test]
fn die_regler_des_gesangs_wirken_jeder_fuer_sich() {
    let verschachtelt = crate::analyze::stimme::tests::kunststimme(&[(57.0, 0.95)], 0.0);
    let x: Vec<[f32; 2]> = verschachtelt.as_chunks::<2>().0.to_vec();
    let gut = gut_aus(&x, &[0]);
    gut.bereite_stimme();
    let spiele = |mehr: &[(&str, f32)]| {
        let mut liste = vec![("slice.stretch", 2.0f32), ("slice.hold", 1.0)];
        liste.extend_from_slice(mehr);
        let mut lauf = Lauf::neu(ERSTE_TASTE, &werte(&liste), TAKT_120 as f32);
        let aus = lauf.weiter(Some(&gut), 43_000);
        assert_eq!(lauf.k.gewicht(), 4, "der Stimmkern singt");
        assert!(aus.iter().all(|x| x.0.is_finite() && x.1.is_finite()));
        aus
    };
    let bits = |x: &[(f32, f32)]| x.iter().map(|x| x.0.to_bits()).collect::<Vec<_>>();
    let vorgabe = spiele(&[]);
    assert_eq!(
        bits(&vorgabe),
        bits(&spiele(&[("vibrato.rateHz", 8.0)])),
        "ohne Vibrato zählt sein Tempo nicht"
    );
    // Die Spanne der Tonhöhe in Halbtönen, aus Fenstern von je 2048 Frames.
    let spanne = |aus: &[(f32, f32)]| -> f32 {
        let toene: Vec<f32> = (29_000..40_000)
            .step_by(1_000)
            .map(|ab| {
                let mono: Vec<f32> = aus[ab..ab + 2_048].iter().map(|x| x.0).collect();
                let guete = |l: usize| -> f32 {
                    let (a, b) = (&mono[..mono.len() - l], &mono[l..]);
                    let kraft = |x: &[f32]| x.iter().map(|x| x * x).sum::<f32>();
                    a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>()
                        / (kraft(a) * kraft(b)).sqrt().max(1.0e-12)
                };
                let l = (190usize..250)
                    .max_by(|a, b| guete(*a).total_cmp(&guete(*b)))
                    .unwrap();
                12.0 * (FS / l as f32 / 220.0).log2()
            })
            .collect();
        toene.iter().copied().fold(f32::MIN, f32::max)
            - toene.iter().copied().fold(f32::MAX, f32::min)
    };
    let (natur, glatt) = (spanne(&vorgabe), spanne(&spiele(&[("voice.natural", 0.0)])));
    let schwingt = spanne(&spiele(&[("voice.natural", 0.0), ("vibrato.cents", 80.0)]));
    assert!(
        glatt < 0.7 * natur && schwingt > glatt + 0.8,
        "Natur {natur}, glatt {glatt}, Vibrato {schwingt}"
    );
    // Der Zischlaut steht in den ersten 80 ms, der Vokal dahinter.
    let leise = spiele(&[("voice.sibilance", -36.0)]);
    let teil = |aus: &[(f32, f32)], von: usize, bis: usize| effektiv(&aus[von..bis]);
    assert!(teil(&leise, 1_000, 3_000) < 0.5 * teil(&vorgabe, 1_000, 3_000));
    let vokal = teil(&leise, 12_000, 40_000) / teil(&vorgabe, 12_000, 40_000);
    assert!((0.8..1.25).contains(&vokal), "Vokal {vokal}");
    // Der Anteil bei 110 Hz, eine Oktave unter dem Ton.
    let unterton = |aus: &[(f32, f32)]| -> f32 {
        let (mut re, mut im) = (0.0f32, 0.0f32);
        for (i, x) in aus[14_000..40_000].iter().enumerate() {
            let w = std::f32::consts::TAU * (110.0 * i as f32 / FS).fract();
            re += x.0 * w.cos();
            im += x.0 * w.sin();
        }
        re.hypot(im)
    };
    let gerade = [("voice.natural", 0.0f32)];
    let rau = [("voice.natural", 0.0f32), ("voice.rough", 1.0)];
    let (ohne, mit) = (unterton(&spiele(&gerade)), unterton(&spiele(&rau)));
    assert!(mit > 4.0 * ohne, "Unterton {mit} gegen {ohne}");
}

/// Aus rechnet der Kern mit seiner Vorgabe: Der Pegel ändert keinen Wert, und „Synth“ bleibt immer einstimmig.
#[test]
fn die_harmonie_singt_in_der_leiter() {
    use crate::analyze::stimme::kern;
    let verschachtelt = crate::analyze::stimme::tests::kunststimme(&[(60.0, 0.95)], 0.0);
    let x: Vec<[f32; 2]> = verschachtelt.as_chunks::<2>().0.to_vec();
    let gut = gut_aus(&x, &[0]);
    gut.bereite_stimme();
    let spiele = |gewicht: u8, mehr: &[(&str, f32)]| {
        let mut liste = vec![
            ("slice.mode", 1.0f32),
            ("slice.stretch", 2.0),
            ("slice.hold", 1.0),
            ("voice.tune", 1.0),
            ("voice.natural", 0.0),
        ];
        liste.extend_from_slice(mehr);
        let mut lauf = Lauf::neu(60, &werte(&liste), TAKT_120 as f32);
        let aus = lauf.weiter(Some(&gut), 34_000);
        assert_eq!(lauf.k.gewicht(), gewicht, "{mehr:?}");
        assert!(aus.iter().all(|x| x.0.is_finite() && x.1.is_finite()));
        aus
    };
    let bits = |x: &[(f32, f32)]| {
        x.iter()
            .map(|x| (x.0.to_bits(), x.1.to_bits()))
            .collect::<Vec<_>>()
    };
    assert_eq!(kern::vorgaben()[kern::HARMONIE], 0.0);
    let aus = spiele(4, &[]);
    assert_eq!(bits(&aus), bits(&spiele(4, &[("voice.harmonyLevel", 1.0)])));
    let synth = ("slice.stretch", 3.0f32);
    assert_eq!(
        bits(&spiele(4, &[synth])),
        bits(&spiele(4, &[synth, ("voice.harmony", 3.0)])),
        "„Synth“ singt keine Harmonie"
    );
    let kraft = |aus: &[(f32, f32)], ton: f32| -> f32 {
        let hz = f64::from(440.0 * ((ton - 69.0) / 12.0).exp2());
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, x) in aus[10_000..33_000].iter().enumerate() {
            let w = std::f64::consts::TAU * hz * i as f64 / f64::from(FS);
            re += f64::from(x.0) * w.cos();
            im += f64::from(x.0) * w.sin();
        }
        re.hypot(im) as f32
    };
    for (grund, leiter, hoch, klingt, schweigt) in [
        // Über C liegt in Dur das E, in Moll das Es; in As-Dur ist es wieder das Es.
        (0.0f32, 1.0f32, 0.0f32, 64.0f32, 63.0f32),
        (0.0, 0.0, 0.0, 63.0, 64.0),
        (8.0, 1.0, 0.0, 63.0, 64.0),
        // Zwei Halbtöne höher singt die Taste C ein D: In D-Dur gehört das Fis dazu.
        (2.0, 1.0, 2.0, 66.0, 65.0),
    ] {
        let lage = [
            ("voice.harmony", 1.0),
            ("voice.harmonyLevel", 1.0),
            ("voice.root", grund),
            ("voice.scale", leiter),
            ("pitch.transposeSemitones", hoch),
        ];
        let terz = spiele(6, &lage);
        let (da, daneben) = (kraft(&terz, klingt), kraft(&terz, schweigt));
        assert!(
            da > 4.0 * daneben && da > 4.0 * kraft(&aus, klingt),
            "Grundton {grund}, Leiter {leiter}, Tonhöhe {hoch}: {da} gegen {daneben}"
        );
    }
    // „Dreiklang und tief“ sind vier Stimmen; ohne Pegel singt nur die erste.
    let satz = spiele(10, &[("voice.harmony", 4.0), ("voice.scale", 1.0)]);
    for ton in [48.0, 64.0, 67.0] {
        assert!(kraft(&satz, ton) > 4.0 * kraft(&aus, ton), "Ton {ton}");
    }
    let still = spiele(10, &[("voice.harmony", 4.0), ("voice.harmonyLevel", 0.0)]);
    assert!(kraft(&still, 48.0) < 0.1 * kraft(&satz, 48.0));
}

/// Der Ton des Stimmkerns überlebt den Weg in die Leitung und zurück Bit für Bit.
#[test]
fn der_stimmkern_liegt_verlustfrei_in_der_leitung() {
    use crate::analyze::stimme::kern::Stimme as Kern;
    let bits = |z: &[f32]| z.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    let mut kern = Kern::neu(FS, 0xFFC0_1234);
    kern.setze_bereich(4_800, 96_000);
    kern.starte_mit(61, 90, &crate::analyze::stimme::kern::vorgaben());
    kern.setze_viertel(12_345.5);
    let (mut a, mut b) = ([0.0f32; Kern::WORTE], [1.0f32; Kern::WORTE]);
    kern.lege_ab(&mut a);
    Kern::hole(&a).lege_ab(&mut b);
    assert_eq!(bits(&a), bits(&b));
    assert_eq!(format!("{kern:?}"), format!("{:?}", Kern::hole(&a)));
}

/// Dieselbe Aufnahme liegt nur einmal da, und die Grenzen sind geordnet, nicht zu eng und höchstens 64.
#[test]
fn das_material_wird_geteilt_und_geordnet() {
    let x = sinus(9_600, 500.0);
    let roh: Vec<f32> = x.iter().flatten().copied().collect();
    let track = || {
        Arc::new(TrackPuffer::fuer_test(
            roh.clone().into_boxed_slice(),
            2,
            48_000,
            9_600,
        ))
    };
    let a = kokytos_gut::mit_gut(&track(), &[0, 4_800], FS).unwrap();
    let b = kokytos_gut::mit_gut(&track(), &[0, 4_800], FS).unwrap();
    let c = kokytos_gut::mit_gut(&track(), &[0, 2_400], FS).unwrap();
    let kennung = |t: &GeteilterTrack| t.schnipselgut().unwrap().material().kennung;
    assert_eq!(kennung(&a), kennung(&b));
    // Eine gezogene Grenze liest dieselbe Welle: Der klingende Ton reißt nicht ab.
    assert_eq!(kennung(&a), kennung(&c));
    let enden = |t: &GeteilterTrack| t.schnipselgut().unwrap().material().schnipsel()[0].ende;
    assert_eq!((enden(&a), enden(&c)), (4_800, 2_400));
    // Unter der Hand: dieselben Schnipsel, dieselben Töne wie beim Laden, ohne die Welle zu suchen.
    let gezogen = kokytos_gut::mit_grenzen(&a, &[0, 2_400]).unwrap();
    let schnipsel = |t: &GeteilterTrack| {
        let m = t.schnipselgut().unwrap().material();
        m.schnipsel()
            .iter()
            .map(|s| (s.anfang, s.ende, s.ton))
            .collect::<Vec<_>>()
    };
    assert_eq!(schnipsel(&gezogen), schnipsel(&c));
    assert_eq!(kennung(&gezogen), kennung(&a));
    let zurueck = kokytos_gut::mit_grenzen(&gezogen, &[0, 4_800]).unwrap();
    assert_eq!(schnipsel(&zurueck), schnipsel(&a));
    assert!(kokytos_gut::mit_grenzen(&track(), &[0]).is_none());
    let andere = Arc::new(TrackPuffer::fuer_test(
        roh[..9_600].to_vec().into_boxed_slice(),
        2,
        48_000,
        4_800,
    ));
    let e = kokytos_gut::mit_gut(&andere, &[0], FS).unwrap();
    assert_ne!(kennung(&a), kennung(&e));
    // Ein Gerätewechsel behält die Aufnahme.
    let d = kokytos_gut::fuer_rate(&a, track(), 44_100.0, false);
    assert_eq!(kennung(&a), kennung(&d));
    assert!(d.schnipselgut().unwrap().passt_zu(44_100));
    assert!(a.schnipselgut().unwrap().passt_zu(48_000));
    assert!(track().schnipselgut().is_none());
    // Gezählt wird jede lebende Welle einmal: die mit 9 600 und die mit 4 800 Frames.
    assert!(kokytos_gut::belegt() >= 4 * 9_600 + 4 * 4_800);

    let geordnet = |g: &[u32]| kokytos_gut::geordnet(g, 48_000, 48_000.0);
    assert_eq!(geordnet(&[]), [0]);
    assert_eq!(geordnet(&[24_000, 0, 24_010, 90_000, 47_990]), [0, 24_000]);
    let viele: Vec<u32> = (0..200).map(|i| i * 500).collect();
    assert_eq!(kokytos_gut::geordnet(&viele, 100_000, 48_000.0).len(), 64);
    assert!(Material::aus_abschnitt(&[], 48_000, &[0]).is_err());
    // Auch ein winziger Rest bleibt spielbar.
    let winzig = gut_aus(&x[..40], &[0]);
    let mut lauf = Lauf::neu(60, &werte(&[]), TAKT_120 as f32);
    assert!(
        lauf.weiter(Some(&winzig), 2_000)
            .iter()
            .all(|x| x.0.is_finite())
    );
    assert!(lauf.k.ruht());
}

/// Jede geladene Aufnahme spielt gleich laut, voll ausgesteuert oder leise eingesungen; mehr als 18 dB hebt sie niemand
/// an. In „Ton“ ist auch die leise Silbe so laut wie die laute, in „Schnipsel“ bleibt sie leiser.
#[test]
fn jede_aufnahme_spielt_gleich_laut() {
    let roh = sinus(48_000, 220.0);
    let clip = |stufe: f32| {
        let x: Vec<[f32; 2]> = roh
            .iter()
            .enumerate()
            .map(|(i, f)| f.map(|v| v * stufe * if i < 24_000 { 1.0 } else { 0.25 }))
            .collect();
        als_clip(&x, &[0, 24_000])
    };
    let laut = |clip: &GeteilterTrack, note: u8, w: &[(&str, f32)]| {
        let mut lauf = Lauf::neu(note, &werte(w), 96_000.0);
        let gut = clip.schnipselgut().map(|g| &**g);
        20.0 * effektiv(&lauf.weiter(gut, 19_200)[4_800..]).log10()
    };
    let nah = |ist: f32, soll: f32, was: &str| {
        assert!((ist - soll).abs() < 0.3, "{was}: {ist} statt {soll} dBFS");
    };
    let (voll, leise, fast_nichts) = (clip(2.0), clip(0.1), clip(0.01));
    nah(laut(&voll, 36, &[]), -14.0, "voll ausgesteuert");
    nah(laut(&leise, 36, &[]), -14.0, "26 dB leiser");
    // 0,5 und 0,25 Ausschlag mal ein Hundertstel sind −51 dBFS effektiv; davon 18 dB hinauf.
    nah(laut(&fast_nichts, 36, &[]), -33.0, "höchstens 18 dB hinauf");
    nah(
        laut(&voll, 37, &[]),
        -26.0,
        "die zweite Silbe ist leiser aufgenommen",
    );
    for wahl in [1.0, 2.0] {
        let w = [("slice.mode", 1.0), ("slice.select", wahl)];
        nah(laut(&voll, 57, &w), -14.0, "Ton, voll ausgesteuert");
        nah(laut(&leise, 57, &w), -14.0, "Ton, leise aufgenommen");
    }
}

#[test]
fn die_laenge_von_selbst_dehnt_am_wenigsten() {
    let je = 96_000.0;
    for (frames, soll) in [
        (96_000.0, 1.0),
        (110_000.0, 1.0),
        (180_000.0, 2.0),
        (400_000.0, 4.0),
        (30_000.0, 0.5),
        (9.0e6, 32.0),
    ] {
        assert_eq!(von_selbst(frames, je), soll, "{frames}");
    }
    const { assert!(SCHLEIFENTAKTE[0] == 0.0 && STOTTERSTUFEN[0] == 0.0) };
}

/// Rauschen, links wie rechts: Um Hundertstel versetzt ist es unabhängig von sich selbst, wie Sänger voneinander.
fn rauschen(frames: usize) -> Vec<[f32; 2]> {
    let mut z = 0x2F6E_2B1Du32;
    (0..frames)
        .map(|_| {
            z ^= z << 13;
            z ^= z >> 17;
            z ^= z << 5;
            [(z as f32 / u32::MAX as f32 - 0.5) * 0.6; 2]
        })
        .collect()
}

/// „Sänger“ mitten im Ton auf acht und zurück: Niemand knackt, und danach klingt genau der Ton ohne Chor.
#[test]
fn saenger_kommen_und_gehen_ohne_knack() {
    let x = sinus(4 * 48_000, 220.0);
    let gut = gut_aus(&x, &[0]);
    let einer = werte(&[("slice.mode", 1.0)]);
    let mut acht = einer;
    acht[usize::from(param_index(GeraeteStimme::SlicePoly, "slice.singers").unwrap())] = 8.0;
    let mut chor = Lauf::neu(60, &einer, 96_000.0);
    let mut allein = Lauf::neu(60, &einer, 96_000.0);
    let mut aus = chor.weiter(Some(&gut), 20_011);
    chor.k.setze_werte(&acht);
    aus.extend(chor.weiter(Some(&gut), 40_003));
    chor.k.setze_werte(&einer);
    aus.extend(chor.weiter(Some(&gut), 40_000));
    let ohne = allein.weiter(Some(&gut), aus.len());
    // Acht Sinus auf einmal steigen höchstens so steil wie die Wurzel ihrer Zahl mal einer.
    assert!(
        sprung(&aus) < 3.0 * sprung(&ohne[100..]),
        "{} gegen {}",
        sprung(&aus),
        sprung(&ohne[100..])
    );
    assert_eq!(aus[..20_000], ohne[..20_000], "vorher");
    assert_eq!(aus[70_000..], ohne[70_000..], "danach");
    let anders = aus[30_000..60_000]
        .iter()
        .zip(&ohne[30_000..60_000])
        .filter(|(a, b)| (a.0 - b.0).abs() > 0.02)
        .count();
    assert!(anders > 10_000, "dazwischen singen andere mit: {anders}");
}

/// Zwei wie acht Sänger sind so laut wie einer und stehen auf beiden Seiten gleich.
#[test]
fn der_chor_ist_so_laut_wie_einer() {
    let x = rauschen(3 * 48_000);
    let gut = gut_aus(&x, &[0]);
    let laut = |n: f32| {
        let mut lauf = Lauf::neu(
            60,
            &werte(&[("slice.mode", 1.0), ("slice.singers", n)]),
            96_000.0,
        );
        let aus = lauf.weiter(Some(&gut), 2 * 48_000)[9_600..].to_vec();
        let seite = |f: fn(&(f32, f32)) -> f32| {
            (aus.iter().map(|x| f(x) * f(x)).sum::<f32>() / aus.len() as f32).sqrt()
        };
        (effektiv(&aus), seite(|x| x.0) / seite(|x| x.1))
    };
    let (einer, _) = laut(1.0);
    for n in [2.0, 3.0, 5.0, 8.0] {
        let (viele, seiten) = laut(n);
        let db = 20.0 * (viele / einer).log10();
        assert!(db.abs() < 1.0, "{n} Sänger: {db} dB");
        assert!(
            (20.0 * seiten.log10()).abs() < 1.5,
            "{n} Sänger: links zu rechts {seiten}"
        );
    }
}

/// Die Aufnahme ist zu Ende, der Chor noch nicht: Die Letzten singen aus, dann ist der Platz frei.
#[test]
fn die_letzten_im_chor_singen_zu_ende() {
    let x = rauschen(24_000);
    let gut = gut_aus(&x, &gleich(24_000, 2));
    let bis = |n: f32| {
        let mut lauf = Lauf::neu(
            ERSTE_TASTE,
            &werte(&[("slice.hold", 1.0), ("slice.singers", n)]),
            96_000.0,
        );
        let aus = lauf.weiter(Some(&gut), 24_000);
        assert!(lauf.k.ruht(), "{n} Sänger enden");
        aus.iter().rposition(|x| x.0.abs() > 0.002).unwrap()
    };
    let (einer, acht) = (bis(1.0), bis(8.0));
    assert!((12_000..12_400).contains(&einer), "{einer}");
    assert!(
        (einer + 1_200..einer + 3_400).contains(&acht),
        "{einer} gegen {acht}"
    );
}

#[test]
fn der_zustand_bleibt_klein_und_die_tafel_passt() {
    assert!(
        std::mem::size_of::<Kokytos>() <= 240,
        "{} Byte",
        std::mem::size_of::<Kokytos>()
    );
    assert!(std::mem::size_of::<Klangzustand>() <= 384);
    for (kennung, stufen) in [
        ("slice.stutter", STOTTERSTUFEN.len()),
        ("slice.loopBars", SCHLEIFENTAKTE.len()),
        ("voice.root", 12),
        ("voice.scale", 7),
    ] {
        let p = tafel(GeraeteStimme::SlicePoly)
            .iter()
            .find(|p| p.kennung == kennung)
            .unwrap();
        assert_eq!(p.stufen.unwrap().len(), stufen, "{kennung}");
    }
}

/// Alle Werksklänge und jeder Regler an beiden Enden: endlich, nicht zu laut, und jeder Ton endet.
#[test]
fn jeder_werksklang_und_jede_ecke_bleibt_endlich() {
    let def = GeraeteArt::Slicer.def();
    assert!(def.presets.len() >= 8);
    let verschachtelt =
        crate::analyze::stimme::tests::kunststimme(&[(55.0, 0.25), (59.0, 0.25)], 0.0);
    // Voll ausgesteuert, wie eine Aufnahme höchstens ist; die Kunststimme selbst geht darüber.
    let spitze = verschachtelt.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    let x: Vec<[f32; 2]> = verschachtelt
        .as_chunks::<2>()
        .0
        .iter()
        .map(|f| f.map(|v| v / spitze))
        .collect();
    let gut = gut_aus(&x, &gleich(x.len(), 4));
    gut.bereite_stimme();
    let mut faelle: Vec<(String, Werte)> = def
        .presets
        .iter()
        .map(|p| {
            assert!(preset_raum(p.kennung).is_some(), "{}", p.kennung);
            (p.kennung.to_owned(), p.werte_fuer("schnipsel").unwrap())
        })
        .collect();
    for (i, p) in tafel(GeraeteStimme::SlicePoly).iter().enumerate() {
        for ecke in [p.min, p.max] {
            for mode in [0.0, 1.0, 2.0] {
                let mut w = werte(&[("slice.mode", mode)]);
                w[i] = ecke as f32;
                faelle.push((format!("{} = {ecke}, Spielart {mode}", p.kennung), w));
            }
        }
    }
    for (name, w) in faelle {
        let mut lauf = Lauf::neu(38, &w, 83_000.0);
        let aus = lauf.weiter(Some(&gut), 30_000);
        let laut = aus
            .iter()
            .fold(0.0f32, |m, x| m.max(x.0.abs()).max(x.1.abs()));
        assert!(laut.is_finite() && laut < 4.0, "{name}: {laut}");
        if name.starts_with("kokytos-") {
            assert!(laut > 1.0e-3, "{name}: {laut}");
        }
        lauf.k.loslassen();
        let mut n = 0;
        while !lauf.k.ruht() && n < 100 {
            assert!(
                lauf.weiter(Some(&gut), 4_800)
                    .iter()
                    .all(|x| x.0.is_finite())
            );
            n += 1;
        }
        assert!(lauf.k.ruht(), "{name} endet nicht");
    }
}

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

fn als_clip(x: &[[f32; 2]], grenzen: &[u32]) -> GeteilterTrack {
    let roh: Vec<f32> = x.iter().flatten().copied().collect();
    let track = Arc::new(TrackPuffer::fuer_test(
        roh.into_boxed_slice(),
        2,
        48_000,
        x.len(),
    ));
    kokytos_gut::mit_gut(&track, grenzen, FS).unwrap()
}

/// Im ganzen Sequenzer: Der Clip der Spur ist Material, ein- und mehrstimmig, in jeder Blockgröße dieselben Bits; ein
/// Clip ohne Schnipselgut (ein eingefrorener Klang) klingt weiter selbst.
#[test]
fn der_clip_der_spur_ist_das_material() {
    let x = sinus(TAKT_120, 220.0);
    let clip = als_clip(&x, &gleich(TAKT_120, 8));
    let spiele = |block: usize, mono: f32| {
        let mut seq = Sequenzer::neu(FS);
        seq.gain = 1.0;
        seq.live_ein();
        seq.setze_bpm(133.0);
        seq.setze_klang(Stimme::Kick, Klangart::Geraet(GeraeteStimme::SlicePoly));
        assert!(
            seq.setze_clip(Stimme::Kick, Some(Arc::clone(&clip)))
                .is_none()
        );
        let i = param_index(GeraeteStimme::SlicePoly, "slice.mono").unwrap();
        seq.setze_geraet_param(Stimme::Kick, i, mono);
        let mut aus = Vec::new();
        let mut toene = 0;
        for (event, note) in [(1u32, 36u8), (2, 39)] {
            assert!(
                seq.starte_instanz(Stimme::Kick, id(event), note, 100, NotenDauer::Gate)
                    .is_some()
            );
            for n in 0..6_000 {
                if n % block == 0 {
                    seq.saeubere();
                }
                aus.push(seq.naechstes_stereo());
                // Der zweite Ton läuft seit 3000 Frames, der erste Schnipsel wäre noch nicht zu Ende.
                if event == 2 && n == 3_000 {
                    toene = seq.live_zahl();
                }
            }
        }
        (aus, toene, seq.innen(Stimme::Kick.index()))
    };
    let (grob, eins, innen) = spiele(1_024, 1.0);
    let (fein, _, _) = spiele(64, 1.0);
    // Der zuletzt angeschlagene Ton liest den vierten von acht Schnipseln.
    assert_eq!((innen.anschlaege, innen.eigen[1]), (2, 3.0), "{innen:?}");
    assert!((0.375..0.5).contains(&innen.eigen[0]), "{innen:?}");
    assert!(effektiv(&grob[1_000..5_000]) > 0.05);
    assert!(
        grob.iter()
            .zip(&fein)
            .all(|(a, b)| a.0.to_bits() == b.0.to_bits() && a.1.to_bits() == b.1.to_bits()),
        "die Blockgröße ändert kein Bit"
    );
    let (_, zwei, _) = spiele(64, 0.0);
    assert!(eins < zwei, "einstimmig {eins}, mehrstimmig {zwei}");

    // Ein Clip ohne Schnipselgut klingt selbst, auch unter Kokytos.
    let roh: Vec<f32> = x.iter().flatten().copied().collect();
    let nackt = Arc::new(TrackPuffer::fuer_test(
        roh.into_boxed_slice(),
        2,
        48_000,
        x.len(),
    ));
    let mut seq = Sequenzer::neu(FS);
    seq.gain = 1.0;
    seq.setze_klang(Stimme::Kick, Klangart::Geraet(GeraeteStimme::SlicePoly));
    let _ = seq.setze_clip(Stimme::Kick, Some(nackt));
    assert!(
        seq.starte_instanz(Stimme::Kick, id(9), 48, 127, NotenDauer::OneShot)
            .is_some()
    );
    let aus: Vec<_> = (0..4_800).map(|_| seq.naechstes_stereo()).collect();
    assert!(effektiv(&aus[1_000..]) > 0.05);
}

/// Eine Note, die ihre Silbe nennt, liest genau diese, auch wenn die Tasten Schnipsel spielen. In der Schleife läuft die
/// Aufnahme als Ganzes.
#[test]
fn eine_note_nennt_ihre_silbe() {
    let x = sinus(TAKT_120, 220.0);
    let clip = als_clip(&x, &gleich(TAKT_120, 8));
    let spiele = |spielart: f32, silben: &[Option<u8>]| {
        let mut seq = Sequenzer::neu(FS);
        seq.gain = 1.0;
        seq.live_ein();
        seq.setze_klang(Stimme::Kick, Klangart::Geraet(GeraeteStimme::SlicePoly));
        let _ = seq.setze_clip(Stimme::Kick, Some(Arc::clone(&clip)));
        for (regler, wert) in [("slice.mode", spielart), ("slice.mono", 1.0)] {
            let i = param_index(GeraeteStimme::SlicePoly, regler).unwrap();
            seq.setze_geraet_param(Stimme::Kick, i, wert);
        }
        let (mut aus, mut gelesen) = (Vec::new(), Vec::new());
        for (event, silbe) in (1u32..).zip(silben) {
            if let Some(silbe) = silbe {
                seq.setze_silbe(*silbe, 0);
            }
            // Die Taste 38 spielt als Schnipsel den dritten.
            assert!(
                seq.starte_instanz(Stimme::Kick, id(event), 38, 100, NotenDauer::Gate)
                    .is_some()
            );
            for _ in 0..3_000 {
                let (l, r) = seq.naechstes_stereo();
                aus.push([l.to_bits(), r.to_bits()]);
            }
            gelesen.push(seq.innen(Stimme::Kick.index()).eigen[1]);
        }
        (aus, gelesen)
    };
    let (schnipsel, wer) = spiele(0.0, &[None, None]);
    assert_eq!(wer, [2.0, 2.0]);
    let (mit, wer) = spiele(0.0, &[Some(5), None]);
    assert_eq!(wer, [4.0, 2.0], "die Silbe gilt für einen Anschlag");
    assert!(mit[..3_000] != schnipsel[..3_000]);
    let keine = spiele(0.0, &[Some(0), Some(0)]).0;
    assert!(keine == schnipsel, "0 heißt: keine, Bit für Bit");
    // In „Ton“ schlägt sie den Regler; mehr Silben, als es gibt, singen die letzte.
    assert_eq!(spiele(1.0, &[Some(3), Some(60)]).1, [2.0, 7.0]);
    assert!(spiele(2.0, &[Some(5)]).0 == spiele(2.0, &[None]).0);
}

/// Eine länger gezogene Silbe hält ihren Vokal und schließt mit dem Ende der Note: Was in der Aufnahme hinter dem Vokal
/// kommt, klingt noch davor. So lang wie gesungen, klingt sie Bit für Bit wie der ganze Schnipsel auf dieser Taste.
/// Kontrolle: Eine Taste ohne Länge hält den Vokal, bis jemand loslässt.
#[test]
fn eine_lange_note_haelt_den_vokal_und_schliesst_mit_ihrem_ende() {
    let gesungen = crate::analyze::stimme::tests::kunststimme(&[(57.0, 0.5), (60.0, 0.5)], 0.0);
    let x: Vec<[f32; 2]> = gesungen.as_chunks::<2>().0.to_vec();
    let gut = gut_aus(&x, &[0, 24_000]);
    gut.bereite_stimme();
    let spiele = |ticks: u32, halten: f32| {
        let mut w = werte(&[("slice.stretch", 2.0), ("slice.hold", halten)]);
        Kokytos::singe_silbe(&mut w, 1, ticks);
        Lauf::neu(57, &w, TAKT_120 as f32).weiter(Some(&gut), 57_600)
    };
    let (lang, taste) = (spiele(2_304, 0.0), spiele(0, 0.0));
    let mitte = effektiv(&lang[14_000..38_000]);
    let ende = |x: &[(f32, f32)]| effektiv(&x[57_100..]);
    assert!(mitte > 0.01, "{mitte}");
    assert!(
        effektiv(&lang[38_000..45_000]) > 0.5 * mitte,
        "der Vokal hält"
    );
    assert!(ende(&lang) < 0.2 * mitte, "{} gegen {mitte}", ende(&lang));
    assert!(ende(&taste) > 0.5 * mitte, "{} gegen {mitte}", ende(&taste));

    let (kurz, ganz) = (spiele(960, 0.0), spiele(960, 1.0));
    assert!(kurz[..24_000] == ganz[..24_000], "wie gesungen");
    assert!(effektiv(&kurz[4_000..20_000]) > 0.01);
}

/// Auch der Synth schließt mit der Silbe, die seine Note nennt: Dahinter käme sonst die nächste. Kontrolle: Von Hand
/// gespielt spricht er weiter bis ans Ende der Aufnahme.
#[test]
fn auch_der_synth_schliesst_mit_der_genannten_silbe() {
    let gesungen = crate::analyze::stimme::tests::kunststimme(&[(57.0, 0.5), (60.0, 0.5)], 0.0);
    let gut = gut_aus(gesungen.as_chunks::<2>().0, &[0, 24_000]);
    gut.bereite_stimme();
    let spiele = |genannt: bool| {
        let mut w = werte(&[
            ("slice.mode", 1.0),
            ("slice.select", 1.0),
            ("slice.stretch", 3.0),
            ("slice.hold", 1.0),
        ]);
        if genannt {
            Kokytos::singe_silbe(&mut w, 1, 960);
        }
        let aus = Lauf::neu(57, &w, TAKT_120 as f32).weiter(Some(&gut), 48_000);
        (
            effektiv(&aus[4_000..20_000]),
            effektiv(&aus[30_000..42_000]),
        )
    };
    let (vorn, danach) = spiele(true);
    assert!(vorn > 0.01 && danach < 0.05 * vorn, "{danach} nach {vorn}");
    let (vorn, danach) = spiele(false);
    assert!(danach > 0.3 * vorn, "von Hand: {danach} nach {vorn}");
}

/// Eine Note über sechzehn Takte ist länger, als der Zähler reicht.
#[test]
fn eine_note_ueber_sechzehn_takte_verstummt_nicht_vor_ihrem_ende() {
    let gesungen = crate::analyze::stimme::tests::kunststimme(&[(57.0, 0.8)], 0.0);
    let gut = gut_aus(gesungen.as_chunks::<2>().0, &[0]);
    gut.bereite_stimme();
    let mut w = werte(&[("slice.stretch", 2.0)]);
    Kokytos::singe_silbe(&mut w, 1, 16 * 3_840);
    let aus = Lauf::neu(57, &w, TAKT_120 as f32).weiter(Some(&gut), 23 * 48_000);
    let (frueh, spaet) = (
        effektiv(&aus[48_000..96_000]),
        effektiv(&aus[22 * 48_000..]),
    );
    assert!(frueh > 0.01 && spaet > 0.5 * frueh, "{spaet} gegen {frueh}");
}

/// Ein Ton, der in einer Sekunde um gut einen halben Halbton steigt, in zwei Stücken: Der Stimmkern hält ihn für eine Silbe und
/// kennt nur ihre Mitte. Nennt eine Note ihr Stück, liegt dessen eigene Mitte auf der Taste. Kontrolle: Von Hand in „Ton“
/// gewählt, klingt es um diesen Rest daneben.
#[test]
fn ein_stueck_einer_silbe_liegt_mit_seiner_mitte_auf_der_taste() {
    let gerade = crate::analyze::stimme::tests::kunststimme(&[(57.0, 1.3)], 0.0);
    let gerade = gerade.as_chunks::<2>().0;
    let mut ort = 0.0f64;
    let x: Vec<[f32; 2]> = (0..48_000)
        .map(|i| {
            let (hier, bruch) = (ort as usize, ort.fract() as f32);
            ort += (0.6 * f64::from(i) / 48_000.0 / 12.0).exp2();
            [0, 1].map(|k| gerade[hier][k] + bruch * (gerade[hier + 1][k] - gerade[hier][k]))
        })
        .collect();
    let gut = gut_aus(&x, &[0, 24_000]);
    gut.bereite_stimme();
    let klingt = |stueck: u8, genannt: bool, art: f32| {
        let mut w = werte(&[
            ("slice.mode", 1.0),
            ("slice.select", f32::from(stueck)),
            ("slice.stretch", art),
        ]);
        if genannt {
            Kokytos::singe_silbe(&mut w, stueck, 0);
        }
        let aus = Lauf::neu(60, &w, TAKT_120 as f32).weiter(Some(&gut), 48_000);
        let pcm: Vec<f32> = aus.iter().flat_map(|(l, r)| [*l, *r]).collect();
        let linie = crate::analyze::stimme::tests::untersuche(&pcm).linie;
        let platz = |s: f32| (s / linie.schritt_s) as usize;
        let mut t: Vec<f32> = linie.vorher[platz(0.15)..platz(0.42)].to_vec();
        t.retain(|t| *t > 0.0);
        t.sort_by(f32::total_cmp);
        t[t.len() / 2]
    };
    let spur = &gut.stimme().unwrap().spur;
    let schief = [0, 24_000].map(|von| spur.schieflage(von, von + 24_000, false));
    assert!(schief[0] < -0.1 && schief[1] > 0.1, "{schief:?}");
    for (stueck, schief) in (1u8..).zip(schief) {
        let gerueckt = klingt(stueck, true, 2.0) - klingt(stueck, false, 2.0);
        // So viel vom Wandern lässt der Kern in „Ton“ stehen: 1 − 0,4².
        assert!(
            (gerueckt + 0.84 * schief).abs() < 0.05,
            "Stück {stueck}: {gerueckt} für {schief}"
        );
        // Bei „Synth“ singt die Taste selbst: Dort rückt eine genannte Silbe nichts.
        let synth = klingt(stueck, true, 3.0) - klingt(stueck, false, 3.0);
        assert!(synth.abs() < 0.03, "Stück {stueck} bei „Synth“: {synth}");
    }
}

/// Der Weg über den Gerätezustand reicht das Material durch, und ohne es endet der Ton.
#[test]
fn der_geraetezustand_reicht_die_aufnahme_durch() {
    let x = sinus(24_000, 220.0);
    let gut = gut_aus(&x, &[0]);
    let mut leitung = vec![0.0f32; LEITUNG];
    let mut z = GeraeteZustand::neu(GeraeteStimme::SlicePoly, FS);
    z.anschlag(36, 100, &werte(&[]), 1, Metallquelle::OHNE);
    let aus: Vec<_> = (0..4_800)
        .map(|_| z.naechstes_stereo_aus(&mut leitung, Some(&gut)))
        .collect();
    gleicht(&aus[64..], |i| x[i + 64], 1.0e-3, "durchgereicht");
    // Die Live-Ansicht sieht, wo er liest; ohne Aufnahme nennt er keine Stelle.
    let innen = z.innen_aus(&leitung, Some(&gut));
    assert!((innen.eigen[0] - 0.2).abs() < 0.002, "{innen:?}");
    assert_eq!(innen.eigen[1..], [0.0, 0.0]);
    assert!(innen.huelle > 0.5 && z.innen_aus(&leitung, None).eigen[0].is_nan());
    assert_eq!(z.gewicht_jetzt(), Some(2));
    assert!(!z.bindet(true) && !z.uebernimmt());
    for _ in 0..512 {
        z.naechstes_stereo_mit(&mut leitung);
    }
    assert!(z.ruht());
}
