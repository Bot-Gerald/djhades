//! Schreibt Paare von WAV-Dateien, die man selbst vergleicht: zwei Fassungen derselben Stelle, gleich laut, die Reihenfolge verdeckt. Aufruf:
//!
//! ```text
//! HADES_STUMM=1 cargo test -- --ignored hoermappe_erzeugen
//! ```
//!
//! Der Ordner ist `HADES_HOERMAPPE`, sonst `target/hoermappe`.
//!
//! * Pegelabgeglichen: Beide Dateien eines Paares haben denselben Effektivwert (den kleineren der beiden), die Spitze liegt höchstens bei
//!   −1 dBFS.
//! * Verdeckte Reihenfolge: Die Dateien heißen `…-erste.wav` und `…-zweite.wav`.
//! * Höchstens 15 s je Datei, höchstens 150 MB insgesamt (beides wird beim Schreiben geprüft).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use super::abgriff::Abgriffstelle;
use super::fixtures::{Fixture, Zufall, q03, q04_sweep};
use super::gemeinsam::setup_kanaele;
use super::messung::verschachtelt;
use super::naht::hoermappe_nahtpaar;
use super::pitch::{Einsatz, ambience_b, deck_lauf, einsaetze_b, q09_bass};
use super::rate::wandle_rate_linear_alt;
use super::sitzung::{Aufbau, Blockplan, Eingriff, Lauf, Sitzung, deck};
use super::vertrag::{RATE_HAUPT, SEED};
use crate::audio::dsp::{Band, MAX_BOOST_DB, MIN_EQ_DB, knopf_zu_gain};
use crate::commands::AudioBefehl;
use crate::deck::{Deck, DeckId};
use crate::schnitt::wandle_rate;

const RATE: u32 = RATE_HAUPT;
/// Die Spitze, auf die ein Paar höchstens kommt: −1 dBFS.
fn spitze_max() -> f64 {
    10f64.powf(-1.0 / 20.0)
}
const DATEI_MAX_S: f64 = 15.0;
const MAPPE_MAX_BYTES: u64 = 150_000_000;

/// Ein Paar: zwei Varianten derselben Frage, Stereo verschachtelt bei [`RATE`].
struct Paar {
    /// Die Gruppe des Paares (F1 bis F9): Überschrift im Hörprotokoll und Anfang des Dateinamens.
    frage: &'static str,
    titel: String,
    einstellung: String,
    zeitstelle: String,
    a: (String, Vec<f32>),
    b: (String, Vec<f32>),
}

fn effektivwert(x: &[f32]) -> f64 {
    if x.is_empty() {
        return 0.0;
    }
    (x.iter().map(|&s| f64::from(s) * f64::from(s)).sum::<f64>() / x.len() as f64).sqrt()
}

fn spitze(x: &[f32]) -> f64 {
    x.iter().fold(0.0f64, |m, &s| m.max(f64::from(s).abs()))
}

fn db(faktor: f64) -> f64 {
    20.0 * faktor.max(f64::MIN_POSITIVE).log10()
}

/// Gleicht beide Signale auf denselben Effektivwert an (den kleineren) und begrenzt die Spitze gemeinsam auf −1 dBFS.
/// Rückgabe: die angewendeten Gewinne in dB (a, b).
fn angleichen(a: &mut [f32], b: &mut [f32]) -> (f64, f64) {
    let (ra, rb) = (effektivwert(a), effektivwert(b));
    let ziel = ra.min(rb);
    let (mut ga, mut gb) = (
        ziel / ra.max(f64::MIN_POSITIVE),
        ziel / rb.max(f64::MIN_POSITIVE),
    );
    let spitze_neu = (spitze(a) * ga).max(spitze(b) * gb);
    if spitze_neu > spitze_max() {
        let s = spitze_max() / spitze_neu;
        ga *= s;
        gb *= s;
    }
    for x in a.iter_mut() {
        *x = (f64::from(*x) * ga) as f32;
    }
    for x in b.iter_mut() {
        *x = (f64::from(*x) * gb) as f32;
    }
    (db(ga), db(gb))
}

fn schreibe_wav(pfad: &Path, pcm: &[f32]) -> u64 {
    let frames = pcm.len() / 2;
    assert!(
        frames as f64 <= DATEI_MAX_S * f64::from(RATE),
        "{}: länger als {DATEI_MAX_S} s",
        pfad.display()
    );
    let mut w = crate::aufnahme::WavSchreiber::neu_mit_bits(pfad, RATE, 2, 16)
        .expect("die Hörmappe ist schreibbar");
    for block in pcm.chunks(32 * 1024) {
        w.schreibe(block).expect("Schreiben");
    }
    w.sichere().expect("Sichern");
    drop(w);
    std::fs::metadata(pfad).expect("Datei da").len()
}

// ── F1: EQ-Bypass-Wechsel ───────────────────────────────────────────────────────────

fn eq_aktiv() -> Vec<AudioBefehl> {
    let g = |u: f32| knopf_zu_gain(u, true, MAX_BOOST_DB, MIN_EQ_DB);
    vec![
        AudioBefehl::DeckEqGain(deck(0), Band::Tief, g(0.0)),
        AudioBefehl::DeckEqGain(deck(0), Band::Mitte, g(0.75)),
        AudioBefehl::DeckEqGain(deck(0), Band::Hoch, g(0.4)),
    ]
}

fn eq_neutral() -> Vec<AudioBefehl> {
    [Band::Tief, Band::Mitte, Band::Hoch]
        .into_iter()
        .map(|b| AudioBefehl::DeckEqGain(deck(0), b, 1.0))
        .collect()
}

/// Ein Lauf des Decks im Produktions-Callback: Setup `setup` (zeitlos), dann ein Eingriff auf `wechsel_frame`.
fn eq_lauf(
    q: &Fixture,
    setup: Vec<AudioBefehl>,
    wechsel: Option<(usize, Vec<AudioBefehl>)>,
) -> Vec<f32> {
    let mut s = Sitzung::neu(Aufbau::stereo(RATE));
    let mut alles = setup_kanaele(&[q]);
    alles.extend(setup);
    s.befehle_anwenden(alles);
    let plan = Blockplan::fest(480);
    let eingriffe = wechsel
        .map(|(frame, befehle)| vec![Eingriff::neu(frame, "EQ-Wechsel", befehle)])
        .unwrap_or_default();
    let a = s.lauf(Lauf {
        frames: q.frames(),
        aktive_kanaele: 1,
        blockplan: &plan,
        eingriffe,
    });
    verschachtelt(a.rekorder.kanal(Abgriffstelle::VorKanalfx, 0))
}

fn f1_paare() -> Vec<Paar> {
    let frames = 6 * RATE as usize;
    // Ein Mehrton mit Rauschboden: ein Material, in dem der Verlust eines Bandes für 17 ms zu hören wäre.
    let q = q03(RATE, frames, 0.5, SEED);
    let wechsel_frame = 3 * RATE as usize;
    vec![
        // neutral → aktiv bei 3 s, gegen „von Anfang an aktiv“.
        Paar {
            frage: "F1",
            titel: "EQ-Bypass-Wechsel neutral → aktiv".into(),
            einstellung: "Mehrton mit Rauschboden (Q03, Seed fest), 6 s, Bass-Kill, Mitte angehoben, Höhen zurück; im Callback, Deck 1".into(),
            zeitstelle: "Wechsel bei 0:03,0 (Frame 144 000); gehört wird die Stelle um 0:03".into(),
            a: (
                "Wechsel neutral → aktiv bei 3,0 s".into(),
                eq_lauf(&q, Vec::new(), Some((wechsel_frame, eq_aktiv()))),
            ),
            b: (
                "von Anfang an aktiv (kein Wechsel)".into(),
                eq_lauf(&q, eq_aktiv(), None),
            ),
        },
        // aktiv → neutral bei 3 s, gegen „von Anfang an neutral“.
        Paar {
            frage: "F1",
            titel: "EQ-Bypass-Wechsel aktiv → neutral".into(),
            einstellung: "wie oben, die Richtung umgekehrt".into(),
            zeitstelle: "Wechsel bei 0:03,0 (Frame 144 000); gehört wird die Stelle um 0:03".into(),
            a: (
                "Wechsel aktiv → neutral bei 3,0 s".into(),
                eq_lauf(&q, eq_aktiv(), Some((wechsel_frame, eq_neutral()))),
            ),
            b: (
                "von Anfang an neutral (kein Wechsel)".into(),
                eq_lauf(&q, Vec::new(), None),
            ),
        },
    ]
}

// ── F2: ungleiche Raten ─────────────────────────────────────────────────────────────

/// Das Deck wandelt eine Quelle ungleicher Rate auf 48 kHz (derselbe Wandlerkern wie im Betrieb), Frame für Frame.
fn deck_wandelt(q: &Fixture) -> Vec<f32> {
    let mut d = Deck::neu(RATE as f32);
    assert!(
        d.lade(q.track()).is_none(),
        "erstes Laden gibt nichts zurück"
    );
    d.play();
    let n = (q.frames() as f64 * f64::from(RATE) / f64::from(q.rate)) as usize;
    let mut aus = Vec::with_capacity(n * 2);
    for _ in 0..n {
        let (l, r) = d.naechster_frame();
        aus.push(l);
        aus.push(r);
    }
    // Die ersten 0,1 s tragen die Einblendung des Decks (8 ms): Beide Seiten eines Paares werden gleich beschnitten.
    aus
}

fn f2_paare() -> Vec<Paar> {
    let mut paare = Vec::new();
    for (rs, von_hz, bis_hz, beschreibung) in [
        (
            96_000u32,
            4_000.0,
            40_000.0,
            "Sweep von 4 kHz bis 40 kHz, 96 kHz → 48 kHz: Was über 24 kHz liegt, darf nicht als gespiegelter Sweep zurückkommen",
        ),
        (
            44_100,
            1_000.0,
            20_000.0,
            "Sweep von 1 kHz bis 20 kHz, 44,1 kHz → 48 kHz: Der Pegel darf in den Höhen nicht abfallen",
        ),
    ] {
        let frames = (10.0 * f64::from(rs)) as usize;
        let q = q04_sweep(rs, frames, von_hz, bis_hz, -6.0);
        let von_s = 0.1; // die Einblendung des Decks aus beiden Seiten nehmen
        let ab = |x: Vec<f32>| -> Vec<f32> { x[(von_s * f64::from(RATE)) as usize * 2..].to_vec() };
        let deck = ab(deck_wandelt(&q));
        let alt = ab(wandle_rate_linear_alt(&q.pcm, rs, RATE));
        let export = ab(wandle_rate(&q.pcm, rs, RATE));
        paare.push(Paar {
            frage: "F2",
            titel: format!("{rs} Hz → 48 kHz: Deck gegen die lineare Interpolation"),
            einstellung: format!("{beschreibung}; 10 s"),
            zeitstelle: "ganze Datei (0:00 bis 0:10); der Sweep steigt gleichmäßig".into(),
            a: ("Deck (Wandlerkern, Echtzeitstufe)".into(), deck.clone()),
            b: (
                "Kontrolle: Tiefpass zweiter Ordnung und lineare Interpolation".into(),
                alt,
            ),
        });
        paare.push(Paar {
            frage: "F2",
            titel: format!("{rs} Hz → 48 kHz: Deck gegen den Export"),
            einstellung: format!("{beschreibung}; 10 s"),
            zeitstelle: "ganze Datei (0:00 bis 0:10); beide Wege sollen gleich klingen".into(),
            a: ("Deck (Wandlerkern, Echtzeitstufe)".into(), deck),
            b: ("Export (`wandle_rate`, Offlinestufe)".into(), export),
        });
    }
    paare
}

// ── F4: die Naht

fn f4_paare() -> Vec<Paar> {
    [(false, "Ton 997 Hz"), (true, "Sweep von 20 Hz bis 20 kHz")]
        .into_iter()
        .map(|(sweep, material)| {
            let (alt, neu) = hoermappe_nahtpaar(sweep, 8);
            Paar {
                frage: "F4",
                titel: format!("Naht: {material}, an 8 Stellen geteilt"),
                einstellung: format!(
                    "{material}, −6 dBFS, ein Clip von 2 s an 8 Stellen geteilt (neun Teile, alle 0,22 s eine Naht), ohne Blende, ohne Verschiebung; \
                     im Bounce (`schnitt::rendere`)"
                ),
                zeitstelle: "ganze Datei (0:00 bis 0:02); gehört werden die Nähte: bei 0:00,22 / 0:00,44 / 0:00,67 …".into(),
                a: (
                    "unbeschrieben: 5-ms-Hülle an jeder Naht, ein Pegelloch von 10 ms".into(),
                    alt,
                ),
                b: (
                    "beschrieben: eine Kette neutraler Nähte, bis auf 1e-6 der Ganzclip".into(),
                    neu,
                ),
            }
        })
        .collect()
}

// ── F5: Grenzfälle

fn skaliert(f: &Fixture, faktor: f32) -> Fixture {
    Fixture {
        pcm: f.pcm.iter().map(|x| x * faktor).collect(),
        ..f.clone()
    }
}

fn f5_paare() -> Vec<Paar> {
    let mut paare = Vec::new();
    for tempo in [1.25f64, 1.5, 2.0, 0.5] {
        // Höchstens 14 s Ausgang: bei halbem Tempo die Hälfte der Quelle.
        let quelle_s = if tempo < 1.0 { 7.0 } else { 12.0 };
        let bass = skaliert(&q09_bass(RATE, quelle_s), 0.5);
        let klicks = skaliert(
            &einsaetze_b(
                RATE,
                quelle_s,
                &[0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0, 4.5, 5.0, 5.5, 6.0],
                Einsatz::Klick,
                SEED,
            ),
            0.5,
        );
        let ambience = skaliert(&ambience_b(RATE, quelle_s, SEED), 0.15);
        let mix = bass
            .plus(&klicks, "Bass + Klicks")
            .plus(&ambience, "Bass + Klicks + Stereo-Ambience");
        let l = deck_lauf(&mix, true, tempo);
        let aus: Vec<f32> = l
            .links
            .iter()
            .zip(&l.rechts)
            .take(l.ende)
            .flat_map(|(&a, &b)| [a, b])
            .collect();
        paare.push(Paar {
            frage: "F5",
            titel: format!("Key-Lock bei {tempo}-fachem Tempo gegen die unveränderte Quelle"),
            einstellung: format!(
                "Bass 55 Hz mit Obertönen, Klickfolge (alle 0,5 s) und Stereo-Ambience, Key-Lock an, Tempo {tempo}; die Quelle unverändert als Gegenstück"
            ),
            zeitstelle: "ganze Datei; achten auf doppelte oder verwaschene Klicks, Flattern im Bass, Schwankung der Ambience".into(),
            a: ("unveränderte Quelle (Tempo 1,0)".into(), mix.pcm.clone()),
            b: (format!("Key-Lock, Tempo {tempo}"), aus),
        });
    }
    paare
}

// ── F6: Pause, Play und ein Cue unter Key-Lock

/// Rendert das Deck, bis `aus` (Stereo verschachtelt) `bis` Frames lang ist.
fn deck_bis(d: &mut Deck, bis: usize, aus: &mut Vec<f32>) {
    while aus.len() / 2 < bis {
        let (l, r) = d.naechster_frame();
        aus.push(l);
        aus.push(r);
    }
}

/// Ein Deck mit Key-Lock spielt die Quelle: Pause bei 3,0 s, Play bei 4,0 s, ein Sprung im Lauf (ein Cue) bei 5,0 s in die
/// Mitte der Quelle, Ende bei 7,0 s.
fn f6_lauf(q: &Fixture, alter_stand: bool) -> Vec<f32> {
    let mut d = Deck::neu(RATE as f32);
    assert!(
        d.lade(q.track()).is_none(),
        "erstes Laden gibt nichts zurück"
    );
    if alter_stand {
        d.pfad_stand_ohne_reparatur();
    }
    d.setze_keylock(true);
    d.play();
    let s = |sekunden: f64| (sekunden * f64::from(RATE)) as usize;
    let mut aus = Vec::with_capacity(s(7.0) * 2);
    deck_bis(&mut d, s(3.0), &mut aus);
    d.pause();
    deck_bis(&mut d, s(4.0), &mut aus);
    d.play();
    deck_bis(&mut d, s(5.0), &mut aus);
    d.suche((q.frames() / 2) as u64);
    deck_bis(&mut d, s(7.0), &mut aus);
    aus
}

fn f6_paare() -> Vec<Paar> {
    // Ein Bass mit Obertönen: Der Sprung an der Kante ist an tiefem Material am deutlichsten (die Phase des Tons liegt
    // zwischen Dehner und Rohlesung um eine bis zwei Perioden auseinander).
    let q = skaliert(&q09_bass(RATE, 12.0), 0.5);
    vec![Paar {
        frage: "F6",
        titel: "Pause, Play und ein Sprung im Lauf unter Key-Lock: die Kontrolle gegen die Halte-Blende".into(),
        einstellung: "Bass 55 Hz mit Obertönen, Key-Lock an, Tempo 1,0: Pause bei 3,0 s, Play bei 4,0 s, ein Sprung im Lauf (Cue) bei 5,0 s; die eine Variante ist die Kontrolle (weder Halte-Blende noch Leeren des Dehners), die andere das Deck".into(),
        zeitstelle: "0:03 (Pause), 0:04 (Play), 0:05 (Sprung): achten auf ein Knacken an diesen drei Stellen".into(),
        a: ("Kontrolle (ohne Halte-Blende)".into(), f6_lauf(&q, true)),
        b: ("Halte-Blende".into(), f6_lauf(&q, false)),
    }]
}

// ── F7 bis F9: Kanten an Sprung und Schleife

/// Ein Sinus von `hz` bei der Rate `rate` (Mono in beide Kanäle), `frames` lang.
fn sinus(rate: u32, hz: f64, frames: usize, amplitude: f32) -> crate::decode::GeteilterTrack {
    let mut pcm = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        let s =
            ((std::f64::consts::TAU * hz * i as f64 / f64::from(rate)).sin() as f32) * amplitude;
        pcm.push(s);
        pcm.push(s);
    }
    std::sync::Arc::new(crate::decode::TrackPuffer::fuer_test(
        pcm.into_boxed_slice(),
        2,
        rate,
        frames,
    ))
}

/// Zwei Töne hintereinander (440 Hz, ab Frame 100 000 660 Hz): Der Wechsel macht die Stelle eines Sprungs hörbar.
fn zweiton(rate: u32, frames: usize) -> crate::decode::GeteilterTrack {
    let mut pcm = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        let hz = if i < 100_000 { 440.0f64 } else { 660.0 };
        let s = ((std::f64::consts::TAU * hz * i as f64 / f64::from(rate)).sin() as f32) * 0.5;
        pcm.push(s);
        pcm.push(s);
    }
    std::sync::Arc::new(crate::decode::TrackPuffer::fuer_test(
        pcm.into_boxed_slice(),
        2,
        rate,
        frames,
    ))
}

/// F7: zwei Sprünge im Lauf ohne Key-Lock, 20 Frames auseinander (ein Scratch): Der zweite fällt in die Blende des
/// ersten.
fn f7_lauf(alter_stand: bool) -> Vec<f32> {
    let mut d = Deck::neu(RATE as f32);
    assert!(d.lade(zweiton(RATE, 480_000)).is_none());
    if alter_stand {
        d.pfad_doppelsprung_ohne_reparatur();
    }
    d.play();
    let s = |sekunden: f64| (sekunden * f64::from(RATE)) as usize;
    let mut aus = Vec::with_capacity(s(5.0) * 2);
    deck_bis(&mut d, s(3.0), &mut aus);
    d.suche(150_000);
    deck_bis(&mut d, s(3.0) + 20, &mut aus);
    d.suche(200_000);
    deck_bis(&mut d, s(5.0), &mut aus);
    aus
}

fn f7_paare() -> Vec<Paar> {
    vec![Paar {
        frage: "F7",
        titel: "Zwei Sprünge im Lauf, 20 Frames auseinander, ohne Key-Lock: die Kontrolle gegen das Deck".into(),
        einstellung: "Zweiton 440/660 Hz (Amplitude 0,5), ohne Key-Lock, Tempo 1,0: bei 3,0 s ein Sprung, 20 Frames (0,4 ms) später ein zweiter; die eine Variante ist die Kontrolle (der zweite blendet vom alten Kopf an der Stelle des ersten Ziels), die andere das Deck".into(),
        zeitstelle: "0:03: achten auf ein Knacken oder einen kurzen Fremdton an der Stelle der Sprünge".into(),
        a: ("Kontrolle (Blende vom alten Kopf)".into(), f7_lauf(true)),
        b: ("Deck (Blende vom letzten Ausgabewert)".into(), f7_lauf(false)),
    }]
}

/// Ein Deck spielt einen Sinus unter einer Schleife, die an der Stelle des Zeigers beginnt: vier Sekunden Einlauf, dann
/// `bis` Sekunden Schleife.
fn schleifen_lauf(d: &mut Deck, rate: u32, laenge_frames: u64, bis_s: f64) -> Vec<f32> {
    let _ = rate;
    d.play();
    let s = |sekunden: f64| (sekunden * f64::from(RATE)) as usize;
    let mut aus = Vec::with_capacity(s(bis_s) * 2);
    deck_bis(d, s(1.0), &mut aus);
    let von = d.position();
    d.setze_loop(von, von + laenge_frames);
    deck_bis(d, s(bis_s), &mut aus);
    aus
}

/// F8: eine Schleife von 4 817 Frames bei 523 Hz (52,48 Perioden — phasenunstetig) unter Key-Lock.
fn f8_lauf(alter_stand: bool) -> Vec<f32> {
    let mut d = Deck::neu(RATE as f32);
    assert!(d.lade(sinus(RATE, 523.0, 300_000, 0.5)).is_none());
    if alter_stand {
        d.wrap_ohne_reparatur();
    }
    d.setze_keylock(true);
    schleifen_lauf(&mut d, RATE, 4_817, 4.0)
}

fn f8_paare() -> Vec<Paar> {
    vec![Paar {
        frage: "F8",
        titel: "Der Wrap einer phasenunstetigen Schleife unter Key-Lock: die Kontrolle gegen das Deck".into(),
        einstellung: "Sinus 523 Hz (Amplitude 0,5), Quelle 48 kHz, Key-Lock an, Tempo 1,0, eine Schleife von 4 817 Frames (52,48 Perioden, rund 0,1 s) ab 1,0 s; die eine Variante ist die Kontrolle (der Dehner gibt den Sprung am Wrap unverändert aus), die andere das Deck".into(),
        zeitstelle: "ab 0:01: achten auf ein Knacken oder Knattern bei jedem Umlauf (rund neun je Sekunde)".into(),
        a: ("Kontrolle (nichts am Wrap)".into(), f8_lauf(true)),
        b: ("Deck (Blende am Eingang des Dehners)".into(), f8_lauf(false)),
    }]
}

/// F9: dieselbe Schleife bei einer Quelle von 44,1 kHz (Ratenwandlung) ohne Key-Lock.
fn f9_lauf(alter_stand: bool) -> Vec<f32> {
    let mut d = Deck::neu(RATE as f32);
    assert!(d.lade(sinus(44_100, 523.0, 300_000, 0.5)).is_none());
    crate::deck::naht_ohne_reparatur(alter_stand);
    let aus = schleifen_lauf(&mut d, 44_100, 4_848, 4.0);
    crate::deck::naht_ohne_reparatur(false);
    aus
}

fn f9_paare() -> Vec<Paar> {
    vec![Paar {
        frage: "F9",
        titel: "Der Wrap einer Schleife bei einer Quelle von 44,1 kHz: die Kontrolle gegen das Deck".into(),
        einstellung: "Sinus 523 Hz (Amplitude 0,5), Quelle 44,1 kHz an einem Gerät mit 48 kHz, ohne Key-Lock, Tempo 1,0, eine Schleife von 4 848 Frames (57,5 Perioden, rund 0,11 s) ab 1,0 s; die eine Variante ist die Kontrolle (periodische Fortsetzung hinter dem Schleifenende: der Wandlerkern liest die Kante schon vor dem Wrap), die andere das Deck".into(),
        zeitstelle: "ab 0:01: achten auf ein Knacken oder Knattern bei jedem Umlauf (rund neun je Sekunde)".into(),
        a: ("Kontrolle (periodische Fortsetzung)".into(), f9_lauf(true)),
        b: ("Deck (hinter dem Ende hält das letzte Frame)".into(), f9_lauf(false)),
    }]
}

// F3 benutzt ausschließlich den Produktions-Callback samt echten Streamfenstern.
async fn f3_stream(
    pfad: &std::path::Path,
    broker: &crate::ressourcen::broker::Laufzeitbroker,
    cursor: u64,
    epoche: u64,
    kalt: bool,
) -> Box<crate::deck::DeckStreamQuelle> {
    use crate::ressourcen::pcm_stream::{PcmQuelle, StreamVorhalt, block_anfordern_mit};
    let quelle = PcmQuelle::dateifassung(pfad.to_path_buf())
        .await
        .expect("F3-Quelle");
    let info = quelle.info();
    let frames = info.frames.expect("F3-Länge");
    let mut vorhalt = StreamVorhalt::neu(0, info).expect("F3-Vorhalt");
    while vorhalt.steuerung_mut().epoche() < epoche {
        let plan = vorhalt.steuerung_mut().springen(cursor);
        vorhalt.plan_uebernehmen(&plan);
    }
    let plan = vorhalt.steuerung_mut().cursor_fortschreiben(cursor);
    vorhalt.plan_uebernehmen(&plan);
    if !kalt {
        for wunsch in plan
            .wuensche
            .iter()
            .copied()
            .filter(|w| w.von_frame < frames)
        {
            let block = block_anfordern_mit(
                broker,
                quelle.clone(),
                wunsch.von_frame,
                crate::ressourcen::Jobklasse::Analyse,
                None,
            )
            .await
            .expect("F3-PCM");
            assert!(vorhalt.block_uebernehmen(wunsch, block));
        }
    }
    Box::new(crate::deck::DeckStreamQuelle::neu(
        1,
        info.abtastrate,
        frames,
        vorhalt.momentaufnahme(),
    ))
}

async fn f3_lauf(pfad: &std::path::Path, alter_stand: bool) -> Vec<f32> {
    use super::sitzung::{Aufbau, Blockplan, Eingriff, Lauf, Sitzung};
    let broker = crate::ressourcen::broker::Laufzeitbroker::speicherschonend();
    let mut aus = Vec::new();
    let blockplan = Blockplan::fest(128);
    for _ in 0..6 {
        let warm = f3_stream(pfad, &broker, 0, 0, false).await;
        let kalt = f3_stream(pfad, &broker, 2_500, 5, true).await;
        let wieder = f3_stream(pfad, &broker, 2_500, 6, false).await;
        let mut sitzung = Sitzung::neu(Aufbau::stereo(RATE));
        sitzung.befehle_anwenden([
            AudioBefehl::DeckStreamLade(DeckId::A, warm),
            AudioBefehl::DeckGainDb(DeckId::A, 0.0),
            AudioBefehl::DeckPlay(DeckId::A),
        ]);
        crate::deck::anlauf_aus_der_ruhe_wie_vorher(alter_stand);
        let lauf = sitzung.lauf(Lauf {
            frames: 12_900,
            aktive_kanaele: 1,
            blockplan: &blockplan,
            eingriffe: vec![
                Eingriff::neu(2_500, "Pause", vec![AudioBefehl::DeckPause(DeckId::A)]),
                Eingriff::neu(
                    8_500,
                    "Kalter Anlauf",
                    vec![
                        AudioBefehl::DeckStreamFenster(DeckId::A, kalt),
                        AudioBefehl::DeckPlay(DeckId::A),
                    ],
                ),
                Eingriff::neu(
                    8_900,
                    "Quelle bereit",
                    vec![AudioBefehl::DeckStreamFenster(DeckId::A, wieder)],
                ),
            ],
        });
        crate::deck::anlauf_aus_der_ruhe_wie_vorher(false);
        assert_eq!(lauf.nicht_endlich, 0);
        let (l, r) = lauf.master();
        aus.extend(l.into_iter().zip(r).flat_map(|(l, r)| [l, r]));
    }
    aus
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "erzeugt den kalten Anlauf am Produktions-Callback; HADES_HOERMAPPE setzt nur den Ausgabeordner"]
async fn hoermappe_erzeugen_c() {
    let testordner = crate::testordner::Testordner::neu("hoermappe-f3");
    let pfad = testordner.join("anlauf.wav");
    let pcm: Vec<f32> = (0..48_000)
        .flat_map(|n| {
            let x = ((n % 2_000) as f32 - 1_000.0) * 16.0 / 32_768.0;
            [x, x]
        })
        .collect();
    schreibe_wav(&pfad, &pcm);
    let alt = f3_lauf(&pfad, true).await;
    let neu = f3_lauf(&pfad, false).await;
    let ab = (8_500 + crate::audio::master::lookahead_frames(RATE as f32)) * 2;
    let bis = ab + 200 * 2;
    let peak = |v: &[f32]| v[ab..bis].iter().fold(0.0f32, |p, x| p.max(x.abs()));
    assert!(peak(&alt) > 0.001, "Mutant enthält kein Pochen");
    assert!(peak(&neu) < 1e-6, "Kalter Anlauf muss still warten");
    let ziel = ordner().join("F3");
    std::fs::create_dir_all(&ziel).expect("F3-Ordner");
    schreibe_mappe(vec![Paar {
        frage: "F3",
        titel: "Wiederanlauf nach Pause mit 400 Frames verspäteter Streamquelle".into(),
        einstellung: "Echter Callback, Stereo 48 kHz, 128-Frame-Blöcke, Sägezahn; Pause nach 2500 Frames, 6000 Frames Ruhe, 400 Frames kalter Anlauf; sechs Wiederholungen. Beide Varianten enthalten dieselbe echte Lieferlücke.".into(),
        zeitstelle: "Je Wiederholung um 0:00,179: auf einen kurzen Tieftonbuckel während des kalten Anlaufs achten".into(),
        a: ("Kontrolle: Der Start hält den Wert vor der Pause".into(), alt),
        b: ("Der Start wartet aus der Ruhe in Stille".into(), neu),
    }], &ziel, "kalter Anlauf am Callback");
}

// ── Schreiben ───────────────────────────────────────────────────────────────────────

fn ordner() -> PathBuf {
    std::env::var_os("HADES_HOERMAPPE").map_or_else(
        || PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../target/hoermappe")),
        PathBuf::from,
    )
}

#[test]
#[ignore = "erzeugt die Hörmappe; Aufruf: cargo test -- --ignored hoermappe_erzeugen"]
fn hoermappe_erzeugen() {
    let ordner = ordner();
    std::fs::create_dir_all(&ordner).expect("Ordner");
    let mut paare = f1_paare();
    paare.extend(f2_paare());
    paare.extend(f4_paare());
    paare.extend(f5_paare());
    paare.extend(f6_paare());
    schreibe_mappe(paare, &ordner, "Deck, Export und Nähte");
}

/// Der Ordner ist `HADES_HOERMAPPE`.
#[test]
#[ignore = "erzeugt die Hörmappe zu Doppelsprung und Wrap; Aufruf: cargo test -- --ignored hoermappe_erzeugen_d"]
fn hoermappe_erzeugen_d() {
    let ordner = ordner();
    std::fs::create_dir_all(&ordner).expect("Ordner");
    let mut paare = f7_paare();
    paare.extend(f8_paare());
    paare.extend(f9_paare());
    schreibe_mappe(paare, &ordner, "Schleifen und Sprünge");
}

/// `thema` steht in den Überschriften.
fn schreibe_mappe(mut paare: Vec<Paar>, ordner: &Path, thema: &str) {
    let mut zufall = Zufall::neu(SEED ^ 0x484f_4552_4d41_5050);
    let mut protokoll = String::new();
    let mut aufloesung = String::new();
    let mut gesamt: u64 = 0;
    let _ = writeln!(
        protokoll,
        "# Hörprotokoll: Tonhöhe und Übergänge ({thema})\n\nDiese Mappe ist zum Anhören gedacht; geprüft ist sie nur durch Messung.\n\nJedes Paar besteht aus zwei Dateien, `…-erste.wav` und `…-zweite.wav`, **pegelabgeglichen** (gleicher Effektivwert, Spitze höchstens −1 dBFS), höchstens 15 s lang. Welche Variante die erste ist, steht erst in `aufloesung.md`: bitte **erst urteilen, dann nachsehen**.\n\nJe Paar eintragen: das **Urteil** (z. B. „klingen gleich“, „erste klingt …“, „Einbruch bei 0:03 hörbar“) und **wer** gehört hat.\n"
    );
    let _ = writeln!(
        aufloesung,
        "# Auflösung der Hörmappe ({thema})\n\n**Erst nach dem Urteil lesen.** Reihenfolge und angewendete \
         Gewinne je Paar (der Gewinn gleicht beide Dateien auf denselben Effektivwert an):\n"
    );
    let mut letzte_frage = "";
    for (i, p) in paare.iter_mut().enumerate() {
        let nr = i + 1;
        if p.frage != letzte_frage {
            let _ = writeln!(protokoll, "\n## Gruppe {}\n", p.frage);
            letzte_frage = p.frage;
        }
        let (ga, gb) = angleichen(&mut p.a.1, &mut p.b.1);
        // Auf höchstens 15 s kürzen (Material, nicht Gewicht: kein Paar ist länger als 14 s gebaut).
        let grenze = (DATEI_MAX_S * f64::from(RATE)) as usize * 2;
        p.a.1.truncate(grenze);
        p.b.1.truncate(grenze);
        let a_erste = zufall.naechstes_u64() & 1 == 0;
        let (erste, zweite) = if a_erste { (&p.a, &p.b) } else { (&p.b, &p.a) };
        let name = format!("{}-{nr:02}", p.frage);
        let f_erste = ordner.join(format!("{name}-erste.wav"));
        let f_zweite = ordner.join(format!("{name}-zweite.wav"));
        gesamt += schreibe_wav(&f_erste, &erste.1);
        gesamt += schreibe_wav(&f_zweite, &zweite.1);
        assert!(gesamt <= MAPPE_MAX_BYTES, "die Mappe ist größer als 150 MB");
        let dauer = |x: &[f32]| x.len() as f64 / 2.0 / f64::from(RATE);
        let _ = writeln!(
            protokoll,
            "### {name}: {}\n\n\
             | Datei | Länge | Zeitstelle | Einstellung | A/B-Reihenfolge | Urteil | Wer |\n|---|---|---|---|---|---|---|\n\
             | `{name}-erste.wav` | {:.1} s | {} | {} | verdeckt (`aufloesung.md`) |  |  |\n\
             | `{name}-zweite.wav` | {:.1} s | {} | {} | verdeckt (`aufloesung.md`) |  |  |\n",
            p.titel,
            dauer(&erste.1),
            p.zeitstelle,
            p.einstellung,
            dauer(&zweite.1),
            p.zeitstelle,
            p.einstellung,
        );
        let _ = writeln!(
            aufloesung,
            "* **{name}** ({}): erste = *{}*, zweite = *{}* — Gewinne: Variante A {ga:+.2} dB, Variante B {gb:+.2} dB \
             (A = {}, B = {})",
            p.titel, erste.0, zweite.0, p.a.0, p.b.0
        );
    }
    let _ = writeln!(
        aufloesung,
        "\nGröße der Mappe: {:.1} MB in {} WAV-Dateien (Grenze 150 MB, 1 MB = 1 000 000 Byte).",
        gesamt as f64 / 1e6,
        paare.len() * 2
    );
    std::fs::write(ordner.join("HOERPROTOKOLL.md"), protokoll).expect("Protokoll");
    std::fs::write(ordner.join("aufloesung.md"), aufloesung).expect("Auflösung");
    eprintln!(
        "Hörmappe: {} Paare, {} WAV-Dateien, {:.1} MB in {}",
        paare.len(),
        paare.len() * 2,
        gesamt as f64 / 1e6,
        ordner.display()
    );
}

// Die Fragen F1 bis F9 hören synthetische Prüftöne. Dazu kommt Musik (Q08: Bass, Transienten, gehaltene Töne
// und Stereoanteile).

/// Q08 (eigenes Material, fester Seed): ein Stück Musik bei 124 bpm — Kick auf jeder Zählzeit (Tonhöhe fällt von 120 auf
/// 48 Hz: ein Transient mit Bass), Clap auf 2 und 4, eine Hi-Hat auf den Achteln dazwischen (abwechselnd links und
/// rechts), eine Bassfigur in Achteln (55 bis 110 Hz, mit Obertönen), ein gehaltener a-Moll-Akkord (links und rechts um
/// ±0,15 % gegeneinander verstimmt: eine breite, sich langsam drehende Fläche) und eine Pluck-Melodie mit zwei Echos auf
/// verschiedenen Seiten. Spitze bei −3 dBFS.
fn q08_musik(rate: u32, sekunden: f64, seed: u64) -> Fixture {
    use std::f64::consts::TAU;
    let sr = f64::from(rate);
    let n = (sekunden * sr).round() as usize;
    let schlag = 60.0 / 124.0;
    let (mut l, mut r) = (vec![0.0f64; n], vec![0.0f64; n]);
    let mut zufall = Zufall::neu(seed);
    let schlaege = (sekunden / schlag).ceil() as usize + 1;
    // Ein Ereignis aus `dauer_s` Sekunden ab `t0`; `f` liefert je Abstand vom Anfang (Sekunden) links und rechts.
    let lege = |t0: f64,
                dauer_s: f64,
                l: &mut [f64],
                r: &mut [f64],
                f: &mut dyn FnMut(f64) -> (f64, f64)| {
        let i0 = (t0 * sr).round() as usize;
        for j in 0..(dauer_s * sr) as usize {
            let i = i0 + j;
            if i >= n {
                break;
            }
            let (a, b) = f(j as f64 / sr);
            l[i] += a;
            r[i] += b;
        }
    };
    let bass_figur = [55.0, 55.0, 110.0, 55.0, 65.41, 55.0, 73.42, 82.41];
    let melodie = [440.0, 523.25, 659.26, 587.33, 523.25, 440.0, 392.0, 440.0];
    let mut pluck = vec![0.0f64; n];
    for k in 0..schlaege {
        let t0 = k as f64 * schlag;
        // Kick: Tonhöhe fällt, scharfer Einsatz (0,5 ms), Abfall 0,22 s.
        let mut phase = 0.0f64;
        lege(t0, 0.35, &mut l, &mut r, &mut |t: f64| {
            phase += TAU * (48.0 + 72.0 * (-t / 0.035).exp()) / sr;
            let x = 0.55 * (-t / 0.22).exp() * (1.0 - (-t / 0.0005).exp()) * phase.sin();
            (x, x)
        });
        // Clap auf 2 und 4: Rauschen durch einen Hochpass erster Ordnung (rund 1,3 kHz).
        if k % 2 == 1 {
            let (mut hp, mut vorher) = (0.0f64, 0.0f64);
            let zufall = &mut zufall;
            lege(t0, 0.18, &mut l, &mut r, &mut |t: f64| {
                let x = zufall.gleichverteilt();
                hp = 0.85 * (hp + x - vorher);
                vorher = x;
                let a = 0.22 * (-t / 0.06).exp() * hp;
                (a, 0.85 * a)
            });
        }
        // Hi-Hat auf dem Achtel danach: heller (rund 3,3 kHz), kurz, abwechselnd links und rechts.
        let (gl, gr) = if k % 2 == 0 { (0.8, 0.35) } else { (0.35, 0.8) };
        let (mut hp, mut vorher) = (0.0f64, 0.0f64);
        let zufall_h = &mut zufall;
        lege(t0 + schlag / 2.0, 0.09, &mut l, &mut r, &mut |t: f64| {
            let x = zufall_h.gleichverteilt();
            hp = 0.7 * (hp + x - vorher);
            vorher = x;
            let a = 0.12 * (-t / 0.025).exp() * hp;
            (gl * a, gr * a)
        });
        // Bass: zwei Achtel je Schlag, Einsatz 3 ms, Ausklang in den letzten 8 ms der Note.
        for h in 0..2 {
            let hz = bass_figur[(2 * k + h) % bass_figur.len()];
            let dauer = schlag / 2.0;
            let mut phase = 0.0f64;
            lege(
                t0 + h as f64 * dauer,
                dauer,
                &mut l,
                &mut r,
                &mut |t: f64| {
                    phase += TAU * hz / sr;
                    let huelle = (t / 0.003).min(1.0)
                        * ((dauer - t) / 0.008).clamp(0.0, 1.0)
                        * (0.6 + 0.4 * (-t / 0.1).exp());
                    let x = 0.32
                        * huelle
                        * (phase.sin() + 0.35 * (2.0 * phase).sin() + 0.12 * (3.0 * phase).sin());
                    (x, x)
                },
            );
        }
        // Pluck auf jedem zweiten Schlag, erst mono gesammelt (die Echos kommen danach).
        if k % 2 == 0 {
            let hz = melodie[(k / 2) % melodie.len()];
            let i0 = (t0 * sr).round() as usize;
            for j in 0..(0.6 * sr) as usize {
                let i = i0 + j;
                if i >= n {
                    break;
                }
                let t = j as f64 / sr;
                let p = TAU * hz * t;
                pluck[i] += 0.10
                    * (-t / 0.18).exp()
                    * (1.0 - (-t / 0.001).exp())
                    * (p.sin() + 0.25 * (3.0 * p).sin());
            }
        }
    }
    // Der gehaltene Akkord: a-Moll, links und rechts gegeneinander verstimmt, mit zufälliger Anfangsphase.
    for hz in [220.0, 261.63, 329.63] {
        let (pl, pr) = (zufall.gleichverteilt() * TAU, zufall.gleichverteilt() * TAU);
        for i in 0..n {
            let t = i as f64 / sr;
            let ein = (t / 0.3).min(1.0);
            l[i] += 0.05 * ein * (TAU * hz * 0.9985 * t + pl).sin();
            r[i] += 0.05 * ein * (TAU * hz * 1.0015 * t + pr).sin();
        }
    }
    // Der Pluck in der Mitte rechts, mit einem Echo links (180 ms) und einem rechts (270 ms).
    let (el, er) = ((0.18 * sr) as usize, (0.27 * sr) as usize);
    for i in 0..n {
        l[i] += 0.6 * pluck[i] + if i >= el { 0.35 * pluck[i - el] } else { 0.0 };
        r[i] += pluck[i] + if i >= er { 0.25 * pluck[i - er] } else { 0.0 };
    }
    let spitze_roh = l.iter().chain(&r).fold(0.0f64, |m, x| m.max(x.abs()));
    let g = 10f64.powf(-3.0 / 20.0) / spitze_roh.max(f64::MIN_POSITIVE);
    let pcm: Vec<f32> = l
        .iter()
        .zip(&r)
        .flat_map(|(&a, &b)| [(a * g) as f32, (b * g) as f32])
        .collect();
    Fixture {
        id: "Q08",
        name: format!(
            "Q08 eigene Musik 124 bpm (Kick, Clap, Hi-Hat, Bass, Akkord, Pluck mit Echo), {rate} Hz, {n} Frames, Seed {seed:#x}"
        ),
        rate,
        pcm,
        seed: Some(seed),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Urteil {
    /// Eine Fassung ist bearbeitet (schneller, langsamer, höher, tiefer): Klingt sie sauber?
    Artefakte,
    /// Zwei Fassungen desselben Übergangs: Knackt eine?
    Knacks,
}

struct HoerPaar {
    kennung: &'static str,
    frage: &'static str,
    einstellung: &'static str,
    zeitstelle: &'static str,
    urteil: Urteil,
    a: (&'static str, Vec<f32>),
    b: (&'static str, Vec<f32>),
}

fn fr(rate: u32, sekunden: f64) -> usize {
    (sekunden * f64::from(rate)).round() as usize
}

/// Ein Stück der Quelle, verschachtelt.
fn stueck(q: &Fixture, von_s: f64, bis_s: f64) -> Vec<f32> {
    q.pcm[fr(q.rate, von_s) * 2..fr(q.rate, bis_s) * 2].to_vec()
}

/// Blendet Anfang und Ende einer Datei über 10 ms (beide Fassungen eines Paares gleich): Ein Ausschnitt beginnt mitten
/// in der Musik und soll nicht selbst knacken.
fn raender(mut x: Vec<f32>) -> Vec<f32> {
    let frames = x.len() / 2;
    let n = (RATE as usize / 100).min(frames / 2);
    for i in 0..n {
        let g = i as f32 / n as f32;
        let j = frames - 1 - i;
        for k in [2 * i, 2 * i + 1, 2 * j, 2 * j + 1] {
            x[k] *= g;
        }
    }
    x
}

/// Das Deck spielt `q` ab `start_s` mit Key-Lock und Tempo; `weiche` stellt nach dem Laden die Vergleichsfassung ein.
/// Nach `vor_s` Sekunden Ausgabe geschieht `tat`, danach klingen noch `nach_s` Sekunden. Das Deck allein ist Bit für Bit
/// der Produktions-Callback am Abgriff vor den Kanaleffekten (`uebergang.rs`).
fn deck_q08(
    q: &Fixture,
    start_s: f64,
    (keylock, tempo): (bool, f64),
    weiche: fn(&mut Deck),
    vor_s: f64,
    tat: fn(&mut Deck, &Fixture),
    nach_s: f64,
) -> Vec<f32> {
    let mut d = Deck::neu(RATE as f32);
    assert!(
        d.lade(q.track()).is_none(),
        "erstes Laden gibt nichts zurück"
    );
    weiche(&mut d);
    d.setze_keylock(keylock);
    d.setze_pitch(tempo);
    d.suche(fr(q.rate, start_s) as u64);
    d.play();
    let mut aus = Vec::with_capacity(fr(RATE, vor_s + nach_s) * 2);
    deck_bis(&mut d, fr(RATE, vor_s), &mut aus);
    tat(&mut d, q);
    deck_bis(&mut d, fr(RATE, vor_s + nach_s), &mut aus);
    aus
}

/// Ein Takt bei 124 bpm in Frames der Quelle.
fn takt(q: &Fixture) -> u64 {
    (4.0 * 60.0 / 124.0 * f64::from(q.rate)).round() as u64
}

fn nichts(_: &mut Deck) {}

fn q08_paare() -> Vec<HoerPaar> {
    use crate::projekt::PitchMode;
    use crate::ressourcen::tonhoehe::verstimme;
    let q = q08_musik(RATE, 9.0, SEED);
    let q44 = q08_musik(44_100, 9.0, SEED);
    let original = || raender(stueck(&q, 1.0, 7.0));
    let gestimmt = |halbtoene: f64| {
        raender(
            verstimme(
                stueck(&q, 1.0, 7.0),
                RATE,
                halbtoene,
                PitchMode::PreserveDuration,
                &mut || false,
            )
            .expect("die Tonhöhe lässt sich rechnen"),
        )
    };
    let ohne = |_: &mut Deck, _: &Fixture| {};
    let sprung = |d: &mut Deck, q: &Fixture| d.suche(fr(q.rate, 6.0) as u64);
    let schleife = |d: &mut Deck, q: &Fixture| {
        let von = d.position();
        d.setze_loop(von, von + takt(q));
    };
    let keylock_an = |d: &mut Deck, _: &Fixture| d.setze_keylock(true);
    // Der harte Schnitt: dieselben zwei Stellen ohne Hülle aneinander (das Deck spielt bei Tempo 1,0 an 48 kHz die Quelle
    // Bit für Bit).
    let harter_schnitt = {
        let mut x = stueck(&q, 1.0, 3.0);
        x.extend(stueck(&q, 6.0, 9.0));
        x
    };
    crate::deck::naht_ohne_reparatur(true);
    let naht_alt = deck_q08(&q44, 1.0, (false, 1.08), nichts, 1.0, schleife, 5.0);
    crate::deck::naht_ohne_reparatur(false);
    vec![
        HoerPaar {
            kennung: "A-01",
            frage: "Key-Lock +8 %: Ist die schnellere Fassung frei von Flattern im Bass, doppelten oder verwaschenen Schlägen und schwankenden Flächen?",
            einstellung: "Deck mit Key-Lock bei Tempo 1,08 gegen die unveränderte Quelle (derselbe Ausschnitt 0:01 bis 0:07 der Quelle; die schnellere Datei ist darum kürzer)",
            zeitstelle: "ganze Datei",
            urteil: Urteil::Artefakte,
            a: ("Original (Quelle unverändert)", original()),
            b: (
                "Deck mit Key-Lock, Tempo 1,08",
                raender(deck_q08(
                    &q,
                    1.0,
                    (true, 1.08),
                    nichts,
                    6.0 / 1.08,
                    ohne,
                    0.0,
                )),
            ),
        },
        HoerPaar {
            kennung: "A-02",
            frage: "Key-Lock −8 %: Ist die langsamere Fassung frei von Flattern, doppelten Schlägen und Hall?",
            einstellung: "Deck mit Key-Lock bei Tempo 0,92 gegen die unveränderte Quelle (derselbe Ausschnitt; die langsamere Datei ist länger)",
            zeitstelle: "ganze Datei",
            urteil: Urteil::Artefakte,
            a: ("Original (Quelle unverändert)", original()),
            b: (
                "Deck mit Key-Lock, Tempo 0,92",
                raender(deck_q08(
                    &q,
                    1.0,
                    (true, 0.92),
                    nichts,
                    6.0 / 0.92,
                    ohne,
                    0.0,
                )),
            ),
        },
        HoerPaar {
            kennung: "B-03",
            frage: "Clip-Tonhöhe im Schnitt +2 Halbtöne, Länge gehalten: Klingt die höhere Fassung sauber (nur höher, nicht flatternd oder verhallt)?",
            einstellung: "die gerenderte Tonhöhe eines Schnitt-Clips gegen die Quelle",
            zeitstelle: "ganze Datei",
            urteil: Urteil::Artefakte,
            a: ("Original (Quelle unverändert)", original()),
            b: ("Clip-Tonhöhe +2 Halbtöne, Länge gehalten", gestimmt(2.0)),
        },
        HoerPaar {
            kennung: "B-04",
            frage: "Clip-Tonhöhe im Schnitt −3 Halbtöne, Länge gehalten: Klingt die tiefere Fassung sauber?",
            einstellung: "wie B-03, drei Halbtöne tiefer",
            zeitstelle: "ganze Datei",
            urteil: Urteil::Artefakte,
            a: ("Original (Quelle unverändert)", original()),
            b: ("Clip-Tonhöhe −3 Halbtöne, Länge gehalten", gestimmt(-3.0)),
        },
        HoerPaar {
            kennung: "C-05",
            frage: "Sprung im Lauf ohne Key-Lock: Knackt es an der Sprungstelle?",
            einstellung: "Tempo 1,0, ein Sprung von 0:03 auf 0:06 der Quelle; die eine Fassung ist das Deck (Blende über 128 Frames), die andere der harte Schnitt derselben zwei Stellen (die Kontrolle)",
            zeitstelle: "0:02,0 der Datei",
            urteil: Urteil::Knacks,
            a: (
                "harter Schnitt ohne Hülle (Kontrolle)",
                raender(harter_schnitt),
            ),
            b: (
                "Deck (Blende)",
                raender(deck_q08(&q, 1.0, (false, 1.0), nichts, 2.0, sprung, 3.0)),
            ),
        },
        HoerPaar {
            kennung: "C-06",
            frage: "Sprung im Lauf mit Key-Lock: Knackt es an der Sprungstelle, oder klingt die alte Stelle nach?",
            einstellung: "Key-Lock an, Tempo 1,0, ein Sprung von 0:03 auf 0:06 der Quelle; die eine Fassung ist die Kontrolle (weder Halte-Blende noch Leeren des Dehners), die andere das Deck",
            zeitstelle: "0:02,0 der Datei",
            urteil: Urteil::Knacks,
            a: (
                "Kontrolle",
                raender(deck_q08(
                    &q,
                    1.0,
                    (true, 1.0),
                    Deck::pfad_stand_ohne_reparatur,
                    2.0,
                    sprung,
                    3.0,
                )),
            ),
            b: (
                "Deck (Halte-Blende, Leeren)",
                raender(deck_q08(&q, 1.0, (true, 1.0), nichts, 2.0, sprung, 3.0)),
            ),
        },
        HoerPaar {
            kennung: "C-07",
            frage: "Beatloop über einen Takt, Quelle 44,1 kHz, Tempo 1,08 ohne Key-Lock: Knackt es bei jedem Umlauf?",
            einstellung: "die Schleife beginnt bei 0:01 an der Stelle des Zeigers und ist einen Takt lang (124 bpm); die eine Fassung ist die Kontrolle (periodische Fortsetzung hinter dem Schleifenende), die andere das Deck",
            zeitstelle: "ab 0:02,8 der Datei, etwa alle 1,8 s",
            urteil: Urteil::Knacks,
            a: ("Kontrolle", raender(naht_alt)),
            b: (
                "Deck (hinter dem Ende hält das letzte Frame)",
                raender(deck_q08(
                    &q44,
                    1.0,
                    (false, 1.08),
                    nichts,
                    1.0,
                    schleife,
                    5.0,
                )),
            ),
        },
        HoerPaar {
            kennung: "C-08",
            frage: "Beatloop über einen Takt mit Key-Lock: Knackt es bei jedem Umlauf?",
            einstellung: "Key-Lock an, Tempo 1,0, Quelle 48 kHz; die Schleife beginnt bei 0:01 an der Stelle des Zeigers; die eine Fassung ist die Kontrolle (nichts am Wrap), die andere das Deck",
            zeitstelle: "ab 0:02,9 der Datei, etwa alle 1,9 s",
            urteil: Urteil::Knacks,
            a: (
                "Kontrolle",
                raender(deck_q08(
                    &q,
                    1.0,
                    (true, 1.0),
                    Deck::wrap_ohne_reparatur,
                    1.0,
                    schleife,
                    5.0,
                )),
            ),
            b: (
                "Deck (Blende am Eingang des Dehners)",
                raender(deck_q08(&q, 1.0, (true, 1.0), nichts, 1.0, schleife, 5.0)),
            ),
        },
        HoerPaar {
            kennung: "C-09",
            frage: "Key-Lock einschalten im Lauf bei Tempo 1,08: Knackt es oder setzt der Ton kurz aus?",
            einstellung: "Varispeed bei Tempo 1,08, bei 0:02 der Datei wird Key-Lock eingeschaltet (die Tonhöhe fällt um gut einen Halbton auf die der Quelle); die eine Fassung ist die Kontrolle (ohne Halte-Blende), die andere das Deck",
            zeitstelle: "0:02,0 der Datei",
            urteil: Urteil::Knacks,
            a: (
                "Kontrolle",
                raender(deck_q08(
                    &q,
                    1.0,
                    (false, 1.08),
                    Deck::pfad_stand_ohne_reparatur,
                    2.0,
                    keylock_an,
                    3.0,
                )),
            ),
            b: (
                "Deck (Halte-Blende)",
                raender(deck_q08(
                    &q,
                    1.0,
                    (false, 1.08),
                    nichts,
                    2.0,
                    keylock_an,
                    3.0,
                )),
            ),
        },
    ]
}

fn schreibe_mappe_b(mut paare: Vec<HoerPaar>, ordner: &Path) {
    let mut zufall = Zufall::neu(SEED ^ 0x4d55_5349_4b50_4152);
    let mut urteil = String::new();
    let mut aufloesung = String::new();
    let mut gesamt: u64 = 0;
    let _ = writeln!(
        urteil,
        "# Hörurteil: Pitch, Warping und Übergänge an Musik\n\n**So geht es:** Höre je Paar erst `…-erste.wav`, dann `…-zweite.wav` (beide sind gleich laut, höchstens 8 s lang) über Kopfhörer bei gewohnter Lautstärke, an der genannten Zeitstelle auch zweimal. Kreuze je Paar **ein** Urteil an und schreibe in einem Stichwort dazu, was du hörst, und wo. Erst danach `aufloesung.md` öffnen: Dort steht, welche Datei welche Fassung ist.\n\nMaterial: eigene Musik (errechnet, immer gleich: Kick, Clap, Hi-Hat, Bass, gehaltener Akkord, Pluck mit Echos), 48 kHz, 16 Bit, Stereo. Die Dateien sind nur gemessen, nicht angehört.\n\nWer: ______________________ · Datum: ____________ · Wiedergabe (Kopfhörer/Lautsprecher, Gerät): ______________________\n"
    );
    let _ = writeln!(
        aufloesung,
        "# Auflösung der Hörmappe (Musik)\n\n**Erst nach dem Urteil lesen.** Je Paar: welche Datei welche Fassung ist, \
         der angewendete Gewinn (beide auf denselben Effektivwert, Spitze höchstens −1 dBFS) und ein Abdruck der Samples \
         (FNV-1a über die Bitmuster).\n"
    );
    for p in &mut paare {
        let (ga, gb) = angleichen(&mut p.a.1, &mut p.b.1);
        let (ra, rb) = (effektivwert(&p.a.1), effektivwert(&p.b.1));
        assert!(
            (db(ra) - db(rb)).abs() < 0.01,
            "{}: nicht pegelgleich ({:.3} gegen {:.3} dBFS)",
            p.kennung,
            db(ra),
            db(rb)
        );
        assert!(
            spitze(&p.a.1).max(spitze(&p.b.1)) <= spitze_max() + 1e-6,
            "{}: Spitze über −1 dBFS",
            p.kennung
        );
        for x in [&p.a.1, &p.b.1] {
            assert!(
                x.len() / 2 <= 8 * RATE as usize + RATE as usize / 2,
                "{}: länger als 8,5 s",
                p.kennung
            );
        }
        let a_erste = zufall.naechstes_u64() & 1 == 0;
        let (erste, zweite) = if a_erste { (&p.a, &p.b) } else { (&p.b, &p.a) };
        gesamt += schreibe_wav(&ordner.join(format!("{}-erste.wav", p.kennung)), &erste.1);
        gesamt += schreibe_wav(&ordner.join(format!("{}-zweite.wav", p.kennung)), &zweite.1);
        let dauer = |x: &[f32]| x.len() as f64 / 2.0 / f64::from(RATE);
        let abdruck = |x: &[f32]| super::fixtures::fnv1a(x.iter().map(|s| u64::from(s.to_bits())));
        let wahl = match p.urteil {
            Urteil::Artefakte => {
                "- [ ] beide klingen sauber\n- [ ] die bearbeitete Fassung hat leichte Artefakte\n- [ ] die bearbeitete Fassung hat störende Artefakte"
            }
            Urteil::Knacks => {
                "- [ ] die erste knackt oder setzt aus\n- [ ] die zweite knackt oder setzt aus\n- [ ] beide\n- [ ] keine"
            }
        };
        let _ = writeln!(
            urteil,
            "\n## {} — {}\n\nDateien: `{k}-erste.wav` ({:.1} s), `{k}-zweite.wav` ({:.1} s) · hinhören: {} \n\nEinstellung: {}\n\n{wahl}\n\n\
             Was zu hören ist (Stichwort, Zeitstelle): \n",
            p.kennung,
            p.frage,
            dauer(&erste.1),
            dauer(&zweite.1),
            p.zeitstelle,
            p.einstellung,
            k = p.kennung,
        );
        let _ = writeln!(
            aufloesung,
            "* **{}**: erste = *{}*, zweite = *{}* — Gewinne: {} {ga:+.2} dB, {} {gb:+.2} dB — Abdruck erste {:016x}, zweite {:016x}",
            p.kennung,
            erste.0,
            zweite.0,
            p.a.0,
            p.b.0,
            abdruck(&erste.1),
            abdruck(&zweite.1),
        );
    }
    let _ = writeln!(
        aufloesung,
        "\nGröße der Mappe: {:.1} MB in {} WAV-Dateien (1 MB = 1 000 000 Byte).",
        gesamt as f64 / 1e6,
        paare.len() * 2
    );
    std::fs::write(ordner.join("URTEIL.md"), urteil).expect("Formular");
    std::fs::write(ordner.join("aufloesung.md"), aufloesung).expect("Auflösung");
    eprintln!(
        "Hörmappe: {} Paare, {} WAV-Dateien, {:.1} MB in {}",
        paare.len(),
        paare.len() * 2,
        gesamt as f64 / 1e6,
        ordner.display()
    );
}

/// Spielt nichts ab.
#[test]
#[ignore = "erzeugt die Hörmappe mit Musik; Aufruf: cargo test --bin hades-engine -- --ignored --exact audio::referenz::hoermappe::hoermappe_erzeugen_b"]
fn hoermappe_erzeugen_b() {
    let ordner = std::env::var_os("HADES_PROBE_HOERMAPPE").map_or_else(
        || PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../target/hoermappe")),
        PathBuf::from,
    );
    std::fs::create_dir_all(&ordner).expect("Ordner");
    schreibe_mappe_b(q08_paare(), &ordner);
}

/// Q08 ist, was es sein soll: fest im Seed, mit Bass, Transienten, gehaltenen Tönen und Stereoanteilen — gemessen,
/// nicht behauptet. Ein anderer Seed gibt anderes Material (die Kontrolle des Abdrucks).
#[test]
fn das_material_hat_bass_transienten_und_stereo() {
    let q = q08_musik(RATE, 4.0, SEED);
    assert_eq!(
        q.hash(),
        q08_musik(RATE, 4.0, SEED).hash(),
        "nicht deterministisch"
    );
    assert_ne!(
        q.hash(),
        q08_musik(RATE, 4.0, SEED + 1).hash(),
        "der Seed wirkt nicht"
    );
    let (l, r) = (q.kanal(0), q.kanal(1));
    // Stereo: die Seiten sind verwandt, aber nicht gleich.
    let (mut sll, mut srr, mut slr) = (0.0f64, 0.0f64, 0.0f64);
    for (&a, &b) in l.iter().zip(&r) {
        let (a, b) = (f64::from(a), f64::from(b));
        sll += a * a;
        srr += b * b;
        slr += a * b;
    }
    let korrelation = slr / (sll * srr).sqrt();
    assert!(
        (0.3..0.995).contains(&korrelation),
        "Korrelation der Seiten {korrelation}"
    );
    // Bass: ein großer Teil der Energie unter 150 Hz (einpoliger Tiefpass, 150 Hz).
    let a = (-std::f64::consts::TAU * 150.0 / f64::from(RATE)).exp();
    let mut y = 0.0f64;
    let tief: f64 = l
        .iter()
        .map(|&x| {
            y = (1.0 - a) * f64::from(x) + a * y;
            y * y
        })
        .sum();
    assert!(
        tief / sll > 0.2,
        "zu wenig Bass: {:.3} der Energie unter 150 Hz",
        tief / sll
    );
    // Transienten: in 10 ms nach jeder Zählzeit steigt der Pegel deutlich.
    let schlag = fr(RATE, 60.0 / 124.0);
    for k in 1..7 {
        let vor = effektivwert(&l[k * schlag - 480..k * schlag]);
        let nach = effektivwert(&l[k * schlag + 48..k * schlag + 528]);
        assert!(
            nach > 1.5 * vor,
            "Schlag {k}: kein Einsatz ({vor:.3} gegen {nach:.3})"
        );
    }
    // Gehaltene Töne: ein stiller Moment zwischen den Schlägen trägt noch den Akkord (nie unter −40 dBFS).
    let ruhe = effektivwert(&r[schlag * 3 - 2_400..schlag * 3 - 1_200]);
    assert!(
        db(ruhe) > -40.0,
        "kein gehaltener Ton: {:.1} dBFS",
        db(ruhe)
    );
    assert!(q.spitze() <= 0.71, "Spitze {}", q.spitze());
}
