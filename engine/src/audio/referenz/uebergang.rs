//! Der Mixer ruft je Frame dieselbe Funktion des Decks (`audio/engine.rs`), und hinter ihm sind Trim, Isolator und Filter bei neutralen
//! Reglern ein bitgleicher Durchgang — darum muss der Abgriff `VorKanalfx` das Modell Bit für Bit sein, und die Zahlen aus `pitch.rs`
//! (Tonhöhe, Dauer, Einsätze, L/R, Ambience) gelten damit am Produktionsweg.
//!
//! Kontrollen (jede muss rot werden, und zwar am genannten Messwert): ein Ereignis um einen Frame später im Modell macht den Vergleich
//! rot (die Zeitlage ist auf den Frame aufgelöst). Ein falsches Tempo macht den Vergleich und die Dauer rot, eine falsche Erwartung (Key-Lock
//! statt Varispeed) die Tonhöhe.
//!
//! Pipeline-ID: `TONHOEHE-CB-G2-TRANSPARENT-48000` (Callback), `TONHOEHE-DECK-48000` (das Modell in den Kontrollen).

use std::f64::consts::{PI, TAU};

use super::abgriff::Abgriffstelle;
use super::block::{laengste_nullstrecke, leisestes_fenster};
use super::ergebnis::{Ergebnis, melde_gefallene};
use super::fixtures::Fixture;
use super::gemeinsam::{frames_aus, groesster_schritt, kopf, pruefe_ehrlichen_lauf};
use super::messung::{differenz, seite};
use super::pitch::{ANLAUF_S, FENSTER, GATE_ZELLEN, cent, q09_bass, q10_ton, schaetze_hz};
use super::sitzung::{Aufbau, Aufnahme, Blockplan, Eingriff, Lauf, Sitzung, deck, kanaele_setzen};
use super::vertrag::{PITCH_FEHLER_CENT, RATE_HAUPT, ZEITFEHLER_FRAMES};
use crate::commands::AudioBefehl;
use crate::deck::Deck;

const RATE: u32 = RATE_HAUPT;
/// Die Amplitude des gehaltenen Tons (`q10_ton`).
const TON_AMPLITUDE: f64 = 0.5;
/// Der Klickmesser: höchstens der natürliche Anstieg des klingenden Tons mal 1,3 plus 0,01.
const KLICK_FAKTOR: f64 = 1.3;
const KLICK_SOCKEL: f64 = 0.01;
/// Ab hier wird gemessen: hinter der Einblendung des Decks (8 ms) und dem Anlauf des Dehners.
const MESSBEGINN: usize = 2_000;
/// Der Frame, auf dem Sprung, Tempowechsel und Umschalten liegen, und der, auf dem eine Schleife gesetzt wird.
const EREIGNIS: usize = 24_000;
const SCHLEIFE_SETZEN: usize = 12_000;
/// Wie viele Umläufe eine Schleife im Lauf mindestens macht.
const WRAPS_MIN: usize = 4;
/// Das vereinbarte Übergangsfenster eines Pfadwechsels unter Key-Lock (ein Sprung, das Einschalten im Lauf): Die
/// Halte-Blende (128 Frames) blendet vom letzten Ausgabewert in den frisch geleerten Dehner, der erst über das Fenster
/// seines ersten Blocks hochläuft. Dort darf der Ausgang leise sein; eine Nullstrecke oder eine Kante darf er auch dort
/// nicht haben.
const ANLAUF_FENSTER: usize = 600;

fn neuer_fall(test_id: &'static str, fall: &str) -> Ergebnis {
    Ergebnis::neu(test_id, fall, &format!("TONHOEHE-CB-G2-TRANSPARENT-{RATE}")).bereich("TONHOEHE")
}

fn neuer_modellfall(test_id: &'static str, fall: &str) -> Ergebnis {
    Ergebnis::neu(test_id, fall, &format!("TONHOEHE-DECK-{RATE}")).deck("TONHOEHE")
}

// ── Taten, Modell und Callback ──────────────────────────────────────────────────────

/// Was am Deck geschieht, auf einem Frame.
#[derive(Clone, Copy, Debug)]
enum Tat {
    /// `DeckSuche`: ein Sprung im Lauf.
    Suche(u64),
    /// `DeckLoop` an der Stelle des Zeigers.
    Schleife(u64, u64),
    /// `DeckPitch`: ein Tempowechsel.
    Tempo(f64),
    /// `DeckKeylock`: Umschalten im Lauf.
    Keylock(bool),
    /// Nichts — nur die Blockgrenze (das Loopende).
    Grenze,
}

impl Tat {
    fn name(self) -> String {
        match self {
            Self::Suche(f) => format!("DeckSuche auf {f} (die Blockgrenze liegt genau hier)"),
            Self::Schleife(a, b) => format!("DeckLoop {a}..{b} an der Stelle des Zeigers"),
            Self::Tempo(t) => format!("DeckPitch {t} (die Blockgrenze liegt genau hier)"),
            Self::Keylock(an) => format!(
                "DeckKeylock {} im Lauf (die Blockgrenze liegt genau hier)",
                if an { "an" } else { "aus" }
            ),
            Self::Grenze => "Loopende (die Blockgrenze liegt genau hier)".to_string(),
        }
    }

    fn befehle(self) -> Vec<AudioBefehl> {
        let d = deck(0);
        match self {
            Self::Suche(f) => vec![AudioBefehl::DeckSuche(d, f)],
            Self::Schleife(a, b) => vec![AudioBefehl::DeckLoop(d, a, b)],
            Self::Tempo(t) => vec![AudioBefehl::DeckPitch(d, t)],
            Self::Keylock(an) => vec![AudioBefehl::DeckKeylock(d, an)],
            Self::Grenze => Vec::new(),
        }
    }

    /// Dieselbe Tat am Deck allein — genau der Arm, den `Mixer::befehl` für den Befehl nimmt.
    fn am_deck(self, d: &mut Deck) {
        match self {
            Self::Suche(f) => d.suche(f),
            Self::Schleife(a, b) => d.setze_loop(a, b),
            Self::Tempo(t) => d.setze_pitch(t),
            Self::Keylock(an) => d.setze_keylock(an),
            Self::Grenze => {}
        }
    }
}

/// Was das Deck allein gespielt hat — das Modell des Callbacks.
struct Modell {
    links: Vec<f32>,
    rechts: Vec<f32>,
    wraps: Vec<usize>,
    ende: Option<usize>,
}

/// Das Deck allein: Laden, Key-Lock, Tempo, Play — in der Reihenfolge des Setups der Sitzung —, dann je Frame die Taten
/// vor dem Frame, auf dem sie liegen. `weiche` stellt nach dem Laden eine Testweiche des Decks (wie die Hörmappe sie
/// stellt); im echten Fall tut sie nichts.
fn modell(
    q: &Fixture,
    keylock: bool,
    tempo: f64,
    frames: usize,
    taten: &[(usize, Tat)],
    weiche: fn(&mut Deck),
) -> Modell {
    let mut d = Deck::neu(RATE as f32);
    assert!(
        d.lade(q.track()).is_none(),
        "erstes Laden gibt nichts zurück"
    );
    weiche(&mut d);
    d.setze_keylock(keylock);
    d.setze_pitch(tempo);
    d.play();
    let mut m = Modell {
        links: Vec::with_capacity(frames),
        rechts: Vec::with_capacity(frames),
        wraps: Vec::new(),
        ende: None,
    };
    let mut naechste = 0usize;
    for n in 0..frames {
        while let Some(&(frame, tat)) = taten.get(naechste) {
            if frame != n {
                break;
            }
            tat.am_deck(&mut d);
            naechste += 1;
        }
        let vorher = d.position();
        let (l, r) = d.naechster_frame();
        if d.position() < vorher {
            m.wraps.push(n);
        }
        if m.ende.is_none() && d.am_ende() {
            m.ende = Some(n + 1);
        }
        m.links.push(l);
        m.rechts.push(r);
    }
    assert_eq!(
        naechste,
        taten.len(),
        "nicht alle Taten liefen (unsortiert?)"
    );
    m
}

/// Derselbe Ablauf im Produktions-Callback: das Setup zeitlos durch den Befehlsring, dann jede Tat als Eingriff auf ihrem
/// Frame — die Sitzung teilt den Block dort.
fn im_callback(
    q: &Fixture,
    keylock: bool,
    tempo: f64,
    frames: usize,
    taten: &[(usize, Tat)],
    plan: &Blockplan,
) -> Aufnahme {
    let d = deck(0);
    let mut s = Sitzung::neu(Aufbau::stereo(RATE));
    s.befehle_anwenden(vec![
        kanaele_setzen(1),
        AudioBefehl::DeckLade(d, q.track()),
        AudioBefehl::DeckGainDb(d, 0.0),
        AudioBefehl::DeckKeylock(d, keylock),
        AudioBefehl::DeckPitch(d, tempo),
        AudioBefehl::DeckPlay(d),
    ]);
    let eingriffe = taten
        .iter()
        .map(|&(frame, tat)| Eingriff::neu(frame, &tat.name(), tat.befehle()))
        .collect();
    s.lauf(Lauf {
        frames,
        aktive_kanaele: 1,
        blockplan: plan,
        eingriffe,
    })
}

/// Beide Seiten des Abgriffs vor den Kanaleffekten (hinter Trim, Isolator und Filter).
fn vor_kanalfx(a: &Aufnahme) -> (Vec<f32>, Vec<f32>) {
    let spur = a.rekorder.kanal(Abgriffstelle::VorKanalfx, 0);
    (seite(spur, 0), seite(spur, 1))
}

/// Ob jedes Ereignis auf einer Blockgrenze liegt: Ein Block beginnt genau auf seinem Frame.
fn liegt_auf_blockgrenzen(a: &Aufnahme, taten: &[(usize, Tat)]) -> bool {
    let mut anfaenge = Vec::with_capacity(a.bloecke.len());
    let mut pos = 0usize;
    for &b in &a.bloecke {
        anfaenge.push(pos);
        pos += b;
    }
    taten.iter().all(|(f, _)| anfaenge.binary_search(f).is_ok())
}

fn plaene() -> Vec<Blockplan> {
    vec![
        Blockplan::fest(480),
        Blockplan::fest(127),
        Blockplan::fest(1_024),
        Blockplan::wechselnd(),
    ]
}

/// Ein Fall am Produktions-Callback. `modell_tempo` ist das Tempo des Modells (in der Kontrolle ein anderes als
/// das gefahrene), `soll_keylock` die Annahme, mit der die Tonhöhe erwartet wird (in der Kontrolle die falsche).
fn pitch_am_callback(
    q: &Fixture,
    hz: f64,
    keylock: bool,
    tempo: f64,
    modell_tempo: f64,
    soll_keylock: bool,
) -> Ergebnis {
    let mut e = neuer_fall(
        "PITCH-01",
        &format!(
            "callback_{}_{hz}hz_quelle{}_{}_{tempo}",
            q.id.to_lowercase(),
            q.rate,
            if keylock { "keylock" } else { "varispeed" }
        ),
    );
    e.quelle(&q.name, &q.hash_hex());
    let schritt = f64::from(q.rate) / f64::from(RATE) * tempo;
    let ideal = (q.frames() as f64 / schritt).ceil();
    let frames = ideal as usize + 2_048;
    let m = modell(q, keylock, modell_tempo, frames, &[], |_| {});
    let mut erster: Option<(String, Vec<f32>)> = None;
    for plan in [Blockplan::fest(480), Blockplan::wechselnd()] {
        let a = im_callback(q, keylock, tempo, frames, &[], &plan);
        kopf(&mut e, &a, &plan, 1);
        pruefe_ehrlichen_lauf(&mut e, &a);
        let (l, r) = vor_kanalfx(&a);
        e.pruefe_wahr(
            &format!("callback_ist_das_deck_bitgleich_{}", plan.name()),
            differenz(&l, &m.links).bitgleich && differenz(&r, &m.rechts).bitgleich,
            "der Abgriff VorKanalfx gegen das Deck allein, beide Seiten, alle Frames",
        );
        if let Some((name, x)) = &erster {
            e.pruefe_wahr(
                "blockplaene_bitgleich",
                differenz(&l, x).bitgleich,
                &format!("{} gegen {name}", plan.name()),
            );
        } else {
            // Die Tonhöhe am Gerätepuffer (hinter der Masterstufe): dieselbe Stelle wie in `pitch.rs`, um die
            // Leitung der Masterstufe versetzt.
            let (geraet, _) = a.master();
            let ab = frames_aus(RATE, ANLAUF_S) + a.aufbau.leitung();
            let f = schaetze_hz(&geraet[ab..ab + FENSTER]);
            let soll = if soll_keylock { hz } else { hz * tempo };
            e.protokoll("tonhoehe_geraet_hz", f, "Hz");
            e.protokoll("tonhoehe_soll_hz", soll, "Hz");
            e.pruefe_max(
                "tonhoehenfehler_am_geraet_cent",
                cent(f, soll).abs(),
                PITCH_FEHLER_CENT,
                "Cent",
            );
            erster = Some((plan.name().to_string(), l));
        }
    }
    // Die Dauer: wann das Modell — Bit für Bit der Callback — das Dateiende erreicht, gegen `⌈N / Schritt⌉`.
    let ende = m.ende.map_or(f64::INFINITY, |n| n as f64);
    e.protokoll("ende_frames", ende, "Frames");
    e.protokoll("ende_ideal_frames", ideal, "Frames");
    e.pruefe_max(
        "dauerfehler_zielframes",
        (ende - ideal).abs(),
        ZEITFEHLER_FRAMES,
        "Frames",
    );
    e
}

#[test]
fn pitch_01_der_produktions_callback_spielt_das_gemessene_deck() {
    let ton = q10_ton(RATE, 2.0, 440.0);
    let ton44 = q10_ton(44_100, 2.0, 440.0);
    let bass = q09_bass(RATE, 2.0);
    let mut gefallen = Vec::new();
    for (q, hz) in [(&ton, 440.0), (&ton44, 440.0), (&bass, 55.0)] {
        for (keylock, tempo) in GATE_ZELLEN {
            pitch_am_callback(q, hz, keylock, tempo, tempo, keylock).sammle(&mut gefallen);
        }
    }
    melde_gefallene(&gefallen);
}

/// Kontrollen: Ein Modell mit einem anderen Tempo ist nicht der Callback (und verfehlt die Dauer), eine Erwartung mit
/// Key-Lock trifft ein Deck nicht, das varispeed spielt (133 Cent daneben).
#[test]
fn pitch_01_gegenprobe_ein_anderes_tempo_und_eine_falsche_erwartung_machen_den_callback_rot() {
    let ton = q10_ton(RATE, 2.0, 440.0);
    pitch_am_callback(&ton, 440.0, true, 1.0625, 1.0575, true).erwarte_gefallen(&[
        "callback_ist_das_deck_bitgleich_fest-480",
        "dauerfehler_zielframes",
    ]);
    pitch_am_callback(&ton, 440.0, false, 1.08, 1.08, true)
        .erwarte_gefallen(&["tonhoehenfehler_am_geraet_cent"]);
}

/// Ein Übergang: Material, Einstellung, die Taten auf ihren Frames und die höchste Frequenz, die der Ausgang davor oder
/// danach trägt (für den natürlichen Anstieg).
struct Uebergang {
    name: String,
    quelle: Fixture,
    keylock: bool,
    tempo: f64,
    frames: usize,
    taten: Vec<(usize, Tat)>,
    f_max_hz: f64,
    wraps_min: usize,
    /// Wie viele Frames ab der ersten Tat das vereinbarte Übergangsfenster ist ([`ANLAUF_FENSTER`] oder 0).
    fenster: usize,
}

/// Ein Übergang mit einer Tat auf [`EREIGNIS`].
fn einfach(
    name: &str,
    quelle: Fixture,
    keylock: bool,
    tempo: f64,
    tat: Tat,
    f_max_hz: f64,
) -> Uebergang {
    // Ein Pfadwechsel unter Key-Lock (Sprung, Einschalten) hat sein Übergangsfenster; ein Tempowechsel und das
    // Ausschalten (der Ausgang geht in die Rohlesung, die sofort klingt) haben keins.
    let fenster = match tat {
        Tat::Suche(_) if keylock => ANLAUF_FENSTER,
        Tat::Keylock(true) => ANLAUF_FENSTER,
        _ => 0,
    };
    Uebergang {
        name: name.to_string(),
        quelle,
        keylock,
        tempo,
        frames: EREIGNIS + 12_000,
        taten: vec![(EREIGNIS, tat)],
        f_max_hz,
        wraps_min: 0,
        fenster,
    }
}

/// Wo der Lesezeiger nach `frames` Ausgabeframes steht: dasselbe Deck bis dorthin, ohne Tat.
fn lesezeiger_nach(q: &Fixture, keylock: bool, tempo: f64, frames: usize) -> u64 {
    let mut d = Deck::neu(RATE as f32);
    assert!(
        d.lade(q.track()).is_none(),
        "erstes Laden gibt nichts zurück"
    );
    d.setze_keylock(keylock);
    d.setze_pitch(tempo);
    d.play();
    for _ in 0..frames {
        let _ = d.naechster_frame();
    }
    d.position()
}

/// Der erste Quellframe ab `ab`, an dem der Ton (440 Hz) auf dem Gegenscheitel des Werts bei `frame` steht: Ein Sprung
/// oder ein Wrap von `frame` dorthin ist die größte Kante, die dieser Ton haben kann (mindestens die volle Amplitude),
/// wo immer der Zeiger gerade steht — eine feste Länge in Gegenphase wäre es nur, wenn der Zeiger zufällig nicht nahe
/// einem Nulldurchgang stünde.
fn gegenscheitel(q: &Fixture, frame: u64, ab: u64) -> u64 {
    let periode = f64::from(q.rate) / 440.0;
    let phase = |f: u64| (TAU * 440.0 * f as f64 / f64::from(q.rate)).rem_euclid(TAU);
    let ziel = if phase(frame).sin() >= 0.0 {
        1.5 * PI
    } else {
        0.5 * PI
    };
    ab + ((ziel - phase(ab)).rem_euclid(TAU) / TAU * periode).round() as u64
}

/// Ein Sprung im Lauf auf [`EREIGNIS`], dessen Ziel auf dem Gegenscheitel des zuletzt gelesenen Quellframes liegt.
fn sprung(name: &str, quelle: Fixture, keylock: bool, tempo: f64, f_max_hz: f64) -> Uebergang {
    let zuletzt = lesezeiger_nach(&quelle, keylock, tempo, EREIGNIS).saturating_sub(1);
    let ziel = gegenscheitel(&quelle, zuletzt, 140_000);
    einfach(name, quelle, keylock, tempo, Tat::Suche(ziel), f_max_hz)
}

/// Eine Schleife an der Stelle des Zeigers, deren Ende auf dem Gegenscheitel ihres Anfangs liegt (die größte Kante am
/// Wrap, siehe [`gegenscheitel`]; gut 22 Perioden lang); jedes Loopende bekommt eine Blockgrenze. Die Wraps kommen aus
/// dem Modell.
fn schleife(name: &str, quelle: Fixture, keylock: bool, tempo: f64, f_max_hz: f64) -> Uebergang {
    let periode = f64::from(quelle.rate) / 440.0;
    let von = lesezeiger_nach(&quelle, keylock, tempo, SCHLEIFE_SETZEN);
    let bis = gegenscheitel(&quelle, von, von + (22.0 * periode).round() as u64);
    let laenge = bis - von;
    let schritt = f64::from(quelle.rate) / f64::from(RATE) * tempo;
    let frames =
        SCHLEIFE_SETZEN + ((WRAPS_MIN + 1) as f64 * laenge as f64 / schritt) as usize + 3_000;
    let mut taten = vec![(SCHLEIFE_SETZEN, Tat::Schleife(von, von + laenge))];
    let m = modell(&quelle, keylock, tempo, frames, &taten, |_| {});
    taten.extend(m.wraps.iter().map(|&w| (w, Tat::Grenze)));
    Uebergang {
        name: name.to_string(),
        quelle,
        keylock,
        tempo,
        frames,
        taten,
        f_max_hz,
        wraps_min: WRAPS_MIN,
        fenster: 0,
    }
}

/// Die Fälle: Sprung, Loopende, Tempowechsel und Umschalten — unter Key-Lock und bei Tempo 1,08, an 48 und 44,1 kHz.
fn uebergaenge() -> Vec<Uebergang> {
    let ton = || q10_ton(RATE, 6.0, 440.0);
    let ton44 = || q10_ton(44_100, 6.0, 440.0);
    let varispeed = 440.0 * 1.08;
    vec![
        // Bei Tempo 1,0 sucht der Dehner keine Ähnlichkeit.
        sprung("sprung_keylock_1.0", ton(), true, 1.0, 440.0),
        sprung("sprung_keylock_1.08", ton(), true, 1.08, 440.0),
        sprung(
            "sprung_varispeed_1.08_quelle44100",
            ton44(),
            false,
            1.08,
            varispeed,
        ),
        schleife("loopende_keylock_1.0", ton(), true, 1.0, 440.0),
        schleife("loopende_keylock_1.08", ton(), true, 1.08, 440.0),
        schleife(
            "loopende_varispeed_1.08_quelle44100",
            ton44(),
            false,
            1.08,
            varispeed,
        ),
        einfach(
            "tempo_keylock_1.0_auf_1.08",
            ton(),
            true,
            1.0,
            Tat::Tempo(1.08),
            440.0,
        ),
        einfach(
            "tempo_varispeed_1.0_auf_1.08",
            ton(),
            false,
            1.0,
            Tat::Tempo(1.08),
            varispeed,
        ),
        einfach(
            "keylock_ein_im_lauf_1.08",
            ton(),
            false,
            1.08,
            Tat::Keylock(true),
            varispeed,
        ),
        einfach(
            "keylock_aus_im_lauf_1.08",
            ton(),
            true,
            1.08,
            Tat::Keylock(false),
            varispeed,
        ),
    ]
}

/// Der Klickmesser und die Aussetzer an einem Ausgang: der größte Schritt ab kurz vor dem ersten Ereignis gegen den
/// natürlichen Anstieg (der größere aus der Rechnung und der Messung vor dem Ereignis), Nullstrecke und leisestes Fenster
/// — dieses außerhalb des vereinbarten Übergangsfensters (`fenster` Frames ab dem Ereignis), in ihm nur protokolliert.
fn bewerte_klang(
    e: &mut Ergebnis,
    links: &[f32],
    f_max_hz: f64,
    erstes_ereignis: usize,
    fenster: usize,
) {
    let analytisch = 2.0 * TON_AMPLITUDE * (PI * f_max_hz / f64::from(RATE)).sin();
    let gemessen = groesster_schritt(links, MESSBEGINN, erstes_ereignis.saturating_sub(1_000));
    let natuerlich = analytisch.max(gemessen);
    e.protokoll("natuerlicher_anstieg_gerechnet", analytisch, "");
    e.protokoll("natuerlicher_anstieg_vor_dem_ereignis", gemessen, "");
    e.pruefe_max(
        "groesster_schritt_ab_dem_ereignis",
        groesster_schritt(links, erstes_ereignis.saturating_sub(200), links.len()),
        KLICK_FAKTOR * natuerlich + KLICK_SOCKEL,
        "",
    );
    e.pruefe_max(
        "laengste_nullstrecke_frames",
        laengste_nullstrecke(&links[MESSBEGINN..]) as f64,
        3.0,
        "Frames",
    );
    let danach = (erstes_ereignis + fenster).min(links.len());
    e.protokoll("uebergangsfenster_frames", fenster as f64, "Frames");
    if fenster > 0 {
        e.protokoll(
            "leisestes_fenster_rms_im_uebergangsfenster",
            leisestes_fenster(&links[erstes_ereignis..danach]),
            "",
        );
    }
    e.pruefe_min(
        "leisestes_fenster_rms",
        leisestes_fenster(&links[MESSBEGINN..erstes_ereignis])
            .min(leisestes_fenster(&links[danach..])),
        0.1,
        "",
    );
}

/// Ein Übergang am Callback, vier Blockpläne, gegen das Modell. `modell_versatz` legt die erste Tat im Modell um so
/// viele Frames später (die Kontrolle der Zeitlage; 0 im echten Fall).
fn uebergang_am_callback(u: &Uebergang, modell_versatz: usize, nur_ein_plan: bool) -> Ergebnis {
    let mut e = neuer_fall("Blockprobe", &format!("callback_{}", u.name));
    e.quelle(&u.quelle.name, &u.quelle.hash_hex());
    e.protokoll("modell_versatz_frames", modell_versatz as f64, "Frames");
    let mut modell_taten = u.taten.clone();
    if let Some(erste) = modell_taten.first_mut() {
        erste.0 += modell_versatz;
    }
    modell_taten.sort_by_key(|t| t.0);
    let m = modell(
        &u.quelle,
        u.keylock,
        u.tempo,
        u.frames,
        &modell_taten,
        |_| {},
    );
    e.protokoll("wraps_im_modell", m.wraps.len() as f64, "");
    e.pruefe_min(
        "wraps_gesehen",
        m.wraps.len() as f64,
        u.wraps_min as f64,
        "",
    );
    let mut erster: Option<(String, Vec<f32>)> = None;
    let plaene = if nur_ein_plan {
        vec![Blockplan::fest(480)]
    } else {
        plaene()
    };
    for plan in plaene {
        let a = im_callback(&u.quelle, u.keylock, u.tempo, u.frames, &u.taten, &plan);
        kopf(&mut e, &a, &plan, 1);
        pruefe_ehrlichen_lauf(&mut e, &a);
        e.pruefe_wahr(
            &format!("jedes_ereignis_liegt_auf_einer_blockgrenze_{}", plan.name()),
            liegt_auf_blockgrenzen(&a, &u.taten),
            "ein Block beginnt genau auf dem Frame jeder Tat",
        );
        let (l, r) = vor_kanalfx(&a);
        e.pruefe_wahr(
            "callback_ist_das_modell_bitgleich",
            differenz(&l, &m.links).bitgleich && differenz(&r, &m.rechts).bitgleich,
            &format!(
                "{}: Zeitlage null Frames gegen das Deck allein mit derselben Tat auf demselben Frame",
                plan.name()
            ),
        );
        if let Some((name, x)) = &erster {
            e.pruefe_wahr(
                "blockplaene_bitgleich",
                differenz(&l, x).bitgleich,
                &format!("{} gegen {name}", plan.name()),
            );
        } else {
            bewerte_klang(&mut e, &l, u.f_max_hz, u.taten[0].0, u.fenster);
            erster = Some((plan.name().to_string(), l));
        }
    }
    e
}

/// Der Fall mit diesem Namen.
fn fall<'a>(alle: &'a [Uebergang], name: &str) -> &'a Uebergang {
    alle.iter()
        .find(|u| u.name == name)
        .unwrap_or_else(|| panic!("den Fall {name} gibt es nicht"))
}

#[test]
fn block_02_uebergaenge_unter_key_lock_und_tempo_liegen_auf_der_blockgrenze_ohne_kante() {
    let mut gefallen = Vec::new();
    for u in uebergaenge() {
        uebergang_am_callback(&u, 0, false).sammle(&mut gefallen);
    }
    melde_gefallene(&gefallen);
}

/// Die Kontrolle der Zeitlage.
#[test]
fn block_02_gegenprobe_ein_frame_spaeter_im_modell_macht_die_zeitlage_rot() {
    let alle = uebergaenge();
    for name in ["sprung_keylock_1.08", "tempo_varispeed_1.0_auf_1.08"] {
        uebergang_am_callback(fall(&alle, name), 1, true)
            .erwarte_gefallen(&["callback_ist_das_modell_bitgleich"]);
    }
}

/// Das Modell mit einer Testweiche, an demselben Material und denselben Frames.
fn modell_mit_weiche(u: &Uebergang, weiche: fn(&mut Deck), wie: &str) -> Ergebnis {
    let mut e = neuer_modellfall("Blockprobe", &format!("modell_{}_{wie}", u.name));
    e.quelle(&u.quelle.name, &u.quelle.hash_hex());
    let m = modell(&u.quelle, u.keylock, u.tempo, u.frames, &u.taten, weiche);
    bewerte_klang(&mut e, &m.links, u.f_max_hz, u.taten[0].0, u.fenster);
    e
}

/// Die Kontrollen des Klickmessers: Mit der jeweiligen Testweiche knackt das Deck an genau diesem Material und an genau
/// diesen Frames — der Messer findet es.
#[test]
fn block_02_gegenprobe_der_stand_vor_der_reparatur_macht_den_klickmesser_rot() {
    let alle = uebergaenge();
    for name in ["sprung_keylock_1.0", "keylock_ein_im_lauf_1.08"] {
        modell_mit_weiche(
            fall(&alle, name),
            Deck::pfad_stand_ohne_reparatur,
            "ohne_reparatur",
        )
        .erwarte_gefallen(&["groesster_schritt_ab_dem_ereignis"]);
    }
    modell_mit_weiche(
        fall(&alle, "loopende_keylock_1.0"),
        Deck::wrap_ohne_reparatur,
        "ohne_reparatur_b",
    )
    .erwarte_gefallen(&["groesster_schritt_ab_dem_ereignis"]);
    crate::deck::naht_ohne_reparatur(true);
    let e = modell_mit_weiche(
        fall(&alle, "loopende_varispeed_1.08_quelle44100"),
        |_| {},
        "ohne_reparatur_c",
    );
    crate::deck::naht_ohne_reparatur(false);
    e.erwarte_gefallen(&["groesster_schritt_ab_dem_ereignis"]);
}

#[test]
fn block_02_gegenprobe_eine_kante_ohne_huelle_macht_den_klickmesser_rot() {
    let alle = uebergaenge();
    let u = fall(&alle, "tempo_keylock_1.0_auf_1.08");
    let m = modell(&u.quelle, u.keylock, u.tempo, u.frames, &u.taten, |_| {});
    let mut geschnitten = m.links.clone();
    // Ab dem Ereignis mit umgekehrtem Vorzeichen: eine Kante von bis zu der doppelten Amplitude.
    let kante = geschnitten[EREIGNIS..]
        .iter()
        .position(|x| x.abs() > 0.4)
        .map_or(EREIGNIS, |k| EREIGNIS + k);
    for x in &mut geschnitten[kante..] {
        *x = -*x;
    }
    let mut e = neuer_modellfall("Blockprobe", "modell_tempo_keylock_mit_geschnittener_kante");
    bewerte_klang(&mut e, &geschnitten, u.f_max_hz, EREIGNIS, u.fenster);
    e.erwarte_gefallen(&["groesster_schritt_ab_dem_ereignis"]);
}
