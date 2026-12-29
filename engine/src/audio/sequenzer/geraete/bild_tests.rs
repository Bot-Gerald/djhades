//! Der Vertrag zwischen Klang und Bild. Die Bilder der Oberfläche rechnen nach, was die Geräte tun: Filter, Hüllen,
//! Schwingungen, Pumpen. Hier wird gemessen, was wirklich herauskommt — am Klang oder an den Innenwerten.
//!
//! Nach einer gewollten Klangänderung: `HADES_KATALOG_SCHREIBEN=1 cargo test die_bilder_zeigen_was_die_engine_rechnet`, dann
//! den node-Test fahren.

use super::katalog::GeraeteStimme::{
    self, AcidLadder, BankPoly, MonoOta, SupersawPoly, TuttiPoly, VcoKick, WavePoly,
};
use super::katalog::{param_index, vorgaben};
use super::{GeraeteZustand, Innen, LEITUNG_VORAB, Metallquelle, Takt, hekate};
use crate::audio::dsp::{Bewegung, DuckZiel, Duckkurve, Weichen};
use crate::audio::klangbank::{self, BankKennung};
use crate::projekt::effekt_parameter::{BewegungsEffektModus as Art, BewegungsEffektParameter};
use serde_json::{Map, Value, json};
use std::f64::consts::TAU;

const FS: f32 = 48_000.0;

fn frames(sekunden: f64) -> usize {
    (sekunden * f64::from(FS)).round() as usize
}

/// Auf zwei Stellen (Hertz, Dezibel, Cent): Die letzte Stelle der Mathematikbibliothek ist keine Abweichung.
fn zwei(x: impl Into<f64>) -> f64 {
    (x.into() * 100.0).round() / 100.0 + 0.0
}

/// Auf vier Stellen: was zwischen −1 und 1 liegt.
fn vier(x: impl Into<f64>) -> f64 {
    (x.into() * 1e4).round() / 1e4 + 0.0
}

/// Eine Reglerstellung als Text, `"filter.baseHz=960 filter.resonance=0.5"`. Alles andere steht auf der Vorgabe des
/// Katalogs, die der node-Test aus `katalog-vertrag.json` liest.
fn stellung(text: &str) -> impl Iterator<Item = (&str, f64)> {
    text.split_whitespace().map(|paar| {
        let (kennung, wert) = paar.split_once('=').expect(paar);
        (kennung, wert.parse().expect(paar))
    })
}

fn als_json(text: &str) -> Value {
    let paare = stellung(text).map(|(k, w)| (k.to_owned(), json!(w)));
    Value::Object(paare.collect::<Map<_, _>>())
}

// ------------------------------------------------------------------------------------------ Ein klingender Ton

struct Ton {
    zustand: GeraeteZustand,
    leitung: Vec<f32>,
    jetzt: usize,
}

impl Ton {
    fn neu(stimme: GeraeteStimme, note: u8, velocity: u8, text: &str, takt: Takt) -> Self {
        let mut werte = vorgaben(stimme);
        for (kennung, wert) in stellung(text) {
            werte[usize::from(param_index(stimme, kennung).expect(kennung))] = wert as f32;
        }
        let mut zustand = GeraeteZustand::neu(stimme, FS);
        let metall = Metallquelle {
            takt,
            ..Metallquelle::OHNE
        };
        zustand.anschlag(note, velocity, &werte, 7, metall);
        Self {
            zustand,
            leitung: vec![0.0; LEITUNG_VORAB.max(hekate::KOPF)],
            jetzt: 0,
        }
    }

    /// Die Mitte beider Seiten über die nächsten `n` Frames.
    fn spiele(&mut self, n: usize) -> Vec<f32> {
        self.jetzt += n;
        let schritt = |_| {
            let (l, r) = self.zustand.naechstes_stereo_mit(&mut self.leitung);
            0.5 * (l + r)
        };
        (0..n).map(schritt).collect()
    }

    /// Spielt bis `sekunden` nach dem Anschlag und liest die Innenwerte.
    fn bis(&mut self, sekunden: f64) -> Innen {
        self.spiele(frames(sekunden).saturating_sub(self.jetzt));
        self.zustand.innen_aus(&self.leitung, None)
    }
}

/// Betrag der Schwingung `hz` in `x`, mit Hann-Fenster.
fn amplitude(x: &[f32], hz: f64) -> f64 {
    let n = x.len() as f64;
    let (mut re, mut im) = (0.0, 0.0);
    for (i, w) in x.iter().enumerate() {
        let fenster = 0.5 - 0.5 * (TAU * i as f64 / n).cos();
        let (s, c) = (TAU * hz / f64::from(FS) * i as f64).sin_cos();
        re += f64::from(*w) * fenster * c;
        im += f64::from(*w) * fenster * s;
    }
    4.0 * re.hypot(im) / n
}

fn grundton(note: u8) -> f64 {
    440.0 * ((f64::from(note) - 69.0) / 12.0).exp2()
}

// ------------------------------------------------------------------------------------------ Filter

/// Ein Gerät am Messplatz: ein stehender Ton voller Obertöne.
struct Platz {
    geraet: &'static str,
    stimme: GeraeteStimme,
    note: u8,
    /// Einschwingen und Messen in Sekunden.
    dauer: (f64, f64),
    grund: &'static str,
    /// Das Filter weit offen und ohne Resonanz: die Bezugsmessung.
    offen: &'static str,
    stellungen: &'static [&'static str],
}

const OBERTOENE: [u8; 11] = [1, 2, 3, 4, 6, 8, 12, 16, 24, 32, 64];

const PLAETZE: [Platz; 8] = [
    Platz {
        geraet: "charon",
        stimme: AcidLadder,
        note: 36,
        dauer: (0.5, 1.0),
        grund: "acid.envOctaves=0 acid.accentAmount=0 acid.ampDecaySeconds=30",
        offen: "filter.baseHz=12000 filter.resonance=0",
        stellungen: &[
            "filter.baseHz=960 filter.resonance=0",
            "filter.baseHz=960 filter.resonance=0.5",
            "filter.baseHz=960 filter.resonance=0.8",
            "filter.baseHz=960 filter.resonance=0.8 acid.bite=1",
        ],
    },
    Platz {
        geraet: "charon",
        stimme: AcidLadder,
        note: 36,
        dauer: (0.5, 1.0),
        grund: "acid.kern=1 acid.envOctaves=0 acid.accentAmount=0 acid.ampDecaySeconds=30",
        offen: "filter.baseHz=12000 filter.resonance=0",
        stellungen: &[
            "filter.baseHz=480 filter.resonance=0",
            "filter.baseHz=480 filter.resonance=0.55",
            "filter.baseHz=480 filter.resonance=0.9",
            "filter.baseHz=480 filter.resonance=0.55 acid.bite=1",
        ],
    },
    Platz {
        geraet: "lethe",
        stimme: MonoOta,
        note: 36,
        dauer: (0.5, 1.0),
        grund: "lethe.envOctaves=0 filter.keyTrack=0 lethe.sustain=1 lethe.accent=0",
        offen: "filter.baseHz=18000 filter.resonance=0",
        stellungen: &[
            "filter.baseHz=800 filter.resonance=0",
            "filter.baseHz=800 filter.resonance=0.5",
            "filter.baseHz=800 filter.resonance=0.5 lethe.filterSlope=1",
            "filter.baseHz=800 filter.resonance=0.7 lethe.bassHold=1",
        ],
    },
    Platz {
        geraet: "elysion",
        stimme: SupersawPoly,
        note: 36,
        dauer: (0.5, 1.0),
        grund: "elysion.mix=0 elysion.detune=0 elysion.width=0 elysion.lowCutHz=20 filter.keyTrack=0 elysion.envVelocity=0",
        offen: "filter.baseHz=20000 filter.resonance=0 elysion.filterMode=1",
        stellungen: &[
            "filter.baseHz=800 filter.resonance=0 elysion.filterMode=0",
            "filter.baseHz=800 filter.resonance=0.5 elysion.filterMode=0",
            "filter.baseHz=800 filter.resonance=0.5 elysion.filterMode=1",
            "filter.baseHz=800 filter.resonance=0.5 elysion.filterMode=2",
            "filter.baseHz=800 filter.resonance=0.5 elysion.filterMode=3",
            "filter.baseHz=800 filter.resonance=0.5 elysion.filterMode=4",
        ],
    },
    Platz {
        geraet: "phlegethon",
        stimme: WavePoly,
        note: 36,
        dauer: (0.5, 1.0),
        grund: "filter.keyTrack=0 amp.sustain=1 phlegethon.velocityFilter=0",
        offen: "filter.baseHz=20000 filter.resonance=0",
        stellungen: &[
            "filter.baseHz=800 filter.resonance=0.5 phlegethon.filterMode=0",
            "filter.baseHz=800 filter.resonance=0.5 phlegethon.filterMode=1",
            "filter.baseHz=800 filter.resonance=0.5 phlegethon.filterMode=2",
            "filter.baseHz=800 filter.resonance=0.5 phlegethon.filterMode=3",
        ],
    },
    // Die Prüfbank trägt zwanzig Teiltöne; ein Spieler, nichts wandert. Volle Stärke: Ein Solist wird sonst dunkler.
    Platz {
        geraet: "bank",
        stimme: BankPoly,
        note: 60,
        dauer: (0.5, 1.0),
        grund: "sample.dynamics=1 sample.velocity=0 sample.players=0 sample.motion=0 sample.bite=0 sample.warmth=0 filter.lowCutHz=20",
        offen: "filter.baseHz=20000",
        stellungen: &[
            "filter.baseHz=1500",
            "filter.baseHz=1500 filter.resonance=0.5",
            "filter.baseHz=1500 filter.resonance=1",
            "filter.baseHz=20000 filter.lowCutHz=800",
        ],
    },
    // Ein Schlag endet von selbst: kürzer messen. `sample.hit` 1 ist die erste Trommel.
    Platz {
        geraet: "schlagwerk",
        stimme: BankPoly,
        note: 48,
        dauer: (0.1, 0.5),
        grund: "sample.bank=6 sample.hit=1 sample.dynamics=1 sample.velocity=0 sample.players=0 sample.motion=0 sample.bite=0 sample.warmth=0 filter.lowCutHz=20",
        offen: "filter.baseHz=20000",
        stellungen: &[
            "filter.baseHz=1000",
            "filter.baseHz=1000 filter.resonance=0.5",
        ],
    },
    Platz {
        geraet: "hekate",
        stimme: TuttiPoly,
        note: 60,
        dauer: (0.5, 1.0),
        grund: "sample.players=0 sample.motion=0 sample.warmth=0 hekate.impact=0 hekate.choir=0 hekate.brass=0 filter.lowCutHz=20",
        offen: "filter.baseHz=20000",
        stellungen: &[
            "filter.baseHz=900",
            "filter.baseHz=900 filter.resonance=0.5",
        ],
    },
];

/// Je Oberton, wie viel lauter der Ton mit dieser Stellung ist als mit offenem Filter: der Frequenzgang bei echtem Pegel.
fn filter() -> Vec<Value> {
    let mut aus = Vec::new();
    for p in &PLAETZE {
        let miss = |text: &str| {
            let mut ton = Ton::neu(p.stimme, p.note, 100, text, Takt::OHNE);
            ton.spiele(frames(p.dauer.0));
            let x = ton.spiele(frames(p.dauer.1));
            OBERTOENE.map(|n| amplitude(&x, grundton(p.note) * f64::from(n)))
        };
        let von = format!("{} {}", p.grund, p.offen);
        let offen = miss(&von);
        let laut = offen.iter().fold(0.0f64, |a, b| a.max(*b));
        assert!(laut > 1e-4, "{} schweigt", p.geraet);
        for s in p.stellungen {
            let nach = format!("{} {s}", p.grund);
            let (mut hz, mut db) = (Vec::new(), Vec::new());
            for ((n, a), b) in OBERTOENE.iter().zip(offen).zip(miss(&nach)) {
                // Was die Quelle nicht hat, sagt nichts über das Filter.
                if a > 1e-3 * laut {
                    hz.push(zwei(grundton(p.note) * f64::from(*n)));
                    db.push(zwei(20.0 * (b / a).max(1e-6).log10()));
                }
            }
            aus.push(
                json!({"geraet": p.geraet, "klangart": p.stimme.name(), "von": als_json(&von),
                "nach": als_json(&nach), "hz": hz, "db": db}),
            );
        }
    }
    aus
}

// ------------------------------------------------------------------------------------------ Hüllen und Wege

/// Der Stand der Hüllen nach dem Anschlag; losgelassen wird nach [`HALT_S`].
fn huellen() -> Vec<Value> {
    const HALT_S: f64 = 0.8;
    const ZEITEN: [f64; 12] = [
        0.005, 0.01, 0.02, 0.05, 0.1, 0.2, 0.4, 0.6, 0.85, 0.9, 1.0, 1.2,
    ];
    let faelle = [
        ("charon", AcidLadder, "huelle", "acid.ampDecaySeconds=0.3"),
        (
            "charon",
            AcidLadder,
            "filterhuelle",
            "acid.decaySeconds=0.18",
        ),
        (
            "lethe",
            MonoOta,
            "huelle",
            "lethe.attackSeconds=0.02 lethe.decaySeconds=0.15 lethe.sustain=0.25 lethe.releaseSeconds=0.1",
        ),
        (
            "lethe",
            MonoOta,
            "filterhuelle",
            "lethe.sustain=1 lethe.releaseSeconds=1 lethe.filterEnvMode=1 lethe.filterAttackSeconds=0.01 \
             lethe.filterDecaySeconds=0.2 lethe.filterSustain=0.1 lethe.filterReleaseSeconds=0.1",
        ),
        (
            "elysion",
            SupersawPoly,
            "huelle",
            "elysion.attackSeconds=0.02 elysion.decaySeconds=0.2 elysion.sustain=0.3 elysion.releaseSeconds=0.15",
        ),
        (
            "elysion",
            SupersawPoly,
            "filterhuelle",
            "elysion.filterAttackSeconds=0.01 elysion.filterDecaySeconds=0.15 elysion.filterSustain=0.2 \
             elysion.releaseSeconds=0.15",
        ),
        (
            "phlegethon",
            WavePoly,
            "huelle",
            "amp.attackSeconds=0.02 amp.decaySeconds=0.2 amp.sustain=0.3 amp.releaseSeconds=0.15",
        ),
        (
            "phlegethon",
            WavePoly,
            "filterhuelle",
            "phlegethon.moveAttackSeconds=0.02 phlegethon.moveDecaySeconds=0.2 phlegethon.moveSustain=0.3",
        ),
        (
            "bank",
            BankPoly,
            "huelle",
            "amp.attackSeconds=0.02 amp.decaySeconds=0.4 amp.sustain=0.3 amp.releaseSeconds=0.6",
        ),
        (
            "hekate",
            TuttiPoly,
            "huelle",
            "amp.attackSeconds=0.02 amp.decaySeconds=0.4 amp.sustain=0.3 amp.releaseSeconds=0.6",
        ),
    ];
    let mut aus = Vec::new();
    for (geraet, stimme, groesse, text) in faelle {
        let mut ton = Ton::neu(stimme, 48, 100, text, Takt::OHNE);
        let mut gehalten = true;
        let h = ZEITEN.map(|t| {
            if gehalten && t > HALT_S {
                ton.bis(HALT_S);
                ton.zustand.loslassen();
                gehalten = false;
            }
            let innen = ton.bis(t);
            let stand = if groesse == "huelle" {
                innen.huelle
            } else {
                innen.filterhuelle
            };
            // Ausgeklungen ist null, nicht „kein Wert“.
            if stand.is_nan() { 0.0 } else { vier(stand) }
        });
        aus.push(
            json!({"geraet": geraet, "klangart": stimme.name(), "groesse": groesse, "halt": HALT_S,
            "werte": als_json(text), "t": ZEITEN, "h": h}),
        );
    }
    aus
}

/// Wo das Filter nach dem Anschlag steht: Charon je Kern und Filterweg, ohne und mit Akzent, und das Schlagwerk mit
/// vollem Biss.
fn filterwege() -> Vec<Value> {
    const ZEITEN: [f64; 8] = [0.004, 0.01, 0.03, 0.06, 0.1, 0.2, 0.4, 1.5];
    let mut aus = Vec::new();
    let mut fahre = |geraet: &str, stimme: GeraeteStimme, akzent: bool, text: &str| {
        let velocity = if akzent { 127 } else { 90 };
        let mut ton = Ton::neu(stimme, 48, velocity, text, Takt::OHNE);
        let hz = ZEITEN.map(|t| zwei(ton.bis(t).filter_hz));
        aus.push(json!({"geraet": geraet, "klangart": stimme.name(), "akzent": akzent, "werte": als_json(text),
            "t": ZEITEN, "hz": hz}));
    };
    for kern in [
        "acid.kern=0 filter.baseHz=500",
        "acid.kern=1 filter.baseHz=500",
        "acid.kern=1 filter.baseHz=150",
        "acid.kern=1 filter.baseHz=150 acid.filterweg=1",
    ] {
        let text = format!(
            "{kern} filter.resonance=0.6 acid.envOctaves=1.8 acid.decaySeconds=0.18 \
             acid.accentAmount=0.4 acid.accentDecaySeconds=0.1 acid.ampDecaySeconds=30"
        );
        for akzent in [false, true] {
            fahre("charon", AcidLadder, akzent, &text);
        }
    }
    fahre(
        "schlagwerk",
        BankPoly,
        false,
        "sample.bank=6 sample.hit=1 sample.dynamics=1 sample.velocity=0 sample.bite=1 filter.baseHz=2000",
    );
    aus
}

/// Die Tonfolge: wo das Filter bei drei Noten steht, wenn sonst nichts daran zieht.
fn tonfolge() -> Vec<Value> {
    const NOTEN: [u8; 3] = [48, 60, 72];
    let faelle = [
        (
            "charon",
            AcidLadder,
            "acid.envOctaves=0 acid.accentAmount=0",
        ),
        ("lethe", MonoOta, "lethe.envOctaves=0 lethe.accent=0"),
        ("elysion", SupersawPoly, "elysion.envVelocity=0"),
        ("phlegethon", WavePoly, "phlegethon.velocityFilter=0"),
    ];
    let mut aus = Vec::new();
    for (geraet, stimme, still) in faelle {
        let text = format!("{still} filter.baseHz=400 filter.keyTrack=0.5");
        let hz = NOTEN.map(|note| {
            let mut ton = Ton::neu(stimme, note, 100, &text, Takt::OHNE);
            zwei(ton.bis(0.2).filter_hz)
        });
        aus.push(json!({"geraet": geraet, "klangart": stimme.name(), "werte": als_json(&text), "noten": NOTEN,
            "hz": hz}));
    }
    aus
}

// ------------------------------------------------------------------------------------------ Schwingungen

/// Der LFO im Takt über vier Takte bei 120 BPM (zwei Sekunden je Takt). Der Zufall nennt statt seiner Werte die
/// Stellen, an denen er springt.
fn lfo() -> Vec<Value> {
    let lethe = ["dreieck", "rechteck", "zufall"];
    let phlegethon = [
        "sinus", "dreieck", "fallend", "steigend", "rechteck", "zufall",
    ];
    let takt = Takt::neu(120.0, f64::from(FS), 0);
    let mut aus = Vec::new();
    for (stimme, regler, halten, formen) in [
        (MonoOta, "lethe.lfo", "lethe.sustain=1", &lethe[..]),
        (
            WavePoly,
            "phlegethon.lfo1",
            "amp.sustain=1",
            &phlegethon[..],
        ),
    ] {
        for (nr, form) in formen.iter().enumerate() {
            // 4 Takte, 2 Takte, 1 Takt, 1/4: wie viele Umläufe auf einen Takt kommen, steht im Katalog.
            for stufe in [1, 2, 3, 8] {
                let text = format!("{halten} {regler}Wave={nr} {regler}Sync={stufe}");
                let mut ton = Ton::neu(stimme, 48, 100, &text, takt);
                let mut lies = |takte: f64| f64::from(ton.bis(2.0 * takte).lfo);
                let mut satz = json!({"klangart": stimme.name(), "form": form, "stufe": stufe});
                if *form == "zufall" {
                    let stand: Vec<f64> =
                        (0..64).map(|n| lies(f64::from(n) / 16.0 + 0.03)).collect();
                    let spruenge: Vec<f64> = (1..64)
                        .filter(|n| (stand[*n] - stand[*n - 1]).abs() > 1e-6)
                        .map(|n| n as f64 / 16.0)
                        .collect();
                    satz["spruenge"] = json!(spruenge);
                } else if stufe < 8 {
                    let takte: Vec<f64> =
                        (0..16).map(|n| vier(f64::from(n) / 4.0 + 0.09)).collect();
                    satz["w"] = json!(takte.iter().map(|t| vier(lies(*t))).collect::<Vec<_>>());
                    satz["takte"] = json!(takte);
                } else {
                    continue;
                }
                aus.push(satz);
            }
        }
    }
    aus
}

/// Das Vibrato von Makaria in Cent: Es kommt vom Anschlag an in der gestellten Zeit herein.
fn vibrato() -> Vec<Value> {
    ["0.3", "1"]
        .map(|zeit| {
            let text = format!(
                "elysion.vibratoCents=20 elysion.lfoRateHz=5.5 elysion.vibratoDelaySeconds={zeit}"
            );
            let mut ton = Ton::neu(SupersawPoly, 57, 100, &text, Takt::OHNE);
            let t: Vec<f64> = (1..=30).map(|n| vier(f64::from(n) * 0.047)).collect();
            let cent: Vec<f64> = t
                .iter()
                .map(|t| zwei(1200.0 * (f64::from(ton.bis(*t).ton_hz) / 220.0).log2()))
                .collect();
            json!({"klangart": SupersawPoly.name(), "werte": als_json(&text), "t": t, "cent": cent})
        })
        .into()
}

/// Charons Welle hinter der Vorstufe bei offenem Filter: die ersten zehn Teiltöne in dB gegen den Grundton.
fn wellen() -> Vec<Value> {
    [
        "acid.waveform=0 acid.overdriveDb=0",
        "acid.waveform=0 acid.overdriveDb=12",
        "acid.waveform=0 acid.overdriveDb=24",
        "acid.waveform=1 acid.overdriveDb=0",
        "acid.waveform=1 acid.overdriveDb=24",
    ]
    .map(|welle| {
        let text = format!(
            "{welle} filter.baseHz=12000 filter.resonance=0 acid.envOctaves=0 acid.accentAmount=0 acid.ampDecaySeconds=30"
        );
        let mut ton = Ton::neu(AcidLadder, 48, 90, &text, Takt::OHNE);
        ton.spiele(frames(0.5));
        let x = ton.spiele(frames(1.0));
        let teil = |n: i32| amplitude(&x, grundton(48) * f64::from(n));
        let eins = teil(1);
        let db: Vec<f64> = (2..=10)
            .map(|n| zwei(20.0 * (teil(n) / eins).max(1e-6).log10()))
            .collect();
        json!({"klangart": AcidLadder.name(), "werte": als_json(&text), "ab": 2, "db": db})
    })
    .into()
}

// ------------------------------------------------------------------------------------------ Mixer und Effekte

/// Pumpen: der Gewinn in dB nach dem Auslöser, je Form der Kurve.
fn pumpen() -> Vec<Value> {
    const MS: [f64; 10] = [
        3.0, 10.0, 20.0, 40.0, 60.0, 90.0, 120.0, 160.0, 200.0, 260.0,
    ];
    let faelle = [
        (
            "duck.attackMs=2 duck.holdMs=15 duck.releaseMs=190 duck.curve=0.3",
            12.0,
        ),
        (
            "duck.attackMs=5 duck.holdMs=0 duck.releaseMs=110 duck.curve=0.6",
            24.0,
        ),
        (
            "duck.attackMs=12 duck.holdMs=40 duck.releaseMs=240 duck.curve=-0.5",
            9.0,
        ),
        (
            "duck.attackMs=2 duck.holdMs=15 duck.releaseMs=190 duck.curve=0",
            18.0,
        ),
    ];
    let mut aus = Vec::new();
    for (text, tiefe) in faelle {
        let (mut kurve, mut ziel) = (Duckkurve::neu(FS), DuckZiel::neu(FS));
        for (kennung, wert) in stellung(text) {
            assert!(kurve.setze(kennung, wert as f32), "{kennung}");
        }
        ziel.setze_tiefe_db(tiefe);
        // Die Tiefe gleitet; erst danach misst der Anschlag die Kurve allein.
        (0..frames(0.5)).for_each(|_| {
            ziel.gewinn(0.0);
        });
        kurve.anschlag(127);
        let mut n = 0;
        let db = MS.map(|ms| {
            let mut g = 1.0;
            while n < frames(ms / 1000.0) {
                g = ziel.gewinn(kurve.naechstes());
                n += 1;
            }
            zwei(20.0 * f64::from(g).log10())
        });
        aus.push(json!({"werte": als_json(text), "tiefeDb": tiefe, "ms": MS, "db": db}));
    }
    aus
}

/// Weichen: der Gewinn eines Rückwegs in dB, während eine laute Phrase klingt und nachdem sie endet.
fn weichen() -> Vec<Value> {
    const PHRASE_MS: f64 = 700.0;
    const MS: [f64; 9] = [
        30.0, 60.0, 120.0, 300.0, 680.0, 800.0, 950.0, 1_200.0, 1_600.0,
    ];
    [("60", "400"), ("200", "900")]
        .map(|(an, zurueck)| {
            let text = format!("weich.raumDb=12 weich.anstiegMs={an} weich.rueckkehrMs={zurueck}");
            let mut w = Weichen::neu(FS);
            for (kennung, wert) in stellung(&text) {
                assert!(w.setze(kennung, wert as f32), "{kennung}");
            }
            w.setze_fuehrung(3, true);
            (0..frames(0.5)).for_each(|_| {
                w.schritt();
                w.weiche(0, 1.0, 1.0);
            });
            let mut n = 0;
            let db = MS.map(|ms| {
                let mut g = 1.0;
                while n < frames(ms / 1000.0) {
                    let laut = if n < frames(PHRASE_MS / 1000.0) { 0.5 } else { 0.0 };
                    w.hoere(3, laut, laut);
                    w.schritt();
                    g = w.weiche(0, 1.0, 1.0).0;
                    n += 1;
                }
                zwei(20.0 * f64::from(g).log10())
            });
            json!({"werte": als_json(&text), "tiefeDb": 12, "phraseMs": PHRASE_MS, "ms": MS, "db": db})
        })
        .into()
}

/// Schweben: der Pegel eines hohen Dauertons links und rechts über einen Umlauf, 1 ist der trockene Ton.
fn schweben() -> Vec<Value> {
    const STELLEN: [f64; 12] = [
        0.02, 0.1, 0.18, 0.26, 0.34, 0.42, 0.5, 0.58, 0.66, 0.74, 0.82, 0.93,
    ];
    let faelle = [
        (1.0, 1.0, 1.0, 0.0),
        (0.5, 1.0, 0.5, 0.0),
        (1.0, 0.5, 0.0, 0.0),
        (1.0, 1.0, 1.0, 0.7),
        (0.8, 0.8, 0.5, -0.8),
    ];
    let mut aus = Vec::new();
    for (tiefe, mix, breite, farbe) in faelle {
        let p = BewegungsEffektParameter {
            mode: Art::Tremolo,
            stages: 2,
            rate_hz: 1.0,
            rate_beats: 0.0,
            depth: tiefe,
            width: breite,
            color: farbe,
        };
        let mut b = Bewegung::neu(FS as u32, 120.0, mix, &p);
        // Ein Umlauf dauert eine Sekunde; je Stelle der Effektivwert über zehn Perioden von 2 kHz.
        let ton: Vec<(f32, f32)> = (0..FS as usize)
            .map(|n| {
                let x = (TAU * 2_000.0 * n as f64 / f64::from(FS)).sin() as f32;
                b.schritt(x, x)
            })
            .collect();
        let pegel = |seite: fn(&(f32, f32)) -> f32| {
            STELLEN.map(|a| {
                let ab = frames(a) - 120;
                let summe: f64 = ton[ab..ab + 240]
                    .iter()
                    .map(|w| f64::from(seite(w)).powi(2))
                    .sum();
                vier((summe / 120.0).sqrt())
            })
        };
        aus.push(
            json!({"depth": tiefe, "mix": mix, "width": breite, "color": farbe, "a": STELLEN,
            "links": pegel(|w| w.0), "rechts": pegel(|w| w.1)}),
        );
    }
    aus
}

// ------------------------------------------------------------------------------------------ Tonfahrt der Kick

/// Der Ton der Kick über der Zeit: einmal aus den Reglern, dann gezeichnet — die Vorgabe, eine Fahrt, die auf halbem
/// Weg zurückfedert, und eine, die unter ihren Grundton durchhängt.
fn tonfahrt() -> Vec<Value> {
    const MS: [f64; 14] = [
        0.0, 0.5, 1.0, 2.0, 4.0, 8.0, 12.0, 20.0, 35.0, 60.0, 100.0, 150.0, 250.0, 320.0,
    ];
    [
        "vcokick.sweepSemitones=30 vcokick.sweepMs=290 vcokick.snapSemitones=14 vcokick.snapMs=3 vcokick.sweepCurve=0.6",
        "vcokick.curveMode=1",
        "vcokick.curveMode=1 vcokick.sweepSemitones=24 vcokick.snapSemitones=6 vcokick.sweepMs=290 vcokick.sweepCurve=0.4 \
         vcokick.curveTime2=0.05 vcokick.curveTime3=0.15 vcokick.curveTime4=0.5 vcokick.curveSemitones2=5 \
         vcokick.curveSemitones3=17 vcokick.curveSemitones4=3 vcokick.curveBend1=0.6 vcokick.curveBend2=-0.4 \
         vcokick.curveBend3=0.5 vcokick.curveBend4=0",
        "vcokick.curveMode=1 vcokick.sweepMs=200 vcokick.sweepCurve=1 vcokick.curveTime2=0.1 vcokick.curveTime3=0.3 \
         vcokick.curveTime4=0.6 vcokick.curveSemitones2=12 vcokick.curveSemitones3=0 vcokick.curveSemitones4=-7 \
         vcokick.curveBend1=1 vcokick.curveBend2=0.2 vcokick.curveBend3=-0.8 vcokick.curveBend4=0.3",
    ]
    .iter()
    .map(|werte| {
        let mut ton = Ton::neu(VcoKick, 36, 100, werte, Takt::OHNE);
        let hz = MS.map(|ms| zwei(ton.bis(ms / 1000.0).ton_hz));
        json!({"ms": MS, "hz": hz, "werte": als_json(werte)})
    })
    .collect()
}

// ------------------------------------------------------------------------------------------ Die Datei

fn gerechnet() -> Value {
    super::wellentafeln_bereiten();
    for bank in BankKennung::ALLE {
        klangbank::wuensche(bank);
    }
    json!({
        "hinweis": "Gemessen an der Engine (geraete/bild_tests.rs). Nicht von Hand aendern: \
            HADES_KATALOG_SCHREIBEN=1 cargo test die_bilder_zeigen_was_die_engine_rechnet",
        "filter": filter(),
        "huellen": huellen(),
        "filterwege": filterwege(),
        "tonfolge": tonfolge(),
        "tonfahrt": tonfahrt(),
        "lfo": lfo(),
        "vibrato": vibrato(),
        "wellen": wellen(),
        "pumpen": pumpen(),
        "weichen": weichen(),
        "schweben": schweben(),
    })
}

/// Eine Zeile je Kurve: So zeigt ein Vergleich im git, welche sich geändert hat.
fn als_text(v: &Value) -> String {
    let mut teile = Vec::new();
    for (name, wert) in v.as_object().unwrap() {
        teile.push(match wert.as_array() {
            Some(kurven) => {
                let zeilen: Vec<String> = kurven.iter().map(|k| format!("    {k}")).collect();
                format!("  {name:?}: [\n{}\n  ]", zeilen.join(",\n"))
            }
            None => format!("  {name:?}: {wert}"),
        });
    }
    format!("{{\n{}\n}}\n", teile.join(",\n"))
}

/// Alle Abweichungen von `a` gegen `b`, die größer sind als die Rundung: 0,02 in der Einheit der Kurve, bei Hertz und
/// Zeiten zwei Tausendstel des Werts.
fn abweichungen(ort: &str, a: &Value, b: &Value, aus: &mut Vec<String>) {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
            if (x - y).abs() > 0.02f64.max(2e-3 * y.abs()) {
                aus.push(format!("{ort}: {x} statt {y}"));
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (x, y)) in x.iter().zip(y).enumerate() {
                abweichungen(&format!("{ort}/{i}"), x, y, aus);
            }
        }
        (Value::Object(x), Value::Object(y)) if x.keys().eq(y.keys()) => {
            for (k, x) in x {
                abweichungen(&format!("{ort}/{k}"), x, &y[k], aus);
            }
        }
        _ if a == b => {}
        _ => aus.push(format!("{ort}: {a} statt {b}")),
    }
}

/// Die Stützwerte der Bilder sind die der Engine. Schreibschalter wie bei der Katalogdatei.
#[test]
fn die_bilder_zeigen_was_die_engine_rechnet() {
    let pfad = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../proben/geraete/bild-stuetzwerte.json"
    );
    let soll = gerechnet();
    if std::env::var_os("HADES_KATALOG_SCHREIBEN").is_some() {
        std::fs::write(pfad, als_text(&soll)).unwrap();
        return;
    }
    let ist: Value = serde_json::from_str(&std::fs::read_to_string(pfad).unwrap()).unwrap();
    let mut funde = Vec::new();
    abweichungen("", &ist, &soll, &mut funde);
    assert!(
        funde.is_empty(),
        "{} Stützwerte stimmen nicht mehr (mit HADES_KATALOG_SCHREIBEN=1 neu schreiben):\n{}",
        funde.len(),
        funde.join("\n")
    );
    // Kontrolle: Ein halbes Dezibel daneben fällt auf.
    let mut falsch = ist;
    falsch["filter"][0]["db"][0] = json!(0.5 + falsch["filter"][0]["db"][0].as_f64().unwrap());
    abweichungen("", &falsch, &soll, &mut funde);
    assert_eq!(funde.len(), 1, "{funde:?}");
}
