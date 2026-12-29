//! Prüfvektoren der Trommelstimmen: alles im Speicher, keine Hördatei.

use super::bausteine::{
    Filterart, Modus, Resonator, abklingfaktor, anschlagkurve, betrag, koeffizienten,
};
use super::*;
use crate::audio::Stimme;
use crate::audio::sequenzer::{Klangart, Klangzustand, NotenDauer, NotenInstanzId, Sequenzer};

const FS: f32 = 48_000.0;

fn id(event: u32) -> NotenInstanzId {
    NotenInstanzId {
        generation: 3,
        container: 5,
        event,
        occurrence: 0,
        loop_iteration: 0,
        sub_index: 0,
        reserved: 0,
    }
}

/// Die Metallquelle der Tests: Tabellen bei 48 kHz, Frame `frame`, und die Tafeln der Thanatos-Metallstimmen
/// (wie `Sequenzer::neu`; ohne sie schweigen Hats, Crash und Ride von Thanatos).
fn mq(frame: u64) -> Metallquelle {
    Metallquelle {
        frame,
        takt: super::Takt::OHNE,
        tabellen: Some(metallbank::Metalltabellen::fuer(FS)),
        thanatos: Some(thanatos_tafeln()),
    }
}

/// Ein Zustand mit den Vorgaben der Tafel, angeschlagen.
fn geschlagen(s: GeraeteStimme, velocity: u8, saat: u32) -> GeraeteZustand {
    let mut z = GeraeteZustand::neu(s, FS);
    z.anschlag(36, velocity, &vorgaben(s), saat, mq(0));
    z
}

fn werte_mit(s: GeraeteStimme, kennung: &str, wert: f32) -> [f32; GERAET_PARAM_MAX] {
    let mut w = vorgaben(s);
    w[usize::from(param_index(s, kennung).expect(kennung))] = wert;
    w
}

/// Abklingfaktoren bei T = 600 ms.
#[test]
fn abklingfaktoren() {
    for (fs, soll) in [
        (44_100.0, 0.999_738_970_0),
        (48_000.0, 0.999_760_176_1),
        (96_000.0, 0.999_880_080_9),
    ] {
        let r = abklingfaktor(fs, 0.6);
        assert!(
            (r - soll).abs() < 5e-11,
            "Fs {fs}: r = {r:.12}, soll {soll}"
        );
        // Bis T potenziert ergibt sich -60 dB.
        let bei_t = r.powf(fs * 0.6);
        assert!((bei_t - 0.001).abs() < 1e-12, "Fs {fs}: r^(Fs·T) = {bei_t}");
    }
}

/// Bandpässe haben in der Mitte den Betrag 1.
#[test]
fn bandpass_mitten() {
    for fs in [44_100.0, 48_000.0, 96_000.0] {
        for (fc, q) in [
            (3440.0, 2.1),
            (7100.0, 2.5),
            (1200.0, 0.9),
            (1700.0, 1.2),
            (2600.0, 0.9),
        ] {
            let k = koeffizienten(Filterart::Bandpass, fs, fc, q);
            let h = betrag(&k, fs, fc);
            assert!(
                (h - 1.0).abs() < 1e-12,
                "Fs {fs}, fc {fc}, Q {q}: |H| = {h:.15}"
            );
        }
    }
}

/// Ein zweiter Stoss addiert sich auf den Restzustand; nach einer halben Periode
/// (10 ms bei 50 Hz) löscht er, nach einer ganzen verstärkt er.
#[test]
fn resonator_addiert_auf_den_restzustand() {
    let r = abklingfaktor(f64::from(FS), 0.6);
    let w = 2.0 * core::f64::consts::PI * 50.0 / f64::from(FS);
    let (rr_re, rr_im) = ((r * w.cos()) as f32, (r * w.sin()) as f32);
    let betrag_nach = |frames: usize| {
        let mut z = Resonator::default();
        z.stoss(1.0);
        for _ in 0..frames {
            z.drehe(rr_re, rr_im);
        }
        z.stoss(1.0);
        z.betrag()
    };
    let nach_10 = betrag_nach(480);
    let nach_20 = betrag_nach(960);
    println!("|z| nach 10 ms {nach_10:.6}, nach 20 ms {nach_20:.6}");
    assert!(
        nach_10 < nach_20,
        "10 ms {nach_10} nicht kleiner als 20 ms {nach_20}"
    );
    // Nach einer halben Periode steht z bei -r^480; der Stoss lässt 1 - 10^(-3·0,01/0,6).
    let soll = 1.0 - 10f32.powf(-3.0 * 0.01 / 0.6);
    assert!(
        (nach_10 - soll).abs() < 1e-3,
        "nach 10 ms {nach_10}, soll {soll}"
    );
}

/// Die Einsätze des Claps liegen bei Breite 1 und 48 kHz bei 0, 432, 960 und 1488
/// Frames; beobachtet wird die Hülle vor dem Rauschen.
#[test]
fn clap_einsaetze() {
    let mut z = geschlagen(GeraeteStimme::DrumClap, 100, 1);
    let mut vorher = 0.0f32;
    let mut einsaetze = Vec::new();
    for n in 0..2_000u32 {
        let _ = z.naechstes();
        let h = z.clap().expect("Clap läuft").huelle;
        if h > vorher {
            einsaetze.push(n);
        }
        vorher = h;
    }
    assert_eq!(einsaetze, vec![0, 432, 960, 1488]);
}

/// Bei Teppich 0 ändert ein Wechsel der Saat nichts; mit Teppich ändert er etwas
/// (Kontrolle im selben Test).
#[test]
fn snare_ohne_teppich_ist_saatfrei() {
    let lauf = |teppich: f32, saat: u32| {
        let w = werte_mit(GeraeteStimme::DrumSnare, "snare.snappy", teppich);
        let mut z = GeraeteZustand::neu(GeraeteStimme::DrumSnare, FS);
        z.anschlag(36, 110, &w, saat, mq(0));
        (0..9_600)
            .map(|_| z.naechstes().to_bits())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        lauf(0.0, 1),
        lauf(0.0, 0xDEAD_BEEF),
        "Teppich 0: Saat wirkt"
    );
    assert_ne!(
        lauf(0.64, 1),
        lauf(0.64, 0xDEAD_BEEF),
        "Kontrolle: mit Teppich wirkt die Saat"
    );
}

/// Die Anschlagkurve: Tabelle gleich `powf`, Akzent erst ab dem rohen Anschlag 120.
#[test]
fn die_anschlagtabelle_ist_die_potenz() {
    for v in 0..=127u8 {
        let soll = (f64::from(v) / 127.0).powf(1.4) as f32;
        assert_eq!(
            anschlagkurve(v, 0.0).to_bits(),
            (soll * 0.78).to_bits(),
            "v = {v}"
        );
    }
    assert_eq!(
        anschlagkurve(119, 1.0),
        anschlagkurve(119, 0.0),
        "119 ist kein Akzent"
    );
    let a = anschlagkurve(120, 1.0) / anschlagkurve(120, 0.0);
    assert!(
        (a - 1.0 / 0.78).abs() < 1e-6,
        "120 mit voller Akzentstärke: Faktor {a}"
    );
    assert!((anschlagkurve(127, 1.0) - 1.0).abs() < 1e-7);
}

/// Der Modus als gedrehter Zeiger gegen die wörtliche Form
/// `sin(φ) · E(T)` mit `φ += 2π f(t)/Fs`; der Höchstfehler wird berichtet.
#[test]
fn der_modus_folgt_der_woertlichen_form() {
    let (f0, df, tau, t60) = (182.0f64, 20.0f64, 0.006f64, 0.210f64);
    let mut m = Modus::starte(FS, 1.0, f0 as f32, df as f32, tau as f32, t60 as f32);
    let fs = f64::from(FS);
    let r = abklingfaktor(fs, t60);
    let mut phi = 0.0f64;
    let mut e = 1.0f64;
    let mut hoechst = 0.0f64;
    let frames = (1.5 * t60 * fs) as usize;
    for n in 0..frames {
        let soll = phi.sin() * e;
        let ist = f64::from(m.naechstes());
        hoechst = hoechst.max((ist - soll).abs());
        let t = n as f64 / fs;
        phi = (phi + 2.0 * core::f64::consts::PI * (f0 + df * (-t / tau).exp()) / fs)
            % (2.0 * core::f64::consts::PI);
        e *= r;
    }
    println!("Modus gegen die wörtliche Form: Höchstfehler {hoechst:.3e} über {frames} Frames");
    assert!(hoechst < 2e-3, "Höchstfehler {hoechst}");
}

/// Jede Klangzustand-Variante bleibt in 384 B.
#[test]
fn g5_groesse() {
    use std::mem::size_of;
    let geraet = size_of::<GeraeteZustand>();
    let ganz = size_of::<Klangzustand>();
    let kick = size_of::<super::trommeln::Kick>();
    let fell = size_of::<super::trommeln::Fell>();
    let clap = size_of::<super::trommeln::Clap>();
    println!(
        "Größe: GeraeteZustand {geraet} B (Kick {kick}, Fell {fell}, Clap {clap}), Klangzustand {ganz} B"
    );
    // Die grösste Variante bestimmt den Zustand; die Thanatos-Stimmen prüfen sich selbst nur gegen 256 B.
    for (name, groesse) in super::thanatos::groessen() {
        println!("Größe Thanatos: {name} {groesse} B");
    }
    // Höchstens 384 B.
    assert!(geraet <= 384, "GeraeteZustand {geraet} B");
    assert!(ganz <= 384, "Klangzustand {ganz} B");
}

/// Jede Trommel klingt, bleibt endlich und gibt nach `1,5 · T` plus 1 ms frei.
/// Gespielt wie im Betrieb: mit der Leitung des Stimmenplatzes (das Grollen von
/// Thanatos rechnet seinen Raum darin und schweigt ohne sie) und mit den
/// Thanatos-Tafeln aus [`mq`].
#[test]
fn jede_trommel_klingt_und_endet() {
    // So lang wie die Pluck-Leitung eines Stimmenplatzes.
    let mut leitung = vec![0.0f32; 16_384];
    super::wellentafeln_bereiten();
    for s in GeraeteStimme::ALLE {
        if matches!(
            s,
            GeraeteStimme::FxSweep
                | GeraeteStimme::FxTone
                | GeraeteStimme::FxImpact
                // Threnos singt aus einer Klangbank: `probenspiel_tests.rs`; Hekate aus dreien: `hekate_tests.rs`;
                // Kokytos aus der Aufnahme der Spur: `kokytos_tests.rs`.
                | GeraeteStimme::BankPoly
                | GeraeteStimme::TuttiPoly
                | GeraeteStimme::SlicePoly
        ) {
            continue;
        }
        leitung.fill(0.0);
        let mut z = geschlagen(s, 100, 7);
        let mut spitze = 0.0f32;
        let mut frames = 0usize;
        while !z.ruht() && frames < 5 * 48_000 {
            let x = z.naechstes_mit(&mut leitung);
            assert!(x.is_finite(), "{s:?}: nicht endlich");
            spitze = spitze.max(x.abs());
            frames += 1;
            if frames.is_multiple_of(480) {
                z.saeubere();
            }
            if frames == 24_000 {
                z.loslassen();
            }
        }
        let gebaut = true;
        println!("{s:?}: Spitze {spitze:.4}, frei nach {frames} Frames");
        assert_eq!(spitze > 0.01, gebaut, "{s:?}: Spitze {spitze}");
        assert!(z.ruht(), "{s:?} klingt nach 5 s noch");
        assert!(spitze <= 2.0, "{s:?}: Spitze {spitze}");
    }
    // Die Kick lebt 1,5 · 0,6 s plus 1 ms.
    let mut k = geschlagen(GeraeteStimme::DrumKick, 100, 1);
    let mut n = 0;
    while !k.ruht() {
        let _ = k.naechstes();
        n += 1;
    }
    assert_eq!(n, 43_200 + 48);
}

/// Werte am Anschlag: ein anderer Ton ändert die Kick, ein Wert ausserhalb der
/// Tafel wird begrenzt, ein nicht endlicher wird die Vorgabe.
#[test]
fn die_werte_wirken_am_anschlag_und_werden_begrenzt() {
    let lauf = |w: &[f32; GERAET_PARAM_MAX]| {
        let mut z = GeraeteZustand::neu(GeraeteStimme::DrumKick, FS);
        z.anschlag(36, 100, w, 1, mq(0));
        (0..4_800)
            .map(|_| z.naechstes().to_bits())
            .collect::<Vec<_>>()
    };
    let grund = lauf(&vorgaben(GeraeteStimme::DrumKick));
    assert_ne!(
        lauf(&werte_mit(GeraeteStimme::DrumKick, "kick.tuneHz", 70.0)),
        grund
    );
    assert_eq!(
        lauf(&werte_mit(GeraeteStimme::DrumKick, "kick.tuneHz", 500.0)),
        lauf(&werte_mit(GeraeteStimme::DrumKick, "kick.tuneHz", 90.0)),
        "über der Tafel wird auf 90 Hz begrenzt"
    );
    assert_eq!(
        lauf(&werte_mit(GeraeteStimme::DrumKick, "kick.tuneHz", f32::NAN)),
        grund,
        "nicht endlich ist die Vorgabe"
    );
}

/// Rendert die Spuren eines Sequenzers einzeln über den Instanzpool.
fn spuren(seq: &mut Sequenzer, frames: usize, block: usize, aus: &mut [Vec<f32>; 4]) {
    for n in 0..frames {
        let mut summen = [0.0f32; crate::audio::MAX_STIMMEN];
        let _ = seq
            .instanzstimmen
            .naechste_summen(&seq.spur.clips, &mut summen);
        for (spur, ziel) in aus.iter_mut().enumerate() {
            ziel.push(summen[spur]);
        }
        if block > 0 && (n + 1).is_multiple_of(block) {
            seq.instanzstimmen.saeubere();
        }
    }
}

fn geraete_sequenzer() -> Sequenzer {
    let mut seq = Sequenzer::neu(FS);
    seq.setze_klang(Stimme::Kick, Klangart::Geraet(GeraeteStimme::DrumKick));
    seq.setze_klang(Stimme::Snare, Klangart::Geraet(GeraeteStimme::DrumSnare));
    seq.setze_klang(Stimme::HiHat, Klangart::Geraet(GeraeteStimme::DrumClap));
    seq.setze_klang(Stimme::Bass, Klangart::Geraet(GeraeteStimme::DrumTom));
    let mut satz = GeraeteSatz::neu();
    for (rolle, (stimme, art)) in [
        (Stimme::Kick, GeraeteStimme::DrumKick),
        (Stimme::Snare, GeraeteStimme::DrumSnare),
        (Stimme::HiHat, GeraeteStimme::DrumClap),
        (Stimme::Bass, GeraeteStimme::DrumTom),
    ]
    .into_iter()
    .enumerate()
    {
        let mut e = GeraeteEintrag::vorgabe(stimme, art);
        e.saat = bausteine::spursaat("geraet:4f2a9c1e", rolle as u8);
        assert!(satz.anhaengen(e));
    }
    seq.setze_geraet_satz(&satz);
    seq
}

/// Mit fester Saat ändern Reihenfolge der Schläge, Blockgrösse und eine stumm
/// geschaltete Nachbarspur keine Einzelstimme.
#[test]
fn determinismus() {
    let lauf = |reihenfolge: &[Stimme], block: usize, mit_tom: bool| {
        let mut seq = geraete_sequenzer();
        let mut aus: [Vec<f32>; 4] = Default::default();
        for (n, s) in reihenfolge.iter().enumerate() {
            let _ = seq.starte_instanz(*s, id(n as u32 + 1), 36, 112, NotenDauer::OneShot);
        }
        spuren(&mut seq, 2_400, block, &mut aus);
        if mit_tom {
            let _ = seq.starte_instanz(Stimme::Bass, id(90), 36, 100, NotenDauer::OneShot);
        }
        // Zweiter Schlag der Snare: nimmt den nächsten Wert ihres eigenen Stroms.
        let _ = seq.starte_instanz(Stimme::Snare, id(91), 36, 127, NotenDauer::OneShot);
        spuren(&mut seq, 9_600, block, &mut aus);
        aus
    };
    let a = lauf(&[Stimme::Kick, Stimme::Snare, Stimme::HiHat], 480, true);
    let b = lauf(&[Stimme::HiHat, Stimme::Snare, Stimme::Kick], 31, false);
    let c = lauf(&[Stimme::Snare, Stimme::Kick, Stimme::HiHat], 1, true);
    for spur in 0..3 {
        let bits = |v: &Vec<f32>| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert_eq!(
            bits(&a[spur]),
            bits(&b[spur]),
            "Spur {spur}: Reihenfolge/Block/Tom ändern sie"
        );
        assert_eq!(bits(&a[spur]), bits(&c[spur]), "Spur {spur}");
        assert!(
            a[spur].iter().any(|x| x.abs() > 1e-3),
            "Spur {spur} ist still"
        );
    }
    // Ein Transportreset stellt den Strom zurück: derselbe Schlag danach klingt gleich.
    let mut seq = geraete_sequenzer();
    let mut erst: [Vec<f32>; 4] = Default::default();
    let _ = seq.starte_instanz(Stimme::Snare, id(1), 36, 100, NotenDauer::OneShot);
    spuren(&mut seq, 4_800, 0, &mut erst);
    let _ = seq.reset_instanzstimmen();
    spuren(&mut seq, 200, 0, &mut Default::default());
    let mut dann: [Vec<f32>; 4] = Default::default();
    let _ = seq.starte_instanz(Stimme::Snare, id(2), 36, 100, NotenDauer::OneShot);
    spuren(&mut seq, 4_800, 0, &mut dann);
    assert_eq!(
        erst[1], dann[1],
        "nach dem Reset hört der Schlag denselben Strom"
    );
}

/// Kosinus-Choke: Ab dem Choke folgt der Ausgang `0,5 · (1 + cos(πk/N))` mit `N =
/// round(0,002 · Fs)`, danach ist er null.
#[test]
fn der_choke_der_geraetestimmen_ist_eine_kosinusrampe() {
    let anschlagen = || {
        let mut seq = geraete_sequenzer();
        let _ = seq.starte_instanz(Stimme::Snare, id(1), 36, 120, NotenDauer::OneShot);
        let mut aus: [Vec<f32>; 4] = Default::default();
        spuren(&mut seq, 1_000, 0, &mut aus);
        seq
    };
    let mut frei = anschlagen();
    let mut gewuergt = anschlagen();
    gewuergt.instanzstimmen.choke_spur(Stimme::Snare.index());
    // Ein zweiter Choke verlängert nichts.
    gewuergt.instanzstimmen.choke_spur(Stimme::Snare.index());
    let (mut a, mut b): ([Vec<f32>; 4], [Vec<f32>; 4]) = Default::default();
    spuren(&mut frei, 300, 0, &mut a);
    spuren(&mut gewuergt, 300, 0, &mut b);
    let n = (0.002 * FS).round() as usize;
    let mut geprueft = 0;
    for k in 0..300 {
        let soll = if k <= n {
            0.5 * (1.0 + (core::f32::consts::PI * k as f32 / n as f32).cos())
        } else {
            0.0
        };
        let (x, y) = (a[1][k], b[1][k]);
        if k > n {
            assert_eq!(y, 0.0, "Frame {k} nach dem Choke");
        } else if x.abs() > 1e-3 {
            assert!(
                (y / x - soll).abs() < 1e-4,
                "Frame {k}: Faktor {} statt {soll}",
                y / x
            );
            geprueft += 1;
        }
    }
    assert!(geprueft > n / 2, "nur {geprueft} Frames prüfbar");
}

/// Bindung: Ein zweiter Kickschlag bindet an die klingende Kick (eine Instanz,
/// Stoss auf den Restzustand), ein zweiter Snareschlag beginnt neu und der alte
/// klingt aus. Das Note-Off der alten Kennung trifft nichts.
#[test]
fn die_kick_bindet_die_snare_beginnt_neu() {
    let mut seq = geraete_sequenzer();
    let mut aus: [Vec<f32>; 4] = Default::default();
    assert!(
        seq.starte_instanz(Stimme::Kick, id(1), 36, 100, NotenDauer::Gate)
            .is_some()
    );
    assert!(
        seq.starte_instanz(Stimme::Snare, id(2), 36, 100, NotenDauer::Gate)
            .is_some()
    );
    spuren(&mut seq, 480, 0, &mut aus);
    assert_eq!(seq.instanzstimmen.aktive_stimmen(), 2);
    assert!(
        seq.starte_instanz(Stimme::Kick, id(3), 36, 100, NotenDauer::Gate)
            .is_some()
    );
    assert!(
        seq.starte_instanz(Stimme::Snare, id(4), 36, 100, NotenDauer::Gate)
            .is_some()
    );
    spuren(&mut seq, 1, 0, &mut aus);
    assert_eq!(
        seq.instanzstimmen.aktive_stimmen(),
        2,
        "je Spur eine Hauptinstanz"
    );
    assert_eq!(
        seq.instanzstimmen.live_zahl(),
        3,
        "Kick gebunden, alte Snare im Ausklang"
    );
    assert!(
        !seq.beende_instanz(id(1)),
        "die alte Kick-Kennung trifft nichts mehr"
    );
    assert!(seq.beende_instanz(id(3)), "die neue Kennung trägt die Kick");

    // Die gebundene Kick ist der Resonator mit zwei Stössen, nicht zwei Kicks.
    let mut ref_kick = geschlagen(GeraeteStimme::DrumKick, 100, 1);
    let mut soll = Vec::new();
    for _ in 0..480 {
        soll.push(ref_kick.naechstes());
    }
    ref_kick.binde(36, 100, &vorgaben(GeraeteStimme::DrumKick), 1, mq(0));
    soll.push(ref_kick.naechstes());
    assert_eq!(aus[0].len(), 481);
    for (n, (ist, s)) in aus[0].iter().zip(&soll).enumerate() {
        assert!((ist - s).abs() < 1e-6, "Frame {n}: {ist} gegen {s}");
    }
}

/// Der Satz wendet Pegel und Saat an; ein Klangwechsel auf eine andere
/// Gerätestimme setzt die Zeile auf deren Vorgaben, auf dieselbe nicht.
#[test]
fn der_satz_traegt_pegel_und_saat() {
    let mut seq = Sequenzer::neu(FS);
    let s = Stimme::Snare;
    let mut satz = GeraeteSatz::neu();
    let mut e = GeraeteEintrag::vorgabe(s, GeraeteStimme::DrumSnare);
    e.werte = werte_mit(GeraeteStimme::DrumSnare, "snare.tone", 0.9);
    e.pegel_db = Some(-6.0);
    e.saat = 1234;
    assert!(satz.anhaengen(e));
    seq.setze_geraet_satz(&satz);
    assert_eq!(seq.geraet_saat[s.index()], 1234);
    let glaetter = &mut seq.spur.stimme_gain[s.index()];
    for _ in 0..48_000 {
        let _ = glaetter.naechstes();
    }
    let ziel = glaetter.wert();
    assert!(
        (ziel - 10f32.powf(-6.0 / 20.0)).abs() < 1e-6,
        "Pegel {ziel}"
    );
    // Satz vor dem Klangwechsel: die Zeile bleibt.
    seq.setze_klang(s, Klangart::Geraet(GeraeteStimme::DrumSnare));
    assert_eq!(seq.geraet_werte(s), Some(&e.werte));
    // Wechsel auf eine andere Gerätestimme: deren Vorgaben.
    seq.setze_klang(s, Klangart::Geraet(GeraeteStimme::DrumRim));
    assert_eq!(seq.geraet_werte(s), Some(&vorgaben(GeraeteStimme::DrumRim)));
}
