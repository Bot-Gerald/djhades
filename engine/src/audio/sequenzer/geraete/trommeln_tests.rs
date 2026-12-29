//! Alles im Speicher, keine Hördatei.

use super::bausteine::{Biquad, Filterart, splitmix32};
use super::metallbank::{Bauart, Metalltabellen, STUFEN, TABELLE};
use super::*;

const FS: f32 = 48_000.0;

fn mq(frame: u64) -> Metallquelle {
    Metallquelle {
        frame,
        takt: super::Takt::OHNE,
        tabellen: Some(Metalltabellen::fuer(FS)),
        thanatos: None,
    }
}

/// Die Werte einer Rolle aus einem Werkspreset.
fn preset_werte(
    art: GeraeteArt,
    kennung: &str,
    rolle: &str,
) -> (GeraeteStimme, [f32; GERAET_PARAM_MAX]) {
    let stimme = art.def().rolle(rolle).expect(rolle).stimme;
    let werte = preset(art, kennung)
        .expect(kennung)
        .werte_fuer(rolle)
        .expect(rolle);
    (stimme, werte)
}

fn setze(stimme: GeraeteStimme, werte: &mut [f32; GERAET_PARAM_MAX], kennung: &str, wert: f32) {
    werte[usize::from(param_index(stimme, kennung).expect(kennung))] = wert;
}

/// Ein Schlag, `frames` Frames lang, gesäubert je 480 Frames wie im Callback.
fn render(
    stimme: GeraeteStimme,
    werte: &[f32; GERAET_PARAM_MAX],
    velocity: u8,
    frames: usize,
) -> Vec<f32> {
    let mut z = GeraeteZustand::neu(stimme, FS);
    z.anschlag(TROMMEL_TONHOEHE, velocity, werte, 7, mq(96_000));
    let mut v = Vec::with_capacity(frames);
    for n in 0..frames {
        v.push(z.naechstes());
        if (n + 1).is_multiple_of(480) {
            z.saeubere();
        }
    }
    v
}

fn ms(t: f32) -> usize {
    (t * 0.001 * FS).round() as usize
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-12).log10()
}

fn spitze(v: &[f32]) -> f64 {
    v.iter().fold(0.0f64, |m, x| m.max(f64::from(x.abs())))
}

fn energie(v: &[f32]) -> f64 {
    v.iter().map(|x| f64::from(*x) * f64::from(*x)).sum()
}

/// Das Signal durch zwei Hochpässe zweiter Ordnung bei `fc` (vierter Ordnung).
fn hochpass(v: &[f32], fc: f32) -> Vec<f32> {
    let mut a = Biquad::neu(Filterart::Hochpass, FS, fc, 0.7);
    let mut b = Biquad::neu(Filterart::Hochpass, FS, fc, 0.7);
    v.iter().map(|x| b.naechstes(a.naechstes(*x))).collect()
}

/// Energieanteil über `fc` in dB.
fn anteil_ueber(v: &[f32], fc: f32) -> f64 {
    10.0 * (energie(&hochpass(v, fc)) / energie(v).max(1e-30))
        .max(1e-30)
        .log10()
}

#[test]
fn der_schub_fuellt_bei_jedem_grundton_auf() {
    let koerper = |f0: f32, schub: f32| {
        let (s, mut w) = preset_werte(GeraeteArt::AnalogDrums, "kerberos-grund", "kick");
        setze(s, &mut w, "kick.tuneHz", f0);
        setze(s, &mut w, "kick.secondPulse", schub);
        setze(s, &mut w, "kick.clickAmount", 0.0);
        let v = render(s, &w, 100, ms(30.0));
        db(spitze(&v[ms(10.0)..]))
    };
    for f0 in [30.0, 40.0, 52.0, 62.0, 70.0, 80.0, 90.0] {
        let (a, b, c) = (koerper(f0, 0.0), koerper(f0, 0.3), koerper(f0, 0.5));
        println!("{f0} Hz: Körper {a:.2} / {b:.2} / {c:.2} dBFS bei Schub 0 / 0,3 / 0,5");
        assert!(b - a >= 1.0, "{f0} Hz: Schub 0,3 bringt {:.2} dB", b - a);
        assert!(
            c - b >= 0.4,
            "{f0} Hz: Schub 0,5 bringt {:.2} dB mehr als 0,3",
            c - b
        );
    }
}

/// Der Klick ist der 1-ms-Puls selbst, kein Rauschen: Energie über 1 kHz sitzt in den ersten
/// Millisekunden, ohne Klick fehlt sie, die Farbe dämpft sie, und die Saat ändert nichts.
#[test]
fn der_klick_ist_der_puls_und_die_farbe_daempft_ihn() {
    let lauf = |klick: f32, farbe: f32, saat: u32| {
        let (s, mut w) = preset_werte(GeraeteArt::AnalogDrums, "kerberos-grund", "kick");
        setze(s, &mut w, "kick.clickAmount", klick);
        setze(s, &mut w, "kick.colorHz", farbe);
        let mut z = GeraeteZustand::neu(s, FS);
        z.anschlag(TROMMEL_TONHOEHE, 100, &w, saat, mq(0));
        (0..ms(600.0)).map(|_| z.naechstes()).collect::<Vec<f32>>()
    };
    let frueh = |v: &[f32]| 10.0 * (energie(&hochpass(v, 1000.0)[..ms(3.0)]) / energie(v)).log10();
    let mit = frueh(&lauf(0.5, 4000.0, 1));
    let ohne = frueh(&lauf(0.0, 4000.0, 1));
    let dunkel = frueh(&lauf(0.5, 800.0, 1));
    let hell = frueh(&lauf(0.5, 12_000.0, 1));
    println!(
        "Energie über 1 kHz in 3 ms: Klick 0,5 {mit:.1} dB, ohne {ohne:.1}, Farbe 800 Hz {dunkel:.1}, 12 kHz {hell:.1}"
    );
    assert!(mit >= -40.0, "der Klick ist zu leise: {mit:.1} dB");
    assert!(
        mit - ohne >= 10.0,
        "ohne Klick fehlt zu wenig: {mit:.1} gegen {ohne:.1} dB"
    );
    assert!(
        hell - dunkel >= 3.0,
        "die Farbe wirkt nicht: {hell:.1} gegen {dunkel:.1} dB"
    );
    let bits = |v: Vec<f32>| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    assert_eq!(
        bits(lauf(0.5, 4000.0, 1)),
        bits(lauf(0.5, 4000.0, 0xDEAD_BEEF)),
        "der Klick hängt an der Saat: Rauschen statt Puls"
    );
}

/// Die Anschlagfahrt steht 1 ms lang beim Faktor `2^(Tiefe/12)` und ist nach 6 ms zurück; Hypnos fährt nicht.
#[test]
fn die_anschlagfahrt_kehrt_nach_sechs_ms_zurueck() {
    for (art, kennung, f0, faktor) in [
        (
            GeraeteArt::AnalogDrums,
            "kerberos-grund",
            52.0f32,
            (15.0f32 / 12.0).exp2(),
        ),
        (GeraeteArt::LightDrums, "hypnos-grund", 62.0, 1.0),
    ] {
        let (s, w) = preset_werte(art, kennung, "kick");
        let beta =
            (w[usize::from(param_index(s, "kick.sagSemitones").unwrap())] / 12.0).exp2() - 1.0;
        let mut z = GeraeteZustand::neu(s, FS);
        z.anschlag(TROMMEL_TONHOEHE, 100, &w, 7, mq(0));
        let mut f = Vec::new();
        for _ in 0..ms(10.0) {
            f.push(z.kick().expect("Kick läuft").frequenz());
            let _ = z.naechstes();
        }
        let anschlag = f[ms(0.5)];
        let danach = f[ms(6.5)];
        println!("{kennung}: {anschlag:.1} Hz nach 0,5 ms, {danach:.1} Hz nach 6,5 ms");
        let soll = f0 * (faktor + beta);
        assert!(
            (anschlag - soll).abs() <= 0.02 * soll,
            "{kennung}: {anschlag} statt {soll}"
        );
        assert!(
            danach <= f0 * (1.0 + beta) + 0.01 && danach >= f0,
            "{kennung}: {danach}"
        );
    }
}

/// Der Tonfall hängt am Ausschlag, nicht an der Zeit: Nach 140 ms steht eine lang klingende Kick
/// höher als eine kurze.
#[test]
fn der_tonfall_haengt_am_ausschlag() {
    let nach = |t60: f32, frames: usize| {
        let (s, mut w) = preset_werte(GeraeteArt::AnalogDrums, "kerberos-grund", "kick");
        setze(s, &mut w, "drum.decayT60Seconds", t60);
        let mut z = GeraeteZustand::neu(s, FS);
        z.anschlag(TROMMEL_TONHOEHE, 100, &w, 7, mq(0));
        for _ in 0..frames {
            let _ = z.naechstes();
        }
        z.kick().expect("Kick läuft").frequenz()
    };
    let kurz = nach(0.6, ms(140.0));
    let lang = nach(3.0, ms(140.0));
    let ausgeklungen = nach(0.6, ms(800.0));
    println!(
        "nach 140 ms {kurz:.3} Hz (T60 0,6 s) gegen {lang:.3} Hz (T60 3 s); nach 800 ms {ausgeklungen:.3} Hz"
    );
    assert!(
        lang - kurz >= 0.5,
        "der Tonfall folgt nicht dem Ausschlag: {lang} gegen {kurz}"
    );
    assert!(
        (ausgeklungen - 52.0).abs() < 0.05,
        "ausgeklungen {ausgeklungen} statt 52 Hz"
    );
}

/// Der Druck staucht die Spitze (Anschlag 100, Druck 0,5: 1 bis 4 dB), ein Akzent wird stärker
/// gestaucht als ein normaler Schlag: Er klingt dichter, nicht nur lauter.
#[test]
fn druck_staucht_und_der_akzent_wird_dichter() {
    let spitze_mit = |druck: f32, velocity: u8| {
        let (s, mut w) = preset_werte(GeraeteArt::AnalogDrums, "kerberos-grund", "kick");
        setze(s, &mut w, "kick.drive", druck);
        setze(s, &mut w, "kick.clickAmount", 0.0);
        db(spitze(&render(s, &w, velocity, ms(40.0))))
    };
    let normal = spitze_mit(0.0, 100) - spitze_mit(0.5, 100);
    let akzent = spitze_mit(0.0, 127) - spitze_mit(0.5, 127);
    println!("Druck 0,5 staucht {normal:.2} dB bei Anschlag 100, {akzent:.2} dB beim Akzent");
    assert!((1.0..=4.0).contains(&normal), "Stauchung {normal:.2} dB");
    assert!(
        akzent >= normal + 0.5,
        "Akzent {akzent:.2} dB gegen {normal:.2} dB"
    );
}

/// Leise Schläge klingen anders, nicht nur leiser: Die zweite Flanke (`0,3 · g + 0,05`) ist nicht
/// proportional zum Anschlag. Auf dieselbe Spitze gebracht, unterscheiden sich Anschlag 60 und 127.
#[test]
fn leise_schlaege_klingen_anders_nicht_nur_leiser() {
    let form = |velocity: u8| {
        let (s, mut w) = preset_werte(GeraeteArt::AnalogDrums, "kerberos-grund", "kick");
        setze(s, &mut w, "kick.drive", 0.0);
        setze(s, &mut w, "kick.clickAmount", 0.0);
        let v = render(s, &w, velocity, ms(20.0));
        let m = spitze(&v);
        v.iter().map(|x| f64::from(*x) / m).collect::<Vec<_>>()
    };
    let (leise, laut) = (form(60), form(127));
    let abstand = leise
        .iter()
        .zip(&laut)
        .fold(0.0f64, |m, (a, b)| m.max((a - b).abs()));
    println!("grösster Formunterschied 60 gegen 127: {abstand:.4}");
    assert!(abstand >= 0.01, "die Kick ist nur leiser: {abstand}");
}

/// Unter dem Schlagpegel `g = 4/14` wird die Kick mit dem Anschlag leiser, Körper (Spitze 10–30 ms)
/// proportional zu `g` auf ±1 dB.
#[test]
fn leise_kicks_werden_mit_dem_anschlag_leiser() {
    let (s, mut w) = preset_werte(GeraeteArt::AnalogDrums, "kerberos-grund", "kick");
    setze(s, &mut w, "kick.drive", 0.0);
    setze(s, &mut w, "kick.clickAmount", 0.0);
    let akzent = w[usize::from(param_index(s, "drum.accentAmount").unwrap())];
    let koerper = |velocity: u8| db(spitze(&render(s, &w, velocity, ms(30.0))[ms(10.0)..]));
    let bezug = koerper(127);
    let g_bezug = f64::from(bausteine::anschlagkurve(127, akzent));
    for velocity in [45u8, 18, 9, 2] {
        let g = f64::from(bausteine::anschlagkurve(velocity, akzent));
        let ab = koerper(velocity) - bezug;
        let soll = db(g / g_bezug);
        println!("Anschlag {velocity}, g {g:.4}: Körper {ab:.2} dB, proportional {soll:.2} dB");
        assert!(
            (ab - soll).abs() <= 1.0,
            "Anschlag {velocity}: {ab:.2} dB statt {soll:.2} dB"
        );
    }
}

/// Ton und Rauschen der Snare getrennt: das Rauschen allein (Ton-Pegel 0) und der Ton als Rest
/// (dieselbe Saat, alles linear).
fn snare_teile(art: GeraeteArt, kennung: &str) -> (Vec<f32>, Vec<f32>) {
    let (s, w) = preset_werte(art, kennung, "snare");
    let ganz = render(s, &w, 100, ms(600.0));
    let mut nur = w;
    setze(s, &mut nur, "snare.bodyLevel", 0.0);
    let rauschen = render(s, &nur, 100, ms(600.0));
    let ton = ganz.iter().zip(&rauschen).map(|(a, b)| a - b).collect();
    (ton, rauschen)
}

/// Bis wann ein Signal (geglättet über 5 ms) über `schwelle_db` unter seiner Spitze liegt.
fn zeit_bis(v: &[f32], schwelle_db: f64) -> f32 {
    let n = ms(5.0);
    let mut glatt = Vec::with_capacity(v.len());
    let mut summe = 0.0f64;
    for (i, x) in v.iter().enumerate() {
        summe += f64::from(*x) * f64::from(*x);
        if i >= n {
            summe -= f64::from(v[i - n]) * f64::from(v[i - n]);
        }
        glatt.push(summe.max(0.0).sqrt());
    }
    let m = glatt.iter().cloned().fold(0.0, f64::max);
    let grenze = m * 10f64.powf(schwelle_db / 20.0);
    let letzter = glatt.iter().rposition(|x| *x >= grenze).unwrap_or(0);
    letzter as f32 / FS * 1000.0
}

#[test]
fn ton_und_teppich_sind_gleich_laut() {
    let (ton, rauschen) = snare_teile(GeraeteArt::AnalogDrums, "kerberos-grund");
    let verhaeltnis = 10.0 * (energie(&ton) / energie(&rauschen)).log10();
    let tief = anteil_ueber(&rauschen, 1000.0);
    println!("Ton gegen Teppich {verhaeltnis:.2} dB, Teppich über 1 kHz {tief:.2} dB");
    assert!(
        verhaeltnis.abs() <= 3.0,
        "Ton gegen Teppich {verhaeltnis:.2} dB"
    );
    assert!(
        tief >= -1.5,
        "der Teppich hat zu viel unter 1 kHz: {tief:.2} dB über 1 kHz"
    );
}

/// Hypnos: Die Snare schnarrt statt zu klingen: Ton höchstens gleich laut wie der Teppich und
/// kurz; der Ton-Hochpass nimmt dem tiefen Modus Pegel.
#[test]
fn die_hypnos_snare_schnarrt() {
    let (ton, rauschen) = snare_teile(GeraeteArt::LightDrums, "hypnos-grund");
    let verhaeltnis = 10.0 * (energie(&ton) / energie(&rauschen)).log10();
    let (ton_k, _) = snare_teile(GeraeteArt::AnalogDrums, "kerberos-grund");
    let (t_h, t_k) = (zeit_bis(&ton, -40.0), zeit_bis(&ton_k, -40.0));
    println!(
        "Ton gegen Teppich {verhaeltnis:.2} dB, Ton −40 dB nach {t_h:.0} ms (Kerberos {t_k:.0} ms)"
    );
    assert!(
        (-5.0..=1.0).contains(&verhaeltnis),
        "Ton gegen Teppich {verhaeltnis:.2} dB"
    );
    assert!(
        t_h <= 80.0 && t_h < t_k,
        "Ton −40 dB nach {t_h} ms (Kerberos {t_k} ms)"
    );
    // Der Ton-Hochpass: ohne ihn hätte der Ton mehr Energie.
    let (s, w) = preset_werte(GeraeteArt::LightDrums, "hypnos-grund", "snare");
    let mut ohne = w;
    setze(s, &mut ohne, "snare.bodyHighpassHz", 20.0);
    let ton_ohne = {
        let mut kein_teppich = ohne;
        setze(s, &mut kein_teppich, "snare.snappy", 0.0);
        render(s, &kein_teppich, 100, ms(300.0))
    };
    let ton_mit = {
        let mut kein_teppich = w;
        setze(s, &mut kein_teppich, "snare.snappy", 0.0);
        render(s, &kein_teppich, 100, ms(300.0))
    };
    assert!(
        energie(&ton_mit) < 0.9 * energie(&ton_ohne),
        "der Ton-Hochpass wirkt nicht"
    );
}

/// Je Bauart und ganzem Halbton eine Tabelle.
#[test]
fn die_tabellen_reichen_bis_unter_die_grenze() {
    let t = Metalltabellen::fuer(FS);
    assert!(
        core::ptr::eq(t, Metalltabellen::fuer(FS)),
        "eine Tabelle je Rate"
    );
    let teilton = |bauart: Bauart, h: i32, k: usize, n: f64| -> f64 {
        // Betrag des Teiltons `n` aus 4096 gleichverteilten Lesungen (DFT eines Bins).
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for i in 0..TABELLE {
            let phase = (i as u64 * (1u64 << 32) / TABELLE as u64) as u32;
            let x = f64::from(t.wert(bauart, h, k, phase));
            let w = 2.0 * core::f64::consts::PI * n * i as f64 / TABELLE as f64;
            re += x * w.cos();
            im += x * w.sin();
        }
        2.0 * re.hypot(im) / TABELLE as f64
    };
    let mut hoechst = 0.0f64;
    let mut tiefster_teilton = f64::MAX;
    for bauart in [Bauart::Kerberos, Bauart::Hypnos] {
        for h in [-12, -5, 0, 7, 12] {
            for k in 0..6 {
                tiefster_teilton = tiefster_teilton.min(t.hoechster_teilton(bauart, h, k));
                for j in 0..400u64 {
                    let phase = (j.wrapping_mul(2_654_435_761) ^ (j << 7)) as u32;
                    let fehler = (f64::from(t.wert(bauart, h, k, phase))
                        - t.referenz(bauart, h, k, phase))
                    .abs();
                    hoechst = hoechst.max(fehler);
                }
            }
        }
    }
    println!(
        "höchster Teilton mindestens {tiefster_teilton:.0} Hz, Höchstfehler der Interpolation {hoechst:.3e}"
    );
    assert!(
        tiefster_teilton >= 0.40 * f64::from(FS),
        "Teiltöne enden bei {tiefster_teilton} Hz"
    );
    assert!(hoechst < 0.02, "Interpolation {hoechst}");
    let zwei = teilton(Bauart::Kerberos, 0, 0, 2.0);
    let soll =
        4.0 / (2.0 * core::f64::consts::PI) * (2.0 * core::f64::consts::PI * 0.4798).sin().abs();
    println!("zweiter Teilton {zwei:.5}, soll {soll:.5}");
    assert!(
        (zwei - soll).abs() < 2e-3,
        "zweiter Teilton {zwei} statt {soll}"
    );
    let n_max = (0.45 * f64::from(FS) / 205.3).floor();
    let letzter = teilton(Bauart::Kerberos, 0, 0, n_max);
    let soll_letzter = 4.0 / (core::f64::consts::PI * n_max)
        * (core::f64::consts::PI * n_max * 0.4798).sin().abs();
    assert!(
        (letzter - soll_letzter).abs() < 1e-4,
        "Teilton {n_max}: {letzter} statt {soll_letzter}"
    );
    assert!(
        teilton(Bauart::Kerberos, 0, 0, n_max + 1.0) < 1e-4,
        "Teilton über der Grenze"
    );
    assert_eq!(STUFEN, 25);
}

#[test]
fn die_hat_klingt_bis_in_die_hoehen() {
    for (art, kennung) in [
        (GeraeteArt::AnalogDrums, "kerberos-grund"),
        (GeraeteArt::LightDrums, "hypnos-grund"),
    ] {
        for metall in [-12.0f32, 0.0, 12.0] {
            let (s, mut w) = preset_werte(art, kennung, "hatClosed");
            setze(s, &mut w, "metal.tuneSemitones", metall);
            let v = render(s, &w, 100, ms(120.0));
            let a = anteil_ueber(&v, 12_500.0);
            println!("{kennung} Metall {metall}: Energie über 12,5 kHz {a:.1} dB");
            assert!(
                a >= -25.0,
                "{kennung}, Metall {metall}: {a:.1} dB über 12,5 kHz"
            );
        }
    }
}

/// Der VCA der Metallstimmen begrenzt auch bei hohen Frequenzen. Ein Sinus bei 7,1 und 10 kHz mit Ausschlag 1,3
/// bis 8 (der Arbeitsbereich der Hats liegt bei 1,3 bis 2,3) bleibt hinter der Kennlinie unter 1, bei 44,1 und
/// 48 kHz.
#[test]
fn der_vca_begrenzt_auch_bei_hohen_frequenzen() {
    for fs in [44_100.0f64, 48_000.0] {
        for f in [7_100.0f64, 10_000.0] {
            for a in [1.3f64, 1.8, 2.3, 8.0] {
                let mut k = bausteine::Kennlinie::default();
                let mut hoechst = 0.0f32;
                for n in 0..4_800 {
                    let x =
                        (a * (2.0 * core::f64::consts::PI * f * n as f64 / fs + 0.3).sin()) as f32;
                    hoechst = hoechst.max(k.naechstes(x).abs());
                }
                assert!(
                    hoechst <= 1.0 + 1e-6,
                    "Fs {fs}, {f} Hz, Ausschlag {a}: Spitze {hoechst}"
                );
            }
        }
    }
}

/// Das Mitteln der Kennlinie nimmt dem linearen Anteil `cos(π·f/Fs)`; der Höhenausgleich davor gibt es
/// zurück. Im linearen Bereich (Ausschlag 0,05) weicht der Weg Ausgleich → Kennlinie bis 16 kHz höchstens
/// 0,3 dB von der statischen Kennlinie ab; ohne Ausgleich wären es bei 16 kHz und 48 kHz −6,0 dB.
#[test]
fn der_hoehenausgleich_haelt_den_linearen_weg_flach() {
    let effektiv =
        |v: &[f32]| (v.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / v.len() as f64).sqrt();
    for fs in [44_100.0f64, 48_000.0] {
        for f in [1_000.0f64, 7_100.0, 12_500.0, 16_000.0] {
            let a = 0.05f64;
            let mut k = bausteine::Kennlinie::default();
            let mut aus = bausteine::Hoehenausgleich::default();
            let mut ohne = bausteine::Kennlinie::default();
            let (mut mit_v, mut ohne_v, mut ein_v) = (Vec::new(), Vec::new(), Vec::new());
            for n in 0..9_600 {
                let x = (a * (2.0 * core::f64::consts::PI * f * n as f64 / fs).sin()) as f32;
                let y = k.naechstes(aus.naechstes(x));
                let z = ohne.naechstes(x);
                if n >= 4_800 {
                    mit_v.push(y);
                    ohne_v.push(z);
                    ein_v.push(x - 4.0 / 27.0 * x * x * x);
                }
            }
            let mit = 20.0 * (effektiv(&mit_v) / effektiv(&ein_v)).log10();
            let ohne_db = 20.0 * (effektiv(&ohne_v) / effektiv(&ein_v)).log10();
            println!("Fs {fs}, {f} Hz: mit Ausgleich {mit:+.2} dB, ohne {ohne_db:+.2} dB");
            assert!(mit.abs() <= 0.3, "Fs {fs}, {f} Hz: {mit:+.2} dB");
        }
    }
}

#[test]
fn das_becken_wird_im_ausklang_dunkler() {
    for (art, kennung) in [
        (GeraeteArt::AnalogDrums, "kerberos-grund"),
        (GeraeteArt::LightDrums, "hypnos-grund"),
    ] {
        let (s, w) = preset_werte(art, kennung, "cymbal");
        let v = render(s, &w, 100, ms(600.0));
        let frueh = anteil_ueber(&v[..ms(50.0)], 6000.0);
        let spaet = anteil_ueber(&v[ms(400.0)..ms(500.0)], 6000.0);
        println!("{kennung}: über 6 kHz früh {frueh:.1} dB, spät {spaet:.1} dB");
        assert!(
            frueh - spaet >= 3.0,
            "{kennung}: früh {frueh:.1}, spät {spaet:.1} dB"
        );
    }
}

#[test]
fn das_becken_lebt_so_lange_wie_sein_laengster_zweig() {
    let lauf = |farbe: f32, d: f32| {
        let mut z = GeraeteZustand::neu(GeraeteStimme::DrumCymbal, FS);
        let mut w = vorgaben(GeraeteStimme::DrumCymbal);
        w[2] = farbe;
        w[3] = d;
        z.anschlag(36, 100, &w, 1, mq(0));
        let mut n = 0usize;
        while !z.ruht() {
            let _ = z.naechstes();
            n += 1;
        }
        n
    };
    assert_eq!(
        lauf(0.5, 1.0),
        (1.5f64 * 1.55 * 48_000.0).round() as usize + 48
    );
    assert_eq!(
        lauf(1.0, 1.0),
        (1.5f64 * 0.82 * 48_000.0).round() as usize + 48
    );
    assert_eq!(
        lauf(0.5, 0.5),
        (1.5f64 * 0.775 * 48_000.0).round() as usize + 48
    );
}

/// Hypnos hat eigene Metallstimmen. Dieselben Werte klingen in der Bauart Hypnos anders als in der Bauart
/// Kerberos; die Kerberos-Presets stehen auf der Vorgabe Kerberos, die Hypnos-Presets auf Hypnos.
#[test]
fn hypnos_hat_eigene_metallstimmen() {
    let (s, w) = preset_werte(GeraeteArt::AnalogDrums, "kerberos-grund", "hatClosed");
    let mut b = w;
    setze(s, &mut b, "metal.circuit", 1.0);
    let bits = |v: Vec<f32>| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    assert_ne!(
        bits(render(s, &w, 100, ms(50.0))),
        bits(render(s, &b, 100, ms(50.0)))
    );
    for def in [GeraeteArt::AnalogDrums.def(), GeraeteArt::LightDrums.def()] {
        let soll = if def.art == "lightdrums" { 1.0 } else { 0.0 };
        for pr in def.presets {
            for rolle in ["cymbal", "hatOpen", "hatClosed"] {
                let r = def.rolle(rolle).unwrap();
                let w = pr.werte_fuer(rolle).unwrap();
                let i = usize::from(param_index(r.stimme, "metal.circuit").unwrap());
                assert_eq!(w[i], soll, "{} {rolle}", pr.kennung);
            }
        }
    }
}

/// Jede Trommelstimme von Kerberos und Hypnos klingt in Blöcken zu 128, 480 und 1024 Frames wie am
/// Stück (Säubern je Block). Kick, Snare, Tom, Rim und Clap Bit für Bit; die Metallstimmen höchstens um
/// −180 dBFS anders: Das Säubern nullt ausklingende Hochpasszustände unter 1e-20 an der Blockgrenze.
#[test]
fn blockweise_klingen_die_trommeln_wie_am_stueck() {
    for art in [GeraeteArt::AnalogDrums, GeraeteArt::LightDrums] {
        let def = art.def();
        for r in def.rollen {
            let w = def.presets[0].werte_fuer(r.rolle).unwrap();
            let lauf = |block: usize| {
                let mut z = GeraeteZustand::neu(r.stimme, FS);
                let mut v = Vec::new();
                for n in 0..ms(700.0) {
                    if n == 0 || n == ms(250.0) {
                        z.anschlag(
                            36,
                            if n == 0 { 100 } else { 127 },
                            &w,
                            3,
                            mq(1_000 + n as u64),
                        );
                    }
                    v.push(z.naechstes());
                    if block > 0 && (n + 1).is_multiple_of(block) {
                        z.saeubere();
                    }
                }
                v
            };
            let stueck = lauf(0);
            let metall = matches!(
                r.stimme,
                GeraeteStimme::DrumHat | GeraeteStimme::DrumCymbal | GeraeteStimme::DrumBell
            );
            for block in [128, 480, 1024] {
                let v = lauf(block);
                let abstand = stueck
                    .iter()
                    .zip(&v)
                    .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
                if metall {
                    assert!(
                        abstand <= 1e-9,
                        "{} {} Block {block}: {abstand:e}",
                        def.art,
                        r.rolle
                    );
                } else {
                    assert_eq!(
                        abstand.to_bits(),
                        0,
                        "{} {} Block {block}: {abstand:e}",
                        def.art,
                        r.rolle
                    );
                }
            }
        }
    }
}

/// Abstand einer Rolle zur Kick in LU, von und bis: Die Kick führt, Snare und Clap stehen dicht dahinter, die Metalle
/// leise darüber. Die geschlossene Hat hängt am Anschlag des Presetpegels (0 dB), darum ihre weite Spanne.
fn abstandsspanne(rolle: &str) -> (f64, f64) {
    match rolle {
        "snare" | "clap" => (-7.5, -5.0),
        "tomLow" | "tomMid" | "tomHigh" => (-9.0, -7.0),
        "rim" => (-14.5, -12.0),
        "bell" => (-13.5, -10.5),
        "cymbal" => (-12.5, -9.5),
        "hatOpen" => (-11.5, -8.5),
        "hatClosed" => (-18.5, -12.0),
        _ => panic!("keine Spanne für {rolle}"),
    }
}

/// Lautheit eines Schlags mit Anschlag 100 samt Presetpegel: die lautesten 400 ms (BS.1770), im Mittel über vier Saaten
/// (Rauschen und Lage der Metallbank verschieben den einzelnen Schlag).
fn schlag_lufs(stimme: GeraeteStimme, werte: &[f32; GERAET_PARAM_MAX], pegel_db: f32) -> f64 {
    let pegel = 10f32.powf(pegel_db / 20.0);
    let summe: f64 = (0..4u32)
        .map(|j| {
            let mut z = GeraeteZustand::neu(stimme, FS);
            z.anschlag(
                TROMMEL_TONHOEHE,
                GRUNDSTAERKE,
                werte,
                splitmix32(0x6731 + j),
                mq(u64::from(j) * 1_234_567),
            );
            let mut m = crate::analyze::lautheit::Lautheitsmesser::neu(48_000, 0);
            for n in 0..48_000usize {
                let x = z.naechstes() * pegel;
                m.schritt(x, x);
                if (n + 1).is_multiple_of(480) {
                    z.saeubere();
                }
            }
            m.fertig().momentan_max_lufs.expect("lautere Stelle")
        })
        .sum();
    summe / 4.0
}

#[test]
fn pegeltafel_der_trommelpresets() {
    let befunde = |stimmen: &[(&str, f64)]| -> Vec<String> {
        let kick = stimmen.iter().find(|(r, _)| *r == "kick").unwrap().1;
        stimmen
            .iter()
            .filter(|(r, _)| *r != "kick")
            .filter_map(|&(r, laut)| {
                let (von, bis) = abstandsspanne(r);
                let a = laut - kick;
                (!(von..=bis).contains(&a)).then(|| format!("{r}: {a:.1} LU statt {von} bis {bis}"))
            })
            .collect()
    };
    let mut geprueft = 0;
    for def in [GeraeteArt::AnalogDrums.def(), GeraeteArt::LightDrums.def()] {
        for pr in def.presets {
            let stimmen: Vec<(&str, f64)> = def
                .rollen
                .iter()
                .map(|r| {
                    let db = pr.pegel_db_fuer(r.rolle).unwrap();
                    let werte = pr.werte_fuer(r.rolle).unwrap();
                    (r.rolle, schlag_lufs(r.stimme, &werte, db))
                })
                .collect();
            println!("Lautheit {}: {stimmen:.1?}", pr.kennung);
            let daneben = befunde(&stimmen);
            assert!(daneben.is_empty(), "{}: {daneben:#?}", pr.kennung);
            geprueft += stimmen.len();
        }
    }
    assert_eq!(geprueft, 8 * 11 + 5 * 7, "alle Werkspresets der Trommeln");
    let vorher = [
        ("kick", -32.4),
        ("snare", -46.0),
        ("clap", -45.7),
        ("hatClosed", -55.8),
        ("hatOpen", -48.4),
    ];
    assert_eq!(befunde(&vorher).len(), 4, "die alten Pegel fallen auf");
}
