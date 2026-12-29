//! `Spieler` und `Export` rechnen dieselbe Interpolation (`fenster_klingt_wie_der_bounce`
//! hält sie Bit für Bit aneinander); `struktur_…` misst es hier noch einmal nach.
//!
//! Gemessen wird je Weg und Ratenpaar (Quelle 44,1/48/96 kHz gegen Geräte-, Projekt- oder
//! Exportrate) mit Prüftönen von −6 dBFS bei 1, 10, 15 und 18 kHz — alle im Nutzband
//! (0,9 × kleinere Nyquistfrequenz, 19,8 kHz bei 44,1 kHz):
//!
//! * Pegelfehler — Amplitude des Tons im Ausgang gegen seine Erwartung, in dB. Beim Deck
//!   gegen denselben Ton auf derselben Gerätekette ohne Wandlung (Rate gleich): Der
//!   Isolator und die Hülle des Decks sind dann herausgerechnet, übrig bleibt die Wandlung.
//! * Alias — der stärkste Fremdton im Spektrum des Ausgangs (Hann, 32 768 Punkte, ±64
//!   Bins um den Ton ausgenommen), in dBFS.

use std::f64::consts::{PI, TAU};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use super::abgriff::Abgriffstelle;
use super::ergebnis::{Ergebnis, melde_gefallene};
use super::export::{Optionen, exportiere, lies_zurueck};
use super::fixtures::{Fixture, q04_ton};
use super::messung::{dbfs, kanal_aus, seite, sinus_fit, spektrum, verschachtelt};
use super::sitzung::{Aufbau, Blockplan, Lauf, Sitzung, deck_spielt, kanaele_setzen};
use super::vertrag::{
    DECK_FALTPRODUKT_DBFS, DECK_HOERBAND_HZ, RATE_ALIAS_DBFS, RATE_HAUPT, RATE_NUTZBAND_ANTEIL,
    RATE_PEGELFEHLER_DB, RATE_ZEITFEHLER_FRAMES, RATEN,
};
use crate::audio::dsp::{HOERBAND_HZ, Kern, Stufe, Wandler, ausgabelaenge, schwelle};
use crate::audio::sequenzer::Clip as SeqClip;
use crate::schnitt::{Auftrag, Clip, wandle_rate};
use crate::schnitt_kette::Ketten;
use crate::schnitt_spieler::{Quelle, baue, rendere_fenster};

/// Pegel der Prüftöne.
const TON_DBFS: f64 = -6.0;
/// Die Prüftöne im Nutzband.
const TOENE_HZ: [f64; 4] = [1_000.0, 10_000.0, 15_000.0, 18_000.0];
/// Aus diesem Ton wird der Zeitfehler gelesen: tief genug, dass kein Filter ihn dreht.
const ZEIT_TON_HZ: f64 = 1_000.0;
/// Ein Ton über jeder Zielnyquistfrequenz (Quelle 96 kHz).
const OOB_HZ: f64 = 30_000.0;
/// Fensterlänge der Spektren (Zweierpotenz).
const FFT_N: usize = 32_768;
const FENSTER_AB_S: f64 = 0.6;
/// Der Deck-Lauf rechnet so lange (das Fenster endet bei 44,1 kHz nach 1,35 s).
const DECK_LAUF_S: f64 = 1.5;
/// Länge der Quellen und des Clips: ein Takt bei 120 BPM.
const QUELL_S: f64 = 2.0;
/// So viele Bins um den Ton werden nicht als Fremdton gezählt (Fensterleck des Hann).
const TON_HALBBREITE: usize = 64;

/// Welcher Weg die Rate wandelt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Weg {
    Deck,
    Spieler,
    Export,
    Wandle,
    /// Nur die Kontrolle der Matrix, kein Produktionsweg: Das Messgerät muss an ihm rot werden.
    LinearAlt,
    /// Der Wandlerkern, fest, Stufe Echtzeit: die exakte Bank.
    WandlerEchtzeit,
    /// Der Wandlerkern, fest, Stufe Offline (der Export).
    WandlerOffline,
    /// Der Wandlerkern, variabel (Tabelle mit Zeilen-Interpolation), mit dem exakten Schritt und
    /// der vollen Dehnung — dieselbe strenge Aufgabe wie der feste Fall.
    WandlerVariabel,
    /// Der Sequenzer-Clip: `audio::clip_fuer_geraet` im Steuerpfad (wie `ws::lade_clip` es
    /// ruft), dann `Clip::setze` und `naechstes` — der Callback-Code des Clips.
    SeqClip,
    /// Die Kontrolle des Sequenzer-Clips: derselbe Clip ohne die Wandlung — das Original geht
    /// in `Clip::setze`, `basis` ist ungleich 1, und `naechstes` interpoliert linear. Das Messgerät
    /// muss an ihm rot werden.
    SeqClipLinear,
}

impl Weg {
    fn name(self) -> &'static str {
        match self {
            Self::Deck => "deck",
            Self::Spieler => "spieler",
            Self::Export => "export",
            Self::Wandle => "wandle",
            Self::LinearAlt => "linear-alt",
            Self::WandlerEchtzeit => "wandler-echtzeit",
            Self::WandlerOffline => "wandler-offline",
            Self::WandlerVariabel => "wandler-variabel",
            Self::SeqClip => "seqclip",
            Self::SeqClipLinear => "seqclip-linear",
        }
    }

    /// Ob der Weg der Wandlerkern selbst ist (ein Baustein, kein Callback und kein
    /// Export).
    fn ist_wandler(self) -> bool {
        matches!(
            self,
            Self::WandlerEchtzeit | Self::WandlerOffline | Self::WandlerVariabel
        )
    }
}

/// Die Kerne des Wandlers, einmal gebaut (der Bau der Offline-Tabelle kostet merklich).
fn kern(stufe: Stufe) -> Arc<Kern> {
    static ECHTZEIT: OnceLock<Arc<Kern>> = OnceLock::new();
    static OFFLINE: OnceLock<Arc<Kern>> = OnceLock::new();
    let zelle = if stufe == Stufe::Echtzeit {
        &ECHTZEIT
    } else {
        &OFFLINE
    };
    Arc::clone(zelle.get_or_init(|| Arc::new(Kern::neu(stufe))))
}

/// Die Rate des Auftrags beim Export: fest 48 kHz (`server/ws.rs`).
const PROJEKT_RATE: u32 = RATE_HAUPT;

fn quelle_ton(rs: u32, hz: f64) -> Fixture {
    q04_ton(rs, (f64::from(rs) * QUELL_S) as usize, hz, TON_DBFS)
}

/// Der Ton, wie er bei der Zielrate ohne Wandlung aussähe — die Erwartung der Wege ohne
/// eigene Kette.
fn referenz_links(rt: u32, hz: f64) -> Vec<f32> {
    kanal_aus(&quelle_ton(rt, hz).pcm, 2, 0)
}

fn fenster(rt: u32) -> Range<usize> {
    let von = (FENSTER_AB_S * f64::from(rt)) as usize;
    von..von + FFT_N
}

// ── Die vier Wege ───────────────────────────────────────────────────────────────────

/// Das Deck am Callback: Quelle `rs` auf einem Gerät mit `rt`.
fn deck_links(rs: u32, rt: u32, hz: f64) -> (Vec<f32>, u32, u32) {
    let q = quelle_ton(rs, hz);
    let mut setup = vec![kanaele_setzen(1)];
    setup.extend(deck_spielt(0, &q));
    let mut s = Sitzung::neu(Aufbau::stereo(rt));
    s.befehle_anwenden(setup);
    crate::audio::dsp::kern_rufe_nullen();
    crate::audio::dsp::bank_rufe_nullen();
    let plan = Blockplan::fest(480);
    let a = s.lauf(Lauf {
        frames: (f64::from(rt) * DECK_LAUF_S).ceil() as usize,
        aktive_kanaele: 1,
        blockplan: &plan,
        eingriffe: Vec::new(),
    });
    (
        seite(a.rekorder.kanal(Abgriffstelle::VorKanalfx, 0), 0),
        crate::audio::dsp::kern_rufe(),
        crate::audio::dsp::bank_rufe(),
    )
}

/// Der Abspielkopf des Schnitts: Quelle `rs`, Projekt- und Gerätefenster `rt`.
fn spieler_links(rs: u32, rt: u32, hz: f64) -> Vec<f32> {
    let q = quelle_ton(rs, hz);
    let auftrag = Auftrag {
        tempo: 120.0,
        abtastrate: rt,
        clips: vec![Clip {
            // Der Spieler liest nicht von der Platte: Die Quelle wird ihm gebunden.
            pfad: PathBuf::from("ton.wav"),
            start_takt: 0.0,
            laenge_takte: 1.0,
            quelle_start_s: 0.0,
            gain: 1.0,
            spur: 0,
            einblend_takte: 0.0,
            ausblend_takte: 0.0,
            einblend_kurve: None,
            ausblend_kurve: None,
            dehnung: 1.0,

            lokaler_warp: None,
        }],
        spuren: Vec::new(),
        master_db: 0.0,
    };
    let liste = baue(&auftrag).expect("die Fläche ließ sich bauen");
    let quellen: Vec<Quelle> = liste
        .clips
        .iter()
        .map(|c| Quelle::binde(c, q.track(), rt))
        .collect();
    let mut ketten = Ketten::neu(&liste.ketten, liste.abtastrate, 0);
    let mut ziel = vec![0.0f32; liste.frames * 2];
    rendere_fenster(&liste, &quellen, 0, &mut ziel, &mut ketten);
    kanal_aus(&ziel, 2, 0)
}

/// Der Export: Quelle `rs` → Exportrate `rt` in einem Schritt, die Datei zurückgelesen.
fn export_links(rs: u32, rt: u32, hz: f64) -> (Vec<f32>, usize) {
    let q = quelle_ton(rs, hz);
    let ziel = (rt != PROJEKT_RATE).then_some(rt);
    let lauf = exportiere(&[&q], Optionen::float32(ziel));
    let (pcm, rate) = lies_zurueck(&lauf.dateien[0].pfad);
    assert_eq!(rate, rt, "die Datei hat nicht die Exportrate");
    let frames = pcm.len() / 2;
    (kanal_aus(&pcm, 2, 0), frames)
}

/// Die Stufe `wandle_rate` allein: 48 kHz → `rt`.
fn wandle_links(rt: u32, hz: f64) -> (Vec<f32>, usize) {
    let q = quelle_ton(PROJEKT_RATE, hz);
    let aus = wandle_rate(&q.pcm, PROJEKT_RATE, rt);
    let frames = aus.len() / 2;
    (kanal_aus(&aus, 2, 0), frames)
}

/// Eine einfache Wandlung als Testhilfe der Kontrolle: bei Abwärtswandlung ein Tiefpass
/// zweiter Ordnung bei 45 % der Zielrate, dann lineare Interpolation zwischen zwei Frames.
pub(super) fn wandle_rate_linear_alt(pcm: &[f32], von: u32, nach: u32) -> Vec<f32> {
    use crate::audio::dsp::{Svf, SvfKoeffizienten};
    let frames_ein = pcm.len() / 2;
    let verhaeltnis = f64::from(nach) / f64::from(von);
    let frames_aus = ((frames_ein as f64) * verhaeltnis).round().max(0.0) as usize;
    let quelle = if nach < von {
        let mut gefiltert = pcm.to_vec();
        let k = SvfKoeffizienten::tiefpass(
            von as f32,
            0.45 * nach as f32,
            std::f32::consts::FRAC_1_SQRT_2,
        );
        let mut links = Svf::neu();
        let mut rechts = Svf::neu();
        for frame in gefiltert.as_chunks_mut::<2>().0 {
            frame[0] = links.schritt(frame[0], &k);
            frame[1] = rechts.schritt(frame[1], &k);
        }
        gefiltert
    } else {
        pcm.to_vec()
    };
    let schritt = 1.0 / verhaeltnis;
    let mut aus = Vec::with_capacity(frames_aus * 2);
    for n in 0..frames_aus {
        let stelle = n as f64 * schritt;
        let i = stelle.floor() as usize;
        let t = (stelle - i as f64) as f32;
        let j = (i + 1).min(frames_ein - 1);
        let i = i.min(frames_ein - 1);
        for kanal in 0..2 {
            let a = quelle[i * 2 + kanal];
            let b = quelle[j * 2 + kanal];
            aus.push(a + (b - a) * t);
        }
    }
    aus
}

/// Die Kontrolle: der lineare Weg, 48 kHz → `rt`.
fn linear_alt_links(rt: u32, hz: f64) -> (Vec<f32>, usize) {
    let q = quelle_ton(PROJEKT_RATE, hz);
    let aus = wandle_rate_linear_alt(&q.pcm, PROJEKT_RATE, rt);
    let frames = aus.len() / 2;
    (kanal_aus(&aus, 2, 0), frames)
}

/// Der Sequenzer-Clip: Quelle `rs` auf einem Gerät mit `rt`, `Clip::naechstes` ab dem Anschlag, Mono. Der
/// Produktionsweg (`Weg::SeqClip`): erst `audio::clip_fuer_geraet` — das ruft `ws::lade_clip` im Steuerpfad —,
/// dann `Clip::setze` mit der Geräterate und der Anschlag mit Tonfaktor 1. Bei gleicher Rate (und wo die
/// Wandlung `None` gibt) gilt das Original.
fn seq_clip_links(weg: Weg, rs: u32, rt: u32, hz: f64) -> Vec<f32> {
    let original = quelle_ton(rs, hz).track();
    let fuer_callback = match weg {
        Weg::SeqClip => crate::audio::clip_fuer_geraet(&original, rt).map_or(original, Arc::new),
        _ => original,
    };
    let mut clip = SeqClip::default();
    let _ = clip.setze(Some(fuer_callback), f64::from(rt));
    clip.anschlag(1.0, 1.0);
    (0..(f64::from(rt) * DECK_LAUF_S).ceil() as usize)
        .map(|_| clip.naechstes())
        .collect()
}

/// Die Rate der Quelle, die der Weg tatsächlich als Quelle bekommt (`Wandle` immer 48 kHz).
fn quellrate(weg: Weg, rs: u32) -> u32 {
    if matches!(weg, Weg::Wandle | Weg::LinearAlt) {
        PROJEKT_RATE
    } else {
        rs
    }
}

/// Was ein Weg für einen Ton ausgibt: den linken Kanal bei der Zielrate und, wo es eine gibt,
/// die Länge der Ausgabe in Frames und die Zahl der Kernrufe (nur beim Deck).
struct Ausgang {
    links: Vec<f32>,
    frames: Option<usize>,
    kern_rufe: Option<u32>,
}

fn ausgang(weg: Weg, rs: u32, rt: u32, hz: f64) -> Ausgang {
    match weg {
        Weg::Deck => {
            let (links, kern, bank) = deck_links(rs, rt, hz);
            Ausgang {
                links,
                frames: None,
                kern_rufe: Some(kern + bank),
            }
        }
        Weg::Spieler => Ausgang {
            links: spieler_links(rs, rt, hz),
            frames: None,
            kern_rufe: None,
        },
        Weg::Export => {
            let (links, frames) = export_links(rs, rt, hz);
            Ausgang {
                links,
                frames: Some(frames),
                kern_rufe: None,
            }
        }
        Weg::Wandle => {
            let (links, frames) = wandle_links(rt, hz);
            Ausgang {
                links,
                frames: Some(frames),
                kern_rufe: None,
            }
        }
        Weg::LinearAlt => {
            let (links, frames) = linear_alt_links(rt, hz);
            Ausgang {
                links,
                frames: Some(frames),
                kern_rufe: None,
            }
        }
        Weg::WandlerEchtzeit | Weg::WandlerOffline | Weg::WandlerVariabel => {
            let (links, frames) = wandler_links(weg, rs, rt, hz);
            Ausgang {
                links,
                frames: Some(frames),
                kern_rufe: None,
            }
        }
        Weg::SeqClip | Weg::SeqClipLinear => Ausgang {
            links: seq_clip_links(weg, rs, rt, hz),
            frames: None,
            kern_rufe: None,
        },
    }
}

/// Der linke Kanal und die Zahl der Ausgabeframes.
fn wandler_links(weg: Weg, rs: u32, rt: u32, hz: f64) -> (Vec<f32>, usize) {
    let q = quelle_ton(rs, hz);
    let mut w = match weg {
        Weg::WandlerEchtzeit => Wandler::fuer_raten(kern(Stufe::Echtzeit), 2, rs, rt),
        Weg::WandlerOffline => Wandler::fuer_raten(kern(Stufe::Offline), 2, rs, rt),
        // Variabel mit dem exakten Schritt und der Hörbandgrenze = Zielnyquist: volle Dehnung.
        _ => Wandler::variabel(
            kern(Stufe::Echtzeit),
            2,
            rt,
            f64::from(rs) / f64::from(rt),
            8.0,
            f64::from(rt) / 2.0,
        ),
    };
    let mut aus = vec![0.0f32; 2 * (ausgabelaenge(rs, rt, q.frames() as u64) as usize + 16)];
    let (_, e1) = w.verarbeite(&q.pcm, &mut aus);
    let e2 = w.abschliessen(&mut aus[2 * e1..]);
    let frames = e1 + e2;
    (kanal_aus(&aus[..2 * frames], 2, 0), frames)
}

// ── Messen ──────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy)]
struct Ton {
    hz: f64,
    /// Vorzeichenbehaftet: negativ heißt zu leise.
    pegel_db: f64,
    /// Verzögerung des Tons gegen die Erwartung, in Zielframes.
    zeit_frames: f64,
    /// Der stärkste Fremdton, in dBFS, und wo er steht.
    fremd_dbfs: f64,
    fremd_hz: f64,
}

struct Paar {
    weg: Weg,
    rs: u32,
    rt: u32,
    toene: Vec<Ton>,
    /// Frames der Ausgabe und die Erwartung, wo der Weg eine Länge hat.
    laenge: Option<(usize, usize)>,
    /// Pegel des gespiegelten 30-kHz-Tons in dBFS und seine Frequenz.
    spiegel: Option<(f64, f64)>,
    kern_rufe: Option<u32>,
}

/// Ein Ton, in `[-π, π]` gefaltet.
fn gefaltet(phase: f64) -> f64 {
    let mut p = phase;
    while p > PI {
        p -= TAU;
    }
    while p <= -PI {
        p += TAU;
    }
    p
}

fn miss_ton(weg: Weg, rs: u32, rt: u32, hz: f64) -> (Ton, Ausgang) {
    let a = ausgang(weg, rs, rt, hz);
    let w = fenster(rt);
    // Die Erwartung: beim Deck derselbe Ton ohne Wandlung auf derselben Kette, sonst der
    // ideale Ton bei der Zielrate.
    let soll = if weg == Weg::Deck {
        deck_links(rt, rt, hz).0
    } else {
        referenz_links(rt, hz)
    };
    let rate = f64::from(rt);
    let (amp, phase) = sinus_fit(&a.links[w.clone()], hz, rate);
    let (amp_soll, phase_soll) = sinus_fit(&soll[w.clone()], hz, rate);
    let spek = spektrum(&a.links[w], rate, FFT_N);
    let (fremd, fremd_hz) = spek.groesster_fremdton(&[hz], TON_HALBBREITE);
    let ton = Ton {
        hz,
        pegel_db: 20.0 * (amp / amp_soll).log10(),
        // Ein Ton `sin(ω n + φ)`, der `d` Frames später kommt, hat `φ − ω d`.
        zeit_frames: -gefaltet(phase - phase_soll) / (TAU * hz / rate),
        fremd_dbfs: dbfs(fremd),
        fremd_hz,
    };
    (ton, a)
}

fn miss(weg: Weg, rs: u32, rt: u32) -> Paar {
    let mut toene = Vec::new();
    let mut laenge = None;
    let mut rufe = None;
    for hz in TOENE_HZ {
        let (ton, a) = miss_ton(weg, rs, rt, hz);
        if hz == ZEIT_TON_HZ {
            if let Some(frames) = a.frames {
                let soll = (QUELL_S * f64::from(rt)).round() as usize;
                laenge = Some((frames, soll));
            }
            rufe = a.kern_rufe;
        }
        toene.push(ton);
    }
    // Nur wo die Quelle den Ton tragen kann (unter ihrer Nyquistfrequenz) und die Zielrate ihn
    // nicht (über ihrer). Eine 48-kHz-Quelle trägt keine 30 kHz: Der Ton spiegelte sich schon
    // in der Quelle, und die Messung prüfte nicht den Weg, sondern den Generator.
    let rs_echt = f64::from(quellrate(weg, rs));
    let trifft = OOB_HZ < rs_echt / 2.0 && OOB_HZ > f64::from(rt) / 2.0;
    let spiegel = trifft.then(|| {
        let a = ausgang(weg, rs, rt, OOB_HZ);
        let spek = spektrum(&a.links[fenster(rt)], f64::from(rt), FFT_N);
        // Der stärkste Ton im Nutzband. Im Ausgang eines sauberen Weges steht dort nichts: Der
        // Eingang liegt ganz oberhalb.
        let grenze = RATE_NUTZBAND_ANTEIL * f64::from(rt) / 2.0;
        let bin_hz = spek.bin_hz();
        let (amp, hz) = spek
            .amplitude
            .iter()
            .enumerate()
            .skip(1)
            .take_while(|(k, _)| *k as f64 * bin_hz <= grenze)
            .fold((0.0, 0.0), |beste, (k, &x)| {
                if x > beste.0 {
                    (x, k as f64 * bin_hz)
                } else {
                    beste
                }
            });
        (dbfs(amp), hz)
    });
    Paar {
        weg,
        rs,
        rt,
        toene,
        laenge,
        spiegel,
        kern_rufe: rufe,
    }
}

/// Bewertet ein Paar gegen den Testvertrag v1.
fn bewerte(p: &Paar) -> Ergebnis {
    let rs = quellrate(p.weg, p.rs);
    let mut e = Ergebnis::neu(
        "Ratenprobe/02",
        &format!("{}_{}_zu_{}", p.weg.name(), rs, p.rt),
        &format!("RATE-{}-{}-{}", p.weg.name().to_uppercase(), rs, p.rt),
    );
    e = if matches!(p.weg, Weg::Deck | Weg::SeqClip | Weg::SeqClipLinear) {
        // Die Wege, die am Callback-Code (Deck, Sequenzer-Clip) lesen.
        e.bereich("RATE")
    } else if p.weg.ist_wandler() {
        e.baustein("RATE")
    } else {
        e.exportweg("RATE")
    };
    e.lauf(p.rt, 2, 1, p.weg.name(), FFT_N, &[]);
    let q = quelle_ton(rs, ZEIT_TON_HZ);
    e.quelle(&q.name, &q.hash_hex());
    if let Some(rufe) = p.kern_rufe {
        // Der Beleg, dass der gemessene Weg über den Wandlerkern läuft.
        e.pruefe_min(
            "kern_wurde_gerufen_wo_die_raten_verschieden_sind",
            f64::from(rufe),
            f64::from(u8::from(rs != p.rt)),
            "Rufe",
        );
        if rs == p.rt {
            e.pruefe_max(
                "kern_wird_bei_gleicher_rate_nicht_gerufen",
                f64::from(rufe),
                0.0,
                "Rufe",
            );
        }
    }
    for t in &p.toene {
        let khz = t.hz / 1000.0;
        e.pruefe_max(
            &format!("pegelfehler_{khz}khz_db"),
            t.pegel_db.abs(),
            RATE_PEGELFEHLER_DB,
            "dB",
        );
        e.protokoll(&format!("pegel_{khz}khz_vorzeichen_db"), t.pegel_db, "dB");
        e.pruefe_max(
            &format!("alias_{khz}khz_dbfs"),
            t.fremd_dbfs,
            RATE_ALIAS_DBFS,
            "dBFS",
        );
        e.protokoll(&format!("alias_{khz}khz_liegt_bei_hz"), t.fremd_hz, "Hz");
        if t.hz == ZEIT_TON_HZ {
            e.pruefe_max(
                "zeitfehler_frames",
                t.zeit_frames.abs(),
                RATE_ZEITFEHLER_FRAMES,
                "Frames",
            );
        }
    }
    if let Some((ist, soll)) = p.laenge {
        e.pruefe_max(
            "laengenfehler_frames",
            (ist as f64 - soll as f64).abs(),
            RATE_ZEITFEHLER_FRAMES,
            "Frames",
        );
    }
    if let Some((db, ton_hz)) = p.spiegel {
        e.pruefe_max(
            "rate_02_staerkster_ton_im_nutzband_dbfs",
            db,
            RATE_ALIAS_DBFS,
            "dBFS",
        );
        e.protokoll("rate_02_staerkster_ton_liegt_bei_hz", ton_hz, "Hz");
    }
    e
}

fn rate_01(weg: Weg, rs: u32, rt: u32) {
    let mut gefallen = Vec::new();
    bewerte(&miss(weg, rs, rt)).sammle(&mut gefallen);
    melde_gefallene(&gefallen);
}

/// Ein Fall der Matrix als Test.
macro_rules! rate_fall {
    ($name:ident, $weg:expr, $rs:expr, $rt:expr $(, ignore = $grund:literal)?) => {
        #[test]
        $(#[ignore = $grund])?
        fn $name() {
            rate_01($weg, $rs, $rt);
        }
    };
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Die Matrix
// ═════════════════════════════════════════════════════════════════════════════════════

// ── Deck: Wandlerkern am echten Callback ──────────────────────────────────────

rate_fall!(rate_01_deck_44100_zu_44100, Weg::Deck, 44_100, 44_100);
rate_fall!(rate_01_deck_44100_zu_48000, Weg::Deck, 44_100, 48_000);
rate_fall!(rate_01_deck_44100_zu_96000, Weg::Deck, 44_100, 96_000);
rate_fall!(rate_01_deck_48000_zu_44100, Weg::Deck, 48_000, 44_100);
rate_fall!(rate_01_deck_48000_zu_48000, Weg::Deck, 48_000, 48_000);
rate_fall!(rate_01_deck_48000_zu_96000, Weg::Deck, 48_000, 96_000);
rate_fall!(rate_01_deck_96000_zu_44100, Weg::Deck, 96_000, 44_100);
rate_fall!(rate_01_deck_96000_zu_48000, Weg::Deck, 96_000, 48_000);
rate_fall!(rate_01_deck_96000_zu_96000, Weg::Deck, 96_000, 96_000);

rate_fall!(rate_01_deck_88200_zu_44100, Weg::Deck, 88_200, 44_100);
rate_fall!(rate_01_deck_88200_zu_48000, Weg::Deck, 88_200, 48_000);
rate_fall!(rate_01_deck_192000_zu_44100, Weg::Deck, 192_000, 44_100);
rate_fall!(rate_01_deck_192000_zu_48000, Weg::Deck, 192_000, 48_000);

/// Welchen Weg das Deck nimmt: ungedehnt (44,1 → 48 kHz) rechnet es über den Kern, gedehnt (96 → 48, 88,2 →
/// 48, 192 → 48 und 96 → 44,1 kHz) aus der Bank, bei gleicher Rate gar nicht (Durchreichen). Der Beleg, dass
/// die Fälle oben die Bank messen und nicht den Gather-Pfad — und, mit der Kontrolle des Zählers (er sieht beide
/// Wege), dass der Weg nicht aus Versehen der falsche ist.
#[test]
fn deck_gedehnt_rechnet_aus_der_bank_ungedehnt_aus_dem_kern() {
    for (rs, rt, kern, bank) in [
        (44_100u32, 48_000u32, true, false),
        (96_000, 48_000, false, true),
        (88_200, 48_000, false, true),
        (192_000, 48_000, false, true),
        (96_000, 44_100, false, true),
        (48_000, 48_000, false, false),
    ] {
        let (_, k, b) = deck_links(rs, rt, 1_000.0);
        assert_eq!(k > 0, kern, "{rs} → {rt} Hz: Kernrufe {k}");
        assert_eq!(b > 0, bank, "{rs} → {rt} Hz: Bankrufe {b}");
    }
}

// ── Schnittspieler: Wandlerkern, Echtzeitstufe
// ───────────────────────────────────────────

rate_fall!(rate_01_spieler_44100_zu_44100, Weg::Spieler, 44_100, 44_100);
rate_fall!(rate_01_spieler_44100_zu_48000, Weg::Spieler, 44_100, 48_000);
rate_fall!(rate_01_spieler_44100_zu_96000, Weg::Spieler, 44_100, 96_000);
rate_fall!(rate_01_spieler_48000_zu_44100, Weg::Spieler, 48_000, 44_100);
rate_fall!(rate_01_spieler_48000_zu_48000, Weg::Spieler, 48_000, 48_000);
rate_fall!(rate_01_spieler_48000_zu_96000, Weg::Spieler, 48_000, 96_000);
rate_fall!(rate_01_spieler_96000_zu_44100, Weg::Spieler, 96_000, 44_100);
rate_fall!(rate_01_spieler_96000_zu_48000, Weg::Spieler, 96_000, 48_000);
rate_fall!(rate_01_spieler_96000_zu_96000, Weg::Spieler, 96_000, 96_000);

// ── Export: Quelle → Exportrate in einem Schritt (Wandlerkern, Offlinestufe) ────────

rate_fall!(rate_01_export_44100_zu_44100, Weg::Export, 44_100, 44_100);
rate_fall!(rate_01_export_44100_zu_48000, Weg::Export, 44_100, 48_000);
rate_fall!(rate_01_export_44100_zu_96000, Weg::Export, 44_100, 96_000);
rate_fall!(rate_01_export_48000_zu_44100, Weg::Export, 48_000, 44_100);
rate_fall!(rate_01_export_48000_zu_48000, Weg::Export, 48_000, 48_000);
rate_fall!(rate_01_export_48000_zu_96000, Weg::Export, 48_000, 96_000);
rate_fall!(rate_01_export_96000_zu_44100, Weg::Export, 96_000, 44_100);
rate_fall!(rate_01_export_96000_zu_48000, Weg::Export, 96_000, 48_000);
rate_fall!(rate_01_export_96000_zu_96000, Weg::Export, 96_000, 96_000);

// ── `wandle_rate` allein: 48 kHz → Zielrate ─────────────────────────────────────────

rate_fall!(rate_01_wandle_48000_zu_44100, Weg::Wandle, 48_000, 44_100);
rate_fall!(rate_01_wandle_48000_zu_48000, Weg::Wandle, 48_000, 48_000);
rate_fall!(rate_01_wandle_48000_zu_96000, Weg::Wandle, 48_000, 96_000);

// ── Sequenzer-Clip: `clip_fuer_geraet` im Steuerpfad, dann das Lesen auf dem Gitter

rate_fall!(rate_01_seqclip_44100_zu_44100, Weg::SeqClip, 44_100, 44_100);
rate_fall!(rate_01_seqclip_44100_zu_48000, Weg::SeqClip, 44_100, 48_000);
rate_fall!(rate_01_seqclip_44100_zu_96000, Weg::SeqClip, 44_100, 96_000);
rate_fall!(rate_01_seqclip_48000_zu_44100, Weg::SeqClip, 48_000, 44_100);
rate_fall!(rate_01_seqclip_48000_zu_48000, Weg::SeqClip, 48_000, 48_000);
rate_fall!(rate_01_seqclip_48000_zu_96000, Weg::SeqClip, 48_000, 96_000);
rate_fall!(rate_01_seqclip_96000_zu_44100, Weg::SeqClip, 96_000, 44_100);
rate_fall!(rate_01_seqclip_96000_zu_48000, Weg::SeqClip, 96_000, 48_000);
rate_fall!(rate_01_seqclip_96000_zu_96000, Weg::SeqClip, 96_000, 96_000);

/// Die Kontrolle des Sequenzer-Clips: derselbe Clip ohne die Wandlung fällt an diesem Messaufbau —
/// bei 44,1 → 48 kHz im Pegel und im Fremdton bei 18 kHz, bei 96 → 48 kHz im Spiegel des 30-kHz-Tons (Er
/// faltet ohne Tiefpass nach 18 kHz ins Nutzband; die Töne bis 18 kHz selbst gehen bei dieser ganzzahligen
/// Dezimation heil durch). Ohne sie bewiese ein grüner `seqclip` nur, dass der Aufbau nichts misst.
#[test]
fn gegenprobe_der_matrix_der_sequenzer_clip_ohne_wandlung_wird_rot() {
    bewerte(&miss(Weg::SeqClipLinear, 44_100, 48_000))
        .erwarte_gefallen(&["pegelfehler_18khz_db", "alias_18khz_dbfs"]);
    bewerte(&miss(Weg::SeqClipLinear, 96_000, 48_000))
        .erwarte_gefallen(&["rate_02_staerkster_ton_im_nutzband_dbfs"]);
}

/// Kontrolle der Kontrolle: Bei gleicher Rate ist der lineare Weg bitgleich der Wandlung (beide
/// lesen das Original auf dem Gitter) — die Kontrolle wird nur dort rot, wo die Raten verschieden sind.
#[test]
fn kontrolle_der_sequenzer_clip_bei_gleicher_rate_ist_mit_und_ohne_wandlung_bitgleich() {
    for rate in RATEN {
        for hz in [1_000.0, 15_000.0] {
            let mit = seq_clip_links(Weg::SeqClip, rate, rate, hz);
            let ohne = seq_clip_links(Weg::SeqClipLinear, rate, rate, hz);
            assert_eq!(mit.len(), ohne.len());
            assert!(
                mit.iter()
                    .zip(&ohne)
                    .all(|(a, b)| a.to_bits() == b.to_bits()),
                "{rate} Hz, {hz} Hz: gleiche Rate muss durchreichen"
            );
            assert!(mit.iter().any(|x| x.abs() > 0.1), "es klingt nichts");
        }
    }
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Der Wandlerkern: dieselbe Matrix
// ═════════════════════════════════════════════════════════════════════════════════════

/// Die ganze Matrix (3 × 3 Ratenpaare) für einen Weg des Wandlerkerns, alle roten Paare auf
/// einmal. Die Paare mit gleicher Rate sind für die festen Wege bitgleiches Durchreichen.
fn wandler_matrix(weg: Weg) {
    let mut gefallen = Vec::new();
    for rs in RATEN {
        for rt in RATEN {
            if weg == Weg::WandlerVariabel && rs == rt {
                continue;
            }
            bewerte(&miss(weg, rs, rt)).sammle(&mut gefallen);
        }
    }
    melde_gefallene(&gefallen);
}

/// Fest, Echtzeitstufe (die Stufe des Decks, des Schnittspielers und der Vorschau): alle neun
/// Ratenpaare gegen den Testvertrag v1.
#[test]
fn rate_01_wandler_echtzeit_alle_paare() {
    wandler_matrix(Weg::WandlerEchtzeit);
}

/// Fest, Offlinestufe (der Export): dieselbe Matrix mit der Stufe von 122 dB Sperrdämpfung.
#[test]
fn rate_01_wandler_offline_alle_paare() {
    wandler_matrix(Weg::WandlerOffline);
}

/// Variabel mit dem exakten Schritt (Tabelle und Zeilen-Interpolation, volle Dehnung): dieselbe
/// Matrix an dem Weg, den das Deck mit Pitch nimmt. Er hält denselben Vertrag wie die feste Bank.
#[test]
fn rate_01_wandler_variabel_alle_paare() {
    wandler_matrix(Weg::WandlerVariabel);
}

/// Die Kontrolle der Matrix: Dasselbe Messgerät, an einem Weg mit bekanntem Mangel, wird rot.
/// Ohne sie bewiese ein grüner Weg nichts.
#[test]
fn gegenprobe_der_matrix_der_alte_weg_wird_rot() {
    let p = miss(Weg::LinearAlt, 48_000, 44_100);
    let e = bewerte(&p);
    e.erwarte_gefallen(&["pegelfehler_18khz_db", "alias_18khz_dbfs"]);
}

// ── Die 20-kHz-Regel des Decks ──────────────────────────────────────────────────────
//
// Das Qualitätsziel des Decks: kein Faltprodukt unter 20 kHz über −90 dBFS, am Ausgang gemessen. Ein
// Quellanteil bei `φ` Zyklen je Eingangsframe landet im Ausgang bei `Rate · φ · schritt` und faltet nach
// `Rate · (1 − φ · schritt)`; das tiefste Produkt hat `φ = 0,5` und liegt bei `Rate · (1 − schritt/2)`.

/// Ein Ton von 0 dBFS bei `hz` durch einen variablen Wandler mit `schritt` Eingangsframes je
/// Ausgabeframe auf einem Gerät mit `rate`; zurück.
fn hoerband_pegel(rate: u32, schritt: f64, hoerband_hz: f64, hz: f64) -> (f64, f64, bool) {
    let sekunden = 1.5 * schritt.max(1.0) + 0.5;
    let q = q04_ton(rate, (f64::from(rate) * sekunden) as usize, hz, 0.0);
    let mut w = Wandler::variabel(kern(Stufe::Echtzeit), 2, rate, schritt, 4.0, hoerband_hz);
    let gedehnt = w.gedehnt();
    let mut aus = vec![0.0f32; 2 * (q.frames() + 64)];
    let (_, e1) = w.verarbeite(&q.pcm, &mut aus);
    let e2 = w.abschliessen(&mut aus[2 * e1..]);
    let links = kanal_aus(&aus[..2 * (e1 + e2)], 2, 0);
    let spek = spektrum(&links[fenster(rate)], f64::from(rate), FFT_N);
    let bin_hz = spek.bin_hz();
    let (amp, bei) = spek
        .amplitude
        .iter()
        .enumerate()
        .skip(1)
        .take_while(|(k, _)| *k as f64 * bin_hz <= DECK_HOERBAND_HZ)
        .fold((0.0, 0.0), |beste, (k, &x)| {
            if x > beste.0 {
                (x, k as f64 * bin_hz)
            } else {
                beste
            }
        });
    (dbfs(amp), bei, gedehnt)
}

/// Die Prüftöne für einen Schritt: erst die, deren Faltprodukt bei 19,9 / 19 / 17 / 12 / 6 kHz
/// landen würde (der gefährlichste Fall ist der knapp unter 20 kHz), dann Töne nahe Nyquist, die im Ausgang
/// falten. Nur Töne, die die Quelle tragen kann (`φ ≤ 0,499`), und nur solche, die tatsächlich falten
/// (`φ · schritt > 0,5`) — ein Ton, der unter dem Ausgangs-Nyquist liegt, ist Signal, kein Faltprodukt.
fn probetoene(rate: u32, schritt: f64) -> Vec<f64> {
    let r = f64::from(rate);
    let mut toene = Vec::new();
    for alias in [19_900.0, 19_000.0, 17_000.0, 12_000.0, 6_000.0] {
        let phi = (1.0 - alias / r) / schritt;
        if phi <= 0.499 {
            toene.push(phi * r);
        }
    }
    for phi in [0.45, 0.47, 0.49, 0.499] {
        if phi * schritt > 0.5 {
            toene.push(phi * r);
        }
    }
    toene
}

/// Das Qualitätsziel des Decks, knapp unter und knapp über der Schwelle (und weit darüber): kein
/// Faltprodukt unter 20 kHz über −90 dBFS — bei 48 und bei 44,1 kHz. Knapp unter der Schwelle rechnet der
/// Wandler ungedehnt (für Tempo bis +16,7 % bzw. +9,3 % der billige Zeilenpfad), knapp darüber gedehnt,
/// und die Dehnung beginnt stetig (Skala knapp unter 1). Gemessen mit Vollaussteuerungstönen.
#[test]
fn deck_20_khz_regel_an_der_schwelle_und_darueber() {
    let mut gefallen = Vec::new();
    for rate in [48_000u32, 44_100] {
        let s = schwelle(rate, HOERBAND_HZ);
        for schritt in [0.99 * s, 1.01 * s, 1.3, 1.6, 2.0, 3.0] {
            let gedehnt_soll = schritt > s;
            let toene = probetoene(rate, schritt);
            let mut e = Ergebnis::neu(
                "RATE-DECK",
                &format!("hoerband_{rate}_schritt_{schritt:.4}"),
                &format!("RATE-WANDLER-VARIABEL-{rate}"),
            )
            .baustein("RATE");
            e.lauf(rate, 2, 1, "variabel", FFT_N, &[]);
            let mut schlechtester = f64::NEG_INFINITY;
            for &hz in &toene {
                let (pegel, bei, gedehnt) = hoerband_pegel(rate, schritt, HOERBAND_HZ, hz);
                e.pruefe_wahr(
                    &format!("gedehnt_bei_{hz:.0}hz_gegen_schwelle_{s:.4}"),
                    gedehnt == gedehnt_soll,
                    &format!("Schritt {schritt:.4}: gedehnt {gedehnt}, erwartet {gedehnt_soll}"),
                );
                e.pruefe_max(
                    &format!("hoerband_staerkster_ton_{hz:.0}hz_dbfs"),
                    pegel,
                    DECK_FALTPRODUKT_DBFS,
                    "dBFS",
                );
                e.protokoll(&format!("hoerband_{hz:.0}hz_liegt_bei_hz"), bei, "Hz");
                schlechtester = schlechtester.max(pegel);
            }
            e.pruefe_wahr(
                "es_gab_probetoene_oder_der_schritt_ist_unter_der_schwelle",
                !toene.is_empty() || schritt <= s,
                &format!("{} Töne", toene.len()),
            );
            e.protokoll("hoerband_schlechtester_dbfs", schlechtester, "dBFS");
            e.sammle(&mut gefallen);
        }
    }
    melde_gefallene(&gefallen);
}

/// Die Kontrolle der 20-kHz-Regel: Ohne die Dehnung (Hörbandgrenze 0 Hz, also Schwelle 2,0) liegt das
/// Faltprodukt eines Tons dicht unter 20 kHz hörbar im Band — das Messgerät sieht es. Knapp über der
/// Schwelle und weiter oben, bei 48 und 44,1 kHz; der Pegel steht deutlich über −90 dBFS (gemessen: um −70
/// dBFS).
#[test]
fn gegenprobe_der_20_khz_regel_ohne_dehnung_wird_das_faltprodukt_sichtbar() {
    for rate in [48_000u32, 44_100] {
        let s = schwelle(rate, HOERBAND_HZ);
        for schritt in [1.01 * s, 1.3, 1.6] {
            // Der Ton, dessen Faltprodukt bei 19,9 kHz landet.
            let phi = (1.0 - 19_900.0 / f64::from(rate)) / schritt;
            assert!(
                phi <= 0.499,
                "Messfehler: kein Quellton für {rate} / {schritt}"
            );
            let (ohne, bei, gedehnt) = hoerband_pegel(rate, schritt, 0.0, phi * f64::from(rate));
            assert!(!gedehnt, "die Kontrolle darf nicht dehnen");
            assert!(
                ohne > -80.0,
                "{rate} Hz, Schritt {schritt:.4}: ohne Dehnung nur {ohne:.1} dBFS bei {bei:.0} Hz — \
                 das Maß sähe das Faltprodukt nicht"
            );
            // Und mit der Regel verschwindet es.
            let (mit, _, gedehnt) =
                hoerband_pegel(rate, schritt, HOERBAND_HZ, phi * f64::from(rate));
            assert!(gedehnt);
            assert!(
                mit < DECK_FALTPRODUKT_DBFS,
                "{rate} Hz, Schritt {schritt:.4}: mit Dehnung noch {mit:.1} dBFS"
            );
        }
    }
}

/// Struktur: Der Abspielkopf des Schnitts und der Export wandeln mit derselben Rechnung — im
/// Fenster Bit für Bit gleich. Eine Änderung muss beide zugleich treffen, sonst klängen
/// Vorschau und Datei auseinander.
#[test]
fn struktur_schnittspieler_und_export_wandeln_bitgleich() {
    for (rs, hz) in [(44_100u32, 1_000.0), (44_100, 15_000.0), (96_000, 10_000.0)] {
        let spieler = spieler_links(rs, PROJEKT_RATE, hz);
        let (export, _) = export_links(rs, PROJEKT_RATE, hz);
        let w = fenster(PROJEKT_RATE);
        let abweichend = spieler[w.clone()]
            .iter()
            .zip(&export[w])
            .position(|(a, b)| a.to_bits() != b.to_bits());
        assert_eq!(
            abweichend, None,
            "{rs} Hz, {hz} Hz: Spieler und Export wandeln nicht mehr dasselbe"
        );
    }
}

/// Der Lesekopf hält einen Ring, der mit den Frames wandert; sein Ergebnis hängt nie davon ab, wo
/// ein Block endet.
#[test]
fn deck_blockweise_wie_am_stueck_bei_jeder_blockgroesse() {
    for (rs, rt) in [
        (44_100u32, 48_000u32),
        (96_000, 48_000),
        (48_000, 96_000),
        (48_000, 48_000),
    ] {
        let q = quelle_ton(rs, 1_000.0);
        let frames = (f64::from(rt) * 1.2).ceil() as usize;
        let lauf_mit = |block: usize| -> Vec<f32> {
            let mut setup = vec![kanaele_setzen(1)];
            setup.extend(deck_spielt(0, &q));
            let mut s = Sitzung::neu(Aufbau::stereo(rt));
            s.befehle_anwenden(setup);
            let plan = Blockplan::fest(block);
            let a = s.lauf(Lauf {
                frames,
                aktive_kanaele: 1,
                blockplan: &plan,
                eingriffe: Vec::new(),
            });
            verschachtelt(a.rekorder.kanal(Abgriffstelle::VorKanalfx, 0))
        };
        let am_stueck = lauf_mit(4_800);
        assert!(
            am_stueck.iter().any(|x| x.abs() > 0.1),
            "{rs} → {rt}: Es klingt nichts, der Vergleich bewiese nichts"
        );
        for block in [128usize, 480, 1_024] {
            let blockweise = lauf_mit(block);
            assert_eq!(
                blockweise.len(),
                am_stueck.len(),
                "{rs} → {rt}, Block {block}"
            );
            let abweichend = blockweise
                .iter()
                .zip(&am_stueck)
                .position(|(a, b)| a.to_bits() != b.to_bits());
            assert_eq!(
                abweichend, None,
                "{rs} → {rt}: Block {block} ist nicht Bit für Bit der große Block"
            );
        }
    }
}

/// `--ignored --nocapture`; eine Zeile je Weg und Ratenpaar.
#[test]
#[ignore = "Nur messen: druckt die Matrix, mit --ignored --nocapture"]
fn messlauf_ratenmatrix_vorher() {
    let mut zeilen = Vec::new();
    for weg in [
        Weg::Deck,
        Weg::Spieler,
        Weg::Export,
        Weg::Wandle,
        Weg::SeqClipLinear,
        Weg::SeqClip,
    ] {
        for rs in RATEN {
            if weg == Weg::Wandle && rs != PROJEKT_RATE {
                continue;
            }
            for rt in RATEN {
                let p = miss(weg, rs, rt);
                let pegel = p
                    .toene
                    .iter()
                    .max_by(|a, b| a.pegel_db.abs().total_cmp(&b.pegel_db.abs()))
                    .expect("Töne");
                let alias = p
                    .toene
                    .iter()
                    .max_by(|a, b| a.fremd_dbfs.total_cmp(&b.fremd_dbfs))
                    .expect("Töne");
                let zeit = p
                    .toene
                    .iter()
                    .find(|t| t.hz == ZEIT_TON_HZ)
                    .map_or(f64::NAN, |t| t.zeit_frames);
                let laenge = p
                    .laenge
                    .map_or("-".to_string(), |(i, s)| format!("{i}/{s}"));
                let spiegel = p.spiegel.map_or("-".to_string(), |(db, hz)| {
                    format!("{db:+.1} dBFS bei {hz:.0} Hz")
                });
                zeilen.push(format!(
                    "{:<14} {:>6} -> {:>6} | Pegel {:+6.2} dB bei {:>5.0} Hz | Alias {:+7.1} dBFS bei {:>6.0} Hz | Zeit {:+5.2} Fr | Laenge {} | Ratenprobe {}",
                    p.weg.name(),
                    quellrate(p.weg, p.rs),
                    p.rt,
                    pegel.pegel_db,
                    pegel.hz,
                    alias.fremd_dbfs,
                    alias.fremd_hz,
                    zeit,
                    laenge,
                    spiegel
                ));
            }
        }
    }
    println!("Ratenmatrix, die verdrahteten Wege:\n{}", zeilen.join("\n"));
}

#[test]
#[ignore = "legt Float32-Dateien ab und liest sie ueber Export, Decoder und Deck zurueck; allein laufen lassen"]
fn rate_01_02_original_artefakte_und_export_deck_reimport() {
    use super::export::schreibe_quelle;
    use super::fixtures::{Klick, q02, q04_sweep};
    use crate::commands::AudioBefehl;
    use crate::decode::GeteilterTrack;
    use serde_json::json;
    use std::path::Path;

    fn deck_pcm(track: GeteilterTrack, rate: u32) -> Vec<f32> {
        let d = super::sitzung::deck(0);
        let mut s = Sitzung::neu(Aufbau::stereo(rate));
        s.befehle_anwenden(vec![
            kanaele_setzen(1),
            AudioBefehl::DeckLade(d, track),
            AudioBefehl::DeckGainDb(d, 0.0),
            AudioBefehl::DeckPlay(d),
        ]);
        let plan = Blockplan::fest(480);
        let a = s.lauf(Lauf {
            frames: 2 * rate as usize,
            aktive_kanaele: 1,
            blockplan: &plan,
            eingriffe: Vec::new(),
        });
        verschachtelt(a.rekorder.kanal(Abgriffstelle::VorKanalfx, 0))
    }

    fn auftrag(pfad: PathBuf, rate: u32) -> Auftrag {
        Auftrag {
            tempo: 120.0,
            abtastrate: rate,
            clips: vec![Clip {
                pfad,
                start_takt: 0.0,
                laenge_takte: 1.0,
                quelle_start_s: 0.0,
                gain: 1.0,
                spur: 0,
                einblend_takte: 0.0,
                ausblend_takte: 0.0,
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung: 1.0,
                lokaler_warp: None,
            }],
            spuren: Vec::new(),
            master_db: 0.0,
        }
    }

    fn spieler_pcm(q: &Fixture, rate: u32) -> Vec<f32> {
        let a = auftrag(PathBuf::from("fixture.wav"), rate);
        let liste = baue(&a).expect("original Schnittspieler list");
        let quellen: Vec<Quelle> = liste
            .clips
            .iter()
            .map(|c| Quelle::binde(c, q.track(), rate))
            .collect();
        let mut ketten = Ketten::neu(&liste.ketten, liste.abtastrate, 0);
        let mut pcm = vec![0.0; liste.frames * 2];
        rendere_fenster(&liste, &quellen, 0, &mut pcm, &mut ketten);
        pcm
    }

    fn export_track(
        source: &Path,
        projekt: u32,
        ziel: u32,
        ordner: &Path,
    ) -> (PathBuf, GeteilterTrack) {
        let a = auftrag(source.to_path_buf(), projekt);
        let _guard = crate::schnitt::export_ordner_umlenken(ordner.to_path_buf());
        let w = crate::schnitt::Exportwunsch {
            wav_info: false,
            ordner_je_export: false,
            familie: false,
            name: "nachher",
            format: crate::schnitt::Format::Wav,
            bereich: None,
            stems: false,
            stem_spuren: None,
            cue_sheet: false,
            marken: &[],
            zielrate: Some(ziel),
            bitformat: crate::schnitt::Bitformat::Float32,
            dither: crate::schnitt::Dither::Aus,
            dither_seed: 0,
            namensvorlage: None,
            fahne: false,
            mastermix: None,
        };
        let d = crate::schnitt::exportiere_mit_abbruch(&a, &w, &mut || false, &mut |_| {})
            .expect("der Export selbst");
        assert_eq!(d.len(), 1);
        let t = crate::decode::lade(&d[0].pfad).expect("die exportierte Datei laesst sich laden");
        assert_eq!(t.abtastrate(), ziel);
        assert_eq!(t.frames(), 2 * ziel as usize);
        (d[0].pfad.clone(), Arc::new(t))
    }

    fn track_pcm(t: &GeteilterTrack) -> Vec<f32> {
        (0..t.frames())
            .flat_map(|i| {
                let (l, r) = t.frame(i);
                [l, r]
            })
            .collect()
    }

    fn datei(
        root: &Path,
        pfad: &Path,
        rate: u32,
        pcm: &[f32],
        quelle: &Fixture,
        rolle: &str,
    ) -> serde_json::Value {
        assert_eq!(pcm.len(), 4 * rate as usize);
        assert!(pcm.iter().all(|x| x.is_finite()));
        let q = Fixture {
            id: quelle.id,
            name: rolle.into(),
            rate,
            pcm: pcm.to_vec(),
            seed: None,
        };
        json!({ "path": pfad.strip_prefix(root).expect("Pfad im Zielordner"),
            "rate": rate, "channels": 2, "frames": pcm.len()/2, "format": "Float32",
            "pcmFNV": q.hash_hex(), "sourceFNV": quelle.hash_hex(),
            "sourceRate": quelle.rate, "sourceFrames": quelle.frames(), "role": rolle })
    }

    fn speichere(
        root: &Path,
        name: &str,
        rate: u32,
        pcm: &[f32],
        quelle: &Fixture,
        rolle: &str,
    ) -> serde_json::Value {
        let pfad = root.join(name);
        assert!(!pfad.exists(), "eine Datei wird nie ersetzt");
        schreibe_quelle(
            &pfad,
            &Fixture {
                id: quelle.id,
                name: rolle.into(),
                rate,
                pcm: pcm.to_vec(),
                seed: None,
            },
        );
        datei(root, &pfad, rate, pcm, quelle, rolle)
    }

    fn pruefe_impuls(pcm: &[f32], referenz: &[f32], rs: u32, rt: u32, q: &Fixture, weg: &str) {
        let mitte = 3 * rt as usize / 2;
        let w = mitte - FFT_N / 2..mitte + FFT_N / 2;
        let mut e = Ergebnis::neu(
            "Ratenprobe",
            &format!("impuls-{weg}-{rs}-{rt}"),
            "RATE-original-impulse",
        );
        e.lauf(rt, 2, 1, weg, FFT_N, &[]);
        e.quelle(&q.name, &q.hash_hex());
        for kanal in 0..2 {
            let a = kanal_aus(pcm, 2, kanal);
            let r = kanal_aus(referenz, 2, kanal);
            let a = &a[w.clone()];
            let r = &r[w.clone()];
            let sa = spektrum(a, f64::from(rt), FFT_N);
            let sr = spektrum(r, f64::from(rt), FFT_N);
            let band = RATE_NUTZBAND_ANTEIL * f64::from(rs.min(rt)) / 2.0;
            let mut max_db = 0.0f64;
            for (k, (&x, &y)) in sa.amplitude.iter().zip(&sr.amplitude).enumerate() {
                let hz = k as f64 * sa.bin_hz();
                if hz >= 20.0 && hz <= band {
                    assert!(
                        x > 0.0 && y > 0.0 && x.is_finite() && y.is_finite(),
                        "non-vacuous impulse transfer"
                    );
                    max_db = max_db.max((20.0 * (x / y).log10()).abs());
                }
            }
            e.pruefe_max(
                &format!("impuls_gain_kanal{kanal}_db"),
                max_db,
                RATE_PEGELFEHLER_DB,
                "dB",
            );
            // Dieselbe Phasenkonvention bei 1 kHz und dieselbe Grenze von einem Zielframe wie
            // in der Tonmatrix.
            let phase = |x: &[f32]| {
                let (mut re, mut im) = (0.0, 0.0);
                for (n, &v) in x.iter().enumerate() {
                    let t = TAU * ZEIT_TON_HZ * n as f64 / f64::from(rt);
                    re += f64::from(v) * t.cos();
                    im -= f64::from(v) * t.sin();
                }
                assert!(re.is_finite() && im.is_finite() && re.hypot(im) > 0.0);
                im.atan2(re)
            };
            let frames =
                (-gefaltet(phase(a) - phase(r)) / (TAU * ZEIT_TON_HZ / f64::from(rt))).abs();
            e.pruefe_max(
                &format!("impuls_zeit_kanal{kanal}_frames"),
                frames,
                RATE_ZEITFEHLER_FRAMES,
                "Frames",
            );
        }
        e.erwarte_bestanden();
    }

    fn tonwerte(links: &[f32], soll: &[f32], rt: u32, hz: f64) -> Ton {
        let w = fenster(rt);
        let (amp, phase) = sinus_fit(&links[w.clone()], hz, f64::from(rt));
        let (amp_soll, phase_soll) = sinus_fit(&soll[w.clone()], hz, f64::from(rt));
        let sp = spektrum(&links[w], f64::from(rt), FFT_N);
        let (fremd, fremd_hz) = sp.groesster_fremdton(&[hz], TON_HALBBREITE);
        Ton {
            hz,
            pegel_db: 20.0 * (amp / amp_soll).log10(),
            zeit_frames: -gefaltet(phase - phase_soll) / (TAU * hz / f64::from(rt)),
            fremd_dbfs: dbfs(fremd),
            fremd_hz,
        }
    }

    fn aliaswert(links: &[f32], rt: u32) -> Option<(f64, f64)> {
        let sp = spektrum(&links[fenster(rt)], f64::from(rt), FFT_N);
        let limit = RATE_NUTZBAND_ANTEIL * f64::from(rt) / 2.0;
        sp.amplitude
            .iter()
            .enumerate()
            .skip(1)
            .take_while(|(i, _)| *i as f64 * sp.bin_hz() <= limit)
            .map(|(i, &x)| (dbfs(x), i as f64 * sp.bin_hz()))
            .max_by(|a, b| a.0.total_cmp(&b.0))
    }

    let root = PathBuf::from(
        std::env::var_os("HADES_PROBE_RATE_ARTEFAKTE").expect("es fehlt ein neuer Zielordner"),
    );
    assert!(
        root.is_absolute() && !root.exists(),
        "der Zielordner braucht einen ganzen Pfad und darf noch nicht da sein"
    );
    std::fs::create_dir(&root).expect("Zielordner anlegen");
    let mut files = Vec::new();
    let mut pairs = Vec::new();
    let mut reimports = Vec::new();
    for rs in RATEN {
        // Eine Stereoquelle von zwei Sekunden: in der ersten der ganze Sweep von 20 Hz bis 20 kHz,
        // dann Stille, dann bei 1,5 s der asymmetrische Impuls Q02.
        let mut q = q04_sweep(rs, rs as usize, 20.0, 20_000.0, TON_DBFS);
        q.pcm.resize(4 * rs as usize, 0.0);
        let impuls = q02(
            rs,
            2 * rs as usize,
            &[Klick {
                frame: 3 * rs as usize / 2,
                links: 10f32.powf(TON_DBFS as f32 / 20.0),
                rechts: -0.25,
            }],
        );
        for (x, y) in q.pcm.iter_mut().zip(&impuls.pcm) {
            *x += *y;
        }
        q.name = format!("Q04 first second sweep20..20k; Q02 impulse1.5s; source{rs}");
        let source = root.join(format!("quelle-{rs}.wav"));
        files.push(speichere(
            &root,
            &format!("quelle-{rs}.wav"),
            rs,
            &q.pcm,
            &q,
            "source",
        ));
        for rt in RATEN {
            // An impulse area changes by target/source rate. This exact target-grid
            // reference cancels that deterministic area, not a measured gain error.
            let faktor = rt as f32 / rs as f32;
            let ideal = q02(
                rt,
                2 * rt as usize,
                &[Klick {
                    frame: 3 * rt as usize / 2,
                    links: impuls.pcm[3 * rs as usize] * faktor,
                    rechts: -0.25 * faktor,
                }],
            );
            let deck_ideal = deck_pcm(ideal.track(), rt);
            let vor = wandle_rate_linear_alt(&q.pcm, rs, rt);
            let vorher_name = format!("{rs}-{rt}-vorher-lineare-testreferenz.wav");
            files.push(speichere(
                &root,
                &vorher_name,
                rt,
                &vor,
                &q,
                "historical-linear-test-reference-not-old-Deck-binary",
            ));
            for (weg, pcm) in [
                ("deck", deck_pcm(q.track(), rt)),
                ("spieler", spieler_pcm(&q, rt)),
            ] {
                pruefe_impuls(
                    &pcm,
                    if weg == "deck" {
                        &deck_ideal
                    } else {
                        &ideal.pcm
                    },
                    rs,
                    rt,
                    &q,
                    weg,
                );
                let name = format!("{rs}-{rt}-{weg}-nachher.wav");
                files.push(speichere(&root, &name, rt, &pcm, &q, weg));
                let diff: Vec<f32> = pcm.iter().zip(&vor).map(|(a, b)| a - b).collect();
                let mut row = speichere(
                    &root,
                    &format!("{rs}-{rt}-{weg}-differenz.wav"),
                    rt,
                    &diff,
                    &q,
                    "after-minus-historical-linear-reference",
                );
                row["differenceOf"] = json!([name, vorher_name]);
                files.push(row);
            }
            let mut referenz: Option<Vec<f32>> = None;
            let mut referenz_path = None;
            for projekt in RATEN {
                let ordner = root.join(format!("export-{rs}-{projekt}-{rt}"));
                let (pfad, t) = export_track(&source, projekt, rt, &ordner);
                let pcm = track_pcm(&t);
                if let Some(ref r) = referenz {
                    assert_eq!(pcm.len(), r.len());
                    assert!(
                        pcm.iter().zip(r).all(|(a, b)| a.to_bits() == b.to_bits()),
                        "project rate caused hidden intermediate conversion: {rs}/{projekt}/{rt}"
                    );
                } else {
                    referenz = Some(pcm.clone());
                    referenz_path = Some(pfad.strip_prefix(&root).unwrap().to_path_buf());
                }
                let mut row = datei(&root, &pfad, rt, &pcm, &q, "production-export-decode");
                row["projectRate"] = json!(projekt);
                files.push(row);
            }
            let pcm = referenz.expect("drei Exporte");
            pruefe_impuls(&pcm, &ideal.pcm, rs, rt, &q, "export");
            let diff: Vec<f32> = pcm.iter().zip(&vor).map(|(a, b)| a - b).collect();
            let mut row = speichere(
                &root,
                &format!("{rs}-{rt}-export-differenz.wav"),
                rt,
                &diff,
                &q,
                "after-minus-historical-linear-reference",
            );
            row["differenceOf"] =
                json!([referenz_path.expect("Pfad des ersten Exports"), vorher_name]);
            files.push(row);
            pairs.push(
                json!({"sourceRate":rs,"renderRate":rt,"projectInputs":RATEN,
                "actualAPIExports":3,"projectPCMIdentical":true}),
            );
        }
    }
    // Dieselben Grenzen für Tonfit und Spektrum, hier über den ganzen Weg Datei → Decoder →
    // Deck.
    for rt in [44_100, 48_000] {
        let rs = 96_000;
        let mut toene = Vec::new();
        let mut spiegel = None;
        let mut vor_toene = Vec::new();
        let mut vor_spiegel = None;
        let mut laenge = None;
        for hz in TOENE_HZ.into_iter().chain([OOB_HZ]) {
            let q = quelle_ton(rs, hz);
            let source_name = format!("reimport-source-{rt}-{hz}.wav");
            files.push(speichere(
                &root,
                &source_name,
                rs,
                &q.pcm,
                &q,
                "rate-source",
            ));
            let (pfad, t) = export_track(
                &root.join(&source_name),
                PROJEKT_RATE,
                rt,
                &root.join(format!("reimport-export-{rt}-{hz}")),
            );
            let pcm = track_pcm(&t);
            if hz == ZEIT_TON_HZ {
                laenge = Some((t.frames(), (QUELL_S * f64::from(rt)).round() as usize));
            }
            files.push(datei(
                &root,
                &pfad,
                rt,
                &pcm,
                &q,
                "rate-actual-export-decode",
            ));
            let vor_links = kanal_aus(&pcm, 2, 0);
            if hz == OOB_HZ {
                vor_spiegel = aliaswert(&vor_links, rt);
            } else {
                vor_toene.push(tonwerte(&vor_links, &referenz_links(rt, hz), rt, hz));
            }
            let deck = deck_pcm(t, rt);
            let name = format!("reimport-deck-{rt}-{hz}.wav");
            files.push(speichere(
                &root,
                &name,
                rt,
                &deck,
                &q,
                "rate-actual-export-decode-deck",
            ));
            let links = kanal_aus(&deck, 2, 0);
            if hz == OOB_HZ {
                spiegel = aliaswert(&links, rt);
            } else {
                toene.push(tonwerte(&links, &deck_links(rt, rt, hz).0, rt, hz));
            }
            reimports.push(
                json!({"sourceRate":rs,"projectRate":PROJEKT_RATE,"exportRate":rt,
                "deckRate":rt,"toneHz":hz,"actualExportDecodeDeck":true}),
            );
        }
        bewerte(&Paar {
            weg: Weg::Export,
            rs,
            rt,
            toene: vor_toene,
            laenge,
            spiegel: vor_spiegel,
            kern_rufe: None,
        })
        .erwarte_bestanden();
        let p = Paar {
            weg: Weg::Deck,
            rs,
            rt,
            toene,
            laenge,
            spiegel,
            kern_rufe: None,
        };
        bewerte(&p).erwarte_bestanden();
    }
    let manifest = json!({"schema":"RATE-original-rate-artifacts-v1","sampleFormat":"Float32-unscaled",
        "signalMatrixAPIExports":27,"distinctSRCPairs":9,"toneReimportAPIExports":10,
        "signalWindows":{"sweepSeconds":[0,1],"sweepHz":[20,20_000],"impulseSeconds":1.5},
        "pairs":pairs,"reimports":reimports,"files":files,
        "numericalAcceptance":"Original0.1dB impulse passband and1target-frame phase against exact target-grid impulse (same Deck chain); tone/alias gates reused for actual reimport. Full sweep Float32 and differences preserved. Covers this path only.",
        "wholeAU04Accepted":false});
    let path = root.join("artifacts.json");
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .unwrap();
    std::io::Write::write_all(
        &mut file,
        serde_json::to_string_pretty(&manifest).unwrap().as_bytes(),
    )
    .unwrap();
}

/// Hier laufen alle neun festen Längen des Vertrags und der wechselnde Plan (`Blockplan::alle()`,
/// `vertrag::BLOCKGROESSEN` und `WECHSELPLAN`) an den drei Wegen, die im Block rechnen — Deck am echten Callback,
/// Abspielkopf des Schnitts im Gleichschritt (Renderer und Spieler), Sequenzer-Clip am echten Callback — bei den vier
/// Ratenpaaren 44,1 → 48, 96 → 48, 48 → 96 und 48 → 48 (Durchreichen als Kontrolle).
///
/// Die Kontrollen: (1) ein Eingriff einen Frame später wird rot; (2) eine absichtlich falsche Wandlung — derselbe
/// Wandlerkern, aber je Block neu begonnen (der Zustand an der Blockgrenze geht verloren) — wird am selben Vergleich
/// rot, während derselbe Kern mit gehaltenem Zustand in jedem Plan bitgleich bleibt.
mod mit_wandlung {
    use super::super::fixtures::q03;
    use super::super::sitzung::{Eingriff, deck};
    use super::super::vertrag::{BLOCKGROESSEN, SEED, WECHSELPLAN};
    use super::*;
    use crate::audio::Stimme;
    use crate::commands::{AudioBefehl, SeqBefehl, Seqadresse};
    use crate::schnitt_renderer::gleichschritt::{self, CALLBACKS_GEMISCHT};

    /// Die vier Ratenpaare (Quelle, Gerät/Projekt).
    const PAARE: [(u32, u32); 4] = [
        (44_100, 48_000),
        (96_000, 48_000),
        (48_000, 96_000),
        (48_000, 48_000),
    ];
    /// Der Referenzplan: so lange Blöcke wie zwischen zwei Eingriffen möglich.
    const REFERENZ: usize = 4_096;
    /// Laufzeit am Callback.
    const LAUF_S: f64 = 1.0;

    /// Der erste Sample-Index, an dem zwei Läufe nicht bitgleich sind — zuerst im Inhalt über die gemeinsame Länge,
    /// dann (bei gleichem Anfang) die verschiedene Länge an der kürzeren —, sonst `None`.
    fn erste_abweichung(ist: &[f32], soll: &[f32]) -> Option<usize> {
        ist.iter()
            .zip(soll)
            .position(|(a, b)| a.to_bits() != b.to_bits())
            .or_else(|| (ist.len() != soll.len()).then(|| ist.len().min(soll.len())))
    }

    /// Nur der Inhalt: der erste abweichende Sample-Index über die gemeinsame Länge (für die Kontrolle, die zeigen
    /// soll, dass die falsche Wandlung anders klingt, nicht nur anders lang ist).
    fn erste_inhaltsabweichung(ist: &[f32], soll: &[f32]) -> Option<usize> {
        ist.iter()
            .zip(soll)
            .position(|(a, b)| a.to_bits() != b.to_bits())
    }

    /// Die Eingriffe auf absoluten Zielframes, absichtlich auf krummen. `versatz` schiebt den Pitch-Eingriff (nur
    /// die Kontrolle).
    fn eingriffe(versatz: usize) -> Vec<Eingriff> {
        vec![
            Eingriff::neu(
                9_601,
                "Kanal 1: Fader auf -6 dB",
                vec![AudioBefehl::DeckGainDb(deck(0), -6.0)],
            ),
            Eingriff::neu(
                14_537 + versatz,
                "Kanal 1: Pitch 1,04",
                vec![AudioBefehl::DeckPitch(deck(0), 1.04)],
            ),
            Eingriff::neu(
                33_333,
                "Kanal 1: Pitch 1,0",
                vec![AudioBefehl::DeckPitch(deck(0), 1.0)],
            ),
        ]
    }

    fn quelle(rs: u32) -> Fixture {
        q03(rs, (f64::from(rs) * 1.5) as usize, 0.5, SEED)
    }

    /// Das Deck am echten Callback: der Kanal hinter dem Lesekopf (`vor_kanalfx`) und hinter dem Fader.
    fn deck_lauf(q: &Fixture, rt: u32, plan: &Blockplan, versatz: usize) -> (Vec<f32>, Vec<f32>) {
        let mut setup = vec![kanaele_setzen(1)];
        setup.extend(deck_spielt(0, q));
        let mut s = Sitzung::neu(Aufbau::stereo(rt));
        s.befehle_anwenden(setup);
        let a = s.lauf(Lauf {
            frames: (f64::from(rt) * LAUF_S).ceil() as usize,
            aktive_kanaele: 1,
            blockplan: plan,
            eingriffe: eingriffe(versatz),
        });
        (
            verschachtelt(a.rekorder.kanal(Abgriffstelle::VorKanalfx, 0)),
            verschachtelt(a.rekorder.kanal(Abgriffstelle::NachFader, 0)),
        )
    }

    /// Ein Ergebnis je Weg: Läufe, Abweichungen (je mit Paar, Plan und erstem abweichendem Sample).
    #[derive(Default)]
    struct Bilanz {
        laeufe: usize,
        abweichungen: Vec<String>,
    }

    impl Bilanz {
        fn halte(&mut self, wer: &str, ist: &[f32], soll: &[f32]) {
            self.laeufe += 1;
            if let Some(i) = erste_abweichung(ist, soll) {
                self.abweichungen.push(format!(
                    "{wer}: erstes abweichendes Sample {i} (Länge {} gegen {})",
                    ist.len(),
                    soll.len()
                ));
            }
        }
    }

    #[test]
    fn block_01_mit_wandlung_deck_haengt_nicht_vom_callbackzuschnitt_ab() {
        let mut b = Bilanz::default();
        for (rs, rt) in PAARE {
            let q = quelle(rs);
            crate::audio::dsp::kern_rufe_nullen();
            crate::audio::dsp::bank_rufe_nullen();
            let (ref_vor, ref_nach) = deck_lauf(&q, rt, &Blockplan::fest(REFERENZ), 0);
            let rufe = crate::audio::dsp::kern_rufe() + crate::audio::dsp::bank_rufe();
            assert!(
                ref_vor.iter().any(|x| x.abs() > 0.05),
                "{rs} -> {rt}: Es klingt nichts, der Vergleich bewiese nichts"
            );
            // Der Pitch-Eingriff zwingt auch bei gleicher Rate in den Wandler: Ohne Rufe wäre hier nichts gewandelt.
            assert!(rufe > 0, "{rs} -> {rt}: der Lesekopf hat nie gewandelt");
            for plan in Blockplan::alle() {
                let (vor, nach) = deck_lauf(&q, rt, &plan, 0);
                b.halte(
                    &format!("deck {rs}->{rt} {} vor_kanalfx", plan.name()),
                    &vor,
                    &ref_vor,
                );
                b.halte(
                    &format!("deck {rs}->{rt} {} nach_fader", plan.name()),
                    &nach,
                    &ref_nach,
                );
            }
        }
        eprintln!(
            "Blockprobe mit Wandlung, Deck: {} Vergleiche (4 Ratenpaare x 10 Pläne x 2 Abgriffe), {} Abweichungen",
            b.laeufe,
            b.abweichungen.len()
        );
        assert_eq!(b.laeufe, 4 * 10 * 2);
        assert!(
            b.abweichungen.is_empty(),
            "Blockgleichheit mit Wandlung am Deck verletzt:\n{}",
            b.abweichungen.join("\n")
        );
    }

    /// Kontrolle (Deck): Der Pitch-Eingriff einen Frame später macht den Vergleich rot — er ist framescharf.
    #[test]
    fn block_01_mit_wandlung_gegenprobe_eingriff_ein_frame_spaeter_wird_rot() {
        let mut rot = 0usize;
        for (rs, rt) in [(44_100u32, 48_000u32), (96_000, 48_000)] {
            let q = quelle(rs);
            let (ref_vor, _) = deck_lauf(&q, rt, &Blockplan::fest(REFERENZ), 0);
            for plan in [
                Blockplan::fest(480),
                Blockplan::wechselnd(),
                Blockplan::fest(1),
            ] {
                let (vor, _) = deck_lauf(&q, rt, &plan, 1);
                let erste = erste_abweichung(&vor, &ref_vor);
                eprintln!(
                    "Blockprobe Kontrolle Eingriff +1 Frame, Deck {rs}->{rt} {}: erster abweichender Frame {:?} (Eingriff bei 14537)",
                    plan.name(),
                    erste.map(|i| i / 2)
                );
                assert!(
                    erste.is_some(),
                    "{rs} -> {rt} {}: ein Frame Versatz blieb unentdeckt",
                    plan.name()
                );
                rot += 1;
            }
        }
        assert_eq!(rot, 2 * 3, "jede Kontrolle rot");
    }

    /// Der Abspielkopf des Schnitts im Gleichschritt (Renderer und Spieler mit den echten Funktionen): Quelle `rs`,
    /// Projekt und Gerät `rt`, ein Clip über einen halben Takt bei 120 BPM (eine Sekunde). Ergebnis nach Position
    /// (Stereo verschachtelt), dazu die gespielten Positionen und der Unterlauf.
    fn spieler_lauf(q: &Fixture, rt: u32, bloecke: &[usize]) -> (Vec<f32>, usize, u64) {
        let auftrag = Auftrag {
            tempo: 120.0,
            abtastrate: rt,
            clips: vec![Clip {
                pfad: PathBuf::from("ton.wav"),
                start_takt: 0.0,
                laenge_takte: 0.5,
                quelle_start_s: 0.0,
                gain: 1.0,
                spur: 0,
                einblend_takte: 0.0,
                ausblend_takte: 0.0,
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung: 1.0,
                lokaler_warp: None,
            }],
            spuren: Vec::new(),
            master_db: 0.0,
        };
        let liste = baue(&auftrag).expect("die Fläche ließ sich bauen");
        let flaeche = liste.frames;
        let quellen: Vec<Quelle> = liste
            .clips
            .iter()
            .map(|c| Quelle::binde(c, q.track(), rt))
            .collect();
        let lauf = gleichschritt::spiele(liste, quellen, bloecke, flaeche + 8_192, None);
        let mut aus = vec![0.0f32; flaeche * 2];
        let mut gespielt = 0usize;
        for &(vor, nach, l, r) in &lauf.ausgabe {
            if nach != vor && (nach as usize) <= flaeche {
                let p = nach as usize - 1;
                aus[p * 2] = l;
                aus[p * 2 + 1] = r;
                gespielt += 1;
            }
        }
        (aus, gespielt, lauf.unterlauf)
    }

    #[test]
    fn block_01_mit_wandlung_schnittspieler_haengt_nicht_vom_callbackzuschnitt_ab() {
        let mut plaene: Vec<(String, Vec<usize>)> = BLOCKGROESSEN
            .iter()
            .map(|&g| (format!("fest-{g}"), vec![g]))
            .collect();
        plaene.push(("wechselnd-v1".to_string(), WECHSELPLAN.to_vec()));
        plaene.push(("gemischt-au03".to_string(), CALLBACKS_GEMISCHT.to_vec()));
        let mut b = Bilanz::default();
        for (rs, rt) in PAARE {
            let q = quelle(rs);
            let (referenz, gespielt, unterlauf) = spieler_lauf(&q, rt, &[REFERENZ]);
            assert!(
                referenz.iter().any(|x| x.abs() > 0.05),
                "{rs} -> {rt}: Es klingt nichts"
            );
            assert_eq!(unterlauf, 0, "{rs} -> {rt}: Referenz mit Unterlauf");
            for (name, bloecke) in &plaene {
                let (aus, n, u) = spieler_lauf(&q, rt, bloecke);
                assert_eq!(
                    n, gespielt,
                    "{rs} -> {rt} {name}: nicht jede Position genau einmal"
                );
                assert_eq!(u, 0, "{rs} -> {rt} {name}: Unterlauf");
                b.halte(&format!("spieler {rs}->{rt} {name}"), &aus, &referenz);
            }
        }
        eprintln!(
            "Blockprobe mit Wandlung, Schnittspieler: {} Vergleiche (4 Ratenpaare x 11 Pläne), {} Abweichungen",
            b.laeufe,
            b.abweichungen.len()
        );
        assert_eq!(b.laeufe, 4 * 11);
        assert!(
            b.abweichungen.is_empty(),
            "Blockgleichheit mit Wandlung am Schnittspieler verletzt:\n{}",
            b.abweichungen.join("\n")
        );
    }

    /// Der Sequenzer-Clip am echten Callback: der Clip geht wie in `ws::lade_clip` erst durch
    /// `audio::clip_fuer_geraet` (Steuerpfad), dann als `SeqBefehl::Clip` auf die Kick; vier Anschläge je Takt,
    /// 128 BPM. Ergebnis: der Master, beide Seiten verschachtelt.
    fn seqclip_lauf(rs: u32, rt: u32, plan: &Blockplan) -> Vec<f32> {
        let original = q03(rs, (f64::from(rs) * 0.3) as usize, 0.5, SEED + 7).track();
        let fuer_callback =
            crate::audio::clip_fuer_geraet(&original, rt).map_or(original, Arc::new);
        let global = |b: SeqBefehl| b.an(Seqadresse::Global);
        let mut setup = vec![
            kanaele_setzen(1),
            global(SeqBefehl::Clip(Stimme::Kick, Some(fuer_callback))),
        ];
        for schritt in [0u8, 4, 8, 12] {
            setup.push(global(SeqBefehl::Schritt(Stimme::Kick, schritt, true)));
        }
        setup.push(global(SeqBefehl::GainDb(-6.0)));
        setup.push(global(SeqBefehl::Bpm(128.0)));
        setup.push(global(SeqBefehl::Start));
        let mut s = Sitzung::neu(Aufbau::stereo(rt));
        s.befehle_anwenden(setup);
        let a = s.lauf(Lauf {
            frames: (f64::from(rt) * LAUF_S).ceil() as usize,
            aktive_kanaele: 1,
            blockplan: plan,
            eingriffe: Vec::new(),
        });
        let (l, r) = a.master();
        l.iter().zip(&r).flat_map(|(a, b)| [*a, *b]).collect()
    }

    #[test]
    fn block_01_mit_wandlung_sequenzer_clip_haengt_nicht_vom_callbackzuschnitt_ab() {
        let mut b = Bilanz::default();
        for (rs, rt) in PAARE {
            let referenz = seqclip_lauf(rs, rt, &Blockplan::fest(REFERENZ));
            assert!(
                referenz.iter().any(|x| x.abs() > 0.05),
                "{rs} -> {rt}: Der Clip klingt nicht, der Vergleich bewiese nichts"
            );
            for plan in Blockplan::alle() {
                let aus = seqclip_lauf(rs, rt, &plan);
                b.halte(
                    &format!("seqclip {rs}->{rt} {}", plan.name()),
                    &aus,
                    &referenz,
                );
            }
        }
        eprintln!(
            "Blockprobe mit Wandlung, Sequenzer-Clip: {} Vergleiche (4 Ratenpaare x 10 Pläne), {} Abweichungen",
            b.laeufe,
            b.abweichungen.len()
        );
        assert_eq!(b.laeufe, 4 * 10);
        assert!(
            b.abweichungen.is_empty(),
            "Blockgleichheit mit Wandlung am Sequenzer-Clip verletzt:\n{}",
            b.abweichungen.join("\n")
        );
    }

    /// Der Wandlerstrom im Blockplan `plan` (Eingang je Block, im Kreis gelesen). `neu_je_block` ist die
    /// absichtlich falsche Wandlung: ab dem zweiten Block ein frischer Wandler — sein Zustand (Verlauf, Phase) geht
    /// an jeder Blockgrenze verloren.
    fn wandle_im_plan(
        pcm: &[f32],
        rs: u32,
        rt: u32,
        plan: &[usize],
        neu_je_block: bool,
    ) -> Vec<f32> {
        let k = kern(Stufe::Echtzeit);
        let mut w = Wandler::fuer_raten(Arc::clone(&k), 2, rs, rt);
        let frames = pcm.len() / 2;
        let mut puffer = vec![0.0f32; 4_096 * 2];
        let mut aus = Vec::with_capacity(frames * 3);
        let (mut pos, mut i) = (0usize, 0usize);
        while pos < frames {
            let n = plan[i % plan.len()].min(frames - pos);
            if neu_je_block && i > 0 {
                w = Wandler::fuer_raten(Arc::clone(&k), 2, rs, rt);
            }
            i += 1;
            let mut ein = &pcm[pos * 2..(pos + n) * 2];
            loop {
                let (v, e) = w.verarbeite(ein, &mut puffer);
                aus.extend_from_slice(&puffer[..e * 2]);
                ein = &ein[v * 2..];
                // Er hört auf, wenn der Eingang verbraucht oder der Ausgang voll ist.
                if e * 2 < puffer.len() {
                    break;
                }
            }
            pos += n;
        }
        aus
    }

    /// Kontrolle (falsche Wandlung): Derselbe Kern mit gehaltenem Zustand ist in jedem Plan bitgleich zum Strom
    /// am Stück (Kontrolle); je Block neu begonnen weicht er in jedem Plan ab, dessen Blöcke kürzer sind als die
    /// Quelle — der Vergleich dieser Datei findet eine blockabhängige Wandlung.
    #[test]
    fn block_01_mit_wandlung_gegenprobe_falsche_wandlung_je_block_wird_rot() {
        let (mut gleich, mut rot, mut am_inhalt) = (0usize, 0usize, 0usize);
        let mut zeilen = Vec::new();
        for (rs, rt) in [(44_100u32, 48_000u32), (96_000, 48_000), (48_000, 96_000)] {
            let q = quelle(rs);
            let pcm = &q.pcm[..(rs as usize / 4) * 2];
            let am_stueck = wandle_im_plan(pcm, rs, rt, &[usize::MAX / 4], false);
            assert!(am_stueck.iter().any(|x| x.abs() > 0.05), "es klingt nichts");
            let mut plaene: Vec<Vec<usize>> = BLOCKGROESSEN.iter().map(|&g| vec![g]).collect();
            plaene.push(WECHSELPLAN.to_vec());
            for plan in &plaene {
                let richtig = wandle_im_plan(pcm, rs, rt, plan, false);
                assert_eq!(
                    erste_abweichung(&richtig, &am_stueck),
                    None,
                    "{rs} -> {rt} {plan:?}: der Kern mit Zustand hängt vom Zuschnitt ab"
                );
                let falsch = wandle_im_plan(pcm, rs, rt, plan, true);
                // Rot am Inhalt, wo die falsche Wandlung etwas ausgibt; ist der Block kürzer als der Vorlauf des
                // Kerns, gibt sie (fast) nichts aus, und rot wird sie an der Länge.
                let inhalt = erste_inhaltsabweichung(&falsch, &am_stueck);
                assert!(
                    erste_abweichung(&falsch, &am_stueck).is_some(),
                    "{rs} -> {rt} {plan:?}: die falsche Wandlung blieb unentdeckt"
                );
                gleich += 1;
                rot += 1;
                if inhalt.is_some() {
                    am_inhalt += 1;
                }
                zeilen.push(format!(
                    "{rs}->{rt} Plan {:?}: mit Zustand bitgleich, je Block neu: Inhalt ab Frame {:?} anders, Länge {} gegen {}",
                    &plan[..plan.len().min(2)],
                    inhalt.map(|i| i / 2),
                    falsch.len() / 2,
                    am_stueck.len() / 2
                ));
            }
        }
        eprintln!(
            "Blockprobe Kontrolle falsche Wandlung: {gleich} Pläne mit Zustand bitgleich, {rot} je Block neu rot, davon {am_inhalt} am Inhalt\n{}",
            zeilen.join("\n")
        );
        assert_eq!((gleich, rot), (3 * 10, 3 * 10), "jede Zeile geprüft");
    }
}
