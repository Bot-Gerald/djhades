//! Prüfvektoren von Phlegethon: Größe, bandbegrenzte Tafeln, Spiegelungen hoher Töne je Biegung, kein Gleichanteil,
//! Extremwerte, ein- und mehrstimmiges Spiel durch den Sequenzer und die Stützwerte, an denen das Bild der Oberfläche
//! hängt (Presets nach Lautheit: `presetpegel_tests.rs`). Alles im Speicher, keine Hördatei.

use super::phlegethon::{EINKLANG_MAX, PHASEN, PLATZ, Phlegethon};
use super::phlegethon_tafeln::{self as tafeln, BITS, FORMEN, OBERTOENE, STUFEN, TAFELN};
use super::*;
use crate::audio::Stimme;
use crate::audio::sequenzer::{Klangart, NotenDauer, NotenInstanzId, Sequenzer};
use core::f64::consts::TAU;

const FS: f32 = 48_000.0;
const WELLE: GeraeteStimme = GeraeteStimme::WavePoly;
type Block = [f32; GERAET_PARAM_MAX];

fn mit(paare: &[(&str, f32)]) -> Block {
    let mut w = vorgaben(WELLE);
    for (kennung, wert) in paare {
        w[usize::from(param_index(WELLE, kennung).expect(kennung))] = *wert;
    }
    w
}

fn ton(fs: f32, note: u8, w: &Block, los: usize, frames: usize) -> Vec<(f32, f32)> {
    tafeln::tafeln();
    let mut leitung = vec![0.7f32; 16_384];
    let mut p = Phlegethon::neu(fs, 7);
    let takt = Takt {
        frames: 2.0 * fs,
        lage: 0.0,
    };
    p.anschlag(note, 100, w, takt);
    (0..frames)
        .map(|n| {
            if n == los {
                p.loslassen();
            }
            p.naechstes_stereo(&mut leitung)
        })
        .collect()
}

/// Leistung je Bin nach einem Fenster mit sieben Gliedern (Nebenkeulen unter −180 dB, Hauptkeule ±7 Bins).
pub(super) fn leistung(x: &[f32]) -> Vec<f64> {
    const GLIED: [f64; 7] = [
        0.271_051_400_693_42,
        -0.433_297_939_234_49,
        0.218_122_999_543_11,
        -0.065_925_446_388_03,
        0.010_811_742_098_37,
        -0.000_776_584_825_22,
        0.000_013_887_217_35,
    ];
    let n = x.len();
    let mut re: Vec<f64> = x
        .iter()
        .enumerate()
        .map(|(i, x)| {
            let w: f64 = GLIED
                .iter()
                .enumerate()
                .map(|(k, a)| a * (TAU * k as f64 * i as f64 / n as f64).cos())
                .sum();
            f64::from(*x) * w
        })
        .collect();
    let mut im = vec![0.0; n];
    crate::analyze::fft::fft(&mut re, &mut im);
    (0..n / 2).map(|i| re[i] * re[i] + im[i] * im[i]).collect()
}

/// Wie weit unter 20 kHz das liegt, was zu keinem Teilton von `hz` gehört, in dB unter dem Ganzen.
fn rest_db(x: &[f32], fs: f64, hz: f64) -> f64 {
    let p = leistung(x);
    let je_bin = fs / x.len() as f64;
    let (mut rest, mut ganz) = (0.0, 0.0);
    for (i, p) in p.iter().enumerate().skip(9) {
        let f = i as f64 * je_bin;
        if f > 20_000.0 {
            break;
        }
        ganz += p;
        let naechster = (f / hz).round().max(1.0) * hz;
        if (f - naechster).abs() > 9.0 * je_bin {
            rest += p;
        }
    }
    10.0 * (rest / ganz).max(1e-30).log10()
}

#[test]
fn der_zustand_passt_in_seine_stimme() {
    let b = std::mem::size_of::<Phlegethon>();
    assert!(b <= 280, "{b} B");
    const { assert!(PLATZ <= 15_360) };
}

/// Jede Form jeder Stufe: endlich, ohne Gleichanteil, höchstens so laut wie die Säge, und über ihrer Obertonzahl ist nichts.
#[test]
fn jede_form_ist_bandbegrenzt_und_gleich_laut() {
    let t = tafeln::tafeln();
    for tafel in 0..TAFELN {
        for form in 0..FORMEN {
            for stufe in [0, 6, 11, STUFEN - 1] {
                let n = 1usize << BITS[stufe];
                // Die Stützstellen sind B-Spline-Beiwerte: Ihr Spektrum endet, wo das der Form endet.
                let f = &t.form(tafel, stufe, form)[1..=n];
                assert!(f.iter().all(|x| x.is_finite()));
                let mut re: Vec<f64> = f.iter().map(|x| f64::from(*x)).collect();
                let mut im = vec![0.0; n];
                crate::analyze::fft::fft(&mut re, &mut im);
                let p = |k: usize| re[k] * re[k] + im[k] * im[k];
                let ganz: f64 = (1..n / 2).map(p).sum();
                let zu_hoch: f64 = (usize::from(OBERTOENE[stufe]) + 1..n / 2).map(p).sum();
                assert!(p(0) < 1e-9 * ganz.max(1e-9), "{tafel}/{form}/{stufe}");
                assert!(zu_hoch < 1e-11 * ganz.max(1e-9), "{tafel}/{form}/{stufe}");
                let effektiv = (2.0 * ganz).sqrt() / n as f64;
                assert!(effektiv < 0.8, "{tafel}/{form}/{stufe}: {effektiv}");
            }
        }
    }
}

/// Spiegelungen unter 20 kHz: Alle zwölf Tafeln liegen auch bei 1976, 2637 und 3136 Hz mehr als 88 dB unter dem Ton,
/// gebogen, gespiegelt und mit FM (B im Einklang) mehr als 80 dB. Der harte Neubeginn der Synchronisation spiegelt mehr
/// (−66 bis −79 dB): Seine Kante ist nur über zwölf Werte geglättet.
#[test]
fn hohe_toene_spiegeln_nicht() {
    let lauf = |fs: f32, note: u8, w: &Block| {
        let x: Vec<f32> = ton(fs, note, w, usize::MAX, 9_600 + 32_768)
            .into_iter()
            .skip(9_600)
            .map(|(l, _)| l)
            .collect();
        rest_db(
            &x,
            f64::from(fs),
            440.0 * 2f64.powf((f64::from(note) - 69.0) / 12.0),
        )
    };
    let offen = ("filter.baseHz", 20_000.0);
    let steht = ("amp.sustain", 1.0);
    for fs in [44_100.0, 48_000.0] {
        for tafel in 0..TAFELN {
            for (note, lage) in [(95u8, 0.3226), (100, 0.65), (103, 1.0)] {
                let w = mit(&[
                    ("phlegethon.table1", tafel as f32),
                    ("phlegethon.position1", lage),
                    offen,
                    steht,
                ]);
                let db = lauf(fs, note, &w);
                assert!(
                    db < -88.0,
                    "Tafel {tafel}, Note {note}, {fs} Hz: {db:.1} dB"
                );
            }
        }
        for (art, biegung, grenze) in [
            (1.0, 0.7, -80.0),
            (1.0, -1.0, -80.0),
            (3.0, 0.8, -80.0),
            (4.0, 0.6, -78.0),
            (2.0, 0.6, -70.0),
            (2.0, 0.35, -62.0),
        ] {
            let w = mit(&[
                ("phlegethon.warpMode", art),
                ("phlegethon.warp", biegung),
                offen,
                steht,
            ]);
            let db = lauf(fs, 91, &w);
            println!("Biegung {art} bei {biegung}, {fs} Hz: {db:.1} dB");
            assert!(db < grenze, "Biegung {art} bei {biegung}, {fs} Hz: {db:.1}");
        }
    }
}

/// Nach dem Einschwingen steht der Mittelwert still bei null, auch wo die Biegung einen Gleichanteil erzeugt.
#[test]
fn kein_gleichanteil() {
    for (art, biegung) in [(0.0, 0.0), (1.0, 0.9), (2.0, 0.55), (3.0, -0.9), (4.0, 0.8)] {
        let w = mit(&[
            ("phlegethon.warpMode", art),
            ("phlegethon.warp", biegung),
            ("phlegethon.driveDb", 12.0),
            ("phlegethon.outputDriveDb", 6.0),
            ("amp.sustain", 1.0),
        ]);
        let x = ton(FS, 45, &w, usize::MAX, 96_000);
        let mitte = x[48_000..].iter().map(|(l, _)| f64::from(*l)).sum::<f64>() / 48_000.0;
        assert!(mitte.abs() < 2e-4, "Biegung {art}: {mitte}");
    }
}

/// Zufällige Regler über den ganzen Bereich, dreimal im Klingen umgestellt: Der Ton bleibt endlich und unter +8 dBFS, endet
/// nach dem Loslassen still und hinterlässt keine subnormale Zahl.
#[test]
fn extremwerte_bleiben_endlich_und_enden() {
    tafeln::tafeln();
    let mut saat = 0x2120u32;
    let mut naechste = || {
        saat = bausteine::splitmix32(saat);
        f64::from(saat >> 8) / f64::from(1u32 << 24)
    };
    let mut wuerfeln = || {
        let mut w = vorgaben(WELLE);
        for (w, p) in w.iter_mut().zip(tafel(WELLE)) {
            let (z, rand) = (naechste(), naechste());
            // Jeder dritte Wert steht an einer Grenze.
            let t = if rand < 0.17 {
                0.0
            } else if rand < 0.34 {
                1.0
            } else {
                z
            };
            *w = match p.kurve {
                Kurve::Stufen => (t * p.max).round() as f32,
                Kurve::Log => (p.min * (p.max / p.min).powf(t)) as f32,
                _ => (p.min + (p.max - p.min) * t) as f32,
            };
        }
        w
    };
    for runde in 0..240 {
        let fs = [44_100.0, 48_000.0, 96_000.0][runde % 3];
        let mut leitung = vec![0.7f32; 16_384];
        let mut z = GeraeteZustand::neu(WELLE, fs);
        let mut w = wuerfeln();
        // Damit jeder Lauf endet: Der Ausklang erreicht die Ruhe nach dem 9,2-Fachen seiner Zeit.
        w[27] = w[27].min(0.05);
        z.anschlag(
            (runde * 7 % 97 + 15) as u8,
            127,
            &w,
            runde as u32,
            Metallquelle::OHNE,
        );
        for n in 0..60_000 {
            if [2_000, 4_001, 6_007].contains(&n) {
                w = wuerfeln();
                w[27] = w[27].min(0.05);
                z.setze_werte(&w);
            }
            if n == 9_000 {
                z.loslassen();
            }
            let (l, r) = z.naechstes_stereo_mit(&mut leitung);
            assert!(
                l.is_finite() && r.is_finite() && l.abs().max(r.abs()) < 2.5,
                "Runde {runde}, Frame {n}: {l} {r}"
            );
            if z.ruht() {
                break;
            }
        }
        assert!(z.ruht(), "Runde {runde} klingt noch");
        let zahlen = leitung[..PHASEN.start]
            .iter()
            .chain(&leitung[PHASEN.end..PLATZ]);
        assert!(
            zahlen.into_iter().all(|x| !x.is_subnormal()),
            "Runde {runde}"
        );
    }
}

const SPUR: Stimme = Stimme::Bass;

fn id(event: u32) -> NotenInstanzId {
    NotenInstanzId {
        generation: 1,
        container: 2,
        event,
        occurrence: 0,
        loop_iteration: 0,
        sub_index: 0,
        reserved: 0,
    }
}

/// Mehrstimmig klingen alle Töne, einstimmig bleibt eine Instanz, und sie steht am Ende auf dem letzten Ton.
#[test]
fn ein_und_mehrstimmig_durch_den_sequenzer() {
    tafeln::tafeln();
    let zahl = |art: f32| {
        let mut seq = Sequenzer::neu(FS);
        seq.setze_klang(SPUR, Klangart::Geraet(WELLE));
        let mut satz = GeraeteSatz::neu();
        let mut e = GeraeteEintrag::vorgabe(SPUR, WELLE);
        e.werte = mit(&[("phlegethon.voiceMode", art), ("glide.seconds", 0.02)]);
        assert!(satz.anhaengen(e));
        seq.setze_geraet_satz(&satz);
        for (k, note) in [45u8, 52, 57, 61].into_iter().enumerate() {
            seq.starte_instanz(SPUR, id(k as u32), note, 100, NotenDauer::Gate)
                .expect("Ton beginnt");
            for _ in 0..4_800 {
                seq.regler_uebergeben();
                let mut summen = [0.0f32; crate::audio::MAX_STIMMEN];
                let _ = seq
                    .instanzstimmen
                    .naechste_summen(&seq.spur.clips, &mut summen);
            }
        }
        seq.instanzstimmen.aktive_stimmen()
    };
    assert_eq!(zahl(0.0), 4, "mehrstimmig");
    assert_eq!(zahl(1.0), 1, "einstimmig");
    assert_eq!(zahl(2.0), 1, "gebunden");
}

/// LFO 2 fährt auf Wunsch die Lage des zweiten Filters: Der Vokal wandert um seine Tiefe um den Regler, und die Innenwerte
/// nennen ihn. Kontrolle: Mit dem Ziel „Filter“ steht er still, und es klingt anders.
#[test]
fn lfo_zwei_laesst_den_vokal_wandern() {
    tafeln::tafeln();
    let lauf = |ziel: f32| {
        let w = mit(&[
            ("phlegethon.filter2Mode", 3.0),
            ("phlegethon.filter2Position", 0.5),
            ("phlegethon.filter2Amount", 1.0),
            ("phlegethon.lfo2RateHz", 4.0),
            ("phlegethon.lfo2Target", ziel),
            ("phlegethon.lfo2Depth", 0.3),
            ("amp.sustain", 1.0),
        ]);
        let mut leitung = vec![0.7f32; 16_384];
        let mut p = Phlegethon::neu(FS, 7);
        let takt = Takt {
            frames: 2.0 * FS,
            lage: 0.0,
        };
        p.anschlag(45, 100, &w, takt);
        let (mut tief, mut hoch, mut aus) = (f32::MAX, f32::MIN, Vec::new());
        for _ in 0..24_000 {
            aus.push(p.naechstes_stereo(&mut leitung).0);
            let lage = p.innen().eigen[2];
            (tief, hoch) = (tief.min(lage), hoch.max(lage));
        }
        (tief, hoch, aus)
    };
    let (tief, hoch, spricht) = lauf(4.0);
    let (ruhig, still, filter) = lauf(0.0);
    assert!(
        (tief - 0.2).abs() < 0.01 && (hoch - 0.8).abs() < 0.01,
        "{tief} bis {hoch}"
    );
    assert_eq!((ruhig, still), (0.5, 0.5));
    let abstand = spricht
        .iter()
        .zip(&filter)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    assert!(abstand > 0.05, "{abstand}");
}

/// Die Form „Feder“ beginnt mit der Note, auch im Takt: Um Viertel einer Sechzehntel versetzte Noten klingen Bit für Bit
/// gleich, und nach jedem Umlauf sind noch rund 55 % des Ausschlags da. Kontrolle: Der Sinus im Takt folgt dem Raster und
/// klingt versetzt anders.
#[test]
fn die_feder_beginnt_mit_der_note_und_klingt_ab() {
    tafeln::tafeln();
    // LFO 1 schiebt die Form, LFO 2 den Filter, beide in Sechzehnteln: 6000 Frames bei 120 BPM.
    let lauf = |form: f32, lage: f64| {
        let w = mit(&[
            ("phlegethon.lfo1Sync", 13.0),
            ("phlegethon.lfo1Wave", form),
            ("phlegethon.lfo1Position", 0.3),
            ("phlegethon.lfo2Sync", 13.0),
            ("phlegethon.lfo2Wave", form),
            ("phlegethon.lfo2Depth", 0.5),
            ("amp.sustain", 1.0),
        ]);
        let mut leitung = vec![0.7f32; 16_384];
        let mut p = Phlegethon::neu(FS, 7);
        let takt = Takt {
            frames: 2.0 * FS,
            lage,
        };
        p.anschlag(33, 100, &w, takt);
        let mut spitzen = [0.0f32; 4];
        let mut aus = Vec::new();
        for n in 0..24_000usize {
            aus.push(p.naechstes_stereo(&mut leitung).0.to_bits());
            let k = n / 6_000;
            spitzen[k] = spitzen[k].max(p.innen().lfo.abs());
        }
        (spitzen, aus)
    };
    let (spitzen, bezug) = lauf(6.0, 0.0);
    for p in spitzen.windows(2) {
        assert!((p[1] / p[0] - 0.549).abs() < 0.01, "{spitzen:?}");
    }
    let (gleich, sinus) = lauf(0.0, 0.0);
    assert!(gleich.iter().all(|x| (x - 1.0).abs() < 0.01), "{gleich:?}");
    for viertel in 1..4 {
        let lage = f64::from(viertel) / 64.0;
        assert!(lauf(6.0, lage).1 == bezug, "versetzt um {viertel}/64");
        assert!(lauf(0.0, lage).1 != sinus, "Kontrolle {viertel}/64");
    }
}

/// Mehr Stimmen im laufenden einstimmigen Ton klingen wie ein frischer Ton mit so vielen Stimmen, nicht wie ein
/// gleichphasiger Stoß: Der wäre bei sieben Stimmen und kaum Verstimmung 10·lg 7 = 8,5 dB lauter. Summe über sechzehn Saaten,
/// denn die Lage der Phasen ist Zufall.
#[test]
fn mehr_stimmen_im_laufenden_ton_setzen_verteilt_ein() {
    tafeln::tafeln();
    let satz = |stimmen: f32| {
        mit(&[
            ("phlegethon.voiceMode", 1.0),
            ("phlegethon.unison", stimmen),
            ("phlegethon.detune", 0.05),
            ("phlegethon.subLevel", 0.0),
            ("amp.sustain", 1.0),
        ])
    };
    let (eine, sieben) = (satz(0.0), satz(6.0));
    let takt = Takt {
        frames: 2.0 * FS,
        lage: 0.0,
    };
    // Die Energie von 50 bis 150 ms nach dem Anschlag mit sieben Stimmen, auf Wunsch aus einem laufenden Ton mit einer.
    let energie = |laufend: bool| {
        let mut summe = 0.0f64;
        for saat in 1..17u32 {
            let mut leitung = vec![0.7f32; 16_384];
            let mut p = Phlegethon::neu(FS, saat);
            if laufend {
                p.anschlag(33, 100, &eine, takt);
                for _ in 0..4_800 {
                    let _ = p.naechstes_stereo(&mut leitung);
                }
            }
            p.anschlag(33, 100, &sieben, takt);
            for n in 0..7_200 {
                let (l, r) = p.naechstes_stereo(&mut leitung);
                if n >= 2_400 {
                    summe += f64::from(l).powi(2) + f64::from(r).powi(2);
                }
            }
        }
        summe
    };
    let mehr = 10.0 * (energie(true) / energie(false)).log10();
    assert!(mehr.abs() < 4.0, "{mehr:.1} dB");
}

/// Der Einklang steht im Mittel in der Mitte und unter 130 Hz ganz: Ein breiter Bass bleibt im Fundament einspurig.
#[test]
fn der_bass_bleibt_in_der_mitte() {
    let w = mit(&[
        ("phlegethon.unison", (EINKLANG_MAX - 1) as f32),
        ("phlegethon.detune", 20.0),
        ("phlegethon.width", 1.0),
        ("amp.sustain", 1.0),
    ]);
    let x = ton(FS, 33, &w, usize::MAX, 9_600 + 65_536);
    let seite: Vec<f32> = x[9_600..].iter().map(|(l, r)| 0.5 * (l - r)).collect();
    let mitte: Vec<f32> = x[9_600..].iter().map(|(l, r)| 0.5 * (l + r)).collect();
    let bis = |x: &[f32], hz: std::ops::Range<f64>| -> f64 {
        leistung(x)
            .iter()
            .enumerate()
            .filter(|(i, _)| hz.contains(&(*i as f64 * f64::from(FS) / 65_536.0)))
            .map(|(_, p)| p)
            .sum()
    };
    let tief = 10.0 * (bis(&seite, 20.0..80.0) / bis(&mitte, 20.0..80.0)).log10();
    let hoch = 10.0 * (bis(&seite, 500.0..8_000.0) / bis(&mitte, 500.0..8_000.0)).log10();
    println!("Seite gegen Mitte: tief {tief:.1} dB, hoch {hoch:.1} dB");
    assert!(tief < -12.0, "{tief}");
    assert!(hoch > -8.0, "{hoch}");
}

/// Die Stützwerte der zwölf Tafeln, an denen `ui/js/geraet-bild-wellentafel.js` geprüft wird: 64
/// Obertöne, zum Rand hin auslaufend. Neu schreiben mit `HADES_KATALOG_SCHREIBEN=1`.
#[test]
fn die_oberflaeche_zeichnet_dieselben_formen() {
    const PUNKTE: usize = 16;
    let mut formen = Vec::new();
    for tafel in 0..TAFELN {
        for form in [0usize, 10, 21, 31] {
            let r = tafeln::reihe_normiert(tafel, form);
            let werte: Vec<f64> = (0..PUNKTE)
                .map(|i| {
                    let x = TAU * (i as f64 + 0.37) / PUNKTE as f64;
                    let summe: f64 = r
                        .iter()
                        .take(64)
                        .enumerate()
                        .map(|(k, (a, b))| {
                            let k = (k + 1) as f64;
                            let s = std::f64::consts::PI * k / 65.0;
                            s.sin() / s * (a * (k * x).cos() + b * (k * x).sin())
                        })
                        .sum();
                    (summe * 1e4).round() / 1e4
                })
                .collect();
            formen.push(serde_json::json!({"tafel": tafel, "form": form, "werte": werte}));
        }
    }
    let soll =
        serde_json::to_string_pretty(&serde_json::json!({"punkte": PUNKTE, "formen": formen}))
            .unwrap()
            + "\n";
    let pfad = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../proben/geraete/wellentafeln-stuetzwerte.json"
    );
    if std::env::var_os("HADES_KATALOG_SCHREIBEN").is_some() {
        std::fs::write(pfad, &soll).unwrap();
        return;
    }
    let ist = std::fs::read_to_string(pfad)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert_eq!(ist, soll, "mit HADES_KATALOG_SCHREIBEN=1 neu schreiben");
}
