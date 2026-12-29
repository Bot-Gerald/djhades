//! Ein Titel hängt am Stück: Das Studio gibt Tempo und Schlag vor, ein Deck folgt.
//!
//! Bewegt wird immer das Deck, nie das Stück. Der Callback bekommt dafür nur, was er kennt: einen Tempofaktor
//! ([`AudioBefehl::DeckPitch`]). Gerechnet wird in [`sync`], mit dem Stück als führender Beatlage, und gehalten vom selben Wächter
//! wie „Halten" zwischen zwei Decks. Beide laufen an derselben Uhr, also liegt der Titel nur nach einer Tat daneben: eben gestartet,
//! gesprungen, das Stück neu gestartet oder schneller gedreht.

use std::sync::atomic::{AtomicBool, Ordering};

use super::protocol::{ErrorCode, Event};
use super::state::{AppState, laeuft_aus_transport};
use super::sync::{self, Beatlage, SyncFehler, Wachschritt};
use crate::audio::AudioHandle;
use crate::commands::AudioBefehl;
use crate::deck::{DeckId, MAX_KANAELE};

/// Ab hier rückt der Wächter nach. Enger als zwischen zwei Decks ([`sync::HOERBAR_S`]), denn das Raster des Stücks stimmt auf den
/// Frame: Zwei Millisekunden holt ein Schlag mit einem halben Prozent Tempo ein, und das hört niemand.
const PASST_S: f64 = 0.002;

/// Weiter daneben liegt ein Titel nur nach einer Tat. Dann zieht der Wächter so kräftig wie eine Hand am Teller
/// ([`sync::NUDGE_MAX_HAND`]), darunter so leise wie beim Halten ([`sync::NUDGE_MAX_DAUER`]).
const TAT_S: f64 = 0.02;

/// So viel ihrer Länge darf eine Schleife neben ganzen Schlägen liegen: Das holt der Wächter je Runde mit höchstens zwei Prozent Tempo
/// ein.
const SCHLEIFE_LEISE: f64 = 0.01;

/// Welche Decks am Stück hängen.
#[derive(Debug)]
pub struct AmStueck([AtomicBool; MAX_KANAELE]);

impl AmStueck {
    pub fn neu() -> Self {
        Self([const { AtomicBool::new(false) }; MAX_KANAELE])
    }

    pub fn haengt(&self, deck: DeckId) -> bool {
        self.0[deck.index()].load(Ordering::SeqCst)
    }

    /// Nur unter `in_audio_spiegel_folge` und erst, wenn der Befehl dazu im Ring liegt.
    pub fn setze(&self, deck: DeckId, an: bool) {
        self.0[deck.index()].store(an, Ordering::SeqCst);
    }
}

/// Das Stück als führendes Raster: ein Schlag je Viertel, gezählt ab seinem Anfang.
fn raster(bpm: f64, position_s: f64) -> Beatlage {
    Beatlage {
        position_s,
        anker_s: 0.0,
        intervall_s: 60.0 / bpm,
        pitch: 1.0,
    }
}

/// Wo das Stück am Geräteframe `frame` zu hören ist.
fn stelle_des_stuecks(
    bpm: f64,
    viertel: f64,
    ab: u64,
    verzug: u32,
    frame: u64,
    rate: f64,
) -> Beatlage {
    let weg = frame as f64 - ab as f64 - f64::from(verzug);
    raster(bpm, viertel * 60.0 / bpm + weg / rate)
}

/// Stück und Deck zum selben Augenblick, wenn beide laufen: danach richtet sich der Wächter, und das zeigt der Bericht.
///
/// Nimmt den Griff der Ausgabe entgegen, statt ihn selbst zu holen: Der Bericht hält ihn schon (`AppState::beatlage_mit_handle`).
pub fn lagen(state: &AppState, handle: &AudioHandle, deck: DeckId) -> Option<(Beatlage, Beatlage)> {
    let laeuft = &handle.telemetrie().decks[deck.index()].laeuft;
    if !laeuft.load(Ordering::Relaxed) {
        return None;
    }
    beide(state, handle, deck)
}

/// Das laufende Stück und das Deck, auch ein stehendes, zum selben Augenblick: dem ersten Frame, den der Callback noch nicht gerechnet
/// hat. `None`, wenn das Stück steht, dem Titel das Raster fehlt, der Callback die Stellen gerade schreibt oder eine Schleife den Titel
/// jede Runde neben den Schlag setzt: Gegen die liefe jede Korrektur ins Leere, und der Titel leierte, solange sie hält.
fn beide(state: &AppState, handle: &AudioHandle, deck: DeckId) -> Option<(Beatlage, Beatlage)> {
    let (anker_s, intervall_s) = state.beatgrid(deck)?;
    let t = handle.telemetrie();
    let (stelle, frame) = t.deckstelle(deck)?;
    let eigen = &t.decks[deck.index()];
    let dateirate = eigen.rate.load(Ordering::Relaxed);
    let rate = t.abtastrate.load(Ordering::Relaxed);
    let bpm = f64::from(t.seq_bpm());
    if dateirate == 0 || rate == 0 || !bpm.is_finite() || bpm <= 0.0 {
        return None;
    }
    let messpunkt = handle.ereignisstand()?.positionen.last().copied()??;
    let stueck = stelle_des_stuecks(
        bpm,
        messpunkt.position.quarters(),
        messpunkt.geraeteframe,
        t.seq_verzug.load(Ordering::Relaxed),
        frame,
        f64::from(rate),
    );
    let titel = Beatlage {
        position_s: stelle as f64 / f64::from(dateirate),
        anker_s,
        intervall_s,
        pitch: f64::from(eigen.pitch()),
    };
    let runde = eigen
        .loop_bis
        .load(Ordering::Relaxed)
        .saturating_sub(eigen.loop_von.load(Ordering::Relaxed));
    if eigen.loop_an.load(Ordering::Relaxed)
        && !kreist_im_takt(runde as f64 / f64::from(dateirate), &stueck, &titel)
    {
        return None;
    }
    Some((stueck, titel))
}

/// Ob eine Schleife von `runde_s` Sekunden seiner Datei den Titel auf dem Schlag lässt: ganze Schläge, so gelesen wie das Raster in der
/// Rechnung zum Stück, also auch halb oder doppelt.
fn kreist_im_takt(runde_s: f64, stueck: &Beatlage, titel: &Beatlage) -> bool {
    let Ok(faktor) = sync::tempo_faktor(stueck, titel) else {
        return false;
    };
    // Das Stück läuft mit Tempofaktor eins ([`raster`]): Ein Schlag von ihm sind so viele Sekunden der Datei.
    let schlag_s = faktor * stueck.intervall_s;
    let schlaege = (runde_s / schlag_s).round();
    let daneben_s = (runde_s - schlaege * schlag_s).abs();
    schlaege >= 1.0 && daneben_s < TAT_S && daneben_s <= runde_s * SCHLEIFE_LEISE
}

/// Der Tempofaktor, mit dem dieser Titel so schnell läuft wie das Stück. Gilt auch im Stand.
fn zielpitch(state: &AppState, deck: DeckId) -> Result<f64, SyncFehler> {
    let eigen = state
        .beatlage_fuer_tempo(deck)
        .ok_or(SyncFehler::KeinGridSlave)?;
    sync::tempo_faktor(&raster(state.seq_tempo(), 0.0), &eigen)
}

/// Hängt ein Deck ans Stück oder löst es (`setSyncDauer` mit `stueck`). Das Tempo stimmt sofort, auch wenn eines von beiden noch
/// steht; den Schlag holt der Wächter, sobald beide laufen. Gelöst läuft der Titel mit dem Tempo weiter, das er gerade hat.
pub fn setze(state: &AppState, id: u32, deck: DeckId, an: bool) -> Event {
    let fehler = |code, message: &str| Event::Error {
        id: Some(id),
        code,
        message: message.to_string(),
    };
    state.in_audio_spiegel_folge(|| {
        if !an {
            state.am_stueck.setze(deck, false);
            return Event::Ok { id };
        }
        let ziel = match zielpitch(state, deck) {
            Ok(faktor) => faktor,
            Err(e) => return fehler(ErrorCode::BadRequest, e.klartext()),
        };
        let griff = state.audio();
        let Some(audio) = griff.as_ref() else {
            return fehler(ErrorCode::KeinAudio, "Audio-Ausgabe läuft nicht");
        };
        if !audio.sende(AudioBefehl::DeckPitch(deck, ziel)) {
            return fehler(
                ErrorCode::Ueberlastet,
                "Befehlspuffer voll, der Titel hängt noch nicht am Stück",
            );
        }
        state.setze_deck_pitch_ziel(deck, ziel);
        state.beende_korrektur(deck);
        // Ein Deck hat einen Bezug: weder ein anderes Deck noch das Gesamttempo.
        state.setze_sync_dauer(deck, false);
        state.setze_folgt_tempo(deck, false);
        state.am_stueck.setze(deck, true);
        Event::Ok { id }
    })
}

/// Was Play an einem Titel am Stück vorausgeht: das Tempo des Stücks und der kleine Sprung auf dessen Schlag, höchstens ein halber. Beides
/// geht mit dem Start in einem Stapel hinaus, darum sitzt schon der erste Ton.
///
/// Das Tempo gehört dazu, weil von vorhin noch eine Korrektur laufen kann: mitten im Einrasten angehalten, an einer anderen Stelle wieder
/// gestartet.
pub struct Anlauf {
    deck: DeckId,
    tempo: f64,
    /// Frames seiner Datei; `None`, wenn das Stück steht oder die Stelle des Titels gerade nicht feststeht.
    sprung: Option<i64>,
}

impl Anlauf {
    /// In dieser Reihenfolge vor den Start.
    pub fn befehle(&self) -> impl Iterator<Item = AudioBefehl> {
        let sprung = self
            .sprung
            .map(|weg| AudioBefehl::DeckSpringeRelativ(self.deck, weg));
        std::iter::once(AudioBefehl::DeckPitch(self.deck, self.tempo)).chain(sprung)
    }

    /// Erst rufen, wenn der Stapel im Ring liegt.
    pub fn gilt(&self, state: &AppState) {
        state.setze_deck_pitch_ziel(self.deck, self.tempo);
        state.beende_korrektur(self.deck);
    }
}

/// Der Anlauf für ein Play an diesem Deck. `None`, wenn es nicht am Stück hängt, schon läuft oder kein Tempo zu nennen ist. Nur unter
/// `in_audio_spiegel_folge`, und der Rufer hält den Griff der Ausgabe noch nicht.
pub fn anlauf(state: &AppState, deck: DeckId) -> Option<Anlauf> {
    if !state.am_stueck.haengt(deck) {
        return None;
    }
    let tempo = zielpitch(state, deck).ok()?;
    let griff = state.audio();
    let handle = griff.as_ref()?;
    let am_deck = &handle.telemetrie().decks[deck.index()];
    let (wunsch, angefordert) = state.deck_laeuft_ziel_mit_nummer(deck);
    let angewendet = am_deck.transport_angewendet.load(Ordering::Acquire);
    let gemeldet = am_deck.laeuft.load(Ordering::Relaxed);
    // Ein zweites Play, bevor das erste ankam, spränge noch einmal.
    if laeuft_aus_transport(wunsch, angefordert, angewendet, gemeldet) {
        return None;
    }
    // Ist der Halt davor noch unterwegs, steht der Titel gleich woanders als gemeldet. Und am Ende beginnt er mit Play von vorn; ein
    // Sprung davor hielte ihn auf seinem letzten Schlag fest.
    let steht_fest = angefordert <= angewendet && !am_deck.am_ende.load(Ordering::Relaxed);
    let rate = f64::from(am_deck.rate.load(Ordering::Relaxed));
    let sprung = steht_fest
        .then(|| beide(state, handle, deck))
        .flatten()
        .and_then(|(stueck, eigen)| sprung_s(&stueck, &eigen))
        .map(|weg_s| (weg_s * rate).round() as i64);
    Some(Anlauf {
        deck,
        tempo,
        sprung,
    })
}

/// Wie weit ein stehender Titel springt, um auf dem Schlag des Stücks zu stehen, in Sekunden seiner Datei. Vor den Anfang geht es nicht:
/// Dann gilt der nächste Schlag.
fn sprung_s(stueck: &Beatlage, eigen: &Beatlage) -> Option<f64> {
    let weg_s = sync::phasenfehler_s(stueck, eigen).ok()? * eigen.pitch;
    if eigen.position_s + weg_s >= 0.0 {
        return Some(weg_s);
    }
    // Ist der Titel doppelt so schnell gezählt, sind zwei seiner Schläge einer des Stücks ([`kreist_im_takt`]).
    let schlag_s = sync::tempo_faktor(stueck, eigen).ok()? * stueck.intervall_s;
    Some(weg_s + schlag_s)
}

/// Was der Wächter mit einem Deck tut, das am Stück hängt. `rest` ist `AppState::korrektur_rest`.
pub fn schritt(state: &AppState, deck: DeckId, rest: Option<(f64, f64)>) -> Wachschritt {
    let Ok(ziel) = zielpitch(state, deck) else {
        // Kein Titel, kein Raster oder zu weit weg: Nur was läuft, wird zu Ende gebracht.
        return sync::wachschritt(rest, false, None);
    };
    // Solange Cue hält, prüft die Hand einen Einsatz: Das Tempo stimmt, gezogen wird nicht.
    let jetzt = if state.cue_haelt(deck) {
        None
    } else {
        let griff = state.audio();
        griff.as_ref().and_then(|handle| lagen(state, handle, deck))
    };
    entscheide(rest, state.deck_pitch_ziel(deck), ziel, jetzt)
}

/// Die Entscheidung ohne Uhr und ohne Ton: `gestellt` ist das Tempo, mit dem das Deck läuft, `ziel` das, das zum Stück gehört.
fn entscheide(
    rest: Option<(f64, f64)>,
    gestellt: f64,
    ziel: f64,
    lagen: Option<(Beatlage, Beatlage)>,
) -> Wachschritt {
    // Erst das Tempo, beim nächsten Blick der Schlag.
    let bisher = rest.map_or(gestellt, |(grundpitch, _)| grundpitch);
    if (bisher - ziel).abs() > 1e-8 {
        return Wachschritt::Beenden { grundpitch: ziel };
    }
    let Some((stueck, eigen)) = lagen else {
        // Ohne zwei laufende Partner gibt es nichts zu holen: Was noch zieht, hört auf, statt nach dem nächsten Start weiterzuziehen.
        return match rest {
            Some(_) => Wachschritt::Beenden { grundpitch: ziel },
            None => Wachschritt::Ruhe,
        };
    };
    if rest.is_some() {
        return sync::wachschritt(rest, false, None);
    }
    let Ok(fehler_s) = sync::phasenfehler_s(&stueck, &eigen) else {
        return Wachschritt::Ruhe;
    };
    if fehler_s.abs() < PASST_S {
        return Wachschritt::Ruhe;
    }
    let grenze = if fehler_s.abs() > TAT_S {
        sync::NUDGE_MAX_HAND
    } else {
        sync::NUDGE_MAX_DAUER
    };
    match sync::phasenkorrektur(&stueck, &eigen, ziel, grenze) {
        Ok(plan) => Wachschritt::Beginnen {
            pitch: plan.pitch,
            dauer_s: plan.dauer_s,
            grundpitch: ziel,
        },
        Err(_) => Wachschritt::Ruhe,
    }
}

#[cfg(test)]
mod tests {
    use super::super::ws::tests::{antwort, naechster_audiobefehl, zustand_mit_ring};
    use super::*;

    const RATE: f64 = 48_000.0;

    /// Der Befehl stellt sofort das Tempo, auch wenn beide stehen, der Bericht nennt die Bindung, und jede andere Führung löst sie: die Hand
    /// am Tempo, „Halten“ am Master, das Gesamttempo und das Entladen.
    #[test]
    fn deckstueck_haengt_an_einem_bezug_und_die_hand_loest_ihn() {
        let (s, mut ring) = zustand_mit_ring(64);
        let (a, b) = (DeckId::A, DeckId::B);
        for (deck, bpm) in [(a, 128.0), (b, 140.0)] {
            s.setze_beatgrid(deck, Some((0.1, 60.0 / bpm)));
            let griff = s.audio();
            let t = griff.as_ref().expect("Ausgabe").telemetrie();
            t.decks[deck.index()].rate.store(48_000, Ordering::Relaxed);
            t.setze_seq_bpm(134.0);
        }
        let ok = |json: &str| assert!(matches!(antwort(&s, json), Event::Ok { .. }), "{json}");
        let binde = r#"{"type":"setSyncDauer","id":1,"deck":"a","an":true,"stueck":true}"#;
        ok(binde);
        let Some(AudioBefehl::DeckPitch(deck, faktor)) = naechster_audiobefehl(&mut ring) else {
            panic!("das Tempo geht sofort hinaus");
        };
        assert_eq!(deck, a);
        assert!((faktor - 134.0 / 128.0).abs() < 1e-9, "{faktor}");
        assert!(s.am_stueck.haengt(a) && !s.am_stueck.haengt(b));
        let bericht = s.status().expect("Bericht");
        assert!(bericht.decks[a.index()].sync_stueck && !bericht.decks[a.index()].sync_dauer);
        // Die Hand am Tempo.
        ok(r#"{"type":"setPitch","id":2,"deck":"a","prozent":1.0}"#);
        assert!(!s.am_stueck.haengt(a), "wer am Tempo zieht, führt selbst");
        // „Halten“ am anderen Deck.
        ok(binde);
        ok(r#"{"type":"setSyncMaster","id":3,"deck":"b"}"#);
        ok(r#"{"type":"setSyncDauer","id":4,"deck":"a","an":true}"#);
        assert!(!s.am_stueck.haengt(a) && s.sync_dauer(a));
        // Und zurück ans Stück: Dann hält es kein Deck mehr.
        ok(binde);
        assert!(s.am_stueck.haengt(a) && !s.sync_dauer(a));
        ok(r#"{"type":"setDeckFolgtTempo","id":5,"deck":"a","an":true}"#);
        assert!(!s.am_stueck.haengt(a) && s.folgt_tempo(a));
        ok(binde);
        assert!(!s.folgt_tempo(a));
        ok(r#"{"type":"setSyncDauer","id":6,"deck":"a","an":false,"stueck":true}"#);
        assert!(!s.am_stueck.haengt(a));
        ok(binde);
        s.vergiss_track(a);
        assert!(!s.am_stueck.haengt(a), "mit dem Titel geht die Bindung");
    }

    /// Ohne Raster wird nichts geraten: Die Absage nennt den Grund, und das Deck bleibt frei.
    #[test]
    fn deckstueck_ohne_raster_sagt_warum() {
        let (s, mut ring) = zustand_mit_ring(8);
        let json = r#"{"type":"setSyncDauer","id":1,"deck":"a","an":true,"stueck":true}"#;
        let Event::Error { message, .. } = antwort(&s, json) else {
            panic!("ohne Beatgrid gibt es kein Tempo");
        };
        assert_eq!(message, SyncFehler::KeinGridSlave.klartext());
        assert!(!s.am_stueck.haengt(DeckId::A));
        assert!(naechster_audiobefehl(&mut ring).is_none());
    }

    /// Ein freier Titel startet wie immer, und seine Korrektur läuft zu Ende.
    #[test]
    fn deckstueck_play_beendet_die_korrektur_von_vorhin() {
        let (s, mut ring) = zustand_mit_ring(64);
        let a = DeckId::A;
        let ziel = 134.0 / 128.0;
        s.setze_beatgrid(a, Some((0.1, 60.0 / 128.0)));
        {
            let griff = s.audio();
            let t = griff.as_ref().expect("Ausgabe").telemetrie();
            t.decks[a.index()].rate.store(48_000, Ordering::Relaxed);
            t.setze_seq_bpm(134.0);
        }
        for haengt in [true, false] {
            s.am_stueck.setze(a, haengt);
            s.setze_deck_pitch_ziel(a, ziel * 1.08);
            s.starte_korrektur(a, ziel, 2.0);
            let e = antwort(&s, r#"{"type":"play","id":1,"deck":"a"}"#);
            assert!(matches!(e, Event::Ok { .. }), "{e:?}");
            if haengt {
                let Some(AudioBefehl::DeckPitch(deck, faktor)) = naechster_audiobefehl(&mut ring)
                else {
                    panic!("das Tempo geht dem Start voraus");
                };
                assert_eq!(deck, a);
                assert!((faktor - ziel).abs() < 1e-9, "{faktor}");
                assert!((s.deck_pitch_ziel(a) - ziel).abs() < 1e-9);
            }
            let start = naechster_audiobefehl(&mut ring);
            assert!(matches!(start, Some(AudioBefehl::DeckPlay(_))), "{haengt}");
            assert!(naechster_audiobefehl(&mut ring).is_none(), "{haengt}");
            assert_eq!(s.korrektur_rest(a).is_none(), haengt);
        }
    }

    /// Am Anfang der Datei gibt es kein Zurück: Der Titel springt zum nächsten Schlag des Stücks und steht genau darauf, auch wenn er
    /// doppelt oder halb so schnell gezählt ist.
    #[test]
    fn deckstueck_am_anfang_der_datei_springt_er_auf_den_naechsten_schlag() {
        for (titel_bpm, stueck_bpm) in [(128.0, 134.0), (174.0, 86.0), (86.0, 172.0)] {
            for lage in 0..20 {
                let stueck = raster(stueck_bpm, f64::from(lage) / 20.0);
                let mut titel = Beatlage {
                    position_s: 0.0,
                    anker_s: 0.1,
                    intervall_s: 60.0 / titel_bpm,
                    pitch: 1.0,
                };
                titel.pitch = sync::tempo_faktor(&stueck, &titel).unwrap();
                titel.position_s += sprung_s(&stueck, &titel).unwrap();
                let rest = sync::phasenfehler_s(&stueck, &titel).unwrap();
                assert!(
                    titel.position_s >= 0.0 && rest.abs() < 1e-9,
                    "{titel_bpm} an {stueck_bpm}, Lage {lage}: {} und {rest}",
                    titel.position_s
                );
            }
        }
    }

    /// Eine Schleife aus ganzen Schlägen lässt den Titel auf dem Schlag, auch wenn ihr Rand nur ungefähr stimmt. Eine kürzere oder krumme
    /// setzt ihn jede Runde daneben. Gelesen wird sein Raster wie beim Tempo, auch halb und doppelt.
    #[test]
    fn deckstueck_nur_ganze_schlaege_kreisen_im_takt() {
        let kreist = |bpm: f64, schlaege: f64| {
            kreist_im_takt(
                schlaege * 60.0 / bpm,
                &raster(134.0, 3.1),
                &titel(bpm, 7.7, 1.0),
            )
        };
        for schlaege in [1.0, 2.0, 4.0, 16.0, 1.003, 8.01] {
            assert!(kreist(128.0, schlaege), "{schlaege}");
        }
        for schlaege in [0.0, 0.25, 0.5, 0.75, 1.5, 3.5, 1.05] {
            assert!(!kreist(128.0, schlaege), "{schlaege}");
        }
        assert!(kreist(67.0, 0.5) && !kreist(67.0, 0.25));
        assert!(kreist(268.0, 2.0) && !kreist(268.0, 1.0));
    }

    /// Ein Titel mit `bpm` an der Stelle `position_s`, sein Raster beginnt bei 0,1 s.
    fn titel(bpm: f64, position_s: f64, pitch: f64) -> Beatlage {
        Beatlage {
            position_s,
            anker_s: 0.1,
            intervall_s: 60.0 / bpm,
            pitch,
        }
    }

    /// Die Stelle des Stücks kommt vom Anfang eines Blocks, die des Decks von seinem Ende, und die Summenkette des Stücks hält es noch
    /// etwas zurück. Ohne beides läge der Titel an einem Gerät mit 10 ms Block um 7 bis 10 ms daneben.
    #[test]
    fn deckstueck_rechnet_block_und_summenkette_heraus() {
        let bpm = 134.0;
        let schlag = 60.0 / bpm;
        let am_blockanfang = stelle_des_stuecks(bpm, 8.0, 96_000, 0, 96_000, RATE);
        assert!((am_blockanfang.position_s - 8.0 * schlag).abs() < 1e-12);
        let am_blockende = stelle_des_stuecks(bpm, 8.0, 96_000, 136, 96_480, RATE);
        let weg = am_blockende.position_s - 8.0 * schlag;
        assert!((weg - 344.0 / RATE).abs() < 1e-9, "{weg}");
        // Auch rückwärts: Der Planungsfaden kann dem Callback einen Block voraus sein.
        let davor = stelle_des_stuecks(bpm, 8.0, 96_480, 0, 96_000, RATE);
        assert!((davor.position_s - 8.0 * schlag + 0.01).abs() < 1e-9);
    }

    #[test]
    fn deckstueck_stellt_erst_das_tempo_und_dann_den_schlag() {
        let ziel = 134.0 / 128.0;
        let lagen = |versatz_s: f64| {
            Some((
                raster(134.0, 0.0),
                titel(128.0, 0.1 - versatz_s * ziel, ziel),
            ))
        };
        // Ein anderes Tempo geht vor, auch mitten in einer Korrektur.
        for rest in [None, Some((1.0, 2.0))] {
            assert_eq!(
                entscheide(rest, 1.0, ziel, lagen(0.1)),
                Wachschritt::Beenden { grundpitch: ziel }
            );
        }
        // Läuft eine zum richtigen Tempo, läuft sie zu Ende; danach steht wieder das Grundtempo.
        assert_eq!(
            entscheide(Some((ziel, 0.4)), ziel * 1.08, ziel, lagen(0.1)),
            Wachschritt::Ruhe
        );
        assert_eq!(
            entscheide(Some((ziel, -0.01)), ziel * 1.08, ziel, lagen(0.1)),
            Wachschritt::Beenden { grundpitch: ziel }
        );
        // Unter zwei Millisekunden nichts; ab zwei Millisekunden leise, ab zwanzig mit der
        // Hand.
        assert_eq!(
            entscheide(None, ziel, ziel, lagen(0.0015)),
            Wachschritt::Ruhe
        );
        for (versatz_s, grenze) in [
            (0.004, sync::NUDGE_MAX_DAUER),
            (-0.004, sync::NUDGE_MAX_DAUER),
            (0.2, sync::NUDGE_MAX_HAND),
            (-0.2, sync::NUDGE_MAX_HAND),
        ] {
            let Wachschritt::Beginnen {
                pitch,
                dauer_s,
                grundpitch,
            } = entscheide(None, ziel, ziel, lagen(versatz_s))
            else {
                panic!("{versatz_s} s daneben braucht eine Korrektur");
            };
            assert_eq!(grundpitch, ziel);
            assert!((pitch / ziel - 1.0).abs() <= grenze + 1e-9, "{pitch}");
            // Der zusätzliche Weg ist genau der Versatz.
            let geholt_s = dauer_s * (pitch - ziel) / ziel;
            assert!((geholt_s - versatz_s).abs() < 1e-9, "{geholt_s}");
        }
        assert_eq!(entscheide(None, ziel, ziel, None), Wachschritt::Ruhe);
        assert_eq!(
            entscheide(Some((ziel, 2.0)), ziel * 1.08, ziel, None),
            Wachschritt::Beenden { grundpitch: ziel }
        );
    }

    /// Der Start eines stehenden Titels: ein halber Schlag höchstens, nie vor den Anfang der Datei, und danach stimmt der Schlag.
    #[test]
    fn deckstueck_beginnt_auf_dem_schlag() {
        let ziel = 134.0 / 128.0;
        let schlag = 60.0 / 128.0;
        for stelle_s in [0.0, 0.1, 0.33, 12.4] {
            for viertel in [0.0, 0.2, 0.5, 0.75, 7.9] {
                let stueck = raster(134.0, viertel * 60.0 / 134.0);
                let eigen = titel(128.0, stelle_s, ziel);
                let weg_s = sprung_s(&stueck, &eigen).expect("zwei Raster");
                assert!(weg_s.abs() <= schlag, "{weg_s}");
                assert!(stelle_s + weg_s >= 0.0, "{stelle_s} {weg_s}");
                assert!(weg_s.abs() <= schlag / 2.0 + 1e-9 || stelle_s < schlag / 2.0);
                let danach = titel(128.0, stelle_s + weg_s, ziel);
                let fehler_s = sync::phasenfehler_s(&stueck, &danach).expect("zwei Raster");
                assert!(fehler_s.abs() < 1e-9, "{fehler_s}");
            }
        }
    }

    /// Zehn Minuten im Modell: Blöcke zu 10 ms, der Befehl wirkt am nächsten Blockanfang, der Wächter schaut alle 100 ms und kommt am Ende
    /// einer Korrektur bis zu 15 ms zu spät (die Uhr von Windows). Titel mit 128, Stück mit 134 BPM, nach fünf Minuten startet das Stück
    /// neu.
    #[test]
    fn deckstueck_haelt_den_titel_zehn_minuten_auf_dem_schlag() {
        let ziel = 134.0 / 128.0;
        for (start_s, spaet_s) in [(0.0, 0.0), (0.13, 0.015), (0.21, 0.004), (0.4, 0.011)] {
            let (mut stueck_s, mut titel_s, mut pitch) = (0.0, start_s, 1.0);
            let mut gestellt = 1.0;
            let mut korrektur: Option<(f64, f64)> = None;
            let mut seit_tat = 0.0;
            let mut zeit = 0.0;
            let mut blick = 0.0;
            for block in 0..60_000 {
                if block == 30_000 {
                    stueck_s = 0.0;
                    seit_tat = 0.0;
                }
                if zeit >= blick {
                    let rest = korrektur.map(|(grund, bis)| (grund, bis - zeit));
                    let jetzt = Some((raster(134.0, stueck_s), titel(128.0, titel_s, pitch)));
                    match entscheide(rest, gestellt, ziel, jetzt) {
                        Wachschritt::Ruhe => {}
                        Wachschritt::Beenden { grundpitch } => {
                            gestellt = grundpitch;
                            korrektur = None;
                        }
                        Wachschritt::Beginnen {
                            pitch,
                            dauer_s,
                            grundpitch,
                        } => {
                            gestellt = pitch;
                            korrektur = Some((grundpitch, zeit + dauer_s));
                        }
                    }
                    let ende = korrektur.map_or(f64::INFINITY, |(_, bis)| bis + spaet_s);
                    blick = (zeit + 0.1).min(ende.max(zeit + 0.001));
                }
                pitch = gestellt;
                stueck_s += 0.01;
                titel_s += 0.01 * pitch;
                zeit += 0.01;
                seit_tat += 0.01;
                if seit_tat > 4.5 {
                    let fehler_s = sync::phasenfehler_s(
                        &raster(134.0, stueck_s),
                        &titel(128.0, titel_s, pitch),
                    )
                    .expect("zwei Raster");
                    assert!(
                        fehler_s.abs() < 0.003,
                        "{:.2} ms daneben, {zeit:.2} s nach dem Anfang bei {start_s}",
                        fehler_s * 1000.0
                    );
                }
            }
        }
    }
}
