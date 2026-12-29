//! Prüfvektoren von Styx. Gerufen wird über `GeraeteZustand`, wie der Sequenzer ruft: Werte
//! begrenzt nach der Tafel, `saeubere` je Block.

use super::GeraeteStimme::{FxImpact, FxSweep, FxTone};
use super::styx::{
    ES_ABKLINGEN, ES_ANSCHLAG, ES_BREITE, ES_FAHNE, ES_FAHNE_EINSATZ, ES_FARBE, ES_FILTER_ENDE,
    ES_FILTER_START, ES_KLICK, ES_KOERPER, ES_KURVE, ES_RAUSCHEN, ES_RESONANZ, ES_SAETTIGUNG,
    ES_SCHLAG, ES_TIEFENSCHNITT, ES_TONFALL, ES_TONFALL_ZEIT, Einschlag, RF_ANSCHLAG, RF_BREITE,
    RF_DAUER, RF_DAUER_TAKTE, RF_EINSATZ, RF_FAHNE, RF_FAHNE_DUNKEL, RF_FARBE, RF_FILTER_ENDE,
    RF_FILTER_START, RF_FILTERART, RF_FORM, RF_HAND, RF_KURVE, RF_PEGEL_ENDE, RF_PEGEL_START,
    RF_PULS, RF_PULS_ENDE, RF_PULS_START, RF_PULS_TEILUNG_ENDE, RF_PULS_TEILUNG_START, RF_RESONANZ,
    RF_SAETTIGUNG, RF_TIEFENSCHNITT, RF_TONFOLGE, Rauschfahrt, TF_ANSCHLAG, TF_BREITE, TF_DAUER,
    TF_DAUER_TAKTE, TF_EINSATZ, TF_FAHNE, TF_FAHNE_DUNKEL, TF_FILTER_ENDE, TF_FILTER_START,
    TF_HAND, TF_KURVE, TF_PEGEL_ENDE, TF_PEGEL_START, TF_PULS, TF_PULS_ENDE, TF_PULS_START,
    TF_PULS_TEILUNG_ENDE, TF_PULS_TEILUNG_START, TF_RESONANZ, TF_SAETTIGUNG, TF_START_HT,
    TF_STIMMEN, TF_TIEFENSCHNITT, TF_VERSTIMMUNG, TF_WELLE, Tonfahrt,
};
use super::{
    GeraeteArt, GeraeteStimme, GeraeteZustand, Metallquelle, Takt, Werte, katalog_json,
    param_index, tafel, vorgaben,
};

const FS: f32 = 48_000.0;
/// −1 dBFS.
const MINUS_1_DBFS: f32 = 0.891_250_9;

/// Die Vorgaben einer Stimme mit einzelnen Abweichungen (Kennung, Wert).
fn mit(stimme: GeraeteStimme, paare: &[(&str, f32)]) -> Werte {
    let mut w = vorgaben(stimme);
    for (k, v) in paare {
        let i = param_index(stimme, k).unwrap_or_else(|| panic!("{k} fehlt in {}", stimme.name()));
        w[usize::from(i)] = *v;
    }
    w
}

#[derive(Clone, Copy)]
enum Tat {
    An(u8, u8),
    Aus,
}

/// Rendert `frames` Frames in Blöcken zu `block` Frames (0 = am Stück) wie der Sequenzer: Ereignisse samplegenau vor
/// ihrem Frame, `saeubere` am Ende jedes Blocks. Saat 1.
fn rendere(
    stimme: GeraeteStimme,
    werte: &Werte,
    taten: &[(usize, Tat)],
    frames: usize,
    block: usize,
) -> Vec<(f32, f32)> {
    let mut z = GeraeteZustand::neu(stimme, FS);
    let block = if block == 0 { frames.max(1) } else { block };
    let mut aus = Vec::with_capacity(frames);
    let mut naechste = 0;
    while aus.len() < frames {
        let ende = (aus.len() + block).min(frames);
        while aus.len() < ende {
            while let Some(&(frame, tat)) = taten.get(naechste) {
                if frame > aus.len() {
                    break;
                }
                match tat {
                    Tat::An(note, velocity) => {
                        z.anschlag(note, velocity, werte, 1, Metallquelle::OHNE);
                    }
                    Tat::Aus => z.loslassen(),
                }
                naechste += 1;
            }
            aus.push(z.naechstes_stereo_mit(&mut []));
        }
        z.saeubere();
    }
    aus
}

fn gleich(a: &[(f32, f32)], b: &[(f32, f32)]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| x.0.to_bits() == y.0.to_bits() && x.1.to_bits() == y.1.to_bits())
}

/// Blockweise (1, 31, 128, 480, 1024) klingt jedes Modell Bit für Bit wie am Stück, mit Loslassen mitten in der
/// Fahrt, Neuanschlag in die Fahne und Sättigung.
#[test]
fn styx_blockweise_gleich_am_stueck() {
    let faelle = [
        (
            FxSweep,
            mit(
                FxSweep,
                &[
                    ("styx.timeSeconds", 0.5),
                    ("mod.depth", 0.5),
                    ("styx.driveDb", 6.0),
                ],
            ),
            60,
        ),
        (
            FxTone,
            mit(FxTone, &[("styx.timeSeconds", 0.5), ("styx.driveDb", 9.0)]),
            72,
        ),
        (FxImpact, mit(FxImpact, &[("styx.timeSeconds", 0.6)]), 33),
    ];
    for (stimme, werte, note) in faelle {
        let taten = [
            (10, Tat::An(note, 127)),
            (14_000, Tat::Aus),
            (20_000, Tat::An(note, 90)),
            (40_000, Tat::Aus),
        ];
        let stueck = rendere(stimme, &werte, &taten, 72_000, 0);
        assert!(stueck.iter().any(|(l, _)| *l != 0.0), "{stimme:?} schweigt");
        for block in [1, 31, 128, 480, 1024] {
            let b = rendere(stimme, &werte, &taten, 72_000, block);
            assert!(gleich(&stueck, &b), "{stimme:?}: Block {block} weicht ab");
        }
    }
}

#[test]
fn styx_groesse() {
    use std::mem::size_of;
    let (r, t, e) = (
        size_of::<Rauschfahrt>(),
        size_of::<Tonfahrt>(),
        size_of::<Einschlag>(),
    );
    let geraet = size_of::<GeraeteZustand>();
    let ganz = size_of::<crate::audio::sequenzer::Klangzustand>();
    println!(
        "Styx: Rauschfahrt {r} B, Tonfahrt {t} B, Einschlag {e} B, GeraeteZustand {geraet} B, Klangzustand {ganz} B"
    );
    assert!(r <= 256 && t <= 256 && e <= 224, "{r} / {t} / {e}");
    assert!(geraet <= 384 && ganz <= 384, "{geraet} / {ganz}");
}

/// Jede Rolle jedes Werkspresets bleibt bei Anschlag 127 und Spurpegel 0 dB unter −1 dBFS und ist nach der Fahne
/// exakt still.
#[test]
fn styx_presets_bleiben_unter_minus_1_dbfs_und_enden_still() {
    let def = GeraeteArt::TransitionFx.def();
    for pr in def.presets {
        for r in def.rollen {
            let werte = pr.werte_fuer(r.rolle).unwrap();
            // `styx.timeSeconds` ist in allen drei Tafeln Platz 0.
            let dauer = werte[0];
            let note = match r.rolle {
                "tonriser" => 72,
                "drop" | "impact" => 33,
                _ => 60,
            };
            let an = 480usize;
            let aus = an + (dauer * FS) as usize;
            let mut taten = vec![(an, Tat::An(note, 127))];
            if r.note_mode == "gate" {
                taten.push((aus, Tat::Aus));
            }
            let v = rendere(r.stimme, &werte, &taten, aus + (11.0 * FS) as usize, 480);
            let spitze = v
                .iter()
                .fold(0.0f32, |m, (l, rr)| m.max(l.abs()).max(rr.abs()));
            assert!(
                spitze <= MINUS_1_DBFS,
                "{} {}: Spitze {:.2} dBFS",
                pr.kennung,
                r.rolle,
                20.0 * spitze.log10()
            );
            assert!(spitze > 0.01, "{} {} schweigt", pr.kennung, r.rolle);
            assert!(
                v[v.len() - 64..]
                    .iter()
                    .all(|(l, rr)| *l == 0.0 && *rr == 0.0),
                "{} {}: am Ende nicht still",
                pr.kennung,
                r.rolle
            );
        }
    }
}

/// Loslassen mitten in der Fahrt und Neuanschlag in die Fahne ändern den Pegel stetig.
#[test]
fn styx_huelle_ohne_sprung() {
    let w = vorgaben(FxSweep);
    let mut r = Rauschfahrt::neu(FS, 1);
    r.anschlag(FS, 60, 127, &w, Takt::OHNE);
    let (los, neu) = ((3.5 * FS) as usize, (3.8 * FS) as usize);
    let mut vorher = r.pegel();
    let mut schlimmst = 0.0f32;
    for i in 0..(5.0 * FS) as usize {
        if i == los {
            r.loslassen();
        }
        if i == neu {
            r.anschlag(FS, 60, 127, &w, Takt::OHNE);
        }
        let _ = r.naechstes_stereo(FS);
        let p = r.pegel();
        if i == los || i == neu {
            schlimmst = schlimmst.max((p - vorher).abs() / vorher.max(1e-9));
        }
        vorher = p;
    }
    assert!(schlimmst < 0.01, "Sprung {:.3} %", 100.0 * schlimmst);
}

#[test]
fn neuanschlag_mit_anderer_filterart_springt_nicht() {
    let a = vorgaben(FxSweep);
    let mut b = a;
    b[usize::from(param_index(FxSweep, "filter.mode").unwrap())] = 2.0;
    b[usize::from(param_index(FxSweep, "filter.resonance").unwrap())] = 0.9;
    let (n0, fenster) = ((0.6 * FS) as usize, 240usize);
    let lauf = |zweit: &Werte| {
        let mut r = Rauschfahrt::neu(FS, 1);
        (0..n0 + fenster)
            .map(|n| {
                if n == 0 {
                    r.anschlag(FS, 60, 127, &a, Takt::OHNE);
                }
                if n == n0 {
                    r.anschlag(FS, 60, 127, zweit, Takt::OHNE);
                }
                r.naechstes_stereo(FS).0
            })
            .collect::<Vec<f32>>()
    };
    let (ohne, mit) = (lauf(&a), lauf(&b));
    let d: Vec<f64> = (n0 - 1..n0 + fenster)
        .map(|n| f64::from(mit[n] - ohne[n]))
        .collect();
    let effektiv = (ohne[n0..]
        .iter()
        .map(|x| f64::from(*x).powi(2))
        .sum::<f64>()
        / fenster as f64)
        .sqrt();
    let schritt = d
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f64::max)
        / effektiv;
    println!(
        "Differenz am Anschlag {:.2e}, größter Schritt je Frame {schritt:.3} des Effektivwerts",
        d[1].abs() / effektiv
    );
    assert!(d[0] == 0.0, "vor dem Neuanschlag schon verschieden");
    assert!(
        d[1].abs() < 1e-6 * effektiv,
        "der Abgriff springt am Anschlag"
    );
    assert!(schritt < 1.0, "die Blende springt: {schritt:.3}");
}

/// Der Einschlag ist ein Schlag: Ein Loslassen ändert kein Bit.
#[test]
fn styx_einschlag_hoert_kein_loslassen() {
    let w = vorgaben(FxImpact);
    let ohne = rendere(FxImpact, &w, &[(0, Tat::An(33, 127))], 48_000, 480);
    let mit_aus = rendere(
        FxImpact,
        &w,
        &[(0, Tat::An(33, 127)), (2_400, Tat::Aus)],
        48_000,
        480,
    );
    assert!(gleich(&ohne, &mit_aus));
}

/// Die Monosumme der Rauschfahrt hängt nicht an der Breite, auch mit Sättigung (sie wirkt auf Mitte und Seite
/// getrennt); bei Breite 0 sind beide Seiten gleich.
#[test]
fn styx_monosumme_haengt_nicht_an_der_breite() {
    for drive in [0.0, 12.0] {
        let schmal = mit(FxSweep, &[("styx.width", 0.0), ("styx.driveDb", drive)]);
        let breit = mit(FxSweep, &[("styx.width", 1.0), ("styx.driveDb", drive)]);
        let a = rendere(FxSweep, &schmal, &[(0, Tat::An(60, 127))], 96_000, 480);
        let b = rendere(FxSweep, &breit, &[(0, Tat::An(60, 127))], 96_000, 480);
        let schlimmst = a
            .iter()
            .zip(&b)
            .map(|(x, y)| ((x.0 + x.1) * 0.5 - (y.0 + y.1) * 0.5).abs())
            .fold(0.0f32, f32::max);
        assert!(schlimmst < 1e-6, "Sättigung {drive} dB: {schlimmst}");
        assert!(a.iter().all(|(l, r)| l == r), "Breite 0 ist nicht mono");
        assert!(b.iter().any(|(l, r)| l != r), "Breite 1 ist mono");
    }
}

/// Jeder Regler an Minimum und Maximum (die anderen auf der Vorgabe), dazu alle zugleich: Der Ausgang bleibt endlich,
/// und die Instanz ruht nach der Fahne.
#[test]
fn styx_regler_an_den_grenzen_bleiben_endlich() {
    for stimme in [FxSweep, FxTone, FxImpact] {
        let t = tafel(stimme);
        let mut faelle = Vec::new();
        for (i, p) in t.iter().enumerate() {
            for x in [p.min, p.max] {
                let mut w = vorgaben(stimme);
                w[i] = x as f32;
                faelle.push(w);
            }
        }
        let (mut lo, mut hi) = (vorgaben(stimme), vorgaben(stimme));
        for (i, p) in t.iter().enumerate() {
            lo[i] = p.min as f32;
            hi[i] = p.max as f32;
        }
        // Alle am Maximum, aber eine kurze Fahrt: sonst rechnet der Fall Minuten.
        hi[0] = 1.0;
        faelle.push(lo);
        faelle.push(hi);
        let note = if stimme == FxTone { 72 } else { 33 };
        for w in faelle {
            let mut z = GeraeteZustand::neu(stimme, FS);
            z.anschlag(note, 127, &w, 7, Metallquelle::OHNE);
            let aus = (w[0].min(4.0) * FS) as usize;
            let mut i = 0usize;
            while i < (90.0 * FS) as usize {
                if i == aus {
                    z.loslassen();
                }
                let (l, r) = z.naechstes_stereo_mit(&mut []);
                assert!(l.is_finite() && r.is_finite(), "{stimme:?}: nicht endlich");
                i += 1;
                if i.is_multiple_of(480) {
                    z.saeubere();
                    if i > aus && z.ruht() {
                        break;
                    }
                }
            }
            assert!(z.ruht(), "{stimme:?} ruht nach 90 s nicht");
        }
    }
}

/// Frequenz aus den steigenden Nulldurchgängen der Monosumme (linear interpoliert, erster bis letzter).
fn nulldurchgaenge(v: &[(f32, f32)]) -> f64 {
    let x: Vec<f64> = v.iter().map(|(l, r)| f64::from(*l + *r) * 0.5).collect();
    let zeiten: Vec<f64> = x
        .windows(2)
        .enumerate()
        .filter(|(_, p)| p[0] < 0.0 && p[1] >= 0.0)
        .map(|(i, p)| i as f64 + p[0] / (p[0] - p[1]))
        .collect();
    assert!(zeiten.len() > 2, "kein Ton");
    (zeiten.len() - 1) as f64 * f64::from(FS) / (zeiten[zeiten.len() - 1] - zeiten[0])
}

/// Der Tonfall des Einschlags landet nach vier Zeitkonstanten genau auf der Note; Tonriser und Drop enden auf
/// ihrer Note.
#[test]
fn styx_toene_landen_auf_der_note() {
    let sub = mit(
        FxImpact,
        &[
            ("noise.level", 0.0),
            ("hit.click", 0.0),
            ("hit.body", 0.0),
            ("hit.driveDb", 0.0),
            ("hit.decaySeconds", 6.0),
        ],
    );
    let v = rendere(
        FxImpact,
        &sub,
        &[(0, Tat::An(33, 127))],
        (1.3 * FS) as usize,
        480,
    );
    let f = nulldurchgaenge(&v[(0.3 * FS) as usize..]);
    assert!((f / 55.0 - 1.0).abs() < 5e-4, "Impact {f} Hz");
    let ton = mit(
        FxTone,
        &[
            ("tone.wave", 0.0),
            ("tone.spread", 0.0),
            ("styx.timeSeconds", 0.5),
        ],
    );
    let v = rendere(
        FxTone,
        &ton,
        &[(0, Tat::An(72, 127))],
        (2.0 * FS) as usize,
        480,
    );
    let f = nulldurchgaenge(&v[FS as usize..]);
    assert!((f / 523.251_13 - 1.0).abs() < 5e-4, "Tonriser {f} Hz");
}

/// Der Katalog führt Styx: Front, sechs Rollen (der Impact ein Schlag), fünf Presets; und jeder Index in `styx.rs`
/// zeigt auf seine Kennung in der Tafel (die Position ist der Vertrag zwischen Katalog und Modell).
#[test]
fn der_katalog_fuehrt_styx() {
    let k = katalog_json();
    let art = k["geraetearten"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["art"] == "transitionfx")
        .unwrap();
    assert_eq!(art["anzeigename"], "Styx");
    assert_eq!(art["front"], "styx");
    let rollen: Vec<(&str, &str)> = art["rollen"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["rolle"].as_str().unwrap(),
                r["spur"]["noteMode"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        rollen,
        [
            ("riser", "gate"),
            ("down", "gate"),
            ("sweep", "gate"),
            ("tonriser", "gate"),
            ("drop", "gate"),
            ("impact", "oneShot")
        ]
    );
    assert_eq!(art["presets"].as_array().unwrap().len(), 6);
    assert_eq!(art["presets"][0]["kennung"], "styx-tanzflaeche");
    for s in [FxSweep, FxTone, FxImpact] {
        assert!(s.ist_stereo() && s.hat_tonhoehe() && !s.ist_poly(), "{s:?}");
    }
    let vertrag: [(GeraeteStimme, &[(usize, &str)]); 3] = [
        (
            FxSweep,
            &[
                (RF_DAUER, "styx.timeSeconds"),
                (RF_KURVE, "styx.curve"),
                (RF_FORM, "styx.shape"),
                (RF_FARBE, "noise.color"),
                (RF_FILTERART, "filter.mode"),
                (RF_FILTER_START, "filter.startHz"),
                (RF_FILTER_ENDE, "filter.endHz"),
                (RF_RESONANZ, "filter.resonance"),
                (RF_TONFOLGE, "filter.keyTrack"),
                (RF_TIEFENSCHNITT, "filter.lowCutHz"),
                (RF_PEGEL_START, "amp.startDb"),
                (RF_PEGEL_ENDE, "amp.endDb"),
                (RF_EINSATZ, "amp.attackSeconds"),
                (RF_FAHNE, "amp.tailSeconds"),
                (RF_FAHNE_DUNKEL, "amp.tailDamp"),
                (RF_PULS_START, "mod.rateStartHz"),
                (RF_PULS_ENDE, "mod.rateEndHz"),
                (RF_PULS, "mod.depth"),
                (RF_BREITE, "styx.width"),
                (RF_ANSCHLAG, "styx.velocityAmount"),
                (RF_SAETTIGUNG, "styx.driveDb"),
                (RF_HAND, "styx.hand"),
                (RF_DAUER_TAKTE, "styx.timeBars"),
                (RF_PULS_TEILUNG_START, "mod.divStart"),
                (RF_PULS_TEILUNG_ENDE, "mod.divEnd"),
            ],
        ),
        (
            FxTone,
            &[
                (TF_DAUER, "styx.timeSeconds"),
                (TF_KURVE, "styx.curve"),
                (TF_START_HT, "tone.startSemitones"),
                (TF_WELLE, "tone.wave"),
                (TF_STIMMEN, "tone.spread"),
                (TF_VERSTIMMUNG, "tone.detuneCents"),
                (TF_FILTER_START, "filter.startHz"),
                (TF_FILTER_ENDE, "filter.endHz"),
                (TF_RESONANZ, "filter.resonance"),
                (TF_TIEFENSCHNITT, "filter.lowCutHz"),
                (TF_PEGEL_START, "amp.startDb"),
                (TF_PEGEL_ENDE, "amp.endDb"),
                (TF_EINSATZ, "amp.attackSeconds"),
                (TF_FAHNE, "amp.tailSeconds"),
                (TF_FAHNE_DUNKEL, "amp.tailDamp"),
                (TF_PULS_START, "mod.rateStartHz"),
                (TF_PULS_ENDE, "mod.rateEndHz"),
                (TF_PULS, "mod.depth"),
                (TF_BREITE, "styx.width"),
                (TF_ANSCHLAG, "styx.velocityAmount"),
                (TF_SAETTIGUNG, "styx.driveDb"),
                (TF_HAND, "styx.hand"),
                (TF_DAUER_TAKTE, "styx.timeBars"),
                (TF_PULS_TEILUNG_START, "mod.divStart"),
                (TF_PULS_TEILUNG_ENDE, "mod.divEnd"),
            ],
        ),
        (
            FxImpact,
            &[
                (ES_FAHNE, "styx.timeSeconds"),
                (ES_KURVE, "styx.curve"),
                (ES_SCHLAG, "hit.level"),
                (ES_TONFALL, "hit.pitchSemitones"),
                (ES_TONFALL_ZEIT, "hit.pitchSeconds"),
                (ES_ABKLINGEN, "hit.decaySeconds"),
                (ES_KOERPER, "hit.body"),
                (ES_KLICK, "hit.click"),
                (ES_SAETTIGUNG, "hit.driveDb"),
                (ES_RAUSCHEN, "noise.level"),
                (ES_FARBE, "noise.color"),
                (ES_FAHNE_EINSATZ, "noise.attackSeconds"),
                (ES_FILTER_START, "filter.startHz"),
                (ES_FILTER_ENDE, "filter.endHz"),
                (ES_RESONANZ, "filter.resonance"),
                (ES_TIEFENSCHNITT, "filter.lowCutHz"),
                (ES_BREITE, "styx.width"),
                (ES_ANSCHLAG, "styx.velocityAmount"),
            ],
        ),
    ];
    for (stimme, plaetze) in vertrag {
        assert_eq!(tafel(stimme).len(), plaetze.len(), "{stimme:?}");
        for (i, kennung) in plaetze {
            assert_eq!(
                param_index(stimme, kennung).map(usize::from),
                Some(*i),
                "{stimme:?} {kennung}"
            );
        }
    }
}

/// Ein Lauf mit Hand: Anschlag bei 0, die Werte `neu` ab Frame `wann` (`None`: nie).
fn mit_hand(
    stimme: GeraeteStimme,
    note: u8,
    werte: &Werte,
    wann: Option<(usize, Werte)>,
    frames: usize,
) -> Vec<(f32, f32)> {
    let mut z = GeraeteZustand::neu(stimme, FS);
    z.anschlag(note, 110, werte, 1, Metallquelle::OHNE);
    (0..frames)
        .map(|n| {
            if let Some((f, neu)) = &wann
                && n == *f
            {
                z.setze_werte(neu);
            }
            z.naechstes_stereo_mit(&mut [])
        })
        .collect()
}

/// Maß für die Lage im Spektrum: Leistung der Differenz je Leistung, höher heißt heller.
fn helle(v: &[(f32, f32)]) -> f64 {
    let x: Vec<f64> = v.iter().map(|(l, r)| f64::from(l + r) * 0.5).collect();
    let d: f64 = x.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
    d / x.iter().map(|a| a * a).sum::<f64>().max(1e-30)
}

/// Die Hand am laufenden Riser: Dieselben Werte noch einmal ändern kein Bit; zwei Oktaven Hand, ein anderer Filterstart
/// und mehr Resonanz sind sofort zu hören, ohne dass der Ton an der Stelle springt.
#[test]
fn die_hand_zieht_den_laufenden_riser_mit() {
    for (stimme, note) in [(FxSweep, 60), (FxTone, 72)] {
        let w = mit(stimme, &[("styx.timeSeconds", 6.0), ("amp.startDb", -6.0)]);
        let (wann, ende) = (FS as usize, 2 * FS as usize);
        let ohne = mit_hand(stimme, note, &w, None, ende);
        let gleiche = mit_hand(stimme, note, &w, Some((wann, w)), ende);
        assert!(
            gleich(&ohne, &gleiche),
            "{stimme:?}: gleiche Werte ändern etwas"
        );
        let groesster = |v: &[(f32, f32)]| {
            v.windows(2)
                .map(|p| (p[1].0 - p[0].0).abs())
                .fold(0.0f32, f32::max)
        };
        for (was, wert, heller) in [
            ("styx.hand", 2.0, true),
            ("styx.hand", -2.0, false),
            ("filter.startHz", 3_000.0, true),
        ] {
            let mut neu = w;
            neu[usize::from(param_index(stimme, was).unwrap())] = wert;
            let v = mit_hand(stimme, note, &w, Some((wann, neu)), ende);
            assert!(gleich(&ohne[..wann], &v[..wann]));
            let (vor, nach) = (helle(&ohne[wann + 4_800..]), helle(&v[wann + 4_800..]));
            println!("{stimme:?} {was} {wert}: Helle {vor:.4} auf {nach:.4}");
            assert!(
                if heller {
                    nach > 1.3 * vor
                } else {
                    nach < 0.8 * vor
                },
                "{stimme:?} {was} {wert}: {vor} auf {nach}"
            );
            // Kein Sprung: Der Schritt an der Stelle ist nicht größer als im Klang danach.
            let stelle = groesster(&v[wann - 1..wann + 64]);
            let danach = groesster(&v[wann + 64..]).max(groesster(&ohne[wann..]));
            assert!(
                stelle <= 1.05 * danach,
                "{stimme:?} {was}: {stelle} gegen {danach}"
            );
        }
        let mut hart = w;
        hart[usize::from(param_index(stimme, "filter.resonance").unwrap())] = 0.9;
        let v = mit_hand(stimme, note, &w, Some((wann, hart)), ende);
        assert!(
            !gleich(&ohne[wann + 100..], &v[wann + 100..]),
            "Resonanz wirkt nicht"
        );
    }
}

/// Ein Takt bei 120 BPM sind 96 000 Frames; die Fahrt über einen Takt landet genau dort, und ein anderes Tempo auf halbem
/// Weg streckt nur den Rest. Ohne Tempo gelten die Sekunden.
#[test]
fn die_fahrt_im_takt_landet_auf_dem_takt() {
    let takt = Takt::neu(120.0, f64::from(FS), 0);
    assert!((takt.frames - 96_000.0).abs() < 0.5);
    let w = mit(
        FxSweep,
        &[
            ("styx.timeSeconds", 0.7),
            ("styx.timeBars", 2.0),
            ("styx.shape", 0.0),
        ],
    );
    let laeuft_bis = |takt: Takt, tempo: Option<(usize, Takt)>| {
        let mut r = Rauschfahrt::neu(FS, 1);
        r.anschlag(FS, 60, 127, &w, takt);
        let mut vorher = r.pegel();
        let mut letzte = 0usize;
        for n in 0..200_000usize {
            if let Some((f, t)) = tempo
                && n == f
            {
                r.tempo(t);
            }
            let _ = r.naechstes_stereo(FS);
            if r.pegel() != vorher {
                letzte = n;
            }
            vorher = r.pegel();
        }
        letzte
    };
    let nah = |a: usize, b: usize| a.abs_diff(b) <= 32;
    let ende = laeuft_bis(takt, None);
    assert!(nah(ende, 96_000), "ein Takt: {ende}");
    // Halber Weg bei 120, dann 60 BPM: der Rest dauert doppelt so lang.
    let ende = laeuft_bis(takt, Some((48_000, Takt::neu(60.0, f64::from(FS), 0))));
    assert!(nah(ende, 144_000), "Tempowechsel: {ende}");
    let ende = laeuft_bis(Takt::OHNE, None);
    assert!(nah(ende, 33_600), "ohne Tempo gelten Sekunden: {ende}");
}

/// Ein anderes Tempo mitten in der Fahrt verschiebt das Ziel, nicht die Stelle: Der Pegel, der mit ihr steigt, macht
/// keine Stufe. Rechnete die Fahrt ihre Stelle aus dem neuen Tempo neu, spränge er hier um 4,5 bis 9 dB.
#[test]
fn der_tempowechsel_laesst_die_fahrt_an_ihrer_stelle() {
    let w = mit(
        FxSweep,
        &[
            ("styx.timeBars", 2.0),
            ("styx.shape", 0.0),
            ("amp.startDb", -36.0),
            ("amp.endDb", 0.0),
            ("mod.depth", 0.0),
        ],
    );
    for bpm in [60.0, 90.0, 180.0] {
        let mut r = Rauschfahrt::neu(FS, 1);
        r.anschlag(FS, 60, 127, &w, Takt::neu(120.0, f64::from(FS), 0));
        let (mut vorher, mut tiefster, mut hoechster) = (0.0f32, f32::MAX, 0.0f32);
        for n in 0..70_000usize {
            if n == 48_000 {
                r.tempo(Takt::neu(bpm, f64::from(FS), 0));
            }
            let _ = r.naechstes_stereo(FS);
            if n % 64 != 0 {
                continue;
            }
            let p = r.pegel();
            // Hinter dem Einsatz.
            if n > 12_000 {
                let db = 20.0 * (p / vorher).log10();
                assert!(db.abs() < 0.5, "{bpm} BPM, Frame {n}: {db} dB in 64 Frames");
                tiefster = tiefster.min(p);
                hoechster = hoechster.max(p);
            }
            vorher = p;
        }
        // Der Pegel folgt der Stelle wirklich, sonst sähe die Prüfung nichts.
        assert!(
            hoechster > 2.0 * tiefster,
            "{bpm} BPM: {tiefster} bis {hoechster}"
        );
    }
}

/// Der Puls als Taktteilung: 1/8 bei 120 BPM sind acht Täler im Takt, eines je 12 000 Frames, auch bei anderem
/// `mod.rateStartHz`.
#[test]
fn der_puls_haengt_am_takt() {
    let takt = Takt::neu(120.0, f64::from(FS), 0);
    let w = mit(
        FxSweep,
        &[
            ("styx.timeBars", 3.0),
            ("mod.depth", 1.0),
            ("mod.divStart", 4.0),
            ("mod.divEnd", 4.0),
            ("mod.rateStartHz", 1.7),
            ("mod.rateEndHz", 13.0),
            ("amp.attackSeconds", 0.001),
        ],
    );
    let mut r = Rauschfahrt::neu(FS, 1);
    r.anschlag(FS, 60, 127, &w, takt);
    let v: Vec<f64> = (0..96_000)
        .map(|_| {
            let (l, rr) = r.naechstes_stereo(FS);
            f64::from(l * l + rr * rr)
        })
        .collect();
    let leistung = |von: usize| v[von..von + 1_200].iter().sum::<f64>();
    for k in 1..8 {
        let (tal, gipfel) = (leistung(k * 12_000 - 600), leistung(k * 12_000 + 5_400));
        assert!(
            gipfel > 20.0 * tal,
            "Achtel {k}: Tal {tal}, Gipfel {gipfel}"
        );
    }
}
