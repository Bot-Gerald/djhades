//! Jeder Vergleich hat seine Kontrolle: einen Fall, in dem sich die Wege unterscheiden müssen.

use super::mix::{MixReturn, MixSpurwert};
use super::*;
use crate::audio::dsp::{
    CLUBFILTER_REGLER, Clubhall, DELAY_REGLER, DUCK_LAENGE, DUCK_REGLER, DUCK_TIEFE, DuckZiel,
    Duckkurve, HALL_REGLER, HP_REGLER, Hochpass, MELINOE_REGLER, Melinoe, Q_NEUTRAL, Regler,
    SUMME_DICHT, SUMME_HART, SUMME_REGLER, SUMME_SAUBER, Summenkette, Svf, SvfKoeffizienten,
    Taktdelay, WEICH_REGLER,
};
use crate::audio::truepeak::TruePeak4x;

const SR: f32 = 48_000.0;
/// Zwei Sekunden: bei 128 BPM gut ein Takt.
const FRAMES: usize = 96_000;
/// Ein Sechzehntel bei 128 BPM in Frames: 60 / 128 / 4 · 48 000.
const SCHRITT: usize = 5_625;

// ── die Bausteine ────────────────────────────────────────────────────────────

/// Jede Kennung der Tafel wird angenommen, auch an den Grenzen; eine fremde nicht; Vorgaben im Bereich; höchstens
/// 32 Regler.
fn pruefe_tafel(name: &str, regler: &[Regler], mut setze: impl FnMut(&str, f32) -> bool) {
    for r in regler {
        assert!(
            setze(r.kennung, r.min) && setze(r.kennung, r.max) && setze(r.kennung, r.vorgabe),
            "{name}: {} nicht angenommen",
            r.kennung
        );
        assert!(
            r.min <= r.vorgabe && r.vorgabe <= r.max,
            "{name}: Vorgabe von {} ausserhalb",
            r.kennung
        );
    }
    assert!(
        !setze("gibt.esNicht", 1.0),
        "{name}: fremde Kennung angenommen"
    );
    assert!(regler.len() <= 32, "{name}: mehr als 32 Regler");
}

/// Ein Testsignal mit `-0.0` darin muss unverändert herauskommen.
fn pruefe_bitgleich(name: &str, mut schritt: impl FnMut(f32, f32) -> (f32, f32)) -> bool {
    (0..4_800u32).all(|n| {
        let x = ((n as f32) * 0.013).sin() * 0.7;
        let y = if n % 7 == 0 {
            -0.0
        } else {
            ((n as f32) * 0.029).cos() * 0.5
        };
        let (a, b) = schritt(x, y);
        let gleich = a.to_bits() == x.to_bits() && b.to_bits() == y.to_bits();
        if !gleich {
            eprintln!("{name}: Frame {n} nicht bitgleich");
        }
        gleich
    })
}

#[test]
fn raum_ruht_klingt_und_ruht_nach_leeren() {
    let mut hall = Clubhall::neu(SR);
    assert!(hall.ruht(), "ruht nach neu");
    assert_eq!(
        hall.schritt(0.0, 0.0),
        (0.0, 0.0),
        "Stille hinein, Stille heraus"
    );
    hall.schritt(1.0, 1.0);
    let mut fahne = 0.0f32;
    for _ in 0..4_800 {
        let (l, r) = hall.schritt(0.0, 0.0);
        fahne = fahne.max(l.abs()).max(r.abs());
    }
    assert!(fahne > 1e-4, "ein Impuls muss nachklingen: {fahne}");
    assert!(!hall.ruht(), "mit Fahne ruht er nicht");
    hall.saeubere();
    hall.leeren();
    assert!(hall.ruht(), "ruht nach leeren");
    assert_eq!(hall.schritt(0.0, 0.0), (0.0, 0.0), "nach leeren still");
    pruefe_tafel("Raum", &HALL_REGLER, |k, w| hall.setze(k, w));
}

/// Die erste Wiederholung liegt framegenau auf 3/16 (0,75 Schlag) bei 140 BPM: 15 428,57 Frames, gerundet 15 429.
#[test]
fn das_delay_trifft_den_takt_framegenau() {
    let mut delay = Taktdelay::neu(SR);
    assert!(delay.ruht(), "ruht nach neu");
    delay.setze_tempo(140.0);
    delay.schritt(1.0, 1.0);
    let erstes = (1..30_000usize).find(|_| {
        let (l, r) = delay.schritt(0.0, 0.0);
        l.abs() > 1e-4 || r.abs() > 1e-4
    });
    assert_eq!(erstes, Some(15_429), "erste Wiederholung");
    delay.saeubere();
    delay.leeren();
    assert!(delay.ruht(), "ruht nach leeren");
    pruefe_tafel("Delay", &DELAY_REGLER, |k, w| delay.setze(k, w));
}

/// Die Tiefe ist exakt (10 dB -> Gewinn 0,3162), die Kurve kehrt in einer Sekunde zurück.
/// Kontrolle: Tiefe 0 rechnet gar nicht (`aktiv` falsch).
#[test]
fn der_ducker_trifft_seine_tiefe_und_kehrt_zurueck() {
    let mut kurve = Duckkurve::neu(SR);
    let mut ziel = DuckZiel::neu(SR);
    assert!(kurve.ruht() && !ziel.aktiv(), "offen und inaktiv nach neu");
    ziel.setze_tiefe_db(10.0);
    ziel.leeren();
    kurve.anschlag(127);
    let mut tiefste = 1.0f32;
    for _ in 0..48_000 {
        let h = kurve.naechstes();
        tiefste = tiefste.min(ziel.gewinn(h));
    }
    let soll = 10f32.powf(-10.0 / 20.0);
    assert!(
        (tiefste - soll).abs() < 2e-3,
        "Gewinn {tiefste}, Soll {soll}"
    );
    kurve.saeubere();
    assert!(kurve.ruht(), "nach einer Sekunde wieder offen");
    kurve.anschlag(127);
    kurve.naechstes();
    kurve.leeren();
    assert!(kurve.ruht(), "ruht nach leeren");
    ziel.setze_tiefe_db(0.0);
    ziel.leeren();
    assert!(!ziel.aktiv(), "Kontrolle: Tiefe 0 ist inaktiv");
    pruefe_tafel("Ducker", &DUCK_REGLER, |k, w| kurve.setze(k, w));
    pruefe_tafel("Ducktiefe", &[DUCK_TIEFE], |k, w| {
        if k == DUCK_TIEFE.kennung {
            ziel.setze_tiefe_db(w);
            true
        } else {
            false
        }
    });
}

/// Die Höhen einer Kurve über `frames` Frames; `schlaege` sind Anschläge als `(Frame, Stärke)`.
fn hoehen(kurve: &mut Duckkurve, frames: usize, schlaege: &[(usize, u8)]) -> Vec<f32> {
    (0..frames)
        .map(|n| {
            for (_, staerke) in schlaege.iter().filter(|(ab, _)| *ab == n) {
                kurve.anschlag(*staerke);
            }
            kurve.naechstes()
        })
        .collect()
}

/// Ein leiser Geisterkick zuckt nur. Mitten im großen Loch zählt er nicht: Bit für Bit der Verlauf ohne ihn. Liegt
/// er darüber, setzt er an der laufenden Höhe an, ohne Sprung.
#[test]
fn ein_leiser_anschlag_pumpt_nur_so_tief_wie_er_schlaegt() {
    let neu = |folgt: f32| {
        let mut k = Duckkurve::neu(SR);
        assert!(k.setze("duck.releaseMs", 150.0) && k.setze("duck.curve", -0.15));
        assert!(k.setze("duck.velocity", folgt));
        k
    };
    let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    let gestern = hoehen(&mut neu(0.0), 24_000, &[(0, 46)]);
    for staerke in [100, 127] {
        assert_eq!(
            bits(&gestern),
            bits(&hoehen(&mut neu(1.0), 24_000, &[(0, staerke)])),
            "Stärke {staerke}: das volle Loch, Bit für Bit"
        );
    }
    let tiefste_db = |h: &[f32]| {
        let t = 1.0 - 10f32.powf(-12.0 / 20.0);
        let hoechste = h.iter().fold(0.0f32, |a, b| a.max(*b));
        20.0 * (1.0 - t * hoechste).log10()
    };
    let leise = hoehen(&mut neu(1.0), 24_000, &[(0, 46)]);
    let db = tiefste_db(&leise);
    assert!(
        (-3.0..-1.0).contains(&db),
        "Geisterkick bei 12 dB: {db:.2} dB"
    );
    assert!(
        tiefste_db(&gestern) < -11.9,
        "Kontrolle: ohne die Regel öffnet er das ganze Loch"
    );
    // Mitten im Loslassen, 60 ms nach dem Schlag: Die Kurve steht noch höher, als der Geist steigen würde.
    let ohne = hoehen(&mut neu(1.0), 24_000, &[(0, 127)]);
    let mit = hoehen(&mut neu(1.0), 24_000, &[(0, 127), (2_880, 46)]);
    assert!(ohne[2_880] > 0.4, "Voraussetzung: das Loch ist noch offen");
    assert_eq!(
        bits(&ohne),
        bits(&mit),
        "ein Geist im großen Loch zählt nicht"
    );
    // 145 ms nach dem Schlag ist sie fast zu: Jetzt zuckt er, und nirgends springt es.
    let spaet = hoehen(&mut neu(1.0), 24_000, &[(0, 127), (7_400, 46)]);
    assert_ne!(bits(&ohne), bits(&spaet), "Kontrolle: hier zählt er");
    let sprung = |v: &[f32]| v.windows(2).fold(0.0f32, |a, w| a.max((w[1] - w[0]).abs()));
    assert!(
        sprung(&spaet) <= sprung(&ohne) * 1.001,
        "kein Sprung: {} gegen {}",
        sprung(&spaet),
        sprung(&ohne)
    );
}

/// Der Bass pumpt kurz, der Chor lang, vom selben Schlag: Länge 0,5 ist auf dem zweiten Sechzehntel bei 142 BPM
/// wieder offen, Länge 1,8 hält bei 130 ms noch gut 3 dB. Halten und Loslassen gehen zusammen über höchstens vier
/// Schläge. Kontrolle: Länge 1 ist Bit für Bit die gemeinsame Kurve.
#[test]
fn jedes_ziel_pumpt_in_seiner_laenge() {
    let mut kurve = Duckkurve::neu(SR);
    let schlag_ms = 60_000.0 / 142.0;
    let verlauf = |kurve: &mut Duckkurve, laenge: f32, frames: usize| {
        let mut ziel = DuckZiel::neu(SR);
        assert!(ziel.setze_laenge(laenge));
        let gipfel = kurve.anschlag(127);
        ziel.anschlag(kurve, gipfel, schlag_ms);
        let paare = (0..frames)
            .map(|_| {
                let gemeinsam = kurve.naechstes();
                ziel.eigene_naechstes(kurve);
                (gemeinsam, ziel.eigene_hoehe())
            })
            .collect::<Vec<_>>();
        kurve.leeren();
        paare
    };
    let db = |hoehe: f32| 20.0 * (1.0 - (1.0 - 10f32.powf(-9.0 / 20.0)) * hoehe).log10();
    let bei = |ms: f32| (ms * SR / 1_000.0) as usize;
    let gleich = verlauf(&mut kurve, 1.0, 24_000);
    assert!(
        gleich.iter().all(|(a, b)| a.to_bits() == b.to_bits()),
        "Kontrolle: Länge 1 ist die gemeinsame Kurve"
    );
    let bass = verlauf(&mut kurve, 0.5, 24_000);
    let zweites = db(bass[bei(schlag_ms / 4.0)].1);
    assert!(zweites > -0.3, "Bass auf Schritt 2: {zweites:.2} dB");
    let chor = verlauf(&mut kurve, 1.8, 24_000);
    let spaet = db(chor[bei(130.0)].1);
    assert!(spaet < -2.4, "Fläche bei 130 ms: {spaet:.2} dB");
    // Vier Schläge sind bei 142 BPM 1690 ms: Auch 1000 ms mal vier sind danach zu Ende.
    assert!(kurve.setze("duck.releaseMs", 1_000.0) && kurve.setze("duck.holdMs", 200.0));
    let lang = verlauf(&mut kurve, 4.0, bei(4.0 * schlag_ms + 60.0));
    assert!(
        lang[bei(3.0 * schlag_ms)].1 > 0.0,
        "drei Schläge später noch offen"
    );
    assert_eq!(
        lang.last().map(|(_, h)| *h),
        Some(0.0),
        "nach vier Schlägen zu"
    );
    assert!(!DuckZiel::neu(SR).setze_laenge(f32::NAN), "kein Wert");
}

/// Der Return-Hochpass reicht in der Vorgabe bitgleich durch, auch `-0.0`. Kontrolle: bei 100 Hz nicht.
#[test]
fn der_return_hochpass_ist_aus_bitgleich() {
    let mut hp = Hochpass::neu(SR);
    assert!(hp.ruht(), "ruht nach neu");
    assert!(pruefe_bitgleich("Hochpass aus", |l, r| hp.schritt(l, r)));
    let mut an = Hochpass::neu(SR);
    an.setze("hp.hz", 100.0);
    assert!(
        !pruefe_bitgleich("Hochpass 100 Hz (Kontrolle)", |l, r| an.schritt(l, r)),
        "Kontrolle: ein eingeschalteter Hochpass darf nicht bitgleich sein"
    );
    hp.saeubere();
    hp.leeren();
    pruefe_tafel("Hochpass", &HP_REGLER, |k, w| hp.setze(k, w));
}

/// Aus: bitgleich und ohne Latenz. Die drei Presets kennt die Tafel ganz. Aktiv: 136 Frames Latenz bei 48 kHz, und
/// +6 dBFS hinein ergeben höchstens die Decke von -1 dBTP als True Peak (BS.1770, 4x).
#[test]
fn die_summe_ist_aus_bitgleich_und_haelt_die_decke() {
    let mut summe = Summenkette::neu(SR);
    assert!(
        summe.ruht() && summe.latenz_frames() == 0,
        "aus, ruht, Latenz 0"
    );
    assert!(pruefe_bitgleich("Summe aus", |l, r| summe.schritt(l, r)));
    for (name, preset) in [
        ("sauber", &SUMME_SAUBER),
        ("dicht", &SUMME_DICHT),
        ("hart", &SUMME_HART),
    ] {
        assert_eq!(
            summe.preset(preset),
            0,
            "Preset {name} hat unbekannte Kennungen"
        );
    }
    pruefe_tafel("Summe", &SUMME_REGLER, |k, w| summe.setze(k, w));
    let decke = 10f64.powf(-1.0 / 20.0);
    fn sinus_11k(n: u32) -> f32 {
        (n as f32 * 2.0 * std::f32::consts::PI * 11_000.0 / SR).sin()
    }
    fn rechteck_3k(n: u32) -> f32 {
        if (n / 8).is_multiple_of(2) { 1.0 } else { -1.0 }
    }
    type Signal = fn(u32) -> f32;
    let signale: [(&str, Signal); 2] =
        [("Sinus 11 kHz", sinus_11k), ("Rechteck 3 kHz", rechteck_3k)];
    for (name, signal) in signale {
        let mut kette = Summenkette::neu(SR);
        assert_eq!(kette.preset(&SUMME_HART), 0);
        kette.setze_aktiv(true);
        assert_eq!(kette.latenz_frames(), 136, "Latenz bei 48 kHz");
        let mut tp = TruePeak4x::default();
        for n in 0..48_000u32 {
            let x = signal(n) * 2.0;
            let (l, r) = kette.schritt(x, x);
            tp.schritt(l, r);
        }
        let werte = tp.auslesen();
        let spitze = werte.true_peak[0].max(werte.true_peak[1]);
        // 0,1 dB Spiel für die Phasenlage zwischen Detektor und Messer (beide BS.1770, 4 x 12 Taps).
        assert!(
            spitze <= decke * 1.0116,
            "{name}: True Peak {spitze} über der Decke {decke}"
        );
        let (_, gain) = kette.abgriff();
        assert!(gain < 1.0, "{name}: der Limiter muss eingreifen");
    }
    summe.saeubere();
    summe.leeren();
    assert!(summe.ruht(), "ruht nach leeren");
}

/// Das Eingangssignal der NaN-Prüfung (nach `dsp/hall.rs`): 0,2 s Sinus, danach Stille; auf den Frames 5000 bis 5002
/// (im Sinus) NaN, +∞ und −∞ — oder (die Referenz) dreimal 0,0.
fn nan_eingang(n: usize, boese: bool) -> f32 {
    match (n, boese) {
        (5_000, true) => f32::NAN,
        (5_001, true) => f32::INFINITY,
        (5_002, true) => f32::NEG_INFINITY,
        (5_000..=5_002, false) => 0.0,
        (0..9_600, _) => (n as f32 * 0.05).sin() * 0.5,
        _ => 0.0,
    }
}

/// Endlich, Bit für Bit gleich der Referenz, und hinter der Stelle klingt die Referenz noch (sonst bewiese der
/// Vergleich nichts).
fn wie_die_referenz(name: &str, boese: &[(f32, f32)], gut: &[(f32, f32)]) {
    assert!(
        boese.iter().all(|(l, r)| l.is_finite() && r.is_finite()),
        "{name}: ein nicht endlicher Eingang hat den Zustand vergiftet"
    );
    for (n, (b, g)) in boese.iter().zip(gut).enumerate() {
        assert_eq!(
            (b.0.to_bits(), b.1.to_bits()),
            (g.0.to_bits(), g.1.to_bits()),
            "{name}: Frame {n} weicht vom Lauf mit 0,0 ab"
        );
    }
    let nachher = gut[5_003..]
        .iter()
        .fold(0.0f32, |a, (l, r)| a.max(l.abs()).max(r.abs()));
    assert!(
        nachher > 1e-4,
        "Kontrolle {name}: hinter der Stelle klingt nichts ({nachher})"
    );
}

/// Ein nicht endlicher Eingang vergiftet Raum, Delay und Summe nicht. Die Summe läuft mit „dicht“ (RMS-Detektor).
#[test]
fn ein_nicht_endlicher_eingang_vergiftet_raum_delay_und_summe_nicht() {
    const LAENGE: usize = 96_000;
    let raum = |boese: bool| {
        let mut h = Clubhall::neu(SR);
        let aus: Vec<(f32, f32)> = (0..LAENGE)
            .map(|n| {
                let x = nan_eingang(n, boese);
                h.schritt(x, x)
            })
            .collect();
        (aus, h.ruht())
    };
    let ((b, b_ruht), (g, g_ruht)) = (raum(true), raum(false));
    wie_die_referenz("Raum", &b, &g);
    assert_eq!(b_ruht, g_ruht, "Raum: ruht() weicht ab");

    let delay = |boese: bool| {
        let mut d = Taktdelay::neu(SR);
        d.setze_tempo(140.0);
        let aus: Vec<(f32, f32)> = (0..LAENGE)
            .map(|n| {
                // Ping-Pong (Vorgabe) speist die Mitte ein: beide Seiten gleich, sonst wäre der Eingang null.
                let x = nan_eingang(n, boese);
                d.schritt(x, x)
            })
            .collect();
        (aus, d.ruht())
    };
    let ((b, b_ruht), (g, g_ruht)) = (delay(true), delay(false));
    wie_die_referenz("Delay", &b, &g);
    assert_eq!(b_ruht, g_ruht, "Delay: ruht() weicht ab");

    let summe = |boese: bool| {
        let mut k = Summenkette::neu(SR);
        assert_eq!(k.preset(&SUMME_DICHT), 0);
        k.setze_aktiv(true);
        let aus: Vec<(f32, f32)> = (0..LAENGE)
            .map(|n| {
                let x = nan_eingang(n, boese);
                k.schritt(x, x)
            })
            .collect();
        (aus, k.ruht())
    };
    let ((b, b_ruht), (g, g_ruht)) = (summe(true), summe(false));
    wie_die_referenz("Summe", &b, &g);
    assert_eq!(b_ruht, g_ruht, "Summe: ruht() weicht ab");
}

/// Der grösste Schritt von Frame zu Frame.
fn groesster_schritt(pcm: &[f32]) -> f32 {
    pcm.windows(2)
        .fold(0.0f32, |a, w| a.max((w[1] - w[0]).abs()))
}

/// Ein Loch: 64 Frames am Stück unter −60 dBFS.
fn hat_loch(pcm: &[f32]) -> bool {
    let mut lauf = 0usize;
    pcm.iter().any(|y| {
        lauf = if y.abs() < 1e-3 { lauf + 1 } else { 0 };
        lauf >= 64
    })
}

/// Die Summenkette schaltet im Lauf ohne Sprung und ohne Loch.
#[test]
fn die_summe_schaltet_im_lauf_ohne_sprung_und_ohne_loch() {
    // 100 Hz: eine Periode 480 Frames, Spitze bei 120 + 480·k.
    let sinus = |n: usize| (n as f32 * 2.0 * std::f32::consts::PI * 100.0 / SR).sin() * 0.5;
    let mut kette = Summenkette::neu(SR);
    assert_eq!(kette.preset(&SUMME_SAUBER), 0);
    let mut aus = Vec::with_capacity(192_000);
    for n in 0..192_000usize {
        match n {
            24_120 | 96_120 => kette.setze_aktiv(true),
            72_120 => kette.setze_aktiv(false),
            // Mitten in der Einblendung (136 Frames Vorlauf, 960 Frames Blende) zurück.
            96_736 => kette.setze_aktiv(false),
            _ => {}
        }
        aus.push(kette.schritt(sinus(n), sinus(n)).0);
    }
    let ruhig = groesster_schritt(&aus[1..24_000]).max(groesster_schritt(&aus[40_000..70_000]));
    let grenze = 1.5 * ruhig;
    let schritt = groesster_schritt(&aus);
    assert!(
        schritt <= grenze,
        "Sprung beim Schalten: {schritt} gegen {ruhig} in den ruhigen Abschnitten"
    );
    assert!(!hat_loch(&aus), "beim Schalten steht ein Loch");
    let an = aus[40_000..70_000]
        .iter()
        .fold(0.0f32, |a, y| a.max(y.abs()));
    assert!(an > 0.6, "die Kette war nicht an: Spitze {an}");
    assert!(
        aus[150_000..]
            .iter()
            .enumerate()
            .all(|(i, y)| y.to_bits() == sinus(150_000 + i).to_bits()),
        "nach dem Ausschalten ist aus nicht bitgleich"
    );
    assert!(kette.ruht(), "nach dem Ausschalten rechnet die Kette noch");
    // Stiller Eingang: sofort, ohne Vorlauf (ruht gleich danach); laufender Eingang: mit Vorlauf (ruht nicht).
    let mut still = Summenkette::neu(SR);
    let mut laut = Summenkette::neu(SR);
    for n in 0..2_000 {
        still.schritt(0.0, 0.0);
        laut.schritt(sinus(n), sinus(n));
    }
    still.setze_aktiv(true);
    laut.setze_aktiv(true);
    assert!(
        still.ruht(),
        "bei stillem Eingang schaltet sie nicht sofort"
    );
    assert!(
        !laut.ruht(),
        "bei laufendem Eingang schaltet sie ohne Vorlauf"
    );
    // Kontrolle: Ein Loch von 136 Frames finden beide Melder.
    let mut alt = aus.clone();
    alt[24_120..24_256].fill(0.0);
    assert!(
        hat_loch(&alt) && groesster_schritt(&alt) > grenze,
        "Kontrolle: die Melder finden ein Loch nicht"
    );
}

/// Nach einem Zugriff des Begrenzers ruht die Summe wieder, in jedem Preset. Sein Gewinn bleibt dabei einen
/// weggerundeten Rest unter eins stehen. Aus dieser Ruhe klingt der nächste Ton Bit für Bit wie nach dem Weiterrechnen.
#[test]
fn die_summe_ruht_nach_einem_zugriff() {
    for werte in [&SUMME_SAUBER, &SUMME_DICHT, &SUMME_HART] {
        // Zwei gleiche Ketten: Die eine steht ab der Ruhe, die andere rechnet weiter.
        let [mut kette, mut weiter] = [(); 2].map(|()| {
            let mut k = Summenkette::neu(SR);
            assert_eq!(k.preset(&werte[..]), 0);
            k.setze_aktiv(true);
            k
        });
        let mut griff = 1.0f32;
        for n in 0..48_000 {
            let x = (n as f32 * 0.02).sin() * 1.4;
            kette.schritt(x, x);
            weiter.schritt(x, x);
            griff = griff.min(kette.abgriff().1);
        }
        assert!(griff < 0.9, "Kontrolle: der Begrenzer griff nicht: {griff}");
        assert!(!kette.ruht(), "Kontrolle: gleich nach dem Ton");
        let mut frames = 0usize;
        while !kette.ruht() {
            kette.schritt(0.0, 0.0);
            weiter.schritt(0.0, 0.0);
            frames += 1;
            if frames.is_multiple_of(480) {
                kette.saeubere();
                weiter.saeubere();
            }
            assert!(frames < 30 * 48_000, "die Summe findet keine Ruhe");
        }
        let (_, gewinn) = kette.abgriff();
        assert!((0.99..=1.0).contains(&gewinn), "{gewinn}");
        for _ in 0..48_000 {
            weiter.schritt(0.0, 0.0);
        }
        for n in 0..4_800 {
            let x = (n as f32 * 0.05).sin() * 0.9;
            let (a, b) = (kette.schritt(x, x), weiter.schritt(x, x));
            assert_eq!(
                (a.0.to_bits(), a.1.to_bits()),
                (b.0.to_bits(), b.1.to_bits())
            );
        }
    }
}

// ── der Mix am Sequenzer ─────────────────────────────────────────────────────

/// Gestellt, noch nicht gestartet.
fn muster() -> Sequenzer {
    let mut seq = Sequenzer::neu(SR);
    seq.setze_bpm(128.0);
    seq.setze_stimmen_zahl(8);
    seq.setze_klang(Stimme::Frei(2), Klangart::Pad);
    for schritt in (0..SCHRITTE).step_by(4) {
        seq.setze_schritt(Stimme::Kick, schritt, true);
    }
    for schritt in [4, 12] {
        seq.setze_schritt(Stimme::Snare, schritt, true);
    }
    for schritt in (2..SCHRITTE).step_by(4) {
        seq.setze_schritt(Stimme::HiHat, schritt, true);
    }
    for schritt in [2, 6, 10, 14] {
        seq.setze_schritt(Stimme::Bass, schritt, true);
    }
    seq.setze_schritt(Stimme::Frei(2), 0, true);
    seq.setze_schritt_gate(0, 16);
    seq
}

/// Ein Regler einer Tafel, über denselben Weg wie der Server: Kennung auflösen, Index schicken.
fn regler(seq: &mut Sequenzer, kennung: &str, wert: f32) {
    let Some((MixKennung::Tafel(baustein, index), tafel)) = mix_kennung_aufloesen(kennung) else {
        panic!("keine Tafelkennung: {kennung}");
    };
    assert!(
        (tafel.min..=tafel.max).contains(&wert),
        "{kennung} = {wert} ausserhalb"
    );
    seq.mix_befehl(MixBefehl::Regler(baustein, index, wert));
}

/// Eine gespielte Taste steht im Takt, wo sie klingt. Nach dem Stopp zählt jede ab sich selbst. Ein geplantes Ereignis
/// stellt seinen Frame weiter selbst.
#[test]
fn eine_taste_steht_im_takt_wo_sie_klingt() {
    let mut seq = Sequenzer::neu(SR);
    seq.setze_bpm(120.0);
    let taste = |seq: &mut Sequenzer| {
        seq.spiele_taste(Stimme::Bass, 48, 1.0, 1);
        seq.frame_im_lauf()
    };
    // Wie der Mixer: erst die Uhr, dann die Lage, dann die Ereignisse des Blocks.
    let block = |seq: &mut Sequenzer, epoche: u32, ab: u64, schlag: f64| {
        seq.ruhe_uhr_vor(480);
        seq.lage_der_zeitlinie(epoche, ab, Some((schlag, ab)));
    };
    assert_eq!(taste(&mut seq), 0, "vor dem ersten Start");
    // Ein Lauf ab Geräteframe 1 000 000; die Kick steht in seinem fünfzigsten Block, 80 Frames nach dessen Anfang.
    let ab = 1_000_000u64;
    block(&mut seq, 1, ab + 23_520, 0.98);
    seq.setze_ereignisframe(ab + 23_600);
    assert_eq!(seq.frame_im_lauf(), 23_600, "ein geplanter Anschlag");
    assert_eq!(taste(&mut seq), 24_000, "die Taste danach");
    // Drei Blöcke Stille: Der Mixer rechnet nichts, nur die Uhr läuft.
    for _ in 0..3 {
        seq.ruhe_uhr_vor(480);
    }
    assert_eq!(taste(&mut seq), 24_000 + 3 * 480, "nach der Stille");
    seq.lauf_endet();
    seq.ruhe_uhr_vor(480);
    assert_eq!(taste(&mut seq), 0, "nach dem Stopp");
    seq.ruhe_uhr_vor(480);
    assert_eq!(taste(&mut seq), 0, "und jede weitere");
    block(&mut seq, 2, ab + 96_000, 2.0);
    assert_eq!(taste(&mut seq), 48_480, "im nächsten Lauf, ab Schlag 3");
}

/// Ein neues Tempo verschiebt den Takt nicht: Am Frame seines Ereignisses steht derselbe Schlag wie davor, ab dort zählt
/// er im neuen Tempo. Dasselbe Tempo noch einmal ändert nichts.
///
/// Kontrolle: Ein Tempobefehl ohne neuen Anker rückt den Schlag.
#[test]
fn ein_neues_tempo_verschiebt_den_takt_nicht() {
    let ab = 1_000_000u64;
    let lauf = || {
        let mut seq = Sequenzer::neu(SR);
        seq.setze_bpm(120.0);
        seq.lage_der_zeitlinie(1, ab, Some((16.0, ab)));
        seq
    };
    // 240 Frames nach dem Anker sind bei 120 BPM ein Hundertstel Schlag, bei 160 dauert ein Schlag 18 000 Frames.
    let mut seq = lauf();
    seq.wende_tempo(160.0, ab + 240);
    assert_eq!(seq.bpm, 160.0);
    assert!((seq.laufschlag(ab + 240) - 16.01).abs() < 1e-12);
    assert!((seq.laufschlag(ab + 240 + 18_000) - 17.01).abs() < 1e-12);
    let anker = seq.lauf_anker;
    seq.wende_tempo(160.0, ab + 9_999);
    assert_eq!(seq.lauf_anker, anker);
    let mut ohne = lauf();
    ohne.setze_bpm(160.0);
    assert!((ohne.laufschlag(ab + 240) - 16.01).abs() > 1e-3);
}

/// Der ganze Mix eingeschaltet: Kick duckt Bass (6 dB), Pad (5 dB) und die Returns (4 dB), Snare in den Raum,
/// Hats ins Delay, Summe „dicht“.
fn mix_an(seq: &mut Sequenzer) {
    seq.mix_befehl(MixBefehl::DuckQuelle(Some(Stimme::Kick)));
    seq.mix_befehl(MixBefehl::DuckTiefe(Some(Stimme::Bass), 6.0));
    seq.mix_befehl(MixBefehl::DuckTiefe(Some(Stimme::Frei(2)), 5.0));
    seq.mix_befehl(MixBefehl::DuckTiefe(None, 4.0));
    seq.mix_befehl(MixBefehl::Send(MixReturn::Raum, Stimme::Snare, 0.3));
    seq.mix_befehl(MixBefehl::Send(MixReturn::Delay, Stimme::HiHat, 0.4));
    regler(seq, "hp.hz", 250.0);
    seq.mix_befehl(MixBefehl::SummePreset(1));
    seq.mix_befehl(MixBefehl::SummeAktiv(true));
}

/// Ein Lauf über `frames`, `saeubere` im Raster `block`. Gibt beide Seiten und den Spurabgriff einer Spur.
fn lauf(
    frames: usize,
    block: usize,
    spur: usize,
    stellen: impl FnOnce(&mut Sequenzer),
) -> (Vec<(f32, f32)>, Vec<f32>) {
    let mut seq = muster();
    stellen(&mut seq);
    seq.starte();
    let mut aus = Vec::with_capacity(frames);
    let mut abgriff = Vec::with_capacity(frames);
    let mut spuren = [0.0f32; MAX_STIMMEN];
    for n in 0..frames {
        if n % block == 0 {
            seq.saeubere();
        }
        aus.push(seq.naechstes_stereo_mit_spuren(Some(&mut spuren)));
        abgriff.push(spuren[spur]);
    }
    (aus, abgriff)
}

fn bits(pcm: &[(f32, f32)]) -> Vec<(u32, u32)> {
    pcm.iter()
        .map(|(l, r)| (l.to_bits(), r.to_bits()))
        .collect()
}

/// Aus ist bitgleich: Alle Regler angefasst, aber nichts eingeschaltet (Quelle ohne Tiefe, Sends auf 0,
/// Return-Hochpass auf 0 Hz, Summe mit Preset, aber aus) gibt Bit für Bit den Lauf ohne jeden Mixbefehl.
/// Kontrolle: Ein einziger Send in den Raum muss den Lauf verändern.
#[test]
fn aus_ist_bit_fuer_bit_der_sequenzer_von_vorher() {
    let (frisch, _) = lauf(FRAMES, 480, 0, |_| {});
    let (angefasst, _) = lauf(FRAMES, 480, 0, |seq| {
        regler(seq, "hall.decaySeconds", 3.0);
        regler(seq, "delay.feedback", 0.5);
        regler(seq, "duck.attackMs", 5.0);
        regler(seq, "hp.slope", 24.0);
        regler(seq, "glue.ratio", 4.0);
        seq.mix_befehl(MixBefehl::DuckQuelle(Some(Stimme::Kick)));
        seq.mix_befehl(MixBefehl::DuckTiefe(Some(Stimme::Bass), 0.0));
        seq.mix_befehl(MixBefehl::Send(MixReturn::Raum, Stimme::Snare, 0.0));
        seq.mix_befehl(MixBefehl::SummePreset(2));
    });
    assert!(
        frisch.iter().any(|(l, _)| l.abs() > 0.01),
        "Voraussetzung: das Muster klingt"
    );
    assert_eq!(bits(&frisch), bits(&angefasst), "aus muss bitgleich sein");
    let (mit_raum, _) = lauf(FRAMES, 480, 0, |seq| {
        seq.mix_befehl(MixBefehl::Send(MixReturn::Raum, Stimme::Snare, 0.3));
    });
    assert_ne!(
        bits(&frisch),
        bits(&mit_raum),
        "Kontrolle: ein Send in den Raum muss etwas ändern"
    );
}

/// Der Ducker senkt die Zielspur um genau ihre Tiefe: Am Spurabgriff des Pads (der Ducker sitzt nach dem
/// Fader, vor dem Abgriff) ist das Verhältnis geduckt/offen in der Mitte des Halts nach dem zweiten Kick
/// `10^(-8/20)`, vor dem Kick 1. Kontrolle: Ohne Quelle duckt nichts, der Abgriff ist bitgleich.
#[test]
fn der_ducker_senkt_die_zielspur_nach_dem_kick() {
    let pad = Stimme::Frei(2).index();
    let frames = 6 * SCHRITT;
    let (_, offen) = lauf(frames, 480, pad, |_| {});
    let (_, geduckt) = lauf(frames, 480, pad, |seq| {
        seq.mix_befehl(MixBefehl::DuckQuelle(Some(Stimme::Kick)));
        seq.mix_befehl(MixBefehl::DuckTiefe(Some(Stimme::Frei(2)), 8.0));
    });
    let verhaeltnis = |von: usize, bis: usize| -> f32 {
        let (mut z, mut n) = (0.0f64, 0.0f64);
        for (g, o) in geduckt[von..bis].iter().zip(&offen[von..bis]) {
            if o.abs() > 1e-3 {
                z += f64::from(g / o);
                n += 1.0;
            }
        }
        assert!(n > 10.0, "Voraussetzung: das Pad klingt in {von}..{bis}");
        (z / n) as f32
    };
    let kick = 4 * SCHRITT;
    let im_halt = verhaeltnis(kick + 600, kick + 700);
    let soll = 10f32.powf(-8.0 / 20.0);
    assert!(
        (im_halt - soll).abs() < 3e-3,
        "im Halt {im_halt}, Soll {soll}"
    );
    let vor_dem_kick = verhaeltnis(kick - 600, kick - 300);
    assert!(
        (vor_dem_kick - 1.0).abs() < 1e-3,
        "vor dem Kick offen: {vor_dem_kick}"
    );
    let (_, ohne_quelle) = lauf(frames, 480, pad, |seq| {
        seq.mix_befehl(MixBefehl::DuckTiefe(Some(Stimme::Frei(2)), 8.0));
    });
    assert!(
        offen
            .iter()
            .zip(&ohne_quelle)
            .all(|(a, b)| a.to_bits() == b.to_bits()),
        "Kontrolle: ohne Quelle darf nichts ducken"
    );
}

/// Pumplänge je Spur am Sequenzer. Eine neue Länge mitten im Loch springt nicht und gilt ab dem nächsten Anschlag;
/// zurück auf 1 ist sie wieder die gemeinsame Kurve. Kontrollen: Länge 1 ausdrücklich gestellt ändert kein Bit,
/// und die lange ändert das Pad.
#[test]
fn eine_spur_pumpt_laenger_als_die_andere() {
    let (pad, bass) = (Stimme::Frei(2), Stimme::Bass);
    let frames = 14 * SCHRITT;
    let pumpt = |seq: &mut Sequenzer| {
        seq.mix_befehl(MixBefehl::DuckQuelle(Some(Stimme::Kick)));
        seq.mix_befehl(MixBefehl::DuckTiefe(Some(pad), 9.0));
        seq.mix_befehl(MixBefehl::DuckTiefe(Some(bass), 9.0));
    };
    let abgriff = |spur: Stimme, laenge: Option<f32>| {
        lauf(frames, 480, spur.index(), |seq| {
            pumpt(seq);
            if let Some(l) = laenge {
                seq.mix_befehl(MixBefehl::DuckLaenge(pad, l));
            }
        })
        .1
    };
    let gleich = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits());
    let kurz = abgriff(pad, None);
    assert!(
        gleich(&kurz, &abgriff(pad, Some(1.0))),
        "Länge 1 ist bitgleich"
    );
    let lang = abgriff(pad, Some(1.8));
    assert!(!gleich(&kurz, &lang), "Kontrolle: das Pad pumpt anders");
    assert!(
        gleich(&abgriff(bass, None), &abgriff(bass, Some(1.8))),
        "der Bass bleibt, wie er war"
    );
    // 180 ms nach der zweiten Kick: Die lange Kurve hält noch mehrere dB unter der gemeinsamen.
    let hier = 4 * SCHRITT + 8_640;
    let laut = |v: &[f32]| {
        v[hier..hier + 480]
            .iter()
            .map(|x| f64::from(x * x))
            .sum::<f64>()
    };
    let db = 10.0 * (laut(&lang) / laut(&kurz)).log10();
    assert!(db < -1.5, "das Pad ist noch unten: {db:.2} dB");

    // Mitten im Loch gestellt und wieder zurück: nirgends ein größerer Schritt als ohne die Hand am Regler.
    let mut seq = muster();
    pumpt(&mut seq);
    seq.starte();
    let mut spuren = [0.0f32; MAX_STIMMEN];
    let mut gezogen = Vec::with_capacity(frames);
    for n in 0..frames {
        if n % 480 == 0 {
            seq.saeubere();
        }
        if n == 4 * SCHRITT + 2_000 {
            seq.mix_befehl(MixBefehl::DuckLaenge(pad, 3.0));
        }
        if n == 8 * SCHRITT + 2_000 {
            seq.mix_befehl(MixBefehl::DuckLaenge(pad, 1.0));
        }
        seq.naechstes_stereo_mit_spuren(Some(&mut spuren));
        gezogen.push(spuren[pad.index()]);
    }
    let bis = 8 * SCHRITT;
    assert!(
        gleich(&kurz[..bis], &gezogen[..bis]),
        "die neue Länge gilt erst ab dem nächsten Anschlag"
    );
    assert!(
        !gleich(&kurz[bis..], &gezogen[bis..]),
        "Kontrolle: ab dort gilt sie"
    );
    assert!(
        groesster_schritt(&gezogen) <= groesster_schritt(&kurz) * 1.05,
        "kein Sprung unter der Hand: {} gegen {}",
        groesster_schritt(&gezogen),
        groesster_schritt(&kurz)
    );
}

/// Der Raum klingt aus, und danach ruht der Sequenzer: eine Snare (breitbandig; der Raum schneidet unter
/// 250 Hz) mit Send 1,0 in den Raum, dann Stopp. Eine Sekunde später klingt die Fahne noch, zehnmal über dem
/// trockenen Rest; nach dem Ausklingen meldet der Sequenzer `ruht()` und der Raum ist wieder umgangen.
/// Kontrolle: derselbe Lauf ohne Send.
#[test]
fn der_raum_klingt_aus_und_der_sequenzer_findet_ruhe() {
    let fahne = |send: f32| -> (f32, Sequenzer) {
        let mut seq = Sequenzer::neu(SR);
        seq.setze_bpm(128.0);
        seq.setze_schritt(Stimme::Snare, 0, true);
        seq.mix_befehl(MixBefehl::Send(MixReturn::Raum, Stimme::Snare, send));
        seq.starte();
        let mut spitze = 0.0f32;
        for n in 0..96_000usize {
            if n % 480 == 0 {
                seq.saeubere();
            }
            if n == 1_000 {
                seq.halte_an();
            }
            let (l, r) = seq.naechstes_stereo();
            if n >= 48_000 {
                spitze = spitze.max(l.abs()).max(r.abs());
            }
        }
        (spitze, seq)
    };
    let (mit, mut seq) = fahne(1.0);
    let (ohne, _) = fahne(0.0);
    assert!(
        mit > 1e-4,
        "die Fahne muss nach einer Sekunde noch klingen: {mit}"
    );
    assert!(
        mit > 10.0 * ohne,
        "Kontrolle: ohne Send bleibt nur der trockene Rest: {ohne} gegen {mit}"
    );
    assert!(!seq.ruht(), "mit Fahne ruht er nicht");
    seq.mix_befehl(MixBefehl::Send(MixReturn::Raum, Stimme::Snare, 0.0));
    let mut frames = 0usize;
    while !seq.ruht() {
        if frames.is_multiple_of(480) {
            seq.saeubere();
        }
        let _ = seq.naechstes_stereo();
        frames += 1;
        assert!(
            frames < 20 * 48_000,
            "der Sequenzer findet nach dem Raum keine Ruhe"
        );
    }
    // Die Umgehung zieht `Mix::saeubere` nach, einmal je Block (Vertrag des Sendbusses). Darum: der
    // nächste Blocktakt.
    seq.saeubere();
    assert!(!seq.mix.raum_an(), "und der Raum ist wieder umgangen");
}

/// Blockweise gleich am Stück: der ganze Mix (Ducker, Raum, Delay, Return-Hochpass, Summe) mit `saeubere` im
/// Raster 128, 480 und 1024 gibt dieselben Werte wie mit einem einzigen `saeubere` je 96 000 Frames (verglichen
/// als Zahl: Die Umgehung eines ausgeklungenen Returns kann -0,0 gegen 0,0 tauschen). Kontrolle: Mit Mix ist
/// es ein anderer Lauf als ohne.
#[test]
fn der_mix_ist_blockweise_gleich_am_stueck() {
    let (am_stueck, _) = lauf(FRAMES, FRAMES, 0, mix_an);
    for block in [128, 480, 1024] {
        let (blockweise, _) = lauf(FRAMES, block, 0, mix_an);
        let abweichung = am_stueck
            .iter()
            .zip(&blockweise)
            .position(|(a, b)| a.0 != b.0 || a.1 != b.1);
        assert_eq!(abweichung, None, "Block {block}: erster abweichender Frame");
    }
    let (ohne, _) = lauf(FRAMES, 480, 0, |_| {});
    assert_ne!(
        bits(&am_stueck),
        bits(&ohne),
        "Kontrolle: der Mix muss etwas ändern"
    );
    let spitze = am_stueck
        .iter()
        .fold(0.0f32, |m, (l, r)| m.max(l.abs()).max(r.abs()));
    assert!(
        spitze.is_finite() && spitze > 0.01,
        "der Mix klingt: {spitze}"
    );
}

/// Die Kennungen: jede Tafelkennung wird aufgelöst, die vier Sonderkennungen ebenso, eine fremde nicht; die Presets
/// heissen wie im Protokoll.
#[test]
fn jede_kennung_wird_aufgeloest() {
    for tafel in [
        &HALL_REGLER[..],
        &DELAY_REGLER[..],
        &DUCK_REGLER[..],
        &HP_REGLER[..],
        &SUMME_REGLER[..],
        &MELINOE_REGLER[..],
        &WEICH_REGLER[..],
        &CLUBFILTER_REGLER[..],
    ] {
        for r in tafel {
            assert!(
                matches!(
                    mix_kennung_aufloesen(r.kennung),
                    Some((MixKennung::Tafel(..), _))
                ),
                "{} nicht aufgelöst",
                r.kennung
            );
        }
    }
    for k in ["duck.depthDb", "duck.source", "send.raum", "send.delay"] {
        assert!(mix_kennung_aufloesen(k).is_some(), "{k} nicht aufgelöst");
    }
    for (k, was, min, max, vorgabe) in [
        (
            "send.glanz",
            MixSpurwert::Send(MixReturn::Glanz),
            0.0,
            1.0,
            0.0,
        ),
        (
            "duck.length",
            MixSpurwert::DuckLaenge,
            DUCK_LAENGE.min,
            DUCK_LAENGE.max,
            1.0,
        ),
        ("spur.pan", MixSpurwert::Pan, -1.0, 1.0, 0.0),
        ("spur.breite", MixSpurwert::Breite, 0.0, 2.0, 1.0),
        ("spur.weite", MixSpurwert::Weite, 0.0, 1.0, 0.0),
        ("spur.pegelDb", MixSpurwert::Zug, -60.0, 6.0, 0.0),
        ("spur.tor", MixSpurwert::Tor, 0.0, 1.0, 1.0),
        ("spur.fuehrt", MixSpurwert::Fuehrt, 0.0, 1.0, 0.0),
        ("spur.vorbei", MixSpurwert::Vorbei, 0.0, 1.0, 0.0),
    ] {
        let (art, r) = mix_kennung_aufloesen(k).unwrap();
        assert_eq!(art, MixKennung::Spur(was), "{k}");
        assert_eq!((r.min, r.max, r.vorgabe), (min, max, vorgabe), "{k}");
    }
    assert!(mix_kennung_aufloesen("hall.gibtEsNicht").is_none());
    assert_eq!(SUMME_PRESETS, ["sauber", "dicht", "hart"]);
}

#[test]
fn der_glanz_ruht_klingt_und_haelt_im_freeze() {
    let mut glanz = Melinoe::neu(SR);
    assert!(glanz.ruht(), "ruht nach neu");
    pruefe_tafel("Glanz", &MELINOE_REGLER, |k, w| glanz.setze(k, w));
    let mut glanz = Melinoe::neu(SR);
    let energie = |glanz: &mut Melinoe, frames: usize| {
        let mut e = 0.0f64;
        for n in 0..frames {
            let (l, r) = glanz.schritt(0.0, 0.0, 0.0, 0.0);
            e += f64::from(l) * f64::from(l) + f64::from(r) * f64::from(r);
            if n % 480 == 0 {
                glanz.saeubere();
            }
        }
        e / frames as f64
    };
    // Rauschen statt eines Sinus: Ein einzelner Ton wandert im gefrorenen Netz zwischen den Moden und schwankt um
    // mehrere dB, ohne zu wachsen; breitbandig gemessen bleibt die Energie stehen.
    let mut saat = 1u32;
    for _ in 0..24_000 {
        saat = saat.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let x = (saat as f32 / u32::MAX as f32 * 2.0 - 1.0) * 0.3;
        glanz.schritt(x, x, x, x);
    }
    glanz.setze("melinoe.freeze", 1.0);
    let _ = energie(&mut glanz, 24_000);
    let frueh = energie(&mut glanz, 48_000);
    let _ = energie(&mut glanz, 8 * 48_000);
    let spaet = energie(&mut glanz, 48_000);
    assert!(frueh > 1e-9, "die Fahne klingt: {frueh:.3e}");
    let db = 10.0 * (spaet / frueh).log10();
    assert!(db.abs() < 3.0, "Freeze hält über acht Sekunden: {db:.2} dB");
    assert!(!glanz.ruht(), "gefroren ruht er nicht");
    // Kontrolle: aufgetaut klingt dieselbe Fahne ab.
    glanz.setze("melinoe.freeze", 0.0);
    glanz.setze("melinoe.decaySeconds", 2.0);
    let _ = energie(&mut glanz, 4 * 48_000);
    let danach = energie(&mut glanz, 48_000);
    assert!(
        10.0 * (danach / frueh).log10() < -40.0,
        "Kontrolle: ohne Freeze klingt sie aus ({danach:.3e} gegen {frueh:.3e})"
    );
}

fn glanz_an(seq: &mut Sequenzer) {
    mix_an(seq);
    regler(seq, "melinoe.shimmer", 0.7);
    regler(seq, "melinoe.sparkle", 0.6);
    regler(seq, "melinoe.duckDb", 9.0);
    seq.mix_befehl(MixBefehl::Send(MixReturn::Glanz, Stimme::Frei(2), 0.5));
    seq.mix_befehl(MixBefehl::Send(MixReturn::Glanz, Stimme::Snare, 0.3));
}

/// Mit Send wirkt er, und in Blöcken zu 1, 31, 128, 480 und 1024 gibt er dieselben Werte wie am Stück.
#[test]
fn der_glanz_ist_aus_bitgleich_und_blockweise_gleich() {
    const N: usize = 48_000;
    let (gestern, _) = lauf(N, 480, 0, mix_an);
    let (nur_regler, _) = lauf(N, 480, 0, |seq| {
        mix_an(seq);
        regler(seq, "melinoe.shimmer", 1.0);
        regler(seq, "melinoe.decaySeconds", 20.0);
        regler(seq, "melinoe.freeze", 1.0);
    });
    assert_eq!(bits(&gestern), bits(&nur_regler), "ohne Send kein Bit");
    let (am_stueck, _) = lauf(N, N, 0, glanz_an);
    assert_ne!(
        bits(&gestern),
        bits(&am_stueck),
        "Kontrolle: mit Send wirkt er"
    );
    for block in [1, 31, 128, 480, 1024] {
        let (blockweise, _) = lauf(N, block, 0, glanz_an);
        let abweichung = am_stueck
            .iter()
            .zip(&blockweise)
            .position(|(a, b)| a.0 != b.0 || a.1 != b.1);
        assert_eq!(abweichung, None, "Block {block}: erster abweichender Frame");
    }
}

/// Nach dem Zufahren des Sends klingt der Glanz aus, ist wieder umgangen, und der Sequenzer findet Ruhe.
#[test]
fn der_glanz_findet_ruhe() {
    let mut seq = muster();
    regler(&mut seq, "melinoe.decaySeconds", 2.0);
    seq.mix_befehl(MixBefehl::Send(MixReturn::Glanz, Stimme::Snare, 0.6));
    seq.starte();
    for n in 0..48_000 {
        if n % 480 == 0 {
            seq.saeubere();
        }
        let _ = seq.naechstes_stereo();
    }
    assert!(seq.mix.glanz_an());
    seq.halte_an();
    seq.mix_befehl(MixBefehl::Send(MixReturn::Glanz, Stimme::Snare, 0.0));
    let mut frames = 0usize;
    while !seq.ruht() {
        if frames.is_multiple_of(480) {
            seq.saeubere();
        }
        let _ = seq.naechstes_stereo();
        frames += 1;
        assert!(frames < 30 * 48_000, "der Sequenzer findet keine Ruhe");
    }
    seq.saeubere();
    assert!(!seq.mix.glanz_an(), "und der Glanz ist wieder umgangen");
}

/// Ein Stück mit Hall, Echo und Glanz findet nach dem Stopp Ruhe, ohne dass jemand die Sends zudreht: Sonst rechnet
/// die Engine im Leerlauf weiter, bis die App zugeht. Danach klingt der nächste Schlag mit seinem ganzen Hall.
/// Kontrollen: Gleich nach dem Stopp und unter einer laufenden Sendrampe ruht nichts.
#[test]
fn offene_sends_halten_nach_dem_stopp_niemanden_wach() {
    let ausklingen = |seq: &mut Sequenzer| -> usize {
        let mut frames = 0usize;
        while !seq.ruht() {
            if frames.is_multiple_of(480) {
                seq.saeubere();
            }
            let _ = seq.naechstes_stereo();
            frames += 1;
            assert!(frames < 30 * 48_000, "der Sequenzer findet keine Ruhe");
        }
        frames
    };
    // Die lauteste Stelle der Fahne, eine halbe bis eine Sekunde nach dem Start eines Schlags.
    let fahne = |seq: &mut Sequenzer| -> f32 {
        seq.starte();
        let mut spitze = 0.0f32;
        for n in 0..48_000usize {
            if n % 480 == 0 {
                seq.saeubere();
            }
            if n == 1_000 {
                seq.halte_an();
            }
            let (l, r) = seq.naechstes_stereo();
            if n >= 24_000 {
                spitze = spitze.max(l.abs()).max(r.abs());
            }
        }
        spitze
    };
    for weg in [MixReturn::Raum, MixReturn::Delay, MixReturn::Glanz] {
        let mut seq = Sequenzer::neu(SR);
        seq.setze_bpm(128.0);
        seq.setze_schritt(Stimme::Snare, 0, true);
        regler(&mut seq, "melinoe.decaySeconds", 2.0);
        seq.mix_befehl(MixBefehl::Send(weg, Stimme::Snare, 0.8));
        assert!(
            !seq.ruht(),
            "{weg:?}: Kontrolle, die Rampe des Sends läuft noch"
        );
        let _ = ausklingen(&mut seq);
        let zuerst = fahne(&mut seq);
        assert!(!seq.ruht(), "{weg:?}: Kontrolle, die Fahne klingt noch");
        assert!(ausklingen(&mut seq) > 480, "{weg:?}");
        let danach = fahne(&mut seq);
        assert!(
            zuerst > 1e-4 && (0.5..2.0).contains(&(danach / zuerst)),
            "{weg:?}: nach der Ruhe klingt der Schlag wie vorher: {zuerst} und {danach}"
        );
    }
}

/// Ein geladenes Stück mit gestelltem Hall und Echo ruht, bevor jemand auf Start drückt: Seine Regler fahren ihre
/// letzte Rampe zu Ende, danach rechnet niemand mehr.
#[test]
fn gestellte_raeume_ruhen_im_stand() {
    let regale: [(MixReturn, &[(&str, f32)]); 3] = [
        (
            MixReturn::Raum,
            &[
                ("hall.decaySeconds", 2.4),
                ("hall.lowCutHz", 320.0),
                ("hall.predelayMs", 24.0),
                ("hall.width", 1.2),
                ("hall.levelDb", -3.0),
            ],
        ),
        (
            MixReturn::Delay,
            &[
                ("delay.fbHighPassHz", 320.0),
                ("delay.fbLowPassHz", 6_500.0),
                ("delay.feedback", 0.38),
                ("delay.timeBeats", 0.75),
                ("delay.levelDb", -3.0),
            ],
        ),
        (
            MixReturn::Glanz,
            &[
                ("melinoe.decaySeconds", 7.0),
                ("melinoe.lowCutHz", 350.0),
                ("melinoe.shimmer", 0.4),
            ],
        ),
    ];
    for (weg, werte) in regale {
        let mut seq = Sequenzer::neu(SR);
        for (kennung, wert) in werte {
            regler(&mut seq, kennung, *wert);
        }
        seq.mix_befehl(MixBefehl::Send(weg, Stimme::Snare, 0.25));
        assert!(!seq.ruht(), "{weg:?}: Kontrolle, die Rampen laufen noch");
        let mut frames = 0usize;
        while !seq.ruht() {
            if frames.is_multiple_of(480) {
                seq.saeubere();
            }
            let _ = seq.naechstes_stereo();
            frames += 1;
            assert!(frames < 3 * 48_000, "{weg:?}: im Stand findet nichts Ruhe");
        }
    }
}

/// Der Tiefenschnitt der Rückwege geht wieder ganz aus: Nach „aus“ reicht er Bit für Bit durch.
#[test]
fn der_tiefenschnitt_geht_wieder_ganz_aus() {
    for fs in [44_100.0f32, 48_000.0, 96_000.0] {
        let mut hp = Hochpass::neu(fs);
        assert!(hp.setze("hp.hz", 300.0));
        for _ in 0..fs as usize {
            hp.schritt(0.0, 0.0);
        }
        assert_ne!(hp.schritt(0.5, -0.25), (0.5, -0.25), "Kontrolle");
        assert!(hp.setze("hp.hz", 0.0));
        for _ in 0..fs as usize {
            hp.schritt(0.0, 0.0);
        }
        assert_eq!(hp.schritt(0.5, -0.25), (0.5, -0.25), "{fs} Hz");
        assert!(hp.ruht(), "{fs} Hz");
    }
}

/// 0 dB und offen ist kein Zug: dieselben Bits wie ohne Befehl, auch nach Zu und wieder Auf vor dem Start.
/// Kontrolle: −6 dB ändern den Lauf, und die Spur wird um genau 6 dB leiser.
#[test]
fn der_zug_ist_auf_der_vorgabe_bitgleich() {
    const N: usize = 48_000;
    let bass = Stimme::Bass.index();
    let (ohne, bass_ohne) = lauf(N, 480, bass, mix_an);
    let (vorgabe, _) = lauf(N, 480, bass, |seq| {
        mix_an(seq);
        seq.mix_befehl(MixBefehl::Zug(Stimme::Bass, -12.0));
        seq.mix_befehl(MixBefehl::Tor(Stimme::Bass, false));
        seq.mix_befehl(MixBefehl::Zug(Stimme::Bass, 0.0));
        seq.mix_befehl(MixBefehl::Tor(Stimme::Bass, true));
        seq.mix_befehl(MixBefehl::Breite(Stimme::Bass, 1.0));
    });
    assert_eq!(bits(&ohne), bits(&vorgabe));
    let (leiser, bass_leiser) = lauf(N, 480, bass, |seq| {
        mix_an(seq);
        seq.mix_befehl(MixBefehl::Zug(Stimme::Bass, -6.0));
    });
    assert_ne!(bits(&ohne), bits(&leiser), "Kontrolle");
    let quadrat = |x: &[f32]| x.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>();
    let ab = N / 2;
    let db = 10.0 * (quadrat(&bass_leiser[ab..]) / quadrat(&bass_ohne[ab..])).log10();
    assert!((db + 6.0).abs() < 0.6, "der Bass ist {db:.2} dB leiser");
}

#[test]
fn eine_stumme_kick_pumpt_weiter() {
    const N: usize = 48_000;
    let (kick, bass) = (Stimme::Kick.index(), Stimme::Bass.index());
    let stumm = |seq: &mut Sequenzer| {
        mix_an(seq);
        seq.mix_befehl(MixBefehl::Tor(Stimme::Kick, false));
    };
    let (_, kick_stumm) = lauf(N, 480, kick, stumm);
    let (_, kick_offen) = lauf(N, 480, kick, mix_an);
    let spitze = |x: &[f32]| x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert_eq!(
        spitze(&kick_stumm),
        0.0,
        "stumm ist still, vom ersten Frame an"
    );
    assert!(spitze(&kick_offen) > 0.01, "Kontrolle: offen klingt sie");
    // Der Bass vor der Summe: Bit für Bit derselbe, weil die Kurve der Kick weiterläuft. Die Summenkette
    // (Ausgleich) misst die ganze Summe, darum ohne sie.
    let ohne_summe = |seq: &mut Sequenzer, tor: bool| {
        mix_an(seq);
        // Der Bass kommt zwei Sechzehntel nach der Kick; mit der Vorgabe wäre die Kurve dort schon wieder offen.
        regler(seq, "duck.releaseMs", 600.0);
        seq.mix_befehl(MixBefehl::SummeAktiv(false));
        seq.mix_befehl(MixBefehl::Tor(Stimme::Kick, tor));
    };
    let (_, bass_offen) = lauf(N, 480, bass, |s| ohne_summe(s, true));
    let (_, bass_stumm) = lauf(N, 480, bass, |s| ohne_summe(s, false));
    let gleich = |a: &[f32], b: &[f32]| {
        a.iter()
            .zip(b)
            .map(|(x, y)| (x - y).abs())
            .fold(0.0f32, f32::max)
    };
    assert!(spitze(&bass_offen) > 0.01);
    assert!(gleich(&bass_offen, &bass_stumm) <= 1e-6 * spitze(&bass_offen));
    let (_, bass_ungeduckt) = lauf(N, 480, bass, |s| {
        ohne_summe(s, true);
        s.mix_befehl(MixBefehl::DuckQuelle(None));
    });
    assert!(
        gleich(&bass_offen, &bass_ungeduckt) > 0.05 * spitze(&bass_offen),
        "Kontrolle: ohne Quelle pumpt nichts"
    );
}

/// Im Klang fährt das Tor, es springt nicht: mitten in einem gehaltenen Pad geschlossen, ist der grösste Schritt
/// von Frame zu Frame nicht grösser als im offenen Pad, und nach 100 ms ist es still. Der Verlauf zu/offen fällt in
/// kleinen Schritten von eins auf null; ein harter Schnitt wäre ein Schritt von eins.
#[test]
fn das_tor_faehrt_statt_zu_springen() {
    let pad = Stimme::Frei(2);
    let laufe = |schliesse: bool| {
        let mut seq = muster();
        seq.starte();
        let mut spuren = [0.0f32; MAX_STIMMEN];
        let mut aus = Vec::new();
        for n in 0..36_000usize {
            if n % 480 == 0 {
                seq.saeubere();
            }
            if schliesse && n == 24_000 {
                seq.mix_befehl(MixBefehl::Tor(pad, false));
            }
            let _ = seq.naechstes_stereo_mit_spuren(Some(&mut spuren));
            aus.push(spuren[pad.index()]);
        }
        aus
    };
    let schritt = |x: &[f32]| {
        x.windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0f32, f32::max)
    };
    let (offen, zu) = (laufe(false), laufe(true));
    assert_eq!(offen[..24_000], zu[..24_000], "bis zum Griff gleich");
    let laut = offen[24_000..28_800]
        .iter()
        .fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(laut > 1e-3, "das Pad klingt an der Stelle: {laut}");
    assert!(schritt(&zu[23_990..28_800]) <= 1.05 * schritt(&offen[23_000..28_800]));
    assert!(
        zu[28_800..].iter().all(|v| v.abs() < 1e-3 * laut),
        "nach 100 ms still"
    );
    let verlauf: Vec<f32> = (24_000..28_800)
        .filter(|&n| offen[n].abs() > 1e-3 * laut)
        .map(|n| zu[n] / offen[n])
        .collect();
    assert!(verlauf[0] > 0.9 && verlauf[verlauf.len() - 1] < 0.01);
    assert!(
        verlauf.windows(2).all(|w| w[1] <= w[0] + 1e-3),
        "das Tor schliesst nur"
    );
    assert!(
        schritt(&verlauf) < 0.1,
        "grösster Schritt {}",
        schritt(&verlauf)
    );
}

/// Gemessen wird nur auf Wunsch, und die Messung ändert kein Bit. Eingeschaltet trägt jede klingende Spur ihre
/// Spitze, die Wege Raum, Delay, Glanz, Summe, Duck und Weich die ihre; danach fallen sie zurück.
#[test]
fn gemessen_wird_nur_auf_wunsch() {
    // Lang genug für das erste Echo der Hats im Delay.
    const N: usize = 72_000;
    let laufe = |an: bool| {
        let mut seq = muster();
        glanz_an(&mut seq);
        seq.mix_befehl(MixBefehl::Fuehrt(Stimme::Kick, true));
        seq.mixmessung_an(an);
        seq.starte();
        let mut aus = Vec::with_capacity(N);
        for n in 0..N {
            if n % 480 == 0 {
                seq.saeubere();
            }
            aus.push(seq.naechstes_stereo());
        }
        let mut spuren = [0.0f32; MAX_STIMMEN];
        let mut wege = [0.0f32; MESSWEGE];
        seq.mixmessung_ablesen(0.5, |platz, wert| match platz {
            Messplatz::Spur(i) => spuren[i] = wert,
            Messplatz::Weg(i) => wege[i] = wert,
        });
        let mut zweite = [0.0f32; MESSWEGE];
        seq.mixmessung_ablesen(0.5, |platz, wert| {
            if let Messplatz::Weg(i) = platz {
                zweite[i] = wert;
            }
        });
        (aus, spuren, wege, zweite)
    };
    let (aus, spuren, wege, zweite) = laufe(true);
    let (still, stumm, leer, _) = laufe(false);
    assert_eq!(bits(&aus), bits(&still), "die Messung ändert kein Bit");
    for s in [Stimme::Kick, Stimme::Snare, Stimme::HiHat, Stimme::Bass] {
        assert!(spuren[s.index()] > 1e-3, "{s:?}: {}", spuren[s.index()]);
    }
    assert_eq!(
        spuren[Stimme::Frei(3).index()],
        0.0,
        "eine stumme Spur misst null"
    );
    assert!(wege.iter().all(|w| *w > 1e-4), "{wege:?}");
    assert!(
        (zweite[3] - 0.5 * wege[3]).abs() < 1e-6,
        "Rückfall um die Hälfte"
    );
    assert_eq!(
        (stumm, leer),
        ([0.0; MAX_STIMMEN], [0.0; MESSWEGE]),
        "Kontrolle: aus misst nichts"
    );
}

/// Die gemeldete Höhe des Pumpens geht mit dem Ton auf, nicht mit den Pegeln: Je Block abgelesen wie im Callback bleibt
/// sie bei der Kurve selbst.
#[test]
fn die_hoehe_des_pumpens_haengt_dem_ton_nicht_nach() {
    const BLOCK: usize = 480;
    let mut seq = muster();
    mix_an(&mut seq);
    regler(&mut seq, "duck.releaseMs", 190.0);
    seq.mixmessung_an(true);
    seq.starte();
    let mut kurve = Duckkurve::neu(SR);
    assert!(kurve.setze("duck.releaseMs", 190.0));
    kurve.anschlag(127);
    let rest = 1.0 - BLOCK as f32 / (SR * 0.14);
    let (mut weitester, mut wie_pegel, mut am_ende) = (0.0f32, 0.0f32, 0.0f32);
    // Die erste Kick und ihr ganzer Rückweg: 207 ms, die nächste kommt nach 469 ms.
    for block in 0..40 {
        let mut wahr = 0.0f32;
        for _ in 0..BLOCK {
            seq.naechstes_stereo();
            wahr = wahr.max(kurve.naechstes());
        }
        let mut gemeldet = f32::NAN;
        seq.mixmessung_ablesen(rest, |platz, wert| {
            if platz == Messplatz::Weg(4) {
                gemeldet = wert;
            }
        });
        weitester = weitester.max((gemeldet - wahr).abs());
        wie_pegel = wahr.max(wie_pegel * rest);
        if block == 20 {
            am_ende = wie_pegel;
        }
    }
    assert!(weitester < 0.05, "die Anzeige hinkt um {weitester} nach");
    assert!(
        am_ende > 0.2,
        "Kontrolle: mit 140 ms steht sie bei {am_ende}"
    );
}

/// Der Raum weicht der führenden Spur um genau seine Tiefe: die Snare im Raum, das Pad führt (+6 dB, damit es
/// sicher über der Schwelle steht) mit langer Rückkehr. Der nasse Anteil — der Lauf ohne Send abgezogen — liegt nach
/// dem Anstieg zwölf dB tiefer. Bitgleich bleibt alles, solange nur eines von beiden gestellt ist: Führung ohne
/// Tiefe, Tiefe ohne Führung, und eine führende Spur mit geschlossenem Tor.
#[test]
fn der_raum_weicht_der_fuehrenden_spur() {
    let pad = Stimme::Frei(2);
    let laufe = |send: f32, tiefe: f32, fuehrt: bool, tor: bool| -> Vec<(f32, f32)> {
        lauf(FRAMES, 480, 0, |seq| {
            seq.mix_befehl(MixBefehl::Zug(pad, 6.0));
            seq.mix_befehl(MixBefehl::Tor(pad, tor));
            seq.mix_befehl(MixBefehl::Send(MixReturn::Raum, Stimme::Snare, send));
            regler(seq, "weich.raumDb", tiefe);
            regler(seq, "weich.rueckkehrMs", 3_000.0);
            seq.mix_befehl(MixBefehl::Fuehrt(pad, fuehrt));
        })
        .0
    };
    let nass = |a: &[(f32, f32)], b: &[(f32, f32)]| -> f64 {
        let von = 12 * SCHRITT + 4_800;
        a[von..von + 9_600]
            .iter()
            .zip(&b[von..von + 9_600])
            .map(|(x, y)| f64::from(x.0 - y.0).powi(2) + f64::from(x.1 - y.1).powi(2))
            .sum::<f64>()
    };
    let trocken = laufe(0.0, 0.0, false, true);
    let offen = laufe(0.6, 0.0, false, true);
    let gewichen = laufe(0.6, 12.0, true, true);
    let voll = nass(&offen, &trocken);
    assert!(voll > 1e-6, "der Raum klingt: {voll:.3e}");
    let db = 10.0 * (nass(&gewichen, &trocken) / voll).log10();
    assert!((-12.5..-10.0).contains(&db), "gewichen um {db:.2} dB");
    assert_eq!(
        bits(&offen),
        bits(&laufe(0.6, 0.0, true, true)),
        "Führung ohne Tiefe"
    );
    assert_eq!(
        bits(&offen),
        bits(&laufe(0.6, 12.0, false, true)),
        "Tiefe ohne Führung"
    );
    assert_eq!(
        bits(&laufe(0.6, 0.0, false, false)),
        bits(&laufe(0.6, 12.0, true, false)),
        "eine stumme Spur führt nicht"
    );
}

#[test]
fn nach_dem_weichen_findet_der_sequenzer_ruhe() {
    let mut seq = muster();
    regler(&mut seq, "weich.raumDb", 12.0);
    for spur in [Stimme::Kick, Stimme::Snare, Stimme::Bass] {
        seq.mix_befehl(MixBefehl::Fuehrt(spur, true));
    }
    seq.starte();
    for n in 0..24_000usize {
        if n % 480 == 0 {
            seq.saeubere();
        }
        let _ = seq.naechstes_stereo();
    }
    seq.halte_an();
    let _ = seq.naechstes_stereo();
    assert!(!seq.ruht(), "Kontrolle: das Weichen läuft noch");
    let mut frames = 0usize;
    while !seq.ruht() {
        if frames.is_multiple_of(480) {
            seq.saeubere();
        }
        let _ = seq.naechstes_stereo();
        frames += 1;
        assert!(frames < 10 * 48_000, "keine Ruhe nach dem Weichen");
    }
}

/// Alles im [`muster`] außer der Kick.
const REST: [Stimme; 4] = [Stimme::Snare, Stimme::HiHat, Stimme::Bass, Stimme::Frei(2)];

/// In der Mitte gibt es ihn nicht: Resonanz und Biss verstellt, die Wege vertauscht und eine Ansicht, die zusieht,
/// ändern kein Bit. Kontrolle: Ein Dreh am Griff ist ein anderer Lauf.
#[test]
fn der_clubfilter_ist_in_der_mitte_bitgleich() {
    let (ohne, _) = lauf(FRAMES, 480, 0, mix_an);
    let laufe = |position: f32, zusehen: bool| {
        lauf(FRAMES, 480, 0, |seq| {
            mix_an(seq);
            regler(seq, "clubfilter.resonanz", 1.0);
            regler(seq, "clubfilter.bissDb", 24.0);
            seq.mix_befehl(MixBefehl::Vorbei(Stimme::Bass, true));
            seq.mix_befehl(MixBefehl::Vorbei(Stimme::Kick, false));
            regler(seq, "clubfilter.position", position);
            seq.live_ohne_kick(zusehen);
        })
        .0
    };
    assert_eq!(bits(&ohne), bits(&laufe(0.0, false)));
    assert_eq!(
        bits(&ohne),
        bits(&laufe(0.0, true)),
        "zusehen ändert nichts"
    );
    assert_ne!(bits(&ohne), bits(&laufe(-0.4, false)), "Kontrolle");
}

/// Die Kick steht, der Rest fährt: Allein ist sie Wert für Wert die ungefilterte, zusammen ist es ihre Summe mit dem
/// gefilterten Rest, samt dessen Raum. Zugedreht verliert der Rest seine Höhen, die Kick keine. Kontrolle: Durch
/// den Filter geschickt klingt auch die Kick anders.
#[test]
fn die_kick_steht_und_der_rest_faehrt() {
    let laufe = |position: f32, kick: bool, rest: bool, hindurch: bool| {
        lauf(FRAMES, 480, 0, |seq| {
            seq.mix_befehl(MixBefehl::Send(MixReturn::Raum, Stimme::Snare, 0.4));
            regler(seq, "clubfilter.position", position);
            seq.mix_befehl(MixBefehl::Vorbei(Stimme::Kick, !hindurch));
            seq.mix_befehl(MixBefehl::Tor(Stimme::Kick, kick));
            for spur in REST {
                seq.mix_befehl(MixBefehl::Tor(spur, rest));
            }
        })
        .0
    };
    let kick = laufe(0.0, true, false, false);
    for position in [-0.6, 0.6] {
        assert!(
            laufe(position, true, false, false) == kick,
            "{position}: die Kick läuft nicht unverändert vorbei"
        );
        let rest = laufe(position, false, true, false);
        let zusammen = laufe(position, true, true, false);
        let abstand = zusammen
            .iter()
            .zip(kick.iter().zip(&rest))
            .map(|(z, (k, r))| (z.0 - k.0 - r.0).abs().max((z.1 - k.1 - r.1).abs()))
            .fold(0.0f32, f32::max);
        assert!(abstand < 2e-6, "{position}: {abstand}");
    }
    // Die Höhen über 4 kHz, hinter einem Hochpass achter Ordnung. Ein bloßer Unterschied benachbarter Werte misst hier
    // das Falsche: Bei −0,6 liegt die Grenze auf 700 Hz, und dort hebt die Resonanz um 10 dB an, was Bass und Pad tragen.
    let hoehen = |pcm: &[(f32, f32)]| {
        let k = SvfKoeffizienten::hochpass(48_000.0, 4_000.0, Q_NEUTRAL);
        let mut stufen = [Svf::neu(); 4];
        pcm.iter()
            .map(|y| f64::from(stufen.iter_mut().fold(y.0, |y, s| s.schritt(y, &k))).powi(2))
            .sum::<f64>()
    };
    let offen = hoehen(&laufe(0.0, false, true, false));
    let zu = hoehen(&laufe(-0.6, false, true, false));
    assert!(zu < 1e-3 * offen, "zugedreht: {zu:.3e} gegen {offen:.3e}");
    assert!(
        laufe(-0.6, true, false, true) != kick,
        "Kontrolle: durch den Filter klingt die Kick anders"
    );
}

/// Er fährt los und kehrt zurück, ohne zu springen: mitten in einem gehaltenen Pad gedreht, das Pad daran vorbei
/// geschickt und wieder hindurch, dann zurück in die Mitte. Dort ist es wieder Bit für Bit der Lauf ohne Filter. Ein
/// harter Schnitt wäre rund das Zwanzigfache des größten Schritts im Pad.
#[test]
fn der_clubfilter_faehrt_los_und_kehrt_zurueck() {
    let pad = Stimme::Frei(2);
    let laufe = |drehen: bool| {
        let mut seq = muster();
        for spur in [Stimme::Kick, Stimme::Snare, Stimme::HiHat, Stimme::Bass] {
            seq.mix_befehl(MixBefehl::Tor(spur, false));
        }
        seq.starte();
        let mut aus = Vec::with_capacity(72_000);
        for n in 0..72_000usize {
            if n % 480 == 0 {
                seq.saeubere();
            }
            match n {
                _ if !drehen => {}
                12_000 => regler(&mut seq, "clubfilter.position", -0.5),
                24_000 => seq.mix_befehl(MixBefehl::Vorbei(pad, true)),
                36_000 => seq.mix_befehl(MixBefehl::Vorbei(pad, false)),
                48_000 => regler(&mut seq, "clubfilter.position", 0.0),
                _ => {}
            }
            aus.push(seq.naechstes_stereo().0);
        }
        aus
    };
    let (ohne, mit) = (laufe(false), laufe(true));
    assert_eq!(ohne[..12_000], mit[..12_000], "bis zum Griff gleich");
    let gleich = |ab: usize, bis: usize| {
        ohne[ab..bis]
            .iter()
            .zip(&mit[ab..bis])
            .all(|(a, b)| a.to_bits() == b.to_bits())
    };
    assert!(gleich(62_000, 72_000), "zurück in der Mitte");
    assert!(!gleich(20_000, 24_000), "Kontrolle: dazwischen filtert er");
    let (ruhig, bewegt) = (
        groesster_schritt(&ohne[10_000..]),
        groesster_schritt(&mit[10_000..]),
    );
    assert!(bewegt < 3.0 * ruhig, "{bewegt} gegen {ruhig}");
}

/// Auf der Eins, auf den Frame genau: Eine wartende Stellung klingt wie ein Dreh, der genau auf dem Schlag kommt,
/// auch mitten im Block. Wer dazwischen dreht, hebt das Warten auf; ohne Uhr gilt sie sofort. Kontrolle: Ein Frame
/// daneben klingt anders.
#[test]
fn die_stellung_wartet_auf_den_frame_genau() {
    // 128 BPM bei 48 kHz: Ein Schlag sind 22 500 Frames, ein Takt 90 000.
    let laufe = |stellen: &dyn Fn(usize, &mut Sequenzer)| -> Vec<(u32, u32)> {
        let mut seq = muster();
        regler(&mut seq, "clubfilter.position", -0.5);
        seq.starte();
        (0..100_000usize)
            .map(|n| {
                stellen(n, &mut seq);
                if n % 480 == 0 {
                    seq.lage_des_rasters();
                    seq.saeubere();
                }
                let (l, r) = seq.naechstes_stereo();
                (l.to_bits(), r.to_bits())
            })
            .collect()
    };
    let von_hand = |frame: usize| {
        laufe(&|n, seq| {
            if n == frame {
                regler(seq, "clubfilter.position", 0.0);
            }
        })
    };
    let wartend = |schlaege: u8| {
        laufe(&|n, seq| {
            if n == 48_000 {
                seq.mix_befehl(MixBefehl::StellungAb(schlaege, 0.0));
            }
        })
    };
    let auf_der_eins = wartend(4);
    assert!(auf_der_eins == von_hand(90_000), "nicht auf der Eins");
    assert!(auf_der_eins != von_hand(90_001), "Kontrolle");
    assert!(wartend(1) == von_hand(67_500), "nicht auf dem Schlag");
    let aufgehoben = laufe(&|n, seq| match n {
        48_000 => seq.mix_befehl(MixBefehl::StellungAb(4, 0.0)),
        60_000 => regler(seq, "clubfilter.position", -0.5),
        _ => {}
    });
    assert!(
        aufgehoben == laufe(&|_, _| {}),
        "die Hand hebt es nicht auf"
    );

    let ohne_uhr = |wartet: bool| -> Vec<(f32, f32)> {
        let mut seq = muster();
        if wartet {
            seq.mix_befehl(MixBefehl::StellungAb(4, -0.5));
        } else {
            regler(&mut seq, "clubfilter.position", -0.5);
        }
        seq.lage_des_rasters();
        seq.starte();
        (0..4_800).map(|_| seq.naechstes_stereo()).collect()
    };
    assert_eq!(bits(&ohne_uhr(true)), bits(&ohne_uhr(false)));
}

/// Die Hand gewinnt gegen die Fahrt des Musters: Solange sie greift, auch über den Schleifenpunkt; lässt sie los,
/// führt die Fahrt nach einer kurzen Blende wieder; mit „Fahrt aus“ hält ihr Wert, bis der neue Plan kommt. Und „Mitte auf
/// 1“ gilt auf der Eins, auf der auch die Schleife umläuft. Kontrolle: Ohne Griff (der Agent dreht einmal) führt nach
/// dem Schleifenpunkt wieder die Fahrt.
#[test]
fn die_hand_am_clubfilter_gewinnt() {
    use crate::commands::FahrtAus;
    const SCHLEIFE: usize = 90_000;
    let herkunft = Herkunft {
        muster: 1,
        auftrag: 7,
        lage: Herkunft::lage(0, 0),
    };
    let fahrt = |seq: &mut Sequenzer| {
        let stehend = FxStrecke {
            log: false,
            kurve: crate::projekt::planung::FAHRT_LINEAR,
            frames: 0,
            von: -0.6,
            bis: -0.6,
            t0: 1.0,
            t1: 1.0,
        };
        seq.starte_clubfahrt(0, stehend, herkunft);
    };
    let laufe = |mit_fahrt: bool, tun: &dyn Fn(usize, &mut Sequenzer)| -> Vec<f32> {
        let mut seq = muster();
        seq.sieh_auftrag(7);
        seq.starte();
        (0..130_000usize)
            .map(|n| {
                if n == 0 || n == SCHLEIFE {
                    seq.schleife_von_vorn();
                    if mit_fahrt || n == 0 {
                        fahrt(&mut seq);
                    }
                }
                tun(n, &mut seq);
                if n % 480 == 0 {
                    seq.lage_des_rasters();
                    seq.saeubere();
                }
                seq.naechstes_stereo().0
            })
            .collect()
    };
    let hand = |seq: &mut Sequenzer, wert: f32, griff: Option<bool>, aus: FahrtAus| {
        seq.mix_befehl(MixBefehl::Clubgriff(0, wert, griff, aus));
    };
    let abstand = |a: &[f32], b: &[f32], ab: usize| {
        a[ab..]
            .iter()
            .zip(&b[ab..])
            .fold(0.0f32, |m, (x, y)| m.max((x - y).abs()))
    };
    let greift = |n: usize, seq: &mut Sequenzer| {
        if n == 48_000 {
            hand(seq, 0.4, Some(true), FahrtAus::NEIN);
        }
    };
    let (gegriffen, soll) = (laufe(true, &greift), laufe(false, &greift));
    assert_eq!(gegriffen, soll, "der Griff hält über den Schleifenpunkt");
    let einmal = laufe(true, &|n, seq| {
        if n == 48_000 {
            hand(seq, 0.4, None, FahrtAus::NEIN);
        }
    });
    assert_eq!(einmal[..SCHLEIFE], soll[..SCHLEIFE], "bis dahin dasselbe");
    let unberuehrt = laufe(true, &|_, _| {});
    assert!(
        abstand(&einmal, &unberuehrt, 118_000) < 1e-3 && abstand(&einmal, &soll, 118_000) > 1e-2,
        "Kontrolle: ohne Griff führt nach dem Schleifenpunkt die Fahrt"
    );
    let losgelassen = laufe(true, &|n, seq| {
        greift(n, seq);
        if n == 60_000 {
            hand(seq, 0.4, Some(false), FahrtAus::NEIN);
        }
    });
    assert!(
        abstand(&losgelassen, &unberuehrt, 84_000) < 1e-3,
        "nach dem Loslassen führt die Fahrt"
    );
    let ausgeschaltet = laufe(true, &|n, seq| {
        greift(n, seq);
        if n == 60_000 {
            hand(seq, 0.4, Some(false), FahrtAus::im_muster(Some(1)));
        }
    });
    assert!(
        abstand(&ausgeschaltet, &soll, 0) < 1e-6,
        "„Fahrt aus“ hält den Wert der Hand"
    );
    // „Mitte auf 1“, während eine Fahrt führt und die Schleife auf derselben Eins umläuft.
    let auf_der_eins = laufe(true, &|n, seq| {
        if n == 48_000 {
            seq.mix_befehl(MixBefehl::StellungAb(4, 0.0));
        }
    });
    let von_hand = laufe(true, &|n, seq| {
        if n == SCHLEIFE {
            hand(seq, 0.0, None, FahrtAus::NEIN);
        }
    });
    assert!(abstand(&auf_der_eins, &von_hand, 0) < 1e-6);
    assert!(
        abstand(&auf_der_eins, &unberuehrt, 100_000) > 1e-2,
        "Kontrolle"
    );
}

/// Eine Fahrt, die den Clubfilter auf `wert` hält (Muster 1 des Auftrags 7), und ihre Herkunft.
fn stehende_clubfahrt(seq: &mut Sequenzer, wert: f32) -> Herkunft {
    let herkunft = Herkunft {
        muster: 1,
        auftrag: 7,
        lage: Herkunft::lage(0, 0),
    };
    let strecke = FxStrecke {
        log: false,
        kurve: crate::projekt::planung::FAHRT_LINEAR,
        frames: 0,
        von: wert,
        bis: wert,
        t0: 1.0,
        t1: 1.0,
    };
    seq.sieh_auftrag(7);
    seq.starte_clubfahrt(0, strecke, herkunft);
    herkunft
}

fn clubstellung(seq: &Sequenzer) -> f32 {
    seq.mix.clubwert(0).expect("der Platz steht in der Tafel")
}

/// Nach dem Stopp klingt der Hall so dumpf aus, wie die Fahrt das Filter ließ. In der Stille und beim nächsten
/// Anschlag gilt der gespeicherte Wert. Kontrolle: Der Schleifenpunkt an derselben Stelle gibt das Filter sofort
/// frei, und die Fahne wird hell.
#[test]
fn nach_dem_stopp_bleibt_die_fahne_so_dumpf_wie_die_fahrt() {
    #[derive(Clone, Copy, PartialEq)]
    enum Ende {
        Stopp,
        Schleife,
    }
    let laufe = |fahrt: Option<f32>, fest: f32, ende: Ende| -> (Vec<f32>, Sequenzer) {
        let mut seq = muster();
        seq.mix_befehl(MixBefehl::Send(MixReturn::Raum, Stimme::HiHat, 1.0));
        regler(&mut seq, "clubfilter.position", fest);
        seq.starte();
        if let Some(wert) = fahrt {
            let _ = stehende_clubfahrt(&mut seq, wert);
        }
        let weiter = |seq: &mut Sequenzer, frames: usize| -> Vec<f32> {
            (0..frames)
                .map(|n| {
                    if n % 480 == 0 {
                        seq.ruhe_uhr_vor(480);
                        seq.saeubere();
                    }
                    seq.naechstes_stereo().0
                })
                .collect()
        };
        let _ = weiter(&mut seq, 48_000);
        match ende {
            Ende::Stopp => seq.halte_an(),
            Ende::Schleife => {
                // Kein Stopp: Er hielte das Filter fest, bevor der Schleifenpunkt es freigeben kann.
                seq.halte_legacy_raster_an();
                seq.schleife_von_vorn();
            }
        }
        (weiter(&mut seq, 24_000), seq)
    };
    let abstand = |a: &[f32], b: &[f32]| {
        a[4_800..]
            .iter()
            .zip(&b[4_800..])
            .fold(0.0f32, |m, (x, y)| m.max((x - y).abs()))
    };
    let (dumpf, _) = laufe(None, -0.8, Ende::Stopp);
    let (offen, _) = laufe(None, 0.0, Ende::Stopp);
    let unterschied = abstand(&dumpf, &offen);
    assert!(unterschied > 1e-4, "die Fahne klingt: {unterschied}");
    let (gestoppt, mut seq) = laufe(Some(-0.8), 0.0, Ende::Stopp);
    let (umlauf, _) = laufe(Some(-0.8), 0.0, Ende::Schleife);
    assert!(
        abstand(&gestoppt, &dumpf) < 0.05 * unterschied,
        "nach dem Stopp: {} von {unterschied}",
        abstand(&gestoppt, &dumpf)
    );
    assert!(
        abstand(&umlauf, &dumpf) > 0.5 * unterschied,
        "Kontrolle: der Schleifenpunkt gibt das Filter frei"
    );
    // Die Stille stellt es zurück.
    assert_eq!(clubstellung(&seq), -0.8);
    let mut bloecke = 0usize;
    while seq.mix.clubfahrt_wartet() {
        seq.ruhe_uhr_vor(480);
        seq.saeubere();
        for _ in 0..480 {
            let _ = seq.naechstes_stereo();
        }
        bloecke += 1;
        assert!(bloecke < 2_000, "das Filter findet nicht zurück");
    }
    assert!(seq.ruht(), "erst in der Stille");
    assert_eq!(clubstellung(&seq), 0.0);
    // Und der nächste Anschlag auch, bevor es still ist.
    let mut seq = muster();
    seq.starte();
    let _ = stehende_clubfahrt(&mut seq, -0.8);
    let _ = seq.naechstes_stereo();
    let _ = seq.reset_instanzstimmen();
    assert_eq!(clubstellung(&seq), -0.8);
    for _ in 0..6 * SCHRITT {
        let _ = seq.naechstes_stereo();
    }
    assert_eq!(clubstellung(&seq), 0.0, "ein Anschlag gibt es frei");
}

/// Ein abgebrochener Griff ändert den gespeicherten Wert nicht: Unter der Fahrt führt die Hand, danach wieder die
/// Fahrt, und hinter ihrem Fenster gilt, was im Projekt steht — auch wenn es sich unter der Hand geändert hat.
/// Kontrolle: Mit „Fahrt aus“ folgt die Tat, und der Wert der Hand bleibt.
#[test]
fn ein_abgebrochener_griff_laesst_den_gespeicherten_wert() {
    use crate::commands::FahrtAus;
    let laufe = |aus: FahrtAus, neuer_grund: Option<f32>| -> f32 {
        let mut seq = muster();
        seq.starte();
        let herkunft = stehende_clubfahrt(&mut seq, -0.8);
        let weiter = |seq: &mut Sequenzer, frames: usize| {
            for _ in 0..frames {
                let _ = seq.naechstes_stereo();
            }
        };
        weiter(&mut seq, 480);
        assert_eq!(clubstellung(&seq), -0.8, "die Fahrt");
        seq.mix_befehl(MixBefehl::Clubgriff(0, 0.3, Some(true), FahrtAus::NEIN));
        assert_eq!(clubstellung(&seq), 0.3, "die Hand");
        if let Some(wert) = neuer_grund {
            regler(&mut seq, "clubfilter.position", wert);
            assert_eq!(clubstellung(&seq), 0.3, "die Hand gibt nicht nach");
        }
        seq.mix_befehl(MixBefehl::Clubgriff(0, 0.3, Some(false), aus));
        if !aus.an() {
            weiter(&mut seq, 48_000);
            assert_eq!(clubstellung(&seq), -0.8, "wieder die Fahrt");
        }
        seq.gib_clubfahrt_frei(0, herkunft);
        clubstellung(&seq)
    };
    assert_eq!(laufe(FahrtAus::NEIN, None), 0.0);
    assert_eq!(laufe(FahrtAus::NEIN, Some(-0.2)), -0.2);
    assert_eq!(laufe(FahrtAus::im_muster(Some(1)), None), 0.3, "Kontrolle");
}

#[test]
fn loslassen_blendet_von_der_hand_aus_in_die_fahrt() {
    use crate::commands::FahrtAus;
    let laufe = |hand: Option<f32>| -> Vec<f32> {
        let mut seq = muster();
        seq.starte();
        let _ = stehende_clubfahrt(&mut seq, -0.7);
        for _ in 0..480 {
            let _ = seq.naechstes_stereo();
        }
        if let Some(wert) = hand {
            seq.mix_befehl(MixBefehl::Clubgriff(0, wert, Some(true), FahrtAus::NEIN));
        }
        seq.mix_befehl(MixBefehl::Clubgriff(0, 0.0, Some(false), FahrtAus::NEIN));
        (0..9_600)
            .map(|_| {
                let steht = clubstellung(&seq);
                let _ = seq.naechstes_stereo();
                steht
            })
            .collect()
    };
    let auf_der_linie = laufe(Some(-0.7));
    assert!(auf_der_linie.iter().all(|w| (w + 0.7).abs() < 1e-5));
    let daneben = laufe(Some(-0.5));
    assert!(
        daneben.iter().all(|&w| w < -0.499),
        "nie offener als die Hand"
    );
    let am_ziel = |w: Option<&f32>| w.is_some_and(|w| (w + 0.7).abs() < 1e-5);
    assert!(am_ziel(daneben.last()), "danach führt die Fahrt");
    let ohne_griff = laufe(None);
    assert!(ohne_griff.iter().any(|&w| w > -0.1), "Kontrolle");
    assert!(am_ziel(ohne_griff.last()));
}

/// Auch mit voller Resonanz findet der Sequenzer nach dem Stopp Ruhe, und ein Dreh in die Stille steht sofort.
/// Kontrolle: Gleich nach dem Stopp klingt noch etwas.
#[test]
fn nach_dem_clubfilter_findet_der_sequenzer_ruhe() {
    let mut seq = muster();
    regler(&mut seq, "clubfilter.resonanz", 1.0);
    regler(&mut seq, "clubfilter.position", -0.4);
    assert!(seq.ruht(), "ein Dreh in die Stille weckt niemanden");
    seq.starte();
    for n in 0..24_000usize {
        if n % 480 == 0 {
            seq.saeubere();
        }
        let _ = seq.naechstes_stereo();
    }
    seq.halte_an();
    let _ = seq.naechstes_stereo();
    assert!(!seq.ruht(), "Kontrolle: er klingt noch aus");
    let mut frames = 0usize;
    while !seq.ruht() {
        if frames.is_multiple_of(480) {
            seq.saeubere();
        }
        let _ = seq.naechstes_stereo();
        frames += 1;
        assert!(frames < 10 * 48_000, "keine Ruhe nach dem Clubfilter");
    }
}

/// Die Messstelle zeigt, was hindurchging, in der Mitte wie gedreht: Ohne die Kick ist sie bis auf den Grundpegel
/// der Ausgang, mit der Kick allein ist sie still.
#[test]
fn die_messstelle_zeigt_die_musik_ohne_die_kick() {
    let laufe = |position: f32, kick: bool| {
        let mut seq = muster();
        regler(&mut seq, "clubfilter.position", position);
        seq.mix_befehl(MixBefehl::Tor(Stimme::Kick, kick));
        for spur in REST {
            seq.mix_befehl(MixBefehl::Tor(spur, !kick));
        }
        seq.live_ohne_kick(true);
        seq.starte();
        (0..48_000usize)
            .map(|n| {
                if n % 480 == 0 {
                    seq.saeubere();
                }
                let aus = seq.naechstes_stereo().0;
                (aus, seq.live_wert_ohne_kick().0)
            })
            .skip(4_800)
            .collect::<Vec<_>>()
    };
    for position in [0.0, -0.5, 0.5] {
        let rest = laufe(position, false);
        let (aus, wert) = rest
            .iter()
            .copied()
            .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
            .unwrap();
        assert!(wert.abs() > 0.01, "{position}: es klingt etwas ({wert})");
        let faktor = aus / wert;
        assert!(
            rest.iter().all(|(a, w)| (a - faktor * w).abs() < 1e-5),
            "{position}: die Messstelle weicht vom Ausgang ab"
        );
        assert!(
            laufe(position, true).iter().all(|(_, w)| *w == 0.0),
            "{position}: die Kick gehört nicht hinein"
        );
    }
}

#[test]
fn fassung_eins_ist_bitgleich_und_fassung_zwei_wirkt_nur_mit_summe() {
    let (mit_mix, _) = lauf(FRAMES, 480, 0, mix_an);
    let (mit_mix_f1, _) = lauf(FRAMES, 480, 0, |seq| {
        mix_an(seq);
        seq.mix_befehl(MixBefehl::SummeFassung(1));
    });
    assert_eq!(
        bits(&mit_mix),
        bits(&mit_mix_f1),
        "Fassung 1 muss bitgleich sein"
    );
    let (frisch, _) = lauf(FRAMES, 480, 0, |_| {});
    let (frisch_f2, _) = lauf(FRAMES, 480, 0, |seq| {
        seq.mix_befehl(MixBefehl::SummeFassung(2));
    });
    assert_eq!(
        bits(&frisch),
        bits(&frisch_f2),
        "Fassung 2 ohne Summe muss bitgleich sein"
    );
    let f2 = |seq: &mut Sequenzer| {
        mix_an(seq);
        seq.mix_befehl(MixBefehl::SummeFassung(2));
    };
    let (mit_mix_f2, _) = lauf(FRAMES, 480, 0, f2);
    assert_ne!(
        bits(&mit_mix),
        bits(&mit_mix_f2),
        "Kontrolle: mit Summe an muss Fassung 2 etwas ändern"
    );
    for block in [128, 1024, FRAMES] {
        let (b, _) = lauf(FRAMES, block, 0, f2);
        assert_eq!(
            bits(&b),
            bits(&mit_mix_f2),
            "Fassung 2 in Blöcken zu {block}"
        );
    }
    let (zurueck, _) = lauf(FRAMES, 480, 0, |seq| {
        f2(seq);
        seq.mix_befehl(MixBefehl::SummeFassung(1));
    });
    assert_eq!(
        bits(&mit_mix),
        bits(&zurueck),
        "2 und zurück auf 1 ist Fassung 1"
    );
}

/// Unabhängige True-Peak-Referenz: zweimal das 4x-FIR aus `audio/oversampling.rs` (257 Taps, Kaiser 8,6)
/// hintereinander, also 16-fach — nicht der Detektor der Kette und nicht `TruePeak4x`. Die ersten `ab` Frames zählen
/// nicht (Einschwingen der Kette). Flach bis rund 0,42 fs: Die Prüfsignale bleiben darunter.
fn true_peak_16x(pcm: &[(f32, f32)], ab: usize) -> f64 {
    use crate::audio::oversampling::Oversampling4x;
    let mut erste = Oversampling4x::default();
    let mut zweite = Oversampling4x::default();
    let mut spitze = 0.0f64;
    for (n, &(l, r)) in pcm.iter().enumerate() {
        let zaehlt = n >= ab;
        erste.schritt(l, r, |a, b| {
            zweite.schritt(a as f32, b as f32, |c, d| {
                if zaehlt {
                    spitze = spitze.max(c.abs()).max(d.abs());
                }
                (c, d)
            });
            (a, b)
        });
    }
    spitze
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-12).log10()
}

/// Fassung 2 hält die Decke als True Peak und nutzt sie: Kette „hart“, Decke −1,0 dBTP, +6 dBFS Eingang, wie
/// `busse_schliessen` den Grundpegel 0,8 setzt — in Fassung 2 davor, in Fassung 1 dahinter. Sinus 11 kHz, Sinus 0,38
/// fs mit wandernder Phase und ein bandbegrenztes Rechteck 3 kHz bei 44,1, 48 und 96 kHz; gemessen mit
/// [`true_peak_16x`]. Fassung 2: höchstens −1,0 dBTP und höchstens 0,6 dB darunter.
#[test]
fn fassung_zwei_haelt_die_decke_als_true_peak() {
    const GRUNDPEGEL: f32 = 0.8;
    let decke_db = -1.0;
    for fs in [44_100.0f32, 48_000.0, 96_000.0] {
        let n = (fs * 0.6) as usize;
        let ab = (fs * 0.1) as usize;
        let sinus_11k = |i: usize| (i as f32 * 2.0 * std::f32::consts::PI * 11_000.0 / fs).sin();
        let sinus_038 = |i: usize| {
            let f = 0.38 * f64::from(fs) + 0.7;
            (i as f64 * 2.0 * std::f64::consts::PI * f / f64::from(fs)).sin() as f32
        };
        let rechteck = |i: usize| {
            let t = i as f64 / f64::from(fs);
            let mut s = 0.0f64;
            let mut h = 1.0f64;
            while 3_000.0 * h <= 0.38 * f64::from(fs) {
                s += (2.0 * std::f64::consts::PI * 3_000.0 * h * t).sin() / h;
                h += 2.0;
            }
            (s * 4.0 / std::f64::consts::PI) as f32
        };
        let signale: [(&str, &dyn Fn(usize) -> f32); 3] = [
            ("Sinus 11 kHz", &sinus_11k),
            ("Sinus 0,38 fs", &sinus_038),
            ("Rechteck 3 kHz", &rechteck),
        ];
        for (name, signal) in signale {
            let render = |fassung: u8| {
                let mut kette = Summenkette::neu(fs);
                assert_eq!(kette.preset(&SUMME_HART), 0);
                assert!(kette.setze("limit.ceilingDbtp", decke_db as f32));
                kette.setze_fassung(fassung);
                assert_eq!(kette.fassung(), fassung);
                kette.setze_aktiv(true);
                (0..n)
                    .map(|i| {
                        let x = signal(i) * 2.0;
                        if fassung == 2 {
                            kette.schritt(x * GRUNDPEGEL, x * GRUNDPEGEL)
                        } else {
                            let (l, r) = kette.schritt(x, x);
                            (l * GRUNDPEGEL, r * GRUNDPEGEL)
                        }
                    })
                    .collect::<Vec<_>>()
            };
            let tp2 = db(true_peak_16x(&render(2), ab));
            let tp1 = db(true_peak_16x(&render(1), ab));
            assert!(
                tp2 <= decke_db,
                "{fs} Hz, {name}: Fassung 2 True Peak {tp2:.3} dBTP über der Decke {decke_db}"
            );
            assert!(
                tp2 >= decke_db - 0.6,
                "{fs} Hz, {name}: Fassung 2 verschenkt Spielraum: {tp2:.3} dBTP"
            );
            assert!(
                tp1 <= tp2 - 1.5,
                "{fs} Hz, {name}: Kontrolle — Fassung 1 {tp1:.3} gegen Fassung 2 {tp2:.3} dBTP"
            );
        }
    }
}

/// Die Summe so, wie `busse_schliessen` sie schliesst: Fassung 2 mit dem Grundpegel 0,8 vor der Kette, Fassung 1
/// dahinter. `ort_folgt_wunsch` ist die Kontrolle: Der Ort folgt sofort der verlangten Fassung statt der
/// wirksamen, und der Grundpegel springt.
fn summe_wie_busse(kette: &mut Summenkette, x: f32, fassung_ort: u8) -> f32 {
    const GRUNDPEGEL: f32 = 0.8;
    if fassung_ort == 2 {
        kette.schritt(x * GRUNDPEGEL, x * GRUNDPEGEL).0
    } else {
        kette.schritt(x, x).0 * GRUNDPEGEL
    }
}

/// Ein Fassungswechsel bei klingender Kette springt nicht. Ein 100-Hz-Sinus läuft durch die Kette „hart“, die
/// Fassung wechselt auf seinen Spitzen 1 → 2 → 1, einmal mitten in der Ausblendung zurück, und wieder auf 2;
/// `saeubere` im Raster 128, 480 und 1024. Kein Schritt von Frame zu Frame übersteigt das Anderthalbfache der ruhigen
/// Abschnitte, am Ende gilt Fassung 2.
#[test]
fn ein_fassungswechsel_im_lauf_springt_nicht() {
    let sinus = |n: usize| (n as f32 * 2.0 * std::f32::consts::PI * 100.0 / SR).sin() * 0.9;
    let wechsel = [
        (48_120usize, 2u8),
        (96_120, 1),
        (120_120, 2),
        (120_600, 1),
        (144_120, 2),
    ];
    let lauf = |block: usize, ort_folgt_wunsch: bool| {
        let mut kette = Summenkette::neu(SR);
        assert_eq!(kette.preset(&SUMME_HART), 0);
        kette.setze_aktiv(true);
        let mut verlangt = 1u8;
        let mut aus = Vec::with_capacity(192_000);
        for n in 0..192_000usize {
            if n % block == 0 {
                kette.saeubere();
            }
            if let Some(&(_, f)) = wechsel.iter().find(|(bei, _)| *bei == n) {
                kette.setze_fassung(f);
                verlangt = f;
            }
            let ort = if ort_folgt_wunsch {
                verlangt
            } else {
                kette.fassung()
            };
            aus.push(summe_wie_busse(&mut kette, sinus(n), ort));
        }
        (aus, kette.fassung())
    };
    for block in [128, 480, 1024] {
        let (aus, fassung) = lauf(block, false);
        let ruhig =
            groesster_schritt(&aus[24_000..46_000]).max(groesster_schritt(&aus[70_000..94_000]));
        let grenze = 1.5 * ruhig;
        let schritt = groesster_schritt(&aus[24_000..]);
        assert!(
            schritt <= grenze,
            "Block {block}: Sprung beim Fassungswechsel {schritt} gegen {ruhig} in den ruhigen Abschnitten"
        );
        assert_eq!(fassung, 2, "Block {block}: am Ende gilt Fassung 2");
        assert!(!hat_loch(&aus[24_000..]), "Block {block}: Loch im Wechsel");
        let (alt, _) = lauf(block, true);
        assert!(
            groesster_schritt(&alt[24_000..]) > grenze,
            "Block {block}: Kontrolle — der Melder findet den Grundpegelsprung nicht"
        );
    }
}

/// Am Sequenzer wechselt der Ort des Grundpegels erst, wenn die Kette nicht klingt: Ein Muster mit durchgehendem
/// Pad, Mix an, Summe „hart“, im Lauf `SummeFassung(2)`. Im selben Frame steht der Grundpegel noch hinter der Kette,
/// nach der Ausblendung (20 ms = 960 Frames) davor, und spätestens nach 100 ms ist der Wechsel samt Einblendung
/// vollzogen. Ein `SummeFassung(1)` mitten in der Ausblendung nimmt ihn zurück.
#[test]
fn der_grundpegel_wechselt_erst_wenn_die_kette_nicht_klingt() {
    let mut seq = muster();
    mix_an(&mut seq);
    seq.mix_befehl(MixBefehl::SummePreset(2));
    seq.starte();
    for n in 0..24_000usize {
        if n % 480 == 0 {
            seq.saeubere();
        }
        let _ = seq.naechstes_stereo();
    }
    seq.mix_befehl(MixBefehl::SummeFassung(2));
    assert!(
        !seq.mix.grundpegel_vor_summe(),
        "der Grundpegel springt im selben Frame vor die Kette"
    );
    let mut gewechselt = None;
    for n in 0..4_800usize {
        let _ = seq.naechstes_stereo();
        if gewechselt.is_none() && seq.mix.grundpegel_vor_summe() {
            gewechselt = Some(n);
        }
    }
    let gewechselt = gewechselt.expect("der Wechsel kommt nie an");
    assert!(
        gewechselt >= 900,
        "der Grundpegel wechselt vor dem Ende der Ausblendung: Frame {gewechselt}"
    );
    // Zurück auf 1, mitten in der Ausblendung: Der Ort bleibt vorn, bis die Kette wieder nicht klingt — und der
    // Gegenwechsel kehrt die Ausblendung um (kein Tausch).
    seq.mix_befehl(MixBefehl::SummeFassung(1));
    for _ in 0..300 {
        let _ = seq.naechstes_stereo();
    }
    assert!(
        seq.mix.grundpegel_vor_summe(),
        "mitten in der Ausblendung wechselt der Grundpegel schon zurück"
    );
    seq.mix_befehl(MixBefehl::SummeFassung(2));
    for _ in 0..4_800 {
        let _ = seq.naechstes_stereo();
    }
    assert!(
        seq.mix.grundpegel_vor_summe(),
        "nach Hin und Zurück in der Ausblendung gilt Fassung 2"
    );
    // Kontrolle: Summe aus, der Ort wechselt sofort.
    seq.mix_befehl(MixBefehl::SummeAktiv(false));
    for _ in 0..4_800 {
        let _ = seq.naechstes_stereo();
    }
    seq.mix_befehl(MixBefehl::SummeFassung(1));
    assert!(
        !seq.mix.grundpegel_vor_summe(),
        "Kontrolle: bei ausgeschalteter Summe wechselt die Fassung sofort"
    );
}
