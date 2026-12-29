//! Prüfungen der Kehle „Chor“ an der Kunststimme und der Prüfbank: ein Sägezahn auf C4 statt der echten Sänger.

use std::sync::Arc;

use super::katalog::{GERAET_PARAM_MAX, GeraeteStimme, param_index, vorgaben};
use super::kokytos::{Kokytos, LEITUNG};
use super::kokytos_gut::{Material, Schnipselgut};
use super::{Takt, kokytos_traeger};
use crate::audio::klangbank::{BankKennung, sorge_fuer};

const FS: f32 = 48_000.0;
const STIMME: f32 = 2.0;
const SYNTH: f32 = 3.0;
const CHOR: f32 = 4.0;
type Werte = [f32; GERAET_PARAM_MAX];

/// „Ton“ mit dieser Kehle, bis ans Ende der Aufnahme.
fn werte(kehle: f32, mehr: &[(&str, f32)]) -> Werte {
    let mut w = vorgaben(GeraeteStimme::SlicePoly);
    let grund = [
        ("slice.mode", 1.0),
        ("slice.stretch", kehle),
        ("slice.hold", 1.0),
    ];
    for (kennung, wert) in grund.iter().chain(mehr) {
        w[usize::from(param_index(GeraeteStimme::SlicePoly, kennung).expect(kennung))] = *wert;
    }
    w
}

fn gut_aus(x: &[[f32; 2]]) -> Schnipselgut {
    gut_mit(x, &[0], FS)
}

/// Dieselbe Aufnahme mit Schnipselgrenzen, für ein Gerät mit der Rate `fs`.
fn gut_mit(x: &[[f32; 2]], grenzen: &[u32], fs: f32) -> Schnipselgut {
    sorge_fuer(BankKennung::Chor).unwrap();
    let gut = Schnipselgut::neu(
        Arc::new(Material::aus_abschnitt(x, FS as u32, grenzen).unwrap()),
        fs,
    );
    gut.bereite_stimme();
    assert!(gut.stimme().is_some());
    gut
}

fn stimme(toene: &[(f32, f32)]) -> Vec<[f32; 2]> {
    let verschachtelt = crate::analyze::stimme::tests::kunststimme(toene, 0.0);
    verschachtelt.as_chunks::<2>().0.to_vec()
}

struct Lauf {
    k: Kokytos,
    leitung: Vec<f32>,
}

impl Lauf {
    fn neu(note: u8, saat: u32, w: &Werte) -> Self {
        Self::bei(FS, note, saat, w)
    }

    fn bei(fs: f32, note: u8, saat: u32, w: &Werte) -> Self {
        let mut k = Kokytos::neu(fs, saat);
        let takt = Takt {
            frames: 2.0 * fs,
            lage: 0.0,
        };
        k.starte_mit(note, 100, w, takt);
        Self {
            k,
            leitung: vec![0.0; LEITUNG],
        }
    }

    fn weiter(&mut self, gut: &Schnipselgut, n: usize) -> Vec<[f32; 2]> {
        (0..n)
            .map(|_| self.k.naechstes_stereo(&mut self.leitung, Some(gut)).into())
            .collect()
    }
}

fn effektiv(x: &[[f32; 2]]) -> f32 {
    (x.iter().flatten().map(|v| v * v).sum::<f32>() / (2 * x.len()).max(1) as f32).sqrt()
}

fn bits(x: &[[f32; 2]]) -> Vec<u32> {
    x.iter().flatten().map(|v| v.to_bits()).collect()
}

/// Über drei Oktaven gleich laut und auf der gespielten Taste, auch wenn „Tonhöhe“ sie verschiebt.
#[test]
fn der_chor_singt_jede_taste_gleich_laut_und_auf_ihrem_ton() {
    let gut = gut_aus(&stimme(&[(57.0, 0.9)]));
    let mut laut = Vec::new();
    for (taste, hoch) in [
        (41u8, 0.0f32),
        (47, 0.0),
        (53, 0.0),
        (57, 0.0),
        (69, -12.0),
        (65, 0.0),
        (71, 0.0),
        (77, 0.0),
    ] {
        let w = werte(CHOR, &[("pitch.transposeSemitones", hoch)]);
        let mut lauf = Lauf::neu(taste, 11, &w);
        let aus = lauf.weiter(&gut, 34_000);
        assert_eq!(lauf.k.gewicht(), 5, "der Chor singt");
        assert!(aus.iter().flatten().all(|x| x.is_finite()));
        laut.push(20.0 * effektiv(&aus[9_600..33_600]).log10());
        // Nach einer Periode der Taste wiederholt sich die Welle, nach einer Periode daneben nicht.
        let mono: Vec<f32> = aus[16_000..32_384].iter().map(|x| x[0]).collect();
        let gleicht = |ton: f32| {
            let p = (FS / (440.0 * ((ton - 69.0) / 12.0).exp2())).round() as usize;
            let n = mono.len() - p;
            let summe = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
            summe(&mono[..n], &mono[p..]) / summe(&mono[..n], &mono[..n]).max(1.0e-12)
        };
        let ton = f32::from(taste) + hoch;
        let (da, daneben) = (gleicht(ton), gleicht(ton + 1.0));
        assert!(
            da > 0.6 && da > daneben + 0.1,
            "Taste {taste} {hoch:+}: {da} gegen {daneben}"
        );
    }
    let leiseste = laut.iter().copied().fold(f32::MAX, f32::min);
    let lauteste = laut.iter().copied().fold(f32::MIN, f32::max);
    assert!(
        leiseste > -40.0 && lauteste - leiseste <= 1.5,
        "Lautheit je Taste {laut:?}"
    );
}

/// Ein heller und ein dumpfer Vokal derselben Aufnahme bleiben im Chor hell und dumpf.
#[test]
fn der_chor_spricht_die_vokale_der_aufnahme() {
    let mut x = stimme(&[(57.0, 0.7), (57.0, 0.7)]);
    // Zwei Pole bei 480 Hz machen aus dem „a“ der zweiten Silbe ein „u“; links und rechts sind gleich.
    let mut tief = [0.0f32; 2];
    for f in &mut x[33_600..] {
        tief[0] += 0.063 * (f[0] - tief[0]);
        tief[1] += 0.063 * (tief[0] - tief[1]);
        *f = [tief[1]; 2];
    }
    let gut = gut_aus(&x);
    let hell = |x: &[[f32; 2]]| {
        let schritt: Vec<[f32; 2]> = x
            .windows(2)
            .map(|p| [p[1][0] - p[0][0], p[1][1] - p[0][1]])
            .collect();
        effektiv(&schritt) / effektiv(x)
    };
    let verhaeltnis = |x: &[[f32; 2]]| hell(&x[12_000..30_000]) / hell(&x[46_000..64_000]);
    let aus = Lauf::neu(57, 11, &werte(CHOR, &[])).weiter(&gut, 66_000);
    let (soll, ist) = (verhaeltnis(&x), verhaeltnis(&aus));
    // Formte die Aufnahme den Chor nicht, stünde hier eins.
    assert!(
        soll > 1.5 && (ist / soll - 1.0).abs() < 0.12,
        "Aufnahme {soll}, Chor {ist}"
    );
}

/// Wer mitten im Ton umschaltet, hört die neue Kehle ab dem nächsten: Der klingende Ton ändert kein Bit.
#[test]
fn umschalten_laesst_den_klingenden_ton_in_ruhe() {
    let gut = gut_aus(&stimme(&[(57.0, 0.9)]));
    let mehr = [("voice.tune", 0.8), ("voice.harmony", 3.0)];
    for (von, nach) in [
        (STIMME, CHOR),
        (SYNTH, CHOR),
        (CHOR, SYNTH),
        (CHOR, STIMME),
        (STIMME, SYNTH),
    ] {
        let mut lauf = Lauf::neu(60, 11, &werte(von, &mehr));
        let mut anders = Lauf::neu(60, 11, &werte(von, &mehr));
        assert_eq!(
            bits(&lauf.weiter(&gut, 12_000)),
            bits(&anders.weiter(&gut, 12_000))
        );
        anders.k.setze_werte(&werte(nach, &mehr));
        assert_eq!(
            bits(&lauf.weiter(&gut, 24_000)),
            bits(&anders.weiter(&gut, 24_000)),
            "von {von} nach {nach}"
        );
        let danach = Lauf::neu(60, 11, &werte(nach, &mehr)).weiter(&gut, 12_000);
        let vorher = Lauf::neu(60, 11, &werte(von, &mehr)).weiter(&gut, 12_000);
        assert_ne!(bits(&vorher), bits(&danach), "der nächste klingt anders");
    }
}

#[test]
fn ohne_bank_spricht_der_synth_den_ganzen_ton() {
    let gut = gut_aus(&stimme(&[(57.0, 0.9)]));
    kokytos_traeger::OHNE_BANK.set(true);
    let mut lauf = Lauf::neu(60, 11, &werte(CHOR, &[]));
    let mut ohne = lauf.weiter(&gut, 12_000);
    kokytos_traeger::OHNE_BANK.set(false);
    ohne.extend(lauf.weiter(&gut, 24_000));
    assert_eq!(lauf.k.gewicht(), 4);
    assert_eq!(lauf.k.innen(&lauf.leitung, Some(&gut)).eigen[2], 2.0);
    let synth = Lauf::neu(60, 11, &werte(SYNTH, &[])).weiter(&gut, 36_000);
    assert_eq!(bits(&ohne), bits(&synth));
    let mut chor = Lauf::neu(60, 11, &werte(CHOR, &[]));
    assert_ne!(bits(&chor.weiter(&gut, 36_000)), bits(&synth));
    assert_eq!(chor.k.innen(&chor.leitung, Some(&gut)).eigen[2], 1.0);
}

#[test]
fn die_saat_waehlt_die_stelle_und_sonst_nichts() {
    let gut = gut_aus(&stimme(&[(57.0, 0.9)]));
    let spiele = |saat: u32| Lauf::neu(60, saat, &werte(CHOR, &[])).weiter(&gut, 30_000);
    let (a, b, c) = (spiele(11), spiele(11), spiele(12));
    assert_eq!(bits(&a), bits(&b));
    assert_ne!(bits(&a), bits(&c));
    let abstand = 20.0 * (effektiv(&a[9_600..]) / effektiv(&c[9_600..])).log10();
    assert!(abstand.abs() < 1.0, "gleich laut: {abstand} dB");
}

/// Eine tiefe Sprechstimme formt den Chor, ohne mit ihrem eigenen Grundton hineinzuschwingen: Neben den Obertönen der Taste
/// bleibt es still, gleich mit welcher Rate das Gerät läuft. Über ein festes Fenster gemittelt stünde dort ein fremder Ton, der
/// den Chor rau macht.
#[test]
fn eine_tiefe_stimme_macht_den_chor_nicht_rau() {
    let w = werte(CHOR, &[("voice.breath", 0.0)]);
    for (fs, ton) in [(FS, 43.0f32), (2.0 * FS, 38.0)] {
        let gut = gut_mit(&stimme(&[(ton, 0.95)]), &[0], fs);
        let je = (fs / FS) as usize;
        let aus = Lauf::bei(fs, 60, 11, &w).weiter(&gut, 44_000 * je);
        let mono: Vec<f64> = aus[14_000 * je..42_000 * je]
            .iter()
            .map(|x| f64::from(x[0]))
            .collect();
        // Leistung in einem Streifen von `von` bis `bis` Hertz, alle zwei Hertz gemessen.
        let kraft = |von: f64, bis: f64| -> f64 {
            let mut summe = 0.0;
            let mut hz = von;
            while hz <= bis {
                let (mut re, mut im) = (0.0, 0.0);
                for (i, x) in mono.iter().enumerate() {
                    let lage = i as f64 / mono.len() as f64;
                    let fenster = 0.5 - 0.5 * (std::f64::consts::TAU * lage).cos();
                    let phase = std::f64::consts::TAU * hz * i as f64 / f64::from(fs);
                    re += fenster * x * phase.cos();
                    im += fenster * x * phase.sin();
                }
                summe += re * re + im * im;
                hz += 2.0;
            }
            summe
        };
        // Die Taste C4 singt 261,6 Hz; der fremde Ton stünde um den Grundton der Stimme daneben.
        let fremd = 440.0 * ((f64::from(ton) - 69.0) / 12.0).exp2();
        let (mut haupt, mut daneben) = (0.0, 0.0);
        for k in 2..6 {
            let oberton = 261.6 * f64::from(k);
            haupt += kraft(oberton - 6.0, oberton + 6.0);
            daneben += kraft(oberton + fremd - 10.0, oberton + fremd + 10.0);
        }
        let abstand = 10.0 * (daneben / haupt).log10();
        assert!(
            abstand < -38.0,
            "Stimme {fremd:.0} Hz bei {fs} Hz: der fremde Ton steht bei {abstand} dB"
        );
    }
}

/// Eine Taste singt ihre Silbe und schweigt dann: als Schuss („ganz“), auch gestottert, und nach dem Loslassen mit langem
/// Ausklang. Mitten im Vokal schließt sich der Mund in Millisekunden, statt zu knacken. „Synth“ spricht weiter in die nächste
/// Silbe: So klingen alte Stücke, und an ihm zeigt die Messung, dass sie eine findet.
#[test]
fn der_chor_endet_mit_seiner_silbe() {
    const SILBE: usize = 24_000;
    // Ein langer Vokal, mitten durchgeschnitten: Hinter der Grenze ist die Aufnahme so laut wie davor.
    let gut = gut_mit(&stimme(&[(57.0, 1.0)]), &[0, SILBE as u32], FS);
    let ausklang = ("amp.releaseSeconds", 1.2);
    for (was, mehr, los) in [
        ("ganz", [("slice.hold", 1.0), ausklang], 0),
        ("gestottert", [("slice.stutter", 4.0), ausklang], 0),
        ("losgelassen", [("slice.hold", 0.0), ausklang], SILBE),
    ] {
        let spiele = |kehle: f32| {
            let mut lauf = Lauf::neu(57, 11, &werte(kehle, &mehr));
            let mut aus = lauf.weiter(&gut, los);
            if los > 0 {
                lauf.k.loslassen();
            }
            aus.extend(lauf.weiter(&gut, 40_000));
            let laut = effektiv(&aus[12_000..22_000]);
            assert!(laut > 1.0e-3, "{was}: die Silbe selbst klingt");
            (effektiv(&aus[los + SILBE + 480..]) / laut, laut, aus)
        };
        let (danach, laut, aus) = spiele(CHOR);
        assert!(danach < 1.0e-3, "{was}: hinter der Silbe klingt {danach}");
        if was == "ganz" {
            let blende = effektiv(&aus[SILBE + 32..SILBE + 250]) / laut;
            assert!(blende > 0.3, "der Schluss knackt: {blende}");
        }
        let (synth, ..) = spiele(SYNTH);
        assert!(synth > 1.0e-2, "{was}: „Synth“ spricht weiter: {synth}");
    }
}

/// Hinter dem Wort ist es still, auch wenn die nächste Silbe genau an der Grenze losbricht: Von ihr klopft nichts an.
#[test]
fn der_naechste_einsatz_klopft_nicht_an() {
    let vokal = stimme(&[(57.0, 1.0)]);
    // Ein Wort, eine Achtelsekunde Pause, dann aus der Stille ein voller Vokal.
    let mut x = vokal[6_000..24_000].to_vec();
    x.resize(24_000, [0.0; 2]);
    x.extend_from_slice(&vokal[6_000..30_000]);
    let gut = gut_mit(&x, &[0, 24_000], FS);
    let aus = Lauf::neu(57, 11, &werte(CHOR, &[])).weiter(&gut, 30_000);
    let danach = effektiv(&aus[20_000..]) / effektiv(&aus[6_000..16_000]);
    assert!(danach < 1.0e-2, "nach dem Wort klingt {danach}");
}
