//! Prüfvektoren von Lethe: Oszillator bandbegrenzt, Filter stabil bei voller Resonanz und selbstschwingend, Zeiten
//! der Hüllkurve, Gleitzeit, blockweise gleich am Stück, Denormal-Ausklang, Bindung und Übernahme im Pool, jedes
//! Preset klingt mit gemessenem Pegel, Grösse, Katalog. Alles im Speicher, keine Hördatei.

use super::bausteine::{spursaat, toward, toward_faktor};
use super::lethe::{puls, saege};
use super::*;
use crate::audio::Stimme;
use crate::audio::sequenzer::{Klangart, Klangzustand, NotenDauer, NotenInstanzId, Sequenzer};
use core::f64::consts::PI;

const FS: f32 = 48_000.0;
const SPUR: Stimme = Stimme::Bass;
const LETHE: GeraeteStimme = GeraeteStimme::MonoOta;

fn grund() -> [f32; GERAET_PARAM_MAX] {
    vorgaben(LETHE)
}

/// Die Vorgaben der Tafel mit einzelnen Werten nach Kennung.
fn werte_mit(paare: &[(&str, f32)]) -> [f32; GERAET_PARAM_MAX] {
    let mut w = grund();
    for (kennung, wert) in paare {
        let i = param_index(LETHE, kennung).unwrap_or_else(|| panic!("{kennung} fehlt"));
        w[usize::from(i)] = *wert;
    }
    w
}

fn id(event: u32) -> NotenInstanzId {
    NotenInstanzId {
        generation: 4,
        container: 9,
        event,
        occurrence: 0,
        loop_iteration: 0,
        sub_index: 0,
        reserved: 0,
    }
}

/// Ein Ereignis am Frame: An (Note, Anschlag, Kennung) oder Aus (Kennung).
#[derive(Clone, Copy, Debug)]
enum Ereignis {
    An(u8, u8, u32),
    Aus(u32),
}

/// Ein Sequenzer mit Lethe auf der Bassspur und den Werten `werte`.
fn lethe_sequenzer(fs: f32, werte: [f32; GERAET_PARAM_MAX]) -> Sequenzer {
    let mut seq = Sequenzer::neu(fs);
    seq.setze_klang(SPUR, Klangart::Geraet(LETHE));
    let mut satz = GeraeteSatz::neu();
    let mut e = GeraeteEintrag::vorgabe(SPUR, LETHE);
    e.werte = werte;
    e.saat = spursaat("geraet:lethe", 0);
    assert!(satz.anhaengen(e));
    seq.setze_geraet_satz(&satz);
    seq
}

/// Ausgang und Sicht der Instanz (Hüllkurve, Stufe, Gate, Tonhöhe) je Frame, gelesen nach den Ereignissen.
#[derive(Default)]
struct Lauf {
    aus: Vec<f32>,
    sicht: Vec<Option<(f32, u8, bool, f32)>>,
}

/// Rendert durch den Instanzpool; Ereignisse am selben Frame in Listenfolge. `bloecke` säubert den Pool nach
/// jedem Block und wechselt die Grössen reihum.
fn rendere(
    seq: &mut Sequenzer,
    ereignisse: &[(usize, Ereignis)],
    frames: usize,
    bloecke: &[usize],
) -> Lauf {
    let mut lauf = Lauf::default();
    let mut naechstes = 0;
    let (mut im_block, mut welcher) = (0usize, 0usize);
    for n in 0..frames {
        while naechstes < ereignisse.len() && ereignisse[naechstes].0 == n {
            match ereignisse[naechstes].1 {
                Ereignis::An(note, vel, k) => {
                    let _ = seq.starte_instanz(SPUR, id(k), note, vel, NotenDauer::Gate);
                }
                Ereignis::Aus(k) => {
                    let _ = seq.beende_instanz(id(k));
                }
            }
            naechstes += 1;
        }
        let sicht = seq
            .instanzstimmen
            .geraet_zustand(SPUR.index())
            .and_then(|z| {
                z.lethe().map(|l| {
                    let (h, stufe, gate, p, _, _) = l.sicht();
                    (h, stufe, gate, p)
                })
            });
        lauf.sicht.push(sicht);
        // Wie im Callback: die gemerkten Reglerzeilen einmal je Frame, vor dem Rendern.
        seq.regler_uebergeben();
        let mut summen = [0.0f32; crate::audio::MAX_STIMMEN];
        let _ = seq
            .instanzstimmen
            .naechste_summen(&seq.spur.clips, &mut summen);
        lauf.aus.push(summen[SPUR.index()]);
        if !bloecke.is_empty() {
            im_block += 1;
            if im_block == bloecke[welcher % bloecke.len()] {
                seq.instanzstimmen.saeubere();
                im_block = 0;
                welcher += 1;
            }
        }
    }
    lauf
}

/// Säge und Puls sind bandbegrenzt. Bei 4110 Hz Grundton (411 Perioden in 4800 Frames, kohärent; die Spiegelungen
/// fallen zwischen die Teiltöne) liegt die Energie ausserhalb der Teiltöne mit PolyBLEP unter −20 dB der
/// Nutzenergie und unter einem Zehntel der des nackten Signals (gerechnet: Säge −23,3 dB, Puls −26,4 dB; nackt
/// −9,1 und −10,6 dB).
#[test]
fn oszillator_bandbegrenzt_bei_4_khz() {
    let (n, perioden) = (4_800usize, 411usize);
    let d = perioden as f64 / n as f64;
    let welle = |f: &dyn Fn(f64) -> f64| -> Vec<f64> {
        let mut u = 0.0f64;
        (0..n)
            .map(|_| {
                let w = f(u);
                let x = u + d;
                u = x - x.floor();
                w
            })
            .collect()
    };
    let cos: Vec<f64> = (0..n)
        .map(|k| (2.0 * PI * k as f64 / n as f64).cos())
        .collect();
    let sin: Vec<f64> = (0..n)
        .map(|k| (2.0 * PI * k as f64 / n as f64).sin())
        .collect();
    let energie = |x: &[f64]| -> (f64, f64) {
        let (mut alias, mut nutz) = (0.0, 0.0);
        for b in 1..n / 2 {
            let (mut re, mut im) = (0.0, 0.0);
            for (k, v) in x.iter().enumerate() {
                let i = (b * k) % n;
                re += v * cos[i];
                im -= v * sin[i];
            }
            let p = re * re + im * im;
            if b % perioden == 0 {
                nutz += p;
            } else {
                alias += p;
            }
        }
        (alias, nutz)
    };
    let nackter_puls = |u: f64| (if u < 0.3 { 1.0 } else { -1.0 }) - (2.0 * 0.3 - 1.0);
    for (name, mit_blep, nackt) in [
        ("Säge", welle(&|u| saege(u, d)), welle(&|u| 2.0 * u - 1.0)),
        (
            "Puls 30 %",
            welle(&|u| puls(u, d, 0.3)),
            welle(&nackter_puls),
        ),
    ] {
        let (a_blep, n_blep) = energie(&mit_blep);
        let (a_nackt, _) = energie(&nackt);
        let db = 10.0 * (a_blep / n_blep).log10();
        println!(
            "{name}: Alias {db:.1} dB unter der Nutzenergie, {:.3} der Aliasenergie ohne PolyBLEP",
            a_blep / a_nackt
        );
        assert!(db < -20.0, "{name}: {db:.1} dB");
        assert!(a_blep < 0.1 * a_nackt, "{name}: {a_blep} gegen {a_nackt}");
    }
    // Der Puls hat keinen Gleichanteil, auch bei schmaler Breite.
    let mittel = welle(&|u| puls(u, d, 0.1)).iter().sum::<f64>() / n as f64;
    assert!(mittel.abs() < 1e-3, "Gleichanteil {mittel}");
}

/// Bei voller Resonanz bleibt der Vierpol stabil (endlich, Spitze begrenzt), auch mit offenem Filter, voller
/// Hüllkurve, allen Quellen und LFO-Rauschen auf Filter, Ton und Breite, bei 44,1 und 48 kHz. Mit fast leerem
/// Eingang schwingt er bei Resonanz 1 selbst; Kontrolle: bei 0,9 nicht.
#[test]
fn filter_stabil_bei_voller_resonanz() {
    let lauf = |fs: f32, werte: [f32; GERAET_PARAM_MAX], note: u8| -> (f32, f32) {
        let mut z = GeraeteZustand::neu(LETHE, fs);
        z.anschlag(note, 127, &werte, 7, Metallquelle::OHNE);
        let (mut spitze, mut spaet) = (0.0f32, 0.0f32);
        let n = fs as usize;
        for i in 0..n {
            let x = z.naechstes();
            assert!(x.is_finite(), "Fs {fs}, Note {note}, Frame {i}: {x}");
            spitze = spitze.max(x.abs());
            if i >= n - n / 10 {
                spaet = spaet.max(x.abs());
            }
            if i % 480 == 479 {
                z.saeubere();
            }
        }
        (spitze, spaet)
    };
    let extrem = werte_mit(&[
        ("filter.resonance", 1.0),
        ("filter.baseHz", 18_000.0),
        ("lethe.envOctaves", 8.0),
        ("filter.keyTrack", 1.0),
        ("lethe.tuneSemitones", 24.0),
        ("lethe.sustain", 1.0),
        ("lethe.pulseLevel", 1.0),
        ("lethe.subLevel", 1.0),
        ("lethe.osc2Level", 1.0),
        ("lethe.osc2Semitones", 24.0),
        ("lethe.noiseLevel", 1.0),
        ("lethe.driveDb", 24.0),
        ("lethe.lfoWave", 3.0),
        ("lethe.lfoFilter", 4.0),
        ("lethe.lfoPitch", 12.0),
        ("lethe.pwmDepth", 1.0),
        ("lethe.pitchEnvSemitones", 48.0),
        ("lethe.accent", 1.0),
    ]);
    for fs in [44_100.0f32, 48_000.0] {
        for note in [24u8, 60] {
            let (spitze, _) = lauf(fs, extrem, note);
            // Roh, vor dem Spurpegel: Vorstufe +24 dB, Akzent +6 dB und der Ausgleich der Resonanz (×3,1) treiben die
            // Stimme über 1; die Sättigung am Eingang hält sie trotzdem begrenzt (gerechnet 8,1–8,6).
            println!("Fs {fs}, Note {note}: Spitze {spitze:.3} bei allem am Anschlag");
            assert!(spitze < 16.0, "Fs {fs}, Note {note}: Spitze {spitze}");
        }
    }
    let fast_leer = |r: f32| {
        werte_mit(&[
            ("filter.resonance", r),
            ("filter.baseHz", 800.0),
            ("lethe.envOctaves", 0.0),
            ("filter.keyTrack", 0.0),
            ("lethe.sawLevel", 0.0),
            ("lethe.subLevel", 0.0),
            ("lethe.noiseLevel", 0.001),
            ("lethe.sustain", 1.0),
        ])
    };
    let (_, schwingt) = lauf(FS, fast_leer(1.0), 48);
    let (_, ruhig) = lauf(FS, fast_leer(0.9), 48);
    // Gerechnet: 0,353 gegen 0,0007.
    println!("Selbstoszillation: Resonanz 1 → {schwingt:.4}, Resonanz 0,9 → {ruhig:.5}");
    assert!(schwingt > 0.05, "Resonanz 1 schwingt nicht: {schwingt}");
    assert!(ruhig < 0.01, "Resonanz 0,9 schwingt schon: {ruhig}");
}

#[test]
fn puls_25_prozent_folgt_der_fourierreihe() {
    let (n, perioden) = (4_800usize, 37usize);
    let d = perioden as f64 / n as f64;
    let mut u = 0.0f64;
    let x: Vec<f64> = (0..n)
        .map(|_| {
            let w = puls(u, d, 0.25);
            let y = u + d;
            u = y - y.floor();
            w
        })
        .collect();
    for h in 1..=4usize {
        let b = h * perioden;
        let (mut re, mut im) = (0.0, 0.0);
        for (k, v) in x.iter().enumerate() {
            let w = 2.0 * PI * (b * k) as f64 / n as f64;
            re += v * w.cos();
            im -= v * w.sin();
        }
        let c = (re * re + im * im).sqrt() / n as f64;
        let soll = 2.0 / (PI * h as f64) * (PI * h as f64 * 0.25).sin().abs();
        println!("Puls 25 %: |c_{h}| = {c:.4} (soll {soll:.4})");
        if soll > 1e-9 {
            assert!((c - soll).abs() <= 0.01 * soll, "n = {h}: {c} gegen {soll}");
        } else {
            assert!(c < 0.005, "n = {h}: {c} statt 0");
        }
    }
}

/// Steigende Nulldurchgänge in einer Sekunde bei Ton 48 (130,8 Hz), Filter offen, Gate-Verstärker: Säge 130, −1 Okt.
/// 65, −2 Okt. 32, schmaler Puls −2 Okt. 32.
#[test]
fn sub_ist_phasenstarr() {
    let signal = |abw: &[(&str, f32)]| -> Vec<f32> {
        let mut paare = vec![
            ("filter.baseHz", 18_000.0),
            ("lethe.envOctaves", 0.0),
            ("filter.keyTrack", 0.0),
            ("filter.resonance", 0.0),
            ("lethe.sustain", 1.0),
            ("lethe.vcaMode", 1.0),
            ("lethe.accent", 0.0),
        ];
        paare.extend_from_slice(abw);
        let werte = werte_mit(&paare);
        let mut z = GeraeteZustand::neu(LETHE, FS);
        z.anschlag(48, 100, &werte, 7, Metallquelle::OHNE);
        (0..48_000).map(|_| z.naechstes()).collect()
    };
    let zaehle = |x: &[f32]| {
        x[480..]
            .windows(2)
            .filter(|p| p[0] <= 0.0 && p[1] > 0.0)
            .count()
    };
    let saege_x = signal(&[("lethe.sawLevel", 1.0), ("lethe.subLevel", 0.0)]);
    let eins_x = signal(&[
        ("lethe.sawLevel", 0.0),
        ("lethe.subLevel", 1.0),
        ("lethe.subMode", 0.0),
    ]);
    let zwei_x = signal(&[
        ("lethe.sawLevel", 0.0),
        ("lethe.subLevel", 1.0),
        ("lethe.subMode", 1.0),
    ]);
    let schmal_x = signal(&[
        ("lethe.sawLevel", 0.0),
        ("lethe.subLevel", 1.0),
        ("lethe.subMode", 2.0),
    ]);
    let (saege, eins, zwei, schmal) = (
        zaehle(&saege_x),
        zaehle(&eins_x),
        zaehle(&zwei_x),
        zaehle(&schmal_x),
    );
    // Umläufe von Oszillator 1: Frames, in denen die Säge um mehr als 0,1 fällt (sonst steigt sie um 0,003 je Frame).
    let umlauf: Vec<usize> = (481..saege_x.len())
        .filter(|&n| saege_x[n] - saege_x[n - 1] < -0.1)
        .collect();
    let starr = |x: &[f32]| -> (usize, usize) {
        let wechsel: Vec<usize> = (481..x.len())
            .filter(|&n| (x[n - 1] > 0.0) != (x[n] > 0.0))
            .collect();
        let daneben = wechsel
            .iter()
            .filter(|&&n| !umlauf.iter().any(|&u| u.abs_diff(n) <= 3))
            .count();
        (wechsel.len(), daneben)
    };
    assert!(umlauf.len() >= 128, "Umläufe {}", umlauf.len());
    for (name, x) in [
        ("−1 Okt.", &eins_x),
        ("−2 Okt.", &zwei_x),
        ("schmal", &schmal_x),
    ] {
        let (wechsel, daneben) = starr(x);
        println!("{name}: {wechsel} Vorzeichenwechsel, {daneben} neben einem Umlauf");
        assert!(wechsel >= 60, "{name}: nur {wechsel} Vorzeichenwechsel");
        assert_eq!(
            daneben, 0,
            "{name}: {daneben} von {wechsel} Wechseln neben einem Umlauf"
        );
    }
    println!("Flanken je Sekunde: Säge {saege}, −1 Okt. {eins}, −2 Okt. {zwei}, schmal {schmal}");
    assert!((128..=132).contains(&saege), "Säge {saege}");
    assert!(
        saege.abs_diff(2 * eins) <= 2,
        "−1 Okt.: {eins} gegen {saege}"
    );
    assert!(
        saege.abs_diff(4 * zwei) <= 4,
        "−2 Okt.: {zwei} gegen {saege}"
    );
    assert!(schmal.abs_diff(zwei) <= 1, "schmal: {schmal} gegen {zwei}");
}

/// Gerechnet: 0,352 bei genau 1000,0 Hz gegen 0 nach einer Sekunde.
#[test]
fn selbstoszillation_bei_der_grenzfrequenz() {
    let lauf = |fc: f32, resonanz: f32| -> (f32, usize) {
        let mit_rauschen = werte_mit(&[
            ("filter.resonance", resonanz),
            ("filter.baseHz", fc),
            ("lethe.envOctaves", 0.0),
            ("filter.keyTrack", 0.0),
            ("lethe.sawLevel", 0.0),
            ("lethe.subLevel", 0.0),
            ("lethe.noiseLevel", 0.01),
            ("lethe.sustain", 1.0),
            ("lethe.accent", 0.0),
        ]);
        let mut ohne = mit_rauschen;
        ohne[usize::from(param_index(LETHE, "lethe.noiseLevel").unwrap())] = 0.0;
        let mut z = GeraeteZustand::neu(LETHE, FS);
        z.anschlag(48, 100, &mit_rauschen, 7, Metallquelle::OHNE);
        for _ in 0..9_600 {
            let _ = z.naechstes();
        }
        z.setze_werte(&ohne);
        for _ in 0..24_000 {
            let _ = z.naechstes();
        }
        let spaet: Vec<f32> = (0..24_000).map(|_| z.naechstes()).collect();
        let spitze = spaet[19_200..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let flanken = spaet
            .windows(2)
            .filter(|p| p[0] <= 0.0 && p[1] > 0.0)
            .count();
        (spitze, flanken)
    };
    let (spitze, flanken) = lauf(1_000.0, 1.0);
    let f = flanken as f32 / 0.5;
    println!("Resonanz 1: Spitze {spitze:.4} ohne Eingang bei {f:.0} Hz");
    assert!(spitze > 0.05, "schwingt nicht weiter: {spitze}");
    assert!(
        (f - 1_000.0).abs() <= 20.0,
        "schwingt bei {f} Hz statt bei 1000"
    );
    let (spitze, _) = lauf(1_000.0, 3.96 / 4.2);
    println!("0,99·k_krit: Spitze {spitze:.2e} eine Sekunde nach dem Anstoß");
    assert!(spitze < 1e-4, "klingt nicht ab: {spitze}");
    for k in [4.04f32, 4.2] {
        let (spitze, flanken) = lauf(10_000.0, k / 4.2);
        let f = flanken as f32 / 0.5;
        println!("10 kHz, k = {k}: Spitze {spitze:.4} ohne Eingang bei {f:.0} Hz");
        assert!(spitze > 0.01, "k = {k}: schwingt nicht an: {spitze}");
        assert!(
            (f - 10_000.0).abs() <= 50.0,
            "k = {k}: schwingt bei {f} Hz statt bei 10 000"
        );
    }
    let (spitze, _) = lauf(10_000.0, 3.96 / 4.2);
    println!("10 kHz, 0,99·k_krit: Spitze {spitze:.2e}");
    assert!(spitze < 1e-4, "10 kHz: klingt nicht ab: {spitze}");
}

/// Zeiten der Hüllkurve bei 44,1 und 48 kHz. Der Anstieg erreicht 1 nach der eingestellten Zeit (±1 Frame); Abfall und
/// Ausklang sind Zeitkonstanten wie bei Charon: Nach ihrer Zeit steht noch `1/e` des Wegs (±1 %), danach ruht die
/// Instanz. Im Gate-Betrieb folgt der Verstärker dem Gate in Millisekunden, gleich wie lang die Hüllkurve ist.
#[test]
fn huellkurvenzeiten() {
    let sicht = |z: &GeraeteZustand| z.lethe().unwrap().sicht();
    let e = (-1.0f32).exp();
    for fs in [44_100.0f32, 48_000.0] {
        let f = f64::from(fs);
        let werte = werte_mit(&[
            ("lethe.attackSeconds", 0.01),
            ("lethe.decaySeconds", 0.1),
            ("lethe.sustain", 0.5),
            ("lethe.releaseSeconds", 0.2),
        ]);
        let mut z = GeraeteZustand::neu(LETHE, fs);
        z.anschlag(48, 100, &werte, 7, Metallquelle::OHNE);
        let mut n = 0usize;
        while sicht(&z).1 == 1 {
            let _ = z.naechstes();
            n += 1;
            assert!(n < 10_000, "Fs {fs}: Anstieg endet nicht");
        }
        let soll = (0.01 * f).round() as usize;
        assert!(
            n.abs_diff(soll) <= 1,
            "Fs {fs}: Anstieg {n} Frames, soll {soll}"
        );
        assert_eq!(sicht(&z).0, 1.0, "Fs {fs}: Spitze der Hüllkurve");
        for _ in 0..(0.1 * f).round() as usize {
            let _ = z.naechstes();
        }
        let h = sicht(&z).0;
        let soll_abfall = 0.5 + 0.5 * e;
        println!("Fs {fs}: Anstieg {n} Frames, nach τ Abfall {h:.5} (soll {soll_abfall:.5})");
        assert!(
            (h - soll_abfall).abs() <= 0.01 * 0.5 * e,
            "Fs {fs}: Abfall {h}"
        );
        z.loslassen();
        let start = sicht(&z).0;
        for _ in 0..(0.2 * f).round() as usize {
            let _ = z.naechstes();
        }
        let h = sicht(&z).0;
        assert!(
            (h - start * e).abs() <= 0.01 * start * e,
            "Fs {fs}: Ausklang {h} von {start}"
        );
        let mut frei = 0usize;
        while !z.ruht() {
            let _ = z.naechstes();
            frei += 1;
            assert!(frei < 4 * 48_000, "Fs {fs}: klingt nicht aus");
        }
        assert_eq!(z.naechstes().to_bits(), 0.0f32.to_bits());
    }
    // Gate: lange Hüllkurve, trotzdem ist der Verstärker nach 10 ms offen und nach dem Loslassen in 50 ms zu.
    let werte = werte_mit(&[
        ("lethe.vcaMode", 1.0),
        ("lethe.attackSeconds", 2.0),
        ("lethe.releaseSeconds", 4.0),
    ]);
    let mut z = GeraeteZustand::neu(LETHE, FS);
    z.anschlag(48, 100, &werte, 7, Metallquelle::OHNE);
    for _ in 0..480 {
        let _ = z.naechstes();
    }
    assert!(sicht(&z).4 > 0.99, "Gate offen: {}", sicht(&z).4);
    z.loslassen();
    let mut n = 0usize;
    while !z.ruht() {
        let _ = z.naechstes();
        n += 1;
        assert!(n < 2_400, "Gate zu dauert {n} Frames");
    }
    println!("Gate: zu nach {n} Frames bei 4 s Ausklang der Hüllkurve");
}

/// Gleitzeit bei 44,1 und 48 kHz als Zeitkonstante wie bei Charon: Nach der eingestellten Zeit fehlt `1/e` des
/// Tonabstands (±1 %), nach der halben `e^(−1/2)`. Die Bindung beginnt keinen neuen Anstieg. Gleitarten: „aus“ springt
/// auch gebunden, „nur gebunden“ springt beim Neuanschlag, „immer“ gleitet auch dort.
#[test]
fn gleitzeit_und_tonhoehenhuellkurve() {
    let ton = |z: &GeraeteZustand| z.lethe().unwrap().sicht().3;
    for fs in [44_100.0f32, 48_000.0] {
        let f = f64::from(fs);
        let werte = werte_mit(&[("lethe.glideSeconds", 0.1)]);
        let mut z = GeraeteZustand::neu(LETHE, fs);
        z.anschlag(48, 100, &werte, 7, Metallquelle::OHNE);
        let _ = z.naechstes();
        let stufe_vorher = z.lethe().unwrap().sicht().1;
        z.binde(60, 100, &werte, 7, Metallquelle::OHNE);
        assert_eq!(
            z.lethe().unwrap().sicht().1,
            stufe_vorher,
            "die Bindung beginnt keinen neuen Anstieg"
        );
        let halb = (0.05 * f).round() as usize;
        for _ in 0..halb {
            let _ = z.naechstes();
        }
        let rest_halb = 60.0 - ton(&z);
        for _ in halb..(0.1 * f).round() as usize {
            let _ = z.naechstes();
        }
        let rest = 60.0 - ton(&z);
        println!("Fs {fs}: nach τ/2 fehlen {rest_halb:.4} HT, nach τ {rest:.4} HT");
        let soll = 12.0 * (-1.0f32).exp();
        assert!((rest - soll).abs() <= 0.01 * soll, "Fs {fs}: Rest {rest}");
        let soll_halb = 12.0 * (-0.5f32).exp();
        assert!(
            (rest_halb - soll_halb).abs() <= 0.01 * soll_halb,
            "Fs {fs}: nach halber Zeit {rest_halb}"
        );
    }
    // (Gleitart, gleitet gebunden, gleitet beim Neuanschlag)
    for (art, gebunden, neu) in [(0.0, false, false), (1.0, true, false), (2.0, true, true)] {
        let werte = werte_mit(&[("lethe.glideSeconds", 0.1), ("lethe.glideMode", art)]);
        let mut z = GeraeteZustand::neu(LETHE, FS);
        z.anschlag(48, 100, &werte, 7, Metallquelle::OHNE);
        let _ = z.naechstes();
        z.binde(55, 100, &werte, 7, Metallquelle::OHNE);
        let _ = z.naechstes();
        assert_eq!(
            ton(&z) < 54.0,
            gebunden,
            "Gleitart {art}, gebunden: Ton {}",
            ton(&z)
        );
        for _ in 0..48_000 {
            let _ = z.naechstes();
        }
        z.loslassen();
        for _ in 0..100 {
            let _ = z.naechstes();
        }
        z.anschlag(60, 100, &werte, 7, Metallquelle::OHNE);
        let _ = z.naechstes();
        assert_eq!(
            ton(&z) < 59.0,
            neu,
            "Gleitart {art}, Neuanschlag: Ton {}",
            ton(&z)
        );
    }
    // Tonhöhenhüllkurve: +36 HT, τ 35 ms.
    let werte = werte_mit(&[
        ("lethe.pitchEnvSemitones", 36.0),
        ("lethe.pitchEnvSeconds", 0.035),
    ]);
    let mut z = GeraeteZustand::neu(LETHE, FS);
    z.anschlag(48, 100, &werte, 7, Metallquelle::OHNE);
    assert_eq!(z.lethe().unwrap().tonhuelle(), 36.0);
    for _ in 0..(0.035 * f64::from(FS)).round() as usize {
        let _ = z.naechstes();
    }
    let th = z.lethe().unwrap().tonhuelle();
    let soll = 36.0 * (-1.0f32).exp();
    assert!(
        (th - soll).abs() <= 0.01 * soll,
        "Tonhöhenhüllkurve nach τ: {th}"
    );
}

/// Blockgrössen 1, 31, 128, 480, 1024 und wechselnde Blöcke ändern kein Bit gegenüber dem Lauf am Stück, mit
/// Rauschen, Zufalls-LFO, PWM, Bindung und Neuanschlag.
#[test]
fn blockweise_gleich_am_stueck_b() {
    let bits = |x: &[f32]| x.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
    let ereignisse = [
        (0, Ereignis::An(45, 127, 1)),
        (3_000, Ereignis::Aus(1)),
        (3_000, Ereignis::An(57, 100, 2)),
        (9_000, Ereignis::An(52, 100, 3)),
        (9_600, Ereignis::Aus(2)),
        (16_000, Ereignis::Aus(3)),
    ];
    let werte = werte_mit(&[
        ("lethe.noiseLevel", 0.2),
        ("lethe.pulseLevel", 0.5),
        ("lethe.osc2Level", 0.5),
        ("lethe.osc2Semitones", 0.1),
        ("lethe.subLevel", 0.5),
        ("lethe.subMode", 3.0),
        ("lethe.pitchEnvSemitones", 12.0),
        ("lethe.driveDb", 6.0),
        ("lethe.lfoWave", 2.0),
        ("lethe.lfoFilter", 1.0),
        ("lethe.pwmDepth", 0.5),
        ("lethe.glideSeconds", 0.05),
        ("lethe.lfoDamping", 0.4),
        ("filter.resonance", 0.8),
    ]);
    let mut seq = lethe_sequenzer(FS, werte);
    let bezug = rendere(&mut seq, &ereignisse, 24_000, &[]);
    assert!(bezug.aus.iter().any(|x| x.abs() > 0.01), "der Lauf klingt");
    let muster: [&[usize]; 6] = [
        &[1],
        &[31],
        &[128],
        &[480],
        &[1_024],
        &[31, 64, 257, 1, 128],
    ];
    for bloecke in muster {
        let mut seq = lethe_sequenzer(FS, werte);
        let s = rendere(&mut seq, &ereignisse, 24_000, bloecke);
        assert_eq!(bits(&s.aus), bits(&bezug.aus), "Blöcke {bloecke:?}");
    }
}

/// Kein Zustand wird subnormal: Halten 0 mit gehaltenem Gate (die Hüllkurve fällt im Abfall gegen null) und ein
/// Mischer ohne Quelle (das Filter läuft leer). Nach dem Loslassen ruht die Instanz und gibt exakt 0.
/// Kontrolle: Dieselbe Hüllkurve ohne Säuberung erreicht den subnormalen Bereich.
#[test]
fn denormal_ausklang() {
    let werte = werte_mit(&[
        ("lethe.sustain", 0.0),
        ("lethe.decaySeconds", 0.002),
        ("lethe.sawLevel", 0.0),
        ("lethe.subLevel", 0.0),
    ]);
    let mut z = GeraeteZustand::neu(LETHE, FS);
    z.anschlag(48, 127, &werte, 7, Metallquelle::OHNE);
    for n in 0..96_000 {
        let x = z.naechstes();
        let (h, _, _, _, vca, s) = z.lethe().unwrap().sicht();
        assert!(
            !x.is_subnormal()
                && !h.is_subnormal()
                && !vca.is_subnormal()
                && s.iter().all(|v| !v.is_subnormal()),
            "Frame {n}: subnormal"
        );
    }
    assert_eq!(
        z.lethe().unwrap().sicht().0,
        0.0,
        "die Hüllkurve steht auf null"
    );
    z.loslassen();
    let mut n = 0usize;
    while !z.ruht() {
        let _ = z.naechstes();
        n += 1;
        assert!(n < 48_000, "ruht nicht");
    }
    assert_eq!(z.naechstes().to_bits(), 0.0f32.to_bits());
    let c = toward_faktor(48_000.0, 0.002);
    let mut h = 1.0f64;
    let mut subnormal = false;
    for _ in 0..96_000 {
        h = toward(h, 0.0, c);
        subnormal |= h.is_subnormal();
    }
    assert!(
        subnormal,
        "die Kontrolle erreicht den subnormalen Bereich nicht"
    );
}

/// Die Vorlage „Rollen“ als Ereignisse bei 138 BPM, Bindungen und Akzente wie im Katalog; dazu die Frames der
/// Schrittanfänge.
fn rollen(takte: usize) -> (Vec<(usize, Ereignis)>, Vec<usize>) {
    let vorlage = GeraeteArt::MonoSynth
        .def()
        .vorlagen
        .iter()
        .find(|v| v.kennung == "lethe-rollen")
        .unwrap();
    let frame = |tick: u32| (f64::from(tick) * 60.0 * 48_000.0 / (138.0 * 960.0)).round() as usize;
    let mut roh: Vec<(usize, u8, Ereignis)> = Vec::new();
    let mut starts = Vec::new();
    let mut k = 0u32;
    for takt in 0..takte {
        for (i, t) in vorlage.toene.iter().enumerate() {
            let start = (takt * 16 + i) as u32 * 240;
            starts.push(frame(start));
            if t.ton == 0 {
                continue;
            }
            k += 1;
            let vel = if t.akzent { 127 } else { 100 };
            roh.push((frame(start), 1, Ereignis::An(t.ton, vel, k)));
            roh.push((frame(start + t.laenge_ticks), 0, Ereignis::Aus(k)));
        }
    }
    // Am selben Frame erst Aus, dann An (ORDER_STOP vor ORDER_START).
    roh.sort_by_key(|(f, ordnung, _)| (*f, *ordnung));
    (roh.into_iter().map(|(f, _, e)| (f, e)).collect(), starts)
}

/// Der Ausgang der Vorlage „Rollen“ (zwei Takte) mit den Werten eines Presets, ohne Spurpegel, und der Sequenzer danach.
fn lauf_rollen(werte: [f32; GERAET_PARAM_MAX]) -> (Vec<f32>, Sequenzer) {
    let (ereignisse, starts) = rollen(2);
    let mut seq = lethe_sequenzer(FS, werte);
    let aus = rendere(&mut seq, &ereignisse, starts[31] + 24_000, &[480]).aus;
    (aus, seq)
}

/// Nach höchstens 60 s Stille ist die Instanz frei, es bleibt kein Zustand stehen.
#[test]
fn die_lethepresets_klingen_und_klingen_aus() {
    let def = GeraeteArt::MonoSynth.def();
    assert!(def.presets.len() >= 10, "{} Presets", def.presets.len());
    for pr in def.presets {
        let (aus, mut seq) = lauf_rollen(pr.werte_fuer("synth").unwrap());
        assert!(
            aus.iter().all(|x| x.is_finite()),
            "{}: nicht endlich",
            pr.kennung
        );
        let spitze = aus.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let rms =
            (aus.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / aus.len() as f64).sqrt();
        let db = pr.pegel_db_fuer("synth").unwrap();
        let spitze_db = 20.0 * spitze.log10() + db;
        let rms_db = 20.0 * rms.log10() as f32 + db;
        println!(
            "PEGEL {:<16} Stimme {:7.2} dBFS, mit Pegel {spitze_db:6.2} dBFS Spitze, RMS {rms_db:6.2} dBFS",
            pr.kennung,
            20.0 * spitze.log10()
        );
        assert!(spitze_db < 0.0, "{}: {spitze_db:.2} dBFS", pr.kennung);
        assert!(rms_db > -40.0, "{}: RMS {rms_db:.2} dBFS", pr.kennung);
        assert!(db <= 0.0, "{}: Pegel {db} dB über 0", pr.kennung);
        let mut sekunden = 0usize;
        while seq.instanzstimmen.aktive_stimmen() > 0 && sekunden < 60 {
            let _ = rendere(&mut seq, &[], 48_000, &[480]);
            sekunden += 1;
        }
        assert_eq!(
            seq.instanzstimmen.aktive_stimmen(),
            0,
            "{}: klingt nach 60 s Stille noch",
            pr.kennung
        );
    }
}

/// Bindung bei Überlappung beginnt keinen neuen Anstieg, und die alte Kennung trifft nichts mehr; ein Neuanschlag
/// in den Ausklang übernimmt die klingende Instanz (eine Instanz, kein Ausklangplatz, Lethe zählt doppelt).
#[test]
fn bindung_und_uebernahme_im_pool() {
    let mut seq = lethe_sequenzer(FS, werte_mit(&[("lethe.glideSeconds", 0.05)]));
    let ereignisse = [
        (0, Ereignis::An(48, 100, 1)),
        (1_000, Ereignis::An(53, 100, 2)),
        (1_200, Ereignis::Aus(1)),
        (3_000, Ereignis::Aus(2)),
        (3_600, Ereignis::An(41, 100, 3)),
    ];
    let s = rendere(&mut seq, &ereignisse, 3_601, &[]);
    let steigt = |n: usize| s.sicht[n].is_some_and(|x| x.1 == 1);
    let anstiege: Vec<usize> = (0..s.sicht.len())
        .filter(|&n| steigt(n) && (n == 0 || !steigt(n - 1)))
        .collect();
    assert_eq!(anstiege, vec![0, 3_600], "Anstiege");
    let gate = |n: usize| s.sicht[n].is_some_and(|x| x.2);
    assert!(
        gate(1_199) && gate(1_200) && gate(2_999),
        "die Bindung hält das Gate"
    );
    assert!(!gate(3_000) && gate(3_600));
    let p = s.sicht[1_100].unwrap().3;
    assert!(p > 48.0 && p < 53.0, "gleitet zur Bindung: {p}");
    assert!(!seq.beende_instanz(id(1)), "die alte Kennung trifft nichts");
    assert_eq!(seq.instanzstimmen.aktive_stimmen(), 1, "eine Instanz");
    assert_eq!(seq.instanzstimmen.live_zahl(), 2, "kein Ausklangplatz");
}

/// Ein sofort wirkender Regler erreicht die laufende Instanz.
#[test]
fn ein_regler_wirkt_sofort_auf_die_laufende_instanz() {
    let lauf = |griff: bool| {
        let mut seq = lethe_sequenzer(FS, grund());
        let mut s = rendere(&mut seq, &[(0, Ereignis::An(45, 100, 1))], 1_000, &[]);
        if griff {
            let i = param_index(LETHE, "filter.baseHz").unwrap();
            seq.setze_geraet_param(SPUR, i, 2_000.0);
        }
        let t = rendere(&mut seq, &[], 1_000, &[]);
        s.aus.extend(t.aus);
        s.aus
    };
    let (ohne, mit_griff) = (lauf(false), lauf(true));
    assert_eq!(ohne[..1_000], mit_griff[..1_000]);
    assert_ne!(ohne[1_000..], mit_griff[1_000..], "der Griff wirkt nicht");
}

/// Acht ungebundene Töne auf einer Instanz (2400 Frames Gate, 1200 Frames Ausklang), Akzent 1, Filter tief, damit
/// der Ausgang glatt ist: Mit wechselndem Akzent bleibt der grösste Schritt je Sample bei dem des gleichmässig
/// akzentuierten Laufs. Kontrolle: Derselbe Wechsel mit sofort gesetztem Akzent springt mindestens dreimal so
/// weit.
#[test]
fn akzent_springt_nicht_beim_neuanschlag() {
    use super::lethe::Lethe;
    let werte = werte_mit(&[
        ("filter.baseHz", 120.0),
        ("filter.resonance", 0.0),
        ("lethe.envOctaves", 0.0),
        ("filter.keyTrack", 0.0),
        ("lethe.sustain", 1.0),
        ("lethe.releaseSeconds", 0.2),
        ("lethe.accent", 1.0),
    ]);
    let lauf = |anschlaege: [u8; 8], sofort: bool| -> f32 {
        let mut l = Lethe::neu(FS, 7);
        l.starte_mit(FS, &werte);
        let mut aus = Vec::with_capacity(8 * 3_600);
        for vel in anschlaege {
            l.anschlag(FS, 33, vel, &werte);
            if sofort {
                l.akzent_sofort();
            }
            for _ in 0..2_400 {
                aus.push(l.naechstes(FS));
            }
            l.loslassen();
            for _ in 0..1_200 {
                aus.push(l.naechstes(FS));
            }
        }
        assert!(aus.iter().all(|x| x.is_finite()), "nicht endlich");
        aus.windows(2)
            .fold(0.0f32, |m, p| m.max((p[1] - p[0]).abs()))
    };
    let wechsel: [u8; 8] = [100, 127, 100, 127, 100, 127, 100, 127];
    let gleich = lauf([127; 8], false);
    let neu = lauf(wechsel, false);
    let alt = lauf(wechsel, true);
    println!(
        "grösster Schritt je Sample gleich akzentuiert {gleich:.4}, wechselnd {neu:.4}, wechselnd sofort {alt:.4}"
    );
    assert!(
        neu <= 1.6 * gleich,
        "der Akzent springt: {neu} gegen {gleich}"
    );
    assert!(
        alt >= 3.0 * gleich,
        "die Kontrolle springt nicht: {alt} gegen {gleich}"
    );
}

#[test]
fn modulationstiefen_gleiten_beim_wechsel() {
    use super::lethe::Lethe;
    let mit = |tonfolge: f32, lfo_filter: f32, pwm: f32, rauschen: f32| {
        werte_mit(&[
            ("filter.keyTrack", tonfolge),
            ("lethe.lfoFilter", lfo_filter),
            ("lethe.pwmDepth", pwm),
            ("lethe.noiseLevel", rauschen),
            ("lethe.pulseLevel", 0.5),
        ])
    };
    let (vorher, nachher) = (mit(0.0, 0.0, 0.0, 0.0), mit(1.0, 2.0, 1.0, 0.3));
    let ziel = [1.0f32, 2.0, 1.0, 0.3];
    let c = toward_faktor(f64::from(FS), 0.005) as f32;
    let vier = |l: &Lethe| -> [f32; 4] {
        let g = l.geglaettet();
        [g[9], g[10], g[11], g[12]]
    };
    let mut l = Lethe::neu(FS, 7);
    l.starte_mit(FS, &vorher);
    l.anschlag(FS, 60, 100, &vorher);
    for _ in 0..480 {
        let _ = l.naechstes(FS);
    }
    let mut gegen = l;
    l.setze_werte(FS, &nachher);
    let mut bisher = vier(&l);
    assert_eq!(
        bisher, [0.0f32; 4],
        "vor dem nächsten Frame gilt der alte Wert"
    );
    for n in 0..4_800 {
        assert!(l.naechstes(FS).is_finite(), "Frame {n}");
        let jetzt = vier(&l);
        for ((z, a), j) in ziel.iter().zip(bisher).zip(jetzt) {
            let (weg, schritt) = ((z - a).abs(), (j - a).abs());
            assert!(
                schritt <= c * weg * 1.001 + 2e-6,
                "Frame {n}: Schritt {schritt} bei Restweg {weg}"
            );
        }
        bisher = jetzt;
    }
    // In f32 bleibt die Glättung höchstens ulp/(2c) vor dem Ziel stehen (vor 2,0 rund 1,5e-5), wie jeder geglättete Regler.
    for (b, z) in bisher.iter().zip(ziel) {
        assert!((b - z).abs() <= 1e-4, "nach 100 ms am Ziel: {b} statt {z}");
    }
    // Ohne Glättung steht der ganze Weg in einem Schritt da: das 1/c-fache (240-fache) des Erlaubten.
    gegen.starte_mit(FS, &nachher);
    assert_eq!(vier(&gegen), ziel, "die Kontrolle springt nicht");
}

/// Die Schranke, auf die es ankommt, ist das feste Feld.
#[test]
fn groesse_lethe() {
    use std::mem::size_of;
    let lethe = size_of::<super::lethe::Lethe>();
    let charon = size_of::<super::charon::Charon>();
    let geraet = size_of::<GeraeteZustand>();
    let ganz = size_of::<Klangzustand>();
    // Der Satz fährt als Box über den Ring und über den Müllring zurück (`Abfall::Geraetesatz`), nie im Callback frei.
    let satz = size_of::<GeraeteSatz>();
    println!(
        "Größe: Lethe {lethe} B, Charon {charon} B, GeraeteZustand {geraet} B, Klangzustand {ganz} B, GeraeteSatz {satz} B"
    );
    assert!(
        lethe <= 376,
        "Lethe {lethe} B über 376 B (Charon {charon} B)"
    );
    // Riss, Schwarm, Rückführung und Alter lassen das feste Feld auf höchstens 384 B je Spur wachsen.
    assert!(geraet <= 384 && ganz <= 384, "{geraet} / {ganz}");
    assert!(satz <= 4_096, "GeraeteSatz {satz} B");
}

/// Der Katalog führt Lethe: Front, eine Rolle mit Gate, 47 Regler, Vorlagennoten mit ihrer Notenart (die der
/// Trommeln bleiben `oneShot`), und jede gleitende Note der Vorlage hat einen Folgeton.
#[test]
fn der_katalog_fuehrt_lethe() {
    let k = katalog_json();
    let arten = k["geraetearten"].as_array().unwrap();
    let art = arten.iter().find(|a| a["art"] == "monosynth").unwrap();
    assert_eq!(art["anzeigename"], "Lethe");
    assert_eq!(art["front"], "lethe");
    assert_eq!(art["rollen"][0]["rolle"], "synth");
    assert_eq!(art["rollen"][0]["klangart"], "monoota");
    assert_eq!(art["rollen"][0]["spur"]["noteMode"], "gate");
    let noten = art["vorlagen"][0]["noten"].as_array().unwrap();
    assert_eq!(noten.len(), 12);
    assert!(noten.iter().all(|n| n["modus"] == "gate"));
    let kerberos = arten.iter().find(|a| a["art"] == "analogdrums").unwrap();
    assert!(
        kerberos["vorlagen"][0]["noten"]
            .as_array()
            .unwrap()
            .iter()
            .all(|n| n["modus"] == "oneShot")
    );
    let tafel = k["klangarten"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "monoota")
        .unwrap();
    assert_eq!(tafel["parameter"].as_array().unwrap().len(), 47);
    let vorlage = &GeraeteArt::MonoSynth.def().vorlagen[0];
    let gleitend = vorlage.noten();
    for n in gleitend
        .iter()
        .filter(|n| n.laenge_ticks == 240 + GLEITEN_UEBERLAPPUNG_TICKS)
    {
        assert!(
            gleitend.iter().any(|m| m.schritt == n.schritt + 1),
            "Schritt {} gleitet ins Leere",
            n.schritt
        );
    }
}

/// Eine Lethe-Stimme mit Tempo, wie der Sequenzer sie anschlägt.
fn im_takt(werte: &Werte, takt: Takt) -> GeraeteZustand {
    let mut z = GeraeteZustand::neu(LETHE, FS);
    let quelle = Metallquelle {
        takt,
        ..Metallquelle::OHNE
    };
    z.anschlag(48, 100, werte, 7, quelle);
    z
}

/// Die zuschaltbaren Regler auf ihrer Vorgabe ändern kein Bit, auch mit Tempo und Tempowechsel; und die Zeiten der
/// Filterhülle ändern nichts, solange der Filter der Lautstärke folgt.
#[test]
fn takt_und_filterhuelle_aus_ist_der_alte_klang() {
    let w = werte_mit(&[
        ("lethe.lfoFilter", 1.5),
        ("lethe.lfoWave", 2.0),
        ("lethe.envOctaves", 3.0),
    ]);
    let mut andere = w;
    for (k, v) in [
        ("lethe.filterAttackSeconds", 1.0),
        ("lethe.filterDecaySeconds", 3.0),
        ("lethe.filterSustain", 1.0),
        ("lethe.filterReleaseSeconds", 2.0),
    ] {
        andere[usize::from(param_index(LETHE, k).unwrap())] = v;
    }
    let mut a = im_takt(&w, Takt::OHNE);
    let mut b = im_takt(&andere, Takt::neu(137.0, f64::from(FS), 12_345));
    for n in 0..48_000 {
        if n == 20_000 {
            b.setze_tempo(Takt::neu(90.0, f64::from(FS), 0));
        }
        if n == 30_000 {
            a.loslassen();
            b.loslassen();
        }
        assert_eq!(
            a.naechstes().to_bits(),
            b.naechstes().to_bits(),
            "Frame {n}"
        );
    }
}

/// Der LFO im Takt: eine Viertel bei 120 BPM ist nach 24 000 Frames genau einmal herum, nach 256 Takten steht er auf
/// einem Tausendstel genau; ein halb so schnelles Tempo läuft halb so schnell.
#[test]
fn der_lfo_haengt_am_takt() {
    let takt = Takt::neu(120.0, f64::from(FS), 0);
    let w = werte_mit(&[
        ("lethe.lfoSync", 8.0),
        ("lethe.lfoRestart", 1.0),
        ("lethe.sustain", 1.0),
    ]);
    let mut z = im_takt(&w, takt);
    let phase = |z: &GeraeteZustand| z.lethe().unwrap().lfo_und_filterhuelle().0;
    assert_eq!(phase(&z), 0.0);
    for _ in 0..6_000 {
        let _ = z.naechstes();
    }
    assert!((phase(&z) - 0.25).abs() < 1e-4, "{}", phase(&z));
    z.setze_tempo(Takt::neu(60.0, f64::from(FS), 0));
    for _ in 0..12_000 {
        let _ = z.naechstes();
    }
    assert!((phase(&z) - 0.5).abs() < 1e-4, "{}", phase(&z));
    // Vier Takte je Periode: Der kleine Schritt darf in 64 Takten nicht auswandern.
    let lang = werte_mit(&[
        ("lethe.lfoSync", 1.0),
        ("lethe.lfoRestart", 1.0),
        ("lethe.sustain", 1.0),
    ]);
    let mut z = im_takt(&lang, takt);
    for _ in 0..(65 * 96_000) {
        let _ = z.naechstes();
    }
    assert!((phase(&z) - 0.25).abs() < 1e-3, "{}", phase(&z));
}

#[test]
fn der_lfo_beginnt_wo_er_soll() {
    let fs = f64::from(FS);
    let phase = |z: &GeraeteZustand| z.lethe().unwrap().lfo_und_filterhuelle().0;
    let quelle = |seit: u64| Metallquelle {
        takt: Takt::neu(120.0, fs, seit),
        ..Metallquelle::OHNE
    };
    for (start, soll) in [(2.0, Some(0.5f32)), (1.0, Some(0.0)), (0.0, None)] {
        let w = werte_mit(&[("lethe.lfoSync", 3.0), ("lethe.lfoRestart", start)]);
        let mut z = GeraeteZustand::neu(LETHE, FS);
        z.anschlag(48, 100, &w, 7, quelle(0));
        for _ in 0..9_600 {
            let _ = z.naechstes();
        }
        let vorher = phase(&z);
        assert!(vorher > 0.05);
        z.anschlag(50, 100, &w, 7, quelle(96_000 * 3 + 48_000));
        let ist = phase(&z);
        match soll {
            Some(s) => assert!((ist - s).abs() < 1e-5, "Start {start}: {ist}"),
            None => assert_eq!(ist, vorher),
        }
    }
}

/// Der größte Ausschlag des LFO in jeder von `perioden` Perioden zu `frames` Frames, gelesen aus den Innenwerten.
fn ausschlaege(z: &mut GeraeteZustand, frames: f64, perioden: usize) -> Vec<f32> {
    let mut spitzen = vec![0.0f32; perioden];
    for n in 0..(frames * perioden as f64) as usize {
        let k = ((n as f64 / frames) as usize).min(perioden - 1);
        spitzen[k] = spitzen[k].max(z.lethe().unwrap().innen(FS).lfo.abs());
        let _ = z.naechstes();
    }
    spitzen
}

/// Ein LFO in Sechzehnteln, der mit der Note beginnt und um `n` nachfedert; der Ton steht.
fn federnd(n: f32) -> Werte {
    werte_mit(&[
        ("lethe.lfoSync", 13.0),
        ("lethe.lfoRestart", 1.0),
        ("lethe.lfoFilter", 1.0),
        ("lethe.sustain", 1.0),
        ("lethe.lfoDamping", n),
    ])
}

/// Nachfedern: Nach jeder Periode des LFO bleibt der Teil `1 − n` des Ausschlags, bei jedem Tempo; auf der Vorgabe
/// schwingt er nach acht Perioden noch voll.
#[test]
fn nachfedern_laesst_den_lfo_ausklingen() {
    for bpm in [90.0, 142.0, 180.0] {
        let frames = 240.0 * f64::from(FS) / bpm / 16.0;
        let takt = Takt::neu(bpm, f64::from(FS), 0);
        let feder = ausschlaege(&mut im_takt(&federnd(0.5), takt), frames, 6);
        for p in feder.windows(2) {
            assert!((p[1] / p[0] - 0.5).abs() < 0.005, "{bpm} BPM: {feder:?}");
        }
        let gleich = ausschlaege(&mut im_takt(&federnd(0.0), takt), frames, 8);
        assert!(
            gleich.iter().all(|x| (x - 1.0).abs() < 0.003),
            "{bpm} BPM ohne Nachfedern: {gleich:?}"
        );
    }
}

/// Ein Anschlag spannt das Gummi neu, eine Bindung lässt es weiter ausschwingen.
#[test]
fn ein_anschlag_spannt_die_feder_neu() {
    let w = federnd(0.5);
    let takt = Takt::neu(120.0, f64::from(FS), 0);
    let quelle = || Metallquelle {
        takt,
        ..Metallquelle::OHNE
    };
    let mut z = im_takt(&w, takt);
    // Bei 120 BPM ist ein Sechzehntel 6000 Frames lang.
    let anfang = ausschlaege(&mut z, 6_000.0, 3);
    z.binde(55, 100, &w, 7, quelle());
    let gebunden = ausschlaege(&mut z, 6_000.0, 1)[0];
    assert!(
        (gebunden / anfang[2] - 0.5).abs() < 0.005,
        "{gebunden} nach {anfang:?}"
    );
    z.anschlag(48, 100, &w, 7, quelle());
    let neu = ausschlaege(&mut z, 6_000.0, 1)[0];
    assert!(
        (neu / anfang[0] - 1.0).abs() < 0.005,
        "{neu} statt {}",
        anfang[0]
    );
}

/// Startphase bei jeder Note: Acht gleiche Sechzehntel mit langem Ausklang klingen ab 10 ms nach dem Anschlag Bit für Bit
/// gleich, denn jede beginnt in Ruhe mit fester Phase. Kontrolle: Dieselbe Phase „nach Stille“ greift bei rollenden Noten
/// nie, keine zwei klingen gleich.
#[test]
fn startphase_bei_jeder_note_macht_rollende_noten_gleich() {
    // Ein Sechzehntel bei 142 BPM.
    let schlag = 5_070usize;
    let ereignisse: Vec<(usize, Ereignis)> = (0..8u32)
        .flat_map(|k| {
            let ab = k as usize * schlag;
            [
                (ab, Ereignis::An(29, 100, k + 1)),
                (ab + 4_000, Ereignis::Aus(k + 1)),
            ]
        })
        .collect();
    let lauf = |stufe: f32| {
        let w = werte_mit(&[
            ("lethe.phaseMode", stufe),
            ("lethe.releaseSeconds", 0.1),
            ("lethe.noiseLevel", 0.0),
        ]);
        let mut seq = lethe_sequenzer(FS, w);
        rendere(&mut seq, &ereignisse, 8 * schlag, &[]).aus
    };
    let anders = |aus: &[f32]| {
        (1..8usize)
            .filter(|k| (480..schlag).any(|n| aus[k * schlag + n].to_bits() != aus[n].to_bits()))
            .count()
    };
    for stufe in [5.0, 6.0, 7.0, 8.0] {
        let fest = lauf(stufe);
        assert!(fest.iter().any(|x| x.abs() > 0.01), "Stufe {stufe} klingt");
        assert_eq!(anders(&fest), 0, "Stufe {stufe}");
    }
    assert_eq!(anders(&lauf(1.0)), 7, "nach Stille");
}

/// Gebunden bleibt gebunden, auch mit Startphase bei jeder Note: Überlappende Noten gleiten auf einer Instanz weiter, und
/// wer immer gleitet, behält sie auch über die Lücke. Sonst beginnt die neue Note auf ihrer Tonhöhe.
#[test]
fn startphase_bei_jeder_note_laesst_bindung_und_gleiten() {
    let gebunden = [
        (0, Ereignis::An(41, 100, 1)),
        (2_000, Ereignis::An(46, 100, 2)),
        (2_100, Ereignis::Aus(1)),
    ];
    let getrennt = [
        (0, Ereignis::An(41, 100, 1)),
        (1_900, Ereignis::Aus(1)),
        (2_000, Ereignis::An(46, 100, 2)),
    ];
    // Die Tonhöhe 200 Frames nach der zweiten Note, bei 100 ms Gleitzeit.
    let ton = |ereignisse: &[(usize, Ereignis)], gleitart: f32| {
        let w = werte_mit(&[
            ("lethe.phaseMode", 5.0),
            ("lethe.releaseSeconds", 0.2),
            ("lethe.glideSeconds", 0.1),
            ("lethe.glideMode", gleitart),
        ]);
        let mut seq = lethe_sequenzer(FS, w);
        let s = rendere(&mut seq, ereignisse, 2_201, &[]);
        s.sicht[2_200].unwrap().3
    };
    let gleitet = |p: f32| p > 41.0 && p < 43.0;
    assert!(gleitet(ton(&gebunden, 1.0)), "gebunden");
    assert!(gleitet(ton(&getrennt, 2.0)), "gleitet immer");
    assert_eq!(ton(&getrennt, 1.0), 46.0, "getrennt");
}

/// Im Raster weicht die klingende Instanz der neuen Note nur mit Startphase bei jeder Note; sonst übernimmt sie.
#[test]
fn startphase_bei_jeder_note_loest_im_raster_ab() {
    for (stufe, neu) in [
        (0.0, false),
        (1.0, false),
        (4.0, false),
        (5.0, true),
        (8.0, true),
    ] {
        let z = im_takt(&werte_mit(&[("lethe.phaseMode", stufe)]), Takt::OHNE);
        assert_eq!((z.loest_ab(), z.uebernimmt()), (neu, !neu), "Stufe {stufe}");
    }
}

/// Die eigene Filterhülle: Bei stehender Lautstärke (Halten 1) fällt sie mit ihrer eigenen Zeit auf ihren Haltewert,
/// bei der Bindung läuft sie weiter, nach dem Loslassen geht sie auf null, und der Ton wird dabei dunkler.
#[test]
fn die_filterhuelle_laeuft_fuer_sich() {
    let w = werte_mit(&[
        ("lethe.sustain", 1.0),
        ("lethe.releaseSeconds", 2.0),
        ("filter.baseHz", 200.0),
        ("lethe.envOctaves", 5.0),
        ("lethe.filterEnvMode", 1.0),
        ("lethe.filterAttackSeconds", 0.01),
        ("lethe.filterDecaySeconds", 0.1),
        ("lethe.filterSustain", 0.25),
        ("lethe.filterReleaseSeconds", 0.02),
    ]);
    let mut z = im_takt(&w, Takt::OHNE);
    let fh = |z: &GeraeteZustand| z.lethe().unwrap().lfo_und_filterhuelle().1;
    let lauf = |z: &mut GeraeteZustand, n: usize| -> f64 {
        let v: Vec<f64> = (0..n).map(|_| f64::from(z.naechstes())).collect();
        let d: f64 = v.windows(2).map(|p| (p[1] - p[0]).powi(2)).sum();
        d / v.iter().map(|x| x * x).sum::<f64>().max(1e-30)
    };
    let hell = lauf(&mut z, 1_440);
    assert!(fh(&z) > 0.8, "Anstieg: {}", fh(&z));
    // 10 ms Anstieg, dann fünf Zeitkonstanten Abfall.
    lauf(&mut z, 24_000);
    assert!((fh(&z) - 0.25).abs() < 0.01, "Halten: {}", fh(&z));
    let dunkel = lauf(&mut z, 4_800);
    assert!(hell > 3.0 * dunkel, "{hell} gegen {dunkel}");
    z.binde(55, 100, &w, 7, Metallquelle::OHNE);
    assert!((fh(&z) - 0.25).abs() < 0.01, "Bindung: {}", fh(&z));
    z.loslassen();
    lauf(&mut z, 24_000);
    assert_eq!(fh(&z), 0.0);
    assert!(!z.ruht(), "die Lautstärke klingt noch");
}

#[test]
fn die_clubbaesse_bleiben_in_der_hoehe_da() {
    let laut = |werte: &Werte, note: u8| -> f64 {
        let mut z = GeraeteZustand::neu(LETHE, FS);
        let mut leitung = vec![0.0f32; 1_024];
        z.anschlag(note, 100, werte, 1, Metallquelle::OHNE);
        let mut m = crate::analyze::lautheit::Lautheitsmesser::neu(48_000, 0);
        for n in 0..24_000usize {
            let x = z.naechstes_mit(&mut leitung);
            m.schritt(x, x);
            if (n + 1).is_multiple_of(480) {
                z.saeubere();
            }
        }
        m.fertig().momentan_max_lufs.expect("hörbar")
    };
    let platz = |k| usize::from(param_index(LETHE, k).unwrap());
    // Nachgerechnet gewinnt Note 60 beim „Club-Roller“ 5,2 dB, bei „Rund“ 1,5 dB.
    for (kennung, basis_alt, gewinn) in [
        ("lethe-club-rollend", 90.0f32, 3.0),
        ("lethe-club-rund", 160.0, 0.8),
    ] {
        let neu = preset(GeraeteArt::MonoSynth, kennung)
            .expect(kennung)
            .werte_fuer("synth")
            .unwrap();
        let mut alt = neu;
        alt[platz("filter.baseHz")] = basis_alt;
        alt[platz("filter.keyTrack")] = 0.0;
        let [n36, n48, n60] = [36, 48, 60].map(|n| laut(&neu, n));
        let [a36, a48, a60] = [36, 48, 60].map(|n| laut(&alt, n));
        println!(
            "{kennung}: 36/48/60 {n36:.1}/{n48:.1}/{n60:.1} LUFS, vorher {a36:.1}/{a48:.1}/{a60:.1}"
        );
        assert!(
            (n36 - a36).abs() < 0.1,
            "{kennung}: der Grundton {n36} {a36}"
        );
        assert!((n36 - n60).abs() <= 3.0, "{kennung}: Note 60 {n60}");
        assert!(n60 > a60 + gewinn, "{kennung}: Kontrolle {n60} {a60}");
    }
}
