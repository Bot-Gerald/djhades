//! Prüfvektoren einiger Regler von Lethe, Charon und Makaria: Riss bandbegrenzt und ohne Gleichanteil, Extremwerte
//! begrenzt, Alter wiederholbar, Bass halten, Anstieg, Offen im gehaltenen Akkord, und die Vorgaben, die nichts
//! ändern. Alles im Speicher, keine Hördatei.

use super::bausteine::{riss, riss_allgemein, umlauf};
use super::charon::Charon;
use super::elysion::Makaria;
use super::lethe::Lethe;
use super::phlegethon_tests::leistung;
use super::*;

const FS: f32 = 48_000.0;
const LETHE: GeraeteStimme = GeraeteStimme::MonoOta;
const CHARON: GeraeteStimme = GeraeteStimme::AcidLadder;
const ELYSION: GeraeteStimme = GeraeteStimme::SupersawPoly;
type Block = [f32; GERAET_PARAM_MAX];

fn mit(art: GeraeteStimme, paare: &[(&str, f32)]) -> Block {
    let mut w = vorgaben(art);
    for (kennung, wert) in paare {
        w[usize::from(param_index(art, kennung).expect(kennung))] = *wert;
    }
    w
}

/// Eine einfache Zahlenfolge in `[0, 1)` für die Extremwerte.
struct Wurf(u32);
impl Wurf {
    fn zahl(&mut self) -> f32 {
        self.0 = super::bausteine::splitmix32(self.0);
        (self.0 >> 8) as f32 / 16_777_216.0
    }
}

/// Ein Block, dessen Regler alle irgendwo in ihrem Bereich stehen, jeder dritte an einem Rand.
fn beliebig(art: GeraeteStimme, wurf: &mut Wurf) -> Block {
    let mut w = vorgaben(art);
    for (ziel, p) in w.iter_mut().zip(tafel(art)) {
        let t = match (wurf.zahl() * 6.0) as u8 {
            0 => 0.0,
            1 => 1.0,
            _ => wurf.zahl(),
        };
        let x = p.min as f32 + t * (p.max - p.min) as f32;
        *ziel = if p.stufen.is_some() { x.round() } else { x };
    }
    w
}

#[test]
fn riss_ist_bei_eins_die_saege_und_traegt_keinen_gleichanteil() {
    for d in [0.001, 0.02, 0.1] {
        for i in 0..1_000 {
            let u = f64::from(i) / 1_000.0;
            if u > 2.0 * d && u < 1.0 - 2.0 * d {
                assert!((riss(u, d, 1.0, 0.0) - (2.0 * u - 1.0)).abs() < 1e-12);
            }
        }
        for a in [1.0, 1.2, 1.5, 2.0, 2.6, 4.0] {
            for p0 in [0.0, 0.3, 0.531] {
                let n = 8_192;
                let summe: f64 = (0..n)
                    .map(|i| riss((f64::from(i) + 0.37) / f64::from(n), d, a, p0))
                    .sum();
                let mittel = summe / f64::from(n);
                assert!(mittel.abs() < 1e-3, "d {d} a {a} p0 {p0}: {mittel}");
            }
        }
    }
}

/// Eine Fahrt von 0 bis 24 Halbtönen bei 881 Hz: Unter 16 kHz liegen die Spiegelungen mindestens 25 dB tiefer als bei
/// einem Neubeginn ohne Glättung.
#[test]
fn riss_spiegelt_25_db_tiefer_als_ohne_glaettung() {
    let hz = 880.6;
    let d = hz / f64::from(FS);
    let rest = |x: &[f32]| {
        let p = leistung(x);
        let je_bin = f64::from(FS) / x.len() as f64;
        let (mut rest, mut ganz) = (0.0, 0.0);
        for (i, p) in p.iter().enumerate().skip(9) {
            let f = i as f64 * je_bin;
            if f > 16_000.0 {
                break;
            }
            ganz += p;
            if (f - (f / hz).round().max(1.0) * hz).abs() > 9.0 * je_bin {
                rest += p;
            }
        }
        10.0 * (rest / ganz).log10()
    };
    for ht in [0.0, 3.3, 7.0, 12.0, 16.5, 24.0] {
        let a = (ht / 12.0f64).exp2();
        let lauf = |glatt: bool| -> Vec<f32> {
            (0..32_768)
                .map(|i| {
                    let u = (f64::from(i) * d).fract();
                    let y = if glatt {
                        riss(u, d, a, 0.0)
                    } else {
                        2.0 * (a * u).fract() - 1.0
                    };
                    y as f32
                })
                .collect()
        };
        let (glatt, hart) = (rest(&lauf(true)), rest(&lauf(false)));
        assert!(
            glatt < hart - 25.0,
            "{ht} HT: {glatt:.1} gegen {hart:.1} dB"
        );
    }
}

/// Alle Regler von Lethe und Charon irgendwo in ihrem Bereich, auch am Rand: Der Ausgang bleibt endlich und begrenzt.
///
/// Lethes Grenze ist 40 (32 dB über voll), nicht 24: Vorstufe 24 dB, Resonanz 0,9 mit „Bass halten“ und voller Akzent
/// ergeben zusammen gut 26. Das ist die Verstärkung, die an den Reglern steht, kein Aufschaukeln; dahinter stehen der Pegel
/// der Spur und der Limiter.
#[test]
fn extremwerte_bleiben_begrenzt() {
    let mut wurf = Wurf(0x51_7E);
    for fall in 0..240 {
        let fs = [44_100.0, 48_000.0, 96_000.0][fall % 3];
        let note = 24 + (wurf.zahl() * 72.0) as u8;
        let w = beliebig(LETHE, &mut wurf);
        let mut l = Lethe::neu(fs, 11);
        l.starte_mit(fs, &w);
        l.anschlag(fs, note, 127, &w);
        let mut spitze = 0.0f32;
        for _ in 0..9_600 {
            spitze = spitze.max(l.naechstes(fs).abs());
        }
        assert!(
            spitze.is_finite() && spitze < 40.0,
            "Lethe {fall}: {spitze} mit {w:?}"
        );

        let w = beliebig(CHARON, &mut wurf);
        let mut leitung = vec![0.0f32; 32_768];
        let mut c = Charon::neu(fs);
        c.starte_mit(fs, &w);
        c.anschlag(fs, note.min(84), 127, &w);
        let mut spitze = 0.0f32;
        for _ in 0..9_600 {
            spitze = spitze.max(c.naechstes(fs, &mut leitung).abs());
        }
        assert!(
            spitze.is_finite() && spitze < 24.0,
            "Charon {fall}: {spitze} mit {w:?}"
        );
    }
}

/// Alter: Gleiche Saat gibt denselben Klang, jeder Anschlag weicht höchstens drei Cent ab, und bei null steht der Ton genau.
#[test]
fn alter_streut_wiederholbar_und_in_grenzen() {
    let hz = |w: &Block, saat: u32| -> Vec<f32> {
        let mut l = Lethe::neu(FS, saat);
        l.starte_mit(FS, w);
        (0..16)
            .map(|_| {
                l.anschlag(FS, 57, 100, w);
                l.naechstes(FS);
                l.innen(FS).ton_hz
            })
            .collect()
    };
    let alt = mit(LETHE, &[("lethe.age", 1.0)]);
    let (a, b) = (hz(&alt, 5), hz(&alt, 5));
    assert_eq!(a, b);
    assert_ne!(a, hz(&alt, 6));
    let cent = |f: f32| 1_200.0 * (f / 220.0).log2();
    assert!(a.iter().all(|f| cent(*f).abs() <= 3.01), "{a:?}");
    assert!(a.iter().any(|f| cent(*f).abs() > 0.5), "{a:?}");
    assert!(
        hz(&vorgaben(LETHE), 5)
            .iter()
            .all(|f| cent(*f).abs() < 1e-3)
    );

    let klang = |w: &Block, saat: u32| -> Vec<(f32, f32)> {
        let mut e = Makaria::neu(FS, saat);
        e.starte_mit(FS, w);
        e.anschlag(FS, 57, 100, w);
        (0..2_400).map(|_| e.naechstes_stereo(FS)).collect()
    };
    let alt = mit(ELYSION, &[("elysion.age", 1.0)]);
    assert_eq!(klang(&alt, 5), klang(&alt, 5));
    assert_ne!(klang(&alt, 5), klang(&vorgaben(ELYSION), 5));
}

/// Effektivwert der zweiten Hälfte.
fn rms(x: &[f32]) -> f64 {
    let x = &x[x.len() / 2..];
    (x.iter().map(|x| f64::from(*x) * f64::from(*x)).sum::<f64>() / x.len() as f64).sqrt()
}

/// Bass halten: Bei Resonanz 0,8 (`k` = 3,36) steht der Ton mit dem Schalter um `(1 + k)/(1 + 0,5·k)` höher als ohne.
#[test]
fn bass_halten_ist_der_ausgleich_der_resonanz() {
    let pegel = |halten: f32| {
        let w = mit(
            LETHE,
            &[
                ("filter.resonance", 0.8),
                ("lethe.sustain", 1.0),
                ("lethe.bassHold", halten),
            ],
        );
        let mut l = Lethe::neu(FS, 3);
        l.starte_mit(FS, &w);
        l.anschlag(FS, 33, 100, &w);
        rms(&(0..24_000).map(|_| l.naechstes(FS)).collect::<Vec<_>>())
    };
    let k = 4.2 * 0.8;
    assert!((pegel(1.0) / pegel(0.0) - (1.0 + k) / (1.0 + 0.5 * k)).abs() < 1e-3);
}

/// Biss: Über Filterfrequenz, Resonanz und beide Kerne bleibt die Leiter endlich und begrenzt; ihr Zustand wird nie verworfen.
#[test]
fn biss_bleibt_ueber_frequenz_und_resonanz_begrenzt() {
    use crate::audio::dsp::{Leiter, LeiterKern};
    let fs = f64::from(FS);
    for haerte in [1.0, 2.0, 4.0] {
        for r in [0.5, 0.8, 1.0] {
            for fc in [20.0, 60.0, 200.0, 800.0, 3_000.0, 12_000.0, 18_000.0] {
                let (mut hades, mut diode) = (Leiter::neu(), Leiter::neu());
                let mut spitze = 0.0f64;
                for i in 0..12_000 {
                    let x = 2.0 * (f64::from(i) * 110.0 / fs).fract() - 1.0;
                    let a = hades.schritt_kern(x, fc, r, fs, LeiterKern::Hades, haerte);
                    let b = diode.schritt_diode(x, fc, r, fs, haerte);
                    spitze = spitze.max(a.abs()).max(b.abs());
                }
                assert!(spitze < 4.0, "Härte {haerte}, r {r}, fc {fc}: {spitze}");
                assert_eq!(hades.ungueltig() + diode.ungueltig(), 0);
            }
        }
    }
}

/// Anstieg von Charon: Nach der halben Zeit steht der Verstärker auf der Hälfte, danach auf eins; die Vorgabe sind 2 ms.
#[test]
fn der_anstieg_von_charon_dauert_so_lange_wie_eingestellt() {
    for sekunden in [0.002f32, 0.03, 0.3] {
        let w = mit(
            CHARON,
            &[
                ("acid.attackSeconds", sekunden),
                ("acid.ampDecaySeconds", 30.0),
            ],
        );
        let mut leitung = vec![0.0f32; 32_768];
        let mut c = Charon::neu(FS);
        c.starte_mit(FS, &w);
        c.anschlag(FS, 45, 100, &w);
        let n = (sekunden * FS).round() as usize;
        for _ in 0..n / 2 {
            c.naechstes(FS, &mut leitung);
        }
        assert!(
            (c.sicht().4 - 0.5).abs() < 0.02,
            "{sekunden} s: {}",
            c.sicht().4
        );
        for _ in 0..n / 2 + 1 {
            c.naechstes(FS, &mut leitung);
        }
        assert!((c.sicht().4 - 1.0).abs() < 1e-9, "{sekunden} s");
    }
}

/// Offen fährt den gehaltenen Ton auf und wieder zu.
#[test]
fn offen_oeffnet_den_gehaltenen_ton() {
    let zu = mit(
        ELYSION,
        &[
            ("filter.baseHz", 400.0),
            ("elysion.width", 0.0),
            ("elysion.mix", 0.3),
        ],
    );
    let mut auf = zu;
    auf[usize::from(param_index(ELYSION, "elysion.open").unwrap())] = 1.0;
    let mut e = Makaria::neu(FS, 9);
    e.starte_mit(FS, &zu);
    e.anschlag(FS, 57, 100, &zu);
    let lauf = |e: &mut Makaria| -> (Vec<f32>, f32) {
        let mut seite = 0.0f32;
        let x = (0..9_600)
            .map(|_| {
                let (l, r) = e.naechstes_stereo(FS);
                seite = seite.max((l - r).abs());
                l + r
            })
            .collect();
        (x, seite)
    };
    let (dunkel, schmal) = lauf(&mut e);
    let hz = e.innen(FS).filter_hz;
    e.setze_werte(FS, &auf);
    let (hell, breit) = lauf(&mut e);
    assert!(schmal == 0.0 && breit > 0.02, "{schmal} / {breit}");
    assert!(
        e.innen(FS).filter_hz > 17_000.0,
        "{}",
        e.innen(FS).filter_hz
    );
    // Der Schritt von Wert zu Wert misst die Obertöne: Er wächst auf das Siebenfache.
    let hoehen = |x: &[f32]| rms(&x.windows(2).map(|x| x[1] - x[0]).collect::<Vec<_>>());
    assert!(
        hoehen(&hell) > 4.0 * hoehen(&dunkel),
        "{} / {}",
        hoehen(&hell),
        hoehen(&dunkel)
    );
    // Kein Sprung beim Umstellen: Der Schritt über die Naht ist nicht größer als der größte im offenen Klang.
    let naht = (hell[0] - dunkel[dunkel.len() - 1]).abs();
    let schritt = hell
        .windows(2)
        .fold(0.0f32, |a, x| a.max((x[1] - x[0]).abs()));
    assert!(naht <= schritt, "{naht} / {schritt}");
    e.setze_werte(FS, &zu);
    lauf(&mut e);
    assert!((e.innen(FS).filter_hz / hz - 1.0).abs() < 1e-3);
}

/// Die Vorgaben dieser Regler sind aus: Riss, Rückführung, Schwarm, Alter, Schreien, Biss und Offen null, Bass halten
/// aus, Anstieg 2 ms, Welle roh.
#[test]
fn die_vorgaben_aendern_nichts() {
    for (art, kennung, wert) in [
        (LETHE, "lethe.syncSemitones", 0.0),
        (LETHE, "lethe.syncEnvSemitones", 0.0),
        (LETHE, "lethe.feedback", 0.0),
        (LETHE, "lethe.bassHold", 0.0),
        (LETHE, "lethe.swarm", 0.0),
        (LETHE, "lethe.age", 0.0),
        (LETHE, "lethe.oscillator", 0.0),
        (LETHE, "lethe.lfoDamping", 0.0),
        (CHARON, "acid.scream", 0.0),
        (CHARON, "acid.attackSeconds", 0.002),
        (CHARON, "acid.bite", 0.0),
        (CHARON, "acid.oscillator", 0.0),
        (ELYSION, "elysion.open", 0.0),
        (ELYSION, "elysion.age", 0.0),
    ] {
        let i = usize::from(param_index(art, kennung).expect(kennung));
        assert_eq!(vorgaben(art)[i], wert, "{kennung}");
    }
}

#[test]
fn ein_neues_geraet_startet_mit_einem_fertigen_klang() {
    for art in [
        katalog::GeraeteArt::MonoSynth,
        katalog::GeraeteArt::WaveTable,
    ] {
        let erstes = &art.def().presets[0];
        assert!(!erstes.abweichungen.is_empty(), "{}", erstes.kennung);
    }
}

#[test]
fn die_styx_kits_folgen_dem_tempo() {
    for preset in katalog::GeraeteArt::TransitionFx.def().presets {
        for rolle in ["riser", "down", "sweep", "tonriser"] {
            assert!(
                preset
                    .abweichungen
                    .iter()
                    .any(|a| { a.rolle == rolle && a.kennung == "styx.timeBars" && a.wert >= 1.0 }),
                "{} {rolle}: feste Sekunden",
                preset.kennung
            );
        }
    }
}

#[test]
fn club_schlagzeug_und_baesse_haben_mehr_als_eine_vorlage() {
    let mut rollen: Vec<&str> = katalog::GeraeteArt::ClubDrums
        .def()
        .vorlagen
        .iter()
        .flat_map(katalog::VorlageDef::noten)
        .map(|n| n.rolle)
        .collect();
    rollen.sort_unstable();
    rollen.dedup();
    assert!(rollen.len() >= 10, "{rollen:?}");
    for (art, kennung) in [
        (katalog::GeraeteArt::MonoSynth, "lethe-gegenschlag"),
        (katalog::GeraeteArt::WaveTable, "phlegethon-gegenschlag"),
    ] {
        let vorlage = art.def().vorlagen.iter().find(|v| v.kennung == kennung);
        let schritte: Vec<u8> = vorlage
            .expect(kennung)
            .noten()
            .iter()
            .map(|n| n.schritt)
            .collect();
        assert_eq!(schritte, [3, 7, 11, 15, 16], "{kennung}");
    }
}

#[test]
fn ein_schwerer_ton_meldet_dem_livebudget_seinen_zuwachs() {
    use crate::audio::Stimme;
    use crate::audio::sequenzer::{Klangart, NotenDauer, NotenInstanzId, Sequenzer};
    let wave = GeraeteStimme::WavePoly;
    let mut seq = Sequenzer::neu(FS);
    seq.setze_klang(Stimme::Bass, Klangart::Geraet(wave));
    let mut satz = GeraeteSatz::neu();
    let mut e = GeraeteEintrag::vorgabe(Stimme::Bass, wave);
    e.werte = mit(
        wave,
        &[
            ("phlegethon.unison", 6.0),
            ("phlegethon.mix", 0.5),
            ("phlegethon.warpMode", 1.0),
        ],
    );
    assert!(satz.anhaengen(e));
    seq.setze_geraet_satz(&satz);
    seq.live_ein();
    let id = NotenInstanzId {
        generation: 1,
        container: 1,
        event: 1,
        occurrence: 0,
        loop_iteration: 0,
        sub_index: 0,
        reserved: 0,
    };
    let _ = seq.starte_instanz(Stimme::Bass, id, 48, 100, NotenDauer::Gate);
    assert!(seq.live_zuwachs(), "der Anschlag");
    seq.saeubere();
    assert!(seq.live_zuwachs(), "der erste Block wiegt den Ton");
    seq.saeubere();
    assert!(!seq.live_zuwachs(), "ein laufender Ton meldet nichts mehr");
}

/// Der kurze Weg gibt dieselben Bits: die gewöhnliche Säge ohne Bibliotheksruf und Division wie der Riss für jedes `a` und
/// `p0`, und der gebrochene Teil einer Phase wie `x − ⌊x⌋`. Kontrolle: Einen Frame versetzt gibt die Säge andere Werte.
#[test]
fn der_kurze_weg_gibt_dieselben_bits() {
    let mut anders = 0;
    for d in [0.000_7f64, 0.013, 0.11, 0.449] {
        for n in 0..4_000 {
            // Dicht um den Sprung, dazwischen gleichmäßig.
            let weit = f64::from(n) / 4_000.0;
            for u in [weit, weit * 3.0 * d % 1.0, 1.0 - (weit + 1e-9) * 2.2 * d] {
                let ist = riss(u, d, 1.0, 0.0);
                assert_eq!(
                    ist.to_bits(),
                    riss_allgemein(u, d, 1.0, 0.0).to_bits(),
                    "{u}, {d}"
                );
                anders += u32::from(ist != riss(umlauf(u + d), d, 1.0, 0.0));
            }
        }
    }
    assert!(anders > 40_000, "Kontrolle: {anders}");
    for n in -4_500..=9_000 {
        let x = f64::from(n) / 3_000.0;
        assert_eq!(umlauf(x), x - x.floor(), "{x}");
    }
    assert!(umlauf(f64::NAN).is_nan());
}
