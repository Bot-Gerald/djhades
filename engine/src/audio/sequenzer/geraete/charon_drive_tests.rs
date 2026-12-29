//! Prüfvektoren des Charon-Drive. Alles im Speicher, keine Hördatei.

use super::bausteine::toward_faktor;
use super::charon_drive::{
    BIAS, DB_MAX, Drive, LATENZ_FRAMES, PLATZ, WEICHE, ausgleich, kennlinie, kern, tanh_r,
};
use core::f64::consts::PI;

const FS: f32 = 48_000.0;

/// Der 5-ms-Glätter, den Charon dem Drive bei 48 kHz übergibt.
fn glatt() -> f32 {
    toward_faktor(f64::from(FS), 0.005) as f32
}

/// Ein Sinus mit `hz` und Spitze `spitze` über `n` Frames.
fn sinus(hz: f64, spitze: f64, n: usize) -> Vec<f32> {
    let fs = f64::from(FS);
    (0..n)
        .map(|i| (spitze * (2.0 * PI * hz * i as f64 / fs).sin()) as f32)
        .collect()
}

/// Die grösste Änderung von Frame zu Frame in `x[von..bis]`.
fn stufe(x: &[f32], von: usize, bis: usize) -> f32 {
    x[von..bis]
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0f32, f32::max)
}

/// Betrag einer DFT-Linie bei `hz` (kohärent: ganze Zahl von Perioden im Fenster).
fn linie(x: &[f32], hz: f64, fs: f64) -> f64 {
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (n, v) in x.iter().enumerate() {
        let w = 2.0 * PI * hz * n as f64 / fs;
        re += f64::from(*v) * w.cos();
        im -= f64::from(*v) * w.sin();
    }
    (re * re + im * im).sqrt() * 2.0 / x.len() as f64
}

fn effektiv(x: &[f32]) -> f64 {
    let mittel = x.iter().map(|v| f64::from(*v)).sum::<f64>() / x.len() as f64;
    (x.iter()
        .map(|v| (f64::from(*v) - mittel).powi(2))
        .sum::<f64>()
        / x.len() as f64)
        .sqrt()
}

/// Die Näherung von `tanh`: Fehler unter 1e-4, ungerade, monoton, begrenzt auf ±1.
#[test]
fn tanh_naeherung_ist_genau_und_monoton() {
    let mut vorher = -1.0f32;
    let mut fehler = 0.0f64;
    for i in -8_000..=8_000 {
        let x = i as f32 * 0.001;
        let y = tanh_r(x);
        fehler = fehler.max((f64::from(y) - f64::from(x).tanh()).abs());
        assert!(y >= vorher, "nicht monoton bei {x}");
        assert!(y.abs() <= 1.0, "über eins bei {x}");
        assert_eq!(tanh_r(-x), -y, "nicht ungerade bei {x}");
        vorher = y;
    }
    println!("tanh-Näherung: grösster Fehler {fehler:.3e}");
    assert!(fehler < 1e-4, "{fehler}");
    // Die asymmetrische Kennlinie geht durch null, ihre Grenzen sind ungleich.
    assert_eq!(kennlinie(2, 0.0), 0.0);
    assert!(kennlinie(2, 40.0) < 0.75 && kennlinie(2, -40.0) < -1.25);
    assert_eq!(kennlinie(1, 3.0), 1.0);
    assert!((tanh_r(BIAS) - 0.291_312_6).abs() < 1e-4);
}

/// Kohärenter 9-kHz-Sinus, Spitze 0,5, +12 dB, symmetrisches tanh. Nach dem
/// Einschwingen 48 000 Frames: Die 3-kHz-Linie (die gefaltete fünfte Harmonische)
/// liegt bei 4× mindestens 20 dB tiefer unter dem Grundton als bei 1×.
#[test]
fn aliasing_vierfach_gegen_einfach() {
    let fs = f64::from(FS);
    let (einschwingen, n) = (4_800usize, 48_000usize);
    let d = 10f32.powf(12.0 / 20.0);
    let mut z = [0.0f32; PLATZ];
    let mut pos = [0u8; 2];
    let mut vier = Vec::with_capacity(n);
    let mut eins = Vec::with_capacity(n);
    for i in 0..einschwingen + n {
        let x = (0.5 * (2.0 * PI * 9_000.0 * i as f64 / fs).sin()) as f32;
        let a = kern(&mut z, &mut pos, x, 0, d);
        let b = kennlinie(0, d * x);
        if i >= einschwingen {
            vier.push(a);
            eins.push(b);
        }
    }
    let verhaeltnis = |s: &[f32]| 20.0 * (linie(s, 3_000.0, fs) / linie(s, 9_000.0, fs)).log10();
    let (v1, v4) = (verhaeltnis(&eins), verhaeltnis(&vier));
    println!("3 kHz zu 9 kHz bei 1× {v1:.1} dB, bei 4× {v4:.1} dB");
    // Kontrolle: Bei 1× ist die Faltung da (sonst misst der Test nichts).
    assert!(v1 > -80.0, "1× ohne Faltung: {v1}");
    assert!(v4 <= v1 - 20.0, "4× {v4:.1} dB gegen 1× {v1:.1} dB");
}

/// Die Latenz ist fest: Hart und mit `d = 1` ist der Kern im Bereich |x| < 1 linear und
/// nur die FIR-Kette. Ein 1-kHz-Sinus kommt genau 16 Frames später wieder heraus;
/// einen Frame daneben passt er nicht.
#[test]
fn latenz_ist_sechzehn_frames() {
    let fs = f64::from(FS);
    let ein: Vec<f32> = (0..4_800)
        .map(|i| (0.4 * (2.0 * PI * 1_000.0 * i as f64 / fs).sin()) as f32)
        .collect();
    let mut z = [0.0f32; PLATZ];
    let mut pos = [0u8; 2];
    let aus: Vec<f32> = ein
        .iter()
        .map(|x| kern(&mut z, &mut pos, *x, 1, 1.0))
        .collect();
    let abweichung = |versatz: usize| {
        (1_000..4_800)
            .map(|i| (aus[i] - ein[i - versatz]).abs())
            .fold(0.0f32, f32::max)
    };
    let (genau, daneben) = (abweichung(LATENZ_FRAMES), abweichung(LATENZ_FRAMES - 1));
    println!("Latenz: bei 16 Frames {genau:.2e}, bei 15 Frames {daneben:.2e}");
    assert!(genau < 2e-3, "{genau}");
    assert!(daneben > 3e-2, "{daneben}");
}

/// Ein Sinus mit Spitze 0,5 und 220 Hz durch den ganzen Weg (Ton 16 kHz): Sein
/// Effektivwert bleibt je Kennlinie bei 6, 18 und 36 dB Drive innerhalb ±1,5 dB des
/// Eingangs. Ohne Ausgleich wäre er bei 36 dB um mehr als 8 dB lauter.
#[test]
fn pegelausgleich_haelt_den_effektivwert() {
    let fs = f64::from(FS);
    let ein: Vec<f32> = (0..14_400)
        .map(|i| (0.5 * (2.0 * PI * 220.0 * i as f64 / fs).sin()) as f32)
        .collect();
    let bezug = effektiv(&ein[4_800..]);
    for art in 0..3u8 {
        for db in [6.0f32, 18.0, 36.0] {
            let mut dr = Drive::neu();
            dr.setze(db, f32::from(art), 16_000.0);
            dr.starte();
            let mut leitung = vec![0.0f32; PLATZ];
            let aus: Vec<f32> = ein
                .iter()
                .map(|x| dr.schritt(*x, false, FS, 0.05, &mut leitung))
                .collect();
            let stufe = 20.0 * (effektiv(&aus[4_800..]) / bezug).log10();
            println!("Pegelausgleich Kennlinie {art} bei {db} dB: {stufe:+.2} dB");
            assert!(
                stufe.abs() < 1.5,
                "Kennlinie {art}, {db} dB: {stufe:+.2} dB"
            );
        }
        // Kontrolle: Der Ausgleich ist bei 36 dB eine Absenkung um mehr als 8 dB.
        assert!(20.0 * ausgleich(art, DB_MAX).log10() < -8.0);
    }
}

/// Die Ausgleichstafel ist nachgerechnet: dieselbe Rechnung wie ihre Herleitung
/// (Sinus 0,5, Effektivwert ohne Gleichanteil) trifft die Tafel auf 0,5 %.
#[test]
fn ausgleich_ist_nachgerechnet() {
    let n = 8_192;
    let sinus: Vec<f32> = (0..n)
        .map(|i| (0.5 * (2.0 * PI * i as f64 / n as f64).sin()) as f32)
        .collect();
    let bezug = effektiv(&sinus);
    for art in 0..3u8 {
        for db in [0.0f32, 7.0, 12.0, 24.0, 36.0] {
            let d = 10f32.powf(db / 20.0);
            let geformt: Vec<f32> = sinus.iter().map(|x| kennlinie(art, d * x)).collect();
            let soll = bezug / effektiv(&geformt);
            let ist = f64::from(ausgleich(art, db));
            assert!(
                (ist / soll - 1.0).abs() < 5e-3,
                "Kennlinie {art}, {db} dB: Tafel {ist}, gerechnet {soll}"
            );
        }
    }
}

/// Wechselt die Kennlinie an einer klingenden Instanz (Neuanschlag bei V ≈ 1), blendet der Weg alte und neue
/// Kennlinie bei 4·Fs über 5 ms, statt zu springen. Eingang ist ein Gleichwert im Plateau beider Kennlinien (0,3
/// bei 24 dB: asymmetrisch 0,71, weich 1,0), damit nur der Wechsel selbst eine Stufe machen kann. Kontrolle am
/// Kern: Hart umgeschaltet springt derselbe Wechsel um mehr als das Zehnfache.
#[test]
fn kennlinienwechsel_im_ton_blendet() {
    let (n, wechsel, x) = (9_600usize, 4_800usize, 0.3f32);
    let d = 10f32.powf(24.0 / 20.0);
    let mut z = [0.0f32; PLATZ];
    let mut pos = [0u8; 2];
    let hart: Vec<f32> = (0..n)
        .map(|i| kern(&mut z, &mut pos, x, if i < wechsel { 2 } else { 0 }, d))
        .collect();
    let hart_stufe = stufe(&hart, wechsel - 1, wechsel + 64);
    let lauf = |mit_wechsel: bool| -> Vec<f32> {
        let mut dr = Drive::neu();
        dr.setze(24.0, 2.0, 16_000.0);
        dr.starte();
        let mut leitung = vec![0.0f32; PLATZ];
        (0..n)
            .map(|i| {
                if mit_wechsel && i == wechsel {
                    dr.setze(24.0, 0.0, 16_000.0);
                    dr.anschlag();
                }
                dr.schritt(x, false, FS, glatt(), &mut leitung)
            })
            .collect()
    };
    let (mit, ohne) = (lauf(true), lauf(false));
    let weich_stufe = stufe(&mit, wechsel - 1, wechsel + 960);
    let abstand = mit
        .iter()
        .zip(&ohne)
        .skip(wechsel)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    println!(
        "Kennlinienwechsel: Stufe hart {hart_stufe:.4}, mit Blende {weich_stufe:.5}, Abstand {abstand:.4}"
    );
    assert!(
        hart_stufe > 2e-2,
        "Kontrolle: hart ohne Stufe ({hart_stufe})"
    );
    assert!(abstand > 1e-2, "der Wechsel wirkt nicht ({abstand})");
    assert!(
        weich_stufe * 10.0 < hart_stufe * ausgleich(0, 24.0),
        "Stufe {weich_stufe} gegen hart {hart_stufe}"
    );
}

/// Ein- und Ausschalten mitten im Ton blendet über 5 ms zwischen dem direkten Wert und dem um 16 Frames verzögerten
/// Weg. Bei Fs/32 (1,5 kHz) sind beide gegenphasig, der Effektivwert über zwei Perioden bricht kurz ein (um 11 dB bei
/// 18 dB Drive). Der Test hält die Grenze fest: Der Einbruch ist tiefer als 6 dB und nach höchstens 7 ms vorbei; bei
/// Fs/64 (90°) ist er flacher.
#[test]
fn ein_aus_mitten_im_ton_kammfilter_bleibt_kurz() {
    let fenster = 64usize;
    let messen = |hz: f64| -> (f64, usize) {
        let ein = sinus(hz, 0.5, 14_400);
        let mut dr = Drive::neu();
        dr.setze(0.0, 0.0, 16_000.0);
        let mut leitung = vec![0.0f32; PLATZ];
        let aus: Vec<f32> = ein
            .iter()
            .enumerate()
            .map(|(i, x)| {
                if i == 4_800 {
                    dr.setze(18.0, 0.0, 16_000.0);
                }
                dr.schritt(*x, false, FS, glatt(), &mut leitung)
            })
            .collect();
        let rms = |von: usize| effektiv(&aus[von..von + fenster]);
        let bezug = rms(4_800 - fenster);
        let (mut tiefst, mut dauer) = (0.0f64, 0usize);
        for von in 4_800 - fenster..9_600 {
            let r = 20.0 * (rms(von) / bezug).log10();
            tiefst = tiefst.min(r);
            if r < -3.0 {
                dauer += 1;
            }
        }
        (tiefst, dauer)
    };
    let (kamm, dauer) = messen(1_500.0);
    let (flach, _) = messen(750.0);
    println!(
        "Ein/Aus mitten im Ton: 1,5 kHz {kamm:.1} dB, {dauer} Fensterlagen unter -3 dB; 750 Hz {flach:.1} dB"
    );
    assert!(kamm < -6.0, "der Kammfilter fehlt ({kamm:.1} dB)");
    assert!(dauer <= 336, "der Einbruch dauert {dauer} Frames");
    assert!(
        flach > kamm + 3.0,
        "Kontrolle: 750 Hz {flach:.1} dB gegen {kamm:.1} dB"
    );
}

/// Ein 3-kHz-Sinus (Spitze 0,5) behält bei 0,1 dB Drive und Ton 6 kHz (Vorgabe) seinen Pegel auf 0,3 dB, die dritte
/// Harmonische bleibt unter −50 dB. Kontrolle: ab 3 dB wirkt der Ton (bei 6 dB rund −1,9 dB).
#[test]
fn drive_waechst_stetig_aus_der_nullstellung() {
    let fs = f64::from(FS);
    let ein = sinus(3_000.0, 0.5, 14_400);
    let bezug = effektiv(&ein[4_800..]);
    let lauf = |db: f32| -> Vec<f32> {
        let mut dr = Drive::neu();
        dr.setze(db, 0.0, 6_000.0);
        dr.starte();
        let mut leitung = vec![0.0f32; PLATZ];
        ein.iter()
            .map(|x| dr.schritt(*x, false, FS, glatt(), &mut leitung))
            .collect()
    };
    let leise = lauf(0.1);
    let stufe_leise = 20.0 * (effektiv(&leise[4_800..]) / bezug).log10();
    let h3 =
        20.0 * (linie(&leise[4_800..], 9_000.0, fs) / linie(&leise[4_800..], 3_000.0, fs)).log10();
    let voll = lauf(6.0);
    let stufe_voll = 20.0 * (effektiv(&voll[4_800..]) / bezug).log10();
    println!(
        "Aus der Nullstellung: 0,1 dB {stufe_leise:+.2} dB, H3 {h3:.1} dB; 6 dB {stufe_voll:+.2} dB"
    );
    assert!(stufe_leise.abs() < 0.3, "0,1 dB: {stufe_leise:+.2} dB");
    assert!(h3 < -50.0, "0,1 dB: H3 {h3:.1} dB");
    assert!(stufe_voll < -1.0, "Kontrolle 6 dB: {stufe_voll:+.2} dB");
}

/// Der Pegelausgleich ist auf einen Sinus mit Spitze 0,5 geeicht und gilt nur dort. Bei 36 dB wirkt der Weg als
/// Begrenzer: Leisere Eingänge kommen lauter heraus, lautere leiser (bei 220 Hz: Spitze 0,25 +5,9 dB, 0,9 −5,1 dB).
/// Der Test hält diese Reichweite fest; eine Säge mit Spitze 0,5 liegt innerhalb ±3 dB.
#[test]
fn pegelausgleich_gilt_am_bezugspegel() {
    let fs = f64::from(FS);
    let stufe_von = |ein: &[f32]| -> f64 {
        let mut dr = Drive::neu();
        dr.setze(36.0, 0.0, 16_000.0);
        dr.starte();
        let mut leitung = vec![0.0f32; PLATZ];
        let aus: Vec<f32> = ein
            .iter()
            .map(|x| dr.schritt(*x, false, FS, 0.05, &mut leitung))
            .collect();
        20.0 * (effektiv(&aus[4_800..]) / effektiv(&ein[4_800..])).log10()
    };
    let leise = stufe_von(&sinus(220.0, 0.25, 14_400));
    let bezug = stufe_von(&sinus(220.0, 0.5, 14_400));
    let laut = stufe_von(&sinus(220.0, 0.9, 14_400));
    let saege: Vec<f32> = (0..14_400)
        .map(|i| {
            let u = (220.0 * i as f64 / fs).fract();
            (0.5 * (2.0 * u - 1.0)) as f32
        })
        .collect();
    let saege_stufe = stufe_von(&saege);
    println!(
        "Ausgleich bei 36 dB: Spitze 0,25 {leise:+.1} dB, 0,5 {bezug:+.1} dB, 0,9 {laut:+.1} dB, Säge {saege_stufe:+.1} dB"
    );
    assert!(bezug.abs() < 1.5, "Bezugspegel {bezug:+.2} dB");
    assert!(
        leise > 3.0 && laut < -3.0,
        "kein Begrenzer: {leise:+.1} / {laut:+.1} dB"
    );
    assert!(saege_stufe.abs() < 3.0, "Säge {saege_stufe:+.1} dB");
}

/// Der Ausgleich steht auf seinem Ziel (nur `z[DB]` gleitet über 5 ms). Kontrolle: Der Sprung wirkt (die Welle
/// ändert sich um mehr als 1e-2).
#[test]
fn drive_sprung_pumpt_nicht() {
    let (n, sprung, fenster) = (19_200usize, 4_800usize, 218usize);
    let ein = sinus(220.0, 0.5, n);
    let lauf = |springt: bool| -> Vec<f32> {
        let mut dr = Drive::neu();
        dr.setze(3.0, 0.0, 16_000.0);
        dr.starte();
        let mut leitung = vec![0.0f32; PLATZ];
        ein.iter()
            .enumerate()
            .map(|(i, x)| {
                if springt && i == sprung {
                    dr.setze(36.0, 0.0, 16_000.0);
                }
                dr.schritt(*x, false, FS, glatt(), &mut leitung)
            })
            .collect()
    };
    let (mit, ohne) = (lauf(true), lauf(false));
    let ende = effektiv(&mit[n - 4 * fenster..]);
    let spitze = (sprung..n - fenster)
        .step_by(16)
        .map(|von| effektiv(&mit[von..von + fenster]))
        .fold(0.0f64, f64::max);
    let ueber = 20.0 * (spitze / ende).log10();
    let abstand = mit
        .iter()
        .zip(&ohne)
        .skip(sprung)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    println!(
        "Drive-Sprung 3 -> 36 dB: höchstens {ueber:+.2} dB über dem Endpegel, Abstand {abstand:.4}"
    );
    assert!(
        abstand > 1e-2,
        "Kontrolle: der Sprung wirkt nicht ({abstand})"
    );
    assert!(ueber < 1.0, "der Ausgleich pumpt: {ueber:+.2} dB");
}

/// Ohne Weiche steht ihr Speicher auf null. Der Weg ohne Weiche liest ihn nicht: Sein Ausgang bleibt Bit für Bit, ob
/// der Speicher null ist oder nicht (Thanatos und der Kern `hades`).
#[test]
fn die_weiche_beginnt_nach_einem_kernwechsel_leer() {
    let ein = sinus(55.0, 0.5, 2_400);
    let mut dr = Drive::neu();
    dr.setze(12.0, 0.0, 16_000.0);
    dr.starte();
    let mut leitung = vec![0.0f32; PLATZ];
    for x in &ein[..960] {
        let _ = dr.schritt_mit(*x, false, FS, glatt(), &mut leitung, true);
    }
    let gespeichert = leitung[WEICHE];
    assert!(gespeichert != 0.0, "die Weiche hat nichts gespeichert");
    // Kontrolle: Der Weg ohne Weiche gibt dasselbe, ob ihr Speicher voll ist oder leer.
    let (mut voll, mut leer) = (dr, dr);
    let (mut l_voll, mut l_leer) = (leitung.clone(), leitung.clone());
    l_leer[WEICHE] = 0.0;
    for x in &ein[960..1_440] {
        let a = voll.schritt_mit(*x, false, FS, glatt(), &mut l_voll, false);
        let b = leer.schritt_mit(*x, false, FS, glatt(), &mut l_leer, false);
        assert_eq!(
            a.to_bits(),
            b.to_bits(),
            "der Weg ohne Weiche liest ihren Speicher"
        );
    }
    println!(
        "Speicher der Weiche vor dem Wechsel {gespeichert:e}, danach {}",
        l_voll[WEICHE]
    );
    assert_eq!(
        l_voll[WEICHE], 0.0,
        "ohne Weiche bleibt ihr alter Speicher stehen"
    );
}
