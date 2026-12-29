//! Prüfvektoren von Charon. Alles im Speicher, keine Hördatei.

use super::bausteine::{toward, toward_faktor};
use super::charon::{rechteck, saege, saege_vorstufe};
use super::*;
use crate::audio::Stimme;
use crate::audio::dsp::LeiterKern;
use crate::audio::sequenzer::{Klangart, Klangzustand, NotenDauer, NotenInstanzId, Sequenzer};

const FS: f32 = 48_000.0;
const SPUR: Stimme = Stimme::Bass;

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

/// Was je Frame aufgezeichnet wird, gelesen nach den Ereignissen und vor dem Rechnen.
#[derive(Default)]
struct Spur {
    aus: Vec<f32>,
    e: Vec<f64>,
    gate: Vec<bool>,
    p: Vec<f64>,
    fast: Vec<f64>,
}

impl Spur {
    /// Frames, an denen das Gate wechselt, mit dem neuen Stand.
    fn gatewechsel(&self) -> Vec<(usize, bool)> {
        let mut vorher = false;
        let mut w = Vec::new();
        for (n, g) in self.gate.iter().enumerate() {
            if *g != vorher {
                w.push((n, *g));
                vorher = *g;
            }
        }
        w
    }

    /// Frames, an denen der Hauptverlauf neu beginnt: Nur ein Neuanschlag setzt
    /// `E = 1`; danach klingt `E` ab dem ersten gerechneten Frame ab.
    fn hauptimpulse(&self) -> Vec<usize> {
        (0..self.e.len()).filter(|n| self.e[*n] == 1.0).collect()
    }
}

/// Ein Sequenzer mit Charon auf der Bassspur und den Werten `werte`.
fn charon_sequenzer(fs: f32, werte: [f32; GERAET_PARAM_MAX]) -> Sequenzer {
    let mut seq = Sequenzer::neu(fs);
    seq.setze_klang(SPUR, Klangart::Geraet(GeraeteStimme::AcidLadder));
    let mut satz = GeraeteSatz::neu();
    let mut e = GeraeteEintrag::vorgabe(SPUR, GeraeteStimme::AcidLadder);
    e.werte = werte;
    e.saat = bausteine::spursaat("geraet:charon", 0);
    assert!(satz.anhaengen(e));
    seq.setze_geraet_satz(&satz);
    seq
}

fn grund() -> [f32; GERAET_PARAM_MAX] {
    vorgaben(GeraeteStimme::AcidLadder)
}

/// Rendert `frames` Frames; Ereignisse am selben Frame in Listenfolge (Aus vor An
/// liefert der Planer, `ORDER_STOP` vor `ORDER_START`). `block` > 0 säubert den
/// Pool nach jedem Block (Blockgrenze), `bloecke` wechselt die Grössen reihum.
fn rendere(
    seq: &mut Sequenzer,
    ereignisse: &[(usize, Ereignis)],
    frames: usize,
    bloecke: &[usize],
) -> Spur {
    let mut spur = Spur::default();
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
            .and_then(|z| z.charon().map(|c| c.sicht()));
        let (e, gate, p, fast, _v) = sicht.unwrap_or((0.0, false, f64::NAN, 0.0, 0.0));
        spur.e.push(e);
        spur.gate.push(gate);
        spur.p.push(p);
        spur.fast.push(fast);
        // Wie im Callback: die gemerkten Reglerzeilen einmal je Frame, vor dem Rendern.
        seq.regler_uebergeben();
        let mut summen = [0.0f32; crate::audio::MAX_STIMMEN];
        let _ = seq
            .instanzstimmen
            .naechste_summen(&seq.spur.clips, &mut summen);
        spur.aus.push(summen[SPUR.index()]);
        if !bloecke.is_empty() {
            im_block += 1;
            if im_block == bloecke[welcher % bloecke.len()] {
                seq.instanzstimmen.saeubere();
                im_block = 0;
                welcher += 1;
            }
        }
    }
    spur
}

/// Ein Lauf bei 120 BPM, 960 PPQ, ein Tick = 25 Frames: Note 48 (0…300 Ticks, ragt
/// in die nächste), Note 60 mit Anschlag 127 (240…360), Pause, Note 48 (720…840).
fn integration_eins() -> Vec<(usize, Ereignis)> {
    vec![
        (0, Ereignis::An(48, 100, 1)),
        (6_000, Ereignis::An(60, 127, 2)),
        (7_500, Ereignis::Aus(1)),
        (9_000, Ereignis::Aus(2)),
        (18_000, Ereignis::An(48, 100, 3)),
        (21_000, Ereignis::Aus(3)),
    ]
}

/// `toward` von 48 auf 60 mit τ = 35 ms bei 48 kHz steht nach 1680 Aktualisierungen
/// bei 55,58545; τ = 0 setzt das Ziel.
#[test]
fn ch4_toward() {
    let c = toward_faktor(48_000.0, 0.035);
    let mut v = 48.0;
    for _ in 0..1_680 {
        v = toward(v, 60.0, c);
    }
    println!("nach 1680 Schritten {v:.8}");
    assert!((v - 55.585_45).abs() < 1e-5, "{v}");
    assert_eq!(toward(48.0, 60.0, toward_faktor(48_000.0, 0.0)), 60.0);
}

/// Gate auf bei 0, zu bei 9000, auf bei 18 000, zu bei 21 000; bei 6000 wechseln
/// Ziel und Akzent ohne neuen Hauptimpuls. Dazu: 35 ms nach dem Zielwechsel steht
/// `p` bei 55,58545.
#[test]
fn integration_eins_b() {
    let mut seq = charon_sequenzer(FS, grund());
    let s = rendere(&mut seq, &integration_eins(), 24_000, &[]);
    assert_eq!(
        s.gatewechsel(),
        vec![(0, true), (9_000, false), (18_000, true), (21_000, false)]
    );
    assert_eq!(s.hauptimpulse(), vec![0, 18_000], "Hauptimpulse");
    assert_eq!(s.fast[5_999], 0.0, "vor dem Ziel kein Akzent");
    assert!(s.fast[6_100] > 1e-3, "ab dem Ziel wirkt der Akzent");
    let p = s.p[6_000 + 1_680];
    println!("p 35 ms nach dem Zielwechsel {p:.6}");
    assert!((p - 55.585_45).abs() < 1e-4, "p = {p}");
    assert!(s.aus.iter().all(|x| x.is_finite()));
    assert!(s.aus[100..9_000].iter().any(|x| x.abs() > 1e-3), "still");
}

/// Dieselbe Folge mit Blockgrössen 1, 31, 64, 127, 128, 257, 512, 1024 und
/// wechselnden Grössen: Ereignisindizes gleich, Ausgang bitgleich.
#[test]
fn blockgroessen_b() {
    let bits = |s: &Spur| s.aus.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    let mut seq = charon_sequenzer(FS, grund());
    let bezug = rendere(&mut seq, &integration_eins(), 24_000, &[]);
    let muster: [&[usize]; 9] = [
        &[1],
        &[31],
        &[64],
        &[127],
        &[128],
        &[257],
        &[512],
        &[1_024],
        &[31, 64, 257, 1, 128],
    ];
    for bloecke in muster {
        let mut seq = charon_sequenzer(FS, grund());
        let s = rendere(&mut seq, &integration_eins(), 24_000, bloecke);
        assert_eq!(s.gatewechsel(), bezug.gatewechsel(), "Blöcke {bloecke:?}");
        assert_eq!(s.hauptimpulse(), bezug.hauptimpulse(), "Blöcke {bloecke:?}");
        assert_eq!(bits(&s), bits(&bezug), "Blöcke {bloecke:?}");
    }
}

/// Vier Bauarten liegen am Gerät, die erste bleibt die, mit der sich ein Klang vorstellt. Keine gleitet ins Leere, auch
/// nicht am Taktende.
#[test]
fn die_vorlagen_sind_vier_bauarten_und_gleiten_nie_ins_leere() {
    let vorlagen = GeraeteArt::AcidBass.def().vorlagen;
    let kennungen: Vec<&str> = vorlagen.iter().map(|v| v.kennung).collect();
    assert_eq!(
        kennungen,
        [
            "charon-versuch-a",
            "charon-grundton",
            "charon-dreier",
            "charon-antwort"
        ]
    );
    for v in vorlagen {
        for (i, schritt) in v.toene.iter().enumerate() {
            let folge = &v.toene[(i + 1) % v.toene.len()];
            assert!(
                schritt.laenge_ticks <= 240 || folge.ton != 0,
                "{}: Schritt {} gleitet ins Leere",
                v.kennung,
                i + 1
            );
        }
    }
    let grundtoene = vorlagen[1].toene.iter().filter(|s| s.ton == 41).count();
    assert_eq!(
        grundtoene, 12,
        "zwölf von sechzehn Schritten stehen auf dem Grundton"
    );
    let akzente: Vec<usize> = (1..=16usize)
        .filter(|s| vorlagen[2].toene[s - 1].akzent)
        .collect();
    assert_eq!(akzente, [1, 4, 7, 10, 13], "alle drei Schritte");
    assert_eq!(vorlagen[3].toene[0].ton, 0, "die Eins bleibt frei");
}

/// Der Prüftakt als Ereignisse bei 138 BPM, ein Takt aus dem Katalog. `binden`:
/// gleitende Schritte ragen in den Folgeschritt, sonst Gate 0,5. `akzente`:
/// Anschlag 127 auf den Akzentschritten.
fn versuch_a(binden: bool, akzente: bool, takte: usize) -> (Vec<(usize, Ereignis)>, Vec<usize>) {
    let vorlage = GeraeteArt::AcidBass
        .def()
        .vorlagen
        .iter()
        .find(|v| v.kennung == "charon-versuch-a")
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
            let laenge = if t.laenge_ticks > 240 && !binden {
                120
            } else {
                t.laenge_ticks
            };
            let vel = if akzente && t.akzent { 127 } else { 100 };
            roh.push((frame(start), 1, Ereignis::An(t.ton, vel, k)));
            roh.push((frame(start + laenge), 0, Ereignis::Aus(k)));
        }
    }
    // Am selben Frame erst Aus, dann An (ORDER_STOP vor ORDER_START).
    roh.sort_by_key(|(f, ordnung, _)| (*f, *ordnung));
    (roh.into_iter().map(|(f, _, e)| (f, e)).collect(), starts)
}

/// A0 hat 14 Hauptimpulse; A1 (vier Bindungen) an den vier Zielnoten keinen neuen
/// Hauptimpuls, `p` dort stetig.
#[test]
fn versuch_a_b() {
    let (a0, starts) = versuch_a(false, false, 1);
    let mut seq = charon_sequenzer(FS, grund());
    let s0 = rendere(&mut seq, &a0, starts[15] + 6_000, &[]);
    assert_eq!(s0.hauptimpulse().len(), 14, "A0: {:?}", s0.hauptimpulse());

    let (a1, starts) = versuch_a(true, false, 1);
    let mut seq = charon_sequenzer(FS, grund());
    let s1 = rendere(&mut seq, &a1, starts[15] + 6_000, &[]);
    let impulse = s1.hauptimpulse();
    assert_eq!(impulse.len(), 10, "A1: {impulse:?}");
    // Ziele der Bindungen: Schritte 3, 7, 12 und 16 (ab 1).
    for schritt in [3usize, 7, 12, 16] {
        let f = starts[schritt - 1];
        assert!(
            !impulse.contains(&f),
            "Schritt {schritt}: neuer Hauptimpuls"
        );
        let sprung = (s1.p[f + 1] - s1.p[f])
            .abs()
            .max((s1.p[f] - s1.p[f - 1]).abs());
        assert!(sprung < 0.05, "Schritt {schritt}: p springt um {sprung}");
        assert!(
            s1.gate[f - 1] && s1.gate[f],
            "Schritt {schritt}: Gate bleibt offen"
        );
    }
    // Kontrolle: springt p an denselben Stellen.
    let f = starts[2];
    assert!((s0.p[f] - s0.p[f - 1]).abs() > 1.0 || s0.p[f - 1].is_nan());
}

/// PolyBLEP. `saw(0, d) = 0`; die Nutzbins des Sägezahns folgen der Fourier-Reihe
/// `−2 sin(2πhu)/(πh)`, und die Energie ausserhalb der Nutzbins liegt deutlich
/// unter der des nackten Sägezahns.
#[test]
fn polyblep() {
    for d in [0.001, 0.01, 0.1, 0.3] {
        assert_eq!(saege(0.0, d), 0.0, "d = {d}");
    }
    // Kohärent: 37 Perioden in 4800 Frames, 370 Hz bei 48 kHz.
    let (n, perioden) = (4_800usize, 37usize);
    let d = perioden as f64 / n as f64;
    let welle = |blep: bool| -> Vec<f64> {
        let mut u = 0.0f64;
        (0..n)
            .map(|_| {
                let w = if blep { saege(u, d) } else { 2.0 * u - 1.0 };
                let x = u + d;
                u = x - x.floor();
                w
            })
            .collect()
    };
    let bin = |x: &[f64], b: usize| -> (f64, f64) {
        let (mut re, mut im) = (0.0, 0.0);
        for (k, v) in x.iter().enumerate() {
            let w = 2.0 * core::f64::consts::PI * (b * k) as f64 / n as f64;
            re += v * w.cos();
            im -= v * w.sin();
        }
        (re * 2.0 / n as f64, im * 2.0 / n as f64)
    };
    let blep = welle(true);
    let nackt = welle(false);
    let mut hoechst = 0.0f64;
    for h in 1..=12usize {
        // −2 sin(2πhu)/(πh): Imaginärteil +2/(πh) im Bin h·37 bei dieser Normierung.
        let (re, im) = bin(&blep, h * perioden);
        let soll = 2.0 / (core::f64::consts::PI * h as f64);
        let betrag = (re * re + im * im).sqrt();
        let fehler = (betrag - soll).abs() / soll;
        hoechst = hoechst.max(fehler);
        assert!(im > 0.0, "h = {h}: Vorzeichen");
    }
    // Die Zweipunktkorrektur dämpft hohe Teiltöne leicht: bei h = 12 rund 2,8 %.
    println!("Nutzbins 1..12: grösster relativer Betragsfehler {hoechst:.4}");
    assert!(hoechst < 0.03, "{hoechst}");
    let ausser = |x: &[f64]| -> f64 {
        (1..n / 2)
            .filter(|b| b % perioden != 0)
            .map(|b| {
                let (re, im) = bin(x, b);
                re * re + im * im
            })
            .sum()
    };
    let (e_blep, e_nackt) = (ausser(&blep), ausser(&nackt));
    println!("Energie ausserhalb der Nutzbins: PolyBLEP {e_blep:.3e}, nackt {e_nackt:.3e}");
    assert!(e_blep < 0.25 * e_nackt, "{e_blep} gegen {e_nackt}");
    // Rechteck: an den Flanken korrigiert, im Mittel ohne Gleichanteil.
    let mut u = 0.0f64;
    let mittel = (0..n)
        .map(|_| {
            let w = rechteck(u, d);
            let x = u + d;
            u = x - x.floor();
            w
        })
        .sum::<f64>()
        / n as f64;
    assert!(mittel.abs() < 1e-3, "Rechteck Gleichanteil {mittel}");
}

/// Nach einer Bindung schneidet das Note-Off der älteren Kennung nicht; das der
/// neuen schliesst das Gate.
#[test]
fn aeltere_off_kennung() {
    let mut seq = charon_sequenzer(FS, grund());
    let ereignisse = [
        (0, Ereignis::An(48, 100, 1)),
        (1_000, Ereignis::An(53, 100, 2)),
        (1_200, Ereignis::Aus(1)),
        (3_000, Ereignis::Aus(2)),
    ];
    let s = rendere(&mut seq, &ereignisse, 4_000, &[]);
    assert_eq!(s.gatewechsel(), vec![(0, true), (3_000, false)]);
    assert_eq!(s.hauptimpulse(), vec![0]);
    assert!(!seq.beende_instanz(id(1)), "die alte Kennung trifft nichts");
}

/// Ein Neuanschlag in den Ausklang übernimmt die klingende Instanz: kein zweiter
/// Platz, Hauptverlauf neu.
#[test]
fn der_neuanschlag_uebernimmt_die_klingende_instanz() {
    let mut seq = charon_sequenzer(FS, grund());
    let ereignisse = [
        (0, Ereignis::An(48, 100, 1)),
        (2_000, Ereignis::Aus(1)),
        (2_400, Ereignis::An(41, 100, 2)),
    ];
    let s = rendere(&mut seq, &ereignisse, 2_401, &[]);
    assert_eq!(s.hauptimpulse(), vec![0, 2_400]);
    assert_eq!(seq.instanzstimmen.aktive_stimmen(), 1, "eine Instanz");
    // Charon zählt im Livebudget doppelt (`Merkmale::gewicht`): 2 heisst eine Instanz ohne Ausklangplatz.
    assert_eq!(seq.instanzstimmen.live_zahl(), 2, "kein Ausklangplatz");
}

/// Ein sofort wirkender Regler erreicht die laufende Instanz.
#[test]
fn ein_regler_wirkt_sofort_auf_die_laufende_instanz() {
    let lauf = |griff: bool| {
        let mut seq = charon_sequenzer(FS, grund());
        let mut s = rendere(&mut seq, &[(0, Ereignis::An(45, 100, 1))], 1_000, &[]);
        if griff {
            let i = param_index(GeraeteStimme::AcidLadder, "filter.baseHz").unwrap();
            seq.setze_geraet_param(SPUR, i, 2_000.0);
        }
        let t = rendere(&mut seq, &[], 1_000, &[]);
        s.aus.extend(t.aus);
        s.aus
    };
    let (ohne, mit) = (lauf(false), lauf(true));
    assert_eq!(ohne[..1_000], mit[..1_000]);
    assert_ne!(ohne[1_000..], mit[1_000..], "der Griff wirkt nicht");
}

/// Bei 44,1 kHz rechnet Charon seine Zeiten neu: Die Anschlagsrampe dauert
/// `round(0,002 · Fs)` Frames, der Hauptverlauf steht nach 180 ms bei 1/e, und das
/// Gleiten erreicht nach 35 ms denselben Wert wie bei 48 kHz.
#[test]
fn ratenwechsel() {
    for fs in [44_100.0f32, 48_000.0] {
        let f = f64::from(fs);
        let mut z = GeraeteZustand::neu(GeraeteStimme::AcidLadder, fs);
        z.anschlag(48, 100, &grund(), 1, Metallquelle::OHNE);
        let rampe = (0.002 * f).round() as usize;
        let mut v_bei = Vec::new();
        for _ in 0..rampe + 1 {
            v_bei.push(z.charon().unwrap().sicht().4);
            let _ = z.naechstes();
        }
        assert!(
            v_bei[rampe - 1] < 1.0 && v_bei[rampe] == 1.0,
            "Fs {fs}: Rampe"
        );
        let mut z = GeraeteZustand::neu(GeraeteStimme::AcidLadder, fs);
        z.anschlag(48, 100, &grund(), 1, Metallquelle::OHNE);
        z.binde(60, 100, &grund(), 1, Metallquelle::OHNE);
        let n = (0.035 * f).round() as usize;
        for _ in 0..n {
            let _ = z.naechstes();
        }
        let (_, _, p, _, _) = z.charon().unwrap().sicht();
        // Eine halbe Abtastung Rundung der 35 ms erlaubt ±0,005 HT.
        assert!((p - 55.585_45).abs() < 5e-3, "Fs {fs}: p = {p}");
        let m = (0.18 * f).round() as usize - n;
        for _ in 0..m {
            let _ = z.naechstes();
        }
        let e = z.charon().unwrap().sicht().0;
        assert!((e - (-1.0f64).exp()).abs() < 1e-3, "Fs {fs}: E = {e}");
    }
}

/// Charon bleibt im festen Feld von höchstens 384 B.
#[test]
fn groesse_charon() {
    use std::mem::size_of;
    let charon = size_of::<super::charon::Charon>();
    let geraet = size_of::<GeraeteZustand>();
    let ganz = size_of::<Klangzustand>();
    println!("Größe: Charon {charon} B, GeraeteZustand {geraet} B, Klangzustand {ganz} B");
    // Höchstens 384 B je Spur.
    assert!(geraet <= 384 && ganz <= 384, "{geraet} / {ganz}");
}

/// `cargo test g2_charon -- --ignored --nocapture`.
#[test]
#[ignore = "Messung"]
fn charon_kosten() {
    let mut z = GeraeteZustand::neu(GeraeteStimme::AcidLadder, FS);
    z.anschlag(41, 127, &grund(), 1, Metallquelle::OHNE);
    let mut zeiten = Vec::new();
    let mut summe = 0.0f32;
    for b in 0..400 {
        if b % 20 == 0 {
            z.anschlag(41 + (b % 7) as u8, 127, &grund(), 1, Metallquelle::OHNE);
        }
        let t = std::time::Instant::now();
        for _ in 0..480 {
            summe += z.naechstes();
        }
        zeiten.push(t.elapsed().as_secs_f64() * 1e6);
    }
    zeiten.sort_by(f64::total_cmp);
    println!(
        "Charon: Median {:.1} µs, p95 {:.1} µs je 480er-Block (Summe {summe})",
        zeiten[zeiten.len() / 2],
        zeiten[zeiten.len() * 95 / 100]
    );
}

/// Fünf dunkle Presets folgen der Taste; ihre Filterbasis ist mit 2^Tonfolge malgenommen, damit Note 36
/// unverändert klingt.
#[test]
fn die_charonpresets_tragen_die_zahlen_des_bauplans() {
    let soll: [(&str, [f32; 8]); 21] = [
        (
            "charon-club-mitte",
            [0.0, 615.6, 0.55, 1.8, 0.45, 0.4, 0.02, 0.3],
        ),
        (
            "charon-club-rollend",
            [0.0, 333.5, 0.3, 1.5, 0.12, 0.0, 0.0, 0.6],
        ),
        (
            "charon-club-hoehepunkt",
            [0.0, 650.0, 0.85, 2.0, 0.35, 0.5, 0.02, 0.0],
        ),
        (
            "charon-club-boden",
            [0.0, 520.0, 0.78, 2.2, 0.28, 0.6, 0.035, 0.3],
        ),
        (
            "charon-grund",
            [0.0, 210.0, 0.78, 3.2, 0.18, 0.72, 0.035, 0.0],
        ),
        (
            "charon-rund",
            [1.0, 452.5, 0.35, 1.2, 0.60, 0.40, 0.035, 0.5],
        ),
        (
            "charon-brodeln",
            [0.0, 140.0, 0.90, 4.5, 0.35, 0.85, 0.035, 0.0],
        ),
        (
            "charon-gummi",
            [0.0, 90.0, 0.55, 5.0, 0.09, 0.60, 0.060, 0.0],
        ),
        (
            "charon-schrill",
            [0.0, 480.0, 0.95, 4.6, 0.10, 0.95, 0.025, 0.0],
        ),
        (
            "charon-hohl",
            [1.0, 500.0, 0.70, 2.0, 0.20, 0.60, 0.035, 0.5],
        ),
        (
            "charon-dunkel",
            [0.0, 90.9, 0.60, 2.5, 1.20, 0.50, 0.050, 0.6],
        ),
        (
            "charon-gleiter",
            [0.0, 400.0, 0.70, 2.2, 0.30, 0.70, 0.120, 0.0],
        ),
        (
            "charon-pedal",
            [0.0, 240.0, 0.80, 3.4, 0.20, 0.80, 0.035, 0.0],
        ),
        (
            "charon-saeure",
            [0.0, 300.0, 0.90, 4.2, 0.14, 0.90, 0.035, 0.0],
        ),
        (
            "charon-warm",
            [0.0, 180.0, 0.65, 2.6, 0.32, 0.60, 0.035, 0.0],
        ),
        (
            "charon-roehre",
            [0.0, 220.0, 0.75, 3.0, 0.22, 0.70, 0.035, 0.0],
        ),
        (
            "charon-kratzer",
            [1.0, 380.0, 0.85, 3.8, 0.12, 0.85, 0.035, 0.0],
        ),
        (
            "charon-wild",
            [0.0, 210.0, 0.90, 4.0, 0.18, 0.72, 0.035, 0.0],
        ),
        (
            "charon-blips",
            [0.0, 210.0, 0.70, 4.0, 0.08, 0.72, 0.035, 0.0],
        ),
        (
            "charon-drone",
            [0.0, 210.0, 0.85, 3.2, 1.5, 0.72, 0.25, 0.0],
        ),
        (
            "charon-original",
            [0.0, 277.1, 0.78, 3.2, 0.18, 0.72, 0.015, 0.4],
        ),
    ];
    let drive: [(&str, [f32; 3]); 9] = [
        ("charon-club-mitte", [4.0, 0.0, 16_000.0]),
        ("charon-club-rollend", [4.0, 0.0, 16_000.0]),
        ("charon-club-hoehepunkt", [6.0, 0.0, 16_000.0]),
        ("charon-club-boden", [7.0, 0.0, 14_000.0]),
        ("charon-pedal", [18.0, 1.0, 4_500.0]),
        ("charon-saeure", [30.0, 1.0, 8_000.0]),
        ("charon-warm", [10.0, 0.0, 3_000.0]),
        ("charon-roehre", [8.0, 2.0, 5_000.0]),
        ("charon-kratzer", [24.0, 2.0, 12_000.0]),
    ];
    let teufel: [(&str, [f32; 5]); 8] = [
        ("charon-club-mitte", [0.2, 3.0, 0.0, 1.0, 1.0]),
        ("charon-club-rollend", [0.2, 0.2, 0.0, 1.0, 1.0]),
        ("charon-club-hoehepunkt", [0.2, 3.0, 0.0, 1.0, 1.0]),
        ("charon-club-boden", [0.2, 3.0, 0.0, 1.0, 1.0]),
        ("charon-wild", [0.4, 3.0, 18.0, 0.0, 0.0]),
        ("charon-blips", [0.065, 0.05, 0.0, 0.0, 0.0]),
        ("charon-drone", [0.065, 30.0, 0.0, 0.0, 0.0]),
        ("charon-original", [0.2, 3.0, 0.0, 1.0, 1.0]),
    ];
    assert!(GeraeteArt::AcidBass.def().presets.len() >= soll.len());
    for (kennung, z) in soll {
        let w = preset(GeraeteArt::AcidBass, kennung)
            .unwrap()
            .werte_fuer("bass")
            .unwrap();
        // Tafelreihenfolge: Welle, Stimmung, Filter, Resonanz, Hüllkurve, Abklingen, Akzent, Gleiten, Tonfolge,
        // Drive, Kennlinie, Ton.
        let ist = [w[0], w[2], w[3], w[4], w[5], w[6], w[7], w[8]];
        assert_eq!(ist, z, "{kennung}");
        assert_eq!(w[1], 0.0, "{kennung}: Stimmung");
        let soll_drive = drive
            .iter()
            .find(|(k, _)| *k == kennung)
            .map_or([0.0, 0.0, 6_000.0], |(_, d)| *d);
        assert_eq!([w[9], w[10], w[11]], soll_drive, "{kennung}: Drive");
        // Dahinter: Akzentabklingen, Lautstärkeabklingen, Vorstufe, Kern, Akzent-Sog.
        let soll_teufel = teufel
            .iter()
            .find(|(k, _)| *k == kennung)
            .map_or([0.065, 3.0, 0.0, 0.0, 0.0], |(_, d)| *d);
        assert_eq!(
            [w[12], w[13], w[14], w[15], w[16]],
            soll_teufel,
            "{kennung}: Ausbau"
        );
        let soll_unterton = if kennung == "charon-club-boden" {
            0.35
        } else {
            0.0
        };
        assert_eq!(w[23], soll_unterton, "{kennung}: Unterton");
    }
}

/// Die Drive-Regler stehen an den Plätzen 9, 10 und 11 der Tafel, wie Charon sie
/// liest; die Kennlinie rastet auf ihre drei Stufen, Drive und Ton werden begrenzt.
#[test]
fn die_driveregler_stehen_an_ihrem_platz() {
    let s = GeraeteStimme::AcidLadder;
    assert_eq!(param_index(s, "acid.driveDb"), Some(9));
    assert_eq!(param_index(s, "acid.driveArt"), Some(10));
    assert_eq!(param_index(s, "acid.driveTon"), Some(11));
    let (_, w, h) = wert_pruefen(s, "acid.driveArt", 1.6).unwrap();
    assert_eq!((w, h.is_some()), (2.0, true));
    let (_, w, _) = wert_pruefen(s, "acid.driveDb", 50.0).unwrap();
    assert_eq!(w, 36.0);
    let (_, w, _) = wert_pruefen(s, "acid.driveTon", 200.0).unwrap();
    assert_eq!(w, 1_000.0);
    let v = vorgaben(s);
    assert_eq!([v[9], v[10], v[11]], [0.0, 0.0, 6_000.0]);
}

/// Mit Leitung und Drive 0 rechnet Charon Bit für Bit wie ohne Drive-Weg — am Stück
/// und mit Säuberung nach 128, 480 und 1024 Frames, mit Bindung, Neuanschlag und
/// Reglergriff; die Leitung bleibt unberührt.
#[test]
fn drive_null_ist_bitgleich_zum_weg_ohne_drive() {
    let lauf = |block: usize, mit_leitung: bool| -> (Vec<u32>, bool) {
        let mut z = GeraeteZustand::neu(GeraeteStimme::AcidLadder, FS);
        let mut leitung = vec![0.0f32; 1_024];
        let mut aus = Vec::with_capacity(24_000);
        let mut werte = grund();
        for n in 0..24_000usize {
            match n {
                0 => z.anschlag(41, 127, &werte, 1, Metallquelle::OHNE),
                3_000 => z.binde(53, 100, &werte, 1, Metallquelle::OHNE),
                6_000 => z.loslassen(),
                7_000 => z.anschlag(44, 100, &werte, 1, Metallquelle::OHNE),
                8_000 => {
                    werte[2] = 900.0;
                    z.setze_werte(&werte);
                }
                9_500 => z.loslassen(),
                _ => {}
            }
            let w = if mit_leitung {
                z.naechstes_mit(&mut leitung)
            } else {
                z.naechstes()
            };
            aus.push(w.to_bits());
            if block > 0 && (n + 1) % block == 0 {
                z.saeubere();
            }
        }
        (aus, leitung.iter().all(|x| *x == 0.0))
    };
    let (bezug, _) = lauf(0, false);
    assert!(
        bezug.iter().any(|b| f32::from_bits(*b).abs() > 1e-3),
        "still"
    );
    for block in [0usize, 128, 480, 1_024] {
        let (mit, leer) = lauf(block, true);
        assert!(mit == bezug, "Block {block}: nicht bitgleich");
        assert!(leer, "Block {block}: Drive 0 schreibt in die Leitung");
    }
}

/// Mit Drive bleibt Charon blockgrössenfest: Der Ausgang über den Sequenzer ist am
/// Stück und mit Blöcken 128, 480, 1024 und wechselnden Grössen bitgleich.
#[test]
fn drive_ist_blockgroessenfest() {
    let werte = preset(GeraeteArt::AcidBass, "charon-saeure")
        .unwrap()
        .werte_fuer("bass")
        .unwrap();
    let bits = |s: &Spur| s.aus.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    let mut seq = charon_sequenzer(FS, werte);
    let bezug = rendere(&mut seq, &integration_eins(), 24_000, &[]);
    assert!(bezug.aus.iter().any(|x| x.abs() > 1e-3), "still");
    let muster: [&[usize]; 4] = [&[128], &[480], &[1_024], &[31, 480, 1]];
    for bloecke in muster {
        let mut seq = charon_sequenzer(FS, werte);
        let s = rendere(&mut seq, &integration_eins(), 24_000, bloecke);
        assert!(bits(&s) == bits(&bezug), "Blöcke {bloecke:?}");
    }
}

/// Ein Ton mit Drive klingt in jeder Kennlinie aus, ohne dass Ausgang oder Leitung
/// subnormale Zahlen tragen, und die Instanz kommt binnen einer Sekunde zur Ruhe.
#[test]
fn drive_klingt_ohne_subnormale_zahlen_aus() {
    for art in [0.0f32, 1.0, 2.0] {
        let mut werte = grund();
        werte[9] = 24.0;
        werte[10] = art;
        let mut z = GeraeteZustand::neu(GeraeteStimme::AcidLadder, FS);
        let mut leitung = vec![0.0f32; 1_024];
        z.anschlag(41, 127, &werte, 1, Metallquelle::OHNE);
        let mut aus = Vec::new();
        for _ in 0..4_800 {
            aus.push(z.naechstes_mit(&mut leitung));
        }
        z.loslassen();
        let mut ruhe = None;
        for n in 0..96_000usize {
            aus.push(z.naechstes_mit(&mut leitung));
            if z.ruht() {
                ruhe = Some(n);
                break;
            }
        }
        let Some(ruhe) = ruhe else {
            panic!("Kennlinie {art}: kommt nicht zur Ruhe");
        };
        println!("Ausklang Kennlinie {art}: Ruhe {ruhe} Frames nach dem Loslassen");
        assert!(ruhe < 48_000, "Kennlinie {art}: {ruhe} Frames");
        assert!(
            aus.iter().all(|x| x.is_finite() && !x.is_subnormal()),
            "Kennlinie {art}: Ausgang"
        );
        assert!(
            leitung.iter().all(|x| !x.is_subnormal()),
            "Kennlinie {art}: Leitung"
        );
        assert!(
            aus[..4_800].iter().any(|x| x.abs() > 1e-2),
            "Kennlinie {art}: still"
        );
        // Kontrolle: Der Weg hat gerechnet.
        assert!(
            leitung.iter().any(|x| *x != 0.0),
            "Kennlinie {art}: Leitung unberührt"
        );
    }
}

/// Die Drive-Presets klingen über den Prüftakt endlich und hörbar anders als
/// derselbe Patch mit 0 dB Drive.
#[test]
fn die_drivepresets_klingen_anders_als_ohne_drive() {
    let (ereignisse, starts) = versuch_a(true, true, 1);
    let laenge = starts[15] + 12_000;
    for kennung in [
        "charon-pedal",
        "charon-saeure",
        "charon-warm",
        "charon-roehre",
        "charon-kratzer",
    ] {
        let mit = preset(GeraeteArt::AcidBass, kennung)
            .unwrap()
            .werte_fuer("bass")
            .unwrap();
        let mut ohne = mit;
        ohne[9] = 0.0;
        let mut seq = charon_sequenzer(FS, mit);
        let a = rendere(&mut seq, &ereignisse, laenge, &[480]);
        let mut seq = charon_sequenzer(FS, ohne);
        let b = rendere(&mut seq, &ereignisse, laenge, &[480]);
        assert!(a.aus.iter().all(|x| x.is_finite()), "{kennung}");
        let abstand = a
            .aus
            .iter()
            .zip(&b.aus)
            .map(|(x, y)| (x - y).abs())
            .fold(0.0f32, f32::max);
        println!("{kennung}: grösster Abstand zu 0 dB Drive {abstand:.4}");
        assert!(abstand > 1e-2, "{kennung}: Drive ohne Wirkung ({abstand})");
    }
}

/// `cargo test g2_charon_drive -- --ignored --nocapture`.
#[test]
#[ignore = "Messung"]
fn charon_drive_kosten() {
    let werte = preset(GeraeteArt::AcidBass, "charon-saeure")
        .unwrap()
        .werte_fuer("bass")
        .unwrap();
    let mut leitung = vec![0.0f32; 1_024];
    let mut z = GeraeteZustand::neu(GeraeteStimme::AcidLadder, FS);
    z.anschlag(41, 127, &werte, 1, Metallquelle::OHNE);
    let mut zeiten = Vec::new();
    let mut summe = 0.0f32;
    for b in 0..400 {
        if b % 20 == 0 {
            z.anschlag(41 + (b % 7) as u8, 127, &werte, 1, Metallquelle::OHNE);
        }
        let t = std::time::Instant::now();
        for _ in 0..480 {
            summe += z.naechstes_mit(&mut leitung);
        }
        zeiten.push(t.elapsed().as_secs_f64() * 1e6);
    }
    zeiten.sort_by(f64::total_cmp);
    println!(
        "Charon mit Drive: Median {:.1} µs, p95 {:.1} µs je 480er-Block (Summe {summe})",
        zeiten[zeiten.len() / 2],
        zeiten[zeiten.len() * 95 / 100]
    );
}

#[test]
fn ausbau_regler_stehen_an_ihrem_platz() {
    let s = GeraeteStimme::AcidLadder;
    for (kennung, platz) in [
        ("acid.accentDecaySeconds", 12),
        ("acid.ampDecaySeconds", 13),
        ("acid.overdriveDb", 14),
        ("acid.kern", 15),
        ("acid.sweepSpeed", 16),
    ] {
        assert_eq!(param_index(s, kennung), Some(platz), "{kennung}");
    }
    let v = vorgaben(s);
    assert_eq!(
        [v[12], v[13], v[14], v[15], v[16]],
        [0.065, 3.0, 0.0, 0.0, 0.0]
    );
    let (_, w, h) = wert_pruefen(s, "acid.kern", 0.7).unwrap();
    assert_eq!((w, h.is_some()), (1.0, true));
    let (_, w, _) = wert_pruefen(s, "acid.ampDecaySeconds", 99.0).unwrap();
    assert_eq!(w, 30.0);
    let (_, w, _) = wert_pruefen(s, "acid.overdriveDb", 50.0).unwrap();
    assert_eq!(w, 36.5);
}

/// Lautstärkeabklingen 0,05 s: 0,05 s nach der Anschlagsrampe steht `V` bei e⁻¹ (± 1 %); 30 s hält den Ton
/// (nach 2 s noch mindestens 0,99). Kontrolle: Die Vorgabe 3 s steht nach 0,05 s noch über 0,95.
#[test]
fn lautstaerkeabklingen() {
    let v_nach = |sekunden: f32, nach_s: f64| -> f64 {
        let mut werte = grund();
        werte[13] = sekunden;
        let mut z = GeraeteZustand::neu(GeraeteStimme::AcidLadder, FS);
        z.anschlag(48, 100, &werte, 1, Metallquelle::OHNE);
        let rampe = (0.002 * f64::from(FS)).round() as usize;
        let n = (nach_s * f64::from(FS)).round() as usize;
        for _ in 0..rampe + n {
            let _ = z.naechstes();
        }
        z.charon().unwrap().sicht().4
    };
    let (kurz, halten, vorgabe) = (v_nach(0.05, 0.05), v_nach(30.0, 2.0), v_nach(3.0, 0.05));
    println!(
        "Lautstärkeabklingen: 0,05 s {kurz:.5} (soll {:.5}), 30 s nach 2 s {halten:.5}, 3 s {vorgabe:.5}",
        (-1.0f64).exp()
    );
    assert!(
        (kurz / (-1.0f64).exp() - 1.0).abs() < 0.01,
        "0,05 s: V = {kurz}"
    );
    assert!(halten >= 0.99, "30 s: V = {halten}");
    assert!(vorgabe > 0.95, "Kontrolle 3 s: V = {vorgabe}");
}

/// Akzentabklingen 0,4 s bei Abklingen 2 s: Der Hauptverlauf einer Akzentnote steht 0,4 s nach dem Anschlag bei
/// e⁻¹ (± 1 %). Das Akzentabklingen wirkt getrennt vom Abklingen: bei 0,18 s ebenso 0,4 s.
#[test]
fn akzentabklingen() {
    let e_nach = |akzent_s: f32, abklingen_s: f32, nach_s: f64| -> f64 {
        let mut werte = grund();
        werte[5] = abklingen_s;
        werte[12] = akzent_s;
        let mut z = GeraeteZustand::neu(GeraeteStimme::AcidLadder, FS);
        z.anschlag(48, 127, &werte, 1, Metallquelle::OHNE);
        for _ in 0..(nach_s * f64::from(FS)).round() as usize {
            let _ = z.naechstes();
        }
        z.charon().unwrap().sicht().0
    };
    let e1 = (-1.0f64).exp();
    let (lang, getrennt, frueh) = (
        e_nach(0.4, 2.0, 0.4),
        e_nach(0.4, 0.18, 0.4),
        e_nach(0.4, 0.18, 0.18),
    );
    println!(
        "Akzentabklingen: 0,4 s bei 2 s E = {lang:.5}, bei 0,18 s E = {getrennt:.5} (soll {e1:.5}), nach 0,18 s {frueh:.5}"
    );
    assert!((lang / e1 - 1.0).abs() < 0.01, "0,4 s bei 2 s: E = {lang}");
    // Auch bei Abklingen 0,18 s gilt das Akzentabklingen 0,40 s.
    assert!(
        (getrennt / e1 - 1.0).abs() < 0.01,
        "0,4 s bei 0,18 s: E = {getrennt}"
    );
    // Kontrolle: Mit einem `min` beider Zeiten stünde E nach 0,18 s bei e⁻¹ (0,368); getrennt bei
    // e^(−0,45) = 0,638.
    assert!(frueh > 0.6, "0,4 s bei 0,18 s nach 0,18 s: E = {frueh}");
}

/// Der Prüftakt (A2) mit `werte`, gerendert in 480er-Blöcken; dazu der grösste Abstand zum Lauf mit
/// `bezug`.
fn versuch_a_gegen(werte: [f32; GERAET_PARAM_MAX], bezug: [f32; GERAET_PARAM_MAX]) -> (Spur, f32) {
    let (ereignisse, starts) = versuch_a(true, true, 1);
    let laenge = starts[15] + 12_000;
    let mut seq = charon_sequenzer(FS, werte);
    let a = rendere(&mut seq, &ereignisse, laenge, &[480]);
    let mut seq = charon_sequenzer(FS, bezug);
    let b = rendere(&mut seq, &ereignisse, laenge, &[480]);
    let abstand = a
        .aus
        .iter()
        .zip(&b.aus)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0f32, f32::max);
    (a, abstand)
}

fn spitze_von(s: &Spur) -> f32 {
    s.aus.iter().fold(0.0f32, |m, x| m.max(x.abs()))
}

/// Die Vorstufe bei 36,5 dB bleibt über den Prüftakt endlich und begrenzt — die Spitze wächst um weniger als 10 dB,
/// obwohl der Pegel in die Leiter um 36,5 dB steigt — und klingt anders als ohne.
#[test]
fn vorstufe_bleibt_endlich_und_begrenzt() {
    let mut mit = grund();
    mit[14] = 36.5;
    let (b, abstand) = versuch_a_gegen(mit, grund());
    let (a, _) = versuch_a_gegen(grund(), grund());
    let (sa, sb) = (spitze_von(&a), spitze_von(&b));
    println!("Vorstufe 36,5 dB: Spitze {sb:.4} gegen {sa:.4} ohne, Abstand {abstand:.4}");
    assert!(b.aus.iter().all(|x| x.is_finite()), "nicht endlich");
    assert!(sb < 3.16 * sa, "Spitze {sb} gegen {sa}");
    assert!(abstand > 1e-2, "die Vorstufe wirkt nicht ({abstand})");
}

/// Der Kern der Diodenleiter klingt über den Prüftakt endlich, hörbar und anders als der Kern `hades`. Er wechselt erst beim
/// Anschlag, nicht bei einem Reglergriff mitten im Ton.
#[test]
fn diodenkern_klingt_und_wechselt_beim_anschlag() {
    let mut dreinull = grund();
    dreinull[15] = 1.0;
    let (b, abstand) = versuch_a_gegen(dreinull, grund());
    let sb = spitze_von(&b);
    println!("Diodenkern: Spitze {sb:.4}, Abstand zu hades {abstand:.4}");
    assert!(b.aus.iter().all(|x| x.is_finite()), "nicht endlich");
    assert!(sb > 1e-2 && sb < 2.0, "Spitze {sb}");
    assert!(abstand > 1e-2, "der Kern wirkt nicht ({abstand})");
    let mut z = GeraeteZustand::neu(GeraeteStimme::AcidLadder, FS);
    z.anschlag(48, 100, &grund(), 1, Metallquelle::OHNE);
    z.setze_werte(&dreinull);
    assert_eq!(
        z.charon().unwrap().sog_sicht().1,
        LeiterKern::Hades,
        "Griff mitten im Ton"
    );
    z.anschlag(50, 100, &dreinull, 1, Metallquelle::OHNE);
    assert_eq!(
        z.charon().unwrap().sog_sicht().1,
        LeiterKern::Diode,
        "Anschlag"
    );
}

/// Akzent-Sog `treppe` (lädt mit τ 147 ms nur aufwärts, entlädt mit τ 150 ms): Drei Akzente im Abstand einer
/// Sechzehntel bei 138 BPM bauen den Sog treppenartig auf, die Spitze nach dem dritten liegt mindestens 20 % über der
/// nach dem ersten. Kontrolle `kurz` (τ 24 ms): Dort bleibt die Treppe flacher.
#[test]
fn akzent_sog_baut_sich_auf() {
    let schritt = (60.0 / 138.0 / 4.0 * f64::from(FS)).round() as usize;
    let treppe = |sog: f32| -> f64 {
        let mut werte = grund();
        werte[16] = sog;
        let mut z = GeraeteZustand::neu(GeraeteStimme::AcidLadder, FS);
        let mut spitzen = [0.0f64; 3];
        for (i, spitze) in spitzen.iter_mut().enumerate() {
            z.anschlag(41 + i as u8, 127, &werte, 1, Metallquelle::OHNE);
            for n in 0..schritt {
                if n == schritt / 2 {
                    z.loslassen();
                }
                let _ = z.naechstes();
                *spitze = spitze.max(z.charon().unwrap().sog_sicht().0);
            }
        }
        spitzen[2] / spitzen[0]
    };
    let (dreinull, kurz) = (treppe(1.0), treppe(0.0));
    println!("Akzent-Sog: dritter gegen ersten Akzent treppe {dreinull:.3}, kurz {kurz:.3}");
    assert!(dreinull > 1.2, "treppe: {dreinull}");
    assert!(
        dreinull > kurz + 0.15,
        "Kontrolle kurz: {kurz} gegen treppe {dreinull}"
    );
}

/// Die vier Presets klingen über den Prüftakt endlich, hörbar und anders als „Grund“, und mit Diodenkern und
/// Akzent-Sog `treppe` bleibt Charon blockgrössenfest (am Stück gleich 128, 480, 1024 und wechselnd).
#[test]
fn teufelspresets_klingen_und_bleiben_blockgroessenfest() {
    for kennung in [
        "charon-wild",
        "charon-blips",
        "charon-drone",
        "charon-original",
    ] {
        let werte = preset(GeraeteArt::AcidBass, kennung)
            .unwrap()
            .werte_fuer("bass")
            .unwrap();
        let (s, abstand) = versuch_a_gegen(werte, grund());
        let spitze = spitze_von(&s);
        println!("{kennung}: Spitze {spitze:.4}, Abstand zu Grund {abstand:.4}");
        assert!(
            s.aus.iter().all(|x| x.is_finite()),
            "{kennung}: nicht endlich"
        );
        assert!(spitze > 1e-2, "{kennung}: still");
        assert!(abstand > 1e-2, "{kennung}: wie Grund ({abstand})");
    }
    let werte = preset(GeraeteArt::AcidBass, "charon-original")
        .unwrap()
        .werte_fuer("bass")
        .unwrap();
    let bits = |s: &Spur| s.aus.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    let mut seq = charon_sequenzer(FS, werte);
    let bezug = rendere(&mut seq, &integration_eins(), 24_000, &[]);
    let muster: [&[usize]; 4] = [&[128], &[480], &[1_024], &[31, 480, 1]];
    for bloecke in muster {
        let mut seq = charon_sequenzer(FS, werte);
        let s = rendere(&mut seq, &integration_eins(), 24_000, bloecke);
        assert!(bits(&s) == bits(&bezug), "Blöcke {bloecke:?}");
    }
}

/// Bei 36,5 dB und 440 Hz ist die grösste Stufe zwischen zwei Nachbarwerten so gross wie ohne Vorstufe (zwei Werte
/// teilen sich den Sprung). Kontrolle: hinter der Korrektur gesättigt springt die Welle fast um die volle Höhe
/// zwei. Bei 0 dB ist es `saege` Bit für Bit.
#[test]
fn vorstufe_vor_der_korrektur() {
    fn groesste_stufe(d: f64, welle: impl Fn(f64) -> f64) -> f64 {
        let mut u = 0.3;
        let mut vorher = welle(u);
        let mut groesste = 0.0f64;
        for _ in 0..4_800 {
            let weiter = u + d;
            u = weiter - weiter.floor();
            let w = welle(u);
            groesste = groesste.max((w - vorher).abs());
            vorher = w;
        }
        groesste
    }
    let d = 440.0 / f64::from(FS);
    let vd = 10f64.powf(36.5 / 20.0);
    let saettigen = |x: f64| vd * x / (1.0 + (vd - 1.0) * x.abs());
    let ohne = groesste_stufe(d, |u| saege(u, d));
    let neu = groesste_stufe(d, |u| saege_vorstufe(u, d, vd));
    let alt = groesste_stufe(d, |u| saettigen(saege(u, d)));
    println!(
        "Vorstufe 36,5 dB, 440 Hz: Stufe ohne {ohne:.3}, mit Vorstufe {neu:.3}, Kontrolle {alt:.3}"
    );
    assert!(neu < ohne + 0.05, "neu {neu} gegen ohne Vorstufe {ohne}");
    assert!(alt > ohne + 0.3, "Kontrolle: alt {alt} gegen ohne {ohne}");
    assert!((saettigen(1.0) - 1.0).abs() < 1e-12 && (saettigen(-1.0) + 1.0).abs() < 1e-12);
    for k in 0..1_000 {
        let u = f64::from(k) / 1_000.0;
        assert_eq!(
            saege_vorstufe(u, d, 1.0).to_bits(),
            saege(u, d).to_bits(),
            "0 dB bei u = {u}"
        );
    }
}

/// V rastet auch bei offenem Gate bei `V_NULL` ein, der Drive säubert unter 1e-20: Mit und ohne Drive (18 dB) liegt kein
/// Ausgangswert in (0, 1e-30). Kontrolle: Der Melder findet einen Wert 1e-35, und der Ton klingt am Anfang (Spitze über
/// 1e-2). Die Vorgaben bleiben bitgleich.
#[test]
fn ausklang_rastet_im_gehaltenen_ton_ein() {
    let winzig = |x: &f32| *x != 0.0 && x.abs() < 1e-30;
    let probe = [1e-35f32, 0.0, -0.0, 0.5];
    assert_eq!(probe.iter().filter(|x| winzig(x)).count(), 1, "Melder");
    let frames = (3.0 * f64::from(FS)).round() as usize;
    for drive_db in [0.0f32, 18.0] {
        let mut werte = grund();
        werte[13] = 0.016;
        werte[9] = drive_db;
        let muster: [&[usize]; 3] = [&[128], &[480], &[1_024]];
        for bloecke in muster {
            let mut seq = charon_sequenzer(FS, werte);
            let s = rendere(&mut seq, &[(0, Ereignis::An(36, 100, 1))], frames, bloecke);
            let fall = format!("Drive {drive_db} dB, Blöcke {bloecke:?}");
            assert!(spitze_von(&s) > 1e-2, "{fall}: still");
            assert!(
                s.aus.iter().all(|x| x.is_finite() && !x.is_subnormal()),
                "{fall}: subnormal oder nicht endlich"
            );
            let ende = seq
                .instanzstimmen
                .geraet_zustand(SPUR.index())
                .and_then(|z| z.charon().map(|c| c.sicht()));
            if let Some((_, gate, _, _, v)) = ende {
                assert!(!gate || v == 0.0, "{fall}: Gate offen, V = {v}");
            }
            let n = s.aus.iter().filter(|x| winzig(x)).count();
            assert_eq!(n, 0, "{fall}: {n} Werte in (0, 1e-30)");
        }
    }
}

/// Ein Fingerabdruck über die Bits einer Folge.
fn fingerabdruck(v: &[f32]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for x in v {
        for b in x.to_bits().to_le_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    h
}

/// Betrag einer Frequenz in einem Blackman-Harris-gefensterten Ausschnitt, normiert auf die Amplitude.
fn ton_betrag(x: &[f32], hz: f64) -> f64 {
    let n = x.len();
    let w = 2.0 * core::f64::consts::PI * hz / f64::from(FS);
    let (mut re, mut im, mut summe) = (0.0f64, 0.0f64, 0.0f64);
    for (k, v) in x.iter().enumerate() {
        let a = 2.0 * core::f64::consts::PI * k as f64 / n as f64;
        let fenster =
            0.35875 - 0.48829 * a.cos() + 0.14128 * (2.0 * a).cos() - 0.01168 * (3.0 * a).cos();
        let ph = w * k as f64;
        re += f64::from(*v) * fenster * ph.cos();
        im -= f64::from(*v) * fenster * ph.sin();
        summe += fenster;
    }
    2.0 * (re * re + im * im).sqrt() / summe
}

#[test]
fn kern_hades_bleibt_bitgleich() {
    let lauf = |mut werte: [f32; GERAET_PARAM_MAX]| -> u64 {
        let mut z = GeraeteZustand::neu(GeraeteStimme::AcidLadder, FS);
        let mut leitung = vec![0.0f32; 1_024];
        let mut aus = Vec::with_capacity(24_000);
        for n in 0..24_000usize {
            match n {
                0 => z.anschlag(41, 127, &werte, 1, Metallquelle::OHNE),
                3_000 => z.binde(53, 100, &werte, 1, Metallquelle::OHNE),
                6_000 => z.loslassen(),
                7_000 => z.anschlag(44, 100, &werte, 1, Metallquelle::OHNE),
                8_000 => {
                    werte[2] = 900.0;
                    z.setze_werte(&werte);
                }
                9_500 => z.loslassen(),
                _ => {}
            }
            aus.push(z.naechstes_mit(&mut leitung));
        }
        fingerabdruck(&aus)
    };
    let mut saeure = preset(GeraeteArt::AcidBass, "charon-saeure")
        .unwrap()
        .werte_fuer("bass")
        .unwrap();
    // Das Preset trägt die feine Welle; der Abdruck gehört zur rohen.
    saeure[21] = 0.0;
    let (a, b) = (lauf(grund()), lauf(saeure));
    println!("Fingerabdruck: Grund {a:#018x}, Säure hart {b:#018x}");
    assert_eq!(a, 0xff2c_a955_177b_562c, "Grund");
    assert_eq!(b, 0x938f_37a6_0b55_ebef, "Säure hart");
    let mut anders = grund();
    anders[3] = 0.77;
    assert_ne!(lauf(anders), a, "Kontrolle");
}

#[test]
fn rechteck_hat_den_erwarteten_tastgrad() {
    let (n, perioden) = (4_800usize, 37usize);
    let d = perioden as f64 / n as f64;
    // Die Phase exakt aus `k · Perioden / n`.
    let welle = |f: &dyn Fn(f64) -> f64| -> Vec<f64> {
        (0..n)
            .map(|k| f(((k * perioden) % n) as f64 / n as f64))
            .collect()
    };
    let bin = |x: &[f64], b: usize| -> f64 {
        let (mut re, mut im) = (0.0, 0.0);
        for (k, v) in x.iter().enumerate() {
            let w = 2.0 * core::f64::consts::PI * (b * k) as f64 / n as f64;
            re += v * w.cos();
            im -= v * w.sin();
        }
        (re * re + im * im).sqrt()
    };
    let db = |a: f64, b: f64| 20.0 * (a / b).log10();
    let neu = welle(&|u| rechteck(u, d));
    let (h2, h4) = (
        db(bin(&neu, 2 * perioden), bin(&neu, perioden)),
        db(bin(&neu, 4 * perioden), bin(&neu, perioden)),
    );
    let mittel = neu.iter().sum::<f64>() / n as f64;
    let ideal = welle(&|u| if u < 0.5 { 1.0 } else { -1.0 });
    let h2_ideal = db(bin(&ideal, 2 * perioden).max(1e-300), bin(&ideal, perioden));
    println!(
        "Rechteck: H2 {h2:+.3} dB, H4 {h4:+.3} dB, Gleichanteil {mittel:+.1e}; ideal H2 {h2_ideal:.1} dB"
    );
    assert!((h2 + 20.2).abs() < 0.3, "{h2:+.3} dB");
    assert!((h4 + 20.4).abs() < 0.3, "{h4:+.3} dB");
    assert!(mittel.abs() < 1e-3, "Gleichanteil {mittel}");
    assert!(h2_ideal < -100.0, "Kontrolle: ideal H2 {h2_ideal}");
}

#[test]
fn diodenkern_behaelt_den_grundton() {
    let grundton = |kern: f32, r: f32| -> f64 {
        let mut w = grund();
        w[2] = 700.0;
        w[3] = r;
        w[4] = 0.0;
        w[6] = 0.0;
        w[13] = 30.0;
        w[15] = kern;
        let mut z = GeraeteZustand::neu(GeraeteStimme::AcidLadder, FS);
        z.anschlag(33, 100, &w, 1, Metallquelle::OHNE);
        let v: Vec<f32> = (0..96_000).map(|_| z.naechstes()).collect();
        ton_betrag(&v[48_000..], 55.0)
    };
    let verlust = |kern: f32| 20.0 * (grundton(kern, 0.85) / grundton(kern, 0.0)).log10();
    let (diode, hades) = (verlust(1.0), verlust(0.0));
    println!("Grundton bei r 0,85: Diodenleiter {diode:+.2} dB, hades {hades:+.2} dB");
    assert!(
        (-9.5..=-5.0).contains(&diode),
        "Diodenleiter {diode:+.2} dB"
    );
    assert!(hades < -13.0, "Kontrolle hades {hades:+.2} dB");
}

#[test]
fn club_mitte_fegt_hoechstens_eine_halbe_oktave() {
    let verlauf = |kennung: &str, vel: u8| -> (f64, f64) {
        let w = preset(GeraeteArt::AcidBass, kennung)
            .unwrap()
            .werte_fuer("bass")
            .unwrap();
        let mut z = GeraeteZustand::neu(GeraeteStimme::AcidLadder, FS);
        z.anschlag(33, vel, &w, 1, Metallquelle::OHNE);
        let (mut spitze, mut ende) = (0.0f64, 0.0f64);
        for k in 0..5_143usize {
            let _ = z.naechstes();
            let fc = z.charon().unwrap().filter_jetzt(FS);
            if k < 960 {
                spitze = spitze.max(fc);
            }
            ende = fc;
        }
        (spitze, ende)
    };
    let (normal, normal_ende) = verlauf("charon-club-mitte", 100);
    let (akzent, _) = verlauf("charon-club-mitte", 127);
    let (grund_spitze, grund_ende) = verlauf("charon-grund", 100);
    let abfall = (normal / normal_ende).log2();
    let grund_abfall = (grund_spitze / grund_ende).log2();
    println!(
        "Club Mitte: {normal:.0} -> {normal_ende:.0} Hz ({abfall:.3} Okt), Akzent {akzent:.0} Hz; Grund {grund_abfall:.2} Okt"
    );
    assert!((0.25..=0.5).contains(&abfall), "Abfall {abfall:.3} Okt");
    assert!(
        akzent > normal && akzent < 2.0 * normal,
        "Akzent {akzent} gegen {normal}"
    );
    assert!(grund_abfall > 1.2, "Kontrolle Grund {grund_abfall:.2} Okt");
}

/// Ein gehaltenes A1 mit „Club Mitte“ (4 dB weich) behält seinen Grundton auf 0,5 dB; die Werte von „Säure hart“ (30
/// dB hart) heben ihn im Diodenkern um weniger als 5 dB. Kontrolle Kern `hades` mit denselben Werten: Die Kennlinie
/// greift den ganzen Ton, der Grundton steigt um mehr als 7 dB.
#[test]
fn drive_laesst_den_bass_an_der_kennlinie_vorbei() {
    let stufe = |kennung: &str, kern: f32| -> f64 {
        let grundton = |drive: bool| -> f64 {
            let mut w = preset(GeraeteArt::AcidBass, kennung)
                .unwrap()
                .werte_fuer("bass")
                .unwrap();
            w[4] = 0.0;
            w[6] = 0.0;
            w[13] = 30.0;
            w[15] = kern;
            if !drive {
                w[9] = 0.0;
            }
            let mut z = GeraeteZustand::neu(GeraeteStimme::AcidLadder, FS);
            let mut leitung = vec![0.0f32; 1_024];
            z.anschlag(33, 100, &w, 1, Metallquelle::OHNE);
            let v: Vec<f32> = (0..96_000).map(|_| z.naechstes_mit(&mut leitung)).collect();
            ton_betrag(&v[48_000..], 55.0)
        };
        20.0 * (grundton(true) / grundton(false)).log10()
    };
    let mitte = stufe("charon-club-mitte", 1.0);
    let saeure_diode = stufe("charon-saeure", 1.0);
    let saeure_hades = stufe("charon-saeure", 0.0);
    println!(
        "Grundton mit Drive: Club Mitte {mitte:+.2} dB, Säure hart Diodenkern {saeure_diode:+.2} dB, hades {saeure_hades:+.2} dB"
    );
    assert!(mitte.abs() < 0.5, "Club Mitte {mitte:+.2} dB");
    assert!(
        saeure_diode < 5.0,
        "Säure hart Diodenkern {saeure_diode:+.2} dB"
    );
    assert!(saeure_hades > 7.0, "Kontrolle hades {saeure_hades:+.2} dB");
}

/// Über den Sequenzer sind die Club-Presets am Stück und mit Blöcken 128, 480, 1024 und wechselnden
/// Grössen bitgleich.
#[test]
fn clubpresets_klingen_aus_und_bleiben_blockgroessenfest() {
    for kennung in [
        "charon-club-mitte",
        "charon-club-rollend",
        "charon-club-hoehepunkt",
        "charon-club-boden",
    ] {
        let werte = preset(GeraeteArt::AcidBass, kennung)
            .unwrap()
            .werte_fuer("bass")
            .unwrap();
        let mut z = GeraeteZustand::neu(GeraeteStimme::AcidLadder, FS);
        let mut leitung = vec![0.0f32; 1_024];
        z.anschlag(33, 127, &werte, 1, Metallquelle::OHNE);
        let mut aus: Vec<f32> = (0..4_800).map(|_| z.naechstes_mit(&mut leitung)).collect();
        z.loslassen();
        let mut ruhe = None;
        for n in 0..96_000usize {
            aus.push(z.naechstes_mit(&mut leitung));
            if z.ruht() {
                ruhe = Some(n);
                break;
            }
        }
        let ruhe = ruhe.unwrap_or_else(|| panic!("{kennung}: kommt nicht zur Ruhe"));
        println!("{kennung}: Ruhe {ruhe} Frames nach dem Loslassen");
        assert!(ruhe < 48_000, "{kennung}: {ruhe} Frames");
        assert!(
            aus.iter().all(|x| x.is_finite() && !x.is_subnormal()),
            "{kennung}: Ausgang"
        );
        assert!(
            leitung.iter().all(|x| !x.is_subnormal()),
            "{kennung}: Leitung"
        );
        let spitze = aus.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(spitze > 1e-2, "{kennung}: still");

        let bits = |s: &Spur| s.aus.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        let mut seq = charon_sequenzer(FS, werte);
        let bezug = rendere(&mut seq, &integration_eins(), 24_000, &[]);
        let muster: [&[usize]; 4] = [&[128], &[480], &[1_024], &[31, 480, 1]];
        for bloecke in muster {
            let mut seq = charon_sequenzer(FS, werte);
            let s = rendere(&mut seq, &integration_eins(), 24_000, bloecke);
            assert!(bits(&s) == bits(&bezug), "{kennung}: Blöcke {bloecke:?}");
        }
    }
}

/// Am Ende einer gehaltenen Note mit Hüllkurve 1,8 Oktaven fällt die Resonanzreferenz mit jedem Schritt des Reglers
/// von 800 bis 110 Hz (mit kurzem Weg steht sie ab rund 300 Hz bei 200 Hz), und der hörbare Obertonanteil fällt mit.
/// Der kurze Weg ist die Vorgabe.
#[test]
fn der_filterregler_wirkt_im_diodenkern_bis_nach_unten() {
    let ende = |hz: f32, weg: f32| -> (f64, f64) {
        let mut w = grund();
        w[2] = hz;
        w[3] = 0.6;
        w[4] = 1.8;
        w[8] = 0.0;
        w[13] = 30.0;
        w[15] = 1.0;
        w[17] = weg;
        let mut z = GeraeteZustand::neu(GeraeteStimme::AcidLadder, FS);
        z.anschlag(33, 100, &w, 1, Metallquelle::OHNE);
        let v: Vec<f32> = (0..96_000).map(|_| z.naechstes()).collect();
        let hoch: f64 = (3..12)
            .map(|n| ton_betrag(&v[48_000..], 55.0 * f64::from(n)))
            .sum();
        (z.charon().unwrap().filter_jetzt(FS), hoch)
    };
    let weite = [800.0f32, 560.0, 400.0, 280.0, 200.0, 150.0, 110.0];
    let punkte = weite.map(|hz| ende(hz, 1.0));
    println!("Filterweg im Diodenkern (Hz, Obertöne): {punkte:?}");
    for paar in punkte.windows(2) {
        assert!(paar[1].0 < 0.85 * paar[0].0, "Regler steht: {paar:?}");
        assert!(paar[1].1 < paar[0].1, "Regler unhörbar: {paar:?}");
    }
    assert!(punkte[6].0 >= 59.9, "Untergrenze {}", punkte[6].0);

    let weg = param_index(GeraeteStimme::AcidLadder, "acid.filterweg").expect("steht in der Tafel");
    assert_eq!(
        (weg, grund()[17]),
        (17, 0.0),
        "ohne den Wert gilt der kurze Weg"
    );
    let kurz = weite.map(|hz| ende(hz, 0.0));
    for (k, v) in kurz.iter().zip(&punkte) {
        assert!(
            (k.0 - v.0.max(200.0)).abs() < 0.5,
            "kurzer Weg: {k:?} gegen {v:?}"
        );
    }
    assert_eq!(kurz[4], kurz[6], "unter der Grenze steht der Regler");
}

/// Die Leiter der Diodenstufe bleibt mit voller Resonanz bis 60 Hz stabil: Ein Impuls klingt aus, Rauschen bleibt
/// begrenzt, bei allen drei Raten. Kontrolle: ohne Hochpass im Rückweg schwingt dieselbe Rückkopplung (`k = 17`) fort.
#[test]
fn der_diodenkern_bleibt_bis_60_hz_stabil() {
    use crate::audio::dsp::Leiter;
    for fs in [44_100.0f64, 48_000.0, 96_000.0] {
        for fc in [60.0f64, 80.0, 110.0, 150.0, 200.0, 400.0] {
            let mut l = Leiter::neu();
            let sekunde = fs as usize;
            let (mut frueh, mut spaet) = (0.0f64, 0.0f64);
            for n in 0..2 * sekunde {
                let y = l.schritt_diode(if n == 0 { 1.0 } else { 0.0 }, fc, 1.0, fs, 1.0);
                assert!(y.is_finite());
                if n < sekunde / 4 {
                    frueh = frueh.max(y.abs());
                } else if n > sekunde * 7 / 4 {
                    spaet = spaet.max(y.abs());
                }
            }
            assert!(
                frueh > 0.0 && spaet < 0.05 * frueh,
                "{fs} Hz, fc {fc}: {frueh:e} -> {spaet:e}"
            );
            // Rauschen und ein Regler, der im Lauf über den ganzen Weg fährt.
            let mut saat = 0x1357_9BDFu32;
            let mut spitze = 0.0f64;
            for n in 0..sekunde {
                saat ^= saat << 13;
                saat ^= saat >> 17;
                saat ^= saat << 5;
                let x = f64::from(saat) / f64::from(u32::MAX) * 2.0 - 1.0;
                let weg = 60.0 * (n as f64 / fs * 6.0).exp2();
                spitze = spitze.max(l.schritt_diode(x, weg, 1.0, fs, 1.0).abs());
            }
            assert!(
                spitze.is_finite() && spitze < 4.0,
                "{fs} Hz: Spitze {spitze}"
            );
        }
    }
}

/// Presets, deren Filterweg über 200 Hz bleibt, rechnen mit der tieferen Untergrenze dieselben Zahlen: Die Grenze
/// greift dort nie (Club Mitte und Club Höhepunkt über zwei Sekunden, normal und mit Akzent).
#[test]
fn die_clubpresets_ueber_200_hz_beruehren_die_untergrenze_nie() {
    for kennung in ["charon-club-mitte", "charon-club-hoehepunkt"] {
        for vel in [100u8, 127] {
            let w = preset(GeraeteArt::AcidBass, kennung)
                .unwrap()
                .werte_fuer("bass")
                .unwrap();
            let mut z = GeraeteZustand::neu(GeraeteStimme::AcidLadder, FS);
            z.anschlag(33, vel, &w, 1, Metallquelle::OHNE);
            let mut tief = f64::INFINITY;
            for _ in 0..96_000 {
                let _ = z.naechstes();
                tief = tief.min(z.charon().unwrap().filter_jetzt(FS));
            }
            assert!(tief > 200.0, "{kennung}: tiefste Lage {tief:.0} Hz");
        }
    }
}

/// Dunkle Presets folgen der Taste: Zwischen Note 48 und 72 liegen höchstens 6 LU.
#[test]
fn die_dunklen_presets_bleiben_in_der_hoehe_da() {
    let weite = |werte: &[f32; GERAET_PARAM_MAX]| -> f64 {
        let (mut leise, mut laut) = (f64::INFINITY, f64::NEG_INFINITY);
        for note in [48u8, 60, 72] {
            let mut z = GeraeteZustand::neu(GeraeteStimme::AcidLadder, FS);
            let mut leitung = vec![0.0f32; 1_024];
            z.anschlag(note, 100, werte, 1, Metallquelle::OHNE);
            let mut m = crate::analyze::lautheit::Lautheitsmesser::neu(48_000, 0);
            for n in 0..48_000usize {
                let x = z.naechstes_mit(&mut leitung);
                m.schritt(x, x);
                if (n + 1).is_multiple_of(480) {
                    z.saeubere();
                }
            }
            let l = m.fertig().momentan_max_lufs.expect("hörbar");
            leise = leise.min(l);
            laut = laut.max(l);
        }
        laut - leise
    };
    let werte = |kennung: &str| {
        preset(GeraeteArt::AcidBass, kennung)
            .expect(kennung)
            .werte_fuer("bass")
            .unwrap()
    };
    for kennung in [
        "charon-dunkel",
        "charon-rund",
        "charon-club-rollend",
        "charon-club-mitte",
        "charon-original",
    ] {
        let w = weite(&werte(kennung));
        println!("{kennung}: Note 48 bis 72 {w:.1} LU");
        assert!(w <= 6.0, "{kennung}: {w:.1} LU");
    }
    let mut alt = werte("charon-dunkel");
    let platz = |k| usize::from(param_index(GeraeteStimme::AcidLadder, k).unwrap());
    alt[platz("filter.baseHz")] = 60.0;
    alt[platz("filter.keyTrack")] = 0.0;
    let w = weite(&alt);
    assert!(w > 12.0, "Kontrolle: {w:.1} LU");
}

/// Die pfeifenden Säuren folgen der Taste.
#[test]
fn die_pfeifenden_saeuren_pfeifen_mit_der_note() {
    let fremd = |werte: &[f32; GERAET_PARAM_MAX], note: u8| -> f64 {
        let mut z = GeraeteZustand::neu(GeraeteStimme::AcidLadder, FS);
        let mut leitung = vec![0.0f32; 1_024];
        z.anschlag(note, 100, werte, 1, Metallquelle::OHNE);
        let v: Vec<f32> = (0..38_400).map(|_| z.naechstes_mit(&mut leitung)).collect();
        let v = &v[28_800..];
        let f0 = 440.0 * ((f64::from(note) - 69.0) / 12.0).exp2();
        let staerkster = (0..300)
            .map(|i| 150.0 + 9.5 * f64::from(i))
            .filter(|f| (f - (f / f0).round().max(1.0) * f0).abs() > 40.0)
            .map(|f| ton_betrag(v, f))
            .fold(0.0f64, f64::max);
        20.0 * (staerkster / ton_betrag(v, f0)).log10()
    };
    let platz = |k| usize::from(param_index(GeraeteStimme::AcidLadder, k).unwrap());
    for (kennung, basis_alt, biss_alt) in [
        ("charon-zunge", 300.0f32, 0.7f32),
        ("charon-schwall", 230.0, 0.45),
        ("charon-biss", 260.0, 0.8),
        ("charon-schrei", 520.0, 0.55),
    ] {
        let w = preset(GeraeteArt::AcidBass, kennung)
            .expect(kennung)
            .werte_fuer("bass")
            .unwrap();
        let mut alt = w;
        alt[platz("filter.baseHz")] = basis_alt;
        alt[platz("filter.keyTrack")] = 0.0;
        alt[platz("acid.bite")] = biss_alt;
        let (mitte, hoch, vorher) = (fremd(&w, 72), fremd(&w, 84), fremd(&alt, 84));
        println!("{kennung}: Note 72 {mitte:.1} dB, 84 {hoch:.1} dB, vorher {vorher:.1} dB");
        assert!(
            mitte < -3.0 && hoch < -15.0,
            "{kennung}: {mitte:.1} / {hoch:.1} dB"
        );
        assert!(vorher > 0.0, "{kennung}: Kontrolle {vorher:.1} dB");
    }
}

/// Nachgerechnet liegt ein Schritt mit 40 beim halben Regler 5,4 LU unter einem mit 100, beim ganzen 11 LU.
#[test]
fn der_anschlag_macht_leise_schritte_leiser() {
    let platz = usize::from(param_index(GeraeteStimme::AcidLadder, "acid.velocity").unwrap());
    let spiele = |menge: f32, velocity: u8| -> Vec<f32> {
        let mut w = grund();
        w[platz] = menge;
        let mut z = GeraeteZustand::neu(GeraeteStimme::AcidLadder, FS);
        let mut leitung = vec![0.0f32; 1_024];
        z.anschlag(45, velocity, &w, 1, Metallquelle::OHNE);
        (0..24_000).map(|_| z.naechstes_mit(&mut leitung)).collect()
    };
    let lufs = |x: &[f32]| {
        let mut m = crate::analyze::lautheit::Lautheitsmesser::neu(48_000, 0);
        x.iter().for_each(|x| m.schritt(*x, *x));
        m.fertig().momentan_max_lufs.expect("hörbar")
    };
    assert!(spiele(0.0, 40) == spiele(0.0, 100), "Vorgabe: wie vorher");
    assert!(spiele(1.0, 100) == spiele(0.0, 100), "ab 100 voll");
    let voll = lufs(&spiele(1.0, 100));
    let (halb, ganz) = (lufs(&spiele(0.5, 40)), lufs(&spiele(1.0, 40)));
    println!(
        "Anschlag 40 gegen 100: {:.1} und {:.1} LU",
        halb - voll,
        ganz - voll
    );
    assert!(
        halb < voll - 4.0 && ganz < halb - 3.0,
        "{voll} {halb} {ganz}"
    );
    // Dunkler: Der Anteil der Unterschiede von Sample zu Sample am Pegel fällt.
    let hell = |x: &[f32]| {
        let d: f64 = x.windows(2).map(|p| f64::from(p[1] - p[0]).powi(2)).sum();
        d / x.iter().map(|x| f64::from(x * x)).sum::<f64>()
    };
    let dunkler = hell(&spiele(1.0, 40)) / hell(&spiele(1.0, 100));
    assert!(dunkler < 0.85, "nicht dunkler: {dunkler:.2}");
}

/// Schläge für [`mit_unterton`]: Frame, Note, Anschlag und ob der Schlag bindet.
type Schlaege<'a> = &'a [(usize, u8, u8, bool)];

/// Charon mit der Menge Unterton und weiteren Reglern, `frames` lang; nach zwei Dritteln wird losgelassen.
fn mit_unterton(menge: f32, regler: &[(&str, f32)], schlaege: Schlaege, frames: usize) -> Vec<f32> {
    let art = GeraeteStimme::AcidLadder;
    let mut w = grund();
    for (kennung, wert) in regler.iter().chain(&[("acid.subLevel", menge)]) {
        w[usize::from(param_index(art, kennung).unwrap())] = *wert;
    }
    let mut z = GeraeteZustand::neu(art, FS);
    let mut leitung = vec![0.0f32; 4_096];
    (0..frames)
        .map(|n| {
            for (_, note, velocity, bindet) in schlaege.iter().filter(|s| s.0 == n) {
                if *bindet {
                    z.binde(*note, *velocity, &w, 1, Metallquelle::OHNE);
                } else {
                    z.anschlag(*note, *velocity, &w, 1, Metallquelle::OHNE);
                }
            }
            if n == frames / 3 * 2 {
                z.loslassen();
            }
            z.naechstes_mit(&mut leitung)
        })
        .collect()
}

/// Was der Unterton allein beiträgt: derselbe Lauf mit und ohne ihn.
fn nur_unterton(menge: f32, regler: &[(&str, f32)], schlaege: Schlaege, frames: usize) -> Vec<f32> {
    let mit = mit_unterton(menge, regler, schlaege, frames);
    let ohne = mit_unterton(0.0, regler, schlaege, frames);
    mit.iter().zip(ohne).map(|(a, b)| a - b).collect()
}

#[test]
fn der_unterton_liegt_in_der_bassoktave() {
    let zu = [
        ("filter.baseHz", 90.0),
        ("filter.resonance", 0.7),
        ("acid.envOctaves", 0.0),
    ];
    for (note, hz) in [
        (33u8, 55.0),
        (45, 55.0),
        (57, 55.0),
        (40, 41.2034),
        (39, 77.7817),
    ] {
        let schlag = [(0usize, note, 100u8, false)];
        let betrag =
            |menge: f32| ton_betrag(&mit_unterton(menge, &zu, &schlag, 36_000)[..24_000], hz);
        let (ohne, halb, voll) = (betrag(0.0), betrag(0.5), betrag(1.0));
        println!("Note {note}, {hz:.1} Hz: ohne {ohne:.3}, halb {halb:.3}, voll {voll:.3}");
        assert!(
            voll > 0.6 && halb > 0.25,
            "Note {note}: {ohne} {halb} {voll}"
        );
        assert!(note < 40 || ohne < 0.02, "Kontrolle Note {note}: {ohne}");
    }
}

#[test]
fn der_unterton_stuetzt_jeden_schlag_und_geht_am_drive_vorbei() {
    let offen = [
        ("filter.baseHz", 900.0),
        ("filter.resonance", 0.4),
        ("acid.envOctaves", 0.0),
    ];
    // Acht Schläge in ungeraden Abständen: Der Oszillator läuft durch, jeder beginnt in einer anderen Phase.
    let schlaege: Vec<(usize, u8, u8, bool)> =
        (0..8).map(|i| (i * 6_137, 33, 100, false)).collect();
    let (mit, ohne) = (
        mit_unterton(0.6, &offen, &schlaege, 73_500),
        mit_unterton(0.0, &offen, &schlaege, 73_500),
    );
    for s in &schlaege {
        let fenster = s.0 + 800..s.0 + 6_000;
        let (a, b) = (
            ton_betrag(&mit[fenster.clone()], 55.0),
            ton_betrag(&ohne[fenster], 55.0),
        );
        assert!(a > 1.3 * b, "Schlag bei {}: mit {a:.3}, ohne {b:.3}", s.0);
    }
    assert!(mit[72_000..].iter().all(|x| *x == 0.0), "endet mit dem Ton");
    let schlag = [(0usize, 45u8, 100u8, false)];
    let akzent = [(0usize, 45u8, 127u8, false)];
    let sauber = nur_unterton(0.8, &offen, &schlag, 24_000);
    let drive = nur_unterton(
        0.8,
        &[("acid.driveDb", 18.0), ("filter.baseHz", 300.0)],
        &akzent,
        24_000,
    );
    let abstand = sauber
        .iter()
        .zip(&drive)
        .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(
        abstand < 1e-5,
        "Filter, Akzent und Drive ändern ihn um {abstand}"
    );
}

#[test]
fn der_unterton_klappt_ohne_knacken_um() {
    let gleitet = [("acid.slideTauSeconds", 0.06), ("filter.baseHz", 300.0)];
    let schlaege = [
        (0usize, 33u8, 100u8, false),
        (9_000, 45, 100, true),
        (20_000, 38, 100, true),
        (30_000, 57, 100, false),
    ];
    let x = nur_unterton(1.0, &gleitet, &schlaege, 60_000);
    let schritt = x
        .windows(2)
        .skip(200)
        .fold(0.0f32, |m, p| m.max((p[1] - p[0]).abs()));
    println!("größter Schritt {schritt:.4}");
    assert!(schritt < 0.025, "{schritt}");
    assert!(x.iter().all(|v| v.is_finite() && v.abs() < 1.9));
}
