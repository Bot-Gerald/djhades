//! Der WebSocket-Endpunkt — die einzige Stelle, an der die Oberfläche
//! die Engine erreicht.
//!
//! Vor dem Upgrade stehen drei billige, voneinander unabhängige Schranken.
//! WebSockets unterliegen nicht der Same-Origin-Policy: ohne diese Prüfungen
//! könnte jede beliebige Webseite im Browser des Nutzers `new
//! WebSocket("ws://127.0.0.1:7788/ws")` öffnen und die Engine fernsteuern.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::ws::{Message, WebSocket};
use axum::extract::{Query, State, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use tracing::{debug, error, info, warn};

use super::protocol::{
    BibliothekEintrag, Command, ErrorCode, Event, ExportArt, GeraeteEintrag, KlangreglerWert,
    Loopbasis, LoopbasisArt, Mischung, PROTOCOL_VERSION, PlaylistEintrag, SchnittAktion,
    Schwungvorschau, TrackInfo,
};
use super::stueck_vorschau::{self, Planvorschau};

/// `libClean`.
mod bibliothek_aufraeumen;
/// Verbindungs- und Ratenbremse.
mod drossel;
/// Die laufenden Exporte der Engine: Nummern, Abbruch, Ereignisse an alle Verbindungen.
pub(in crate::server) mod exporte;
/// Nach dem Schreiben eines gebundenen Projekts: Gerätewerte anwenden, `folgen`.
#[path = "geraete_folger.rs"]
pub(in crate::server) mod geraete_folger;
pub(in crate::server) mod masterauftrag;
pub(in crate::server) mod plantempo;
mod schnittzeit;
#[path = "seq_klangladen.rs"]
pub(in crate::server) mod seq_klangladen;
pub(in crate::server) mod slices;
/// Welches Muster klingt, bevor die Datei es sagt.
pub(in crate::server) mod spielwahl;
/// Der Rückgängig-Verlauf eines Fensters überlebt sein Neuladen.
mod verlaufsfach;
use exporte::{Abbruchgrund, ExportLauf};

fn nur_die_id(roh: &str) -> Option<u32> {
    #[derive(serde::Deserialize)]
    struct NurId {
        id: Option<u32>,
    }
    serde_json::from_str::<NurId>(roh).ok().and_then(|x| x.id)
}

const PUFFER_HINWEIS: &str = if cfg!(windows) {
    "Windows gibt sie vor. Wie viel Ton davor auf Vorrat liegt, wählt die Engine: wenig in Ruhe, mehr, wenn der Rechner schuftet."
} else {
    "Die Engine schlägt sie dem Gerät vor. Nimmt es sie nicht, gilt die Vorgabe des Systems."
};
use super::state::AppState;
use crate::audio::{dsp, klangbank};
use crate::commands::{AudioBefehl, SEQ_ADRESSEN, SeqBefehl, SeqListe, Seqadresse, Tastengriff};
use crate::deck::DeckId;
use crate::ressourcen::pcm_stream::Quellennachweis;

/// Welcher Sequenzer gemeint ist.
///
/// Das Feld `seqDeck` eines `seq*`-Befehls wird hier und nur hier zu einer
/// [`Seqadresse`]. Wer nichts schickt, meint den globalen.
#[inline]
fn adresse(seq_deck: Option<DeckId>) -> Seqadresse {
    match seq_deck {
        None => Seqadresse::Global,
        Some(d) => Seqadresse::Deck(d),
    }
}

/// Dieselbe Aufteilung wie bei [`adresse`] daneben, nur fuer den anderen
/// Weg: Der Planungsdienst adressiert nicht mit einer [`Seqadresse`],
/// sondern mit der Zahl, die im Callbackereignis steht — 0 bis 15 fuer die
/// Decks, 255 fuer die globale Zeitlinie. Zwei Adressraeume mit derselben
/// Bedeutung, und genau eine Stelle, an der uebersetzt wird.
#[inline]
fn ereignisadresse(deck: Option<DeckId>) -> u8 {
    match deck {
        None => crate::projekt::planung::GLOBAL_ADDRESS,
        Some(d) => d.index() as u8,
    }
}

const STATUS_INTERVALL: Duration = Duration::from_millis(100);

/// Zulässiger Frequenzbereich. Unterhalb von 20 Hz hört man nichts mehr,
/// oberhalb von 20 kHz ebenfalls nicht.
const MIN_HZ: f32 = 20.0;
const MAX_HZ: f32 = 20_000.0;

/// Zulässiger Lautstärkebereich. Über 0 dB wird bewusst nichts erlaubt:
/// Vollpegel ist die Obergrenze, alles darüber übersteuert.
const MIN_GAIN_DB: f32 = -60.0;
const MAX_GAIN_DB: f32 = 0.0;

/// Der Summenregler darf auch anheben, um denselben Weg nach oben wie nach unten.
const MIN_MASTER_DB: f32 = -14.0;
const MAX_MASTER_DB: f32 = 14.0;

/// Der Trim je Kanal, symmetrisch um null.
///
/// Er darf anheben, und darin liegt sein ganzer Zweck: Ein leise gemasterter
/// Track wird auf die Lautheit der anderen gebracht, bevor Isolator und Filter ihn
/// zu sehen bekommen. `MAX_GAIN_DB` daneben bleibt bei 0 — der Kanalfader ist ein
/// Ausgang und kein Vorverstärker.
const MIN_TRIM_DB: f32 = -12.0;
const MAX_TRIM_DB: f32 = 12.0;

/// Der Bereich der Tempo-Kopplung in BPM.
const MIN_TEMPO_BPM: f32 = 60.0;
const MAX_TEMPO_BPM: f32 = 200.0;

/// Der Faktorbereich, den ein einzelnes Deck erreichen darf.
///
/// Dieselben Grenzen, die `Command::SetPitch` prüft (±50 %). Sie stehen hier
/// als Zahl und nicht als Prozent, weil die Kopplung direkt einen Faktor
/// rechnet — und sie sind enger als `sync::PITCH_MIN`/`PITCH_MAX`
/// (0,5…2,0): Was ein Regler nicht schicken dürfte, darf die Kopplung nicht
/// hintenherum setzen.
const KOPPLUNG_FAKTOR_MIN: f64 = 0.5;
const KOPPLUNG_FAKTOR_MAX: f64 = 1.5;

/// Die Grenzen der EQ-Kennlinie.
///
/// Boost 0…12 dB. Die Null ist kein Versehen: Sie macht die Bänder zu reinen
/// Absenkern, wie es die Isolator-Sektion mancher Geräte kennt.
const MIN_BOOST_DB: f32 = 0.0;
const MAX_BOOST_DB: f32 = 12.0;
const MIN_CUT_DB: f32 = -60.0;
const MAX_CUT_DB: f32 = -6.0;

/// Die Trennfrequenzen des Isolators.
///
/// Der untere Bereich endet bei 500 Hz und der obere beginnt bei 1500: Zwei
/// Weichen, die einander überholen könnten, wären keine Weichen mehr, sondern ein
/// Mittenband mit negativer Breite. Nach unten begrenzen 80 Hz, nach oben 8000.
const MIN_TRENNUNG_1_HZ: f32 = 80.0;
const MAX_TRENNUNG_1_HZ: f32 = 500.0;
const MIN_TRENNUNG_2_HZ: f32 = 1500.0;
const MAX_TRENNUNG_2_HZ: f32 = 8000.0;

/// Dateiendungen, die der Decoder beherrscht.
///
/// Eine billige Zusatzhürde vor dem Dateizugriff — der eigentliche Schutz ist das
/// Sitzungstoken.
pub(super) const ERLAUBTE_ENDUNGEN: [&str; 10] = [
    "mp3", "wav", "flac", "ogg", "oga", "m4a", "mp4", "aac", "aiff", "aif",
];

/// `?token=…&fenster=…` am Ende der WebSocket-URL.
#[derive(Debug, Deserialize)]
pub struct WsQuery {
    #[serde(default)]
    token: String,
    /// Die Kennung des Fensters, die ein Neuladen übersteht.
    #[serde(default)]
    fenster: Option<String>,
}

/// Nimmt die Verbindung an — oder weist sie ab.
pub async fn upgrade(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<WsQuery>,
    ws: WebSocketUpgrade,
) -> Response {
    if let Err(grund) = pruefe_herkunft(&state, &headers, &query) {
        warn!(grund, "WebSocket-Verbindung abgewiesen");
        return (StatusCode::FORBIDDEN, grund).into_response();
    }

    // Die Zahl der offenen Verbindungen ist begrenzt. Darüber wird angenommen, ein
    // Satz geschickt und mit 1013 geschlossen: Ein hier abgewiesener Handshake käme im
    // Browser nur als 1006 ohne Grund an.
    let Some(platz) = state.verbindung_belegen(drossel::MAX_VERBINDUNGEN) else {
        warn!(
            grenze = drossel::MAX_VERBINDUNGEN,
            "WebSocket-Verbindung abgewiesen: zu viele offene Verbindungen"
        );
        return ws
            .max_message_size(4096)
            .max_frame_size(4096)
            .on_upgrade(abweisen_voll);
    };
    let session_id = state.next_session_id();
    // Wer sich verbindet: Ohne den Namen ließen sich viele kurze Verbindungen im Protokoll keinem Programm
    // zuordnen. Der Kopf `User-Agent` sagt es (der Adapter nennt sich `hades-mcp`), gekürzt auf 48 Zeichen.
    let gegenstelle: String = headers
        .get(axum::http::header::USER_AGENT)
        .and_then(|wert| wert.to_str().ok())
        .unwrap_or("")
        .chars()
        .take(48)
        .collect();
    info!(
        session_id,
        offen = state.ws_verbindungen(),
        gegenstelle = %gegenstelle,
        "WebSocket-Verbindung angenommen"
    );
    // Obergrenze für eingehende Nachrichten. Ohne sie gilt die tungstenite-Vorgabe von
    // 64 MiB je Nachricht und 16 MiB je Frame.
    ws.max_message_size(MAX_NACHRICHT)
        .max_frame_size(MAX_NACHRICHT)
        // Die Verbindung läuft unter ihrer Sitzungsnummer: Was sie stellt, trägt im Bericht ihren Namen.
        .on_upgrade(move |socket| {
            super::urheber::als_sitzung(session_id, async move {
                // Der Platz lebt so lange wie die Verbindung.
                let _platz = platz;
                let agent = gegenstelle.starts_with("hades-mcp");
                bediene(socket, state, session_id, query.fenster, agent).await;
            })
        })
}

/// Eine Verbindung über der Zahl: Satz, dann Close 1013 mit Grund.
async fn abweisen_voll(mut socket: WebSocket) {
    let satz = Event::Error {
        id: None,
        code: ErrorCode::Ueberlastet,
        message: drossel::satz_voll(),
    };
    let _ = sende(&mut socket, &satz).await;
    let _ = socket
        .send(Message::Close(Some(axum::extract::ws::CloseFrame {
            code: 1013,
            reason: drossel::GRUND_VOLL.into(),
        })))
        .await;
}

/// Grösste eingehende WebSocket-Nachricht in Bytes.
const MAX_NACHRICHT: usize = 8 * 1024 * 1024;

/// Die drei Schranken. Gibt bei Ablehnung den Grund zurück. Sie gelten auch für `/abgriff`.
pub(super) fn pruefe_herkunft(
    state: &AppState,
    headers: &HeaderMap,
    query: &WsQuery,
) -> Result<(), &'static str> {
    // 1. Origin gegen eine ausdrückliche Liste.
    //    Ein fehlender Origin wird abgelehnt — sonst wäre das eine stille Lücke.
    let origin = headers
        .get("origin")
        .and_then(|v| v.to_str().ok())
        .ok_or("Origin-Kopf fehlt")?;
    if !state.allowed_origins.iter().any(|o| o == origin) {
        return Err("Origin nicht erlaubt");
    }

    // 2. Host gegen DNS-Rebinding: Origin allein reicht nicht, wenn ein
    //    Angreifer einen eigenen Namen auf 127.0.0.1 zeigen lässt.
    let host = headers
        .get("host")
        .and_then(|v| v.to_str().ok())
        .ok_or("Host-Kopf fehlt")?;
    if !state.allowed_hosts.iter().any(|h| h == host) {
        return Err("Host nicht erlaubt");
    }

    // 3. Token, das nur in der selbst ausgelieferten index.html steht.
    if !state.token_stimmt(&query.token) {
        return Err("Token ungültig");
    }

    Ok(())
}

/// Wie oft das „alle Noten aus“ beim Ende einer Verbindung auf Platz im Befehlsring wartet — und wie lange je
/// Versuch. Zusammen eine halbe Sekunde.
const NOTEN_AUS_VERSUCHE: u32 = 50;
const NOTEN_AUS_PAUSE: Duration = Duration::from_millis(10);

/// Ein Durchgang des „alle Noten aus“: schickt den Befehl an jede Adresse in `offen`, die er erreicht, und lässt dort
/// stehen, was der Ring abgewiesen hat (`AudioHandle::sende` gibt dann `false`). Ohne Audiogriff gibt es nichts zu tun.
///
/// Synchron und ohne `await`, weil `state.audio()` einen Lesegriff des `RwLock` hält, der nicht über einen
/// Haltepunkt hinweg leben darf.
fn noten_aus_einmal(state: &AppState, offen: &mut Vec<Seqadresse>) {
    let griff = state.audio();
    let Some(audio) = griff.as_ref() else {
        offen.clear();
        return;
    };
    offen.retain(|wohin| !audio.sende(SeqBefehl::AlleNotenAus.an(*wohin)));
}

/// Alle Noten aus, bevor die Verbindung geht — und das Scheitern wird behandelt.
///
/// Der Befehl geht je Sequenzer, an dem diese Verbindung gespielt hat.
///
/// Gewartet wird nur im Steuerpfad dieser einen Verbindung — nie im Callback, nie unter einem Schloss.
async fn noten_loslassen(
    state: &AppState,
    adressen: &[Option<Seqadresse>; SEQ_ADRESSEN],
    versuche: u32,
) -> usize {
    let mut offen: Vec<Seqadresse> = adressen.iter().flatten().copied().collect();
    let versuche = versuche.max(1);
    for versuch in 0..versuche {
        noten_aus_einmal(state, &mut offen);
        if offen.is_empty() {
            return 0;
        }
        if versuch + 1 < versuche {
            tokio::time::sleep(NOTEN_AUS_PAUSE).await;
        }
    }
    offen.len()
}

/// Ein gehaltener Cue-Knopf wird beim Verbindungsabriss losgelassen.
///
/// Ein gehaltener Cue ist ein spielendes Deck, das nur so lange spielen soll, wie jemand hält. Die Oberfläche lässt
/// bei Fensterverlust selbst los.
async fn cue_loslassen(state: &AppState, sitzung: u32, versuche: u32) -> usize {
    let mut offen = state.cue_gehalten_von(sitzung);
    let versuche = versuche.max(1);
    for versuch in 0..versuche {
        offen.retain(|deck| {
            state.cue_gehalten_von(sitzung).contains(deck) && !cue_loslassen_einmal(state, *deck)
        });
        if offen.is_empty() {
            return 0;
        }
        if versuch + 1 < versuche {
            tokio::time::sleep(NOTEN_AUS_PAUSE).await;
        }
    }
    offen.len()
}

/// Beim Verbindungsabriss lösen alle Griffe dieser Sitzung — wie [`cue_loslassen`], ein Ringbefehl je Griff, im
/// Steuerpfad.
async fn griffe_loslassen(state: &AppState, sitzung: u32, versuche: u32) -> usize {
    let versuche = versuche.max(1);
    for versuch in 0..versuche {
        for (ort, griff) in state.griffhalter.gehalten_von(sitzung) {
            let los = Command::GriffHalten {
                id: 0,
                ort,
                griff,
                staerke: 1.0,
                an: false,
                muster: None,
                start: crate::audio::GriffStart::Sofort,
                schlaege: None,
            };
            // Ohne Ausgabe klingt auch kein Griff: Nur ein voller Ring lässt ihn offen.
            if !matches!(
                beantworte(state, los),
                Event::Error {
                    code: ErrorCode::Ueberlastet,
                    ..
                }
            ) {
                state.griffhalter.setze(ort, griff, false);
            }
        }
        if state.griffhalter.gehalten_von(sitzung).is_empty() {
            return 0;
        }
        if versuch + 1 < versuche {
            tokio::time::sleep(NOTEN_AUS_PAUSE).await;
        }
    }
    state.griffhalter.gehalten_von(sitzung).len()
}

/// Ein Loslassen über den Weg des Befehls; `true`, wenn nichts mehr zu tun ist (angenommen oder ohne Wirkung).
/// Nur ein voller Ring (`ueberlastet`) lässt es offen.
fn cue_loslassen_einmal(state: &AppState, deck: DeckId) -> bool {
    !matches!(
        beantworte(
            state,
            Command::Cue {
                id: 0,
                deck,
                gedrueckt: false,
            },
        ),
        Event::Error {
            code: ErrorCode::Ueberlastet,
            ..
        }
    )
}

/// Gebundener Start/Halt antwortet mit `ok`. Die eigene Sitzung braucht daneben die
/// bestätigte Zeitlinie: Der Watch verteilt nur an Fremdsitzungen und ersetzt diese
/// direkte Zustellung deshalb nicht.
fn gebundene_transportantwort(ereignis: Event) -> (Option<Event>, Event) {
    match ereignis {
        meldung @ Event::SeqZeitlinie { id, .. } => (Some(meldung), Event::Ok { id }),
        absage => (None, absage),
    }
}

/// Steht auf INFO im Laufprotokoll.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Verbindungsende {
    /// Der Client schloss mit einem Close-Rahmen, mit Code und Grund oder ohne (im Browser 1005).
    Geschlossen(Option<(u16, String)>),
    OhneRahmen,
    Empfang(String),
    Senden(String),
    /// Die inneren Kanäle der Engine sind zu: Sie geht.
    EngineEndet,
}

impl Verbindungsende {
    fn aus_rahmen(rahmen: Option<axum::extract::ws::CloseFrame>) -> Self {
        Self::Geschlossen(rahmen.map(|r| (r.code, r.reason.to_string())))
    }
}

impl std::fmt::Display for Verbindungsende {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            // Der Grund kommt vom Client: in Anführungszeichen und mit maskierten Steuerzeichen, damit er keine
            // zweite Protokollzeile vortäuschen kann.
            Self::Geschlossen(Some((code, grund))) if !grund.is_empty() => {
                write!(f, "vom Client geschlossen, Code {code}, {grund:?}")
            }
            Self::Geschlossen(Some((code, _))) => {
                write!(f, "vom Client geschlossen, Code {code}")
            }
            Self::Geschlossen(None) => f.write_str("vom Client geschlossen, ohne Code"),
            Self::OhneRahmen => f.write_str("abgerissen ohne Close-Rahmen"),
            Self::Empfang(e) => write!(f, "Empfang gescheitert: {e}"),
            Self::Senden(e) => write!(f, "Senden gescheitert: {e}"),
            Self::EngineEndet => f.write_str("die Engine beendet sich"),
        }
    }
}

fn frueh_beendet(session_id: u32, grund: &Verbindungsende) {
    info!(session_id, %grund, "WebSocket-Verbindung beendet, bevor sie stand");
}

/// Die Schleife einer offenen Verbindung.
///
/// Zwei Dinge laufen gleichzeitig: eingehende Befehle beantworten und den
/// Zustand regelmässig hinausschicken. `select!` bedient beides, ohne dass
/// eines das andere blockiert.
async fn bediene(
    mut socket: WebSocket,
    state: Arc<AppState>,
    session_id: u32,
    fenster: Option<String>,
    agent: bool,
) {
    let verlauf = verlaufsfach::Verlaufsfach::oeffne(fenster, session_id);
    // Ein Griff für beide Auskünfte: Käme zwischen zwei Lesewachen der Gerätewechsel, warteten er und diese Verbindung aufeinander.
    let geraet = state.audio().as_ref().map(|a| a.geraet().to_string());
    // Der Grund vom Start gilt nur, solange wirklich keine Ausgabe läuft.
    let audio_fehler = state.audio_fehler.clone().filter(|_| geraet.is_none());
    let hallo = Event::Hello {
        protocol_version: PROTOCOL_VERSION,
        engine_version: env!("CARGO_PKG_VERSION").to_string(),
        session_id,
        max_kanaele: crate::deck::MAX_KANAELE as u8,
        stumm: state.stumm,
        geraet,
        audio_fehler,
        verlauf_uebernommen: verlauf.uebernommen(),
    };
    if let Err(grund) = sende(&mut socket, &hallo).await {
        frueh_beendet(session_id, &grund);
        return;
    }
    let _kontext_sitzung = state.seq_kontext.sitzung(session_id);

    // Ein neu verbundenes Fenster sieht auch MCP-Start/Stop von zuvor.
    // Abonnieren und Standholen sind ein Watchgriff, ohne Replay-Lücke.
    let mut seq_zeitlinien = state.seq_zeitlinien_abonnieren();
    let anfang: Vec<_> = seq_zeitlinien
        .borrow_and_update()
        .iter()
        .flatten()
        .cloned()
        .collect();
    for ereignis in anfang {
        if let Err(grund) = sende(&mut socket, &ereignis).await {
            frueh_beendet(session_id, &grund);
            return;
        }
    }

    // Nachreichen, was schon in den Decks liegt. Eine Oberfläche, die sich
    // jetzt erst verbindet, hat die `trackLoaded`-Ereignisse nie gesehen —
    // ohne das stünde dort „kein Track geladen", während die Engine spielt.
    for (deck, track) in state.track_infos() {
        let ereignis = Event::TrackLoaded {
            // id 0: Diese Nachricht beantwortet keinen Befehl. Die
            // Oberfläche prüft die id ohnehin nur bei `ok` und `error`.
            id: 0,
            deck,
            track,
        };
        if let Err(grund) = sende(&mut socket, &ereignis).await {
            frueh_beendet(session_id, &grund);
            return;
        }
    }

    // Das Startpult dieses Laufs: wie die Tracks oben — vor der ersten Mischung, die die Oberfläche gleich
    // holt. Was später entsteht, bringt der Takt; der Stand beginnt je Verbindung bei 0.
    let mut gesendeter_startpultstand = 0u64;
    if let Some((stand, ereignis)) = state.startpult.seit(0) {
        gesendeter_startpultstand = stand;
        if let Err(grund) = sende(&mut socket, &ereignis).await {
            frueh_beendet(session_id, &grund);
            return;
        }
    }

    // Lange Arbeiten laufen neben dieser Schleife, nicht in ihr. Ihre Antwort
    // kommt über diesen Kanal zurück und wird geschickt wie jede andere.
    let (spaet_sender, mut spaet) = tokio::sync::mpsc::channel::<Event>(8);

    // Mutierende Bibliotheksbefehle brauchen zusätzlich eine feste
    // Ankunftsreihenfolge: Zwei getrennte `spawn`-Tasks könnten sich vor dem
    // Projekt-I/O-Broker vertauschen. Genau ein Worker liest diesen begrenzten FIFO,
    // führt Scan/Änderung, persistierende Speicherung und Antwort vollständig
    // nacheinander aus.
    let (bibliothek_sender, mut bibliothek_empfaenger) = tokio::sync::mpsc::channel::<Command>(2);
    let (bibliothek_antwort_sender, mut bibliothek_antwort_empfaenger) =
        tokio::sync::mpsc::channel::<(Event, tokio::sync::oneshot::Sender<()>)>(1);
    let bibliothek_zustand = Arc::clone(&state);
    let _bibliothek_worker = tokio::spawn(async move {
        while let Some(befehl) = bibliothek_empfaenger.recv().await {
            let antwort = match befehl {
                Command::LibScan { id, pfad, weitere } => {
                    let pfade = std::iter::once(pfad).chain(weitere).collect();
                    lies_ein(&bibliothek_zustand, id, pfade).await
                }
                anderer => bibliotheksbefehl_budgetiert(&bibliothek_zustand, anderer).await,
            };
            let (quittiere, quittung) = tokio::sync::oneshot::channel();
            if bibliothek_antwort_sender
                .send((antwort, quittiere))
                .await
                .is_ok()
            {
                // Erst die Quittung des Socket-Tasks erlaubt den nächsten
                // Auftrag. Bei Verbindungsabbruch endet das Warten mit Err;
                // bereits angenommene Befehle werden trotzdem persistiert.
                let _ = quittung.await;
            }
        }
    });

    // Der Stand der Mischung, den diese Verbindung zuletzt geschickt hat.
    let mut gesendeter_mischungsstand = state.mischung_stand();
    let mut gesendeter_vergleichsauftrag = 0u64;
    // Ausschließlich eigene noch nicht ausgelieferte Produktbelege; kein Abholpoll im Leerlauf.
    let mut regler_produkt_offen = 0usize;
    let mut regler_produkt_stream = 0u64;
    // Dasselbe für die Track-Angaben: Sie sind beim Verbindungsaufbau
    // gerade eben verschickt worden.
    let mut gesendeter_trackstand = state.track_stand();

    // Und dasselbe für die Projektdateien. Gemeldet wird nur, was ab jetzt geschrieben
    // wird.
    let mut gesendeter_projektstand = super::projekte::geschrieben_stand();

    // Die freie Aufnahme dieser Verbindung: `None` heisst aus, `Some(raster)` heisst
    // an. Ein Wert und nicht zwei — „an, aber ohne Raster" gibt es nicht.
    let mut aufnahme: Option<super::seq_aufnahme::Raster> = None;

    // Wo diese Verbindung schon einmal eine Taste gedrueckt hat. Der Platz ist
    // `Seqadresse::index`, der Inhalt die Adresse selbst — so braucht es keinen
    // Rueckweg von der Nummer zur Adresse.
    let mut noten_adressen: [Option<Seqadresse>; SEQ_ADRESSEN] = [None; SEQ_ADRESSEN];

    // Die Ereignisse der Exporte, von jeder Sitzung bestellt: Ein Export gehört der Engine, und jede offene
    // Oberfläche erfährt von ihm — nicht nur die, die ihn bestellt hat. Abonniert wird hier, vor der
    // Schleife: Was ab jetzt geschieht, kommt an.
    let mut export_ereignisse = state.exporte().abonnieren();
    // Die Werte der Gerätestimmen nach einem Schreiben — aller Sitzungen.
    let mut geraete_ereignisse = state.geraete_folger.abonnieren();

    // Alle Verbindungen ticken auf demselben Raster: Die erste baut das Statusbild
    // eines Takts, alle weiteren schicken dieselben Bytes.
    let mut takt = tokio::time::interval_at(
        tokio::time::Instant::from_std(super::statusbild::naechster_takt(
            std::time::Instant::now(),
            STATUS_INTERVALL,
        )),
        STATUS_INTERVALL,
    );
    // Hängt die Oberfläche kurz, sollen die verpassten Takte nicht nachgeholt
    // werden — sonst käme ein Schwall veralteter Zustände auf einmal.
    takt.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    // Das Befehlsbudget dieser Verbindung.
    let mut bremse = drossel::Drossel::neu(Instant::now());

    // Ein Ausdruck, kein bloßer Kreislauf: Ein Weg hinaus ohne Grund übersetzt nicht.
    let ende = loop {
        tokio::select! {
            eingang = socket.recv() => {
                let Some(eingang) = eingang else { break Verbindungsende::OhneRahmen };
                let nachricht = match eingang {
                    Ok(n) => n,
                    Err(e) => break Verbindungsende::Empfang(e.to_string()),
                };

                match nachricht {
                    Message::Text(text) => {
                        // Die Ratenbremse vor allem anderen: Ein gebremster Befehl wird nicht ausgeführt,
                        // aber beantwortet — mit seiner `id` und einem Satz.
                        let jetzt = Instant::now();
                        if let drossel::Urteil::Gebremst { id } = bremse.pruefe(text.as_str(), jetzt) {
                            if bremse.melden(jetzt) {
                                warn!(session_id, gebremst = bremse.gebremst, "Befehlsrate über dem Budget, Befehle verworfen");
                            }
                            let antwort = Event::Error {
                                id: id.or_else(|| nur_die_id(text.as_str())),
                                code: ErrorCode::Ueberlastet,
                                message: drossel::satz_gebremst(),
                            };
                            if let Err(grund) = sende(&mut socket, &antwort).await {
                                break grund;
                            }
                            continue;
                        }
                        // `None` heisst: Die Antwort kommt später über den Kanal.
                        let antwort = match serde_json::from_str::<Command>(text.as_str()) {
                            // Deck-Laden läuft neben dieser Schleife.
                            Ok(Command::LoadTrack { id, deck, path }) => {
                                let zustand = Arc::clone(&state);
                                let zurueck = spaet_sender.clone();
                                // Diese Empfangsschleife ist die Reihenfolge der
                                // Nutzerabsichten. Kapazitaet und Prioritaet werden
                                // erst danach vom Broker entschieden.
                                let generation = state.neue_deck_generation(deck);
                                tokio::spawn(async move {
                                    let a = lade_track(&zustand, id, deck, path, generation).await;
                                    let _ = zurueck.send(a).await;
                                });
                                None
                            }
                            Ok(Command::SeqLoad { id, name, seq_deck }) => {
                                let absicht = slices::muster_absicht(&state, adresse(seq_deck));
                                let zustand = Arc::clone(&state);
                                let zurueck = spaet_sender.clone();
                                tokio::spawn(async move {
                                    let ereignis = slices::lade_muster(&zustand, id, name, absicht).await;
                                    let _ = zurueck.send(ereignis).await;
                                });
                                None
                            }
                            Ok(Command::SeqClipAusschnitt { id, stimme, pfad, ausschnitt, quellen_fassung, seq_deck }) => {
                                let adresse = adresse(seq_deck);
                                let ziel: crate::audio::Stimme = stimme.into();
                                let generation = slices::clip_absicht(&state, adresse, ziel);
                                let zustand = Arc::clone(&state);
                                let zurueck = spaet_sender.clone();
                                tokio::spawn(async move {
                                    let ereignis = slices::lade_clip(&zustand, id, adresse, ziel, pfad, slices::SliceWahl { ausschnitt, quellen_fassung }, generation).await;
                                    let _ = zurueck.send(ereignis).await;
                                });
                                None
                            }
                            Ok(Command::SeqClipStapel { id, clips, nur_leer, rueckweg_id, seq_deck }) => {
                                match slices::clip_stapel_absicht(&state, id, adresse(seq_deck), clips, nur_leer, rueckweg_id) {
                                    Ok(absicht) => {
                                        let zustand = Arc::clone(&state);
                                        let zurueck = spaet_sender.clone();
                                        tokio::spawn(async move {
                                            let ereignis = slices::lade_clip_stapel(&zustand, id, absicht).await;
                                            let _ = zurueck.send(ereignis).await;
                                        });
                                        None
                                    }
                                    Err(fehler) => Some(fehler.ereignis()),
                                }
                            }
                            Ok(Command::SeqClipStapelZurueck { id, rueckweg_id, seq_deck }) => {
                                Some(slices::clip_stapel_zurueck(
                                    &state,
                                    id,
                                    adresse(seq_deck),
                                    &rueckweg_id,
                                ))
                            }
                            Ok(Command::SeqClip {
                                id,
                                stimme,
                                pfad,
                                seq_deck,
                            }) => {
                                let adresse = adresse(seq_deck);
                                let ziel: crate::audio::Stimme = stimme.into();
                                let generation = slices::clip_absicht(&state, adresse, ziel);
                                if pfad.is_none() {
                                    let _ = state.ressourcen().absicht_verwerfen(
                                        crate::ressourcen::Absicht {
                                            bereich: format!(
                                                "seq:{}:clip:{}",
                                                adresse.index(),
                                                ziel.index()
                                            ),
                                            generation: generation
                                                .saturating_mul(4)
                                                .saturating_add(3)
                                                .max(1),
                                        },
                                    );
                                }
                                let zustand = Arc::clone(&state);
                                let zurueck = spaet_sender.clone();
                                tokio::spawn(async move {
                                    let a = lade_clip(
                                        &zustand,
                                        id,
                                        adresse,
                                        ziel,
                                        pfad,
                                        generation,
                                    )
                                    .await;
                                    let _ = zurueck.send(a).await;
                                });
                                None
                            }
                            // Die Stapelanalyse dauert Minuten — hundert
                            // Millisekunden je Track, mal zweihundert Tracks.
                            // Sie gehört aus demselben Grund daneben wie das
                            // Einlesen, nur noch dringender: Solange sie
                            // läuft, muss das Pult bedienbar bleiben.
                            Ok(Command::LibAnalyse { id, pfade }) => {
                                if state.stapel_beginnen() {
                                    let zustand = Arc::clone(&state);
                                    let zurueck = spaet_sender.clone();
                                    tokio::spawn(async move {
                                        analysiere_stapel(&zustand, id, pfade, zurueck).await;
                                    });
                                    None
                                } else {
                                    Some(fehler(
                                        id,
                                        ErrorCode::BadRequest,
                                        "Es läuft schon eine Stapelanalyse".to_string(),
                                    ))
                                }
                            }
                            // Einlesen dauert Sekunden — aus demselben Grund
                            // daneben.
                            //
                            // Ein Platz in der Schlange, aber kein Dekodierplatz.
                            Ok(befehl @ Command::LibScan { .. }) => {
                                bibliotheksauftrag_einreihen(&bibliothek_sender, befehl)
                            }
                            // Ein Bounce dekodiert jede Quelldatei und
                            // schreibt eine WAV. Das dauert Sekunden und
                            // gehört aus demselben Grund daneben wie das
                            // Einlesen: Auf dem Verbindungs-Task würde es
                            // jede andere Nachricht dieser Sitzung stauen.
                            Ok(Command::SchnittMasterAuftrag {id,name,auswahl}) => {
                                match auswahl {
                                    super::protocol::MasterAuswahl::AktuellesPult=>Some(match masterauftrag::aktuelles_pult(&state,id,name) {
                                        Ok(auftrag)=>Event::SchnittMasterAuftrag{id,auftrag},Err(e)=>fehler(id,ErrorCode::BadRequest,e)}),
                                    projekt @ super::protocol::MasterAuswahl::Projektmaster{..}=> {
                                        let zustand=Arc::clone(&state);let zurueck=spaet_sender.clone();
                                        tokio::spawn(async move {let antwort=masterauftrag::auswahl(&zustand,id,name,projekt).await;let _=zurueck.send(antwort).await;});None
                                    }
                                }
                            }
                            Ok(Command::DateivorschauStop {id})=>Some(super::vorhoeren::stop(&state,id)),
                            Ok(befehl @ Command::SchnittVorhoeren {..})=> {
                                match super::vorhoeren::reserviere(&state) {
                                    Err(e)=>Some(fehler(befehl.id(),ErrorCode::Ueberlastet,e)),
                                    Ok(absicht)=> {let zustand=Arc::clone(&state);let zurueck=spaet_sender.clone();
                                        tokio::spawn(async move {let antwort=masterauftrag::vorhoeren(&zustand,befehl,absicht).await;let _=zurueck.send(antwort).await;});None}
                                }
                            }
                            Ok(befehl @ Command::SchnittRendern { .. }) => {
                                match masterauftrag::fuer_render(&state,&befehl) {
                                    Err(e)=>Some(fehler(befehl.id(),ErrorCode::BadRequest,e)),
                                    Ok(master_auftrag)=> {
                                        let zustand=Arc::clone(&state);let zurueck=spaet_sender.clone();let melder=spaet_sender.clone();
                                        let lauf=state.exporte().starte(ExportArt::Schnitt,session_id,befehl.id());
                                        tokio::spawn(async move {let a=rendere_schnitt_mit_masterauftrag(&zustand,befehl,&melder,lauf,master_auftrag).await;
                                            let _=zurueck.send(a).await;});None
                                    }
                                }
                            }
                            // Ein Muster offline rechnen dekodiert im schlimmsten Fall vier Clips und schreibt
                            // eine WAV. Daneben, aus demselben Grund wie der Bounce.
                            Ok(Command::SeqRendern { id, name, takte, durchlaeufe, nahtlos, probe, projekt, seq_deck, ziel_spitze_dbfs, ueberschreiben, stems, familie }) => {
                                let zustand = Arc::clone(&state);
                                let zurueck = spaet_sender.clone();
                                // Wie der Bounce: ein Auftrag an die Engine, mit Nummer und abbrechbar.
                                let lauf = state.exporte().starte(ExportArt::Muster, session_id, id);
                                let laenge = super::seq_rendern::Laengenwunsch { takte, durchlaeufe, nahtlos };
                                let probe = super::seq_rendern::ist_messung(probe, agent, name.as_deref());
                                tokio::spawn(async move {
                                    // Mit `projekt` oder einem Deck rechnet die Ereignisleitung; sonst bleibt es das
                                    // Raster im Spiegel. Nur die Quelle wählt den Weg, nie ein Pegelfeld.
                                    let a = if stems.is_some() || super::seq_rendern::ueber_ereignisleitung(projekt.as_deref(), seq_deck) {
                                        super::seq_rendern::rendere_projekt(&zustand, id,
                                            super::seq_rendern::RenderWahl {projekt,deck:seq_deck,ziel_spitze_dbfs,ueberschreiben,stems,familie,probe},
                                            name,laenge,lauf).await
                                    } else {
                                        rendere_muster(&zustand, id, name, laenge, ziel_spitze_dbfs, ueberschreiben, familie, probe, lauf).await
                                    };
                                    let _ = zurueck.send(a).await;
                                });
                                None
                            }
                            // Die Länge eines Renders, bevor er rechnet: liest wie der Render ein Projekt oder
                            // den Live-Stand — daneben, nicht in der Schleife. Kein Export, keine Nummer.
                            Ok(Command::SeqRenderPlanen { id, takte, durchlaeufe, nahtlos, projekt, seq_deck, stems }) => {
                                let zustand = Arc::clone(&state);
                                let zurueck = spaet_sender.clone();
                                let laenge = super::seq_rendern::Laengenwunsch { takte, durchlaeufe, nahtlos };
                                tokio::spawn(async move {
                                    let a = super::seq_rendern::plane(&zustand, id, projekt, seq_deck, laenge, stems).await;
                                    let _ = zurueck.send(a).await;
                                });
                                None
                            }
                            // Ein Projekt zu lesen, zu migrieren und in eine samplegenaue Zeitlinie zu
                            // uebersetzen ist Datei-I/O plus Rechnen, und das Vorfuellen wartet danach auf
                            // drei fertige Planpakete. Daneben, aus demselben Grund wie das Laden eines
                            // Tracks.
                            Ok(Command::MusterVorhoeren {id,projekt,ziel,bereich,edit_revision,studio}) => {
                                let auftrag=super::mustervorhoeren::reserviere(&state).map(|a|a.im_studio(studio));
                                let zustand=Arc::clone(&state);
                                let zurueck=spaet_sender.clone();
                                tokio::spawn(async move {
                                    let a=super::mustervorhoeren::starten(&zustand,id,projekt,ziel,bereich,edit_revision,auftrag).await;
                                    let _=zurueck.send(a).await;
                                });
                                None
                            }
                            Ok(Command::SeqStart {id,seq_deck}) => {
                                if let Some(projekt)=super::seq_projekt::gebundenes_projekt(&state,seq_deck) {
                                state.geraete_folger.starte(&state);
                                let auftrag=reserviere_zeitlinienauftrag(&state).map(|mut a|{a.spielen=Some(true);a.nahtlos=true;a});
                                let zustand=Arc::clone(&state);
                                let zurueck=spaet_sender.clone();
                                tokio::spawn(async move {
                                    // Spielt es schon und wartet ein Muster auf seine Eins, frischt der Start beide
                                    // Pläne auf; der Auftrag „sofort“ nähme dem Wartenden seinen Platz.
                                    let platz=adresse(seq_deck).index();
                                    let im_warten=if zustand.geraete_folger.wartet(platz).is_some() {
                                        geraete_folger::plane_neu(&zustand,platz,seq_deck,&projekt,id,session_id).await
                                    } else {None};
                                    let a=match im_warten {
                                        Some(a)=>a,
                                        None=>{
                                            let a=aktiviere_zeitlinie(&zustand,id,projekt.clone(),seq_deck,None,auftrag).await;
                                            zustand.melde_seq_zeitlinie(a,session_id,Some(projekt))
                                        }
                                    };
                                    let (meldung,antwort)=gebundene_transportantwort(a);
                                    if let Some(meldung)=meldung && zurueck.send(meldung).await.is_err() {return;}
                                    let _=zurueck.send(antwort).await;
                                });
                                None
                                } else {Some(beantworte(&state,Command::SeqStart{id,seq_deck}))}
                            }
                            Ok(befehl @ Command::SeqZeitlinieAktivieren { .. }) => {
                                match nimm_aktivierung(&state, session_id, befehl) {
                                    Ok(arbeit) => {
                                        let zurueck = spaet_sender.clone();
                                        tokio::spawn(async move {
                                            let _ = zurueck.send(arbeit.await).await;
                                        });
                                        None
                                    }
                                    Err(absage) => Some(*absage),
                                }
                            }
                            // Ein Gerätewechsel baut einen zweiten Stream auf; cpal wartet dabei bis zu zehn
                            // Sekunden auf den Treiber. Daneben, aus demselben Grund.
                            Ok(befehl @ Command::SchnittSpielen { .. }) => {
                                let zustand = Arc::clone(&state);
                                let zurueck = spaet_sender.clone();
                                // Wie beim Deck entsteht die Reihenfolge in
                                // der Empfangsschleife, bevor der Scheduler
                                // die langen Vorbereitungen parallel startet.
                                let generation = state.neue_schnitt_generation();
                                tokio::spawn(async move {
                                    let a =
                                        spiele_schnitt(&zustand, befehl, generation).await;
                                    let _ = zurueck.send(a).await;
                                });
                                None
                            }
                            Ok(Command::SetDevice { id, geraet, endpunkt_id }) => {
                                let zustand = Arc::clone(&state);
                                let zurueck = spaet_sender.clone();
                                tokio::spawn(async move {
                                    let a = setze_geraet(&zustand, id, geraet, endpunkt_id).await;
                                    let _ = zurueck.send(a).await;
                                });
                                None
                            }
                            // Derselbe Weg wie beim Ausgabegerät, und aus demselben Grund: Der Aufbau wartet
                            // bis zu zehn Sekunden auf den Treiber, und die WebSocket-Schleife darf
                            // währenddessen nicht stehen.
                            Ok(Command::SetCueDevice { id, geraet, endpunkt_id }) => {
                                let zustand = Arc::clone(&state);
                                let zurueck = spaet_sender.clone();
                                tokio::spawn(async move {
                                    let a = setze_cue_geraet(&zustand, id, geraet, endpunkt_id).await;
                                    let _ = zurueck.send(a).await;
                                });
                                None
                            }
                            // Und der Booth genauso — derselbe Weg, dieselbe Begründung.
                            Ok(Command::SetBoothDevice { id, geraet, endpunkt_id }) => {
                                let zustand = Arc::clone(&state);
                                let zurueck = spaet_sender.clone();
                                tokio::spawn(async move {
                                    let a = setze_booth_geraet(&zustand, id, geraet, endpunkt_id).await;
                                    let _ = zurueck.send(a).await;
                                });
                                None
                            }
                            // Und das Mikrofon. Derselbe Weg aus demselben Grund — der Aufbau wartet bis zu
                            // zehn Sekunden auf den Treiber —, aber er baut nur den Eingangsstrom neu und
                            // lässt die Ausgabe in Ruhe.
                            Ok(Command::SetMicDevice { id, geraet, endpunkt_id }) => {
                                let zustand = Arc::clone(&state);
                                let zurueck = spaet_sender.clone();
                                tokio::spawn(async move {
                                    let a = setze_mic_geraet(&zustand, id, geraet, endpunkt_id).await;
                                    let _ = zurueck.send(a).await;
                                });
                                None
                            }
                            // Die freie Aufnahme an und aus. Sie geht nicht durch `beantworte`: Ihr Zustand
                            // gehört dieser Verbindung, und `beantworte` kennt nur das Gerät.
                            Ok(Command::SeqAufnahme { id, an, raster }) => {
                                if an {
                                    let name = raster.unwrap_or_else(|| "1/16".to_string());
                                    match super::seq_aufnahme::Raster::von_name(&name) {
                                        Some(r) => {
                                            aufnahme = Some(r);
                                            Some(Event::SeqAufnahmeBestaetigt {id,seq_aufnahme:super::seq_aufnahme::stand(aufnahme,session_id)})
                                        }
                                        None => Some(fehler(
                                            id,
                                            ErrorCode::BadRequest,
                                            format!(
                                                "unbekanntes Raster {name:?} - erlaubt sind {}",
                                                super::seq_aufnahme::Raster::erlaubte_namen()
                                            ),
                                        )),
                                    }
                                } else {
                                    aufnahme = None;
                                    Some(Event::SeqAufnahmeBestaetigt {id,seq_aufnahme:super::seq_aufnahme::stand(aufnahme,session_id)})
                                }
                            }
                            // Ändernde Bibliotheksbefehle serialisieren und
                            // speichern die bis zu 20.000 Einträge vollständig.
                            // Sie laufen deshalb wie Scan und Stapelanalyse
                            // unter dem einen Projekt-I/O-Budget, während die
                            // WebSocket-Schleife weiter Status senden kann.
                            Ok(befehl @ (
                                Command::LibClean { .. }
                                | Command::LibRate { .. }
                                | Command::LibColor { .. }
                                | Command::LibTags { .. }
                                | Command::LibSmart { .. }
                                | Command::TitelMarke { .. }
                                | Command::LibPlaylist { .. }
                                | Command::LibSetzeAnalyse { .. }
                            )) => {
                                bibliotheksauftrag_einreihen(&bibliothek_sender, befehl)
                            }
                            Ok(befehl @ (Command::ReglerVerfolgt { .. } | Command::ReglerGemessen { .. } | Command::ReglerMessungStart { .. } | Command::ReglerMessungEnde { .. } | Command::ReglerMessungHolen { .. })) => {
                                let verfolgt=matches!(&befehl,Command::ReglerVerfolgt{..});
                                let antwort=beantworte_reglermessung(&state,befehl,session_id);
                                if verfolgt && let Event::ReglerAntwort{quittung:Some(q),..}=&antwort {
                                    if regler_produkt_stream!=q.stream_generation {regler_produkt_offen=0;regler_produkt_stream=q.stream_generation;}
                                    regler_produkt_offen=regler_produkt_offen.saturating_add(1);
                                }
                                Some(antwort)
                            }
                            Ok(Command::SeqStimmeGezeigt { id, stimme, seq_deck, nr, wartet }) => {
                                let stimme: crate::audio::Stimme = stimme.into();
                                klangbank::fasse_an(adresse(seq_deck).index(), stimme.index());
                                Some(match state.stimmwahl.melde(super::stimmwahl::Anzeige {
                                    sitzung: session_id, adresse: ereignisadresse(seq_deck),
                                    stimme: stimme.index() as u8, nr, wartet,
                                }) {
                                    Ok(_) => Event::Ok { id },
                                    Err(satz) => fehler(id, ErrorCode::BadRequest, satz),
                                })
                            }
                            Ok(Command::VergleichMelden { id, vergleiche, auftrag, angewendet }) => {
                                Some(match state.vergleiche.melden(session_id, vergleiche, auftrag, angewendet) {
                                    Ok(sicht) => Event::VergleichSicht { id, sicht },
                                    Err(satz) => fehler(id, ErrorCode::BadRequest, satz),
                                })
                            }
                            Ok(befehl) => {
                                let gebundener_halt=match &befehl {
                                    Command::SeqStop{id,seq_deck} if super::seq_projekt::gebundenes_projekt(&state,*seq_deck).is_some()=>Some((*id,*seq_deck)),
                                    _=>None,
                                };
                                // Merken, an welchem Sequenzer diese Verbindung spielt — der Haken fuer das „alles
                                // los" beim Verbindungsende.
                                if let Command::SeqNoteAn { seq_deck, .. } = &befehl {
                                    let wohin = adresse(*seq_deck);
                                    noten_adressen[wohin.index()] = Some(wohin);
                                }
                                // Dasselbe für die Hand an einem Geräteregler.
                                if let Command::SeqGeraetParam { seq_deck, griff: Some(true), .. }
                                    | Command::SeqStimmeGain { seq_deck, griff: Some(true), .. } = &befehl {
                                    let wohin = adresse(*seq_deck);
                                    noten_adressen[wohin.index()] = Some(wohin);
                                }
                                // Der Mitschnitt der freien Aufnahme steht in einer eigenen Funktion, damit er
                                // ohne Netzwerk pruefbar ist.
                                let antwort=beantworte_mit_aufnahme(&state, aufnahme, befehl);
                                if let Some((id,seq_deck))=gebundener_halt && matches!(antwort,Event::Ok{..}) {
                                    let halt=beantworte(&state,Command::SeqZeitlinieStopp{id,seq_deck});
                                    let halt=state.melde_seq_zeitlinie(halt,session_id,None);
                                    let (meldung,antwort)=gebundene_transportantwort(halt);
                                    if let Some(meldung)=meldung && let Err(grund)=sende(&mut socket,&meldung).await {break grund;}
                                    Some(antwort)
                                } else {Some(antwort)}
                            }
                            // Die rohe serde-Meldung ist englisch und redet
                            // von Spalten und Schlüsseln. Sie gehört ins Log,
                            // nicht in die Oberfläche.
                            Err(e) => {
                                debug!(session_id, fehler = %e, "Nachricht nicht lesbar");
                                Some(Event::Error {
                                    // Die `id` steht im JSON, auch wenn der Rest
                                    // nicht lesbar ist — ein unbekannter
                                    // Kurvenname macht die Nummer daneben nicht
                                    // ungültig. Ohne sie kann die Oberfläche den
                                    // Fehler keinem Befehl zuordnen: Sie führt
                                    // ihre offenen Aufträge nach `id`, und ein
                                    // Ladevorgang, dessen Fehler nicht ankommt,
                                    // bliebe für immer auf „wird geladen …".
                                    id: nur_die_id(text.as_str()),
                                    code: ErrorCode::BadRequest,
                                    message: "Die Nachricht ist kein gültiger Befehl"
                                        .to_string(),
                                })
                            }
                        };
                        if let Some(antwort) = antwort {
                            let antwort = state.melde_seq_zeitlinie(antwort, session_id, None);
                            if let Err(grund) = sende(&mut socket, &antwort).await {
                                break grund;
                            }
                        }
                    }
                    Message::Binary(_) => {
                        let antwort = Event::Error {
                            id: None,
                            code: ErrorCode::BadRequest,
                            message: "Binärnachrichten werden noch nicht verwendet".into(),
                        };
                        if let Err(grund) = sende(&mut socket, &antwort).await {
                            break grund;
                        }
                    }
                    // Das „alle Noten aus“ steht hinter der Schleife, damit es auf jedem Weg hinaus
                    // gilt — auch beim Abriss ohne Close-Rahmen, bei einer gestörten Verbindung und wenn
                    // das Senden scheitert.
                    Message::Close(rahmen) => break Verbindungsende::aus_rahmen(rahmen),
                    // Ping und Pong beantwortet axum selbst.
                    Message::Ping(_) | Message::Pong(_) => {}
                }
            }

            // Große Bibliotheksantworten besitzen ihren eigenen Ein-Platz-
            // Kanal. Erst nach diesem Sendeversuch darf der FIFO-Worker die
            // nächste Mutation materialisieren.
            Some((antwort, quittiere)) = bibliothek_antwort_empfaenger.recv() => {
                let gesendet = sende(&mut socket, &antwort).await;
                let _ = quittiere.send(());
                if let Err(grund) = gesendet {
                    break grund;
                }
            }

            // Die Antwort einer langen Arbeit, sobald sie fertig ist.
            Some(antwort) = spaet.recv() => {
                if let Err(grund) = sende(&mut socket, &antwort).await {
                    break grund;
                }
            }

            // Nur Fremdsitzungen brauchen die zusätzliche Zustellung; die
            // eigene erhält bereits ihre direkte, nummerierte Antwort.
            geaendert = seq_zeitlinien.changed() => {
                if geaendert.is_err() { break Verbindungsende::EngineEndet; }
                let neu: Vec<_> = seq_zeitlinien.borrow_and_update().iter().flatten().filter(|e| {
                    matches!(e, Event::SeqZeitlinie {session_id: Some(ursprung), ..} if *ursprung != session_id)
                }).cloned().collect();
                let mut abgerissen = None;
                for ereignis in neu {
                    if let Err(grund) = sende(&mut socket, &ereignis).await {
                        abgerissen = Some(grund);
                        break;
                    }
                }
                if let Some(grund) = abgerissen { break grund; }
            }

            // Die Werte der Gerätestimmen — aller Sitzungen. Verpasst eine Verbindung welche, steht der
            // Stand im Projekt.
            ereignis = geraete_ereignisse.recv() => {
                match ereignis {
                    Ok(ereignis) => {
                        if let Err(grund) = sende(&mut socket, &ereignis).await {
                            break grund;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(verpasst)) => {
                        debug!(session_id, verpasst, "Gerätewerte verpasst");
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break Verbindungsende::EngineEndet,
                }
            }

            // Die Ereignisse der Exporte — aller Sitzungen.
            ereignis = export_ereignisse.recv() => {
                match ereignis {
                    Ok(ereignis) => {
                        if let Err(grund) = sende(&mut socket, &ereignis).await {
                            break grund;
                        }
                    }
                    // Diese Oberfläche hat zu langsam gelesen und Ereignisse verpasst. Der Statusbericht trägt den
                    // Stand (`exporte`); verloren geht höchstens Anzeige, nie Arbeit.
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(verpasst)) => {
                        debug!(session_id, verpasst, "Exportereignisse verpasst");
                    }
                    // Der Sender lebt im `AppState`, den diese Verbindung hält: Geschlossen heißt, die Engine geht.
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break Verbindungsende::EngineEndet,
                }
            }

            _ = takt.tick() => {
                if let Some(auftrag) = state.vergleiche.offen(session_id)
                    && auftrag.nr != gesendeter_vergleichsauftrag {
                    gesendeter_vergleichsauftrag = auftrag.nr;
                    if let Err(grund) = sende(&mut socket, &Event::VergleichAuftrag { sitzung: session_id, auftrag }).await {
                        break grund;
                    }
                }
                // Hat eine andere Oberfläche die Mischung verstellt, gehört
                // das hierher — höchstens einmal je Takt, und nur wenn sich
                // wirklich etwas geändert hat.
                // Hat eine andere Oberfläche geladen oder entladen, gehören
                // Name, Wellenform und Analyse auch hierher.
                let tstand = state.track_stand();
                if tstand != gesendeter_trackstand {
                    gesendeter_trackstand = tstand;
                    let mut abgerissen = None;
                    for (deck, track) in state.track_infos() {
                        let ereignis = Event::TrackLoaded {
                            id: 0,
                            deck,
                            track,
                        };
                        if let Err(grund) = sende(&mut socket, &ereignis).await {
                            abgerissen = Some(grund);
                            break;
                        }
                    }
                    if let Some(grund) = abgerissen {
                        break grund;
                    }
                }

                if state.mischung_stand() != gesendeter_mischungsstand {
                    // Mischung, Stand und Urheber aus einer Momentaufnahme: Sonst stünde neben der Mischung von jetzt
                    // der Urheber von eben.
                    let (mischung, stand, gestellt_von) =
                        state.mischung_mit_urhebern(gesendeter_mischungsstand);
                    gesendeter_mischungsstand = stand;
                    let ereignis = Event::MischungGeaendert {
                        mischung,
                        gestellt_von,
                    };
                    if let Err(grund) = sende(&mut socket, &ereignis).await {
                        break grund;
                    }
                }
                // Hat jemand — auch diese Verbindung selbst — ein Projekt bei der Engine
                // gesichert, gehört das hierher. Derselbe Weg wie bei Mischung und Tracks darüber:
                // erst der billige Zählerstand, und nur bei echtem Unterschied das Schloss
                // darunter.
                if super::projekte::geschrieben_stand() != gesendeter_projektstand {
                    let (jetzt, neue) =
                        super::projekte::geschrieben_seit(gesendeter_projektstand);
                    gesendeter_projektstand = jetzt;
                    let mut abgerissen = None;
                    for meldung in neue {
                        let ereignis = Event::ProjektGeschrieben {
                            projekt: meldung.name,
                            format: meldung.format.to_string(),
                            revision: meldung.revision,
                            session_id: meldung.sitzung,
                        };
                        if let Err(grund) = sende(&mut socket, &ereignis).await {
                            abgerissen = Some(grund);
                            break;
                        }
                    }
                    if let Some(grund) = abgerissen {
                        break grund;
                    }
                }
                if let Some((stand, ereignis)) = state.startpult.seit(gesendeter_startpultstand) {
                    gesendeter_startpultstand = stand;
                    if let Err(grund) = sende(&mut socket, &ereignis).await {
                        break grund;
                    }
                }

                // Eigene offene Audiobelege im bestehenden Statustakt; im Leerlauf kein Zusatzpoll.
                let abschluesse=if regler_produkt_offen>0 {
                    let griff=state.audio();
                    match griff.as_ref() {
                        Some(audio) if audio.stream_generation()==regler_produkt_stream=>
                            Some((audio.stream_generation(),audio.reglerprodukt_holen_own(session_id))),
                        _=>{regler_produkt_offen=0;regler_produkt_stream=0;None},
                    }
                }else{None};
                if let Some((stream_generation,zeilen))=abschluesse && !zeilen.is_empty() {
                    regler_produkt_offen=regler_produkt_offen.saturating_sub(zeilen.len());
                    if let Err(grund) = sende(&mut socket, &Event::ReglerAbschluesse{sitzung:session_id,stream_generation,zeilen}).await {
                        break grund;
                    }
                }

                // Ein Bild je Takt für alle Verbindungen: Gebaut und serialisiert wird es von der
                // ersten Verbindung des Takts; jede hängt nur ihre eigene Aufnahmestellung an.
                let nummer = super::statusbild::taktnummer(std::time::Instant::now(), STATUS_INTERVALL);
                let bild = state.status_bild.fuer_takt(nummer, || {
                    state.status().and_then(|bericht| serde_json::to_string(&bericht.zu_ereignis()).ok())
                });
                if let Some(bild) = bild {
                    let stand = serde_json::to_string(&super::seq_aufnahme::stand(aufnahme, session_id))
                        .unwrap_or_else(|_| "null".into());
                    let Some(text) = super::statusbild::mit_aufnahme(&bild, &stand) else {
                        warn!("Statusbild ist kein JSON-Objekt");
                        continue;
                    };
                    if let Err(e) = socket.send(Message::Text(text.into())).await {break Verbindungsende::Senden(e.to_string());}
                }
            }
        }
    };

    state.vergleiche.abmelden(session_id);
    state.stimmwahl.abmelden(session_id);
    // Alle Noten aus, bevor die Verbindung geht.
    //
    // Eine gehaltene Taste kann haengen bleiben: Wer den Browser schliesst, waehrend eine Taste gedrueckt ist,
    // hinterliesse sonst einen Ton, den niemand mehr loslassen kann.
    let verloren = noten_loslassen(&state, &noten_adressen, NOTEN_AUS_VERSUCHE).await;
    if verloren > 0 {
        warn!(
            session_id,
            verloren,
            "alle Noten aus: der Befehlsring blieb zu lange voll, gehaltene Noten können hängen bleiben"
        );
    }
    // Ein gehaltener Cue-Knopf wird losgelassen: Reisst die Verbindung, während diese Sitzung Cue hält, springt
    // das Deck zurück und hält an — wie beim Loslassen. Im Steuerpfad, unter derselben Sitzungsnummer.
    let griffe_offen = griffe_loslassen(&state, session_id, NOTEN_AUS_VERSUCHE).await;
    if griffe_offen > 0 {
        warn!(
            session_id,
            griffe_offen,
            "Griffe loslassen: der Befehlsring blieb zu lange voll, ein Griff kann hängen bleiben"
        );
    }
    let cue_offen = cue_loslassen(&state, session_id, NOTEN_AUS_VERSUCHE).await;
    if cue_offen > 0 {
        warn!(
            session_id,
            cue_offen,
            "Cue loslassen: der Befehlsring blieb zu lange voll, ein gehaltenes Deck kann weiterspielen"
        );
    }

    // Nur Messbesitz entziehen; angenommene Audioauftraege/Notenpfad bleiben unangetastet.
    if let Some(audio) = state.audio().as_ref() {
        audio.reglermessung_abbruch_own(session_id);
        audio.reglerprodukt_verbindung_ende(session_id);
    }
    // Der Rückgängig-Stapel dieser Sitzung geht mit ihr; der eines Fensters mit Kennung wartet noch zehn Minuten, ob es
    // wiederkommt.
    let verworfen = verlauf.schliesse();
    info!(session_id, verworfen, grund = %ende, "WebSocket-Verbindung beendet");
}

/// Was ein Befehl am Spiegel der Mischung ändert — die Werte, nicht der Befehl.
#[derive(Clone, Copy)]
enum Spiegel {
    DeckGain(DeckId, f32),
    /// Der Trim des Kanals.
    DeckTrim(DeckId, f32),
    /// Der Effekt-Send des Kanals, 0…1.
    DeckSend(DeckId, f32),
    Eq(DeckId, super::protocol::Bandwahl, f32, bool),
    /// Die beiden Grenzen der EQ-Kennlinie eines Decks.
    EqKennlinie(DeckId, f32, f32),
    /// Die beiden Trennfrequenzen des Isolators eines Decks.
    EqTrennung(DeckId, f32, f32),
    Filter(DeckId, f32, f32),
    /// Welchen Filter der Regler bedient.
    FilterTyp(DeckId, super::protocol::Filterwahl),
    /// Stellung, gewählte Raste und die daraus gebaute Form.
    ///
    /// Die Form trägt Kurvenstrecke, Totzone und Hamster — und aus ihr
    /// entsteht auch das Kurvenbild, das die Mischung meldet.
    Crossfader(f32, super::protocol::Kurvenwahl, dsp::Form),
    Master(f32),
    /// Ein Band des Master-Isolators und die gewählte Kurve.
    MasterEq(super::protocol::Bandwahl, f32, bool),
    /// Stellung, Güte und Art des Master-Filters.
    MasterFilter(f32, f32, super::protocol::Filterwahl),
    /// Die Stufe des Limiters am Ausgang.
    Limiter(u8),
    MasterAusgang(
        crate::audio::master::Mastermodus,
        f32,
        crate::audio::master::Masterqualitaet,
    ),
    TestHz(f32),
    TestGain(f32),
    SeqGain(f32),
    /// Der Pegel einer einzelnen Sequenzer-Stimme als Maske der Stimmen (der Gruppenpegel eines Beatgeräts trifft
    /// mehrere in einem Befehl).
    SeqStimmeGain(Seqadresse, u64, f32),
    /// Ein Band im Kanalzug einer Stimme.
    SeqStimmeEq(
        Seqadresse,
        super::protocol::Stimmwahl,
        super::protocol::Bandwahl,
        f32,
        bool,
    ),
    /// Stellung, Guete und wahlweise die Art des Filters einer Stimme.
    SeqStimmeFilter(
        Seqadresse,
        super::protocol::Stimmwahl,
        f32,
        f32,
        Option<super::protocol::Filterwahl>,
    ),
    /// Der Send einer Stimme in das Effektpaar der Stimmen.
    SeqStimmeSend(Seqadresse, super::protocol::Stimmwahl, f32),
    /// Die Tonhoehe des Clips einer Stimme, in Halbtoenen.
    SeqClipTonhoehe(Seqadresse, super::protocol::Stimmwahl, f32),
    /// Typ, Beats, Fahne und Hoehen des Stimmen-Effektpaars.
    SeqStimmenFx(Seqadresse, super::protocol::EffektWahl, f64, f32, f32),
    Kanaele(u8),
    XfadeSeite(DeckId, super::protocol::XfadeSeite),
    /// Der PFL-Schalter eines Kanals.
    Pfl(DeckId, bool),
    /// Cue/Master im Kopfhörer.
    CueMix(f32),
    /// Der Kopfhörerpegel in Dezibel.
    CuePegel(f32),
    /// Der Booth-Pegel in Dezibel.
    BoothPegel(f32),
    MonoVorschau(bool),
    /// Der Bass beim leisen Hören des Studios.
    Satt(bool),
    /// Welcher Kanal den Sequenzer als Quelle führt.
    SeqZiel(Option<DeckId>),
}

/// Der Zwilling zu [`Spiegel`], und aus demselben Grund gebaut: Ein Wert,
/// der schon vor dem Senden im Zustand steht, bleibt dort auch dann, wenn
/// der Befehl in den vollen Ring fällt. Die Engine antwortet dann
/// `ueberlastet` und meldet trotzdem den neuen Zustand — die Oberfläche
/// zeigt eine Note, die der Sequenzer nie bekommen hat, oder ein Key-Lock,
/// das nicht an ist.
#[derive(Clone, Copy)]
enum Nachtrag {
    /// Alles vergessen, was zum Track auf diesem Deck gehört — und die Deck-Generation
    /// hochzählen.
    TrackVergessen(DeckId),
    /// Key-Lock je Deck.
    Keylock(DeckId, bool),
    /// Eine direkte Tempoentscheidung hebt einen laufenden Sync-Nudge erst
    /// auf, nachdem ihr `DeckPitch` wirklich im Ring liegt.
    SyncKorrekturBeenden(DeckId),
    /// Die Beat-Basis einer Schleife, `None` für eine freie.
    LoopBasis(DeckId, Option<super::protocol::Loopbasis>),
    /// Wer einen Griff hält.
    Griff(crate::audio::GriffOrt, crate::audio::Griff, bool),
    /// Ob der Cue-Knopf das Deck hält: erst gesetzt, wenn Play oder Rücksprung im Ring liegen.
    CueHalten(DeckId, bool),
    Start(DeckId),
    /// Der Hörpegel des Studios steht neu und wird gemerkt, „Satt“ ebenso.
    Hoerpegel,
    Satt,
    /// Alles, was den Spiegel eines Sequenzers stellt.
    ///
    /// Mit Adresse davor, dieselbe Form wie [`crate::commands::AudioBefehl::Seq`]
    /// und aus demselben Grund.
    Seq(Seqadresse, SeqNachtrag),
}

#[derive(Clone, Copy)]
enum SeqNachtrag {
    /// Welchen Musterplatz die Oberfläche gerade bearbeitet.
    Platz(usize),
    /// Ein Glied der Musterkette.
    Kettenglied(usize, u8, u8),
    /// Die Tonhöhe eines einzelnen Schrittes.
    Note(crate::audio::Stimme, usize, u8),
    /// Alle sechzehn Schritte auf eine Tonhöhe.
    NoteAlle(u8),
    /// Die Zwei-Punkt-Rampe eines Musters.
    Automation(crate::audio::Automation),
    /// Die Notenlänge eines Schrittes.
    Gate(usize, u8),
    /// Die Anschlagstärke eines Schrittes.
    Velocity(crate::audio::Stimme, usize, u8),
    Ratchet(crate::audio::Stimme, usize, u8),
    /// Die Choke-Gruppe einer Stimme.
    Choke(crate::audio::Stimme, u8),
    /// Welcher Klang auf einer Spur liegt.
    Klang(crate::audio::Stimme, crate::audio::Klangart),
    /// Klang und sein vollstaendiger sichtbarer Reglersatz.
    KlangSatz(crate::audio::Stimme, crate::audio::Klangart, [f32; 3]),
    /// Dasselbe mit der Kennung des Presets daneben.
    ///
    /// Eine eigene Variante und kein `Option` am `KlangSatz`: Die beiden
    /// Wege sind verschieden gemeint. Ein `KlangSatz` ist Handarbeit und
    /// löscht die Kennung; hier steht eine.
    Preset(
        crate::audio::Stimme,
        &'static str,
        crate::audio::Klangart,
        [f32; 3],
    ),
    /// Ein Regler des gewählten Klangs.
    KlangParam(crate::audio::Stimme, crate::audio::KlangParam, f32),
    /// Die Stimmenzahl, das Tempo und die Kettenlaenge — sie stehen im Spiegel, weil
    /// ein Deck-Sequenzer keine Telemetrie hat.
    Stimmen(u8),
    Bpm(f64),
    KettenLaenge(u8),
}

impl Nachtrag {
    /// Trägt die Änderung ein. Nur zu rufen, wenn der Befehl im Ring
    /// liegt — das ist der ganze Zweck dieses Typs.
    fn wende_an(self, state: &AppState) {
        match self {
            Nachtrag::TrackVergessen(deck) => state.vergiss_track(deck),
            Nachtrag::Keylock(deck, an) => state.setze_keylock(deck, an),
            Nachtrag::SyncKorrekturBeenden(deck) => {
                state.beende_korrektur(deck);
                // Wer am Tempo zieht, will selbst führen: Die Hand löst das Deck vom Stück.
                state.am_stueck.setze(deck, false);
            }
            Nachtrag::LoopBasis(deck, basis) => state.setze_loop_basis(deck, basis),
            Nachtrag::CueHalten(deck, an) => state.setze_cue_haelt(deck, an),
            Nachtrag::Start(deck) => state.setze_cue_haelt(deck, false),
            Nachtrag::Hoerpegel => state.hoerpegel.regler_steht(),
            Nachtrag::Satt => state.hoerpegel.satt_steht(),
            Nachtrag::Griff(ort, griff, an) => state.griffhalter.setze(ort, griff, an),
            // Der Spiegel, den die Adresse nennt, nicht ausnahmslos der globale.
            Nachtrag::Seq(adresse, was) => {
                let spiegel = state.seq(adresse);
                match was {
                    SeqNachtrag::Platz(platz) => spiegel.setze_seq_platz(platz),
                    SeqNachtrag::Kettenglied(index, slot, wdh) => {
                        spiegel.setze_seq_kettenglied(index, slot, wdh);
                    }
                    SeqNachtrag::Note(stimme, schritt, note) => {
                        spiegel.setze_seq_note(stimme, schritt, note);
                    }
                    SeqNachtrag::NoteAlle(note) => spiegel.setze_alle_seq_noten(note),
                    SeqNachtrag::Automation(a) => spiegel.setze_seq_automation(a),
                    SeqNachtrag::Gate(schritt, gate) => {
                        spiegel.setze_seq_gate(schritt, gate);
                    }
                    SeqNachtrag::Velocity(stimme, schritt, wert) => {
                        spiegel.setze_seq_velocity(stimme, schritt, wert);
                    }
                    SeqNachtrag::Ratchet(stimme, schritt, anzahl) => {
                        spiegel.setze_seq_ratchet(stimme, schritt, anzahl);
                    }
                    SeqNachtrag::Choke(stimme, gruppe) => spiegel.setze_seq_choke(stimme, gruppe),
                    SeqNachtrag::Klang(stimme, art) => spiegel.setze_seq_klang(stimme, art),
                    SeqNachtrag::KlangSatz(stimme, art, werte) => {
                        spiegel.setze_seq_klangsatz(stimme, art, werte);
                    }
                    SeqNachtrag::Preset(stimme, preset, art, werte) => {
                        spiegel.setze_seq_preset(stimme, preset, art, werte);
                    }
                    SeqNachtrag::KlangParam(stimme, param, wert) => {
                        spiegel.setze_seq_klang_param(stimme, param, wert);
                    }
                    SeqNachtrag::Stimmen(anzahl) => spiegel.setze_seq_stimmen(anzahl),
                    SeqNachtrag::Bpm(bpm) => spiegel.setze_seq_bpm(bpm),
                    SeqNachtrag::KettenLaenge(laenge) => spiegel.setze_seq_ketten_laenge(laenge),
                }
            }
        }
    }
}

impl Spiegel {
    fn adresse(&self) -> Seqadresse {
        match self {
            Self::SeqStimmeGain(adresse, ..) => *adresse,
            Self::SeqStimmeEq(adresse, ..) => *adresse,
            Self::SeqStimmeFilter(adresse, ..) => *adresse,
            Self::SeqStimmeSend(adresse, ..) => *adresse,
            Self::SeqClipTonhoehe(adresse, ..) => *adresse,
            Self::SeqStimmenFx(adresse, ..) => *adresse,
            _ => Seqadresse::Global,
        }
    }

    /// Welche Änderung dieser Befehl bedeutet — `None`, wenn er die Mischung
    /// nicht berührt.
    fn aus(befehl: &Command) -> Option<Self> {
        Some(match *befehl {
            Command::SetDeckGain { deck, gain_db, .. } => Spiegel::DeckGain(deck, gain_db),
            Command::SetDeckTrim { deck, gain_db, .. } => Spiegel::DeckTrim(deck, gain_db),
            Command::SetDeckSend { deck, wert, .. } => Spiegel::DeckSend(deck, wert),
            Command::SetEq {
                deck,
                band,
                wert,
                isolator,
                ..
            } => Spiegel::Eq(deck, band, wert, isolator),
            Command::SetEqKennlinie {
                deck,
                boost_db,
                cut_db,
                ..
            } => Spiegel::EqKennlinie(deck, boost_db, cut_db),
            Command::SetEqTrennung {
                deck,
                tief_hz,
                hoch_hz,
                ..
            } => Spiegel::EqTrennung(deck, tief_hz, hoch_hz),
            Command::SetFilter {
                deck,
                stellung,
                guete,
                ..
            } => Spiegel::Filter(deck, stellung, guete),
            Command::SetFilterTyp { deck, typ, .. } => Spiegel::FilterTyp(deck, typ),
            Command::SetCrossfader {
                position,
                kurve,
                kurve_wert,
                cut_in,
                hamster,
                ..
            } => Spiegel::Crossfader(
                position,
                kurve,
                super::protocol::xfade_form(kurve, kurve_wert, cut_in, hamster),
            ),
            Command::SetMasterGain { gain_db, .. } => Spiegel::Master(gain_db),
            Command::SetMasterEq {
                band,
                wert,
                isolator,
                ..
            } => Spiegel::MasterEq(band, wert, isolator),
            Command::SetMasterFilter {
                stellung,
                guete,
                typ,
                ..
            } => Spiegel::MasterFilter(stellung, guete, typ),
            Command::SetLimiter { stufe, .. } => Spiegel::Limiter(stufe),
            Command::SetMasterAusgang {
                modus,
                drive_db,
                qualitaet,
                ..
            } => Spiegel::MasterAusgang(modus, drive_db, qualitaet),
            Command::SetKanaele { anzahl, .. } => Spiegel::Kanaele(anzahl),
            Command::SetXfadeSeite { deck, seite, .. } => Spiegel::XfadeSeite(deck, seite),
            Command::SetPfl { deck, an, .. } => Spiegel::Pfl(deck, an),
            Command::SetCueMix { wert, .. } => Spiegel::CueMix(wert),
            Command::SetCuePegel { gain_db, .. } => Spiegel::CuePegel(gain_db),
            Command::SetBoothPegel { gain_db, .. } => Spiegel::BoothPegel(gain_db),
            Command::SetMonoVorschau { an, .. } => Spiegel::MonoVorschau(an),
            Command::SetSatt { an, .. } => Spiegel::Satt(an),
            Command::SetFreq { hz, .. } => Spiegel::TestHz(hz),
            Command::SetGain { gain_db, .. } => Spiegel::TestGain(gain_db),
            // ── Sequenzer: Nur der globale
            //
            // Diese Werte liegen in `Mischung`, und die gibt es einmal.
            //
            // `None` heisst hier nicht „verloren".
            Command::SeqGain {
                gain_db,
                seq_deck: None,
                ..
            } => Spiegel::SeqGain(gain_db),
            Command::SeqStimmeGain {
                stimme,
                gain_db,
                seq_deck,
                ref stimmen,
                ..
            } => Spiegel::SeqStimmeGain(
                adresse(seq_deck),
                stimmen_maske(stimme, stimmen.as_deref()).unwrap_or_else(|| {
                    1u64.checked_shl(crate::audio::Stimme::from(stimme).index() as u32)
                        .unwrap_or(0)
                }),
                gain_db,
            ),
            Command::SeqVoiceEq {
                stimme,
                band,
                wert,
                isolator,
                seq_deck,
                ..
            } => Spiegel::SeqStimmeEq(adresse(seq_deck), stimme, band, wert, isolator),
            Command::SeqVoiceFilter {
                stimme,
                stellung,
                guete,
                typ,
                seq_deck,
                ..
            } => Spiegel::SeqStimmeFilter(adresse(seq_deck), stimme, stellung, guete, typ),
            Command::SeqVoiceSend {
                stimme,
                send,
                seq_deck,
                ..
            } => Spiegel::SeqStimmeSend(adresse(seq_deck), stimme, send),
            Command::SeqClipTonhoehe {
                stimme,
                halbtoene,
                seq_deck,
                ..
            } => Spiegel::SeqClipTonhoehe(adresse(seq_deck), stimme, halbtoene),
            Command::SeqFx {
                typ,
                beats,
                laenge,
                daempfung,
                seq_deck,
                ..
            } => Spiegel::SeqStimmenFx(adresse(seq_deck), typ, beats, laenge, daempfung),
            // `seqZiel` traegt kein `seqDeck` — der Ausgabekanal ist immer der des globalen.
            Command::SeqZiel { deck, .. } => Spiegel::SeqZiel(deck),
            _ => return None,
        })
    }

    /// Trägt die Änderung ein.
    fn wende_an(self, m: &mut Mischung) {
        match self {
            Spiegel::DeckGain(d, db) => m.deck_gain_db[d.index()] = db,
            Spiegel::DeckTrim(d, db) => m.deck_trim_db[d.index()] = db,
            Spiegel::DeckSend(d, w) => m.deck_send[d.index()] = w,
            Spiegel::Kanaele(n) => {
                m.aktive_kanaele = n;
                // Und die Sequenzer-Zuweisung, wenn ihr Kanal wegfaellt. Der Callback loest sie
                // von sich aus - hier steht der Spiegel, den die Oberflaeche liest.
                if m.seq_ziel.is_some_and(|z| z >= n) {
                    m.seq_ziel = None;
                }
            }
            Spiegel::XfadeSeite(d, s) => m.xfade_seite[d.index()] = s,
            Spiegel::Pfl(d, an) => m.pfl[d.index()] = an,
            Spiegel::CueMix(w) => m.cue_mix = w,
            Spiegel::CuePegel(db) => m.cue_pegel_db = db,
            Spiegel::BoothPegel(db) => m.booth_pegel_db = db,
            Spiegel::Eq(d, band, wert, iso) => {
                m.eq[d.index()][band as usize] = wert;
                m.isolator[d.index()] = iso;
            }
            Spiegel::EqKennlinie(d, boost, cut) => {
                m.boost_db[d.index()] = boost;
                m.cut_db[d.index()] = cut;
            }
            Spiegel::EqTrennung(d, tief, hoch) => {
                m.eq_trennung[d.index()] = [tief, hoch];
            }
            Spiegel::Filter(d, stellung, guete) => {
                m.filter[d.index()] = stellung;
                m.guete[d.index()] = guete;
            }
            Spiegel::FilterTyp(d, typ) => m.filter_typ[d.index()] = typ,
            Spiegel::Crossfader(position, kurve, form) => {
                m.crossfader = position;
                m.kurve = kurve;
                m.kurve_wert = form.wert;
                m.cut_in = form.cut_in;
                m.hamster = form.hamster;
                // Das Bild kommt aus derselben Funktion wie der Ton. Es hängt nur an der Form,
                // nicht an der Stellung — die Marke zeichnet die Oberfläche aus `crossfader`.
                m.kurve_bild = dsp::bild(form);
            }
            Spiegel::Master(db) => m.master_gain_db = db,
            Spiegel::MasterEq(band, wert, iso) => {
                m.master_eq[band as usize] = wert;
                m.master_isolator = iso;
            }
            Spiegel::MasterFilter(stellung, guete, typ) => {
                m.master_filter = stellung;
                m.master_guete = guete;
                m.master_filter_typ = typ;
            }
            Spiegel::Limiter(stufe) => m.limiter = stufe,
            Spiegel::MasterAusgang(modus, drive_db, qualitaet) => {
                m.master_modus = modus;
                m.master_drive_db = drive_db;
                m.master_qualitaet = qualitaet;
            }
            Spiegel::TestHz(hz) => m.test_hz = hz,
            Spiegel::TestGain(db) => m.test_gain_db = db,
            Spiegel::MonoVorschau(an) => m.mono_vorschau = an,
            Spiegel::Satt(an) => m.satt = an,
            Spiegel::SeqGain(db) => m.seq_gain_db = db,
            // Der Index, nicht das Kürzel: dieselbe Zählung wie bei `aktive_kanaele`, und
            // dieselbe, mit der die Oberfläche ihre Kanäle aufbaut.
            Spiegel::SeqZiel(d) => m.seq_ziel = d.map(|x| x.index() as u8),
            Spiegel::SeqStimmeGain(_, mut stimmen, db) => {
                // `Stimme::index()` ist die eine Reihenfolge — dieselbe wie im Muster. Eine zweite
                // hier hingeschriebene wäre die zweite Wahrheit.
                while stimmen != 0 {
                    let i = stimmen.trailing_zeros() as usize;
                    stimmen &= stimmen - 1;
                    if let Some(platz) = m.seq_stimme_gain_db.get_mut(i) {
                        *platz = db;
                    }
                }
            }
            Spiegel::SeqStimmeEq(_, stimme, band, wert, iso) => {
                let i = crate::audio::Stimme::from(stimme).index();
                m.seq_stimme_eq[i][band as usize] = wert;
                m.seq_stimme_isolator[i] = iso;
            }
            Spiegel::SeqStimmeFilter(_, stimme, stellung, guete, typ) => {
                let i = crate::audio::Stimme::from(stimme).index();
                m.seq_stimme_filter[i] = stellung;
                m.seq_stimme_guete[i] = guete;
                // Fehlt die Art im Befehl, bleibt sie, wie sie ist.
                if let Some(t) = typ {
                    m.seq_stimme_filter_typ[i] = t;
                }
            }
            Spiegel::SeqStimmeSend(_, stimme, send) => {
                m.seq_stimme_send[crate::audio::Stimme::from(stimme).index()] = send;
            }
            Spiegel::SeqClipTonhoehe(_, stimme, halbtoene) => {
                m.seq_clip_tonhoehe[crate::audio::Stimme::from(stimme).index()] = halbtoene;
            }
            Spiegel::SeqStimmenFx(_, typ, beats, laenge, daempfung) => {
                m.seq_fx_typ = typ;
                m.seq_fx_beats = beats;
                m.seq_fx_laenge = laenge;
                m.seq_fx_daempfung = daempfung;
            }
        }
    }
}

/// Additiver Messumschlag: gleiche Validierung, Spiegel- und Sendestrecke wie unbeobachtet.
/// Die Sitzung kommt ausschliesslich vom bestehenden WS-Dispatcher.
fn beantworte_reglermessung(state: &AppState, befehl: Command, sitzung: u32) -> Event {
    let id = befehl.id();
    match befehl {
        Command::ReglerVerfolgt {
            stream_generation,
            regler,
            ..
        } => {
            let erlaubt = matches!(
                &*regler,
                Command::SetDeckGain { .. }
                    | Command::SetDeckTrim { .. }
                    | Command::SetDeckSend { .. }
                    | Command::SetEq { .. }
                    | Command::SetFilter { .. }
                    | Command::SetMasterFilter { .. }
                    | Command::SetCrossfader { .. }
                    | Command::SetMasterGain { .. }
                    | Command::SetMasterEq { .. }
                    | Command::SetCueMix { .. }
                    | Command::SetCuePegel { .. }
                    | Command::SetBoothPegel { .. }
                    | Command::SetMicGain { .. }
                    | Command::SetPitch { .. }
                    | Command::SetKeylock { .. }
                    | Command::SetXfadeSeite { .. }
                    | Command::SetEffekt { .. }
                    | Command::SetKanalEffekt { .. }
                    | Command::SeqAutomation { .. }
            );
            if sitzung == 0 || stream_generation == 0 || regler.id() != id || !erlaubt {
                return Event::ReglerAntwort {id,sitzung,stream_generation,angenommen:false,quittung:None,
                    code:Some(ErrorCode::BadRequest),message:Some("Reglerauftrag braucht eigene ID, Stream und einen unterstützten einzelnen Regler".into())};
            }
            let mut quittung = None;
            let antwort = beantworte_mit_reglerbeleg(
                state,
                *regler,
                Some((sitzung, id, stream_generation, true)),
                &mut quittung,
            );
            match antwort {
                Event::Ok { .. } if quittung.is_some() => Event::ReglerAntwort {
                    id,
                    sitzung,
                    stream_generation,
                    angenommen: true,
                    quittung,
                    code: None,
                    message: None,
                },
                Event::Error { code, message, .. } => Event::ReglerAntwort {
                    id,
                    sitzung,
                    stream_generation,
                    angenommen: false,
                    quittung,
                    code: Some(code),
                    message: Some(message),
                },
                _ => Event::ReglerAntwort {
                    id,
                    sitzung,
                    stream_generation,
                    angenommen: false,
                    quittung,
                    code: Some(ErrorCode::Verworfen),
                    message: Some("Individueller Audiobeleg fehlt".into()),
                },
            }
        }
        Command::ReglerGemessen {
            stream_generation,
            regler,
            ..
        } => {
            let erlaubt = matches!(
                &*regler,
                Command::SetDeckGain { .. }
                    | Command::SetDeckTrim { .. }
                    | Command::SetDeckSend { .. }
                    | Command::SetEq { .. }
                    | Command::SetCrossfader { .. }
                    | Command::SetMasterGain { .. }
                    | Command::SetMasterEq { .. }
                    | Command::SetCueMix { .. }
                    | Command::SetCuePegel { .. }
                    | Command::SetBoothPegel { .. }
                    | Command::SetMicGain { .. }
                    | Command::SetFilter { .. }
                    | Command::SetMasterFilter { .. }
            );
            if sitzung == 0 || stream_generation == 0 || regler.id() != id || !erlaubt {
                return Event::ReglerAntwort { id, sitzung, stream_generation,
                    angenommen: false, quittung: None, code: Some(ErrorCode::BadRequest),
                    message: Some("Messumschlag braucht dieselbe eigene ID, den Stream und einen normalen absoluten Regler".into()) };
            }
            let mut quittung = None;
            let antwort = beantworte_mit_reglerbeleg(
                state,
                *regler,
                Some((sitzung, id, stream_generation, false)),
                &mut quittung,
            );
            match antwort {
                Event::Ok { .. } => Event::ReglerAntwort {
                    id,
                    sitzung,
                    stream_generation,
                    angenommen: true,
                    quittung,
                    code: None,
                    message: None,
                },
                Event::Error { code, message, .. } => Event::ReglerAntwort {
                    id,
                    sitzung,
                    stream_generation,
                    angenommen: false,
                    quittung,
                    code: Some(code),
                    message: Some(message),
                },
                _ => Event::ReglerAntwort {
                    id,
                    sitzung,
                    stream_generation,
                    angenommen: false,
                    quittung,
                    code: Some(ErrorCode::BadRequest),
                    message: Some("Kein normaler Reglerabschluss".into()),
                },
            }
        }
        Command::ReglerMessungStart {
            stream_generation, ..
        }
        | Command::ReglerMessungEnde {
            stream_generation, ..
        }
        | Command::ReglerMessungHolen {
            stream_generation, ..
        } => {
            let audio_guard = state.audio();
            let Some(audio) = audio_guard.as_ref() else {
                return fehler(id, ErrorCode::KeinAudio, "Audiostream nicht aktiv".into());
            };
            if sitzung == 0 || stream_generation != audio.stream_generation() {
                return fehler(
                    id,
                    ErrorCode::Verworfen,
                    "Reglermessung gehoert nicht zum aktuellen Stream".into(),
                );
            }
            match befehl {
                Command::ReglerMessungStart { .. } => {
                    if audio.reglermessung_start_own(sitzung) {
                        Event::Ok { id }
                    } else {
                        fehler(
                            id,
                            ErrorCode::Verworfen,
                            "Reglermessfenster bereits benutzt oder Kanal nicht geordnet".into(),
                        )
                    }
                }
                Command::ReglerMessungEnde { .. } => {
                    if audio.reglermessung_ende_own(sitzung) {
                        Event::Ok { id }
                    } else {
                        fehler(
                            id,
                            ErrorCode::Verworfen,
                            "Kein eigenes Reglermessfenster".into(),
                        )
                    }
                }
                Command::ReglerMessungHolen { .. } => match audio.reglerbericht_own(sitzung) {
                    Some(bericht) => Event::ReglerMessung {
                        id,
                        sitzung,
                        stream_generation,
                        bericht,
                    },
                    None => fehler(
                        id,
                        ErrorCode::Verworfen,
                        "Kein eigenes Reglermessfenster".into(),
                    ),
                },
                _ => unreachable!(),
            }
        }
        _ => fehler(id, ErrorCode::BadRequest, "Kein Messauftrag".into()),
    }
}

/// Beantwortet einen gewöhnlichen Befehl dieser Verbindung — und schneidet eine
/// gespielte Note mit, solange die freie Aufnahme läuft.
///
/// `aufnahme` ist der Zustand der Verbindung: `None` heisst aus, `Some(raster)`
/// heisst an. Läuft sie, wird eine gespielte Note zusätzlich zum Klingen in das
/// Muster geschrieben.
fn beantworte_mit_aufnahme(
    state: &AppState,
    aufnahme: Option<super::seq_aufnahme::Raster>,
    befehl: Command,
) -> Event {
    let mitschnitt = match (aufnahme, &befehl) {
        (
            Some(raster),
            Command::SeqNoteAn {
                id,
                stimme,
                note,
                velocity,
                seq_deck,
                ..
            },
        ) => {
            if let Some(text) = super::seq_aufnahme::absage(*note) {
                return fehler(*id, ErrorCode::BadRequest, text);
            }
            Some((
                raster,
                adresse(*seq_deck),
                crate::audio::Stimme::from(*stimme),
                *note,
                *velocity,
            ))
        }
        _ => None,
    };
    let antwort = beantworte(state, befehl);
    if !matches!(antwort, Event::Error { .. })
        && let Some((raster, wohin, stimme, note, velocity)) = mitschnitt
    {
        super::seq_aufnahme::nimm_auf(state, wohin, raster, stimme, note, velocity);
    }
    antwort
}

fn beantworte(state: &AppState, befehl: Command) -> Event {
    beantworte_mit_reglerbeleg(state, befehl, None, &mut None)
}

/// Die Abtastrate des Tracks, auf den sich ein Befehl bezieht, der Sekunden in Frames der Datei umrechnet.
///
/// Aus dem angenommenen Load, nicht aus dem Callback. `trackLoaded` bestätigt, dass der Load im Ring liegt; die
/// Telemetrie, aus der der Statusbericht `trackRate` liest, läuft ihm um bis zu eine Callback-Periode nach.
#[allow(clippy::type_complexity)]
fn cue_entscheiden(
    state: &AppState,
    deck: DeckId,
    gedrueckt: bool,
) -> Result<Option<(AudioBefehl, bool, Option<(DeckId, u64, u32)>)>, (ErrorCode, String)> {
    if !gedrueckt && !state.cue_haelt(deck) {
        return Ok(None);
    }
    let Some(bericht) = state.status() else {
        return Err((ErrorCode::KeinAudio, "Audio-Ausgabe läuft nicht".into()));
    };
    let d = &bericht.decks[deck.index()];
    if !d.hat_track {
        return Err((
            ErrorCode::BadRequest,
            "kein Track im Deck — kein Cue-Punkt".into(),
        ));
    }
    let (rate, quelle) = befehlsrate(state, deck, d.track_rate);
    if rate == 0 {
        return Err((ErrorCode::BadRequest, "kein Track im Deck".into()));
    }
    let rate = f64::from(rate);
    // Liegt ein angenommener Load noch im Ring, meldet der Bericht den alten Track: Seine Position ist keine Stelle im
    // neuen. Der Rücksprung an einen Punkt überholt als priorisierter Halt den normalen Ring — er darf darum nie auf
    // eine Ladung treffen, die der Callback noch nicht hat.
    let unterwegs = bericht_zum_angenommenen_load(state, deck, d).err();
    let cue_frame = (state.cue_punkt(deck).unwrap_or(0.0) * rate).round() as u64;
    let zurueck = if cue_frame == 0 {
        AudioBefehl::DeckStop(deck)
    } else {
        AudioBefehl::DeckStopBei(deck, cue_frame)
    };
    if !gedrueckt {
        return Ok(Some((zurueck, false, quelle)));
    }
    let (wunsch, angefordert) = state.deck_laeuft_ziel_mit_nummer(deck);
    let angewendet = {
        let griff = state.audio();
        griff.as_ref().map_or(0, |h| {
            h.telemetrie().decks[deck.index()]
                .transport_angewendet
                .load(std::sync::atomic::Ordering::Acquire)
        })
    };
    if super::state::laeuft_aus_transport(wunsch, angefordert, angewendet, d.laeuft) {
        if cue_frame != 0
            && let Some(satz) = unterwegs
        {
            return Err((ErrorCode::Verworfen, satz));
        }
        return Ok(Some((zurueck, false, quelle)));
    }
    let position_frame = (d.position_s * rate).round() as u64;
    if position_frame == cue_frame {
        // Steht auf dem Cue-Punkt: spielen, solange gehalten wird (Cue Point Sampler).
        return Ok(Some((AudioBefehl::DeckPlay(deck), true, quelle)));
    }
    // Steht woanders: Die Stelle wird der Cue-Punkt. Kein Befehl für den Callback.
    if let Some(satz) = unterwegs {
        return Err((ErrorCode::Verworfen, satz));
    }
    state.setze_cue_punkt(deck, Some(d.position_s));
    Ok(None)
}

fn befehlsrate(
    state: &AppState,
    deck: DeckId,
    callback_rate: u32,
) -> (u32, Option<(DeckId, u64, u32)>) {
    #[cfg(test)]
    if crate::ressourcen::mutanten::aktiv("lade_rate_callback") {
        return (callback_rate, None);
    }
    match state
        .track_info(deck)
        .filter(|t| t.frames > 0 && t.abtastrate > 0)
    {
        Some(track) => (
            track.abtastrate,
            Some((deck, track.generation, track.abtastrate)),
        ),
        None => (callback_rate, None),
    }
}

/// Beschreibt der Callback-Bericht eines Decks schon den Track, den `trackLoaded` angenommen hat? Gefragt von Befehlen,
/// die nicht nur eine Rate brauchen, sondern Zustand des Callbacks wie `setBeatloop`: Position, Tempo und Rate kommen
/// aus dem Bericht.
fn bericht_zum_angenommenen_load(
    state: &AppState,
    deck: DeckId,
    bericht: &super::protocol::DeckStatus,
) -> Result<Option<(DeckId, u64, u32)>, String> {
    #[cfg(test)]
    if crate::ressourcen::mutanten::aktiv("lade_beatloop_callback") {
        return Ok(None);
    }
    let Some(track) = state
        .track_info(deck)
        .filter(|t| t.frames > 0 && t.abtastrate > 0)
    else {
        return Ok(None);
    };
    // `dauerS` ist `frames / trackRate` aus denselben zwei Zahlen des Callbacks: zurück in Frames gerechnet, damit
    // kein Gleitkommavergleich auf Sekunden entscheidet.
    let frames_im_bericht = (bericht.dauer_s * f64::from(bericht.track_rate)).round() as u64;
    let selbe_quelle = bericht.track_rate == track.abtastrate
        && frames_im_bericht == track.frames
        && bericht
            .stream
            .lade_generation
            .is_none_or(|generation| generation == track.generation);
    if selbe_quelle {
        Ok(Some((deck, track.generation, track.abtastrate)))
    } else {
        Err(
            "Der neue Track ist im Deck noch nicht angekommen — bitte gleich noch einmal."
                .to_string(),
        )
    }
}

/// Der eine Eingang jedes Befehls an den Audio-Pfad — und die Stelle, an der steht, wer ein Deck gestellt hat:
/// Nimmt die Engine Play, Pause, einen Sprung, eine Schleife oder einen Hotcue an, merkt der Steuerpfad den
/// Handelnden dieser Task. Erst nach der Annahme, wie beim Spiegel; ein abgewiesener Befehl hat nichts gestellt.
fn beantworte_mit_reglerbeleg(
    state: &AppState,
    befehl: Command,
    regler_own: Option<(u32, u32, u64, bool)>,
    regler_beleg: &mut Option<crate::audio::ReglerQuittung>,
) -> Event {
    let stellung = super::urheber::Stellart::aus_befehl(&befehl);
    let antwort = beantworte_kern(state, befehl, regler_own, regler_beleg);
    if let Some((deck, arten)) = stellung
        && !matches!(antwort, Event::Error { .. })
    {
        for art in arten {
            state.merke_gestellt(deck, *art);
        }
    }
    antwort
}

/// Die Stimmen eines Befehls mit `stimmen` als Maske (Bit `i` = Stimme `i`), `None`, wenn er nur die eine Stimme
/// trifft. Steuerpfad.
fn stimmen_maske(
    stimme: super::protocol::Stimmwahl,
    stimmen: Option<&[super::protocol::Stimmwahl]>,
) -> Option<u64> {
    let bit = |wahl: super::protocol::Stimmwahl| {
        1u64.checked_shl(crate::audio::Stimme::from(wahl).index() as u32)
            .unwrap_or(0)
    };
    let eine = bit(stimme);
    let maske = stimmen
        .unwrap_or_default()
        .iter()
        .fold(eine, |m, wahl| m | bit(*wahl));
    (maske != eine).then_some(maske)
}

/// Die Pegel der Mixerseite eines Sequenzers: die Spitzen aus der Telemetrie, auf vier Stellen gerundet. Die
/// Abfrage hält die Messung im Callback am Leben; sie stellt nichts.
fn seq_pegel(state: &AppState, id: u32, seq_deck: Option<DeckId>) -> Event {
    let griff = state.audio();
    let Some(audio) = griff.as_ref() else {
        return fehler(
            id,
            ErrorCode::KeinAudio,
            "Keine Audio-Ausgabe, darum keine Pegel".into(),
        );
    };
    let adresse = adresse(seq_deck);
    let Some(quelle) = audio.telemetrie().seq_pegel.get(adresse.index()) else {
        return fehler(
            id,
            ErrorCode::BadRequest,
            "Diesen Sequenzer gibt es nicht".into(),
        );
    };
    let (stimmen, wege, gekuerzt) = quelle.abfragen();
    let rund = |w: f32| {
        if w.is_finite() {
            (w * 1.0e4).round() / 1.0e4
        } else {
            0.0
        }
    };
    let zahl = usize::from(state.seq(adresse).seq_stimmen()).min(stimmen.len());
    let [raum, delay, glanz, summe, duck, weich] = wege.map(rund);
    Event::SeqPegel {
        id,
        seq_deck,
        stimmen: stimmen.iter().take(zahl).map(|w| rund(*w)).collect(),
        raum,
        delay,
        glanz,
        summe,
        duck,
        weich,
        master: rund(audio.telemetrie().master_spitze()),
        gekuerzt: (0..64u8).filter(|i| gekuerzt >> i & 1 == 1).collect(),
    }
}

fn geraete_namen() -> String {
    crate::audio::geraete::GeraeteArt::ALLE
        .iter()
        .map(|a| a.def().anzeigename)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Der Satz eines Werkspresets für die genannten Rollen, so wie ihn der Folger nach der Tat `geraetPreset` schickte:
/// Werte und Pegel aus dem Katalog (dieselben Funktionen wie die Tat), die Saat der geladenen Stimme. `Ok(None)`: Keine
/// Rolle ist an dieser Adresse mit ihrer Gerätestimme geladen — dann gibt es nichts vorweg zu hören, und die Tat lädt
/// nach. Steuerpfad.
fn preset_live_satz(
    state: &AppState,
    art: &str,
    preset: &str,
    rollen: &std::collections::BTreeMap<String, super::protocol::Stimmwahl>,
    wohin: Seqadresse,
) -> Result<Option<crate::audio::geraete::GeraeteSatz>, String> {
    use crate::audio::geraete;
    let Some(art) = geraete::art_von_name(art) else {
        return Err(format!("Die Geräteart „{art}“ gibt es nicht"));
    };
    let Some(p) = geraete::preset(art, preset) else {
        return Err(format!(
            "Das Preset „{preset}“ gehört nicht zu {}",
            art.def().anzeigename
        ));
    };
    let geladen = state.geraete_folger.geladen(wohin.index());
    let mut satz = geraete::GeraeteSatz::neu();
    for (rolle, wahl) in rollen {
        let Some(def) = art.def().rolle(rolle) else {
            return Err(format!(
                "{} hat keine Rolle „{rolle}“",
                art.def().anzeigename
            ));
        };
        let stimme = crate::audio::Stimme::from(*wahl);
        let Some(da) = geladen
            .iter()
            .find(|k| k.eintrag.stimme == stimme && k.eintrag.art == def.stimme)
        else {
            continue;
        };
        let mut werte = [0.0f32; geraete::GERAET_PARAM_MAX];
        for (w, param) in werte.iter_mut().zip(geraete::tafel(def.stimme)) {
            *w = crate::projekt::geraete::presetwert(p, def.rolle, param) as f32;
        }
        let eintrag = geraete::GeraeteEintrag {
            stimme,
            art: def.stimme,
            werte,
            pegel_db: Some(crate::projekt::geraete::presetpegel(p, def.rolle) as f32),
            saat: da.eintrag.saat,
        };
        if !satz.anhaengen(eintrag) {
            break;
        }
    }
    Ok((satz.n > 0).then_some(satz))
}

fn beantworte_kern(
    state: &AppState,
    befehl: Command,
    regler_own: Option<(u32, u32, u64, bool)>,
    regler_beleg: &mut Option<crate::audio::ReglerQuittung>,
) -> Event {
    let id = befehl.id();
    // Vor dem `match`, weil der Befehl darin verbraucht wird. Eingetragen
    // wird erst nach dem Absenden.
    let spiegel = Spiegel::aus(&befehl);
    // Und dasselbe fuer alles, was nicht in der Mischung steht.
    let mut nachtrag: Option<Nachtrag> = None;
    // Freie Sekundenloop, Seek, Beat-Jump und Hotcue-Sprung: Rate und Quelle stammen vom
    // angenommenen Load, nicht vom erst im Callback publizierten Bericht.
    let mut rate_quelle: Option<(DeckId, u64, u32)> = None;

    // Ping braucht keinen Audio-Pfad und wird deshalb zuerst erledigt.
    if let Command::Ping { .. } = befehl {
        return Event::Pong {
            id,
            uptime_ms: state.uptime_ms(),
        };
    }

    // Werte prüfen, bevor sie in den Echtzeitpfad gehen. Dort wird zwar
    // ohnehin begrenzt, aber ein stiller Klemmvorgang wäre für die Bedienung
    // verwirrend — besser eine klare Absage.
    let audiobefehl = match befehl {
        Command::KontextLesen { .. } => return super::kontext::lesen(state, id),
        Command::SeqPegel { seq_deck, .. } => return seq_pegel(state, id, seq_deck),
        Command::SeqKreis {
            seq_deck,
            von_tick,
            bis_tick,
            ..
        } => {
            let adresse = ereignisadresse(seq_deck);
            return super::seq_kreis::setze(state, id, adresse, von_tick, bis_tick);
        }
        Command::SeqStimmeWaehlen {
            stimme, seq_deck, ..
        } => {
            let stimme: crate::audio::Stimme = stimme.into();
            klangbank::fasse_an(adresse(seq_deck).index(), stimme.index());
            return match state.stimmwahl.waehle(
                ereignisadresse(seq_deck),
                stimme.index() as u8,
                super::urheber::jetzt(),
            ) {
                Ok(wahl) => Event::SeqStimmeGewaehlt { id, wahl },
                Err(satz) => fehler(id, ErrorCode::BadRequest, satz),
            };
        }
        Command::SeqStimmeGezeigt { .. } => {
            return fehler(
                id,
                ErrorCode::BadRequest,
                "Die Anzeige braucht die echte WebSocket-Sitzung".into(),
            );
        }
        Command::VergleichLesen { .. } => {
            return Event::VergleichSitzungen {
                id,
                sitzungen: state.vergleiche.lesen(),
            };
        }
        Command::VergleichSetzen {
            sitzung,
            deck,
            vergleich,
            erwartet,
            ..
        } => {
            return match state.vergleiche.setzen(
                sitzung,
                deck,
                vergleich,
                erwartet,
                state.aktive_kanaele(),
            ) {
                Ok(a) => Event::VergleichAnnahme {
                    id,
                    sitzung,
                    auftrag: a.nr,
                    angenommen: true,
                    angewendet: false,
                },
                Err(satz) => fehler(id, ErrorCode::BadRequest, satz),
            };
        }
        Command::VergleichMelden { .. } => {
            return fehler(
                id,
                ErrorCode::BadRequest,
                "Vergleichsmeldung braucht die echte WebSocket-Sitzung".into(),
            );
        }
        Command::ReglerVerfolgt { .. }
        | Command::ReglerGemessen { .. }
        | Command::ReglerMessungStart { .. }
        | Command::ReglerMessungEnde { .. }
        | Command::ReglerMessungHolen { .. } => {
            return fehler(
                id,
                ErrorCode::BadRequest,
                "Reglermessung braucht die echte WebSocket-Sitzung".into(),
            );
        }
        // Wird oben abgefangen; hier nur der Vollständigkeit halber.
        Command::Ping { .. } => return Event::Ok { id },

        // Der Insert-Slot eines Kanals.
        //
        // Geklemmt wird hier, wie bei jedem Wert, der in den Echtzeitpfad geht: Der
        // Bericht soll dieselbe Zahl zeigen, die klingt.
        Command::SetKanalEffekt {
            deck,
            typ,
            umgangen,
            anteil,
            beats,
            laenge,
            daempfung,
            ..
        } => {
            if usize::from(deck.index() as u8) >= state.mischung().aktive_kanaele as usize {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Kanal {} laeuft gerade nicht", deck.index() + 1),
                );
            }
            // Das Tempo kommt vom Kanal, nicht vom Client. Der Master-Slot laesst sich
            // seines schicken, weil die Summe kein eigenes hat; ein Insert im Kanalzug haengt
            // an genau einem Deck.
            let (bezug, bpm) = state.echo_zeitbasis(deck);
            let e = crate::server::protocol::KanalEffektBericht {
                typ,
                umgangen,
                anteil: anteil.clamp(0.0, 1.0),
                beats: beats.clamp(0.0, 8.0),
                bpm: bpm.clamp(20.0, 300.0),
                bpm_bezug: bezug,
                laenge: laenge.clamp(0.0, 20.0),
                daempfung: daempfung.clamp(0.0, 1.0),
            };
            // Erst senden, dann spiegeln.
            let griff = state.audio();
            let Some(audio) = griff.as_ref() else {
                return fehler(
                    id,
                    ErrorCode::KeinAudio,
                    state
                        .audio_fehler
                        .clone()
                        .unwrap_or_else(|| "Audio-Ausgabe läuft nicht".to_string()),
                );
            };
            if let Some((_, _, stream, _)) = regler_own
                && audio.stream_generation() != stream
            {
                return fehler(
                    id,
                    ErrorCode::Verworfen,
                    "Reglerauftrag: Streamgeneration hat gewechselt".into(),
                );
            }
            let angenommen = if let Some((sitzung, auftrag, _, produkt)) = regler_own {
                let resultat = if produkt {
                    audio.sende_regler_verfolgt(e.zu_befehl(deck), sitzung, auftrag)
                } else {
                    audio.sende_regler_mit_own_beleg(e.zu_befehl(deck), sitzung, auftrag)
                };
                let (ok, q) = resultat.unwrap_or((false, None));
                *regler_beleg = q;
                ok
            } else {
                audio.sende(e.zu_befehl(deck))
            };
            if !angenommen {
                return fehler(
                    id,
                    ErrorCode::Ueberlastet,
                    "Befehlspuffer voll, Befehl verworfen".to_string(),
                );
            }
            drop(griff);
            // Erst jetzt: geprueft und im Ring.
            state.setze_kanal_effekt(deck, e);
            return Event::Ok { id };
        }

        // ── Das Mithören
        //
        // Beide gehen nicht als Audiobefehl durch diesen `match`: Sie
        // brauchen den Eingang, den Ring und die Ratenprüfung, und das
        // steht im Zustand. Derselbe Weg wie bei `setKanaele` — der
        // Steuer-Pfad entscheidet, der Ring bekommt nur das Ergebnis.
        Command::SetMicMonitor {
            anlage, kopfhoerer, ..
        } => {
            return match state.setze_mithoeren(anlage, kopfhoerer) {
                Ok(()) => Event::Ok { id },
                // `KeinEingang` und nicht `KeinAudio`: Die Ausgabe läuft, es hakt am Eingang.
                Err(grund) => fehler(id, ErrorCode::KeinEingang, grund),
            };
        }
        Command::SetMicGain { gain_db, .. } => {
            if let Err(meldung) = pruefe(gain_db, -60.0, 0.0, "Mithör-Pegel", "dB") {
                return fehler(id, ErrorCode::BadRequest, meldung);
            }
            return match state.setze_mithoer_gain_mit_beleg(gain_db, regler_own, regler_beleg) {
                Ok(()) => Event::Ok { id },
                Err((grund, gewechselt)) => fehler(
                    id,
                    if gewechselt {
                        ErrorCode::Verworfen
                    } else {
                        ErrorCode::KeinAudio
                    },
                    grund,
                ),
            };
        }
        // Kein Audiobefehl: Er ändert nichts am Klang, sondern setzt Zähler zurück, die
        // der Steuer-Thread führt. Er geht deshalb auch nicht durch den Ring — der
        // Callback schriebe sonst gegen das Zurücksetzen an.
        Command::TaktReset { .. } => {
            let griff = state.audio();
            let Some(a) = griff.as_ref() else {
                return fehler(
                    id,
                    ErrorCode::KeinAudio,
                    "ohne laufende Ausgabe gibt es keinen Takt".to_string(),
                );
            };
            a.telemetrie().takt.zuruecksetzen();
            // Der kleinste Vorrat und die Maxima und Minima der Kausalkette des Schnitts; die
            // kumulativen Zähler bleiben.
            a.schnitt_stand.zuruecksetzen();
            // Und die längste Lücke jedes Decks; seine Lebensdauerzähler bleiben, wie sie
            // sind.
            state.stream_maxima_zuruecksetzen();
            return Event::Ok { id };
        }
        // Was ein Deck fuehrt.
        //
        // Der Sequenzer wird hier gebaut, auf dem Steuer-Pfad: `Sequenzer::neu` alloziert
        // rund ein Megabyte, und im Callback waere das verboten.
        Command::DeckInhalt { deck, inhalt, .. } => {
            return state.in_audio_spiegel_folge(|| {
                let griff = state.audio();
                let Some(a) = griff.as_ref() else {
                    return fehler(
                        id,
                        ErrorCode::KeinAudio,
                        "ohne laufende Ausgabe gibt es keinen Sequenzer".to_string(),
                    );
                };
                if deck.index() >= state.aktive_kanaele() {
                    return fehler(
                        id,
                        ErrorCode::BadRequest,
                        format!(
                            "Deck {} laeuft nicht mit — nur {} Kanaele sind aktiv",
                            deck.kurz().to_uppercase(),
                            state.aktive_kanaele()
                        ),
                    );
                }
                // Erneutes Waehlen desselben Inhalts erhaelt das laufende Muster.
                if state.deck_inhalt(deck) == inhalt {
                    return Event::Ok { id };
                }
                // Ein Deck, das Sequenzer wird, bringt die Spuren seines Spiegels mit - auch sie
                // zaehlen zur Gesamtgrenze aller Sequenzer.
                if inhalt == crate::server::protocol::Deckinhalt::Sequenzer {
                    let adresse = Seqadresse::Deck(deck);
                    let spuren = usize::from(state.seq(adresse).seq_stimmen());
                    if let Err(grund) = state.pruefe_spuren_gesamt(adresse, spuren) {
                        return fehler(id, ErrorCode::BadRequest, grund);
                    }
                }
                let kasten = match inhalt {
                    crate::server::protocol::Deckinhalt::Sequenzer => {
                        Some(Box::new(crate::audio::Sequenzer::neu(a.abtastrate as f32)))
                    }
                    crate::server::protocol::Deckinhalt::Track => None,
                };
                if !a.sende(AudioBefehl::SeqDeckSetzen(deck, kasten)) {
                    return fehler(
                        id,
                        ErrorCode::Ueberlastet,
                        "Befehlspuffer voll — der Deckinhalt bleibt, wie er war".to_string(),
                    );
                }
                state.setze_deck_inhalt(deck, inhalt);
                Event::Ok { id }
            });
        }
        // Wird in `bediene` gesondert behandelt, weil es einen Worker-Thread braucht.
        Command::LoadTrack { .. } => {
            return fehler(
                id,
                ErrorCode::BadRequest,
                "loadTrack wird gesondert verarbeitet".to_string(),
            );
        }
        Command::SeqClip { .. }
        | Command::SeqClipAusschnitt { .. }
        | Command::SeqClipStapel { .. }
        | Command::SeqClipStapelZurueck { .. } => {
            return fehler(
                id,
                ErrorCode::BadRequest,
                "seqClip wird gesondert verarbeitet".to_string(),
            );
        }

        Command::SetKanaele { anzahl, .. } => {
            // Hier wird geprueft, nicht geklemmt: Ein stilles Zurechtbiegen
            // waere fuer die Bedienung verwirrend - der Regler behielte
            // scheinbar seinen Wert, und die Engine taete etwas anderes.
            let max = crate::deck::MAX_KANAELE as u8;
            if !(1..=max).contains(&anzahl) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Kanalzahl {anzahl} liegt ausserhalb von 1 bis {max}"),
                );
            }

            // Die wegfallenden Kanaele werden entladen, bevor der Befehl geht: Der Callback
            // darf einen verdraengten Track nicht fallen lassen - das waere ein `dealloc` im
            // Callback.
            //
            // Zuerst aber die Absage ohne Audio-Ausgabe.
            {
                let griff = state.audio();
                let Some(audio) = griff.as_ref() else {
                    return fehler(
                        id,
                        ErrorCode::KeinAudio,
                        state
                            .audio_fehler
                            .clone()
                            .unwrap_or_else(|| "Audio-Ausgabe läuft nicht".to_string()),
                    );
                };
                for i in usize::from(anzahl)..crate::deck::MAX_KANAELE {
                    let Some(weg) = crate::deck::DeckId::neu(i as u8) else {
                        continue;
                    };
                    // Hier haengt mehr am Rueckgabewert als der Spiegel. Faellt ein `DeckEntlade` in
                    // den vollen Ring und ginge das `KanaeleSetzen` darunter trotzdem los, liesse der
                    // Callback den verdraengten Track selbst fallen - ein `dealloc` im Callback.
                    if !audio.sende(AudioBefehl::DeckEntlade(weg)) {
                        return fehler(
                            id,
                            ErrorCode::Ueberlastet,
                            "Befehlspuffer voll - Kanalzahl unveraendert".to_string(),
                        );
                    }
                    // Erst jetzt: geprueft und im Ring.
                    state.vergiss_track(weg);
                }
            }

            // Die gemeldete Kanalzahl setzt der Spiegel, nicht diese Zeile - und der wird erst
            // angewandt, wenn der Befehl wirklich im Ring liegt.
            AudioBefehl::KanaeleSetzen(anzahl)
        }

        // Keine Pruefung noetig: `XfadeSeite` ist ein geschlossenes Enum, und `DeckId`
        // laesst sich ausserhalb von 0..MAX_KANAELE gar nicht bauen. Was hier ankommt, ist
        // gueltig.
        Command::SetXfadeSeite { deck, seite, .. } => AudioBefehl::XfadeSeite(deck, seite),

        Command::TestTon { an, .. } => AudioBefehl::TestTon(an),
        Command::SetFreq { hz, .. } => match pruefe(hz, MIN_HZ, MAX_HZ, "Frequenz", "Hz") {
            Ok(()) => AudioBefehl::TestFrequenz(hz),
            Err(meldung) => return fehler(id, ErrorCode::BadRequest, meldung),
        },
        Command::SetGain { gain_db, .. } => {
            match pruefe(gain_db, MIN_GAIN_DB, MAX_GAIN_DB, "Lautstärke", "dB") {
                Ok(()) => AudioBefehl::TestGainDb(gain_db),
                Err(meldung) => return fehler(id, ErrorCode::BadRequest, meldung),
            }
        }

        Command::UnloadTrack { deck, .. } => {
            // Die sechs Dinge, die zum Track gehoeren, stehen in
            // `vergiss_track` - weil das Abschalten eines Kanals (SetKanaele)
            // genau dasselbe tun muss. Zweimal nebeneinander waeren sie
            // irgendwann verschieden.
            nachtrag = Some(Nachtrag::TrackVergessen(deck));
            AudioBefehl::DeckEntlade(deck)
        }
        // Play, Pause und Stop beenden ein Halten am Cue-Punkt.
        Command::Play { deck, .. } => {
            nachtrag = Some(Nachtrag::Start(deck));
            AudioBefehl::DeckPlay(deck)
        }
        Command::Pause { deck, .. } => {
            nachtrag = Some(Nachtrag::CueHalten(deck, false));
            AudioBefehl::DeckPause(deck)
        }
        Command::Stop { deck, .. } => {
            nachtrag = Some(Nachtrag::CueHalten(deck, false));
            AudioBefehl::DeckStop(deck)
        }
        Command::Cue {
            deck, gedrueckt, ..
        } => match cue_entscheiden(state, deck, gedrueckt) {
            Ok(Some((befehl, halten, quelle))) => {
                rate_quelle = quelle;
                nachtrag = Some(Nachtrag::CueHalten(deck, halten));
                befehl
            }
            Ok(None) => return Event::Ok { id },
            Err((code, satz)) => return fehler(id, code, satz),
        },
        // Ein Griff: Der Takt geht als eigener Befehl voraus, derselbe Ring hält die Reihenfolge.
        Command::GriffHalten {
            ort,
            griff,
            staerke,
            an,
            muster,
            start,
            schlaege,
            ..
        } => {
            if !(0.0..=1.0).contains(&staerke) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Die Stärke {staerke} liegt nicht zwischen 0 und 1"),
                );
            }
            let muster = muster.unwrap_or(1);
            if !(1..=crate::audio::TORMUSTER as u8).contains(&muster) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Das Tormuster {muster} liegt nicht zwischen 1 und 8"),
                );
            }
            let schlaege = schlaege.unwrap_or(0.0);
            if !(0.0..=256.0).contains(&schlaege) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Die Dauer {schlaege} liegt nicht zwischen 0 und 256 Schlägen"),
                );
            }
            nachtrag = Some(Nachtrag::Griff(ort, griff, an));
            // Der Drop setzt immer mit dem Finger ein; „takt“ hieße beim Kern: landen.
            let start = if griff == crate::audio::Griff::Drop {
                crate::audio::GriffStart::Sofort
            } else {
                start
            };
            if an {
                if let Some(takt) = super::griffe::takt(state, ort, griff)
                    && let Some(handle) = state.audio().as_ref()
                {
                    // Ist der Ring voll, scheitert gleich auch der Druck, und er sagt es.
                    handle.sende(takt);
                }
                AudioBefehl::GriffDruecken(
                    ort,
                    crate::audio::GriffDruck {
                        griff,
                        staerke,
                        muster: muster - 1,
                        start,
                        schlaege,
                    },
                )
            } else {
                AudioBefehl::GriffLoesen(Some(ort), Some(griff))
            }
        }
        // Wer hier als Halter steht, bleibt es: Beim Abriss löst er höchstens noch einmal, was schon los ist.
        Command::GriffLoesen {
            ort,
            griff,
            landen: false,
            ..
        } => AudioBefehl::GriffLoesen(ort, griff),
        // Der Drop landet im Takt von jetzt, nicht in dem vom Druck.
        Command::GriffLoesen {
            ort: Some(ort),
            griff: Some(griff @ crate::audio::Griff::Drop),
            ..
        } => {
            if let Some(takt) = super::griffe::takt_jetzt(state, ort)
                && let Some(handle) = state.audio().as_ref()
            {
                handle.sende(takt);
            }
            AudioBefehl::GriffDruecken(
                ort,
                crate::audio::GriffDruck {
                    griff,
                    staerke: 1.0,
                    muster: 0,
                    start: crate::audio::GriffStart::Takt,
                    schlaege: 0.0,
                },
            )
        }
        Command::GriffLoesen { .. } => {
            return fehler(
                id,
                ErrorCode::BadRequest,
                "Landen kann nur der Drop, und nur an einem Ort".to_string(),
            );
        }
        Command::SetDeckGain { deck, gain_db, .. } => {
            match pruefe(gain_db, MIN_GAIN_DB, MAX_GAIN_DB, "Lautstärke", "dB") {
                Ok(()) => AudioBefehl::DeckGainDb(deck, gain_db),
                Err(meldung) => return fehler(id, ErrorCode::BadRequest, meldung),
            }
        }
        // Der PFL-Schalter braucht keine Prüfung: `DeckId` lässt sich ausserhalb von
        // 0..MAX_KANAELE gar nicht bauen, und ein `bool` hat keinen ungültigen Wert.
        Command::SetPfl { deck, an, .. } => AudioBefehl::Pfl(deck, an),
        Command::SetCueMix { wert, .. } => match pruefe(wert, 0.0, 1.0, "Cue/Master", "") {
            Ok(()) => AudioBefehl::CueMix(wert),
            Err(meldung) => return fehler(id, ErrorCode::BadRequest, meldung),
        },
        // Der Kopfhörerpegel geht als Faktor in den Ring, nicht als Dezibelwert: Die
        // Umrechnung ist ein `powf` und gehört in den Steuer-Pfad. Der Bereich ist der des
        // Kanalfaders — ein Kopfhörer am Ohr ist der falsche Ort für einen Vorverstärker.
        Command::SetMonoVorschau { an, .. } => AudioBefehl::MonoVorschau(an),
        Command::SetSatt { an, .. } => {
            nachtrag = Some(Nachtrag::Satt);
            AudioBefehl::Satt(an)
        }
        Command::SetCuePegel { gain_db, .. } => {
            match pruefe(gain_db, MIN_GAIN_DB, MAX_GAIN_DB, "Kopfhörerpegel", "dB") {
                Ok(()) => AudioBefehl::CuePegel(dsp::db_zu_linear(gain_db)),
                Err(meldung) => return fehler(id, ErrorCode::BadRequest, meldung),
            }
        }
        // Der Booth-Pegel geht denselben Weg und hat denselben Bereich: −60 bis 0 dB, kein
        // Anheben. Ein Monitorausgang, der anheben darf, ist ein Verstärker — und den hat
        // die Kabine schon.
        Command::SetBoothPegel { gain_db, .. } => {
            match pruefe(gain_db, MIN_GAIN_DB, MAX_GAIN_DB, "Booth-Pegel", "dB") {
                Ok(()) => AudioBefehl::BoothPegel(dsp::db_zu_linear(gain_db)),
                Err(meldung) => return fehler(id, ErrorCode::BadRequest, meldung),
            }
        }
        Command::SetDeckTrim { deck, gain_db, .. } => {
            match pruefe(gain_db, MIN_TRIM_DB, MAX_TRIM_DB, "Trim", "dB") {
                Ok(()) => AudioBefehl::DeckTrimDb(deck, gain_db),
                Err(meldung) => return fehler(id, ErrorCode::BadRequest, meldung),
            }
        }
        // Der Effekt-Send des Kanals. Ein Anteil, kein Pegel: Der Wert geht als fertiger
        // Faktor in den Ring, ohne `db_zu_linear` — derselbe Bereich und derselbe Weg
        // wie bei `SetCueMix` darüber.
        Command::SetDeckSend { deck, wert, .. } => {
            match pruefe(wert, 0.0, 1.0, "Effekt-Send", "") {
                Ok(()) => AudioBefehl::DeckSendGain(deck, wert),
                Err(meldung) => return fehler(id, ErrorCode::BadRequest, meldung),
            }
        }
        Command::Seek {
            deck, position_s, ..
        } => {
            if !position_s.is_finite() || position_s < 0.0 {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Position {position_s} ist keine gültige Zeit"),
                );
            }
            // Sekunden in Frames der Datei umrechnen — die Rate kennt nur die Engine.
            let Some(bericht) = state.status() else {
                return fehler(
                    id,
                    ErrorCode::KeinAudio,
                    "Audio-Ausgabe läuft nicht".to_string(),
                );
            };
            // Die Rate des angenommenen Loads, nicht die des Callbacks: `trackLoaded` bestaetigt, dass der Load im
            // Ring liegt, die Telemetrie hinter `trackRate` laeuft ihm um bis zu eine Callback-Periode nach. Ein Seek
            // unmittelbar danach folgt im Ring seinem Load und braucht keine Rate, die der Callback erst melden wird
            // (dasselbe wie bei `setLoop`).
            let (rate, quelle) = befehlsrate(state, deck, bericht.decks[deck.index()].track_rate);
            if rate == 0 {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Auf Deck {deck:?} liegt kein Track"),
                );
            }
            rate_quelle = quelle;
            let frame = (position_s * f64::from(rate)).round().max(0.0);
            AudioBefehl::DeckSuche(deck, frame as u64)
        }

        Command::SetEq {
            deck,
            band,
            wert,
            isolator,
            ..
        } => {
            if !wert.is_finite() || !(0.0..=1.0).contains(&wert) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("EQ-Wert {wert} liegt ausserhalb 0…1"),
                );
            }
            // Die Kurve wird hier gerechnet, nicht im Callback: sie ändert sich nur, wenn
            // jemand den Regler bewegt. Ihre beiden Grenzen stehen in der Mischung — dieselbe
            // Quelle, aus der auch `geraetewechsel::mischungsbefehle` liest.
            let m = state.mischung();
            let i = deck.index();
            let gain = dsp::knopf_zu_gain(wert, isolator, m.boost_db[i], m.cut_db[i]);
            AudioBefehl::DeckEqGain(deck, band.into(), gain)
        }

        // Die Trennfrequenzen. Ein Befehl mit zwei Zahlen, wie bei der Kennlinie: Sie
        // beschreiben zusammen eine Weiche, und zwei Befehle bländeten den Isolator
        // zweimal hintereinander.
        Command::SetEqTrennung {
            deck,
            tief_hz,
            hoch_hz,
            ..
        } => {
            if let Err(meldung) = pruefe(
                tief_hz,
                MIN_TRENNUNG_1_HZ,
                MAX_TRENNUNG_1_HZ,
                "Untere Trennung",
                "Hz",
            ) {
                return fehler(id, ErrorCode::BadRequest, meldung);
            }
            if let Err(meldung) = pruefe(
                hoch_hz,
                MIN_TRENNUNG_2_HZ,
                MAX_TRENNUNG_2_HZ,
                "Obere Trennung",
                "Hz",
            ) {
                return fehler(id, ErrorCode::BadRequest, meldung);
            }
            AudioBefehl::DeckEqTrennung(deck, tief_hz, hoch_hz)
        }

        // Die Kennlinie. Sie ändert keinen Reglerwert, aber jeden daraus gerechneten
        // Faktor — also gehen hier drei Befehle in den Ring, einer je Band, aus den
        // gemerkten Knopfstellungen.
        Command::SetEqKennlinie {
            deck,
            boost_db,
            cut_db,
            ..
        } => {
            if let Err(meldung) = pruefe(boost_db, MIN_BOOST_DB, MAX_BOOST_DB, "Boost", "dB") {
                return fehler(id, ErrorCode::BadRequest, meldung);
            }
            if let Err(meldung) = pruefe(cut_db, MIN_CUT_DB, MAX_CUT_DB, "Cut", "dB") {
                return fehler(id, ErrorCode::BadRequest, meldung);
            }

            let m = state.mischung();
            let i = deck.index();
            let griff = state.audio();
            let Some(audio) = griff.as_ref() else {
                return fehler(
                    id,
                    ErrorCode::KeinAudio,
                    state
                        .audio_fehler
                        .clone()
                        .unwrap_or_else(|| "Audio-Ausgabe läuft nicht".to_string()),
                );
            };
            for (band, wert) in [dsp::Band::Tief, dsp::Band::Mitte, dsp::Band::Hoch]
                .into_iter()
                .zip(m.eq[i])
            {
                let gain = dsp::knopf_zu_gain(wert, m.isolator[i], boost_db, cut_db);
                if !audio.sende(AudioBefehl::DeckEqGain(deck, band, gain)) {
                    return fehler(
                        id,
                        ErrorCode::Ueberlastet,
                        "Befehlspuffer voll — Kennlinie nur teilweise gesetzt".to_string(),
                    );
                }
            }
            // Erst jetzt in den Spiegel, wie bei jedem anderen Befehl: Was am Ringbuffer
            // scheitert, darf die gemeldete Mischung nicht verstellen. Eingetragen wird über
            // dieselbe `Spiegel`-Zuordnung wie sonst.
            if let Some(s) = spiegel {
                state.spiegle_seq_mischung(s.adresse(), |m| s.wende_an(m));
            }
            return Event::Ok { id };
        }
        Command::SetPitch { deck, prozent, .. } => {
            // Der Reglerbereich ist enger (8, 16 oder 50 %); hier steht nur die harte
            // Plausibilitätsgrenze. Sync darf später über den Reglerbereich hinaus, aber nie
            // über diese.
            if !prozent.is_finite() || !(-50.0..=50.0).contains(&prozent) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Tempo {prozent} % liegt ausserhalb −50…+50"),
                );
            }
            nachtrag = Some(Nachtrag::SyncKorrekturBeenden(deck));
            AudioBefehl::DeckPitch(deck, 1.0 + prozent / 100.0)
        }
        Command::SetKeylock { deck, an, .. } => {
            nachtrag = Some(Nachtrag::Keylock(deck, an));
            AudioBefehl::DeckKeylock(deck, an)
        }
        Command::SetSlip { deck, an, .. } => {
            if deck.index() >= state.aktive_kanaele() {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    "Slip braucht ein aktives Deck".into(),
                );
            }
            let quelle = state.track_info(deck);
            if an
                && (state.deck_inhalt(deck) != super::protocol::Deckinhalt::Track
                    || quelle.is_none())
            {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    "Slip braucht einen geladenen Track, keinen Deck-Sequenzer".into(),
                );
            }
            if let Some(quelle) = quelle {
                rate_quelle = Some((deck, quelle.generation, quelle.abtastrate));
            }
            AudioBefehl::DeckSlip(deck, an)
        }

        // ── Sync ──────────────────────────────────────────
        //
        // Die Rechnung steht vollstaendig in `super::sync`. Hier wird nur eingesammelt,
        // geprueft und weitergereicht — und zwar als ganz gewoehnlicher `DeckPitch`.
        Command::SetSyncMaster { deck, .. } => {
            // Das Gesamttempo wird nicht nachgezogen.
            return state.in_audio_spiegel_folge(|| {
                // Ein Deck darf nicht mit dem voruebergehenden Nudge seines
                // alten Masters selbst zum Master werden. Die Rueckstellung
                // muss vor dem Zustandswechsel im Ring liegen; bei vollem
                // Ring bleiben deshalb Master und Korrektur gemeinsam stehen.
                if let Some(neuer_master) = deck
                    && let Some(grundpitch) = state.sync_grundpitch(neuer_master)
                {
                    let griff = state.audio();
                    let Some(audio) = griff.as_ref() else {
                        return fehler(
                            id,
                            ErrorCode::KeinAudio,
                            "Audio-Ausgabe laeuft nicht".to_string(),
                        );
                    };
                    if !audio.sende(AudioBefehl::DeckPitch(neuer_master, grundpitch)) {
                        return fehler(
                            id,
                            ErrorCode::Ueberlastet,
                            "Befehlspuffer voll, Tempogeber nicht gewechselt".to_string(),
                        );
                    }
                    state.setze_deck_pitch_ziel(neuer_master, grundpitch);
                }
                state.setze_sync_master(deck);
                Event::Ok { id }
            });
        }
        Command::SetSyncDauer {
            deck, an, stueck, ..
        } => {
            if stueck {
                return super::deckstueck::setze(state, id, deck, an);
            }
            return state.in_audio_spiegel_folge(|| {
                // Pruefung und Aenderung sind eine Folge. Sonst kann eine
                // zweite Verbindung das Deck dazwischen zum Master machen
                // und `Master=B` plus `Halten=B` hinterlassen.
                if !an {
                    state.setze_sync_dauer(deck, an);
                    return Event::Ok { id };
                }

                // "Halten" ist ein vollstaendiger Sync-Zustand: Schon im Stand wird der driftfreie
                // Tempofaktor eingereiht; sobald beide Decks laufen, uebernimmt der Waechter
                // zusaetzlich die Phase.
                let (audiobefehl, nachtrag) = match sync_befehl(state, deck, false) {
                    Ok(ergebnis) => ergebnis,
                    Err((code, text)) => return fehler(id, code, text),
                };
                let (pitch_deck, pitch_faktor) = match &audiobefehl {
                    AudioBefehl::DeckPitch(ziel, faktor) => (*ziel, *faktor),
                    _ => unreachable!("Tempo-Sync erzeugt ausschliesslich DeckPitch"),
                };
                let griff = state.audio();
                let Some(audio) = griff.as_ref() else {
                    return fehler(
                        id,
                        ErrorCode::KeinAudio,
                        "Audio-Ausgabe laeuft nicht".to_string(),
                    );
                };
                if !audio.sende(audiobefehl) {
                    return fehler(
                        id,
                        ErrorCode::Ueberlastet,
                        "Befehlspuffer voll, Dauer-Sync nicht eingeschaltet".to_string(),
                    );
                }
                state.setze_deck_pitch_ziel(pitch_deck, pitch_faktor);
                nachtrag.wende_an(state);
                state.setze_sync_dauer(deck, true);
                state.am_stueck.setze(deck, false);
                Event::Ok { id }
            });
        }
        // Der Schalter je Deck: „folgt dem Gesamttempo". Er allein entscheidet, ob
        // `setTempo` dieses Deck anfasst.
        Command::SetDeckFolgtTempo { deck, an, .. } => {
            return state.in_audio_spiegel_folge(|| {
                if !an {
                    state.setze_folgt_tempo(deck, false);
                    return Event::Ok { id };
                }
                if let Some(grund) = folge_ablehnung(state, deck) {
                    return fehler(id, ErrorCode::BadRequest, grund);
                }

                // Erst den laufenden Zielpitch wirklich einreihen, danach
                // den Schalter setzen. Ein voller Ring darf weder einen
                // falschen Schalterstand noch eine alte Sync-Rueckstellung
                // hinterlassen.
                let ziel = state.mischung().tempo_bpm;
                if ziel > 0.0
                    && let Kopplung::Faktor(faktor) = kopplung_ohne_schalter(state, deck, ziel)
                {
                    let griff = state.audio();
                    let Some(audio) = griff.as_ref() else {
                        return fehler(
                            id,
                            ErrorCode::KeinAudio,
                            "Audio-Ausgabe läuft nicht".to_string(),
                        );
                    };
                    if !audio.sende(AudioBefehl::DeckPitch(deck, faktor)) {
                        return fehler(
                            id,
                            ErrorCode::Ueberlastet,
                            "Befehlspuffer voll, Tempo-Kopplung nicht eingeschaltet".to_string(),
                        );
                    }
                    state.setze_deck_pitch_ziel(deck, faktor);
                    state.beende_korrektur(deck);
                }
                state.setze_folgt_tempo(deck, true);
                state.am_stueck.setze(deck, false);
                Event::Ok { id }
            });
        }
        Command::SeqAngleichen { deck, seq_deck, .. } => {
            let Some((anker_s, intervall_s)) = state.beatgrid(deck) else {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!(
                        "Deck {} hat kein erkanntes Beatgrid — ohne das gibt es kein Tempo",
                        deck.kurz().to_uppercase()
                    ),
                );
            };
            // Ob das Deck gerade in einer Phasenkorrektur steckt, wird erst unter der Sperre gefragt, unter der
            // gesendet wird (`mit_korrekturstand`).
            SeqBefehl::Angleichen {
                deck,
                anker_s: anker_s as f32,
                intervall_s: intervall_s as f32,
                grundpitch: 0.0,
            }
            .an(adresse(seq_deck))
        }

        // Rechnung, Ring und Korrekturzustand gehoeren in dieselbe serialisierte
        // Folge. Zwei Verbindungen duerfen ihren Zustand nicht anders ordnen
        // als die `DeckPitch`-Befehle, die der Callback wirklich bekommt.
        Command::SetDeckTempo {
            deck,
            quelle_version,
            bpm,
            anchor_s,
            art,
            ..
        } => {
            return super::decktempo::setze(state, id, deck, quelle_version, bpm, anchor_s, art);
        }
        Command::SyncTempo { deck, .. } => return sende_sync(state, id, deck, false),
        Command::SyncPhase { deck, .. } => return sende_sync(state, id, deck, true),

        // ── Tempo-Kopplung
        //
        // Ein Zieltempo, viele Befehle: je folgendem Deck ein `DeckPitch`, dazu das
        // `SeqBpm`.
        //
        // Der Faktor ist die Grösse, die `setPitch` entgegennimmt, und der Callback
        // erfaehrt nie, dass es eine Kopplung gibt.
        Command::SetTempo { bpm, .. } => {
            return state.in_audio_spiegel_folge(|| {
                // Die Null ist der Ausschalter und kein Reglerwert.
                if bpm != 0.0
                    && let Err(meldung) = pruefe(
                        bpm as f32,
                        MIN_TEMPO_BPM,
                        MAX_TEMPO_BPM,
                        "Tempo-Kopplung",
                        "BPM",
                    )
                {
                    return fehler(id, ErrorCode::BadRequest, meldung);
                }
                if bpm == 0.0 {
                    state.spiegle(|m| m.tempo_bpm = 0.0);
                    return Event::Ok { id };
                }
                let befehle = match kopplungs_befehle(state, bpm) {
                    Ok(b) => b,
                    Err(text) => return fehler(id, ErrorCode::BadRequest, text),
                };
                let griff = state.audio();
                let Some(audio) = griff.as_ref() else {
                    return fehler(
                        id,
                        ErrorCode::KeinAudio,
                        "Audio-Ausgabe läuft nicht".to_string(),
                    );
                };
                let pitch_ziele: Vec<_> = befehle
                    .iter()
                    .filter_map(|b| match b {
                        AudioBefehl::DeckPitch(deck, faktor) => Some((*deck, *faktor)),
                        _ => None,
                    })
                    .collect();
                if !audio.sende_alle(befehle) {
                    return fehler(
                        id,
                        ErrorCode::Ueberlastet,
                        "Befehlspuffer voll — Tempo-Kopplung nicht gesetzt".to_string(),
                    );
                }
                for (deck, faktor) in pitch_ziele {
                    state.setze_deck_pitch_ziel(deck, faktor);
                    state.beende_korrektur(deck);
                }
                // Der Spiegel zuletzt: Ein Befehl, der am fehlenden Audiopfad
                // scheitert, darf die gemeldete Mischung nicht verstellen.
                state.spiegle(|m| m.tempo_bpm = bpm);
                Event::Ok { id }
            });
        }

        // ── Pattern-Kette ──────────────────────────────────────────────
        Command::SeqSlot { slot, seq_deck, .. } => {
            if usize::from(slot) >= crate::audio::SLOTS {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!(
                        "Platz {slot} gibt es nicht (0 bis {})",
                        crate::audio::SLOTS - 1
                    ),
                );
            }
            // Der Spiegel muss den Platz kennen, bevor der naechste `seqStep` kommt - er
            // schreibt nach `[bearbeiteter Platz]`.
            nachtrag = Some(Nachtrag::Seq(
                adresse(seq_deck),
                SeqNachtrag::Platz(usize::from(slot)),
            ));
            SeqBefehl::Platz(slot).an(adresse(seq_deck))
        }
        Command::SeqChainStep {
            index,
            slot,
            wiederholungen,
            seq_deck,
            ..
        } => {
            if usize::from(index) >= crate::audio::KETTE_MAX {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!(
                        "Kettenglied {index} gibt es nicht (0 bis {})",
                        crate::audio::KETTE_MAX - 1
                    ),
                );
            }
            if usize::from(slot) >= crate::audio::SLOTS {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!(
                        "Platz {slot} gibt es nicht (0 bis {})",
                        crate::audio::SLOTS - 1
                    ),
                );
            }
            // Den Spiegel gleich mitziehen: Ohne ihn kennt der Bericht die Kette nicht, und
            // die Oberflaeche muesste sie selbst fuehren.
            nachtrag = Some(Nachtrag::Seq(
                adresse(seq_deck),
                SeqNachtrag::Kettenglied(usize::from(index), slot, wiederholungen),
            ));
            SeqBefehl::Kettenglied(index, slot, wiederholungen).an(adresse(seq_deck))
        }
        Command::SeqStepNote {
            schritt,
            note,
            stimme,
            seq_deck,
            ..
        } => {
            if usize::from(schritt) >= crate::audio::SCHRITTE {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!(
                        "Schritt {schritt} gibt es nicht (0 bis {})",
                        crate::audio::SCHRITTE - 1
                    ),
                );
            }
            // Die Tonhöhe selbst wird im Sequenzer geklemmt: Wer eine Note
            // ausserhalb schickt, meint die nächstgelegene — eine Absage
            // wäre hier nur im Weg.
            //
            // Den Spiegel gleich mitziehen.
            let s = stimme.map_or(crate::audio::Stimme::Bass, crate::audio::Stimme::from);
            nachtrag = Some(Nachtrag::Seq(
                adresse(seq_deck),
                SeqNachtrag::Note(s, usize::from(schritt), note),
            ));
            SeqBefehl::SchrittNote(s, schritt, note).an(adresse(seq_deck))
        }
        Command::SetEffekt {
            typ,
            send,
            beats,
            bpm,
            laenge,
            daempfung,
            ..
        } => {
            let e = crate::server::protocol::EffektBericht {
                typ,
                send: send.clamp(0.0, 1.0),
                beats: beats.clamp(0.0, 8.0),
                bpm: bpm.clamp(20.0, 300.0),
                laenge: laenge.clamp(0.0, 20.0),
                daempfung: daempfung.clamp(0.0, 1.0),
            };
            // Die Umrechnung steht an einer Stelle (`EffektBericht::zu_befehl`), weil der
            // Neuaufbau sie ebenfalls braucht. Gerechnet wird hier im Steuer-Pfad, nicht im
            // Callback.
            let griff = state.audio();
            let Some(audio) = griff.as_ref() else {
                return fehler(
                    id,
                    ErrorCode::KeinAudio,
                    state
                        .audio_fehler
                        .clone()
                        .unwrap_or_else(|| "Audio-Ausgabe läuft nicht".to_string()),
                );
            };
            if let Some((_, _, stream, _)) = regler_own
                && audio.stream_generation() != stream
            {
                return fehler(
                    id,
                    ErrorCode::Verworfen,
                    "Reglerauftrag: Streamgeneration hat gewechselt".into(),
                );
            }
            let angenommen = if let Some((sitzung, auftrag, _, produkt)) = regler_own {
                let resultat = if produkt {
                    audio.sende_regler_verfolgt(e.zu_befehl(), sitzung, auftrag)
                } else {
                    audio.sende_regler_mit_own_beleg(e.zu_befehl(), sitzung, auftrag)
                };
                let (ok, q) = resultat.unwrap_or((false, None));
                *regler_beleg = q;
                ok
            } else {
                audio.sende(e.zu_befehl())
            };
            if !angenommen {
                return fehler(
                    id,
                    ErrorCode::Ueberlastet,
                    "Befehlspuffer voll, Befehl verworfen".to_string(),
                );
            }
            drop(griff);
            // Erst jetzt: geprueft und im Ring.
            state.setze_effekt(e);
            return Event::Ok { id };
        }
        Command::SeqAutomation {
            an,
            ziel,
            von,
            bis,
            start,
            laenge,
            seq_deck,
            ..
        } => {
            // Geklemmt wird hier, nicht erst im Audio-Thread: Der Bericht
            // soll denselben Wert zeigen, der klingt. Sonst stuende in der
            // Oberflaeche eine Zahl, die die Engine nie angenommen hat.
            let a = crate::audio::Automation {
                an,
                ziel: ziel.zu_ziel(),
                von: von.clamp(0.0, 1.0),
                bis: bis.clamp(0.0, 1.0),
                start: start.min(crate::audio::SCHRITTE as u8 - 1),
                laenge: laenge.min(crate::audio::SCHRITTE as u8),
            };
            nachtrag = Some(Nachtrag::Seq(adresse(seq_deck), SeqNachtrag::Automation(a)));
            SeqBefehl::AutomationSetzen(a).an(adresse(seq_deck))
        }
        Command::SeqStepGate {
            schritt,
            gate,
            seq_deck,
            ..
        } => {
            if usize::from(schritt) >= crate::audio::SCHRITTE {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Schritt {schritt} gibt es nicht"),
                );
            }
            nachtrag = Some(Nachtrag::Seq(
                adresse(seq_deck),
                SeqNachtrag::Gate(usize::from(schritt), gate),
            ));
            SeqBefehl::SchrittGate(schritt, gate).an(adresse(seq_deck))
        }
        Command::SeqStepVelocity {
            stimme,
            schritt,
            velocity,
            seq_deck,
            ..
        } => {
            if usize::from(schritt) >= crate::audio::SCHRITTE {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Schritt {schritt} gibt es nicht"),
                );
            }
            let s = crate::audio::Stimme::from(stimme);
            nachtrag = Some(Nachtrag::Seq(
                adresse(seq_deck),
                SeqNachtrag::Velocity(s, usize::from(schritt), velocity),
            ));
            SeqBefehl::SchrittVelocity(s, schritt, velocity).an(adresse(seq_deck))
        }
        // Ratchets — geprüft, nicht geklemmt: dieselbe Linie wie überall hier. Ein still
        // zurechtgebogener Wert liesse die Zelle eine Zahl zeigen, die die Engine gar
        // nicht hat.
        Command::SeqStepRatchet {
            stimme,
            schritt,
            anzahl,
            seq_deck,
            ..
        } => {
            if usize::from(schritt) >= crate::audio::SCHRITTE {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Schritt {schritt} gibt es nicht"),
                );
            }
            if !(1..=crate::audio::RATCHET_MAX).contains(&anzahl) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!(
                        "Ratchet {anzahl} liegt nicht zwischen 1 und {}",
                        crate::audio::RATCHET_MAX
                    ),
                );
            }
            let s = crate::audio::Stimme::from(stimme);
            nachtrag = Some(Nachtrag::Seq(
                adresse(seq_deck),
                SeqNachtrag::Ratchet(s, usize::from(schritt), anzahl),
            ));
            SeqBefehl::SchrittRatchet(s, schritt, anzahl).an(adresse(seq_deck))
        }
        // Choke-Gruppen. 0 heisst „keine Gruppe" und ist gültig — es ist der Weg zurück.
        Command::SeqChoke {
            stimme,
            gruppe,
            seq_deck,
            ..
        } => {
            if gruppe > crate::audio::CHOKE_GRUPPEN {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!(
                        "Choke-Gruppe {gruppe} liegt nicht zwischen 0 und {}",
                        crate::audio::CHOKE_GRUPPEN
                    ),
                );
            }
            let s = crate::audio::Stimme::from(stimme);
            nachtrag = Some(Nachtrag::Seq(
                adresse(seq_deck),
                SeqNachtrag::Choke(s, gruppe),
            ));
            SeqBefehl::Choke(s, gruppe).an(adresse(seq_deck))
        }
        // Welcher Klang auf einer Spur liegt. Abgewiesen und nicht geklemmt, aus demselben
        // Grund wie bei `seqVoices`.
        Command::SeqKlang {
            id,
            stimme,
            klang,
            werte,
            seq_deck,
        } => {
            let Some(art) = crate::audio::Klangart::von_name(&klang) else {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!(
                        "unbekannter Klang {klang:?} - erlaubt sind {}",
                        crate::audio::Klangart::erlaubte_namen()
                    ),
                );
            };
            let s = crate::audio::Stimme::from(stimme);
            match werte {
                Some(werte) => {
                    let werte = match ordne_klangregler(art, werte) {
                        Ok(werte) => werte,
                        Err(message) => return fehler(id, ErrorCode::BadRequest, message),
                    };
                    nachtrag = Some(Nachtrag::Seq(
                        adresse(seq_deck),
                        SeqNachtrag::KlangSatz(s, art, werte),
                    ));
                    SeqBefehl::KlangSatz(s, art, werte).an(adresse(seq_deck))
                }
                None => {
                    nachtrag = Some(Nachtrag::Seq(adresse(seq_deck), SeqNachtrag::Klang(s, art)));
                    SeqBefehl::Klang(s, art).an(adresse(seq_deck))
                }
            }
        }
        // Die ganze Palette. Kein Audiobefehl: Sie ist eine konstante Tafel und aendert
        // sich nur mit der Engine.
        Command::SeqPresets { id } => {
            return Event::Presets {
                id,
                makro_namen: crate::audio::presets::Makro::NAMEN,
                presets: crate::audio::presets::PRESETS
                    .iter()
                    .map(|p| super::protocol::PresetEintrag {
                        id: p.id,
                        frueher: crate::audio::presets::frueher(p.id),
                        name: p.name,
                        gruppe: p.gruppe,
                        klang: p.art.name(),
                        makros: p.makros(),
                        makro_ziele: std::array::from_fn(|i| {
                            crate::audio::presets::abbildung(
                                p.art,
                                crate::audio::presets::Makro::ALLE[i],
                            )
                            .map(|(param, von, bis)| {
                                super::protocol::Makroziel {
                                    param: param.name(),
                                    von,
                                    bis,
                                }
                            })
                        }),
                        ausgangspegel_db: p.pegel_db,
                        parameter: super::protocol::instrumentwissen::preset_parameters(p),
                    })
                    .collect(),
                instrumente: super::protocol::instrumentwissen::catalog(),
            };
        }
        // Ein Preset auf eine Spur. Abgewiesen und nicht geklemmt, aus demselben Grund wie
        // bei `seqKlang`.
        Command::SeqPreset {
            id,
            stimme,
            preset,
            makros,
            seq_deck,
        } => {
            let Some(vorlage) = crate::audio::presets::von_id(&preset) else {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!(
                        "unbekanntes Preset {preset:?} - erlaubt sind {}",
                        crate::audio::presets::erlaubte_ids()
                    ),
                );
            };
            // Die Makros, wenn welche mitkamen. Fuenf oder gar keine —
            // ein kuerzerer Satz stillschweigend aufzufuellen hiesse,
            // Regler zu verstellen, von denen niemand gesprochen hat.
            let (werte, db) = match makros {
                None => (vorlage.regler(), vorlage.pegel_db),
                Some(liste) => {
                    if liste.len() != crate::audio::presets::MAKRO_ZAHL {
                        return fehler(
                            id,
                            ErrorCode::BadRequest,
                            format!(
                                "makros braucht genau {} Zahlen, bekam {}",
                                crate::audio::presets::MAKRO_ZAHL,
                                liste.len()
                            ),
                        );
                    }
                    if let Some(schlecht) = liste.iter().find(|w| !w.is_finite()) {
                        return fehler(
                            id,
                            ErrorCode::BadRequest,
                            format!("makros braucht endliche Zahlen, bekam {schlecht}"),
                        );
                    }
                    let mut m = [0.0f32; crate::audio::presets::MAKRO_ZAHL];
                    for (ziel, wert) in m.iter_mut().zip(liste) {
                        *ziel = wert.clamp(0.0, 1.0);
                    }
                    (
                        vorlage.regler_aus_makros(&m),
                        crate::audio::presets::pegel_db(
                            m[crate::audio::presets::Makro::Ausgangspegel.index()],
                        ),
                    )
                }
            };
            let s = crate::audio::Stimme::from(stimme);

            // Der Pegel geht zuerst, der Klang danach.
            //
            // Ein Preset ist beides zusammen, und ein Ringeintrag traegt nur eines.
            {
                let griff = state.audio();
                let Some(audio) = griff.as_ref() else {
                    return fehler(
                        id,
                        ErrorCode::KeinAudio,
                        state
                            .audio_fehler
                            .clone()
                            .unwrap_or_else(|| "Audio-Ausgabe läuft nicht".to_string()),
                    );
                };
                if !audio.sende(
                    SeqBefehl::StimmeGain(s, crate::audio::stimme_faktor(db)).an(adresse(seq_deck)),
                ) {
                    return fehler(
                        id,
                        ErrorCode::Ueberlastet,
                        "Befehlspuffer voll - Preset unveraendert".to_string(),
                    );
                }
            }
            state.spiegle_seq_mischung(adresse(seq_deck), |m| m.seq_stimme_gain_db[s.index()] = db);

            nachtrag = Some(Nachtrag::Seq(
                adresse(seq_deck),
                SeqNachtrag::Preset(s, vorlage.id, vorlage.art, werte),
            ));
            SeqBefehl::KlangSatz(s, vorlage.art, werte).an(adresse(seq_deck))
        }
        // Die Klaviatur. Geprueft, nicht geklemmt - dieselbe Linie wie ueberall hier.
        Command::SeqNoteAn {
            id,
            stimme,
            note,
            velocity,
            instanz,
            silbe,
            seq_deck,
        } => {
            if note > 127 {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Note {note} liegt nicht zwischen 0 und 127"),
                );
            }
            let nr = crate::audio::Stimme::from(stimme).index();
            klangbank::bleibt_dran(adresse(seq_deck).index(), nr);
            if !(1..=127).contains(&velocity) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Anschlagstaerke {velocity} liegt nicht zwischen 1 und 127"),
                );
            }
            if silbe.is_some_and(|s| !(1..=64).contains(&s)) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    "silbe liegt nicht zwischen 1 und 64".to_string(),
                );
            }
            let stimme = crate::audio::Stimme::from(stimme);
            SeqBefehl::NoteAn(stimme, note, velocity, instanz, silbe.unwrap_or(0))
                .an(adresse(seq_deck))
        }
        // Note und Nummer gehoeren zusammen: Sie bilden den Schluessel des Anschlags. Wer
        // nur eines schickt, bekommt eine Absage - still auf den alten, spurweiten
        // Schluessel zurueckzufallen hiesse, eine fremde Stimme zu beenden.
        Command::SeqNoteAus {
            id,
            stimme,
            note,
            instanz,
            seq_deck,
        } => {
            let griff = match (note, instanz) {
                (Some(note), Some(instanz)) => {
                    if note > 127 {
                        return fehler(
                            id,
                            ErrorCode::BadRequest,
                            format!("Note {note} liegt nicht zwischen 0 und 127"),
                        );
                    }
                    Some(Tastengriff { note, instanz })
                }
                (None, None) => None,
                _ => {
                    return fehler(
                        id,
                        ErrorCode::BadRequest,
                        "seqNoteAus braucht note und instanz zusammen oder gar nicht".to_string(),
                    );
                }
            };
            SeqBefehl::NoteAus(crate::audio::Stimme::from(stimme), griff).an(adresse(seq_deck))
        }
        // Die freie Aufnahme wird in `bediene` abgefangen: Ihr Zustand gehört der
        // Verbindung, und diese Funktion kennt nur das Gerät. Hier steht sie nur der
        // Vollständigkeit halber — wie `ping` ganz oben.
        Command::SeqAufnahme { .. } => return Event::Ok { id },
        // Ein Regler des Klangs. Der Name wird geprueft, nichtendliche Werte werden
        // abgewiesen.
        Command::SeqKlangParam {
            id,
            stimme,
            param,
            wert,
            seq_deck,
        } => {
            let Some(p) = crate::audio::KlangParam::von_name(&param) else {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!(
                        "unbekannter Regler {param:?} - erlaubt sind {}",
                        crate::audio::KlangParam::erlaubte_namen()
                    ),
                );
            };
            if !wert.is_finite() {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("{param} braucht eine endliche Zahl"),
                );
            }
            let wert = p.kanonisch(wert);
            let s = crate::audio::Stimme::from(stimme);
            nachtrag = Some(Nachtrag::Seq(
                adresse(seq_deck),
                SeqNachtrag::KlangParam(s, p, wert),
            ));
            SeqBefehl::KlangParam(s, p, wert).an(adresse(seq_deck))
        }
        // Ein Regler einer Gerätestimme: sofort live, nichts ins Projekt. Geprüft gegen
        // die Klangart, die der Spiegel für die Stimme führt; die Tafel begrenzt den Wert,
        // wie sie es in der Tat `geraetWerte` tut.
        Command::SeqGeraetParam {
            id,
            stimme,
            param,
            wert,
            seq_deck,
            stimmen,
            griff,
            fahrt_aus,
            fahrt_aus_platz,
        } => {
            // „Fahrt aus“ gilt nur am Loslassen, mit dem Muster der Bahn.
            let fahrt_aus = if fahrt_aus && griff == Some(false) {
                crate::commands::FahrtAus::im_muster(fahrt_aus_platz)
            } else {
                crate::commands::FahrtAus::NEIN
            };
            let (arten, _, _) = state.seq(adresse(seq_deck)).seq_klangstand();
            let mut maske = 0u64;
            let mut ziel: Option<(u8, f32)> = None;
            for wahl in std::iter::once(stimme).chain(stimmen.unwrap_or_default()) {
                let s = crate::audio::Stimme::from(wahl);
                let Some(crate::audio::Klangart::Geraet(g)) = arten.get(s.index()).copied() else {
                    return fehler(
                        id,
                        ErrorCode::BadRequest,
                        format!(
                            "Stimme {} trägt keine Gerätestimme; seqGeraetParam gilt nur für die Stimmen der Beatgeräte ({})",
                            s.index() + 1,
                            geraete_namen()
                        ),
                    );
                };
                match crate::audio::geraete::wert_pruefen(g, &param, f64::from(wert)) {
                    Ok((index, gueltig, _)) => {
                        // Wer die Klangbank umstellt, hört sie gleich.
                        crate::audio::geraete::bank_des_reglers(&param, f64::from(gueltig))
                            .into_iter()
                            .for_each(klangbank::wuensche);
                        if ziel.is_some_and(|z| z != (index, gueltig)) {
                            return fehler(
                                id,
                                ErrorCode::BadRequest,
                                format!(
                                    "{param} liegt bei diesen Stimmen an verschiedenen Plätzen oder Bereichen; ein Befehl je Platz"
                                ),
                            );
                        }
                        ziel = Some((index, gueltig));
                        maske |= 1u64.checked_shl(s.index() as u32).unwrap_or(0);
                    }
                    Err(satz) => return fehler(id, ErrorCode::BadRequest, satz),
                }
            }
            let Some((index, gueltig)) = ziel else {
                return fehler(id, ErrorCode::BadRequest, "Keine Stimme genannt".into());
            };
            if maske.count_ones() == 1 && griff.is_none() {
                SeqBefehl::GeraetParam(crate::audio::Stimme::from(stimme), index, gueltig)
                    .an(adresse(seq_deck))
            } else {
                SeqBefehl::GeraetParamMaske {
                    maske,
                    index,
                    wert: gueltig,
                    griff,
                    fahrt_aus,
                }
                .an(adresse(seq_deck))
            }
        }
        // Ein Werkspreset vorweg hören: derselbe Satz, den der Folger nach der Tat
        // `geraetPreset` schickte — Werte und Pegel aus dem Katalog, die Saat der geladenen
        // Stimme —, nur für Stimmen, die an dieser Adresse mit derselben Gerätestimme geladen
        // sind. Nichts ins Projekt, keine Neuplanung.
        Command::SeqGeraetPresetLive {
            id,
            art,
            preset,
            rollen,
            seq_deck,
        } => match preset_live_satz(state, &art, &preset, &rollen, adresse(seq_deck)) {
            Ok(Some(satz)) => {
                for e in satz.gueltige() {
                    crate::audio::geraete::wuensche_bank(e.art, &e.werte);
                }
                SeqBefehl::GeraetSatz(Box::new(satz)).an(adresse(seq_deck))
            }
            Ok(None) => return Event::Ok { id },
            Err(satz) => return fehler(id, ErrorCode::BadRequest, satz),
        },
        // Eine Schnipselgrenze unter der Hand: dieselbe Welle mit neuen Grenzen in den Ring. Der Spiegel behält die
        // Fassung des Projekts; die Tat beim Loslassen setzt sie über den Folger neu.
        Command::SeqGeraetSchnipsel {
            id,
            stimme,
            schnipsel,
            seq_deck,
        } => {
            let s = crate::audio::Stimme::from(stimme);
            let geladen = &state.seq(adresse(seq_deck)).seq_clip_tracks()[s.index()];
            let neu = geladen.as_ref().and_then(|track| {
                crate::audio::geraete::kokytos_gut::mit_grenzen(track, &schnipsel)
            });
            match neu {
                Some(track) => SeqBefehl::Clip(s, Some(track)).an(adresse(seq_deck)),
                None => {
                    return fehler(
                        id,
                        ErrorCode::BadRequest,
                        format!(
                            "An Stimme {} liegt keine Aufnahme mit Schnipseln",
                            s.index() + 1
                        ),
                    );
                }
            }
        }
        // Ein Regler des Mix: sofort live, nichts ins Projekt. Geprüft, nicht geklemmt — die Kennung
        // gegen die Tafeln, der Wert gegen ihren Bereich.
        Command::SeqMixRegler {
            regler,
            wert,
            stimme,
            stimmen,
            seq_deck,
            start,
            griff,
            fahrt_aus,
            fahrt_aus_platz,
            ..
        } => {
            use crate::audio::{GriffStart, MixBefehl, MixKennung, MixSpurwert};
            let Some((art, tafel)) = crate::audio::mix_kennung_aufloesen(&regler) else {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Unbekannter Mix-Regler {regler}"),
                );
            };
            if art != MixKennung::DuckQuelle
                && (!wert.is_finite() || !(tafel.min..=tafel.max).contains(&wert))
            {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!(
                        "{regler} = {wert} liegt ausserhalb {} bis {} {}",
                        tafel.min, tafel.max, tafel.einheit
                    ),
                );
            }
            // Im Takt wartet nur die Stellung des Clubfilters.
            let raster = match start {
                GriffStart::Sofort => None,
                GriffStart::Schlag => Some(1),
                GriffStart::Takt => Some(4),
            };
            if raster.is_some() && regler != "clubfilter.position" {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!(
                        "{regler} wartet nicht auf den Takt; start gibt es nur für clubfilter.position"
                    ),
                );
            }
            // Die Hand an einem Regler, den ein Muster fahren kann.
            let fahrbar = crate::audio::clubfahrt_platz(&regler);
            if (griff.is_some() || fahrt_aus) && fahrbar.is_none() {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!(
                        "{regler} trägt keine Fahrt; griff und fahrtAus gibt es nur für clubfilter.position und clubfilter.resonanz"
                    ),
                );
            }
            let aus = if fahrt_aus && griff == Some(false) {
                crate::commands::FahrtAus::im_muster(fahrt_aus_platz)
            } else {
                crate::commands::FahrtAus::NEIN
            };
            // Der Zug eines ganzen Geräts: derselbe Wert an mehrere Stimmen, ein Eintrag im Ring.
            let maske = stimme.and_then(|s| stimmen_maske(s, stimmen.as_deref()));
            let stimme = stimme.map(crate::audio::Stimme::from);
            let befehl = match (art, maske) {
                (MixKennung::Tafel(baustein, index), None) => {
                    SeqBefehl::Mix(match (raster, fahrbar) {
                        (Some(schlaege), _) => MixBefehl::StellungAb(schlaege, wert),
                        (None, Some(platz)) => MixBefehl::Clubgriff(platz, wert, griff, aus),
                        (None, None) => MixBefehl::Regler(baustein, index, wert),
                    })
                }
                (MixKennung::DuckQuelle, None) => SeqBefehl::Mix(MixBefehl::DuckQuelle(stimme)),
                (MixKennung::Tafel(..) | MixKennung::DuckQuelle, Some(_)) => {
                    return fehler(
                        id,
                        ErrorCode::BadRequest,
                        format!("{regler} gilt nicht je Stimme; das Feld stimmen passt hier nicht"),
                    );
                }
                (MixKennung::DuckTiefe, None) => SeqBefehl::Mix(MixBefehl::DuckTiefe(stimme, wert)),
                (MixKennung::DuckTiefe, Some(maske)) => SeqBefehl::MixMaske {
                    maske,
                    was: MixSpurwert::DuckTiefe,
                    wert,
                },
                (MixKennung::Spur(was), Some(maske)) => SeqBefehl::MixMaske { maske, was, wert },
                (MixKennung::Spur(was), None) => {
                    let Some(s) = stimme else {
                        return fehler(
                            id,
                            ErrorCode::BadRequest,
                            format!("{regler} braucht eine Stimme"),
                        );
                    };
                    SeqBefehl::Mix(was.befehl(s, wert))
                }
            };
            befehl.an(adresse(seq_deck))
        }
        // Ein Wert einer laufenden Effektfolge: Der Steuerpfad löst Kennung und Parameter auf, prüft und legt einen
        // Ringbefehl mit der Baurevision der Folge ab; das Register spiegelt den Wert.
        Command::EffektParam {
            ziel,
            effekt,
            param,
            wert,
            revision,
            griff,
            ..
        } => {
            return match super::effektfolgen::live_wert(
                state, ziel, &effekt, &param, wert, revision, griff,
            ) {
                Ok(()) => Event::Ok { id },
                Err((code, satz)) => fehler(id, code, satz),
            };
        }
        // Die Summenkette an oder aus. Im Lauf blendet die Kette selbst: erst warm, dann 20 ms vom trockenen
        // Weg auf sie und zurück; bei stillem Eingang sofort.
        Command::SeqSummeAktiv { an, seq_deck, .. } => {
            SeqBefehl::Mix(crate::audio::MixBefehl::SummeAktiv(an)).an(adresse(seq_deck))
        }
        // Ein Preset der Summenkette, nach Namen; im Ringbuffer seine Nummer.
        Command::SeqSummePreset {
            preset, seq_deck, ..
        } => {
            let Some(nummer) = crate::audio::SUMME_PRESETS
                .iter()
                .position(|name| *name == preset.as_str())
            else {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Unbekanntes Summen-Preset {preset}; es gibt sauber, dicht und hart"),
                );
            };
            SeqBefehl::Mix(crate::audio::MixBefehl::SummePreset(nummer as u8)).an(adresse(seq_deck))
        }
        // Geprüft, nicht geklemmt — dieselbe Linie wie überall hier: Ein still
        // zurechtgebogener Wert liesse die Oberfläche Reihen zeigen, die die Engine gar
        // nicht hat.
        Command::SeqVoices {
            anzahl, seq_deck, ..
        } => {
            if !(1..=crate::audio::MAX_STIMMEN).contains(&usize::from(anzahl)) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!(
                        "Stimmenzahl {anzahl} liegt nicht zwischen 1 und {}",
                        crate::audio::MAX_STIMMEN
                    ),
                );
            }
            // Und zusammen mit allen anderen Sequenzern unter der Gesamtgrenze: abgewiesen,
            // nicht geklemmt.
            if let Err(grund) = state.pruefe_spuren_gesamt(adresse(seq_deck), usize::from(anzahl)) {
                return fehler(id, ErrorCode::BadRequest, grund);
            }
            // Reicht der Platz nicht, kommt er mit.
            //
            // Angelegt wird hier, im Steuer-Pfad.
            nachtrag = Some(Nachtrag::Seq(
                adresse(seq_deck),
                SeqNachtrag::Stimmen(anzahl),
            ));
            if usize::from(anzahl) > crate::audio::STARTSPUREN {
                SeqBefehl::Spurspeicher(
                    Box::new(crate::audio::Spurspeicher::roh(usize::from(anzahl))),
                    anzahl,
                )
                .an(adresse(seq_deck))
            } else {
                SeqBefehl::StimmenZahl(anzahl).an(adresse(seq_deck))
            }
        }
        // Der Kanalzug je Stimme. Dieselben Grenzen und dieselbe Kennlinie wie am Deck
        // (`SetEq`, `SetFilter`).
        Command::SeqVoiceEq {
            stimme,
            band,
            wert,
            isolator,
            seq_deck,
            ..
        } => {
            if !wert.is_finite() || !(0.0..=1.0).contains(&wert) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("EQ-Wert {wert} liegt ausserhalb 0…1"),
                );
            }
            // Die Kurve rechnet der Steuer-Pfad, nicht der Callback. Mit den Vorgabegrenzen
            // und nicht mit denen eines Decks: Der Kanalzug einer Stimme hat keine eigene
            // Kennlinie — das waere ein zweiter Regler, nach dem niemand gefragt hat.
            let gain = dsp::knopf_zu_gain(wert, isolator, dsp::MAX_BOOST_DB, dsp::MIN_EQ_DB);
            SeqBefehl::StimmeEq(crate::audio::Stimme::from(stimme), band.into(), gain)
                .an(adresse(seq_deck))
        }
        Command::SeqVoiceFilter {
            stimme,
            stellung,
            guete,
            typ,
            seq_deck,
            ..
        } => {
            if !stellung.is_finite() || !(-1.0..=1.0).contains(&stellung) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Filterstellung {stellung} liegt ausserhalb −1…+1"),
                );
            }
            if !guete.is_finite() || !(dsp::Q_MIN..=dsp::Q_MAX).contains(&guete) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!(
                        "Güte {guete} liegt ausserhalb {:.2}…{:.1}",
                        dsp::Q_MIN,
                        dsp::Q_MAX
                    ),
                );
            }
            let voice = crate::audio::Stimme::from(stimme);
            // Traegt der Befehl eine Art, gehen zwei Befehle in den Ring —
            // dieselbe Bauart wie bei `SetEqKennlinie`. Die Art zuerst:
            // `Sweep::setze_art` deutet die stehende Stellung neu, und
            // danach soll die frische gelten.
            if let Some(t) = typ {
                let griff = state.audio();
                let Some(audio) = griff.as_ref() else {
                    return fehler(
                        id,
                        ErrorCode::KeinAudio,
                        state
                            .audio_fehler
                            .clone()
                            .unwrap_or_else(|| "Audio-Ausgabe läuft nicht".to_string()),
                    );
                };
                // Der Typ steht ausgeschrieben, sonst kann der Uebersetzer das `t.into()` nicht
                // aufloesen.
                let paar: [SeqBefehl; 2] = [
                    SeqBefehl::StimmeFilterTyp(voice, t.into()),
                    SeqBefehl::StimmeFilter(voice, stellung, guete),
                ];
                if !audio.sende_alle(paar.into_iter().map(|b| b.an(adresse(seq_deck))).collect()) {
                    return fehler(
                        id,
                        ErrorCode::Ueberlastet,
                        "Befehlspuffer voll — Filter unverändert".into(),
                    );
                }
                // Erst jetzt in den Spiegel, wie bei jedem anderen Befehl.
                if let Some(sp) = spiegel {
                    state.spiegle_seq_mischung(sp.adresse(), |m| sp.wende_an(m));
                }
                return Event::Ok { id };
            }
            SeqBefehl::StimmeFilter(voice, stellung, guete).an(adresse(seq_deck))
        }

        // ── Die Spielweise einer Stimme
        //
        // Zwei Dinge in einem Befehl, aber zwei Ringbefehle: Modus und
        // Halt sind unabhaengig, und `sustain` darf fehlen. Wo beides
        // kommt, gehen sie als Paar in den Ring — wie bei `SetEqKennlinie`
        // und `seqVoiceFilter` darueber.
        Command::SeqSpielweise {
            stimme,
            modus,
            sustain,
            seq_deck,
            ..
        } => {
            let voice = crate::audio::Stimme::from(stimme);
            // Die Umrechnung der Uebergangszeit braucht die Abtastrate des
            // laufenden Geraets. Ohne Ausgabe gibt es keine — und dann auch
            // keinen Sequenzer, der den Befehl haette.
            let griff = state.audio();
            let Some(audio) = griff.as_ref() else {
                return fehler(
                    id,
                    ErrorCode::KeinAudio,
                    state
                        .audio_fehler
                        .clone()
                        .unwrap_or_else(|| "Audio-Ausgabe läuft nicht".to_string()),
                );
            };
            let mut befehle = vec![SeqBefehl::Spielweise(
                voice,
                modus.zu_modus(audio.abtastrate),
            )];
            if let Some(sustain) = sustain {
                befehle.push(SeqBefehl::Sustain(voice, sustain));
            }
            if !audio.sende_alle(
                befehle
                    .into_iter()
                    .map(|b| b.an(adresse(seq_deck)))
                    .collect(),
            ) {
                return fehler(
                    id,
                    ErrorCode::Ueberlastet,
                    "Befehlspuffer voll — Spielweise unverändert".into(),
                );
            }
            let rate = audio.abtastrate;
            drop(griff);
            let alter = state.seq(adresse(seq_deck)).seq_spielweisen()[voice.index()];
            state.seq(adresse(seq_deck)).setze_seq_spielstand(
                voice,
                super::state::SeqSpielstand::aus_modus(
                    modus.zu_modus(rate),
                    rate,
                    sustain.unwrap_or(alter.sustain),
                ),
            );
            return Event::Ok { id };
        }

        // ── Die Ereigniszeitlinie einer Adresse anhalten
        //
        // Kein Audiobefehl: Die Zeitlinie haengt am Planungsdienst auf der
        // Steuerseite, nicht im Befehlsring. Der Callback erfaehrt das Ende
        // ueber den Planstatus und beendet klingende Instanzen mit seinem
        // naechsten Transportreset.
        Command::SeqZeitlinieStopp { seq_deck, .. } => {
            let adresse = ereignisadresse(seq_deck);
            let griff = state.audio();
            let Some(audio) = griff.as_ref() else {
                return fehler(
                    id,
                    ErrorCode::KeinAudio,
                    state
                        .audio_fehler
                        .clone()
                        .unwrap_or_else(|| "Audio-Ausgabe läuft nicht".to_string()),
                );
            };
            // Mit dem Plan fällt, wer auf seine Eins wartet; gewählt bleibt er. Vor dem Dienst: Der lässt den Melder des
            // Wartenden fallen, und dessen Begleiter wacht auf einem anderen Faden auf.
            state
                .geraete_folger
                .warten_beenden(self::adresse(seq_deck).index());
            if let Err(grund) = audio.deaktiviere_ereignisplanung(adresse) {
                return fehler(id, ErrorCode::BadRequest, grund.to_string());
            }
            // Die Clipbank der Adresse räumen. `None` lässt ihre Stimmen in 2 ms ausblenden; die Bank wartet in
            // `vorige`, bis keine mehr liest, und geht dann über `Abfall::ZeitlinienClips` hinaus — ihre Leihen fallen
            // hier auf dem Steuerpfad, nie im Callback.
            if !audio.sende(crate::commands::AudioBefehl::ZeitlinienClips(adresse, None)) {
                warn!(
                    adresse,
                    "Clipbank nach dem Stopp nicht geräumt: Befehlsring voll"
                );
            }
            let Some(stand) = audio.ereignisstand() else {
                return fehler(
                    id,
                    ErrorCode::KeinAudio,
                    "Der Planungsdienst läuft nicht".to_string(),
                );
            };
            return Event::SeqZeitlinie {
                id,
                transport_revision: 0,
                session_id: None,
                projekt: None,
                revision: None,
                muster: None,
                stream_epoche: stand.stream_epoche,
                zeitlinien_epoche: None,
                aktiv: false,
                spielend: false,
                adresse,
                quelle: "aus",
                spuren: 0,
                ereignisse: 0,
                stand: stand.into(),
                folgen: false,
                hinweise: Vec::new(),
                wartend: None,
                wartet: false,
                rest_takte: None,
            };
        }

        // Wird im Vor-Match neben der Empfangsschleife erledigt: Lesen,
        // Migrieren und Uebersetzen eines Projekts dauert und darf die
        // Verbindung nicht stauen.
        Command::MusterVorhoeren { .. } | Command::SeqZeitlinieAktivieren { .. } => {
            return Event::Ok { id };
        }

        // ── Der Send je Stimme in das Effektpaar
        //
        // Geprueft statt geklemmt, wie bei jedem Reglerwert des Sequenzers:
        // Ein stilles Zurechtbiegen liesse den Regler scheinbar stehen,
        // waehrend die Engine etwas anderes taete.
        Command::SeqVoiceSend {
            stimme,
            send,
            seq_deck,
            ..
        } => {
            if !send.is_finite() || !(0.0..=1.0).contains(&send) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Send {send} liegt ausserhalb 0…1"),
                );
            }
            SeqBefehl::StimmeSend(crate::audio::Stimme::from(stimme), send).an(adresse(seq_deck))
        }

        // ── Die Tonhoehe des Clips einer Stimme
        //
        // Geprueft statt geklemmt, wie beim Send darueber: Eine still
        // zurechtgebogene Zahl stuende im Spiegel anders als im Befehl.
        // Die Umrechnung `2^(n/12)` macht der Sequenzer selbst - derselbe
        // Setter, den auch der Offline-Render ruft.
        Command::SeqClipTonhoehe {
            stimme,
            halbtoene,
            seq_deck,
            ..
        } => {
            let grenze = crate::audio::CLIP_TONHOEHE_MAX;
            if !halbtoene.is_finite() || !(-grenze..=grenze).contains(&halbtoene) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Tonhöhe {halbtoene} liegt ausserhalb −{grenze}…+{grenze} Halbtöne"),
                );
            }
            SeqBefehl::ClipTonhoehe(crate::audio::Stimme::from(stimme), halbtoene)
                .an(adresse(seq_deck))
        }

        // ── Das Effektpaar der Stimmen
        //
        // Die Zeit rechnet der Steuer-Pfad, aus Beats und dem Tempo des Sequenzers —
        // nicht aus einem mitgeschickten `bpm` und nicht aus dem Tempo eines Decks: Der
        // Sequenzer hat genau eine Uhr, und ein Echo in ihm kann sich auf keine andere
        // beziehen. Dieselbe Aufteilung wie am Master-Slot und am Kanal-Insert; im
        // Callback wird nicht dividiert.
        Command::SeqFx {
            typ,
            beats,
            laenge,
            daempfung,
            seq_deck,
            ..
        } => {
            if !beats.is_finite() || !(0.0..=8.0).contains(&beats) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Echozeit {beats} Beats liegt ausserhalb 0…8"),
                );
            }
            if !laenge.is_finite() || !(0.0..=20.0).contains(&laenge) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Laenge {laenge} liegt ausserhalb 0…20"),
                );
            }
            if !daempfung.is_finite() || !(0.0..=1.0).contains(&daempfung) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Daempfung {daempfung} liegt ausserhalb 0…1"),
                );
            }
            crate::server::protocol::seq_fx_befehl(
                adresse(seq_deck),
                typ,
                beats,
                laenge,
                daempfung,
                seq_deck.map_or_else(
                    || state.seq_tempo(),
                    |d| state.seq(Seqadresse::Deck(d)).seq_bpm(),
                ),
            )
        }
        Command::SeqChainLength {
            laenge, seq_deck, ..
        } => {
            if usize::from(laenge) > crate::audio::KETTE_MAX {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!(
                        "Eine Kette hat höchstens {} Glieder",
                        crate::audio::KETTE_MAX
                    ),
                );
            }
            nachtrag = Some(Nachtrag::Seq(
                adresse(seq_deck),
                SeqNachtrag::KettenLaenge(laenge),
            ));
            SeqBefehl::KettenLaenge(laenge).an(adresse(seq_deck))
        }

        // ── Beat-Jump ───────────────────────────────────────
        //
        // Relative Zeigerarithmetik auf dem Beatgrid: N mal Beat-Laenge. Kein Einrasten
        // auf das Raster - der Sprung soll die Phase erhalten, und genau dafuer ist er da.
        Command::BeatJump { deck, beats, .. } => {
            if !beats.is_finite() || beats == 0.0 || beats.abs() > 65_536.0 {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Sprungweite {beats} liegt ausserhalb 1/128 … 65 536 Beats"),
                );
            }
            let Some((_anker, intervall)) = state.beatgrid(deck) else {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    "Dieses Deck hat kein Beatgrid — Analyse fehlt oder misslang".to_string(),
                );
            };
            // Die Rate des angenommenen Loads, nicht die des Callbacks — wie bei `seek`. Das Ziel bleibt relativ:
            // Das Deck rechnet es im Callback aus seiner dann aktuellen Position.
            let (rate, quelle) = befehlsrate(state, deck, state.deck_rate(deck).unwrap_or(0));
            if rate == 0 {
                return fehler(id, ErrorCode::BadRequest, "Kein Track im Deck".to_string());
            }
            rate_quelle = quelle;
            let frames = beats * intervall * f64::from(rate);
            if !frames.is_finite() || frames < i64::MIN as f64 || frames > i64::MAX as f64 {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    "Sprungweite kann nicht als Trackposition dargestellt werden".to_string(),
                );
            }
            AudioBefehl::DeckSpringeRelativ(deck, frames.round() as i64)
        }

        // ── Schleife ───────────────────────────────────────────────────
        Command::SetBeatloop { deck, beats, .. } => {
            if !beats.is_finite() || !(0.0625..=64.0).contains(&beats) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Loop-Länge {beats} liegt ausserhalb 1/16 … 64 Beats"),
                );
            }
            let Some(bericht) = state.status() else {
                return fehler(id, ErrorCode::KeinAudio, "Audio-Ausgabe läuft nicht".into());
            };
            let d = &bericht.decks[deck.index()];
            // Absagen statt raten. Position, Rate und Tempo dieses Befehls stammen aus dem Bericht des
            // Callbacks, und der beschreibt direkt nach `trackLoaded` noch das Deck davor: Die Schleife läge an der
            // Stelle des alten Tracks.
            let quelle = match bericht_zum_angenommenen_load(state, deck, d) {
                Ok(quelle) => quelle,
                Err(satz) => return fehler(id, ErrorCode::Verworfen, satz),
            };
            if !d.hat_track || d.track_rate == 0 {
                return fehler(id, ErrorCode::BadRequest, "kein Track im Deck".to_string());
            }
            rate_quelle = quelle;

            // Ein geladener Track kann immer loopen.
            //
            // Eine Funktion, die an der Trefferquote einer Analyse hängt, ist keine Funktion.
            let rate = f64::from(d.track_rate);
            let laufend = (d.loop_an && state.loop_basis(deck).is_some())
                .then_some((d.loop_von_s, d.loop_bis_s));
            let (von_s, bis_s, basis) = behalte_schleifenanfang(
                beatloop_grenzen(
                    state.beatgrid(deck),
                    d.position_s,
                    d.pitch_prozent,
                    beats,
                    state.loop_zeitbasis(),
                ),
                laufend,
                d.position_s,
            );
            // Die Basis wird beim auslösen festgehalten. Wer danach das
            // Gesamttempo verstellt, ändert die Grenzen dieser Schleife nicht
            // — also darf er auch ihre Beschriftung nicht ändern.
            nachtrag = Some(Nachtrag::LoopBasis(deck, Some(basis)));

            // Gerundet, nicht abgeschnitten: Der behaltene Anfang kommt aus Sekunden zurück und verlöre sonst je Druck
            // ein Frame.
            AudioBefehl::DeckBeatloop(
                deck,
                (von_s * rate).round() as u64,
                (bis_s * rate).round() as u64,
            )
        }
        // Der freie Bereich. Kein Beatgrid nötig — wer selbst zeigt, wo die
        // Schleife liegt, braucht niemanden, der es errät.
        Command::SetLoop {
            deck,
            von_s,
            bis_s,
            im_takt,
            ..
        } => {
            if !von_s.is_finite() || !bis_s.is_finite() || von_s < 0.0 {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Loop-Grenzen {von_s} … {bis_s} sind keine gültigen Sekunden"),
                );
            }
            if !state.hat_audio() {
                return fehler(id, ErrorCode::KeinAudio, "Audio-Ausgabe läuft nicht".into());
            }
            let Some(track) = state
                .track_info(deck)
                .filter(|t| t.frames > 0 && t.abtastrate > 0)
            else {
                return fehler(id, ErrorCode::BadRequest, "kein Track im Deck".to_string());
            };
            rate_quelle = Some((deck, track.generation, track.abtastrate));

            // Eine Mindestlänge, und zwar keine kosmetische: Eine Schleife von null Samples
            // liesse den Leseknopf auf der Stelle springen, und eine von zwei Samples erzeugt
            // ein Kreischen statt eines Tons.
            const KUERZESTE_S: f64 = 0.01;
            if bis_s - von_s < KUERZESTE_S {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!(
                        "Schleife zu kurz: {:.3} s, mindestens {KUERZESTE_S} s",
                        bis_s - von_s
                    ),
                );
            }

            // Eine freie Schleife hat keine Beat-Basis - wer selbst zeigt, wo
            // sie liegt, bekommt keine Beschriftung in Schlägen.
            let schlaege = im_takt
                .then(|| schleife_in_schlaegen(state.beatgrid(deck), von_s, bis_s))
                .flatten();
            nachtrag = Some(Nachtrag::LoopBasis(deck, schlaege));
            let rate = f64::from(track.abtastrate);
            // Nur ein laufendes Deck hat eine Lage zu halten; ein stehendes beginnt am Anfang der Schleife.
            let laeuft = || {
                state
                    .status()
                    .is_some_and(|bericht| bericht.decks[deck.index()].laeuft)
            };
            if schlaege.is_some() && laeuft() {
                AudioBefehl::DeckBeatloop(
                    deck,
                    (von_s * rate).round() as u64,
                    (bis_s * rate).round() as u64,
                )
            } else {
                AudioBefehl::DeckLoop(deck, (von_s * rate) as u64, (bis_s * rate) as u64)
            }
        }
        Command::SetLoopFrames {
            deck,
            quelle_version,
            von_frame,
            bis_frame,
            ..
        } => {
            let Some(track) = state.track_info(deck) else {
                return fehler(id, ErrorCode::BadRequest, "Kein Track im Deck".into());
            };
            if track.generation != quelle_version {
                return fehler(
                    id,
                    ErrorCode::Verworfen,
                    "Loop gehört zu einer anderen Deckquelle".into(),
                );
            }
            let minimum = u64::from(track.abtastrate).div_ceil(100);
            if von_frame >= bis_frame || bis_frame > track.frames || bis_frame - von_frame < minimum
            {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    "Framegrenzen liegen außerhalb der Quelle oder sind kürzer als 10 ms".into(),
                );
            }
            rate_quelle = Some((deck, track.generation, track.abtastrate));
            nachtrag = Some(Nachtrag::LoopBasis(deck, None));
            AudioBefehl::DeckLoop(deck, von_frame, bis_frame)
        }
        Command::ClearLoop { deck, .. } => {
            nachtrag = Some(Nachtrag::LoopBasis(deck, None));
            AudioBefehl::DeckLoopAus(deck)
        }
        Command::SetLoopNaht { deck, sanft, .. } => {
            if !state.hat_audio() {
                return fehler(id, ErrorCode::KeinAudio, "Audio-Ausgabe läuft nicht".into());
            }
            if state.track_info(deck).is_none() {
                return fehler(id, ErrorCode::BadRequest, "kein Track im Deck".into());
            }
            AudioBefehl::DeckLoopNaht(deck, sanft)
        }

        // ── Hotcues ────────────────────────────────────────────────────
        // Die Liste lebt hier im Steuer-Pfad. Der Callback erfährt von einem Cue nichts
        // weiter als eine Zielposition.
        Command::SetHotcue {
            deck,
            index,
            position_s,
            ..
        } => {
            let Some(bericht) = state.status() else {
                return fehler(id, ErrorCode::KeinAudio, "Audio-Ausgabe läuft nicht".into());
            };
            let d = &bericht.decks[deck.index()];
            if !d.hat_track {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    "kein Track im Deck — nichts zu markieren".to_string(),
                );
            }
            // „Marke → Hotcue“: eine genannte Stelle der Quelle statt der aktuellen Position.
            // Geprüft wie jede Zeitangabe — endlich, ab 0 und nicht hinter dem Ende, wenn der
            // Titel seine Länge kennt.
            let stelle = match hotcue_stelle(position_s, d.position_s, d.dauer_s) {
                Ok(s) => s,
                Err(satz) => return fehler(id, ErrorCode::BadRequest, satz),
            };
            if !state.setze_hotcue(deck, usize::from(index), Some(stelle)) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Hotcue {index} gibt es nicht"),
                );
            }
            // Marken überleben den Neustart der Engine — sonst fängt jeder, der ein Set
            // vorbereitet hat, danach von vorn an.
            merke_marken(state, deck);
            return Event::Ok { id };
        }
        Command::ClearHotcue { deck, index, .. } => {
            if !state.setze_hotcue(deck, usize::from(index), None) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Hotcue {index} gibt es nicht"),
                );
            }
            // Auch das Wegnehmen wird gemerkt: Sonst käme eine gelöschte
            // Marke beim nächsten Laden zurück.
            merke_marken(state, deck);
            return Event::Ok { id };
        }
        Command::JumpHotcue { deck, index, .. } => {
            let Some(position_s) = state.hotcue(deck, usize::from(index)) else {
                // Ein leerer Cue ist kein Fehler — er tut einfach nichts.
                return Event::Ok { id };
            };
            let Some(bericht) = state.status() else {
                return fehler(id, ErrorCode::KeinAudio, "Audio-Ausgabe läuft nicht".into());
            };
            // Die Rate des angenommenen Loads, nicht die des Callbacks — wie bei `seek`.
            let (rate, quelle) = befehlsrate(state, deck, bericht.decks[deck.index()].track_rate);
            if rate == 0 {
                return fehler(id, ErrorCode::BadRequest, "kein Track im Deck".to_string());
            }
            rate_quelle = quelle;
            // Derselbe Befehl wie jeder andere Sprung — inklusive Überblendung.
            AudioBefehl::DeckSuche(deck, (position_s * f64::from(rate)) as u64)
        }

        Command::SetFilter {
            deck,
            stellung,
            guete,
            ..
        } => {
            if !stellung.is_finite() || !(-1.0..=1.0).contains(&stellung) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Filterstellung {stellung} liegt ausserhalb −1…+1"),
                );
            }
            if !guete.is_finite() || !(dsp::Q_MIN..=dsp::Q_MAX).contains(&guete) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!(
                        "Güte {guete} liegt ausserhalb {:.2}…{:.1}",
                        dsp::Q_MIN,
                        dsp::Q_MAX
                    ),
                );
            }
            AudioBefehl::DeckFilter(deck, stellung, guete)
        }
        // Nichts zu prüfen: Die vier Arten sind ein Enum, und was nicht hineinpasst, hat
        // serde schon abgewiesen.
        Command::SetFilterTyp { deck, typ, .. } => AudioBefehl::DeckFilterTyp(deck, typ.into()),
        Command::SetCrossfader {
            position,
            kurve,
            kurve_wert,
            cut_in,
            hamster,
            ..
        } => {
            if !position.is_finite() || !(-1.0..=1.0).contains(&position) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Crossfader {position} liegt ausserhalb −1 bis +1"),
                );
            }
            // Die Formfelder werden geprüft und nicht still geklemmt — sonst stünde in der
            // gemeldeten Mischung eine andere Zahl als die geschickte, und die Oberfläche
            // zeichnete eine Kurve, die niemand eingestellt hat.
            if let Some(w) = kurve_wert
                && (!w.is_finite() || !(0.0..=1.0).contains(&w))
            {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Kurvenwert {w} liegt ausserhalb 0 bis 1"),
                );
            }
            for (seite, p) in [("links", cut_in[0]), ("rechts", cut_in[1])] {
                if !p.is_finite() || !(0.0..=dsp::CUT_IN_MAX).contains(&p) {
                    return fehler(
                        id,
                        ErrorCode::BadRequest,
                        format!(
                            "Totzone {seite} {p} liegt ausserhalb 0 bis {}",
                            dsp::CUT_IN_MAX
                        ),
                    );
                }
            }
            // Die Kurve wird hier gerechnet, nicht im Callback: `powf` pro Sample wäre teuer
            // und unnötig, weil sie sich nur bei Bewegung ändert. Das gilt für Totzone und
            // Hamster genauso — der Ring trägt genau zwei fertige Zahlen.
            let form = super::protocol::xfade_form(kurve, kurve_wert, cut_in, hamster);
            let (a, b) = dsp::gains_form(position, form);
            AudioBefehl::Crossfader { a, b }
        }
        Command::SetMasterGain { gain_db, .. } => {
            match pruefe(
                gain_db,
                MIN_MASTER_DB,
                MAX_MASTER_DB,
                "Summenlautstärke",
                "dB",
            ) {
                Ok(()) => AudioBefehl::MasterGainDb(gain_db),
                Err(meldung) => return fehler(id, ErrorCode::BadRequest, meldung),
            }
        }
        // Der Master-Isolator. Derselbe Weg wie `SetEq` am Deck: Bereich prüfen, Kennlinie
        // hier rechnen, fertigen Faktor senden.
        Command::SetMasterEq {
            band,
            wert,
            isolator,
            ..
        } => {
            if !wert.is_finite() || !(0.0..=1.0).contains(&wert) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Master-EQ-Wert {wert} liegt ausserhalb 0…1"),
                );
            }
            let gain = dsp::knopf_zu_gain(
                wert,
                isolator,
                crate::audio::master::MASTER_BOOST_DB,
                dsp::MIN_EQ_DB,
            );
            AudioBefehl::MasterEqGain(band.into(), gain)
        }
        // Der Master-Filter. Dieselben Grenzen wie am Deck; die Art hat serde schon
        // geprüft, sie ist ein Enum.
        Command::SetMasterFilter {
            stellung,
            guete,
            typ,
            ..
        } => {
            if !stellung.is_finite() || !(-1.0..=1.0).contains(&stellung) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Master-Filterstellung {stellung} liegt ausserhalb −1…+1"),
                );
            }
            if !guete.is_finite() || !(dsp::Q_MIN..=dsp::Q_MAX).contains(&guete) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!(
                        "Güte {guete} liegt ausserhalb {:.2}…{:.1}",
                        dsp::Q_MIN,
                        dsp::Q_MAX
                    ),
                );
            }
            AudioBefehl::MasterFilter(typ.into(), stellung, guete)
        }
        // Der Limiter. Geprüft und nicht geklemmt: Wer eine Stufe schickt, die es nicht
        // gibt, soll es erfahren — sonst stünde im Spiegel eine andere Zahl als am Regler.
        Command::SetLimiter { stufe, .. } => {
            let max = crate::audio::master::LIMITER_STUFEN_DB.len() as u8;
            if stufe > max {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Limiter-Stufe {stufe} liegt ausserhalb von 0 bis {max}"),
                );
            }
            AudioBefehl::LimiterSetzen(stufe)
        }
        Command::ResetPeaks { .. } => AudioBefehl::PegelZuruecksetzen,
        Command::SetMasterAusgang {
            modus,
            drive_db,
            qualitaet,
            ..
        } => {
            if !drive_db.is_finite() || !(0.0..=24.0).contains(&drive_db) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    "Master-Drive liegt zwischen 0 und +24 dB".to_string(),
                );
            }
            AudioBefehl::MasterAusgang(modus, dsp::db_zu_linear(drive_db), qualitaet)
        }

        // ── Sequenzer ──────────────────────────────────────────────────
        Command::SeqStart { seq_deck, .. } => {
            // Das Raster ohne Projekt kennt keinen Bedarf; jede geladene Stimme kann darin Schritte haben.
            (0..crate::audio::MAX_STIMMEN)
                .for_each(|i| klangbank::bleibt_dran(adresse(seq_deck).index(), i));
            SeqBefehl::Start.an(adresse(seq_deck))
        }
        Command::SeqStop { seq_deck, .. } => SeqBefehl::Stop.an(adresse(seq_deck)),
        Command::SeqBpm { bpm, seq_deck, .. } => {
            if !bpm.is_finite() || !(40.0..=220.0).contains(&bpm) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Sequenzer-Tempo {bpm} liegt ausserhalb 40…220 BPM"),
                );
            }
            nachtrag = Some(Nachtrag::Seq(adresse(seq_deck), SeqNachtrag::Bpm(bpm)));
            SeqBefehl::Bpm(bpm).an(adresse(seq_deck))
        }
        Command::SeqGain {
            gain_db, seq_deck, ..
        } => {
            match pruefe(
                gain_db,
                MIN_GAIN_DB,
                MAX_GAIN_DB,
                "Sequenzer-Lautstärke",
                "dB",
            ) {
                Ok(()) => {
                    if seq_deck.is_none() {
                        nachtrag = Some(Nachtrag::Hoerpegel);
                    }
                    SeqBefehl::GainDb(gain_db).an(adresse(seq_deck))
                }
                Err(meldung) => return fehler(id, ErrorCode::BadRequest, meldung),
            }
        }
        // ── Swing und Humanize
        //
        // Geprüft, nicht geklemmt — dieselbe Linie wie überall hier. Und der
        // Spiegel wird erst nach der Prüfung gestellt: Ein abgewiesener Wert
        // darf die gemeldete Stellung nicht verstellen.
        Command::SeqSwing {
            anteil, seq_deck, ..
        } => {
            match pruefe(
                anteil,
                crate::audio::SWING_VORGABE,
                crate::audio::SWING_MAX,
                "Swing",
                "",
            ) {
                Ok(()) => {
                    state.seq(adresse(seq_deck)).setze_seq_swing(anteil);
                    // Der Callback bekommt den fertigen Faktor `2s − 1` —
                    // dieselbe Aufteilung wie beim Stimmenpegel.
                    SeqBefehl::Swing(state.seq(adresse(seq_deck)).seq_groove().swing_faktor())
                        .an(adresse(seq_deck))
                }
                Err(meldung) => return fehler(id, ErrorCode::BadRequest, meldung),
            }
        }
        Command::SeqHumanize {
            ms,
            velocity,
            seq_deck,
            ..
        } => {
            if let Err(meldung) = pruefe(
                ms,
                0.0,
                crate::audio::HUMANIZE_MS_MAX,
                "Humanize-Zeit",
                "ms",
            ) {
                return fehler(id, ErrorCode::BadRequest, meldung);
            }
            match pruefe(
                velocity,
                0.0,
                crate::audio::HUMANIZE_VELOCITY_MAX,
                "Humanize-Anschlag",
                "",
            ) {
                Ok(()) => {
                    state
                        .seq(adresse(seq_deck))
                        .setze_seq_humanize(ms, velocity);
                    SeqBefehl::Humanize(ms, velocity).an(adresse(seq_deck))
                }
                Err(meldung) => return fehler(id, ErrorCode::BadRequest, meldung),
            }
        }
        // Auf welchen Kanal der Sequenzer geht.
        //
        // Geprüft, nicht geklemmt — dieselbe Linie wie überall hier: Ein
        // still auf Kanal 1 zurechtgebogenes „Kanal 5“ liesse die Oberfläche
        // eine Zuweisung anzeigen, die die Engine gar nicht hat.
        Command::SeqZiel { deck, .. } => {
            if let Some(d) = deck {
                let aktiv = state.aktive_kanaele();
                if d.index() >= aktiv {
                    return fehler(
                        id,
                        ErrorCode::BadRequest,
                        format!("Kanal {} gibt es nicht — es laufen {aktiv}", d.nummer()),
                    );
                }
            }
            // Bleibt global: Der Ausgabekanal ist eine Sache des globalen Sequenzers; der
            // eines Decks geht durch den Kanalzug seines Decks. Deshalb traegt `seqZiel` kein
            // `seqDeck`.
            SeqBefehl::Ziel(deck).an(Seqadresse::Global)
        }
        Command::SeqStimmeGain {
            stimme,
            gain_db,
            seq_deck,
            stimmen,
            fahrt_aus,
            fahrt_aus_platz,
            griff,
            ..
        } => {
            // „Fahrt aus“ mit dem Muster der Pegelbahn.
            let fahrt_aus = if fahrt_aus {
                crate::commands::FahrtAus::im_muster(fahrt_aus_platz)
            } else {
                crate::commands::FahrtAus::NEIN
            };
            // Geprüft, nicht geklemmt — dieselbe Linie wie überall hier: Ein
            // stilles Zurechtbiegen liesse den Regler auf einem Wert stehen,
            // den die Engine gar nicht hat.
            match pruefe(
                gain_db,
                crate::audio::STIMME_MIN_DB,
                crate::audio::STIMME_MAX_DB,
                "Stimmenpegel",
                "dB",
            ) {
                // Die Umrechnung macht der Steuer-Pfad: `powf` je Sample wäre teuer und unnötig.
                // `stimme_faktor` bildet den untersten Anschlag auf exakt null ab — ein
                // zugezogener Fader soll schweigen, nicht bei 0,001 stehen bleiben.
                Ok(()) => {
                    let faktor = crate::audio::stimme_faktor(gain_db);
                    // Das Ende eines Pegelzugs mit „Fahrt aus“ geht immer als Maske, ebenso ein Pegel mit Griff.
                    let einzeln = || {
                        1u64.checked_shl(crate::audio::Stimme::from(stimme).index() as u32)
                            .unwrap_or(0)
                    };
                    match stimmen_maske(stimme, stimmen.as_deref()) {
                        Some(maske) => SeqBefehl::StimmeGainMaske {
                            maske,
                            faktor,
                            fahrt_aus,
                            griff,
                        },
                        None if fahrt_aus.an() || griff.is_some() => SeqBefehl::StimmeGainMaske {
                            maske: einzeln(),
                            faktor,
                            fahrt_aus,
                            griff,
                        },
                        None => SeqBefehl::StimmeGain(stimme.into(), faktor),
                    }
                    .an(adresse(seq_deck))
                }
                Err(meldung) => return fehler(id, ErrorCode::BadRequest, meldung),
            }
        }
        Command::SeqStep {
            stimme,
            schritt,
            an,
            seq_deck,
            ..
        } => {
            // Das Muster wird an zwei Stellen geführt: hier für den Statusbericht, im Callback
            // für den Klang. Beide bekommen denselben Befehl — ein Lock im Audio-Thread wäre
            // verboten.
            if !state.seq(adresse(seq_deck)).setze_seq_schritt(
                stimme.into(),
                usize::from(schritt),
                an,
            ) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Schritt {schritt} gibt es nicht"),
                );
            }
            SeqBefehl::Schritt(stimme.into(), schritt, an).an(adresse(seq_deck))
        }
        Command::SeqClear { slot, seq_deck, .. } => {
            // Der Platz wird hier aufgelöst, nicht im Callback: Fehlt das Feld, ist der
            // bearbeitete gemeint. Der Audio-Pfad bekommt eine Zahl und keine Frage — dieselbe
            // Aufteilung wie beim Klemmen der Stimmenzahl.
            let platz = match slot {
                None => state.seq(adresse(seq_deck)).seq_platz(),
                Some(s) if usize::from(s) < crate::audio::SLOTS => usize::from(s),
                Some(s) => {
                    return fehler(
                        id,
                        ErrorCode::BadRequest,
                        format!(
                            "Muster-Platz {s} gibt es nicht — es sind {}",
                            crate::audio::SLOTS
                        ),
                    );
                }
            };
            state.seq(adresse(seq_deck)).leere_seq_muster(platz);
            SeqBefehl::Leeren(platz as u8).an(adresse(seq_deck))
        }
        Command::SeqSlotCopy {
            von,
            nach,
            seq_deck,
            ..
        } => {
            let plaetze = crate::audio::SLOTS;
            if usize::from(von) >= plaetze || usize::from(nach) >= plaetze {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Muster-Platz {von} oder {nach} gibt es nicht — es sind {plaetze}"),
                );
            }
            if von == nach {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    "Ein Platz auf sich selbst kopiert bleibt derselbe Platz".to_string(),
                );
            }
            state
                .seq(adresse(seq_deck))
                .kopiere_seq_platz(usize::from(von), usize::from(nach));
            SeqBefehl::PlatzKopie(von, nach).an(adresse(seq_deck))
        }
        Command::SeqNote { note, seq_deck, .. } => {
            if !(crate::audio::MIN_NOTE..=crate::audio::MAX_NOTE).contains(&note) {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!(
                        "Note {note} liegt ausserhalb {}…{}",
                        crate::audio::MIN_NOTE,
                        crate::audio::MAX_NOTE
                    ),
                );
            }
            // Der Regler setzt alle Schritte, und der Spiegel muss es mitmachen.
            nachtrag = Some(Nachtrag::Seq(
                adresse(seq_deck),
                SeqNachtrag::NoteAlle(note),
            ));
            SeqBefehl::Note(note).an(adresse(seq_deck))
        }
        Command::SeqDelete { name, .. } => {
            return match crate::muster::loesche(&name) {
                Ok(_) => muster_liste(id),
                Err(e) => fehler(id, ErrorCode::BadRequest, e),
            };
        }
        Command::SeqSave { name, seq_deck, .. } => {
            return match crate::muster::speichere(state, &name, adresse(seq_deck)) {
                // Nach dem Speichern gleich die neue Liste — die Oberfläche
                // soll den frischen Namen sofort sehen.
                Ok(()) => muster_liste(id),
                Err(e) => fehler(id, ErrorCode::BadRequest, e),
            };
        }
        // ── Aufnahme ───────────────────────────────────────────────────
        Command::RecStart { name, quelle, .. } => {
            let sauber = name.trim();
            if sauber.is_empty() {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    "Der Dateiname darf nicht leer sein".to_string(),
                );
            }
            // Pfadanteile aus dem Namen entfernen: Der Name darf nur eine
            // Datei im Aufnahmeordner bestimmen, kein Verzeichnis wechseln.
            let dateiname = std::path::Path::new(sauber)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if dateiname.is_empty() {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    "Ungültiger Dateiname".to_string(),
                );
            }
            // `file_name()` nimmt Pfadanteile weg — mehr nicht.
            let stamm = dateiname
                .rsplit_once('.')
                .map_or(dateiname.as_str(), |(v, _)| v)
                .to_ascii_uppercase();
            const GERAETE: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "COM1", "LPT1"];
            if dateiname.chars().any(|c| c.is_control())
                || dateiname.contains([':', '<', '>', '"', '|', '?', '*'])
                || GERAETE.contains(&stamm.as_str())
            {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    "Der Name enthält Zeichen, die Windows anders versteht, als es aussieht"
                        .to_string(),
                );
            }
            let mit_endung = if dateiname.to_lowercase().ends_with(".wav") {
                dateiname
            } else {
                format!("{dateiname}.wav")
            };
            // Die Ordnerregel steht an einer Stelle (`server::aufnahmen::ordner`), weil `GET
            // /aufnahmen` sie ebenfalls braucht: Zwei Fassungen hiessen, dass die Liste einen
            // anderen Ordner zeigt als den, in den aufgenommen wird.
            let ziel = crate::server::aufnahmen::ordner().join(mit_endung);
            return match state.starte_aufnahmen_mit_kennung(&ziel, quelle) {
                Ok(aufnahme_id) => {
                    // Der Start gehoert ins Protokoll wie das Ende, und die Quelle steht dabei.
                    info!(
                        datei = %ziel.display(),
                        quelle = ?quelle,
                        "Aufnahme gestartet"
                    );
                    let mut pfade = Vec::new();
                    if quelle.mit_master() {
                        pfade.push(ziel.display().to_string());
                    }
                    if quelle.mit_mikrofon() {
                        pfade.push(crate::aufnahme::mikro_pfad(&ziel).display().to_string());
                    }
                    if quelle.mit_rechner() {
                        pfade.push(crate::aufnahme::rechner_pfad(&ziel).display().to_string());
                    }
                    Event::AufnahmeGestartet {
                        id,
                        aufnahme_id,
                        pfade,
                    }
                }
                Err(e) => fehler(id, ErrorCode::BadRequest, e),
            };
        }
        Command::SeqFill {
            stimme,
            jeder,
            versatz,
            seq_deck,
            ..
        } => {
            // Die Rechnung steht in `muster.rs` und ist dort ohne Engine geprueft. Hier wird
            // sie nur in Befehle uebersetzt - ueber den Ringbuffer, nie durch Zugriff auf den
            // Audiozustand.
            let stimme: crate::audio::Stimme = stimme.into();
            let reihe = crate::muster::fuellung(jeder, versatz);
            let griff = state.audio();
            let Some(audio) = griff.as_ref() else {
                return fehler(
                    id,
                    ErrorCode::KeinAudio,
                    "Audio-Ausgabe laeuft nicht".to_string(),
                );
            };
            for (schritt, an) in reihe.iter().enumerate() {
                if !audio
                    .sende(SeqBefehl::Schritt(stimme, schritt as u8, *an).an(adresse(seq_deck)))
                {
                    return fehler(
                        id,
                        ErrorCode::Ueberlastet,
                        "Befehlspuffer voll - Fuellung nur teilweise gesetzt".to_string(),
                    );
                }
                // Erst jetzt: geprueft und im Ring.
                state
                    .seq(adresse(seq_deck))
                    .setze_seq_schritt(stimme, schritt, *an);
            }
            return Event::Ok { id };
        }
        Command::SeqCopy {
            von,
            nach,
            seq_deck,
            ..
        } => {
            if von == nach {
                // Kein Fehler, aber auch keine Arbeit: Eine Stimme auf sich
                // selbst zu kopieren ist ein Klick zu viel, kein Unglueck.
                return Event::Ok { id };
            }
            let (von, nach): (crate::audio::Stimme, crate::audio::Stimme) =
                (von.into(), nach.into());
            let quelle = state.seq(adresse(seq_deck)).seq_muster()[von.index()];
            let griff = state.audio();
            let Some(audio) = griff.as_ref() else {
                return fehler(
                    id,
                    ErrorCode::KeinAudio,
                    "Audio-Ausgabe laeuft nicht".to_string(),
                );
            };
            for (schritt, an) in quelle.iter().enumerate() {
                if !audio.sende(SeqBefehl::Schritt(nach, schritt as u8, *an).an(adresse(seq_deck)))
                {
                    return fehler(
                        id,
                        ErrorCode::Ueberlastet,
                        "Befehlspuffer voll - nur teilweise kopiert".to_string(),
                    );
                }
                // Erst jetzt: geprueft und im Ring - wie bei seqFill daneben.
                state
                    .seq(adresse(seq_deck))
                    .setze_seq_schritt(nach, schritt, *an);
            }
            return Event::Ok { id };
        }
        Command::RecMark { .. } => {
            // Zeit aus dem Frame-Zaehler der Aufnahme, nicht aus der Uhr:
            // Die Aufnahme ist die Zeitbasis, gegen die die Marke spaeter
            // gelesen wird. Siehe `aufnahme::zeitstempel`.
            let laufende = state.laufende_aufnahmen();
            if laufende.is_empty() {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    "Es laeuft keine Aufnahme".to_string(),
                );
            }

            // Was gerade laeuft, in Deckreihenfolge.
            let mut teile: Vec<String> = state
                .track_infos()
                .into_iter()
                .map(|(deck, info)| format!("Deck {}: {}", deck.kurz().to_uppercase(), info.name))
                .collect();
            teile.sort();
            let was = if teile.is_empty() {
                "(kein Track)".to_string()
            } else {
                teile.join(" \u{b7} ")
            };

            // Gemeldet wird der erste Grund; geschrieben wird trotzdem, was noch geht, denn
            // eine halbe Markenliste ist mehr wert als keine.
            let mut misslungen: Option<String> = None;
            for (pfad, frames, rate) in laufende {
                match crate::aufnahme::schreibe_marke(&pfad, frames, rate, &was) {
                    Ok(ziel) => info!(datei = %ziel.display(), was, "Marke gesetzt"),
                    Err(e) => {
                        misslungen.get_or_insert(format!(
                            "Marke fuer {} nicht geschrieben: {e}",
                            pfad.display()
                        ));
                    }
                }
            }
            return match misslungen {
                None => Event::Ok { id },
                Some(grund) => fehler(id, ErrorCode::BadRequest, grund),
            };
        }
        Command::RecStop { aufnahme_id, .. } => {
            return match state.beende_aufnahmen_mit_pruefung(aufnahme_id) {
                Ok((aufnahme_id, pfade, pruefungen)) => {
                    super::aufnahme_pruefung::starte(state, aufnahme_id, pruefungen);
                    for pfad in &pfade {
                        info!(datei = %pfad, "Aufnahme beendet");
                    }
                    Event::AufnahmeGestoppt {
                        id,
                        aufnahme_id,
                        pfade,
                    }
                }
                Err(e) => fehler(id, ErrorCode::BadRequest, e),
            };
        }

        // ── Einen Export abbrechen
        //
        // Die Quittung geht sofort. Die Arbeit läuft kooperativ aus, ihr Budget wird erst mit ihrem
        // wirklichen Ende frei.
        Command::ExportAbbrechen { export_id, .. } => {
            let ergebnis = state
                .exporte()
                .abbrechen(export_id, Abbruchgrund::Ausdruecklich);
            return Event::ExportAbbruch {
                id,
                export_id,
                ergebnis: ergebnis.wort(),
            };
        }

        // ── Engine beenden ─────────────────────────────────────────────
        Command::Beenden { .. } => {
            // Zuerst die Aufnahmen, dann die Antwort, dann der Auslöser.
            //
            // `beende_aufnahmen()` ist synchron: Es hält den Abgriff im Callback an und wartet
            // auf den Schreib-Thread.
            match state.bereite_beenden_vor() {
                Ok(pfade) => {
                    for pfad in &pfade {
                        info!(datei = %pfad, "Aufnahme vor dem Beenden geschlossen");
                    }
                }
                // Timeout oder Schreibfehler ist kein "keine Aufnahme".
                // Ohne echten Abschluss weder Exporte noch Engine beenden.
                Err(grund) => return fehler(id, ErrorCode::BadRequest, grund),
            }
            // Endet die Engine, enden ihre Exporte: Sie werden abgebrochen — ohne Teil-Datei, wie bei jedem
            // Abbruch — und sagen es allen Verbindungen (`engineEnde`). Der Prozess wartet beim Herunterfahren auf
            // seine Arbeitsthreads (tokio, `Runtime::drop`): Ein Export, der die Fahne gesehen hat, räumt seine
            // Datei weg und kehrt zurück, statt eine halbe zu hinterlassen.
            let abgebrochen = state.exporte_beenden();
            if abgebrochen > 0 {
                info!(abgebrochen, "Exporte vor dem Beenden abgebrochen");
            }
            info!("beendet auf Befehl");
            // Auslösen, bevor die Antwort geschrieben ist — deshalb wartet
            // `schlusssignal()` in main.rs danach noch einen kurzen Nachlauf ab.
            // Der Alternativweg wäre, den Befehl wie `loadTrack` aus der
            // Schleife heraus zu behandeln; das zerrisse aber die Protokoll-
            // logik, die bewusst ohne Socket testbar bleibt.
            state.beenden_anfordern();
            return Event::Ok { id };
        }

        Command::LibScan { .. } => {
            return fehler(
                id,
                ErrorCode::BadRequest,
                "libScan wird gesondert verarbeitet".to_string(),
            );
        }
        Command::LibAnalyse { .. } => {
            return fehler(
                id,
                ErrorCode::BadRequest,
                "libAnalyse wird gesondert verarbeitet".to_string(),
            );
        }
        Command::LibAnalyseStop { lauf, .. } => {
            // Kein `badRequest`, wenn gerade nichts laeuft. Ein Fehler dafuer waere eine
            // Falschmeldung.
            if !state.stapel_abbrechen_wenn(lauf) {
                return fehler(
                    id,
                    ErrorCode::Verworfen,
                    "Der genannte Analyselauf ist überholt; sein Nachfolger wird nicht abgebrochen"
                        .into(),
                );
            }
            return Event::Ok { id };
        }
        Command::SchnittSpielen { .. } => {
            return fehler(
                id,
                ErrorCode::BadRequest,
                "schnittSpielen wird gesondert verarbeitet".to_string(),
            );
        }
        // Hier, nicht daneben. `schnittSpielen` läuft gesondert, weil es dekodiert und
        // dafür einen Job-Platz braucht; `schnittWerte` liest keine Datei und rechnet nur
        // — es gehört in die Schleife wie jeder andere kurze Befehl.
        Command::SchnittWerte {
            spuren, master_db, ..
        } => {
            return schnitt_werte(state, id, spuren, master_db);
        }
        Command::SchnittSpurLive {
            spur,
            db,
            pan,
            kette,
            hand,
            hand_los,
            master_db,
            ..
        } => {
            let werte = crate::schnitt_live::LiveWerte {
                // Eine nicht endliche Zahl bleibt eine (die Tafel weist sie mit Satz ab).
                gain: db.map(|d| {
                    if d.is_finite() {
                        crate::schnitt::db_zu_linear_bounce(d)
                    } else {
                        f32::NAN
                    }
                }),
                pan,
                kette: kette.map(Into::into),
                hand: match (hand, hand_los) {
                    (Some(h), _) => Some(Some(h)),
                    (None, true) => Some(None),
                    (None, false) => None,
                },
            };
            return schnitt_spur_live(state, id, spur, werte, master_db);
        }
        Command::SchnittBasisWerte {
            spuren, master_db, ..
        } => return schnitt_basis_werte(state, id, spuren, master_db),
        Command::SchnittTransport {
            aktion,
            takt,
            von,
            bis,
            ..
        } => {
            return schnitt_transport(state, id, aktion, takt, von, bis);
        }
        Command::SchnittEntladen { .. } => return schnitt_entladen(state, id),

        Command::DateivorschauStop { .. }
        | Command::SchnittMasterAuftrag { .. }
        | Command::SchnittVorhoeren { .. }
        | Command::SchnittRendern { .. } => {
            return fehler(
                id,
                ErrorCode::BadRequest,
                "schnittRendern wird gesondert verarbeitet".to_string(),
            );
        }
        Command::SeqRendern { .. } => {
            return fehler(
                id,
                ErrorCode::BadRequest,
                "seqRendern wird gesondert verarbeitet".to_string(),
            );
        }
        Command::SeqRenderPlanen { .. } => {
            return fehler(
                id,
                ErrorCode::BadRequest,
                "seqRenderPlanen wird gesondert verarbeitet".to_string(),
            );
        }
        Command::LibList {
            suche,
            playlist,
            sortierung,
            absteigend,
            offset,
            limit,
            nur_lesen,
            ..
        } => {
            // Das Pult merkt seine Ordnung für Folgeantworten; Agenten blättern mit nurLesen,
            // ohne diese Bedienwahl umzustellen.
            if limit.is_some_and(|n| n == 0 || n > 500) || offset > crate::bibliothek::MAX_EINTRAEGE
            {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    "Seite außerhalb der Grenzen: offset 0..20000, limit 1..500".into(),
                );
            }
            // Ohne Seitenangabe kommt die vollständige, auf 20000 begrenzte Liste.
            let limit = limit.unwrap_or(BIBLIOTHEK_SEITE);
            if !nur_lesen {
                state.setze_bib_sortierung(sortierung, absteigend);
            }
            return bibliothek_antwort_seite(
                state,
                id,
                &suche,
                playlist.as_deref(),
                None,
                false,
                BibliothekSeite {
                    offset,
                    limit,
                    nach: sortierung,
                    absteigend,
                },
            );
        }
        Command::LibClean { aktion, .. } => {
            return bibliothek_aufraeumen::beantworte(state, id, aktion);
        }
        // Bewertung und Farbe. Beide antworten mit der ganzen Bibliothek:
        // Die Liste sortiert sich unter Umstaenden neu, und eine Teilantwort
        // muesste die Oberflaeche selbst einpflegen - zwei Wahrheiten.
        Command::LibRate { pfad, sterne, .. } => {
            let geaendert =
                state.mit_bibliothek(|b| crate::bibliothek::setze_bewertung(b, &pfad, sterne));
            if !geaendert {
                // Kein Fehler: Wer denselben Stern zweimal klickt, hat nichts
                // falsch gemacht. Die Antwort traegt den unveraenderten Stand.
                return bibliothek_antwort(state, id, "", None, None, false);
            }
            // Ein gescheitertes Speichern muss in die Antwort.
            let fehler = speichere_bibliothek(state);
            let schwer = fehler.is_some();
            return bibliothek_antwort(state, id, "", None, fehler, schwer);
        }
        Command::LibColor { pfad, farbe, .. } => {
            let ergebnis = state
                .mit_bibliothek(|b| crate::bibliothek::setze_farbe(b, &pfad, farbe.as_deref()));
            match ergebnis {
                Err(e) => return fehler(id, ErrorCode::BadRequest, e),
                Ok(false) => return bibliothek_antwort(state, id, "", None, None, false),
                Ok(true) => {}
            }
            // Ein gescheitertes Speichern muss in die Antwort.
            let fehler = speichere_bibliothek(state);
            let schwer = fehler.is_some();
            return bibliothek_antwort(state, id, "", None, fehler, schwer);
        }

        Command::LibTags {
            pfad,
            tags,
            erwartet,
            dazu,
            ..
        } => {
            let ergebnis = state.mit_bibliothek(|b| {
                crate::bibliothek::taten::tags(b, &pfad, &tags, erwartet.as_deref(), dazu)
            });
            match ergebnis {
                Err(e) => return fehler(id, ErrorCode::BadRequest, e),
                // Nichts geaendert heisst: nicht speichern. Sonst schriebe
                // jeder Klick die ganze Datei neu.
                Ok(false) => return bibliothek_antwort(state, id, "", None, None, false),
                Ok(true) => {}
            }
            // Ein gescheitertes Speichern muss in die Antwort.
            let fehler = speichere_bibliothek(state);
            let schwer = fehler.is_some();
            return bibliothek_antwort(state, id, "", None, fehler, schwer);
        }

        Command::TitelMarke {
            pfad,
            deck,
            aktion,
            marke,
            s,
            name,
            ..
        } => {
            return beantworte_titel_marke(state, id, pfad, deck, &aktion, marke, s, name);
        }

        Command::LibSmart { name, abfrage, .. } => {
            let ergebnis =
                state.mit_bibliothek(|b| crate::bibliothek::setze_smartkiste(b, &name, &abfrage));
            if let Err(e) = ergebnis {
                return fehler(id, ErrorCode::BadRequest, e);
            }
            // Ein gescheitertes Speichern muss in die Antwort.
            let fehler = speichere_bibliothek(state);
            let schwer = fehler.is_some();
            return bibliothek_antwort(state, id, "", None, fehler, schwer);
        }

        Command::LibPlaylist {
            name,
            pfade,
            erwartet,
            aktion,
            neu,
            ..
        } => {
            let anzahl = pfade.len();
            let ergebnis = state.mit_bibliothek(|b| {
                crate::bibliothek::taten::playlist(
                    b,
                    &name,
                    pfade,
                    erwartet.as_deref(),
                    aktion,
                    neu.as_deref(),
                )
            });
            if let Err(e) = ergebnis {
                return fehler(id, ErrorCode::BadRequest, e);
            }
            let fehler = speichere_bibliothek(state);
            let schwer = fehler.is_some();
            info!(playlist = %name, tracks = anzahl, "Playlist gesetzt");
            return bibliothek_antwort(state, id, "", None, fehler, schwer);
        }
        Command::LibSetzeAnalyse {
            pfad, bpm, camelot, ..
        } => {
            let ergebnis = state.mit_bibliothek(|b| {
                crate::bibliothek::setze_von_hand(
                    b,
                    &pfad,
                    bpm,
                    // Erst hier zu `&str`: `Option<Option<String>>` besitzt
                    // seinen Text, die Bibliothek braucht ihn nur zum Lesen.
                    camelot.as_ref().map(|c| c.as_deref()),
                )
            });
            let geaendert = match ergebnis {
                Ok(g) => g,
                Err(e) => return fehler(id, ErrorCode::BadRequest, e),
            };
            // Wie bei jedem ändernden `lib`-Befehl: Ein gescheitertes Speichern steht in der
            // Antwort, nicht nur im Log.
            let fehler = if geaendert {
                speichere_bibliothek(state)
            } else {
                None
            };
            let schwer = fehler.is_some();
            info!(track = %pfad, "Tempo und Tonart von Hand gesetzt");
            return bibliothek_antwort(state, id, "", None, fehler, schwer);
        }

        Command::GetSettings { .. } => {
            let geraete = match crate::audio::ausgabegeraete() {
                Ok(liste) => liste
                    .into_iter()
                    .map(|g| GeraeteEintrag {
                        name: g.name,
                        endpunkt_id: g.endpunkt_id,
                        standard: g.standard,
                        abtastrate: g.abtastrate,
                        kanaele: g.kanaele,
                        nutzbar: g.nutzbar,
                    })
                    .collect(),
                Err(e) => {
                    return fehler(
                        id,
                        ErrorCode::KeinAudio,
                        format!("Geräte nicht aufzählbar: {e}"),
                    );
                }
            };
            // Die Eingabegeräte daneben. Scheitert ihre Aufzählung, ist das kein Grund,
            // die ganze Antwort zu verwerfen: Ohne Mikrofonliste fehlt eine Wahl, ohne
            // Ausgabeliste fehlt der Ton.
            let mic_geraete = match crate::audio::eingang::eingabegeraete() {
                Ok(liste) => liste
                    .into_iter()
                    .map(|g| GeraeteEintrag {
                        name: g.name,
                        endpunkt_id: g.endpunkt_id,
                        standard: g.standard,
                        abtastrate: g.abtastrate,
                        kanaele: g.kanaele,
                        nutzbar: g.nutzbar,
                    })
                    .collect(),
                Err(e) => {
                    warn!(fehler = %e, "Eingabegeräte nicht aufzählbar");
                    Vec::new()
                }
            };
            let gespeichert = crate::einstellungen::lade();
            let ersatz = state.neuaufbau_bericht().wunsch_fehlt.is_some();
            let (aktiv, geraeteprofil, wunsch_erfuellt, cue_profil, booth_profil, mic_profil) = {
                let griff = state.audio();
                match griff.as_ref() {
                    Some(a) => (
                        Some(a.geraet().to_string()),
                        Some(a.geraeteprofil()),
                        a.wunsch_erfuellt() && !ersatz,
                        a.busprofil(a.cue()),
                        a.busprofil(a.booth()),
                        a.mikro
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .geraeteprofil(),
                    ),
                    None => (None, None, true, None, None, None),
                }
            };
            return Event::Einstellungen {
                id,
                geraete,
                aktiv,
                gewuenscht: crate::einstellungen::lade().ausgabegeraet,
                // Ohne Audio-Ausgabe gibt es keinen Wunsch zu erfüllen. `true` wäre hier eine
                // Lüge, aber `false` würde die Oberfläche eine Gerätewarnung zeigen lassen, wo
                // schon der grosse Audio-Fehler steht.
                wunsch_erfuellt,
                puffer_hinweis: PUFFER_HINWEIS.to_string(),
                geraeteprofil,
                gewuenscht_id: gespeichert.ausgabegeraet_id,
                cue_gewuenscht_id: gespeichert.cue_geraet_id,
                booth_gewuenscht_id: gespeichert.booth_geraet_id,
                mic_gewuenscht_id: gespeichert.mic_geraet_id,
                cue_profil,
                booth_profil,
                mic_profil,
                mischung: state.mischung(),
                // Der Kopfhörerweg. Gerät, Weg und Latenz stehen hier und nicht im Statusbericht:
                // Sie ändern sich beim Rebuild, nicht zehnmal je Sekunde.
                cue_aktiv: state.audio().as_ref().and_then(|a| a.cue().geraet.clone()),
                cue_gewuenscht: crate::einstellungen::lade().cue_geraet,
                cue_weg: state
                    .audio()
                    .as_ref()
                    .map_or(crate::audio::BusWeg::Aus, |a| a.cue().weg)
                    .name(crate::audio::CUE_KANALPAAR)
                    .to_string(),
                cue_latenz_ms: state.audio().as_ref().map_or(0.0, |a| a.cue_latenz_ms()),
                geraete_kanaele: state.audio().as_ref().map_or(0, |a| a.geraete_kanaele()),
                cue_fehler: state.audio().as_ref().and_then(|a| a.cue().stoerung()),
                // Und derselbe Satz Auskünfte für den Booth.
                booth_aktiv: state
                    .audio()
                    .as_ref()
                    .and_then(|a| a.booth().geraet.clone()),
                booth_gewuenscht: crate::einstellungen::lade().booth_geraet,
                booth_weg: state
                    .audio()
                    .as_ref()
                    .map_or(crate::audio::BusWeg::Aus, |a| a.booth().weg)
                    .name(crate::audio::BOOTH_KANALPAAR)
                    .to_string(),
                booth_latenz_ms: state.audio().as_ref().map_or(0.0, |a| a.booth_latenz_ms()),
                booth_fehler: state.audio().as_ref().and_then(|a| a.booth().stoerung()),
                // Und das Mikrofon. Anders als Cue und Booth stehen Gerät, Rate und Kanalzahl
                // zusätzlich im Statusbericht: Der Eingang wechselt im Betrieb, ohne dass ein
                // Rebuild eine neue Antwort auf `getSettings` auslöste.
                mic_geraete,
                mic_aktiv: state
                    .audio()
                    .as_ref()
                    .and_then(|a| a.mikro().geraet.clone()),
                mic_gewuenscht: gespeichert.mic_geraet,
                mic_rate: state.audio().as_ref().map_or(0, |a| a.mikro().rate),
                mic_kanaele: state.audio().as_ref().map_or(0, |a| a.mikro().kanaele),
                mic_fehler: state
                    .audio()
                    .as_ref()
                    .and_then(|a| a.mikro().fehler.clone()),
            };
        }
        Command::SetCueDevice { .. } => {
            return fehler(
                id,
                ErrorCode::BadRequest,
                "setCueDevice wird gesondert verarbeitet".to_string(),
            );
        }
        Command::SetBoothDevice { .. } => {
            return fehler(
                id,
                ErrorCode::BadRequest,
                "setBoothDevice wird gesondert verarbeitet".to_string(),
            );
        }
        Command::SetMicDevice { .. } => {
            return fehler(
                id,
                ErrorCode::BadRequest,
                "setMicDevice wird gesondert verarbeitet".to_string(),
            );
        }
        Command::SetDevice { .. } => {
            return fehler(
                id,
                ErrorCode::BadRequest,
                "setDevice wird gesondert verarbeitet".to_string(),
            );
        }

        Command::PruefstandFehler {
            grund,
            meldung,
            strom,
            ..
        } => {
            if !state.stumm {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    "pruefstandFehler wirkt nur in einer stummen Engine (HADES_STUMM=1)"
                        .to_string(),
                );
            }
            let grund = match (grund, meldung) {
                (Some(_), Some(_)) => {
                    return fehler(
                        id,
                        ErrorCode::BadRequest,
                        "pruefstandFehler nimmt entweder grund (Neuaufbau) oder meldung (cpal-Meldung), nicht beides"
                            .to_string(),
                    );
                }
                (None, None) => {
                    return fehler(
                        id,
                        ErrorCode::BadRequest,
                        "pruefstandFehler braucht grund oder meldung".to_string(),
                    );
                }
                (None, Some(meldung)) => {
                    return pruefstand_meldung(state, id, &meldung, strom.as_deref());
                }
                (Some(grund), None) => grund,
            };
            if strom.is_some() {
                // Ein Neuaufbau-Grund nennt seinen Strom selbst (1 Ausgabe, 2 Kopfhörer, 3 Booth).
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    "strom gilt nur mit meldung — der Neuaufbau-Grund nennt seinen Strom selbst"
                        .to_string(),
                );
            }
            if crate::audio::neuaufbaugrund::klartext(grund) == "unbekannter Grund" {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("kein bekannter Neuaufbau-Grund: {grund}"),
                );
            }
            let griff = state.audio();
            let Some(handle) = griff.as_ref() else {
                return fehler(
                    id,
                    ErrorCode::KeinAudio,
                    "ohne laufende Ausgabe gibt es nichts neu aufzubauen".to_string(),
                );
            };
            handle
                .telemetrie()
                .neuaufbau_grund
                .store(grund, std::sync::atomic::Ordering::Relaxed);
            drop(griff);
            warn!(
                grund,
                wort = crate::audio::neuaufbaugrund::klartext(grund),
                "Prüfstand: Neuaufbau von Hand ausgelöst"
            );
            // Kein Audiobefehl: Der Grund liegt in der Telemetrie, und der Neuaufbau-Wächter
            // holt ihn sich. Der Ringbuffer zum Callback ist hier der falsche Weg.
            return Event::Ok { id };
        }

        Command::PultListe { .. } => {
            return match pulte::namen() {
                Ok(namen) => {
                    // Die Wahl gegen genau diese Namen aufgelöst: Die Klappe vergleicht beide.
                    let startpult = super::startpult::gewaehlt(&namen);
                    Event::PultListe {
                        id,
                        namen,
                        startpult,
                    }
                }
                Err((code, text)) => fehler(id, code, text),
            };
        }
        Command::PultSichern {
            name,
            ueberschreiben,
            ..
        } => {
            return match pulte::sichern_mit_wahl(state, &name, ueberschreiben) {
                Ok(()) => Event::Ok { id },
                Err((code, text)) => fehler(id, code, text),
            };
        }
        Command::PultLaden { name, .. } => {
            return match pulte::laden(state, &name) {
                Ok(_) => Event::Ok { id },
                Err((code, text)) => fehler(id, code, text),
            };
        }
        // Die Wahl des Startpults: geprüft und gespeichert, geladen wird nichts.
        Command::PultStartSetzen { name, .. } => {
            return match super::startpult::setze(name.as_deref()) {
                Ok(()) => Event::Ok { id },
                Err((code, text)) => fehler(id, code, text),
            };
        }

        Command::SeqList { .. } => return muster_liste(id),
        Command::SeqLoad { .. } => {
            return fehler(
                id,
                ErrorCode::BadRequest,
                "seqLoad wird gesondert verarbeitet".into(),
            );
        }
    };

    // Zwei WebSocket-Verbindungen duerfen Push und Spiegel nicht gegeneinander
    // umordnen. Dieses Schloss liegt ausschliesslich im Steuerpfad; der
    // Audio-Callback sieht es nie.
    state.in_audio_spiegel_folge(|| {
        let audiobefehl = mit_korrekturstand(state, audiobefehl);
        // Was Play an einem Titel am Stück vorausgeht, im selben Stapel.
        let anlauf = match nachtrag {
            Some(Nachtrag::Start(deck)) => super::deckstueck::anlauf(state, deck),
            _ => None,
        };
        let pitch_ziel = match &audiobefehl {
            AudioBefehl::DeckPitch(deck, faktor) => Some((*deck, *faktor)),
            _ => None,
        };
        // Der Laufwunsch: Play, Pause und Stop. `transport_aus_befehl` kennt Pause nicht (es meldet nur der
        // Pumpe, was sie planen muss) — der Wunsch gehört auch zu ihr.
        let lauf_wunsch = match &audiobefehl {
            AudioBefehl::DeckPlay(deck) => Some((*deck, super::state::LaufWunsch::An)),
            AudioBefehl::DeckPause(deck)
            | AudioBefehl::DeckStop(deck)
            | AudioBefehl::DeckStopBei(deck, _) => Some((*deck, super::state::LaufWunsch::Aus)),
            _ => None,
        };
        let griff = state.audio();
        let Some(audio) = griff.as_ref() else {
            return fehler(
                id,
                ErrorCode::KeinAudio,
                state
                    .audio_fehler
                    .clone()
                    .unwrap_or_else(|| "Audio-Ausgabe läuft nicht".to_string()),
            );
        };

        if let Some((deck, generation, rate)) = rate_quelle
            && !state
                .track_info(deck)
                .is_some_and(|t| t.generation == generation && t.abtastrate == rate && t.frames > 0)
        {
            return fehler(
                id,
                ErrorCode::Verworfen,
                "Die Quelle, auf die sich der Befehl bezog, wurde inzwischen ersetzt oder entladen"
                    .into(),
            );
        }

        if let Some((_, _, stream, _)) = regler_own
            && audio.stream_generation() != stream
        {
            return fehler(
                id,
                ErrorCode::Verworfen,
                "Reglermessung: Streamgeneration hat gewechselt".into(),
            );
        }

        // Ein Transportbefehl geht der Pumpe des Decks zu, sobald er im Ring liegt: Sie
        // plant ihren Cursor aus dem Ziel und wird sofort geweckt, statt die Telemetrie
        // abzuwarten, die dem Befehl um eine Callback-Periode nachlaeuft.
        let transport = super::deck_stream::transport_aus_befehl(&audiobefehl);
        let lauf_auftrag = match lauf_wunsch {
            Some((deck, wunsch)) => {
                let (_, vorher) = state.deck_laeuft_ziel_mit_nummer(deck);
                let Some(nummer) = vorher.checked_add(1) else {
                    return fehler(
                        id,
                        ErrorCode::Ueberlastet,
                        "Transportnummer erschöpft".to_string(),
                    );
                };
                Some((deck, wunsch, nummer))
            }
            None => None,
        };
        // Transport und Bestätigung passen vollständig oder bleiben beide aus.
        let angenommen = if let Some((deck, _, nummer)) = lauf_auftrag {
            let mut stapel: Vec<_> = anlauf.iter().flat_map(|a| a.befehle()).collect();
            stapel.push(audiobefehl);
            stapel.push(AudioBefehl::DeckTransportMarke(deck, nummer));
            audio.sende_alle(stapel)
        } else if let Some((sitzung, auftrag, _, produkt)) = regler_own {
            let resultat = if produkt {
                audio.sende_regler_verfolgt(audiobefehl, sitzung, auftrag)
            } else {
                audio.sende_regler_mit_own_beleg(audiobefehl, sitzung, auftrag)
            };
            let (ok, q) = resultat.unwrap_or((false, None));
            *regler_beleg = q;
            ok
        } else {
            audio.sende(audiobefehl)
        };
        if angenommen {
            if let Some((deck, transport)) = transport {
                let telemetrie = audio.telemetrie();
                state.deck_transport(
                    deck,
                    transport,
                    transport.ausgangsstelle(telemetrie, deck),
                    telemetrie.decks[deck.index()]
                        .am_ende
                        .load(std::sync::atomic::Ordering::Relaxed),
                );
            }
            if let Some((deck, faktor)) = pitch_ziel {
                state.setze_deck_pitch_ziel(deck, faktor);
            }
            if let Some(a) = &anlauf {
                a.gilt(state);
            }
            if let Some((deck, wunsch, nummer)) = lauf_auftrag {
                state.setze_deck_laeuft_ziel(deck, wunsch, nummer);
            }
            // Erst jetzt: geprüft und im Ring. Ein abgewiesener oder verworfener
            // Befehl darf nicht im Spiegel stehen.
            if let Some(s) = spiegel {
                state.spiegle_seq_mischung(s.adresse(), |m| s.wende_an(m));
            }
            // Und dasselbe fuer den Zustand daneben.
            if let Some(n) = nachtrag {
                n.wende_an(state);
            }
            Event::Ok { id }
        } else {
            fehler(
                id,
                ErrorCode::Ueberlastet,
                "Befehlspuffer voll, Befehl verworfen".to_string(),
            )
        }
    })
}

/// Ordnet den benannten, vollstaendigen Reglersatz eines Klangs in das feste
/// Dreierfeld des Echtzeitbefehls. JSON-Reihenfolge ist ohne Bedeutung;
/// fehlende, doppelte, fremde oder nichtendliche Werte lehnen den ganzen Satz
/// ab, bevor irgendein Zustand veraendert wird.
fn ordne_klangregler(
    art: crate::audio::Klangart,
    werte: Vec<KlangreglerWert>,
) -> Result<[f32; 3], String> {
    let erwartet = art.regler();
    let mut geordnet = [0.0; 3];
    let mut gesehen = [false; 3];

    for eintrag in werte {
        let Some(param) = crate::audio::KlangParam::von_name(&eintrag.param) else {
            return Err(format!(
                "unbekannter Klangregler {:?} - erlaubt sind {}",
                eintrag.param,
                crate::audio::KlangParam::erlaubte_namen()
            ));
        };
        let Some(platz) = erwartet.iter().position(|&p| p == param) else {
            return Err(format!(
                "Klang {} kennt den Regler {} nicht",
                art.name(),
                param.name()
            ));
        };
        if gesehen[platz] {
            return Err(format!("Klangregler {} ist doppelt", param.name()));
        }
        if !eintrag.wert.is_finite() {
            return Err(format!("{} braucht eine endliche Zahl", param.name()));
        }
        geordnet[platz] = param.kanonisch(eintrag.wert);
        gesehen[platz] = true;
    }

    if let Some((platz, _)) = gesehen[..erwartet.len()]
        .iter()
        .enumerate()
        .find(|(_, vorhanden)| !**vorhanden)
    {
        return Err(format!(
            "vollstaendiger Klangsatz fuer {} braucht den Regler {}",
            art.name(),
            erwartet[platz].name()
        ));
    }
    Ok(geordnet)
}

/// Rechnet einen Sync-Befehl und seinen spaeteren Zustandsnachtrag aus.
///
/// Getrennt von der grossen `match`-Kette, weil Tempo und Phase fast dieselbe
/// Vorarbeit brauchen (Master finden, beide Beatlagen holen) und sich erst im
/// letzten Schritt unterscheiden. Die Funktion veraendert bewusst keinen Zustand.
#[derive(Debug, Clone, Copy)]
enum SyncNachtrag {
    Beginnen {
        deck: DeckId,
        grundpitch: f64,
        dauer_s: f64,
    },
    Beenden {
        deck: DeckId,
    },
}

impl SyncNachtrag {
    /// Erst nach erfolgreichem `AudioHandle::sende` aufrufen.
    fn wende_an(self, state: &AppState) {
        match self {
            Self::Beginnen {
                deck,
                grundpitch,
                dauer_s,
            } => state.starte_korrektur(deck, grundpitch, dauer_s),
            Self::Beenden { deck } => state.beende_korrektur(deck),
        }
    }
}

/// Angleichen mitten in einer Phasenkorrektur: Das Deck läuft dann absichtlich bis zu 8 % neben seinem Tempo, und
/// der Sequenzer behielte diese Zahl. Er bekommt darum das Grundtempo und dazu die Lage, die das Deck am Ende der
/// Korrektur hat. Jeder andere Befehl geht unverändert durch.
fn mit_korrekturstand(state: &AppState, befehl: AudioBefehl) -> AudioBefehl {
    let AudioBefehl::Seq(
        ziel,
        SeqBefehl::Angleichen {
            deck,
            anker_s,
            intervall_s,
            ..
        },
    ) = befehl
    else {
        return befehl;
    };
    let vorhalt =
        super::sync::korrekturvorhalt(state.korrektur_rest(deck), state.deck_pitch_ziel(deck));
    let (grundpitch, weg_s) = vorhalt.unwrap_or((0.0, 0.0));
    SeqBefehl::Angleichen {
        deck,
        anker_s: (f64::from(anker_s) - weg_s) as f32,
        intervall_s,
        grundpitch: grundpitch as f32,
    }
    .an(ziel)
}

/// Rechnet, sendet und bestaetigt einen Sync-Befehl in genau dieser Reihenfolge.
///
/// Das gemeinsame Folgeschloss schliesst nicht nur den vollen Ring als
/// Fehlerfall: Es sorgt auch bei mehreren WebSocket-Verbindungen und dem
/// Sync-Waechter dafuer, dass der Korrekturzustand dieselbe Reihenfolge wie der
/// Audio-Ring abbildet.
fn sende_sync(state: &AppState, id: u32, deck: DeckId, ist_phase: bool) -> Event {
    state.in_audio_spiegel_folge(|| {
        let (audiobefehl, nachtrag) = match sync_befehl(state, deck, ist_phase) {
            Ok(ergebnis) => ergebnis,
            Err((code, text)) => return fehler(id, code, text),
        };
        let (pitch_deck, pitch_faktor) = match &audiobefehl {
            AudioBefehl::DeckPitch(ziel, faktor) => (*ziel, *faktor),
            _ => unreachable!("Sync erzeugt ausschliesslich DeckPitch"),
        };

        let griff = state.audio();
        let Some(audio) = griff.as_ref() else {
            return fehler(
                id,
                ErrorCode::KeinAudio,
                state
                    .audio_fehler
                    .clone()
                    .unwrap_or_else(|| "Audio-Ausgabe laeuft nicht".to_string()),
            );
        };

        if !audio.sende(audiobefehl) {
            return fehler(
                id,
                ErrorCode::Ueberlastet,
                "Befehlspuffer voll, Befehl verworfen".to_string(),
            );
        }

        // Ab hier steht der Pitch im Ring. Erst jetzt darf der Waechter von
        // einer begonnenen oder beendeten Korrektur ausgehen.
        state.setze_deck_pitch_ziel(pitch_deck, pitch_faktor);
        nachtrag.wende_an(state);
        Event::Ok { id }
    })
}

fn sync_befehl(
    state: &AppState,
    deck: DeckId,
    ist_phase: bool,
) -> Result<(AudioBefehl, SyncNachtrag), (ErrorCode, String)> {
    let Some(master) = state.sync_master() else {
        return Err((
            ErrorCode::BadRequest,
            "Kein Deck als Tempogeber gewaehlt".to_string(),
        ));
    };
    if master == deck {
        return Err((
            ErrorCode::BadRequest,
            super::sync::SyncFehler::SelbstSync.klartext().to_string(),
        ));
    }
    if ist_phase && !state.deck_laeuft(master) {
        return Err((
            ErrorCode::BadRequest,
            format!(
                "Phase-Sync braucht zwei laufende Decks: Master {} ist pausiert",
                master.kurz().to_uppercase()
            ),
        ));
    }
    if ist_phase && !state.deck_laeuft(deck) {
        return Err((
            ErrorCode::BadRequest,
            format!(
                "Phase-Sync braucht zwei laufende Decks: Deck {} ist pausiert",
                deck.kurz().to_uppercase()
            ),
        ));
    }
    // Es wird nie geraten: Ohne Beatgrid gibt es kein Tempo und keine Phase.
    // Dasselbe Verhalten wie bei `setBeatloop`.
    let Some(m_lage) = (if ist_phase {
        state.beatlage(master)
    } else {
        state.beatlage_fuer_tempo(master)
    }) else {
        return Err((
            ErrorCode::BadRequest,
            super::sync::SyncFehler::KeinGridMaster
                .klartext()
                .to_string(),
        ));
    };
    let Some(s_lage) = state.beatlage(deck) else {
        return Err((
            ErrorCode::BadRequest,
            super::sync::SyncFehler::KeinGridSlave
                .klartext()
                .to_string(),
        ));
    };

    if ist_phase {
        // Von Hand angefordert: Hier darf mehr Versatz sein als beim stillen
        // Nachfuehren — wer den Knopf drueckt, will, dass es jetzt passt.
        let grenze = super::sync::NUDGE_MAX_HAND;
        // Der Grundpitch ist das, was ohne Korrektur gilt. Laeuft gerade schon
        // eine, ist der aktuelle Pitch bereits verstellt — dann zaehlt der
        // gemerkte Grundwert, sonst schaukelt sich der Versatz auf.
        let grundpitch = state.sync_grundpitch(deck).unwrap_or(s_lage.pitch);
        let plan = super::sync::phasenkorrektur(&m_lage, &s_lage, grundpitch, grenze)
            .map_err(|e| (ErrorCode::BadRequest, e.klartext().to_string()))?;
        if !plan.vollstaendig {
            return Err((
                ErrorCode::BadRequest,
                super::sync::SyncFehler::KeinePitchReserve
                    .klartext()
                    .to_string(),
            ));
        }
        Ok((
            AudioBefehl::DeckPitch(deck, plan.pitch),
            SyncNachtrag::Beginnen {
                deck,
                grundpitch,
                dauer_s: plan.dauer_s,
            },
        ))
    } else {
        let faktor = super::sync::tempo_faktor(&m_lage, &s_lage)
            .map_err(|e| (ErrorCode::BadRequest, e.klartext().to_string()))?;
        // Eine laufende Phasenkorrektur wird hinfaellig: Das Tempo wird gerade
        // neu gesetzt, ihr gemerkter Grundpitch waere der alte.
        Ok((
            AudioBefehl::DeckPitch(deck, faktor),
            SyncNachtrag::Beenden { deck },
        ))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Kopplung {
    /// Das Deck folgt nicht: Sein Schalter „folgt dem Gesamttempo" ist aus,
    /// oder es hat kein Beatgrid. Beides ist kein Fehler — ein Deck ohne
    /// erkanntes Tempo wird nicht geraten, dieselbe Härte wie bei
    /// `setBeatloop` und `syncTempo`.
    Aussen,
    /// Der Tempofaktor, den das Deck bekommt. Genau die Grösse, die `setPitch`
    /// entgegennimmt.
    Faktor(f64),
    /// Es folgt, aber das Ziel läge ausserhalb dessen, was ein Pitch darf.
    /// Wird gemeldet, nicht still gekappt.
    ZuWeit(String),
}

/// Wer folgt: nur ein Deck, dessen Schalter „folgt dem Gesamttempo" an ist
/// (`setDeckFolgtTempo`). Vorgabe ist aus.
///
/// Ein Deck, das nicht folgt, verstellt der Regler am Master nicht.
fn kopplung_fuer(state: &AppState, deck: DeckId, bpm_ziel: f64) -> Kopplung {
    if !state.folgt_tempo(deck) {
        return Kopplung::Aussen;
    }
    kopplung_ohne_schalter(state, deck, bpm_ziel)
}

/// Dieselbe Rechnung ohne die Frage nach dem Schalter.
///
/// Gebraucht beim Einschalten: Da steht das Flag noch nicht, und
/// `kopplung_fuer` gäbe darum `Aussen` zurück — die Absage fiele aus, und der
/// Schalter ginge trotzdem an.
fn kopplung_ohne_schalter(state: &AppState, deck: DeckId, bpm_ziel: f64) -> Kopplung {
    kopplung_mit_beatgrid(deck, state.beatgrid(deck), bpm_ziel)
}

/// Rechnet die Kopplung mit einem ausdruecklich mitgegebenen Raster.
///
/// Beim Trackladen ist das der Stand des neuen Tracks. Der Deckspiegel
/// darf dort erst nach dem erfolgreichen Ring-Push wechseln und enthaelt
/// waehrend der Rechnung deshalb noch das Raster des alten Tracks.
pub(super) fn kopplung_mit_beatgrid(
    deck: DeckId,
    beatgrid: Option<(f64, f64)>,
    bpm_ziel: f64,
) -> Kopplung {
    // Ohne Beatgrid gibt es kein Tempo, an dem sich etwas messen liesse.
    let Some((_anker_s, intervall_s)) = beatgrid else {
        return Kopplung::Aussen;
    };
    if !intervall_s.is_finite() || intervall_s <= 0.0 {
        return Kopplung::Aussen;
    }
    let bpm_track = 60.0 / intervall_s;
    let faktor = bpm_ziel / bpm_track;
    if !faktor.is_finite() || !(KOPPLUNG_FAKTOR_MIN..=KOPPLUNG_FAKTOR_MAX).contains(&faktor) {
        return Kopplung::ZuWeit(format!(
            "Gesamttempo {bpm_ziel:.1} BPM ist für Deck {} unerreichbar — das Deck steht bei {bpm_track:.1} BPM, das wären {:+.1} % (Grenze ±50 %)",
            deck.kurz().to_uppercase(),
            (faktor - 1.0) * 100.0
        ));
    }
    Kopplung::Faktor(faktor)
}

/// Halbieren und Verdoppeln: Steht der Kopf in der laufenden Schleife und zählt sie in Schlägen, behält sie ihren
/// Anfang und bekommt nur die neue Länge. Sonst gelten die neuen Grenzen.
fn behalte_schleifenanfang(
    neu: (f64, f64, Loopbasis),
    laufend: Option<(f64, f64)>,
    position_s: f64,
) -> (f64, f64, Loopbasis) {
    match laufend {
        Some((von_s, bis_s)) if (von_s..bis_s).contains(&position_s) => {
            (von_s, von_s + (neu.1 - neu.0), neu.2)
        }
        _ => neu,
    }
}

/// Die Schläge einer Schleife, deren Länge im Raster aufgeht (auf 2 ms genau, mindestens einer); sonst `None`.
fn schleife_in_schlaegen(grid: Option<(f64, f64)>, von_s: f64, bis_s: f64) -> Option<Loopbasis> {
    let (_, intervall) = grid.filter(|(_, i)| i.is_finite() && *i > 0.0)?;
    let schlaege = (bis_s - von_s) / intervall;
    let beats = schlaege.round();
    (beats >= 1.0 && (schlaege - beats).abs() * intervall < 0.002).then_some(Loopbasis {
        art: LoopbasisArt::Grid,
        bpm: 60.0 / intervall,
        beats,
    })
}

/// Wo eine Beat-Schleife liegt — die ganze Rechnung an einer Stelle.
///
/// Mit Beatgrid wird auf den nächstgelegenen Schlag gerundet, nicht auf den
/// nächsten in der Zukunft: Man drückt auf dem Beat und will die Schleife ab dort
/// hören. Durch das Runden ist die Laufzeit des Befehls dabei gleichgültig, solange
/// sie unter einem halben Beat bleibt.
fn beatloop_grenzen(
    grid: Option<(f64, f64)>,
    position_s: f64,
    pitch_prozent: f64,
    beats: f64,
    zeitbasis: (LoopbasisArt, f64),
) -> (f64, f64, Loopbasis) {
    match grid {
        Some((anker_s, intervall)) if intervall.is_finite() && intervall > 0.0 => {
            // Auf ganze Schläge; eine Schleife unter einem Schlag rastet auf ihrer eigenen Länge. Auf ganze Schläge gerundet
            // läge sie meist neben dem Zeiger (bei einem Achtelschlag in sieben von acht Fällen).
            let raster = intervall * beats.min(1.0);
            let nummer = ((position_s - anker_s) / raster).round();
            let von_s = (anker_s + nummer * raster).max(0.0);
            (
                von_s,
                von_s + beats * intervall,
                Loopbasis {
                    art: LoopbasisArt::Grid,
                    bpm: 60.0 / intervall,
                    beats,
                },
            )
        }
        _ => {
            let (art, bpm) = zeitbasis;
            let pitch = 1.0 + pitch_prozent / 100.0;
            let pitch = if pitch.is_finite() && pitch > 0.0 {
                pitch
            } else {
                1.0
            };
            let von_s = position_s.max(0.0);
            let laenge_s = beats * (60.0 / bpm) * pitch;
            (von_s, von_s + laenge_s, Loopbasis { art, bpm, beats })
        }
    }
}

/// Der Grund, aus dem dieses Deck dem laufenden Gesamttempo nicht folgen
/// könnte — oder `None`, wenn nichts dagegen spricht.
///
/// Läuft gerade keine Kopplung (`tempo_bpm == 0`), spricht nie etwas dagegen:
/// Der Schalter merkt sich dann nur einen Wunsch, und das nächste `setTempo`
/// entscheidet mit derselben Rechnung neu — dort für alle folgenden Decks
/// zugleich.
///
/// Ein Deck ohne Beatgrid wird ebenfalls nicht abgelehnt: Es folgt schlicht
/// nicht, und der Deckkopf sagt das ausgegraut.
fn folge_ablehnung(state: &AppState, deck: DeckId) -> Option<String> {
    let ziel = state.mischung().tempo_bpm;
    if ziel <= 0.0 {
        return None;
    }
    match kopplung_ohne_schalter(state, deck, ziel) {
        Kopplung::ZuWeit(meldung) => Some(meldung),
        Kopplung::Aussen | Kopplung::Faktor(_) => None,
    }
}

/// Alle Befehle, die ein Zieltempo auslöst — je folgendem Deck ein `DeckPitch`,
/// dazu das `SeqBpm` für den Sequenzer.
///
/// Alles oder nichts. Kann ein einziges folgendes Deck das Ziel nicht
/// erreichen, wird der ganze Befehl abgelehnt und nichts geschickt.
fn kopplungs_befehle(state: &AppState, bpm_ziel: f64) -> Result<Vec<AudioBefehl>, String> {
    let mut befehle = Vec::new();
    for deck in DeckId::alle() {
        match kopplung_fuer(state, deck, bpm_ziel) {
            Kopplung::Aussen => {}
            Kopplung::Faktor(faktor) => befehle.push(AudioBefehl::DeckPitch(deck, faktor)),
            Kopplung::ZuWeit(meldung) => return Err(meldung),
        }
    }
    // Der Sequenzer folgt immer: Er hat kein Beatgrid, das fehlen könnte, und
    // sein eigenes Tempo ist die Zahl, die hier steht.
    befehle.seq(SeqBefehl::Bpm(bpm_ziel));
    Ok(befehle)
}

/// Kurzform für eine Fehlerantwort mit Nummer.
pub(in crate::server) fn fehler(id: u32, code: ErrorCode, message: String) -> Event {
    Event::Error {
        id: Some(id),
        code,
        message,
    }
}

/// Prüft einen Zahlenwert gegen seinen erlaubten Bereich.
fn pruefe(wert: f32, min: f32, max: f32, was: &str, einheit: &str) -> Result<(), String> {
    if wert.is_finite() && (min..=max).contains(&wert) {
        Ok(())
    } else {
        Err(format!(
            "{was} {wert} liegt ausserhalb {min}–{max} {einheit}"
        ))
    }
}

/// Lädt eine Datei in ein Deck.
///
/// Das Dekodieren läuft auf einem Worker-Thread — im WebSocket-Handler würde es die
/// Oberfläche für die Dauer des Volldecodes einfrieren.
///
/// Sicherheitshinweis: Dieser Befehl nimmt einen Dateipfad entgegen und ist
/// damit ein Leseprimitiv für das Dateisystem.
const BIBLIOTHEK_SEITE: usize = crate::bibliothek::MAX_EINTRAEGE;

/// `pruefstandFehler` mit `meldung`: spielt eine cpal-Meldung ohne Neuaufbau an einem Strom nach. Die Stummprüfung
/// hat der Aufrufer schon gemacht. Bekannt ist nur `echtzeitVerweigert`.
fn pruefstand_meldung(state: &AppState, id: u32, meldung: &str, strom: Option<&str>) -> Event {
    if meldung != "echtzeitVerweigert" {
        return fehler(
            id,
            ErrorCode::BadRequest,
            format!("keine bekannte Meldung: {meldung} (bekannt: echtzeitVerweigert)"),
        );
    }
    let gewaehlt = match strom.unwrap_or("haupt") {
        "haupt" => crate::audio::Strom::Haupt,
        "cue" => crate::audio::Strom::Cue,
        "booth" => crate::audio::Strom::Booth,
        anders => {
            return fehler(
                id,
                ErrorCode::BadRequest,
                format!("kein bekannter Strom: {anders} (haupt, cue oder booth)"),
            );
        }
    };
    let griff = state.audio();
    let Some(handle) = griff.as_ref() else {
        return fehler(
            id,
            ErrorCode::KeinAudio,
            "ohne laufende Ausgabe gibt es keinen Strom, dem etwas verweigert werden könnte"
                .to_string(),
        );
    };
    if let Err(text) = handle.pruefstand_echtzeit_verweigert(gewaehlt) {
        return fehler(id, ErrorCode::BadRequest, text);
    }
    drop(griff);
    warn!(
        meldung,
        strom = ?gewaehlt,
        "Prüfstand: Ablehnung der Echtzeitpriorität nachgestellt"
    );
    Event::Ok { id }
}

/// Baut die Antwort auf einen Bibliotheksbefehl.
fn bibliothek_antwort(
    state: &AppState,
    id: u32,
    suchbegriff: &str,
    playlist: Option<&str>,
    meldung: Option<String>,
    // Ob die Meldung eine schlechte Nachricht ist.
    schwer: bool,
) -> Event {
    let (nach, absteigend) = state.bib_sortierung();
    bibliothek_antwort_seite(
        state,
        id,
        suchbegriff,
        playlist,
        meldung,
        schwer,
        BibliothekSeite {
            offset: 0,
            limit: BIBLIOTHEK_SEITE,
            nach,
            absteigend,
        },
    )
}

struct BibliothekSeite {
    offset: usize,
    limit: usize,
    nach: crate::bibliothek::Sortierung,
    absteigend: bool,
}

fn bibliothek_antwort_seite(
    state: &AppState,
    id: u32,
    suchbegriff: &str,
    playlist: Option<&str>,
    meldung: Option<String>,
    schwer: bool,
    seite: BibliothekSeite,
) -> Event {
    state.mit_bibliothek(|b| {
        // `usize::MAX` und nicht `BIBLIOTHEK_SEITE`: Sortiert wird ueber alle Treffer,
        // abgeschnitten wird erst danach.
        let treffer = crate::bibliothek::suche_sortiert(
            b,
            suchbegriff,
            playlist,
            usize::MAX,
            seite.nach,
            seite.absteigend,
        );
        let gesamt = b.eintraege.len();
        let anzahl = treffer.len();
        let tag_staende = treffer
            .iter()
            .skip(seite.offset)
            .take(seite.limit)
            .map(|e| {
                (
                    e.pfad.clone(),
                    crate::bibliothek::taten::listenstand(Some(&e.tags)),
                )
            })
            .collect();
        let eintraege = treffer
            .into_iter()
            .skip(seite.offset)
            .take(seite.limit)
            .map(|e| BibliothekEintrag {
                pfad: e.pfad.clone(),
                name: e.name.clone(),
                titel: e.titel.clone(),
                interpret: e.interpret.clone(),
                album: e.album.clone(),
                dauer_s: e.dauer_s,
                bpm: e.bpm,
                camelot: e.camelot.clone(),
                // Über `gitter()`, nicht Feld für Feld. Der eine Leseweg entscheidet, ob ein
                // halbes Gitter in der Datei als keines gilt; drei einzeln kopierte Felder
                // umgingen diese Entscheidung.
                anker_s: e.gitter().map(|(a, _, _)| a),
                intervall_s: e.gitter().map(|(_, i, _)| i),
                schlaege_je_takt: e.gitter().map(|(_, _, t)| t),
                bewertung: e.bewertung,
                farbe: e.farbe.clone(),
                tags: e.tags.clone(),
                von_hand: e.von_hand,
            })
            .collect();
        let playlists = b
            .playlists
            .iter()
            .map(|p| PlaylistEintrag {
                name: p.name.clone(),
                anzahl: p.pfade.len(),
                stand: crate::bibliothek::taten::playliststand(b, &p.name),
            })
            .collect();
        let smartkisten = b
            .smartkisten
            .iter()
            .map(|k| super::protocol::SmartkistenEintrag {
                name: k.name.clone(),
                abfrage: k.abfrage.clone(),
            })
            .collect();
        let alle_tags = crate::bibliothek::alle_tags(b);
        Event::Bibliothek {
            id,
            offset: seite.offset,
            limit: seite.limit,
            tag_staende,
            playlist_neu_stand: crate::bibliothek::taten::listenstand(None),
            analyse: state.stapel_stand(),
            eintraege,
            treffer: anzahl,
            gesamt,
            playlists,
            smartkisten,
            alle_tags,
            meldung,
            meldung_schwer: schwer,
            hinweis: b.hinweis(),
        }
    })
}

/// Die gemerkten Muster, oder der Satz, warum ihre Datei nicht zu lesen ist: „keine“ wäre dann falsch.
fn muster_liste(id: u32) -> Event {
    match crate::muster::namen() {
        Ok(namen) => Event::MusterListe { id, namen },
        Err(satz) => fehler(id, ErrorCode::LadeFehler, satz),
    }
}

/// Speichert die Bibliothek.
///
/// `None` heisst: gespeichert. `Some(text)` gehoert in die Antwort, und zwar als
/// schlechte Nachricht.
fn speichere_bibliothek(state: &AppState) -> Option<String> {
    match state.speichere_bibliothek() {
        Ok(()) => None,
        Err(e) => {
            warn!(fehler = %e, "Bibliothek nicht gespeichert");
            Some(format!("Nicht gespeichert: {e}"))
        }
    }
}

/// Prüft die Quellpfade eines Schnitt-Auftrags — für jeden Clip, den
/// `rendere()` lesen würde.
///
/// Dieselbe Prüfung wie beim Laden und beim Stapel (`pfad_erlaubt`), aus demselben
/// Grund. Eine Fehlermeldung, die „nicht lesbar" von „falsches Format"
/// unterscheidet, wäre ein Existenz-Orakel; `pfad_erlaubt` schliesst es mit einer
/// Meldung.
fn schnitt_pfade_pruefen(
    clips: &[crate::server::protocol::SchnittClip],
    spuren: &[crate::schnitt::Spur],
    state: &AppState,
) -> Result<Vec<PathBuf>, String> {
    let irgendwo_solo = spuren.iter().any(|s| s.solo);
    // Kein Eintrag heisst keine Spurstufe — wird gerendert, also geprüft.
    let klingt = |spur: usize| match spuren.get(spur) {
        None => true,
        // Dieselbe Entscheidung wie im Renderer (`schnitt::spur_klingt`); eine eingefrorene Spur
        // ignoriert den Fader.
        Some(s) => crate::schnitt::spur_klingt(s, irgendwo_solo),
    };
    // Die Wurzelliste einmal. `pfad_erlaubt` baut sie sonst je Clip neu und
    // kanonisiert dabei jedes Mal den Elternordner jedes Bibliothekseintrags.
    let wurzeln = wurzeln_sammeln(state, crate::orte::heim());
    clips
        .iter()
        .map(|c| {
            if klingt(c.spur) {
                pfad_erlaubt_gegen(Path::new(&c.pfad), &wurzeln)
            } else {
                Ok(PathBuf::from(&c.pfad))
            }
        })
        .collect()
}

/// Übersetzt die Nutzlast von `schnittSpielen` in einen Auftrag für den
/// Abspielkopf.
///
/// Anders als beim Bounce laufen alle Clip-Pfade durch `pfad_erlaubt`, auch die
/// auf stummen Spuren. Darum bekommt `schnitt_pfade_pruefen` eine leere Spurliste —
/// für sie klingt jeder Clip.
#[cfg(test)]
fn schnitt_clip_vom_draht(
    c: crate::server::protocol::SchnittClip,
    pfad: PathBuf,
    tempo: f64,
) -> Result<crate::schnitt::Clip, String> {
    schnittzeit::clip(
        c,
        pfad,
        &crate::projekt::schnittuhr::SchnittUhr::neu(tempo, None)?,
    )
}

/// Ein Clip vom Draht als Stück: der Clip, den die Engine rechnet ([`schnitt_clip_vom_draht`]), und
/// — nur wenn die Oberfläche die Tonhöhe schickt — seine Beschreibung, ungefaltet: Polarität
/// und Zeitlage getrennt vom Pegel und von der Quellstelle, so wie das Modell sie hält. Ohne
/// `tonhoeheHalbtoene` ist die Beschreibung leer, und seine Nähte bleiben unbekannt.
fn schnitt_stueck_vom_draht(
    c: crate::server::protocol::SchnittClip,
    pfad: PathBuf,
    uhr: &crate::projekt::schnittuhr::SchnittUhr,
) -> Result<crate::schnitt::Stueck, String> {
    let beschreibung = c
        .tonhoehe_halbtoene
        .map(|halbtoene| crate::schnitt::Beschreibung {
            quelle_start_s: c.quelle_start_s,
            gain: if c.stumm { 0.0 } else { c.gain },
            dehnung: c.dehnung,
            polaritaet: c.polaritaet,
            versatz_ms: c.versatz_ms,
            tonhoehe_halbtoene: halbtoene,
            tonhoehe_modus: c.tonhoehe_modus.unwrap_or_default(),
        });
    Ok(crate::schnitt::Stueck {
        clip: schnittzeit::clip(c, pfad, uhr)?,
        beschreibung,
    })
}

/// Die Clips der Fläche vom Draht — einmal für beide Wege, den Abspielkopf und den Bounce, und
/// einschließlich der Ketten: Jedes Stück wird übersetzt, danach legt
/// [`crate::schnitt::lege_ketten_zusammen`] jede Kette neutraler Nähte zu einem Clip zusammen.
///
/// Weil Abspielkopf, Bounce und Export dieselbe Liste lesen, rechnen sie dieselben Hüllen
/// (`wirksame_fades`): Es gibt keine zweite Fadeberechnung, die auseinanderlaufen könnte — und ein
/// Tempowechsel, ein Verschieben und ein Wiederöffnen leiten die Naht jedes Mal neu ab, statt eine
/// gemerkte zu pflegen.
///
/// `tempo` ist das Tempo der Fläche (für die Quellspanne eines gedehnten Stücks); `pfade` ist die
/// geprüfte Liste aus `schnitt_pfade_pruefen`, Index für Index die der Clips.
#[cfg(test)]
pub(crate) fn schnitt_clips_vom_draht(
    clips: Vec<crate::server::protocol::SchnittClip>,
    pfade: Vec<PathBuf>,
    tempo: f64,
) -> Result<Vec<crate::schnitt::Clip>, String> {
    schnitt_clips_mit_uhr(
        clips,
        pfade,
        &crate::projekt::schnittuhr::SchnittUhr::neu(tempo, None)?,
    )
}
fn schnitt_clips_mit_uhr(
    clips: Vec<crate::server::protocol::SchnittClip>,
    pfade: Vec<PathBuf>,
    uhr: &crate::projekt::schnittuhr::SchnittUhr,
) -> Result<Vec<crate::schnitt::Clip>, String> {
    if clips.len() != pfade.len() {
        return Err("Geprüfte Pfadliste stimmt nicht mit der Clipliste überein".into());
    }
    let stuecke = clips
        .into_iter()
        .zip(pfade)
        .map(|(c, pfad)| schnitt_stueck_vom_draht(c, pfad, uhr))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(crate::schnitt::lege_ketten_zusammen(stuecke, uhr.tempo()))
}

/// Die Spuren des Drahts als Spuren des Auftrags — eine Übersetzung für `schnittSpielen`, `schnittWerte` und
/// `schnittRendern`. `db`, `pan` und die Kette werden durchgereicht (geklemmt und geheilt wird dort, wo gerechnet wird:
/// `schnitt::db_zu_linear_bounce`, `schnitt::pan_gains`, `schnitt_kette::Kette::geheilt`); die Pegelfahrt wird hier
/// gebaut und abgewiesen, wenn sie keine ist — mit Satz, nicht still verworfen: eine leere Liste, ein Punkt ohne
/// endliche Zahl, eine Kurve, die es nicht gibt, mehr als 256 Punkte. Eine Spur ohne `pegelBahn` hat keine Fahrt.
fn schnitt_spuren_vom_draht(
    spuren: Vec<crate::server::protocol::SchnittSpur>,
) -> Result<Vec<crate::schnitt::Spur>, String> {
    use crate::projekt::automation::Kurve;
    spuren
        .into_iter()
        .enumerate()
        .map(|(nr, s)| {
            let pegelbahn = match s.pegel_bahn {
                None => crate::schnitt::Pegelbahn::default(),
                Some(punkte) => {
                    let mut bahn = Vec::with_capacity(punkte.len());
                    for p in punkte {
                        let kurve = match p.kurve.as_deref() {
                            None | Some("linear") => Kurve::Linear,
                            Some("gehalten") => Kurve::Gehalten,
                            Some("exponentiell") => Kurve::Exponentiell,
                            Some(anders) => {
                                return Err(format!(
                                    "Spur {}: die Kurve „{anders}“ der Pegelfahrt gibt es nicht \
                                     (linear, gehalten, exponentiell)",
                                    nr + 1
                                ));
                            }
                        };
                        bahn.push(crate::schnitt::BahnPunkt {
                            takt: p.takt,
                            wert: p.wert as f32,
                            kurve,
                        });
                    }
                    crate::schnitt::Pegelbahn::neu(bahn)
                        .map_err(|grund| format!("Spur {}: {grund}", nr + 1))?
                }
            };
            // Die Hand greift in die Fahrt: Eine Hand ohne Fahrt hat nichts zu übernehmen und wird abgewiesen,
            // mit Satz — nicht still überhört.
            let pegelbahn = match s.pegel_hand {
                None => pegelbahn,
                Some(h) => {
                    if pegelbahn.ist_leer() {
                        return Err(format!(
                            "Spur {}: die Hand greift in eine Pegelfahrt, und die Spur hat keine",
                            nr + 1
                        ));
                    }
                    let hand = crate::schnitt::PegelHand::neu(h.wert, h.von_takt, h.bis_takt)
                        .map_err(|grund| format!("Spur {}: {grund}", nr + 1))?;
                    pegelbahn.mit_hand(hand)
                }
            };
            Ok(crate::schnitt::Spur {
                stumm: s.stumm,
                solo: s.solo,
                db: s.db,
                pan: s.pan,
                // Durchgereicht wie `db` und `pan` daneben; geheilt wird in
                // `schnitt_kette::Kette::geheilt`.
                kette: s.kette.into(),
                eingefroren: s.eingefroren,
                pegelbahn,
            })
        })
        .collect()
}

fn schnitt_auftrag(
    uhr: &crate::projekt::schnittuhr::SchnittUhr,
    clips: Vec<crate::server::protocol::SchnittClip>,
    mut spuren: Vec<crate::server::protocol::SchnittSpur>,
    master_db: f32,
    abtastrate: u32,
    state: &AppState,
) -> Result<crate::schnitt::Auftrag, String> {
    let pfade = schnitt_pfade_pruefen(&clips, &[], state)?;
    schnittzeit::spuren(&mut spuren, uhr)?;
    Ok(crate::schnitt::Auftrag {
        tempo: uhr.tempo(),
        master_db,
        abtastrate,
        clips: schnitt_clips_mit_uhr(clips, pfade, uhr)?,
        spuren: schnitt_spuren_vom_draht(spuren)?,
    })
}

/// Die Fehlermeldung, wenn keine Ausgabe läuft — dieselbe wie überall.
fn kein_audio(state: &AppState, id: u32) -> Event {
    fehler(
        id,
        ErrorCode::KeinAudio,
        state
            .audio_fehler
            .clone()
            .unwrap_or_else(|| "Audio-Ausgabe läuft nicht".to_string()),
    )
}

/// `schnittSpielen`: die Fläche in den Abspielkopf laden — oder, wenn sie schon
/// läuft, den Renderer ab zwei Blöcken voraus neu rechnen lassen.
///
/// Drei Phasen, und nur die dritte hält ein Schloss: (1) Auftrag und
/// Abspielliste, reine Rechnung; (2) Quellen, die der Cache nicht hat, in
/// `spawn_blocking` dekodieren; (3) unter `state.schnitt` den Renderer
/// starten, den Plan setzen, die Epoche zählen und den Renderer vor dem
/// Spieler benachrichtigen — der Spieler verwirft alles unter seiner Epoche,
/// also darf er die neue erst kennen, wenn der Renderer sie schon füllt.
///
/// Schlossreihenfolge wie in `AppState::status()`: erst der Audio-Griff,
/// dann die Schnitt-Steuerung.
async fn schnitt_quellbasis(
    state: &Arc<AppState>,
    pfad: PathBuf,
    dehnung: f64,
    lokal: Option<Arc<crate::schnitt_warp::WarpAbbildung>>,
    generation: u64,
) -> Result<crate::schnitt_spieler::Quellbasis, String> {
    let abbruchzustand = Arc::clone(state);
    quellbasis_mit_abbruch(
        state,
        pfad,
        dehnung,
        lokal,
        crate::ressourcen::Jobklasse::HoerbaresVorladen,
        Arc::new(move || abbruchzustand.schnitt_generation() != generation),
    )
    .await
}

pub(super) async fn quellbasis_mit_abbruch(
    state: &Arc<AppState>,
    pfad: PathBuf,
    dehnung: f64,
    lokal: Option<Arc<crate::schnitt_warp::WarpAbbildung>>,
    klasse: crate::ressourcen::Jobklasse,
    abbruch: Arc<dyn Fn() -> bool + Send + Sync>,
) -> Result<crate::schnitt_spieler::Quellbasis, String> {
    quellbasis_mit_fassung(state, pfad, dehnung, lokal, klasse, abbruch)
        .await
        .map(|(basis, _)| basis)
}
pub(super) async fn quellbasis_mit_fassung(
    state: &Arc<AppState>,
    pfad: PathBuf,
    dehnung: f64,
    lokal: Option<Arc<crate::schnitt_warp::WarpAbbildung>>,
    klasse: crate::ressourcen::Jobklasse,
    abbruch: Arc<dyn Fn() -> bool + Send + Sync>,
) -> Result<
    (
        crate::schnitt_spieler::Quellbasis,
        crate::ressourcen::dateifassung::Dateifassung,
    ),
    String,
> {
    let quellen_abbruch = Arc::clone(&abbruch);
    // Mit der Lease: Ein Clipstrom liest seine Quelle Block für Block, solange der Plan lebt
    // — Sekunden bis Stunden nach der Quellenprobe.
    let (pcm, anker) = super::deck_stream::quelle_gehalten_anfordern(
        state,
        pfad.clone(),
        klasse,
        None,
        move || quellen_abbruch(),
    )
    .await
    .map_err(|e| format!("{}: {e}", pfad.display()))?;
    let renderfassung = pcm.fassung().clone();
    let dehnung = crate::schnitt_warp::dehnung_sauber(dehnung);
    if let Some(map) = &lokal {
        map.pruefe_quelle(
            pcm.info()
                .frames
                .ok_or("Lokaler Warp braucht eine bekannte Originallänge")?,
            pcm.info().abtastrate,
        )?;
    }
    if dehnung == 1.0 && lokal.as_ref().is_none_or(|m| m.ist_identisch()) {
        return Ok((
            crate::schnitt_spieler::Quellbasis::Blockweise(pcm.mit_anker(anker)),
            renderfassung,
        ));
    }
    // Der Tempo-Angleich liest die Datei einmal ganz über den gehaltenen Griff und trägt danach nur das
    // gedehnte Ergebnis im Speicher.
    let lease = anker;

    let info = pcm.info();
    let frames = info.frames.ok_or_else(|| {
        format!(
            "{}: Tempo-Angleich braucht für die Live-Vorschau eine bekannte Quellenlänge; ohne Angleich streamt die Datei",
            pfad.display()
        )
    })?;
    let roh_bytes = frames
        .checked_mul(u64::from(info.kanaele))
        .and_then(|n| n.checked_mul(std::mem::size_of::<f32>() as u64))
        .ok_or_else(|| {
            format!(
                "{}: Quelle ist für den Tempo-Angleich zu groß",
                pfad.display()
            )
        })?;
    let ziel_frames = if let Some(map) = &lokal {
        map.ziel_frames(frames, info.abtastrate)?
    } else {
        let frames = (frames as f64 * dehnung).round();
        if !frames.is_finite() || frames < 0.0 || frames >= u64::MAX as f64 {
            return Err(format!("{}: ungültige gedehnte Länge", pfad.display()));
        }
        frames as u64
    };
    let ziel_bytes = ziel_frames
        .checked_mul(2)
        .and_then(|n| n.checked_mul(std::mem::size_of::<f32>() as u64))
        .ok_or_else(|| format!("{}: gedehnte Quelle ist zu groß", pfad.display()))?;
    let spitze = roh_bytes
        .checked_add(ziel_bytes)
        .and_then(|n| n.checked_add(crate::ressourcen::pcm_stream::PCM_BLOCK_ARBEIT_MAX_BYTES))
        .and_then(|n| n.checked_add(crate::audio::dsp::Wsola::arbeitsbytes()))
        .ok_or_else(|| {
            format!(
                "{}: Tempo-Angleich überschreitet das Speicherprofil",
                pfad.display()
            )
        })?;
    let job_max = state.ressourcen().haushalt().grenzen().bytes_je_job;
    if spitze > job_max {
        return Err(format!(
            "{}: Tempo-Angleich braucht voraussichtlich {:.0} MiB und überschreitet das Live-Limit von {:.0} MiB; ohne Tempo-Angleich wird die Quelle blockweise abgespielt",
            pfad.display(),
            spitze as f64 / 1_048_576.0,
            job_max as f64 / 1_048_576.0,
        ));
    }

    let schluessel = crate::ressourcen::Ressourcenschluessel {
        quelle: pcm.schluessel().clone(),
        art: crate::ressourcen::Ressourcenart::Stretch,
        verfahrens_revision: 2,
        parameter_digest: crate::schnitt_warp::quellschluessel(dehnung, lokal.as_deref()),
    };
    // Die Quellenprobe hat diese Fassung bereits unter dem Broker gelesen und
    // unmittelbar gegen den Decoder geprüft. Ein zweiter synchroner
    // Dateisystemzugriff auf dem Tokio-Task wäre nur eine weitere I/O-Lücke.
    let vorher = pcm.fassung().clone();
    let kanonisch = pcm.pfad().to_path_buf();
    let leseanker = Arc::clone(&lease);
    let anfrage = state.ressourcen().anfordern_haltend(
        lease.clone(),
        crate::ressourcen::Bedarf {
            klasse,
            cpu_einheiten: 1,
            io_einheiten: 1,
            bytes_spitze: spitze,
            bytes_ergebnis_max: ziel_bytes,
            ergebnis: Some(schluessel),
            // Der Ressourcenschlüssel dedupliziert gleiche Arbeiten.
            // Die Planepoche sortiert ein vollständiges älteres Ergebnis
            // aus; verschiedene Warp-Faktoren dürfen parallel existieren.
            absicht: None,
        },
        move |schein| {
            if schein.soll_abbrechen() {
                return Err("Tempo-Angleich abgebrochen".to_string());
            }
            // Test-Build: ein Tor mitten im Lesen — der Worker steht, der Plan wird abgebrochen.
            #[cfg(test)]
            crate::ressourcen::haltepunkt::an_der_datei(&kanonisch);
            let griff = crate::ressourcen::quellanker::GriffQuelle::neu(
                Arc::clone(&leseanker),
                vorher.laenge,
            );
            let roh = crate::decode::lade_begrenzt_aus(
                &kanonisch,
                Box::new(griff),
                usize::try_from(roh_bytes).unwrap_or(usize::MAX),
            )
            .map_err(|e| e.to_string())?;
            if schein.soll_abbrechen() {
                return Err("Tempo-Angleich abgebrochen".to_string());
            }
            let gedehnt = match lokal.as_deref() {
                Some(map) => crate::schnitt_warp::dehne_lokal_mit_abbruch(&roh, map, || {
                    schein.soll_abbrechen()
                })?,
                None => crate::schnitt_warp::dehne_mit_abbruch(&roh, dehnung, || {
                    schein.soll_abbrechen()
                })
                .map_err(|e| e.to_string())?,
            };
            let danach = leseanker.fassung().map_err(|e| e.to_string())?;
            if danach != vorher {
                return Err("Quelle wurde während des Tempo-Angleichs geändert".to_string());
            }
            let bytes = gedehnt
                .frames()
                .saturating_mul(usize::from(gedehnt.kanaele()))
                .saturating_mul(std::mem::size_of::<f32>()) as u64;
            Ok(crate::ressourcen::broker::Erzeugt::neu(gedehnt, bytes))
        },
    );
    let soll_abbrechen = move || abbruch();
    let leihe = super::deck_stream::warte_mit_abbruch(anfrage, &soll_abbrechen)
        .await
        .map_err(|e| format!("{}: {e}", pfad.display()))?;
    Ok((
        crate::schnitt_spieler::Quellbasis::Warp(leihe),
        renderfassung,
    ))
}

/// Der ganze Befehl geht hinueber, nicht seine sechs Felder einzeln — dieselbe
/// Begruendung wie bei `rendere_schnitt`: Ausgepackt waeren es acht Parameter, und
/// eine Reihe gleichartiger Werte laesst sich an der Aufrufstelle vertauschen.
async fn spiele_schnitt(state: &Arc<AppState>, befehl: Command, generation: u64) -> Event {
    let Command::SchnittSpielen {
        id,
        tempo,
        tempo_karte,
        kanonisch,
        clips,
        spuren,
        master_db,
        ab_takt,
    } = befehl
    else {
        // Die Aufrufstelle bindet den Befehl mit `@ Command::SchnittSpielen`;
        // etwas anderes kann hier nicht ankommen.
        return Event::Ok { id: 0 };
    };
    if state.schnitt_generation() != generation {
        return fehler(
            id,
            ErrorCode::Verworfen,
            "Schnittfläche durch einen neueren Auftrag ersetzt".to_string(),
        );
    }
    // Die Rate des Geräts, nicht die des Bounce: Der Spieler rechnet in
    // der Rate, in der er klingt.
    let abtastrate = match state.audio().as_ref() {
        Some(h) => h.abtastrate,
        None => return kein_audio(state, id),
    };
    if let Some(stand) = kanonisch {
        return spiele_schnitt_kanonisch(state, id, stand, generation, master_db, ab_takt).await;
    }
    let uhr = match crate::projekt::schnittuhr::SchnittUhr::neu(tempo, tempo_karte.as_ref()) {
        Ok(u) => Arc::new(u),
        Err(e) => return fehler(id, ErrorCode::BadRequest, e),
    };
    let ab_takt = match ab_takt.map(|t| uhr.referenztakt(t)).transpose() {
        Ok(t) => t,
        Err(e) => return fehler(id, ErrorCode::BadRequest, e),
    };
    let auftrag = match schnitt_auftrag(&uhr, clips, spuren, master_db, abtastrate, state) {
        Ok(a) => a,
        Err(grund) => return fehler(id, ErrorCode::BadRequest, grund),
    };
    let liste = match crate::schnitt_spieler::baue(&auftrag) {
        Ok(l) => l,
        Err(e) => return fehler(id, ErrorCode::BadRequest, e.to_string()),
    };
    // Ab hier geteilt: Der Auftrag überlebt den Aufruf und liegt danach in
    // `SchnittSteuerung::auftrag`.
    let auftrag = Arc::new(auftrag);

    // Was der Cache hat, bleibt; der Rest wird dekodiert — ausserhalb jedes Schlosses,
    // eine Datei nach der anderen. Der Schlüssel ist das Paar (Pfad, Dehnung).
    let mut quellen_karte: std::collections::HashMap<
        (PathBuf, u64),
        crate::schnitt_spieler::Quellbasis,
    > = std::collections::HashMap::new();
    let fehlend = {
        let mut gesehen = std::collections::HashSet::new();
        liste
            .clips
            .iter()
            .filter_map(|c| {
                let key = (
                    c.pfad.clone(),
                    crate::schnitt_warp::quellschluessel(c.dehnung, c.lokaler_warp.as_deref()),
                );
                if quellen_karte.contains_key(&key) || !gesehen.insert(key) {
                    None
                } else {
                    Some((c.pfad.clone(), c.dehnung, c.lokaler_warp.clone()))
                }
            })
            .collect::<Vec<_>>()
    };
    for (pfad, dehnung, lokal) in fehlend {
        if state.schnitt_generation() != generation {
            return fehler(
                id,
                ErrorCode::Verworfen,
                "Schnittfläche durch einen neueren Auftrag ersetzt".into(),
            );
        }
        let key = crate::schnitt_warp::quellschluessel(dehnung, lokal.as_deref());
        match schnitt_quellbasis(state, pfad.clone(), dehnung, lokal, generation).await {
            Ok(basis) => {
                quellen_karte.insert((pfad, key), basis);
            }
            Err(grund) => {
                if state.schnitt_generation() != generation {
                    return fehler(
                        id,
                        ErrorCode::Verworfen,
                        "Schnittfläche durch einen neueren Auftrag ersetzt".into(),
                    );
                }
                return fehler(id, ErrorCode::LadeFehler, grund);
            }
        }
    }
    let quellen: Vec<crate::schnitt_spieler::Quelle> = liste
        .clips
        .iter()
        .map(|c| {
            crate::schnitt_spieler::Quelle::binde_basis(
                c,
                quellen_karte[&(
                    c.pfad.clone(),
                    crate::schnitt_warp::quellschluessel(c.dehnung, c.lokaler_warp.as_deref()),
                )]
                    .clone(),
                abtastrate,
            )
        })
        .collect();
    let bytes: u64 = quellen_karte
        .values()
        .map(crate::schnitt_spieler::Quellbasis::residente_bytes)
        .sum();
    let frames = liste.frames as u64;
    let takte = match uhr.takt_an_sekunden(frames as f64 / f64::from(abtastrate)) {
        Ok(t) => t,
        Err(e) => return fehler(id, ErrorCode::BadRequest, e),
    };
    let je_takt = liste.je_takt;
    let anzahl_quellen = quellen_karte.len();
    let plan = Arc::new(crate::schnitt_renderer::Plan::mit_tafel(
        liste,
        quellen,
        altweg_tafel(&auftrag),
    ));

    let annahme;
    {
        let griff = state.audio();
        let Some(handle) = griff.as_ref() else {
            return kein_audio(state, id);
        };
        let Ok(mut s) = state.schnitt.lock() else {
            return fehler(
                id,
                ErrorCode::Ueberlastet,
                "Schnitt-Steuerung vergiftet".to_string(),
            );
        };
        if s.ladegeneration != generation {
            return fehler(
                id,
                ErrorCode::Verworfen,
                "Schnittfläche durch einen neueren Auftrag ersetzt".to_string(),
            );
        }
        if s.renderer.is_none() {
            let seite = handle
                .schnitt_renderer
                .lock()
                .ok()
                .and_then(|mut g| g.take());
            let Some(seite) = seite else {
                return fehler(
                    id,
                    ErrorCode::KeinAudio,
                    "Die Schnitt-Ringe sind schon vergeben".to_string(),
                );
            };
            match crate::schnitt_renderer::Renderer::starte_mit_broker(
                seite,
                state.ressourcen().clone(),
                tokio::runtime::Handle::current(),
            ) {
                Ok(r) => s.renderer = Some(r),
                Err(e) => {
                    return fehler(
                        id,
                        ErrorCode::KeinAudio,
                        format!("Renderer-Thread startet nicht: {e}"),
                    );
                }
            }
        }
        if !plan_einsetzen(&mut s, handle, plan, frames, master_db, ab_takt, Some(&uhr)) {
            return fehler(
                id,
                ErrorCode::Ueberlastet,
                "Befehlspuffer voll, Befehl verworfen".to_string(),
            );
        }
        // Der geprüfte Auftrag bleibt liegen — `schnittWerte` baut daraus neu, ohne dass
        // die Oberfläche die Clips noch einmal schickt.
        s.plan_generation = generation;
        if let Some(a) = &mut s.annahme {
            a.lade_generation = generation;
        }
        s.auftrag = Some(auftrag);
        s.quellen = quellen_karte;
        s.je_takt = je_takt;
        s.uhr = Some(uhr);
        annahme = s.annahme;
    }
    info!(
        frames,
        takte,
        quellen = anzahl_quellen,
        bytes,
        "Schnittfläche im Abspielkopf"
    );
    Event::SchnittBereit {
        id,
        annahme,
        frames,
        takte,
        dauer_s: frames as f64 / f64::from(abtastrate),
        quellen: anzahl_quellen,
        bytes,
    }
}

/// Derselbe Renderer/Callback-Vertrag; flaches Audio streamt, komplexe Arrangements werden vorab gerechnet.
async fn spiele_schnitt_kanonisch(
    state: &Arc<AppState>,
    id: u32,
    stand: crate::server::protocol::SchnittKanonisch,
    generation: u64,
    master_db: f32,
    ab_takt: Option<f64>,
) -> Event {
    let rate = match state.audio().as_ref() {
        Some(h) => h.abtastrate,
        None => return kein_audio(state, id),
    };
    let abbruchzustand = Arc::clone(state);
    let bereit = match super::arrangement_audio::bereite_live(
        state,
        stand,
        super::arrangement_audio::ArrangementAbsicht {
            klasse: crate::ressourcen::Jobklasse::HoerbaresVorladen,
            bereich: "schnitt-arrangement".into(),
            generation,
            rate,
            quell_bereich: None,
            abbruch: Arc::new(move || abbruchzustand.schnitt_generation() != generation),
        },
    )
    .await
    {
        Ok(p) => p,
        Err(e) => return fehler(id, ErrorCode::LadeFehler, e),
    };
    let (plan, tempokarte, quellen, bytes, anzahl) = match bereit {
        super::arrangement_audio::LiveBereit::Pack(pack) => {
            let tempo = pack.tempo.0[0].bpm;
            let plan = match crate::schnitt::arrangement::ArrangementPack::plan(&pack, tempo) {
                Ok(p) => Arc::new(p),
                Err(e) => return fehler(id, ErrorCode::BadRequest, e),
            };
            let tempokarte = pack.tempo.clone();
            let bytes = pack.bytes();
            let anzahl = pack.stems.len();
            let mut quellen = std::collections::HashMap::new();
            quellen.insert(
                (PathBuf::from("hades-intern-arrangement-pack"), 0),
                crate::schnitt_spieler::Quellbasis::Arrangement { pack, spur: 0 },
            );
            (plan, tempokarte, quellen, bytes, anzahl)
        }
        super::arrangement_audio::LiveBereit::Audio(audio) => {
            let bytes = audio
                .basen
                .values()
                .map(crate::schnitt_spieler::Quellbasis::residente_bytes)
                .sum();
            let anzahl = audio.basen.len();
            let plan = Arc::new(crate::schnitt_renderer::Plan::mit_tafel(
                audio.liste,
                audio.quellen,
                crate::schnitt_live::LiveTafel::neu(audio.basis, None),
            ));
            (plan, audio.tempo, audio.basen, bytes, anzahl)
        }
    };
    let tempo = tempokarte.0[0].bpm;
    let uhr = match crate::projekt::schnittuhr::SchnittUhr::neu(tempo, Some(&tempokarte)) {
        Ok(u) => Arc::new(u),
        Err(e) => return fehler(id, ErrorCode::BadRequest, e),
    };
    let ab_takt = match ab_takt.map(|t| uhr.referenztakt(t)).transpose() {
        Ok(v) => v,
        Err(e) => return fehler(id, ErrorCode::BadRequest, e),
    };
    let frames = plan.liste.frames as u64;
    let je_takt = plan.liste.je_takt;
    let takte = match uhr.takt_an_sekunden(frames as f64 / f64::from(rate)) {
        Ok(t) => t,
        Err(e) => return fehler(id, ErrorCode::BadRequest, e),
    };
    let auftrag = Arc::new(crate::schnitt::Auftrag {
        tempo,
        abtastrate: rate,
        clips: Vec::new(),
        spuren: Vec::new(),
        master_db,
    });
    let annahme;
    {
        let griff = state.audio();
        let Some(handle) = griff.as_ref() else {
            return kein_audio(state, id);
        };
        let Ok(mut s) = state.schnitt.lock() else {
            return fehler(
                id,
                ErrorCode::Ueberlastet,
                "Schnitt-Steuerung vergiftet".into(),
            );
        };
        if s.ladegeneration != generation || handle.abtastrate != rate {
            return fehler(
                id,
                ErrorCode::Verworfen,
                "Arrangement durch einen neueren Stand oder Gerätewechsel ersetzt".into(),
            );
        }
        if s.renderer.is_none() {
            let seite = handle
                .schnitt_renderer
                .lock()
                .ok()
                .and_then(|mut g| g.take());
            let Some(seite) = seite else {
                return fehler(
                    id,
                    ErrorCode::KeinAudio,
                    "Schnitt-Ringe sind schon vergeben".into(),
                );
            };
            match crate::schnitt_renderer::Renderer::starte_mit_broker(
                seite,
                state.ressourcen().clone(),
                tokio::runtime::Handle::current(),
            ) {
                Ok(r) => s.renderer = Some(r),
                Err(e) => {
                    return fehler(
                        id,
                        ErrorCode::KeinAudio,
                        format!("Renderer startet nicht: {e}"),
                    );
                }
            }
        }
        if !plan_einsetzen(&mut s, handle, plan, frames, master_db, ab_takt, Some(&uhr)) {
            return fehler(
                id,
                ErrorCode::Ueberlastet,
                "Befehlspuffer voll, Arrangement nicht übernommen".into(),
            );
        }
        s.plan_generation = generation;
        if let Some(a) = &mut s.annahme {
            a.lade_generation = generation;
        }
        s.auftrag = Some(auftrag);
        s.quellen = quellen;
        s.je_takt = je_takt;
        s.uhr = Some(uhr);
        annahme = s.annahme;
    }
    Event::SchnittBereit {
        id,
        annahme,
        frames,
        takte,
        dauer_s: frames as f64 / f64::from(rate),
        quellen: anzahl,
        bytes,
    }
}

/// Den neuen Plan einsetzen: Epoche zählen, Spieler und Renderer
/// benachrichtigen, Plan und Länge fortschreiben.
///
/// Die einzige Fassung dieser Reihenfolge. `spiele_schnitt` und `schnitt_werte` gehen
/// beide hier durch — zwei Kopien wären zwei Gelegenheiten, die Reihenfolge falsch zu
/// bekommen, und eine falsche Reihenfolge heisst Dauerstille.
fn schnitt_senden(
    s: &mut super::state::SchnittSteuerung,
    handle: &crate::audio::AudioHandle,
    befehle: Vec<AudioBefehl>,
    epoche: Option<u32>,
) -> bool {
    let Some(q) = handle.sende_schnitt(befehle) else {
        return false;
    };
    s.pakete = s.pakete.wrapping_add(1);
    s.annahme = Some(super::protocol::SchnittAnnahme::aus(
        q,
        s.plan_generation,
        epoche.unwrap_or(s.epoche),
    ));
    true
}

fn plan_einsetzen(
    s: &mut super::state::SchnittSteuerung,
    handle: &crate::audio::AudioHandle,
    plan: Arc<crate::schnitt_renderer::Plan>,
    frames: u64,
    master_db: f32,
    ab_takt: Option<f64>,
    uhr: Option<&crate::projekt::schnittuhr::SchnittUhr>,
) -> bool {
    let remap = |paar: (u64, u64)| -> Option<(u64, u64)> {
        let (von, bis) = if let Some(neu) = uhr {
            let von = neu
                .referenztakt(s.takt_an_frame(paar.0, handle.abtastrate)?)
                .ok()?;
            let bis = neu
                .referenztakt(s.takt_an_frame(paar.1, handle.abtastrate)?)
                .ok()?;
            (plan.liste.frame(von) as u64, plan.liste.frame(bis) as u64)
        } else {
            (paar.0.min(frames), paar.1.min(frames))
        };
        (bis > von).then_some((von, bis))
    };
    let schleife_neu = s.schleife.and_then(remap);
    let scrub_neu = s.scrub_vorher.map(|paar| paar.and_then(remap));
    let epoche = s.epoche.wrapping_add(1);
    let laeuft = handle
        .schnitt_stand
        .laeuft
        .load(std::sync::atomic::Ordering::Relaxed);
    let pos = handle
        .schnitt_stand
        .pos
        .load(std::sync::atomic::Ordering::Relaxed);
    // Wo der Renderer als Nächstes ansetzt: Er sagt es nach jedem Block und
    // jeder Übernahme an. Aus beiden Zahlen — Kopf und Zeiger — wird die
    // Wechselstelle, und in einer Schleife liegt sie nie hinter der Naht
    // (der Kopf wickelt bei `bis` zurück und käme dort nie an).
    let zeiger = handle
        .schnitt_stand
        .plan_fertig_bis
        .load(std::sync::atomic::Ordering::Relaxed);
    let uhr_geaendert = s.plan.is_some()
        && uhr.is_some_and(|neu| {
            s.uhr.as_deref().map_or(
                neu.ist_variabel() || s.je_takt != plan.liste.je_takt,
                |alt| alt != neu,
            )
        });
    let umgerechnete_position = if uhr_geaendert {
        uhr.and_then(|neu| {
            neu.referenztakt(s.takt_an_frame(pos, handle.abtastrate)?)
                .ok()
        })
        .map(|takt| plan.liste.frame(takt) as u64)
    } else {
        None
    };
    let (ab, springen) = match ab_takt {
        Some(t) => (plan.liste.frame(t) as u64, true),
        None if uhr_geaendert => (umgerechnete_position.unwrap_or(pos.min(frames)), true),
        None if laeuft => (
            crate::schnitt_renderer::wechselstelle(pos, zeiger, s.schleife),
            false,
        ),
        None => (pos.min(frames), true),
    };
    // Erst der Spieler, dann der Renderer — und nichts davon, wenn der Befehlsring
    // voll ist: Ein Renderer, der schon die neue Epoche füllt, während der Spieler sie
    // nicht kennt, wäre Dauerstille.
    let epoche_befehl = if springen {
        AudioBefehl::SchnittSpringen(ab, epoche)
    } else {
        AudioBefehl::SchnittEpoche(epoche, ab)
    };
    // Epoche, Masterpegel und Dateiende sind ein angenommener Auftrag.
    let mut befehle = vec![
        epoche_befehl,
        AudioBefehl::SchnittMasterDb(master_db),
        AudioBefehl::SchnittFrames(frames),
    ];
    if schleife_neu != s.schleife {
        befehle.push(match schleife_neu {
            Some((von, bis)) => AudioBefehl::SchnittLoop(von, bis),
            None => AudioBefehl::SchnittLoopAus,
        });
    }
    if !schnitt_senden(s, handle, befehle, Some(epoche)) {
        return false;
    }
    s.epoche = epoche;
    if schleife_neu != s.schleife
        && let Some(r) = &s.renderer
    {
        r.sende(match schleife_neu {
            Some((von, bis)) => crate::schnitt_renderer::RendererBefehl::Schleife { von, bis },
            None => crate::schnitt_renderer::RendererBefehl::SchleifeAus,
        });
    }
    s.schleife = schleife_neu;
    s.scrub_vorher = scrub_neu;
    if let Some(r) = &s.renderer {
        r.sende(crate::schnitt_renderer::RendererBefehl::Plan {
            plan: Arc::clone(&plan),
            epoche,
            ab,
            sprung: springen,
        });
    }
    s.plan = Some(plan);
    s.frames = frames;
    true
}

/// `schnittWerte`: nur die Spurwerte und den Summenregler austauschen.
///
/// Die Clips kommen aus `SchnittSteuerung::auftrag` — dem geprüften Auftrag,
/// der die laufende Fläche gebaut hat. Gebaut wird trotzdem neu — Spurpegel,
/// Panorama und die Hörbarkeit stecken in den einzelnen Abspielclips
/// (`schnitt_spieler::uebersetze`), nicht in einer Tabelle daneben.
fn schnitt_werte(
    state: &AppState,
    id: u32,
    mut spuren: Vec<crate::server::protocol::SchnittSpur>,
    master_db: f32,
) -> Event {
    let griff = state.audio();
    let Some(handle) = griff.as_ref() else {
        return kein_audio(state, id);
    };
    let abtastrate = handle.abtastrate;
    let Ok(mut s) = state.schnitt.lock() else {
        return fehler(
            id,
            ErrorCode::Ueberlastet,
            "Schnitt-Steuerung vergiftet".to_string(),
        );
    };
    let Some(alt) = s.auftrag.clone() else {
        return fehler(
            id,
            ErrorCode::BadRequest,
            "keine Fläche im Abspielkopf - erst schnittSpielen".to_string(),
        );
    };
    if s.quellen
        .values()
        .any(|b| matches!(b, crate::schnitt_spieler::Quellbasis::Arrangement { .. }))
    {
        return fehler(id,ErrorCode::BadRequest,"Kanonische Regleränderung braucht die bestätigte Root-Spuradresse; Fläche neu schicken".into());
    }
    // Die Rate des Auftrags muss die des Geräts sein. Sie kann es nur dann nicht sein,
    // wenn zwischendurch das Gerät wechselte — und dann fällt der Auftrag ohnehin.
    if alt.abtastrate != abtastrate {
        return fehler(
            id,
            ErrorCode::BadRequest,
            "Abtastrate hat gewechselt - Fläche neu schicken".to_string(),
        );
    }
    if let Some(uhr) = &s.uhr
        && let Err(e) = schnittzeit::spuren(&mut spuren, uhr)
    {
        return fehler(id, ErrorCode::BadRequest, e);
    }
    let mut neu = (*alt).clone();
    neu.spuren = match schnitt_spuren_vom_draht(spuren) {
        Ok(s) => s,
        Err(grund) => return fehler(id, ErrorCode::BadRequest, grund),
    };
    neu.master_db = master_db;
    let liste = match crate::schnitt_spieler::baue(&neu) {
        Ok(l) => l,
        Err(e) => return fehler(id, ErrorCode::BadRequest, e.to_string()),
    };
    // Die Quellen sind dieselben. Fehlt trotzdem eine, ist etwas anderes
    // schiefgegangen als hier; dann sagt die Antwort das und die Oberfläche schickt
    // die Fläche neu, statt dass eine halbe Fläche klingt.
    let mut quellen = Vec::with_capacity(liste.clips.len());
    for c in &liste.clips {
        let key = (
            c.pfad.clone(),
            crate::schnitt_warp::quellschluessel(c.dehnung, c.lokaler_warp.as_deref()),
        );
        let Some(basis) = s.quellen.get(&key) else {
            return fehler(
                id,
                ErrorCode::BadRequest,
                format!(
                    "{} liegt nicht mehr im Speicher - Fläche neu schicken",
                    c.pfad.display()
                ),
            );
        };
        quellen.push(crate::schnitt_spieler::Quelle::binde_basis(
            c,
            basis.clone(),
            abtastrate,
        ));
    }
    // Die Länge ändert sich hier nicht. `frames` zählt alle Clips, auch stumme
    // (`schnitt_spieler::baue`) — eine stumm geschaltete Spur macht die Fläche nicht
    // kürzer.
    let frames = liste.frames as u64;
    let takte = s
        .takt_an_frame(frames, abtastrate)
        .unwrap_or_else(|| liste.takt(liste.frames));
    let plan = Arc::new(crate::schnitt_renderer::Plan::mit_tafel(
        liste,
        quellen,
        altweg_tafel(&neu),
    ));
    if s.renderer.is_none() {
        return fehler(
            id,
            ErrorCode::BadRequest,
            "kein Abspielkopf - erst schnittSpielen".to_string(),
        );
    }
    if !plan_einsetzen(&mut s, handle, plan, frames, master_db, None, None) {
        return fehler(
            id,
            ErrorCode::Ueberlastet,
            "Befehlspuffer voll, Befehl verworfen".to_string(),
        );
    }
    s.auftrag = Some(Arc::new(neu));
    let bytes: u64 = s
        .quellen
        .values()
        .map(crate::schnitt_spieler::Quellbasis::residente_bytes)
        .sum();
    let anzahl_quellen = s.quellen.len();
    Event::SchnittBereit {
        id,
        annahme: s.annahme,
        frames,
        takte,
        dauer_s: frames as f64 / f64::from(abtastrate),
        quellen: anzahl_quellen,
        bytes,
    }
}

/// Die Live-Tafel eines Altweg-Plans: je Spur des Auftrags ein Platz, die Basis aus denselben Werten, die
/// `schnitt_spieler::uebersetze` in die Abspielclips rechnet.
fn altweg_tafel(auftrag: &crate::schnitt::Auftrag) -> crate::schnitt_live::LiveTafel {
    crate::schnitt_live::LiveTafel::neu(
        auftrag
            .spuren
            .iter()
            .enumerate()
            .map(|(i, s)| crate::schnitt_live::SpurBasis::altweg(i, s))
            .collect(),
        None,
    )
}

/// Höchstens eine Live-Epoche je so viel Zeit. Jede Epoche setzt im Renderer die Ketten zurück, rechnet 200 ms
/// Vorlauf und den Vorrat ab der Wechselstelle neu. Dazwischen tragen die Blöcke die Werte aus der Tafel.
const LIVE_EPOCHE_ABSTAND: std::time::Duration = std::time::Duration::from_millis(100);

/// Den laufenden Plan ab der Wechselstelle mit seiner Live-Tafel weiterrechnen lassen: derselbe Plan (ein `Arc`),
/// eine neue Epoche — der Renderer behält Quellen und Vorhalte (`plan_uebernehmen`), der Spieler blendet an der Stelle.
/// Kein Neubau, kein Job.
///
/// Gebündelt: Ohne `erzwingen` geht höchstens eine Epoche je [`LIVE_EPOCHE_ABSTAND`] hinaus; ein Wert im Abstand
/// steht schon in der Tafel und wird als offen gemerkt — die nächste Live-Nachricht nach dem Abstand oder das Behalten
/// (`schnittBasisWerte`, mit `erzwingen`) holt die Epoche nach.
fn schnitt_live_hoeren(
    s: &mut super::state::SchnittSteuerung,
    handle: &crate::audio::AudioHandle,
    plan: Arc<crate::schnitt_renderer::Plan>,
    erzwingen: bool,
) -> bool {
    let jetzt = std::time::Instant::now();
    let vorige_klingt_nicht = handle
        .schnitt_stand
        .laeuft
        .load(std::sync::atomic::Ordering::Relaxed)
        && handle
            .schnitt_stand
            .epoche_gespielt
            .load(std::sync::atomic::Ordering::Relaxed)
            < s.epoche;
    if !erzwingen
        && (vorige_klingt_nicht
            || s.live_epoche_zuletzt
                .is_some_and(|t| jetzt.duration_since(t) < LIVE_EPOCHE_ABSTAND))
    {
        s.live_epoche_offen = true;
        return true;
    }
    let master_db = s.auftrag.as_ref().map_or(0.0, |a| a.master_db);
    let frames = s.frames;
    if !plan_einsetzen(s, handle, plan, frames, master_db, None, None) {
        return false;
    }
    s.live_epoche_zuletzt = Some(jetzt);
    s.live_epoche_offen = false;
    true
}

/// `schnittSpurLive`: ein Live-Wert in die Tafel des laufenden Plans. Steuerpfad: ein Schloss, wenige atomare
/// Speicherungen, höchstens ein Befehlspaket an den Spieler und eine Absicht im Postfach des Renderers.
fn schnitt_spur_live(
    state: &AppState,
    id: u32,
    spur: Option<usize>,
    werte: crate::schnitt_live::LiveWerte,
    master_db: Option<f32>,
) -> Event {
    let griff = state.audio();
    let Some(handle) = griff.as_ref() else {
        return kein_audio(state, id);
    };
    let Ok(mut s) = state.schnitt.lock() else {
        return fehler(
            id,
            ErrorCode::Ueberlastet,
            "Schnitt-Steuerung vergiftet".to_string(),
        );
    };
    let Some(plan) = s.plan.clone() else {
        return fehler(
            id,
            ErrorCode::BadRequest,
            "keine Fläche im Abspielkopf - erst schnittSpielen".to_string(),
        );
    };
    if master_db.is_some_and(|m| !m.is_finite()) {
        return fehler(
            id,
            ErrorCode::BadRequest,
            "Summenregler ist keine endliche Zahl".to_string(),
        );
    }
    let hat_spurwert = werte.gain.is_some()
        || werte.pan.is_some()
        || werte.kette.is_some()
        || werte.hand.is_some();
    let geaendert = match spur {
        Some(nr) => {
            let Some(platz) = plan.live.platz_fuer(nr) else {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Spur {} hat im laufenden Plan keinen Live-Platz", nr + 1),
                );
            };
            match plan.live.schreibe(platz, &werte) {
                Ok(g) => g,
                Err(satz) => return fehler(id, ErrorCode::BadRequest, satz),
            }
        }
        None if hat_spurwert => {
            return fehler(
                id,
                ErrorCode::BadRequest,
                "Ein Spurwert braucht die Spur".to_string(),
            );
        }
        None => false,
    };
    if let Some(m) = master_db {
        // Der Summenregler ist schon ein geglätteter Wert im Spieler (TAU_MASTER_MS): ein Befehl genügt. Der gehaltene
        // Auftrag nimmt ihn auf, damit die nächste Epoche ihn nicht auf den alten Wert zurückstellt.
        if let Some(a) = s.auftrag.as_mut() {
            Arc::make_mut(a).master_db = m;
        }
        if !geaendert
            && !schnitt_senden(&mut s, handle, vec![AudioBefehl::SchnittMasterDb(m)], None)
        {
            return fehler(
                id,
                ErrorCode::Ueberlastet,
                "Befehlspuffer voll, Wert verworfen".to_string(),
            );
        }
    }
    if (geaendert || s.live_epoche_offen)
        && !schnitt_live_hoeren(&mut s, handle, plan.clone(), false)
    {
        return fehler(
            id,
            ErrorCode::Ueberlastet,
            "Befehlspuffer voll, Wert verworfen".to_string(),
        );
    }
    // Die Hand über einer eingebrannten Fahrt unter −40 dB rechnet kein Verhältnis: Der Wert steht in der Tafel, wirkt
    // aber erst, wo die Fahrt lauter ist. Das sagt ein Satz, statt still nichts zu tun.
    if let (Some(nr), Some(Some(_))) = (spur, werte.hand)
        && let Some(platz) = plan.live.platz_fuer(nr)
        && plan.live.hand_zu_leise(
            platz,
            handle
                .schnitt_stand
                .pos
                .load(std::sync::atomic::Ordering::Relaxed),
        )
    {
        return fehler(
            id,
            ErrorCode::BadRequest,
            "Die eingebrannte Pegelfahrt liegt hier unter -40 dB; die Hand hält den eingebrannten Pegel, bis die Fahrt lauter wird".to_string(),
        );
    }
    Event::Ok { id }
}

/// `schnittBasisWerte`: der losgelassene Wert wird die Basis des laufenden Plans — ohne Epoche und ohne Job, solange
/// er dem zuletzt gehörten gleicht. Im Altweg nimmt ihn auch der gehaltene Auftrag auf.
fn schnitt_basis_werte(
    state: &AppState,
    id: u32,
    spuren: Vec<crate::server::protocol::SchnittBasisSpur>,
    master_db: Option<f32>,
) -> Event {
    let griff = state.audio();
    let Some(handle) = griff.as_ref() else {
        return kein_audio(state, id);
    };
    let Ok(mut s) = state.schnitt.lock() else {
        return fehler(
            id,
            ErrorCode::Ueberlastet,
            "Schnitt-Steuerung vergiftet".to_string(),
        );
    };
    let Some(plan) = s.plan.clone() else {
        return fehler(
            id,
            ErrorCode::BadRequest,
            "keine Fläche im Abspielkopf - erst schnittSpielen".to_string(),
        );
    };
    if master_db.is_some_and(|m| !m.is_finite())
        || spuren.iter().any(|sp| {
            sp.db.is_some_and(|d| !d.is_finite()) || sp.pan.is_some_and(|p| !p.is_finite())
        })
    {
        return fehler(
            id,
            ErrorCode::BadRequest,
            "Ein Basiswert ist keine endliche Zahl".to_string(),
        );
    }
    // Erst alles prüfen, dann schreiben: Ein Fehler an der dritten Spur lässt die ersten beiden nicht halb stehen.
    let mut plaetze = Vec::with_capacity(spuren.len());
    for sp in &spuren {
        let Some(platz) = plan.live.platz_fuer(sp.spur) else {
            return fehler(
                id,
                ErrorCode::BadRequest,
                format!(
                    "Spur {} hat im laufenden Plan keinen Live-Platz",
                    sp.spur + 1
                ),
            );
        };
        plaetze.push(platz);
    }
    let mut geaendert = false;
    for (sp, &platz) in spuren.iter().zip(&plaetze) {
        let werte = crate::schnitt_live::LiveWerte {
            gain: sp.db.map(crate::schnitt::db_zu_linear_bounce),
            pan: sp.pan,
            kette: sp.kette.map(Into::into),
            hand: None,
        };
        match plan.live.schreibe(platz, &werte) {
            Ok(g) => geaendert |= g,
            Err(satz) => return fehler(id, ErrorCode::BadRequest, satz),
        }
    }
    if let Some(a) = s.auftrag.as_mut() {
        let a = Arc::make_mut(a);
        for sp in &spuren {
            if let Some(spur) = a.spuren.get_mut(sp.spur) {
                if let Some(db) = sp.db {
                    spur.db = db;
                }
                if let Some(pan) = sp.pan {
                    spur.pan = pan;
                }
                if let Some(kette) = sp.kette {
                    spur.kette = kette.into();
                }
            }
        }
        if let Some(m) = master_db {
            a.master_db = m;
        }
    }
    if let Some(m) = master_db
        && !geaendert
        && !schnitt_senden(&mut s, handle, vec![AudioBefehl::SchnittMasterDb(m)], None)
    {
        return fehler(
            id,
            ErrorCode::Ueberlastet,
            "Befehlspuffer voll, Wert verworfen".to_string(),
        );
    }
    // Behalten holt eine gebündelte Live-Epoche nach.
    if (geaendert || s.live_epoche_offen) && !schnitt_live_hoeren(&mut s, handle, plan, true) {
        return fehler(
            id,
            ErrorCode::Ueberlastet,
            "Befehlspuffer voll, Wert verworfen".to_string(),
        );
    }
    Event::Ok { id }
}

/// Ein Sprung ist eine neue Epoche — erst der Spieler, dann der
/// Renderer, wie in `spiele_schnitt`.
///
/// Der Befehlsring kann voll sein (`Ueberlastet`). Der Renderer verliert dabei
/// nichts: Er pollt ohnehin im Millisekundentakt.
fn schnitt_sprung(
    s: &mut super::state::SchnittSteuerung,
    handle: &crate::audio::AudioHandle,
    ziel: u64,
) -> bool {
    let epoche = s.epoche.wrapping_add(1);
    if !schnitt_senden(
        s,
        handle,
        vec![AudioBefehl::SchnittSpringen(ziel, epoche)],
        Some(epoche),
    ) {
        return false;
    }
    s.epoche = epoche;
    if let Some(r) = &s.renderer {
        r.sende(crate::schnitt_renderer::RendererBefehl::Springen { ab: ziel, epoche });
    }
    true
}

/// Die Schleife setzen — die Naht kennt danach der Spieler selbst.
///
/// Steht der Kopf vor der Naht (`pos < bis`), wird nur gesagt, dass es sie gibt:
/// kein Sprung, keine neue Epoche, kein Loch.
fn schnitt_schleife(
    s: &mut super::state::SchnittSteuerung,
    handle: &crate::audio::AudioHandle,
    von: u64,
    bis: u64,
) -> bool {
    // Erst der Spieler, dann der Renderer, und nichts davon, wenn der Befehlsring voll
    // ist.
    let pos = handle
        .schnitt_stand
        .pos
        .load(std::sync::atomic::Ordering::Relaxed);
    let sprung = pos >= bis;
    let epoche = s.epoche.wrapping_add(1);
    let mut befehle = vec![AudioBefehl::SchnittLoop(von, bis)];
    if sprung {
        befehle.push(AudioBefehl::SchnittSpringen(von, epoche));
    }
    // Eine Annahme fuer Naht und Heilsprung.
    if !schnitt_senden(s, handle, befehle, sprung.then_some(epoche)) {
        return false;
    }
    if let Some(r) = &s.renderer {
        r.sende(crate::schnitt_renderer::RendererBefehl::Schleife { von, bis });
        if sprung {
            r.sende(crate::schnitt_renderer::RendererBefehl::Springen { ab: von, epoche });
        }
    }
    s.schleife = Some((von, bis));
    if sprung {
        s.epoche = epoche;
    }
    true
}

/// Die Schleife abschalten: Spieler und Renderer laufen hinter der Naht
/// linear weiter. Kein Sprung — der Kopf bleibt, wo er ist.
fn schnitt_schleife_aus(
    s: &mut super::state::SchnittSteuerung,
    handle: &crate::audio::AudioHandle,
) -> bool {
    // Dieselbe Reihenfolge wie beim Setzen, aus demselben Grund — und hier
    // ist sie doppelt wichtig: Ein Renderer, der die Naht schon vergessen
    // hat, während der Spieler noch wickelt, fände nach dem Wickeln nichts
    // mehr bei `von`.
    if !schnitt_senden(s, handle, vec![AudioBefehl::SchnittLoopAus], None) {
        return false;
    }
    if let Some(r) = &s.renderer {
        r.sende(crate::schnitt_renderer::RendererBefehl::SchleifeAus);
    }
    s.schleife = None;
    true
}

/// Wie viel ein Scrub-Schritt hörbar macht — 4096 Frames sind 85 ms bei
/// 48 kHz, also genau zwei Blöcke des Renderers.
///
/// Kürzer wäre nach einem Sprung kaum noch Material da, bevor der Zeiger
/// weiterzieht; länger klänge jeder Schritt nach einem eigenen Anspielen
/// statt nach einer Bewegung.
const SCRUB_FRAMES: u64 = 4096;

/// Das hörbare Fenster zu einer Zeigerstelle: `(von, bis, start)` — der
/// Bereich, der in Schleife läuft, und die Stelle, an der der Kopf einsetzt.
/// `None`, wenn die Fläche keine Länge hat.
///
/// Rein, damit die drei Randfälle ohne Audio-Handle geprüft werden können:
/// mitten drin, am Ende der Fläche (das Fenster rutscht nach hinten, der
/// Kopf bleibt vorn) und eine Fläche, die kürzer ist als das Fenster.
fn scrub_fenster(zeiger: u64, frames: u64) -> Option<(u64, u64, u64)> {
    let bis = zeiger.saturating_add(SCRUB_FRAMES).min(frames);
    let von = bis.saturating_sub(SCRUB_FRAMES);
    if bis <= von {
        return None;
    }
    // `bis - 1` ist sicher: `bis > von >= 0`. Und `zeiger >= von` gilt
    // immer, weil `von` höchstens `zeiger` sein kann.
    Some((von, bis, zeiger.min(bis - 1)))
}

/// Ein Schritt beim Ziehen im Lineal — Scrubbing ist eine kurze Schleife,
/// die dem Zeiger folgt.
///
/// Der Callback braucht dafür nichts Eigenes: Die Naht, das Wickeln und die Hülle
/// sind die der Schleife. Der Steuerpfad legt bei jedem Schritt ein Fenster von
/// [`SCRUB_FRAMES`] ab dem Zeiger, springt hinein und spielt; hört das Nachziehen
/// auf, wiederholt sich dasselbe Fenster, bis der nächste Schritt kommt.
fn schnitt_scrub(
    s: &mut super::state::SchnittSteuerung,
    handle: &crate::audio::AudioHandle,
    zeiger: u64,
    frames: u64,
) -> bool {
    // Eine Fläche ohne Länge: nichts zu hören, und kein Fehler — der Zeiger
    // darf über sie ziehen.
    let Some((von, bis, start)) = scrub_fenster(zeiger, frames) else {
        return true;
    };
    // Der Kopf gehört an den Zeiger, nicht an den Fensteranfang — die zwei fallen nur
    // am Ende der Fläche auseinander. Weil ohnehin gesprungen wird, braucht die Naht
    // keinen eigenen Heilsprung: Der Sprung hinter ihr überschreibt jedes Ziel, das
    // der Spieler beim Setzen der Naht selbst nähme (`setze_schleife`).
    let epoche = s.epoche.wrapping_add(1);
    if !schnitt_senden(
        s,
        handle,
        vec![
            AudioBefehl::SchnittLoop(von, bis),
            AudioBefehl::SchnittSpringen(start, epoche),
            AudioBefehl::SchnittPlay(true),
        ],
        Some(epoche),
    ) {
        return false;
    }
    if let Some(r) = &s.renderer {
        r.sende(crate::schnitt_renderer::RendererBefehl::Schleife { von, bis });
        r.sende(crate::schnitt_renderer::RendererBefehl::Springen { ab: start, epoche });
    }
    if s.scrub_vorher.is_none() {
        s.scrub_vorher = Some(s.schleife);
    }
    s.schleife = Some((von, bis));
    s.epoche = epoche;
    true
}

/// Anhalten als ein Paket: Pause, wahlweise die Schleife von vor einem offenen
/// Scrub, wahlweise ein Sprung.
///
/// `scrub` ist `None`, wenn kein Scrub offen ist — dann bleibt die Schleife, wie
/// sie ist. `Some` stellt `vorher` wieder her (auch „keine Schleife“) und beendet
/// den Scrub.
fn schnitt_anhalten(
    s: &mut super::state::SchnittSteuerung,
    handle: &crate::audio::AudioHandle,
    scrub: Option<Option<(u64, u64)>>,
    ziel: Option<u64>,
) -> bool {
    let epoche = s.epoche.wrapping_add(1);
    let mut befehle = Vec::with_capacity(3);
    befehle.push(AudioBefehl::SchnittPlay(false));
    let sprung = match scrub {
        Some(Some((von, bis))) => {
            befehle.push(AudioBefehl::SchnittLoop(von, bis));
            let stelle = ziel.unwrap_or_else(|| {
                handle
                    .schnitt_stand
                    .pos
                    .load(std::sync::atomic::Ordering::Relaxed)
            });
            if stelle >= bis { Some(von) } else { ziel }
        }
        Some(None) => {
            befehle.push(AudioBefehl::SchnittLoopAus);
            ziel
        }
        None => ziel,
    };
    if let Some(z) = sprung {
        befehle.push(AudioBefehl::SchnittSpringen(z, epoche));
    }
    if !schnitt_senden(s, handle, befehle, sprung.map(|_| epoche)) {
        return false;
    }
    if let Some(r) = &s.renderer {
        use crate::schnitt_renderer::RendererBefehl;
        // Die Folge je Fall: Schleife vor Sprung, wie in `schnitt_schleife`; ohne Schleife
        // erst der Sprung, dann das Aus.
        match scrub {
            Some(Some((von, bis))) => {
                r.sende(RendererBefehl::Schleife { von, bis });
                if let Some(z) = sprung {
                    r.sende(RendererBefehl::Springen { ab: z, epoche });
                }
            }
            Some(None) => {
                if let Some(z) = sprung {
                    r.sende(RendererBefehl::Springen { ab: z, epoche });
                }
                r.sende(RendererBefehl::SchleifeAus);
            }
            None => {
                if let Some(z) = sprung {
                    r.sende(RendererBefehl::Springen { ab: z, epoche });
                }
            }
        }
    }
    if let Some(vorher) = scrub {
        s.schleife = vorher;
        s.scrub_vorher = None;
    }
    if sprung.is_some() {
        s.epoche = epoche;
    }
    true
}

/// Losgelassen: anhalten, wahlweise an die zuletzt gezogene Stelle springen,
/// und die Schleife von vor dem Scrub zurückholen.
///
/// Lief gar kein Scrub, passiert nichts — ein `scrubAus` aus dem Nichts
/// darf keine laufende Wiedergabe anhalten.
fn schnitt_scrub_aus(
    s: &mut super::state::SchnittSteuerung,
    handle: &crate::audio::AudioHandle,
    ziel: Option<u64>,
) -> bool {
    // Gelesen, nicht genommen. Ein `take()` hier oben hätte die gemerkte Schleife
    // schon verzehrt, bevor sie wieder gesetzt ist — und ein zweiter Versuch der
    // Oberfläche fände nichts mehr vor, weil ein leeres `scrub_vorher` heisst „es
    // läuft kein Scrub".
    let Some(vorher) = s.scrub_vorher else {
        return true;
    };
    schnitt_anhalten(s, handle, Some(vorher), ziel)
}

/// `schnittTransport`: Play, Pause, Stop, Springen, Loop.
fn schnitt_transport(
    state: &AppState,
    id: u32,
    aktion: SchnittAktion,
    takt: Option<f64>,
    von: Option<f64>,
    bis: Option<f64>,
) -> Event {
    let griff = state.audio();
    let Some(handle) = griff.as_ref() else {
        return kein_audio(state, id);
    };
    let Ok(mut s) = state.schnitt.lock() else {
        return fehler(
            id,
            ErrorCode::Ueberlastet,
            "Schnitt-Steuerung vergiftet".to_string(),
        );
    };
    let Some(plan) = s.plan.as_ref().map(Arc::clone) else {
        return fehler(
            id,
            ErrorCode::BadRequest,
            "Keine Schnittfläche im Abspielkopf — erst schnittSpielen".to_string(),
        );
    };
    // Alle Nutzerpositionen sind musikalische Takte; Liste/DSP erhält Referenztakte.
    let uhr = s.uhr.clone();
    let frame = |t: f64| -> Result<u64, String> {
        let r = match &uhr {
            Some(u) => u.referenztakt(t)?,
            None => t,
        };
        Ok(plan.liste.frame(r) as u64)
    };
    let pakete_vorher = s.pakete;
    let angenommen = match aktion {
        SchnittAktion::Play => {
            schnitt_senden(&mut s, handle, vec![AudioBefehl::SchnittPlay(true)], None)
        }
        SchnittAktion::Pause => {
            schnitt_senden(&mut s, handle, vec![AudioBefehl::SchnittPlay(false)], None)
        }
        // Pause und Sprung an den Anfang als ein Paket. Ein offener Scrub endet mit — Stop
        // ist die stärkere Absicht, und ohne das bliebe das 85-ms-Fenster als Schleife
        // stehen, wenn kein `scrubAus` mehr kommt (ein MCP-Lauf, der nur `stop` schickt).
        SchnittAktion::Stop => {
            let scrub = s.scrub_vorher;
            schnitt_anhalten(&mut s, handle, scrub, Some(0))
        }
        SchnittAktion::Springen => {
            let Some(t) = takt else {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    "springen braucht takt".to_string(),
                );
            };
            if !t.is_finite() {
                return fehler(id, ErrorCode::BadRequest, "takt ist keine Zahl".to_string());
            }
            schnitt_sprung(
                &mut s,
                handle,
                match frame(t) {
                    Ok(f) => f,
                    Err(e) => return fehler(id, ErrorCode::BadRequest, e),
                },
            )
        }
        SchnittAktion::Loop => {
            let (Some(a), Some(b)) = (von, bis) else {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    "loop braucht von und bis".to_string(),
                );
            };
            if !a.is_finite() || !b.is_finite() {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    "von und bis sind keine Zahlen".to_string(),
                );
            }
            // `frame()` klemmt auf die Fläche; erst danach steht fest, ob
            // noch eine Länge übrig ist. Ein Bereich ohne Länge wäre im
            // Callback eine Naht je Frame.
            let (fa, fb) = (
                match frame(a) {
                    Ok(f) => f,
                    Err(e) => return fehler(id, ErrorCode::BadRequest, e),
                },
                match frame(b.max(a)) {
                    Ok(f) => f,
                    Err(e) => return fehler(id, ErrorCode::BadRequest, e),
                },
            );
            if fb <= fa {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    "loop braucht bis > von".to_string(),
                );
            }
            // Ein Bereich von Hand ist die jüngere Absicht als ein laufender
            // Scrub: Er darf ihn beim Loslassen nicht wieder wegräumen.
            s.scrub_vorher = None;
            schnitt_schleife(&mut s, handle, fa, fb)
        }
        SchnittAktion::LoopAus => {
            s.scrub_vorher = None;
            schnitt_schleife_aus(&mut s, handle)
        }
        SchnittAktion::Scrub => {
            let Some(t) = takt else {
                return fehler(id, ErrorCode::BadRequest, "scrub braucht takt".to_string());
            };
            if !t.is_finite() {
                return fehler(id, ErrorCode::BadRequest, "takt ist keine Zahl".to_string());
            }
            let frames = plan.liste.frames as u64;
            schnitt_scrub(
                &mut s,
                handle,
                match frame(t) {
                    Ok(f) => f,
                    Err(e) => return fehler(id, ErrorCode::BadRequest, e),
                },
                frames,
            )
        }
        SchnittAktion::ScrubAus => {
            // `takt` ist hier freiwillig: Die Oberfläche weiss, wo der Zeiger
            // losliess, und der Kopf steht sonst irgendwo im letzten Fenster.
            let ziel = match takt {
                Some(t) if t.is_finite() => Some(match frame(t) {
                    Ok(f) => f,
                    Err(e) => return fehler(id, ErrorCode::BadRequest, e),
                }),
                Some(_) => {
                    return fehler(id, ErrorCode::BadRequest, "takt ist keine Zahl".to_string());
                }
                None => None,
            };
            schnitt_scrub_aus(&mut s, handle, ziel)
        }
    };
    if angenommen {
        // Nur ein Befehl, der wirklich ein Paket abgegeben hat, nennt dessen Annahme.
        // Sonst stünde hier die Nummer eines älteren.
        match s.annahme {
            Some(annahme) if s.pakete != pakete_vorher => Event::SchnittAngenommen { id, annahme },
            _ => Event::Ok { id },
        }
    } else {
        fehler(
            id,
            ErrorCode::Ueberlastet,
            "Befehlspuffer voll, Befehl verworfen".to_string(),
        )
    }
}

/// `schnittEntladen`: Renderer leeren, Spieler halten und an den Anfang,
/// Plan und Quellen weg. Der Renderer-Thread bleibt — er kostet nichts,
/// solange er keinen Plan hat.
fn schnitt_entladen(state: &AppState, id: u32) -> Event {
    // Auch ein Entladen ist eine neuere Nutzerabsicht.
    let generation = state.neue_schnitt_generation();
    let griff = state.audio();
    let Some(handle) = griff.as_ref() else {
        return kein_audio(state, id);
    };
    let Ok(mut s) = state.schnitt.lock() else {
        return fehler(
            id,
            ErrorCode::Ueberlastet,
            "Schnitt-Steuerung vergiftet".to_string(),
        );
    };
    // Eine später eingegangene neue Fläche gewinnt auch dann, wenn sie ihre
    // Quellen noch vorbereitet. Das ältere Entladen darf sie nicht nach
    // seinem kurzen Audio-Lock-Fenster wieder beseitigen.
    if s.ladegeneration != generation {
        return fehler(
            id,
            ErrorCode::Verworfen,
            "Entladen durch eine neuere Schnittflächen-Absicht ersetzt".to_string(),
        );
    }
    // Die Schleife gehört zur Fläche und geht mit ihr. Bliebe sie stehen, wickelte der
    // Kopf bei der nächsten Fläche an einer Naht, die niemand gesetzt hat.
    let epoche = s.epoche.wrapping_add(1);
    if !schnitt_senden(
        &mut s,
        handle,
        vec![
            AudioBefehl::SchnittPlay(false),
            AudioBefehl::SchnittLoopAus,
            AudioBefehl::SchnittSpringen(0, epoche),
        ],
        Some(epoche),
    ) {
        return fehler(
            id,
            ErrorCode::Ueberlastet,
            "Befehlspuffer voll, Befehl verworfen".to_string(),
        );
    }
    if let Some(r) = &s.renderer {
        r.sende(crate::schnitt_renderer::RendererBefehl::Leeren);
        r.sende(crate::schnitt_renderer::RendererBefehl::SchleifeAus);
        r.sende(crate::schnitt_renderer::RendererBefehl::Springen { ab: 0, epoche });
    }
    s.epoche = epoche;
    s.scrub_vorher = None;
    s.schleife = None;
    s.plan = None;
    // Der Auftrag geht mit dem Plan: Ohne Fläche gibt es nichts, dessen Werte man noch
    // ändern könnte.
    s.auftrag = None;
    s.quellen.clear();
    s.je_takt = 0.0;
    s.uhr = None;
    s.frames = 0;
    Event::Ok { id }
}

/// Liest einen Ordner ein und antwortet mit dem Ergebnis.
///
/// Läuft in `spawn_blocking`: Ein Durchlauf über tausende Dateien öffnet jede
/// einzelne, um ihren Kopf zu lesen. Im Executor-Thread würde das jede andere
/// Verbindung blockieren, auch die, die gerade Statusberichte erwartet.
fn spitze_dbfs(spitze: f32) -> f32 {
    if spitze > 0.0 && spitze.is_finite() {
        (20.0 * spitze.log10()).max(-120.0)
    } else {
        -120.0
    }
}

/// Rendert die Schnittfläche — als Export der Engine: `lauf` ist sein Eintrag im Verzeichnis. Die Antwort
/// geht an die bestellende Verbindung; dieselbe Antwort geht als `exportFertig`, `exportFehler` oder
/// `exportAbgebrochen` an alle.
async fn rendere_schnitt_mit_masterauftrag(
    state: &Arc<AppState>,
    befehl: Command,
    melder: &tokio::sync::mpsc::Sender<Event>,
    lauf: ExportLauf,
    master_auftrag: Option<crate::audio::masterauftrag::MasterSchnappschuss>,
) -> Event {
    let antwort = rendere_schnitt_arbeit(state, befehl, melder, &lauf, master_auftrag).await;
    lauf.melde_ergebnis(&antwort);
    antwort
}

/// Der Writer meldet denselben Endanteil je Block. Diese Anzeige ist keine
/// Fertig-/Fehlerantwort und kein Ende des Workers oder seiner Leihe.
fn schnitt_fortschritt_melden(stand: crate::schnitt::Fortschritt, zuletzt: &mut f32) -> bool {
    if stand.anteil >= 1.0 {
        if stand.frames != stand.frames_gesamt || *zuletzt >= 1.0 {
            return false;
        }
    } else if stand.anteil < *zuletzt + 0.05 {
        return false;
    }
    *zuletzt = stand.anteil;
    true
}

async fn rendere_schnitt_arbeit(
    state: &Arc<AppState>,
    befehl: Command,
    melder: &tokio::sync::mpsc::Sender<Event>,
    lauf: &ExportLauf,
    master_auftrag: Option<crate::audio::masterauftrag::MasterSchnappschuss>,
) -> Event {
    // Ausgepackt wird hier, nicht an der Aufrufstelle.
    let Command::SchnittRendern {
        id,
        ueberschreiben,
        name,
        tempo,
        tempo_karte,
        master_auftrag: _,
        kanonisch,
        clips,
        mut spuren,
        master_db,
        bereich,
        stems,
        stem_spuren,
        format,
        cue_sheet,
        wav_info,
        ordner_je_export,
        familie,
        marken,
        zielrate,
        bitformat,
        dither,
        dither_seed,
        namensvorlage,
        fahne,
        ziel,
    } = befehl
    else {
        return fehler(0, ErrorCode::BadRequest, "kein schnittRendern".to_string());
    };
    let pack = if let Some(stand) = kanonisch {
        let rate = zielrate
            .filter(|r| crate::schnitt::ZIELRATEN.contains(r))
            .unwrap_or(48000);
        let abbruchlauf = lauf.clone();
        match super::arrangement_audio::bereite(
            state,
            stand,
            super::arrangement_audio::ArrangementAbsicht {
                klasse: crate::ressourcen::Jobklasse::Export,
                bereich: format!("export-arrangement:{}", lauf.export_id()),
                generation: lauf.export_id(),
                rate,
                quell_bereich: bereich.map(|b| crate::schnitt::Bereich {
                    von_takt: b.von_takt,
                    bis_takt: b.bis_takt,
                }),
                abbruch: Arc::new(move || abbruchlauf.soll_abbrechen()),
            },
            fahne,
        )
        .await
        {
            Ok(p) => Some(p),
            Err(e) => return fehler(id, ErrorCode::LadeFehler, e),
        }
    } else {
        None
    };
    let tempo = pack.as_ref().map_or(tempo, |p| p.tempo.0[0].bpm);
    info!(ziel=?ziel,"{}",ziel.satz());
    let uhr = match crate::projekt::schnittuhr::SchnittUhr::neu(
        tempo,
        pack.as_ref().map(|p| &p.tempo).or(tempo_karte.as_ref()),
    ) {
        Ok(u) => u,
        Err(e) => return fehler(id, ErrorCode::BadRequest, e),
    };
    if let Err(e) = schnittzeit::spuren(&mut spuren, &uhr) {
        return fehler(id, ErrorCode::BadRequest, e);
    }
    let master_db = masterauftrag::schnittpegel(master_auftrag.as_ref(), master_db);
    let mastermix = match master_auftrag
        .as_ref()
        .map(crate::audio::masterauftrag::MasterSchnappschuss::mastermix)
        .transpose()
    {
        Ok(m) => m,
        Err(e) => return fehler(id, ErrorCode::BadRequest, e),
    };
    // Eine leere Liste wird eine leere Liste, keine acht neutralen Spuren.
    let spuren: Vec<crate::schnitt::Spur> = match schnitt_spuren_vom_draht(spuren) {
        Ok(s) => s,
        Err(grund) => return fehler(id, ErrorCode::BadRequest, grund),
    };

    // Erst die Pfade, dann der Auftrag. Dieselbe Prüfung wie beim
    // Laden, dieselbe eine Meldung — siehe `schnitt_pfade_pruefen`.
    let pfade = match if pack.is_some() {
        Ok(Vec::new())
    } else {
        schnitt_pfade_pruefen(&clips, &spuren, state)
    } {
        Ok(p) => p,
        Err(grund) => return fehler(id, ErrorCode::BadRequest, grund),
    };

    let auftrag = crate::schnitt::Auftrag {
        tempo,
        // Durchgereicht, nicht geprüft. Die Klemmung steht in
        // `schnitt::db_zu_linear_bounce` — eine zweite hier wäre eine
        // zweite Wahrheit über dieselbe Skala.
        master_db,
        // Die Ausgabe hat eine feste Rate. Nicht die des Geräts: Ein Bounce soll auf
        // jeder Maschine dieselbe Datei ergeben, und das Gerät kann sich zwischen zwei
        // Läufen ändern.
        abtastrate: 48_000,
        // Dieselbe Übersetzung wie beim Abspielkopf, Ketten neutraler Nähte
        // eingeschlossen: Vorschau und Datei lesen dieselbe Clipliste.
        clips: match if pack.is_some() {
            Ok(Vec::new())
        } else {
            schnitt_clips_mit_uhr(clips, pfade, &uhr)
        } {
            Ok(clips) => clips,
            Err(grund) => return fehler(id, ErrorCode::BadRequest, grund),
        },
        spuren,
    };

    // Die Marken für das Cue-Sheet — sie gehen nicht in den Auftrag:
    // Der Bounce rechnet nicht mit ihnen, er schreibt sie nur ab.
    let marken: Vec<crate::schnitt::Marke> = marken
        .into_iter()
        .map(|m| crate::schnitt::Marke {
            takt: uhr.referenztakt(m.takt).unwrap_or(f64::NAN),
            name: m.name,
        })
        .collect();
    if marken.iter().any(|m| !m.takt.is_finite()) {
        return fehler(
            id,
            ErrorCode::BadRequest,
            "Cue-Markenzeiten sind ungültig".into(),
        );
    }
    // Was die Engine dem Ergebnis als ihren Auftrag nennt — der Bereich in der Zählung des Befehls und das Klangziel,
    // mit dem die Mischung wirklich läuft (`mastermix` ist der eingefrorene Masterstand oder nichts).
    let bereich_beleg = bereich.map(|b| super::protocol::SchnittBereichBeleg {
        von_takt: b.von_takt,
        bis_takt: b.bis_takt,
    });
    let ziel_beleg = if mastermix.is_some() {
        "mastermix"
    } else {
        "schnittmix"
    };
    let bereich = match bereich
        .map(|b| {
            Ok::<_, String>(crate::schnitt::Bereich {
                von_takt: uhr.referenztakt(b.von_takt)?,
                bis_takt: uhr.referenztakt(b.bis_takt)?,
            })
        })
        .transpose()
    {
        Ok(b) => b,
        Err(e) => return fehler(id, ErrorCode::BadRequest, e),
    };

    // Der Rückkanal fasst acht; eine Oberfläche, die gerade nicht liest, dürfte den
    // Render nicht anhalten. Was hier verlorengeht, ist eine Zeile Anzeige — die
    // Arbeit läuft weiter, und `schnittFertig` danach geht mit `send().await` heraus.
    let melde_kanal = melder.clone();
    let mut zuletzt = -1.0f32;
    // Die eine Hälfte des Exports geht in die Arbeit: Sie fragt den ausdrücklichen Abbruch neben dem Schein
    // des Haushalts und meldet den Fortschritt an alle. Mit der Closure fällt der Griff — der Eintrag im
    // Verzeichnis überlebt also das wirkliche Ende der Arbeit nicht, wie auch das Budget.
    let arbeits_lauf = lauf.clone();

    let arbeit = state
        .ressourcen()
        .ausfuehren(
            crate::ressourcen::Bedarf {
                klasse: crate::ressourcen::Jobklasse::Export,
                cpu_einheiten: 1,
                io_einheiten: 1,
                bytes_spitze: crate::schnitt::EXPORT_JOB_MAX_BYTES,
                bytes_ergebnis_max: 0,
                ergebnis: None,
                absicht: None,
            },
            move |schein| {
                let wunsch = crate::schnitt::Exportwunsch {
                    wav_info,
                    ordner_je_export,
                    // Nur auf Wunsch.
                    familie,
                    name: &name,
                    format,
                    bereich,
                    stems,
                    stem_spuren: stem_spuren.as_deref(),
                    cue_sheet,
                    marken: &marken,
                    zielrate,
                    bitformat,
                    dither,
                    dither_seed,
                    namensvorlage: namensvorlage.as_deref(),
                    fahne,
                    mastermix: mastermix.as_ref(),
                };
                let mut abbrechen = || schein.soll_abbrechen() || arbeits_lauf.soll_abbrechen();
                let mut fortschritt = |stand: crate::schnitt::Fortschritt| {
                    if !schnitt_fortschritt_melden(stand, &mut zuletzt) {
                        return;
                    }
                    arbeits_lauf.fortschritt(stand.anteil);
                    let _ = melde_kanal.try_send(Event::SchnittFortschritt {
                        id,
                        anteil: stand.anteil,
                        spur: stand.spur.and_then(|s| u8::try_from(s).ok()),
                        frames: stand.frames,
                        frames_gesamt: stand.frames_gesamt,
                    });
                };
                let ergebnis = if let Some(pack) = &pack {
                    crate::schnitt::exportiere_arrangement_mit_abbruch_wahl(
                        pack,
                        &auftrag,
                        &wunsch,
                        ueberschreiben,
                        &mut abbrechen,
                        &mut fortschritt,
                    )
                } else {
                    crate::schnitt::exportiere_mit_abbruch_wahl(
                        &auftrag,
                        &wunsch,
                        ueberschreiben,
                        &mut abbrechen,
                        &mut fortschritt,
                    )
                };
                if let Err(e @ crate::schnitt::SchnittFehler::Bereinigung { .. }) = &ergebnis {
                    arbeits_lauf.melde_bereinigungsfehler(e.to_string());
                }
                let dateien = ergebnis?;
                // Ein Belegfehler ist kein Exportfehler: Die Dateien sind hier schon veröffentlicht.
                let belege: Vec<Result<super::protocol::Dateibeleg, String>> = dateien
                    .iter()
                    .map(|d| super::exportziele::dateibeleg(&d.pfad))
                    .collect();
                Ok::<_, crate::schnitt::SchnittFehler>((dateien, belege))
            },
        )
        .await;

    match arbeit {
        Ok((dateien, belege)) if !dateien.is_empty() => {
            for datei in &dateien {
                if datei.ausgabe.is_some() {
                    trage_render_ein(state, &datei.pfad, tempo, "Schnitt").await;
                }
            }
            // Der Gesamtmix ist immer der erste Eintrag — die drei Einzelfelder von
            // `schnittFertig` beschreiben ihn.
            let mix = &dateien[0];
            let (pfad, dauer_s, spitze) = (mix.pfad.clone(), mix.dauer_s, mix.spitze);
            info!(
                pfad = %pfad.display(),
                dauer_s,
                spitze,
                begrenzte_frames = mix.ausgabe.map_or(0, |a| a.begrenzte_frames),
                dateien = dateien.len(),
                "Schnitt gerendert"
            );
            trage_render_ein(state, &pfad, tempo, "Schnitt").await;
            let mut liste: Vec<_> = dateien
                .iter()
                .map(|d| crate::server::protocol::SchnittDatei {
                    endpruefung: d.endpruefung.clone(),
                    pfad: d.pfad.to_string_lossy().into_owned(),
                    spur: d.spur.and_then(|s| u8::try_from(s).ok()),
                    dauer_s: d.dauer_s,
                    spitze_dbfs: spitze_dbfs(d.spitze),
                    // Was wirklich in der Datei steht; beim Cue-Sheet gibt es das nicht.
                    format: d.ausgabe.map(|a| a.format.name()),
                    begrenzte_frames: d.ausgabe.map(|a| a.begrenzte_frames),
                    spitze_vor_begrenzung_dbfs: d
                        .ausgabe
                        .map(|a| spitze_dbfs(a.spitze_vor_begrenzung)),
                    spitze_final_dbfs: d.ausgabe.map(|a| spitze_dbfs(a.spitze_final)),
                    true_peak_final_dbtp: d.ausgabe.map(|a| spitze_dbfs(a.true_peak_final)),
                    render_herkunft: d.render_herkunft.clone(),
                    beleg: None,
                    beleg_fehler: None,
                    bibliothek: d.ausgabe.map(|_| {
                        let pfad = crate::bibliothek::vereinheitliche(&d.pfad);
                        state.mit_bibliothek(|b| b.eintraege.iter().any(|e| e.pfad == pfad))
                    }),
                })
                .collect();
            // Der Beleg von der Platte, nach dem Veröffentlichen neu gelesen — oder der Grund.
            belege_eintragen(&mut liste, belege);
            Event::SchnittFertig {
                id,
                master_auftrag,
                pfad: pfad.to_string_lossy().into_owned(),
                dauer_s,
                spitze,
                dateien: liste,
                ziel: Some(ziel_beleg),
                bereich: bereich_beleg,
            }
        }
        // Eine leere Liste liefert `exportiere` nicht. Käme sie doch, wäre das ein Fehler
        // und keine Erfolgsmeldung ohne Datei.
        Ok(_) => fehler(
            id,
            ErrorCode::LadeFehler,
            "der Export hat keine Datei geschrieben".to_string(),
        ),
        Err(e) => {
            error!(fehler = %e, "Rendern nicht abgeschlossen");
            let message = e.to_string();
            let platte_voll = message.contains("[PLATTE_VOLL]");
            let message = message.replace("[PLATTE_VOLL] ", "");
            fehler(
                id,
                if platte_voll {
                    ErrorCode::PlatteVoll
                } else if ist_broker_kapazitaet(&e) {
                    ErrorCode::Ueberlastet
                } else {
                    ErrorCode::LadeFehler
                },
                message,
            )
        }
    }
}

/// Der Beleg je Exportdatei — oder der Satz, warum er fehlt. Die Dateien sind zu diesem Zeitpunkt
/// veröffentlicht: Ein Lesefehler des Belegs macht den Export nicht zum Fehlschlag, er steht als
/// `belegFehler` an der Datei.
fn belege_eintragen(
    liste: &mut [super::protocol::SchnittDatei],
    belege: Vec<Result<super::protocol::Dateibeleg, String>>,
) {
    for (eintrag, beleg) in liste.iter_mut().zip(belege) {
        match beleg {
            Ok(beleg) => eintrag.beleg = Some(beleg),
            Err(grund) => eintrag.beleg_fehler = Some(grund),
        }
    }
}

#[cfg(test)]
mod m2_belege {
    use super::super::protocol::SchnittDatei;

    fn datei(pfad: &str) -> SchnittDatei {
        SchnittDatei {
            endpruefung: None,
            pfad: pfad.into(),
            spur: None,
            dauer_s: 1.0,
            spitze_dbfs: -6.0,
            format: Some("float32"),
            begrenzte_frames: Some(0),
            spitze_vor_begrenzung_dbfs: Some(-6.0),
            spitze_final_dbfs: Some(-6.0),
            true_peak_final_dbtp: Some(-6.0),
            render_herkunft: None,
            beleg: None,
            beleg_fehler: None,
            bibliothek: None,
        }
    }

    /// Eine veröffentlichte Datei, deren Beleg nicht lesbar ist, bekommt `belegFehler` — die
    /// gelesene daneben ihren Beleg.
    #[test]
    fn belegfehler_steht_an_der_datei_statt_den_export_zu_kippen() {
        let o = crate::testordner::Testordner::neu("m2-belege");
        let gut = o.join("gut.wav");
        {
            let mut w = crate::aufnahme::WavSchreiber::neu(&gut, 48_000, 2).unwrap();
            w.schreibe(&[0.25; 96]).unwrap();
            w.sichere().unwrap();
        }
        let fehlt = o.join("fehlt.wav");
        let mut liste = vec![
            datei(&gut.to_string_lossy()),
            datei(&fehlt.to_string_lossy()),
        ];
        let belege = liste
            .iter()
            .map(|d| super::super::exportziele::dateibeleg(std::path::Path::new(&d.pfad)))
            .collect();
        super::belege_eintragen(&mut liste, belege);
        assert!(liste[0].beleg.is_some() && liste[0].beleg_fehler.is_none());
        assert!(liste[1].beleg.is_none());
        assert!(
            liste[1]
                .beleg_fehler
                .as_deref()
                .is_some_and(|g| !g.is_empty()),
            "der Grund steht als Satz an der Datei"
        );
    }
}

/// Rechnet das bearbeitete Muster offline zu einer WAV.
///
/// Gerechnet wird mit einer zweiten `Sequenzer`-Instanz im Steuer-Pfad; ihre Zahlen
/// kommen aus dem Spiegel (`AppState`), nicht aus dem Audio-Zustand.
#[allow(clippy::too_many_arguments)] // Bestehender Rasterauftrag plus ausdrückliche Familienwahl.
async fn rendere_muster(
    state: &Arc<AppState>,
    id: u32,
    name: Option<String>,
    laenge: super::seq_rendern::Laengenwunsch,
    ziel_spitze_dbfs: Option<f32>,
    ueberschreiben: bool,
    familie: bool,
    probe: bool,
    lauf: ExportLauf,
) -> Event {
    let antwort = rendere_muster_arbeit(
        state,
        id,
        name,
        laenge,
        ziel_spitze_dbfs,
        ueberschreiben,
        familie,
        probe,
        &lauf,
    )
    .await;
    lauf.melde_ergebnis(&antwort);
    antwort
}

/// Live schweigt nur diese Spur, und ein Hinweis sagt es. In einer fertigen Datei sagt es niemand mehr. Eine Spur ohne
/// Schritte stört nicht: Sie klänge auch mit Datei nicht.
fn raster_ohne_datei(state: &AppState, auftrag: &crate::muster::Klangauftrag) -> Option<String> {
    for (i, clip) in auftrag.clip_puffer.iter().enumerate() {
        let schlaegt = auftrag.muster[i].contains(&true);
        let Some(pfad) = auftrag.clips[i].as_deref().filter(|_| schlaegt) else {
            continue;
        };
        if !clip.as_deref().is_some_and(slices::ist_stiller_ersatz) {
            continue;
        }
        let genannt = state
            .geraete_folger
            .stiller_satz(Seqadresse::Global.index(), i + 1);
        let grund = super::mustervorhoeren::dateigrund(pfad, "Bitte neu wählen.");
        // „Spur 3: „Clap“ bleibt still. …“ wird zum Satz des Projektexports: „Spur 3 „Clap“: …“.
        let name = genannt
            .as_deref()
            .and_then(|s| s.split_once(": „")?.1.split_once("“ bleibt still."))
            .map_or_else(String::new, |(name, _)| format!(" „{name}“"));
        return Some(format!("Spur {}{name}: {grund}", i + 1));
    }
    None
}

#[allow(clippy::too_many_arguments)] // Derselbe Rasterauftrag im budgetierten Arbeiter.
async fn rendere_muster_arbeit(
    state: &Arc<AppState>,
    id: u32,
    name: Option<String>,
    laenge: super::seq_rendern::Laengenwunsch,
    ziel_spitze_dbfs: Option<f32>,
    ueberschreiben: bool,
    familie: bool,
    probe: bool,
    lauf: &ExportLauf,
) -> Event {
    let takte = match super::seq_rendern::pruefe_zielspitze(ziel_spitze_dbfs)
        .and_then(|()| super::seq_rendern::raster_takte(laenge))
    {
        Ok(takte) => takte,
        Err(grund) => return fehler(id, ErrorCode::BadRequest, grund),
    };
    // Erst der Auftrag, dann der Thread. Was der Spiegel sagt, wird hier
    // einmal abgelesen und mitgenommen; ihn aus dem Blocking-Thread heraus zu
    // befragen hiesse, seine sechs `Mutex` ueber ein `await` zu halten.
    let mut auftrag = match crate::muster::auftrag_aus(state, takte) {
        Ok(a) => a,
        Err(grund) => return fehler(id, ErrorCode::BadRequest, grund),
    };
    if let Some(grund) = raster_ohne_datei(state, &auftrag) {
        return fehler(id, ErrorCode::LadeFehler, grund);
    }
    if let Err(grund) = super::seq_rendern::plane_raster_auftrag(state, &auftrag) {
        return fehler(id, ErrorCode::BadRequest, grund);
    }
    // Die Reservierung rechnet die Clip-Kopien ein: `clip_fuer_render` legt je Stimme mit anderer
    // Rate eine gewandelte Mono-Kopie an, ausserhalb der 64 MiB Arbeitsraum. Legacy-Dateiquellen bleiben
    // unterstützt.
    for i in 0..crate::audio::MAX_STIMMEN {
        if auftrag.clip_puffer[i].is_some() {
            continue;
        }
        let Some(pfad) = auftrag.clips[i].clone() else {
            continue;
        };
        let source_lauf = lauf.clone();
        let abbruch: Arc<dyn Fn() -> bool + Send + Sync> =
            Arc::new(move || source_lauf.soll_abbrechen());
        let source = match super::sampler_broker::dateipfad(
            state,
            pfad,
            crate::muster::BEAT_RATE,
            lauf.export_id(),
            i,
            abbruch,
        )
        .await
        {
            Ok(source) => source,
            Err(grund) => return fehler(id, ErrorCode::LadeFehler, grund),
        };
        auftrag.clip_puffer[i] = Some(source);
    }
    if let Err(grund) = super::seq_rendern::plane_raster_auftrag(state, &auftrag) {
        return fehler(id, ErrorCode::BadRequest, grund);
    }
    let spitze = crate::muster::render_bytes_spitze(&auftrag);
    // Die Arbeit fragt den ausdrücklichen Abbruch neben dem Schein des Haushalts. `rechne_mit_abbruch` und der
    // Schreibweg prüfen die Fahne an mehreren Punkten (je Klang, je Takt, je 32 KiB beim Schreiben).
    let arbeits_lauf = lauf.clone();
    let arbeit = state
        .ressourcen()
        .ausfuehren(
            crate::ressourcen::Bedarf {
                klasse: crate::ressourcen::Jobklasse::Export,
                cpu_einheiten: 1,
                io_einheiten: 1,
                bytes_spitze: spitze,
                bytes_ergebnis_max: 0,
                ergebnis: None,
                absicht: None,
            },
            move |schein| {
                let seit = std::time::SystemTime::now();
                let fertig = crate::muster::nach_wav_mit_abbruch(
                    &auftrag,
                    &crate::muster::Ausgabe {
                        ordner: &crate::muster::render_ordner(probe),
                        wunsch: name.as_deref(),
                        ueberschreiben,
                        familie,
                        ziel_spitze_dbfs,
                    },
                    &mut || schein.soll_abbrechen() || arbeits_lauf.soll_abbrechen(),
                    |p, e| arbeits_lauf.melde_bereinigungsfehler(format!("{}: {e}", p.display())),
                )?;
                if probe {
                    crate::muster::begrenze_proben(seit);
                }
                Ok::<_, String>(fertig)
            },
        )
        .await;

    match arbeit {
        Ok(g) => {
            // Der vereinheitlichte Pfad ist zugleich die Kennung in der
            // Bibliothek (`bibliothek::Eintrag::pfad`). Er geht deshalb so
            // hinaus, wie die Trefferliste ihn fuehrt — sonst faende die
            // Oberflaeche die Zeile nicht wieder, die sie gerade erzeugt hat.
            let pfad = crate::bibliothek::vereinheitliche(&g.pfad);
            info!(
                pfad = %pfad,
                frames = g.frames,
                dauer_s = g.dauer_s,
                spitze = g.spitze,
                bpm = g.bpm,
                "Muster gerendert"
            );
            if !probe {
                trage_render_ein(state, &g.pfad, g.bpm, "Beat").await;
            }
            Event::SeqGerendert {
                id,
                stems: None,
                pfad,
                name: g.name,
                dauer_s: g.dauer_s,
                spitze: g.spitze,
                bpm: g.bpm,
                // Geprüft vor der Veröffentlichung.
                endpruefung: g.endpruefung,
                familie: g.familie.map(|p| p.to_string_lossy().into_owned()),
                umfang: None,
            }
        }
        Err(e) => fehler(id, ErrorCode::LadeFehler, e.to_string()),
    }
}

/// Trägt den frisch gerenderten Schnitt in die Bibliothek ein — mit
/// seinem Tempo.
///
/// `merke_analyse` ändert einen Eintrag, es legt keinen an: Ein blosses Laden fügt
/// nichts hinzu, nur das Markieren.
fn bibliothek_io_bedarf() -> crate::ressourcen::Bedarf {
    crate::ressourcen::Bedarf {
        klasse: crate::ressourcen::Jobklasse::ProjektIo,
        cpu_einheiten: 1,
        io_einheiten: 1,
        // `scanne` dekodiert kein PCM und die Bibliothek ist auf 20.000
        // Eintraege begrenzt. 192 MiB decken Kopie, Pfadindex, Metadaten und
        // beim Speichern gleichzeitig den serialisierten JSON-Text ab.
        bytes_spitze: BIBLIOTHEK_SPEICHER_SPITZE,
        bytes_ergebnis_max: 0,
        ergebnis: None,
        absicht: None,
    }
}

/// Uebernimmt ausschliesslich die vom Scan neu entdeckten Eintraege.
///
/// Ein Scan arbeitet an einer Kopie, damit Dateizugriffe niemals das
/// Bibliotheks-Mutex halten. Die ganze Kopie danach zurueckzuschreiben waere jedoch
/// falsch: Waehrend des Scans koennen Analyse, Bewertung oder ein zweiter WebSocket
/// den aktuellen Stand veraendern.
fn uebernehme_scan_delta(
    bibliothek: &mut crate::bibliothek::Bibliothek,
    entdeckte: Vec<crate::bibliothek::Eintrag>,
    mut ergebnis: crate::bibliothek::Scanergebnis,
) -> crate::bibliothek::Scanergebnis {
    let mut bekannte_pfade: HashMap<String, usize> = bibliothek
        .eintraege
        .iter()
        .enumerate()
        .map(|(index, eintrag)| (eintrag.pfad.clone(), index))
        .collect();
    let mut hinzugefuegt = 0usize;
    let mut nebenlaeufig_bekannt = 0usize;

    for eintrag in entdeckte {
        if let Some(&index) = bekannte_pfade.get(&eintrag.pfad) {
            // `merke_hotcues` darf waehrend des Scans einen Minimal-Eintrag anlegen. In diesem
            // Fall ergaenzt der Scan nur seine eigenen fehlenden Kopfmetadaten.
            let vorhanden = &mut bibliothek.eintraege[index];
            if vorhanden.name.is_empty() && !eintrag.name.is_empty() {
                vorhanden.name = eintrag.name;
            }
            if vorhanden.titel.is_none() {
                vorhanden.titel = eintrag.titel;
            }
            if vorhanden.interpret.is_none() {
                vorhanden.interpret = eintrag.interpret;
            }
            if vorhanden.album.is_none() {
                vorhanden.album = eintrag.album;
            }
            if vorhanden.genre.is_none() {
                vorhanden.genre = eintrag.genre;
            }
            if vorhanden.dauer_s.is_none() {
                vorhanden.dauer_s = eintrag.dauer_s;
            }
            nebenlaeufig_bekannt += 1;
            continue;
        }
        if bibliothek.eintraege.len() >= crate::bibliothek::MAX_EINTRAEGE {
            ergebnis.abgeschnitten = true;
            break;
        }
        bekannte_pfade.insert(eintrag.pfad.clone(), bibliothek.eintraege.len());
        bibliothek.eintraege.push(eintrag);
        hinzugefuegt += 1;
    }

    if hinzugefuegt > 0 {
        bibliothek
            .eintraege
            .sort_by_key(|eintrag| eintrag.name.to_lowercase());
    }
    ergebnis.neu = hinzugefuegt;
    ergebnis.bekannt = ergebnis.bekannt.saturating_add(nebenlaeufig_bekannt);
    ergebnis.gesamt = bibliothek.eintraege.len();
    ergebnis
}

fn bibliotheksauftrag_einreihen(
    sender: &tokio::sync::mpsc::Sender<Command>,
    befehl: Command,
) -> Option<Event> {
    let id = befehl.id();
    match sender.try_send(befehl) {
        Ok(()) => None,
        Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => Some(fehler(
            id,
            ErrorCode::Ueberlastet,
            "Bibliothekswarteschlange voll; Befehl wurde nicht angenommen".to_string(),
        )),
        Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => Some(fehler(
            id,
            ErrorCode::LadeFehler,
            "Bibliotheksdienst ist nicht verfügbar".to_string(),
        )),
    }
}

async fn bibliotheksbefehl_budgetiert(state: &Arc<AppState>, befehl: Command) -> Event {
    let id = befehl.id();
    let zustand = Arc::clone(state);
    match state
        .ressourcen()
        .ausfuehren(bibliothek_io_bedarf(), move |schein| {
            if schein.soll_abbrechen() {
                return Err("Bibliotheksänderung abgebrochen".to_string());
            }
            Ok::<_, String>(beantworte(&zustand, befehl))
        })
        .await
    {
        Ok(antwort) => antwort,
        Err(e) => fehler(
            id,
            if ist_broker_kapazitaet(&e) {
                ErrorCode::Ueberlastet
            } else {
                ErrorCode::LadeFehler
            },
            e.to_string(),
        ),
    }
}

pub(in crate::server) async fn trage_render_ein(
    state: &Arc<AppState>,
    pfad: &std::path::Path,
    tempo: f64,
    was: &str,
) {
    let Some(ordner) = pfad.parent().map(|p| p.to_path_buf()) else {
        return;
    };
    // Vereinheitlicht, nicht roh. `scanne` legt den Eintrag unter
    // `bibliothek::vereinheitliche` an, und `merke_analyse` sucht ihn mit `==`.
    let pfad_text = crate::bibliothek::vereinheitliche(pfad);
    let zustand = Arc::clone(state);

    // Klonen, Ordnerscan und Metadaten-Probes beginnen erst nach der
    // Zulassung durch den globalen Haushalt. Kein freier Blocking-Task kann
    // damit hoerbares Vorladen oder Projekt-I/O umgehen.
    let arbeit = state
        .ressourcen()
        .ausfuehren(bibliothek_io_bedarf(), move |schein| {
            if schein.soll_abbrechen() {
                return Err("Eintragen in die Bibliothek abgebrochen".to_string());
            }
            let mut b = zustand.mit_bibliothek(|b| b.clone());
            let bekannt_vorher: HashSet<String> = b
                .eintraege
                .iter()
                .map(|eintrag| eintrag.pfad.clone())
                .collect();
            if schein.soll_abbrechen() {
                return Err("Eintragen in die Bibliothek abgebrochen".to_string());
            }
            let ergebnis = crate::bibliothek::scanne(&mut b, &ordner);
            if schein.soll_abbrechen() {
                return Err("Eintragen in die Bibliothek abgebrochen".to_string());
            }
            let entdeckte = if ergebnis.is_ok() {
                b.eintraege
                    .into_iter()
                    .filter(|eintrag| !bekannt_vorher.contains(&eintrag.pfad))
                    .collect()
            } else {
                Vec::new()
            };
            let ergebnis = match ergebnis {
                Ok(ergebnis) => ergebnis,
                Err(fehler) => return Ok(Err(fehler)),
            };
            let (ergebnis, getragen) = zustand.mit_bibliothek(|bibliothek| {
                let ergebnis = uebernehme_scan_delta(bibliothek, entdeckte, ergebnis);
                // Kein Beatgrid: Der Bounce kennt sein Tempo, aber nicht die Lage der Eins.
                let getragen = crate::bibliothek::merke_analyse(
                    bibliothek,
                    &pfad_text,
                    Some(tempo),
                    None,
                    None,
                );
                (ergebnis, getragen)
            });
            let gespeichert = zustand.speichere_bibliothek();
            Ok(Ok((ergebnis, getragen, gespeichert)))
        })
        .await;

    match arbeit {
        Ok(Ok((ergebnis, getragen, gespeichert))) => {
            if let Err(e) = gespeichert {
                error!(fehler = %e, "Bibliothek nach dem Bounce nicht gespeichert");
            }
            info!(
                was,
                tempo,
                getragen,
                neu = ergebnis.neu,
                "in die Bibliothek eingetragen"
            );
        }
        Ok(Err(e)) => {
            error!(was, fehler = %e, "Zielordner liess sich nicht einlesen");
        }
        Err(e) => {
            error!(was, fehler = %e, "Eintragen abgestürzt");
        }
    }
}

async fn lies_ein(state: &Arc<AppState>, id: u32, pfade: Vec<String>) -> Event {
    let quellen: Vec<_> = pfade.iter().map(PathBuf::from).collect();
    let zustand = Arc::clone(state);

    // Die Bibliothek wird erst im zugelassenen Worker kopiert und ausserhalb
    // des Schlosses bearbeitet. Danach werden nur neu entdeckte Eintraege in
    // den aktuellen Stand gemischt; der Mutex lebt nie ueber `await`.
    let arbeit = state
        .ressourcen()
        .ausfuehren(bibliothek_io_bedarf(), move |schein| {
            if schein.soll_abbrechen() {
                return Err("Einlesen der Bibliothek abgebrochen".to_string());
            }
            let mut b = zustand.mit_bibliothek(|b| b.clone());
            let bekannt_vorher: HashSet<String> = b
                .eintraege
                .iter()
                .map(|eintrag| eintrag.pfad.clone())
                .collect();
            if schein.soll_abbrechen() {
                return Err("Einlesen der Bibliothek abgebrochen".to_string());
            }
            let ergebnis = crate::bibliothek::scanne_alle(&mut b, &quellen);
            if schein.soll_abbrechen() {
                return Err("Einlesen der Bibliothek abgebrochen".to_string());
            }
            let entdeckte = if ergebnis.is_ok() {
                b.eintraege
                    .into_iter()
                    .filter(|eintrag| !bekannt_vorher.contains(&eintrag.pfad))
                    .collect()
            } else {
                Vec::new()
            };
            let ergebnis = match ergebnis {
                Ok(ergebnis) => ergebnis,
                Err(fehler) => return Ok(Err(fehler)),
            };
            let ergebnis =
                zustand.mit_bibliothek(|b| uebernehme_scan_delta(b, entdeckte, ergebnis));
            let gespeichert = zustand.speichere_bibliothek();
            Ok(Ok((ergebnis, gespeichert)))
        })
        .await;

    let (ergebnis, gespeichert) = match arbeit {
        Ok(Ok(paar)) => paar,
        Ok(Err(e)) => return fehler(id, ErrorCode::BadRequest, e),
        Err(e) => {
            error!(fehler = %e, "Einlesen nicht ausgefuehrt");
            return fehler(
                id,
                if ist_broker_kapazitaet(&e) {
                    ErrorCode::Ueberlastet
                } else {
                    ErrorCode::LadeFehler
                },
                format!("Das Einlesen konnte nicht ausgefuehrt werden: {e}"),
            );
        }
    };
    // Die Bibliothek steht im Speicher und ist benutzbar. Nur der nächste Start weiss
    // nichts davon - das ist kein Abbruch, aber es muss gesagt werden.
    let speicherfehler = match gespeichert {
        Ok(()) => None,
        Err(e) => {
            warn!(fehler = %e, "Bibliothek nach dem Einlesen nicht gespeichert");
            Some(format!("Nicht gespeichert: {e}"))
        }
    };

    // Kurz, ohne Nullen (`Scanergebnis::meldung`). Die Summe steht als `gesamt` im Ereignis,
    // alle vier Zahlen im Laufprotokoll.
    let meldung = ergebnis.meldung();
    info!(
        quelle = %pfade[0],
        weitere = pfade.len() - 1,
        neu = ergebnis.neu,
        bekannt = ergebnis.bekannt,
        unlesbar = ergebnis.unlesbar,
        gesamt = ergebnis.gesamt,
        "{meldung}"
    );
    // Der Speicherfehler verdraengt die Erfolgszahlen: "12 neu" neben
    // "nicht gespeichert" liest sich als erledigt.
    if let Some(f) = speicherfehler {
        return bibliothek_antwort(state, id, "", None, Some(f), true);
    }
    bibliothek_antwort(state, id, "", None, Some(meldung), false)
}

/// Ein Track, den die Stapelanalyse abarbeiten soll.
struct Stapelauftrag {
    /// Der Schlüssel in der Bibliothek — vereinheitlichte Schreibweise.
    ///
    /// Getrennt vom Dateipfad, weil `canonicalize` unter Windows ein
    /// `\\?\`-Präfix anhängt: Damit fände `merke_analyse` den Eintrag nicht
    /// wieder, und der Lauf schriebe minutenlang ins Leere.
    schluessel: String,
    /// Die Datei, die wirklich geöffnet wird.
    datei: PathBuf,
    /// Der Anzeigename für das Fortschrittsereignis.
    name: String,
}

const STAPEL_LISTE_SPITZE: u64 = 64 * 1024 * 1024;
const BIBLIOTHEK_SPEICHER_SPITZE: u64 = 192 * 1024 * 1024;
const STAPEL_KAPAZITAETSRETRIES: usize = 1_200;

fn stapel_io_bedarf(bytes_spitze: u64) -> crate::ressourcen::Bedarf {
    crate::ressourcen::Bedarf {
        klasse: crate::ressourcen::Jobklasse::ProjektIo,
        cpu_einheiten: 1,
        io_einheiten: 1,
        bytes_spitze,
        bytes_ergebnis_max: 0,
        ergebnis: None,
        absicht: None,
    }
}

/// Stellt zusammen, was analysiert werden soll.
///
/// `None` heisst: die Lücken der Bibliothek — die Auswahl selbst steht als
/// reine Funktion in `bibliothek::ohne_analyse` und ist dort ohne Engine
/// geprüft.
///
/// Eine ausdrückliche Liste wird dagegen ohne Rücksicht auf vorhandene
/// Werte analysiert: Wer einen bestimmten Track anklickt, will ihn neu
/// gemessen haben und nicht übersprungen.
fn sammle_stapel(
    state: &AppState,
    pfade: Option<Vec<String>>,
    mut soll_abbrechen: impl FnMut() -> bool,
) -> Result<Vec<Stapelauftrag>, String> {
    let Some(pfade) = pfade else {
        let offen = state.mit_bibliothek(|b| crate::bibliothek::ohne_analyse(b));
        let mut liste = Vec::with_capacity(offen.len());
        for (pfad, name) in offen {
            if soll_abbrechen() {
                return Err("Stapelanalyse abgebrochen".to_string());
            }
            liste.push(Stapelauftrag {
                datei: PathBuf::from(&pfad),
                schluessel: pfad,
                name,
            });
        }
        return Ok(liste);
    };

    let mut liste = Vec::with_capacity(pfade.len());
    // Dieselbe Ersparnis wie beim Schnitt: Ein Stapel prueft zweihundert Pfade, und
    // die Wurzeln aendern sich dazwischen nicht.
    let wurzeln = wurzeln_sammeln(state, crate::orte::heim());
    for pfad in pfade {
        if soll_abbrechen() {
            return Err("Stapelanalyse abgebrochen".to_string());
        }
        let roh = PathBuf::from(&pfad);
        if !endung_erlaubt(&roh) {
            return Err(format!(
                "Dateiendung nicht unterstützt. Erlaubt sind: {}",
                ERLAUBTE_ENDUNGEN.join(", ")
            ));
        }
        // Dieselbe Prüfung wie beim Laden. Ein Stapel ist kein Grund, sie
        // zu überspringen — im Gegenteil: Er liest viele Dateien auf einmal
        // und wäre das bequemste Werkzeug, um das Dateisystem abzufragen.
        let echt = pfad_erlaubt_gegen(&roh, &wurzeln)?;
        let schluessel = crate::bibliothek::vereinheitliche(&echt);
        let name = echt
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| schluessel.clone());
        liste.push(Stapelauftrag {
            schluessel,
            datei: echt,
            name,
        });
    }
    Ok(liste)
}

/// Analysiert einen Stapel Tracks und meldet jeden einzeln zurück.
///
/// Warum überhaupt: BPM und Tonart entstehen sonst nur beim Auflegen.
///
/// Der Lauf hält den Aufrufer nicht auf: Er ist eine eigene Aufgabe, seine
/// Meldungen kommen über den Rückkanal dieser Verbindung.
async fn analysiere_stapel(
    state: &Arc<AppState>,
    id: u32,
    pfade: Option<Vec<String>>,
    zurueck: tokio::sync::mpsc::Sender<Event>,
) {
    let lauf = state.stapel_stand().lauf;
    // Auch das Kanonisieren der Pfade laeuft als ProjektIo-Auftrag im
    // gemeinsamen Haushalt. So konkurriert kein freier Blocking-Task mit
    // hoerbarem Vorladen oder Export.
    let zustand_fuer_liste = Arc::clone(state);
    let abbruchzustand = Arc::clone(state);
    let gesammelt = state
        .ressourcen()
        .ausfuehren(stapel_io_bedarf(STAPEL_LISTE_SPITZE), move |schein| {
            sammle_stapel(&zustand_fuer_liste, pfade, || {
                schein.soll_abbrechen() || abbruchzustand.stapel_soll_abbrechen()
            })
        })
        .await;
    let liste = match gesammelt {
        Ok(l) => l,
        Err(_) if state.stapel_soll_abbrechen() => {
            state.stapel_beenden();
            sende_stapel_abschluss(&zurueck, id, lauf, 0, None, true).await;
            return;
        }
        Err(e) => {
            // Der Lauf ist angemeldet, bevor diese Aufgabe startet — er muss auch dann wieder
            // freigegeben werden, wenn er gar nicht erst beginnt.
            state.stapel_beenden();
            let _ = zurueck
                .send(fehler(id, ErrorCode::BadRequest, e.to_string()))
                .await;
            return;
        }
    };

    let gesamt = liste.len();
    state.stapel_fortschritt(0, gesamt, None);
    let (fertig, abgebrochen) = stapel_schleife(state, id, liste, &zurueck).await;
    if abgebrochen {
        state.stapel_abbrechen();
    }
    state.stapel_beenden();

    sende_stapel_abschluss(&zurueck, id, lauf, fertig, Some(gesamt), abgebrochen).await;
}

async fn sende_stapel_abschluss(
    zurueck: &tokio::sync::mpsc::Sender<Event>,
    id: u32,
    lauf: u64,
    fertig: usize,
    gesamt: Option<usize>,
    abgebrochen: bool,
) {
    // Das Schlussereignis geht mit `send().await` heraus, nicht mit `try_send`: Die
    // Zwischenstände dürfen verlorengehen, dieser eine nicht — an ihm erkennt die
    // Oberfläche, dass der Lauf vorbei ist. Hier darf gewartet werden, denn auf diese
    // Aufgabe wartet niemand mehr.
    info!(fertig, ?gesamt, abgebrochen, "Stapelanalyse beendet");
    let _ = zurueck
        .send(Event::LibAnalyseFortschritt {
            id,
            lauf,
            geplant: gesamt,
            abgebrochen,
            // Leerer Pfad: daran erkennt die Oberfläche das Schlussereignis.
            pfad: String::new(),
            name: String::new(),
            fertig,
            // `fertig == gesamt` gilt hier immer, auch nach einem Abbruch —
            // eine Fortschrittsanzeige, die bei 40 von 229 stehen bleibt,
            // sieht aus wie ein Hänger.
            gesamt: fertig,
            bpm: None,
            camelot: None,
            fehler: abgebrochen.then(|| {
                format!(
                    "Abgebrochen nach {fertig} von {}",
                    gesamt
                        .map(|g| g.to_string())
                        .unwrap_or_else(|| "noch unbekannt".into())
                )
            }),
        })
        .await;
}

/// Das Beatgrid für die Bibliothek aus einem Analyseergebnis.
///
/// Eine Stelle für beide Wege. Das Grid entsteht beim Laden eines Decks und in
/// der Stapelanalyse; beide Male gilt derselbe `tempo_belegt`-Wächter wie beim
/// Tempo und dieselbe Faltung auf die erste Eins (`Beatgrid::downbeat_s`).
fn gitter_fuer_bibliothek(analyse: Option<&crate::analyze::Analyse>) -> Option<(f64, f64, u8)> {
    let a = analyse.filter(|a| a.tempo_belegt())?;
    Some((
        a.grid.downbeat_s()?,
        a.grid.interval_s,
        a.grid.beats_per_bar,
    ))
}

/// Der eigentliche Durchlauf. Jede schwere Stufe laeuft im Dispatcher des
/// Ressourcenbrokers; diese Future koordiniert nur die Schritte.
async fn stapel_schleife(
    state: &Arc<AppState>,
    id: u32,
    liste: Vec<Stapelauftrag>,
    zurueck: &tokio::sync::mpsc::Sender<Event>,
) -> (usize, bool) {
    let gesamt = liste.len();
    let mut fertig = 0usize;
    for auftrag in liste {
        // Vor jedem Track und innerhalb der Quellenprobe sowie zwischen
        // Decoderpaketen. Auch eine lange VBR-Datei reagiert dadurch auf Stop.
        if state.stapel_soll_abbrechen() {
            return (fertig, true);
        }
        state.stapel_fortschritt(fertig, gesamt, Some(auftrag.schluessel.clone()));

        let (bpm, camelot, gitter, fehlertext) =
            match stapel_analyse_track(state, &auftrag.datei).await {
                Ok(analyse) => (
                    // Derselbe `tempo_belegt`-Wächter wie beim Laden.
                    analyse
                        .as_ref()
                        .filter(|a| a.tempo_belegt())
                        .map(|a| a.grid.bpm()),
                    analyse
                        .as_ref()
                        .and_then(|a| a.tonart.as_ref())
                        .map(|t| t.camelot()),
                    // Das Beatgrid gleich mit. Sonst hätte die Stapelanalyse Tempo und Tonart
                    // nachgetragen und die Lage der Eins liegen gelassen.
                    gitter_fuer_bibliothek(analyse.as_ref()),
                    None,
                ),
                Err(e) if ist_stapelabbruch(&e) || state.stapel_soll_abbrechen() => {
                    return (fertig, true);
                }
                // Eine fehlende oder kaputte Datei beendet den Stapel nicht.
                // Bei zweihundert Tracks ist eine verschobene Datei der
                // Normalfall, und ein Lauf, der daran abbricht, ist bei jedem
                // Versuch an derselben Stelle zu Ende.
                Err(e) => (None, None, None, Some(e.to_string())),
            };

        // Auch alte Bibliotheken ohne WAV-Tags werden beim expliziten Analysieren
        // ergaenzt. Lesen im budgetierten Worker, nie unter dem Bibliotheksschloss oder
        // auf dem Tokio-Executor.
        let datei = auftrag.datei.clone();
        let abbruchzustand = Arc::clone(state);
        let kopf = state
            .ressourcen()
            .ausfuehren(stapel_io_bedarf(STAPEL_LISTE_SPITZE), move |schein| {
                // Die Arbeit des Brokers liefert ein Result; das Lesen der Tags selbst kann nicht
                // scheitern (kein Kopf heisst `None`), Absagen kommen nur vom Broker.
                if schein.soll_abbrechen() || abbruchzustand.stapel_soll_abbrechen() {
                    Ok::<_, String>(None)
                } else {
                    Ok(crate::bibliothek::lies_kopf(&datei))
                }
            })
            .await;
        if state.stapel_soll_abbrechen() {
            return (fertig, true);
        }
        let (kopf, fehlertext) = match kopf {
            Ok(kopf) => (kopf, fehlertext),
            Err(e) => {
                let text = format!("Datei-Tags nicht gelesen: {e}");
                (
                    None,
                    Some(fehlertext.map_or(text.clone(), |f| format!("{f}; {text}"))),
                )
            }
        };
        let geaendert = state.mit_bibliothek(|b| {
            let tags_geaendert =
                kopf.is_some_and(|kopf| crate::bibliothek::merke_dateitags(b, kopf));
            crate::bibliothek::merke_analyse(
                b,
                &auftrag.schluessel,
                bpm,
                camelot.as_deref(),
                gitter,
            ) || tags_geaendert
        });
        // Nach jedem Track speichern, nicht am Ende: Ein Lauf über
        // zweihundert Tracks dauert Minuten, und wer ihn abbricht oder wem
        // die Engine wegstirbt, soll das Gemessene behalten.
        //
        // Und scheitert das Speichern, steht es in der Zeile dieses Tracks — nicht nur im
        // Log.
        let fehlertext = match (geaendert, fehlertext) {
            (true, None) => speichere_bibliothek_budgetiert(state).await,
            (true, Some(f)) => match speichere_bibliothek_budgetiert(state).await {
                Some(s) => Some(format!("{f}; {s}")),
                None => Some(f),
            },
            (false, f) => f,
        };
        fertig += 1;
        state.stapel_fortschritt(fertig, gesamt, None);

        // `try_send` und kein `blocking_send`: Der Rückkanal fasst acht. Eine Oberfläche,
        // die gerade nicht liest, dürfte den Analyse-Thread nicht anhalten — sonst hinge
        // der ganze Lauf an der langsamsten Verbindung.
        let _ = zurueck.try_send(Event::LibAnalyseFortschritt {
            id,
            lauf: state.stapel_stand().lauf,
            geplant: Some(gesamt),
            abgebrochen: false,
            pfad: auftrag.schluessel,
            name: auftrag.name,
            fertig,
            gesamt,
            bpm,
            camelot,
            fehler: fehlertext,
        });
    }
    (fertig, false)
}

async fn stapel_analyse_track(
    state: &Arc<AppState>,
    pfad: &Path,
) -> Result<Option<crate::analyze::Analyse>, crate::ressourcen::broker::Brokerfehler> {
    use crate::ressourcen::broker::Brokerfehler;

    if state.stapel_soll_abbrechen() {
        return Err(Brokerfehler::Abgebrochen);
    }
    let abbruchzustand = Arc::clone(state);
    // Die Quellenhilfe besitzt selbst eine gemeinsame 30-s-Frist für
    // Dateifassung und cachebare Quellenprobe. Ein weiterer äußerer Retry
    // würde diese Frist vervielfachen.
    let quelle = super::deck_stream::quelle_anfordern_mit_abbruch(
        state,
        pfad.to_path_buf(),
        crate::ressourcen::Jobklasse::Analyse,
        None,
        move || abbruchzustand.stapel_soll_abbrechen(),
    )
    .await?;

    for versuch in 0..STAPEL_KAPAZITAETSRETRIES {
        if state.stapel_soll_abbrechen() {
            return Err(Brokerfehler::Abgebrochen);
        }
        let abbruchzustand = Arc::clone(state);
        match super::deck_stream::analyse_anfordern_mit_abbruch(
            state,
            quelle.clone(),
            None,
            move || abbruchzustand.stapel_soll_abbrechen(),
        )
        .await
        {
            Ok(analyse) => return Ok(*analyse.leihe),
            Err(e) if ist_broker_kapazitaet(&e) && versuch + 1 < STAPEL_KAPAZITAETSRETRIES => {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            Err(e) => return Err(e),
        }
    }
    unreachable!("der letzte Kapazitaetsversuch gibt immer zurueck")
}

pub(super) fn ist_broker_kapazitaet(fehler: &crate::ressourcen::broker::Brokerfehler) -> bool {
    use crate::ressourcen::Ablehnung;
    use crate::ressourcen::broker::Brokerfehler;

    matches!(
        fehler,
        Brokerfehler::Abgewiesen(
            Ablehnung::WarteschlangeVoll
                | Ablehnung::KlassenwarteschlangeVoll
                | Ablehnung::VerbraucherlisteVoll
        )
    )
}

fn ist_stapelabbruch(fehler: &crate::ressourcen::broker::Brokerfehler) -> bool {
    use crate::ressourcen::Ablehnung;
    use crate::ressourcen::broker::Brokerfehler;

    matches!(
        fehler,
        Brokerfehler::Abgebrochen
            | Brokerfehler::Ueberholt
            | Brokerfehler::Abgewiesen(Ablehnung::Abgebrochen | Ablehnung::UeberholteAbsicht)
    )
}

async fn speichere_bibliothek_budgetiert(state: &Arc<AppState>) -> Option<String> {
    let zustand = Arc::clone(state);
    match state
        .ressourcen()
        .ausfuehren(stapel_io_bedarf(BIBLIOTHEK_SPEICHER_SPITZE), move |_| {
            zustand.speichere_bibliothek()
        })
        .await
    {
        Ok(()) => None,
        Err(e) => {
            warn!(fehler = %e, "Bibliothek nach Stapelanalyse nicht gespeichert");
            Some(format!("Nicht gespeichert: {e}"))
        }
    }
}

/// Wechselt das Ausgabegerät und merkt sich die Wahl.
///
/// Erst wechseln, dann speichern. Eine Wahl, die gerade nicht funktioniert —
/// das Gerät ist belegt, abgezogen, kann kein `f32` —, soll den nächsten Start
/// nicht vergiften.
async fn setze_geraet(
    state: &Arc<AppState>,
    id: u32,
    geraet: Option<String>,
    endpunkt_id: Option<String>,
) -> Event {
    let name = match crate::einstellungen::pruefe_geraetenamen(geraet.as_deref()) {
        Ok(n) => n,
        Err(e) => return fehler(id, ErrorCode::BadRequest, e),
    };

    let endpunkt = match crate::einstellungen::pruefe_geraete_id(endpunkt_id.as_deref()) {
        Ok(id) => id,
        Err(e) => return fehler(id, ErrorCode::BadRequest, e),
    };
    let laeuft =
        match super::geraetewechsel::wechsle_mit_id(state, name.clone(), endpunkt.clone()).await {
            Ok(g) => g,
            Err(e) => return fehler(id, ErrorCode::KeinAudio, e),
        };

    let (gespeicherter_name, gespeicherter_endpunkt) =
        if laeuft.wunsch_erfuellt && (name.is_some() || endpunkt.is_some()) {
            (Some(laeuft.name.clone()), laeuft.endpunkt_id)
        } else {
            (name, endpunkt)
        };
    if let Err(e) = crate::einstellungen::aendere(|e| {
        e.ausgabegeraet = gespeicherter_name;
        e.ausgabegeraet_id = gespeicherter_endpunkt;
    }) {
        // Der Ton läuft bereits auf dem neuen Gerät. Das Speichern ist die
        // Zugabe für den nächsten Start, kein Grund, den Wechsel für
        // gescheitert zu erklären.
        warn!(fehler = %e, "Gerätewahl nicht gespeichert");
    }

    // Kein eigenes Ereignis: Der Statusbericht trägt den Gerätenamen ohnehin
    // zehnmal je Sekunde. Eine zweite Meldung wäre eine zweite Wahrheit.
    info!(geraet = %laeuft.name, "Ausgabegerät gewechselt und gemerkt");
    Event::Ok { id }
}

/// Wählt das Cue-Gerät und baut beide Streams neu.
///
/// Erst wechseln, dann speichern, wie bei [`setze_geraet`]: Eine Wahl,
/// die gerade nicht funktioniert, soll den nächsten Start nicht vergiften.
///
/// Anders als dort wird ein gescheiterter Cue nicht als Fehler gemeldet: Die
/// Musik läuft in jedem Fall weiter, und warum der Kopfhörer nicht kommt, steht in
/// `einstellungen.cueFehler`.
async fn setze_cue_geraet(
    state: &Arc<AppState>,
    id: u32,
    geraet: Option<String>,
    endpunkt_id: Option<String>,
) -> Event {
    let name = match crate::einstellungen::pruefe_geraetenamen(geraet.as_deref()) {
        Ok(n) => n,
        Err(e) => return fehler(id, ErrorCode::BadRequest, e),
    };

    let endpunkt = match crate::einstellungen::pruefe_geraete_id(endpunkt_id.as_deref()) {
        Ok(value) => value,
        Err(e) => return fehler(id, ErrorCode::BadRequest, e),
    };

    // Erst speichern, dann wechseln — hier herum, und das ist der Unterschied zum
    // Ausgabegerät: `geraetewechsel::wechsle` liest den Cue-Wunsch aus derselben
    // Datei. Stünde er dort noch nicht, baute der Wechsel den alten Kopfhörerweg
    // wieder auf.
    let mut ausgabe = None;
    if let Err(e) = crate::einstellungen::aendere(|e| {
        ausgabe = e.ausgabegeraet.clone();
        e.cue_geraet = name.clone();
        e.cue_geraet_id = endpunkt.clone();
    }) {
        warn!(fehler = %e, "Cue-Gerätewahl nicht gespeichert");
    }

    // Das Ausgabegerät bleibt, was es ist: Es wird nur mitgebaut.
    let laeuft = match super::geraetewechsel::wechsle(state, ausgabe).await {
        Ok(g) => g,
        Err(e) => {
            // Der Wechsel ist gescheitert — dann steht in der Datei ein Cue-Wunsch, der beim
            // nächsten Start noch einmal versucht wird.
            return fehler(id, ErrorCode::KeinAudio, e);
        }
    };

    let cue = laeuft.cue.name;
    let grund = laeuft.cue.fehler;
    if let Some(g) = grund.as_ref()
        && endpunkt.is_some()
    {
        return fehler(id, ErrorCode::BadRequest, g.clone());
    }
    if let Some(native) = laeuft.cue.endpunkt_id
        && (name.is_some() || endpunkt.is_some())
        && grund.is_none()
        && let Err(e) = crate::einstellungen::aendere(|aktuell| {
            if aktuell.cue_geraet == name && aktuell.cue_geraet_id == endpunkt {
                aktuell.cue_geraet_id = Some(native);
                aktuell.cue_geraet = cue.clone();
            }
        })
    {
        warn!(fehler = %e, "Cue-Endpunkt nicht gespeichert");
    }
    if let Some(g) = grund.as_deref() {
        warn!(grund = g, "Cue-Gerät gewählt, aber kein Kopfhörerweg");
    }
    info!(
        geraet = %laeuft.name,
        cue = cue.as_deref().unwrap_or("keins"),
        "Cue-Gerät gewechselt und gemerkt"
    );
    Event::Ok { id }
}

/// Wählt das Booth-Gerät und baut alle Streams neu.
///
/// Wort für Wort derselbe Ablauf wie [`setze_cue_geraet`] darüber, und aus
/// denselben Gründen: erst speichern, dann wechseln (der Wechsel liest
/// den Wunsch aus derselben Datei), und ein gescheiterter Booth wird nicht
/// als Fehler gemeldet — die Musik läuft in jedem Fall weiter, und warum der
/// Monitor nicht kommt, steht in `einstellungen.boothFehler`.
async fn setze_booth_geraet(
    state: &Arc<AppState>,
    id: u32,
    geraet: Option<String>,
    endpunkt_id: Option<String>,
) -> Event {
    let name = match crate::einstellungen::pruefe_geraetenamen(geraet.as_deref()) {
        Ok(n) => n,
        Err(e) => return fehler(id, ErrorCode::BadRequest, e),
    };

    let endpunkt = match crate::einstellungen::pruefe_geraete_id(endpunkt_id.as_deref()) {
        Ok(value) => value,
        Err(e) => return fehler(id, ErrorCode::BadRequest, e),
    };

    // Unter der Sperre der Einstellungen, wie beim Cue.
    let mut ausgabe = None;
    if let Err(e) = crate::einstellungen::aendere(|e| {
        ausgabe = e.ausgabegeraet.clone();
        e.booth_geraet = name.clone();
        e.booth_geraet_id = endpunkt.clone();
    }) {
        warn!(fehler = %e, "Booth-Gerätewahl nicht gespeichert");
    }

    let laeuft = match super::geraetewechsel::wechsle(state, ausgabe).await {
        Ok(g) => g,
        Err(e) => return fehler(id, ErrorCode::KeinAudio, e),
    };

    let booth = laeuft.booth.name;
    let grund = laeuft.booth.fehler;
    if let Some(g) = grund.as_ref()
        && endpunkt.is_some()
    {
        return fehler(id, ErrorCode::BadRequest, g.clone());
    }
    if let Some(native) = laeuft.booth.endpunkt_id
        && (name.is_some() || endpunkt.is_some())
        && grund.is_none()
        && let Err(e) = crate::einstellungen::aendere(|aktuell| {
            if aktuell.booth_geraet == name && aktuell.booth_geraet_id == endpunkt {
                aktuell.booth_geraet_id = Some(native);
                aktuell.booth_geraet = booth.clone();
            }
        })
    {
        warn!(fehler = %e, "Booth-Endpunkt nicht gespeichert");
    }
    if let Some(g) = grund.as_deref() {
        warn!(grund = g, "Booth-Gerät gewählt, aber kein Monitorweg");
    }
    info!(
        geraet = %laeuft.name,
        booth = booth.as_deref().unwrap_or("keins"),
        "Booth-Gerät gewechselt und gemerkt"
    );
    Event::Ok { id }
}

/// Wählt das Mikrofon und baut nur den Eingangsstrom neu.
///
/// Anders als bei [`setze_cue_geraet`] darüber wird die Ausgabe nicht angefasst.
async fn setze_mic_geraet(
    state: &Arc<AppState>,
    id: u32,
    geraet: Option<String>,
    endpunkt_id: Option<String>,
) -> Event {
    let name = match crate::einstellungen::pruefe_geraetenamen(geraet.as_deref()) {
        Ok(n) => n,
        Err(e) => return fehler(id, ErrorCode::BadRequest, e),
    };

    let endpunkt = match crate::einstellungen::pruefe_geraete_id(endpunkt_id.as_deref()) {
        Ok(value) => value,
        Err(e) => return fehler(id, ErrorCode::BadRequest, e),
    };

    let zustand = Arc::clone(state);
    let wunsch = name.clone();
    let wunsch_id = endpunkt.clone();
    let ergebnis = tokio::task::spawn_blocking(move || {
        zustand.setze_mikrofon(wunsch.as_deref(), wunsch_id.as_deref())
    })
    .await
    .unwrap_or_else(|e| Err(format!("Aufbau abgebrochen: {e}")));

    let (aktiv_name, aktiv_id) = match ergebnis {
        Ok(wahl) => wahl,
        Err(grund) => {
            warn!(grund = %grund, "Mikrofon nicht übernommen");
            // `KeinEingang`, nicht `KeinAudio`.
            return fehler(id, ErrorCode::KeinEingang, grund);
        }
    };

    // Erst jetzt merken: Was nicht läuft, gehört nicht in die Einstellungen. Unter der
    // Sperre der Einstellungen.
    if let Err(e) = crate::einstellungen::aendere(|e| {
        e.mic_geraet = aktiv_name.or_else(|| name.clone());
        e.mic_geraet_id = aktiv_id;
    }) {
        warn!(fehler = %e, "Mikrofonwahl nicht gespeichert");
    }
    info!(
        mikrofon = name.as_deref().unwrap_or("keins"),
        "Mikrofon gewechselt und gemerkt"
    );
    Event::Ok { id }
}

/// Was die Übersetzung eines Projekts in eine Zeitlinie ergeben hat.
struct UebersetzteZeitlinie {
    /// Gehaltene Notenquelle für „Version sichern“, auch nach späterem Dateischreiben.
    projektquelle: Arc<crate::projekt::Project>,
    planer: crate::projekt::planung::BlockPlanner,
    routen: Vec<(crate::projekt::planung::ObjectHandle, crate::audio::Stimme)>,
    /// Die zwei Automationsziele, die das heutige Projektmodell kennt.
    /// `None`, wenn das Projekt keine Rampe dieser Art trägt.
    gain_parameter: Option<crate::projekt::planung::ParameterHandle>,
    filter_parameter: Option<crate::projekt::planung::ParameterHandle>,
    /// Die Kanalziele dieses Projekts: je Spur, die auf ein Deck des Dokuments zeigt
    /// und `fader` oder `send` heisst, ein Eintrag aus Parameterhandle, Objekthandle
    /// des Decks und Ziel.
    kanal_parameter: Vec<(
        crate::projekt::planung::ParameterHandle,
        crate::projekt::planung::ObjectHandle,
        crate::audio::AutomationsZiel,
    )>,
    /// Die Bahnen auf Spuren dieser Zeitlinie, gebunden über dieselbe Funktion wie der Offline-Render:
    /// Geräteregler und die alten Stimmennamen je Spur.
    automation: crate::projekt::planung::Bindungen,
    ereignisse: u64,
    quelle: &'static str,
    spielend: bool,
    revision: Option<String>,
    muster: Option<String>,
    audiofenster: usize,
    /// Kennung und Handle jeder Quelle dieser Fenster — der Abgleich, ob ein vorab geladener Vorrat zu genau
    /// diesem Kompilat gehört (Handles gelten nur in ihrem Kompilat).
    audioquellen: Vec<(
        crate::projekt::ObjectId,
        crate::projekt::planung::ObjectHandle,
    )>,
    /// Klang je Muster: die Tafel des globalen Sequenzers in der Stimmenfolge des Live-Wegs, gebaut aus demselben
    /// Kompilat. Geht vor der Planfreigabe in den Ring.
    klang_tafel: Option<Box<crate::audio::geraete::KlangTafel>>,
}

/// Die Tafel „Klang je Muster“ eines Projekts für den Live-Weg des globalen Sequenzers: aus dem Projekt nach
/// dem Klangvertrag (`klangvertrag::bereinige`), in der Stimmenfolge der Besitzerspuren — dieselbe Lesung wie
/// das Klangladen. `None` ohne eigenen Klang je Muster.
pub(super) fn klang_tafel_live(
    projekt: &crate::projekt::Project,
) -> Result<Option<crate::audio::geraete::KlangTafel>, (ErrorCode, String)> {
    if !crate::projekt::geraete::musterklang::aktiv(projekt) {
        return Ok(None);
    }
    let (bereinigt, _) = crate::projekt::klangvertrag::bereinige(projekt, None);
    let spuren = seq_klangladen::besitzerspuren(&bereinigt, None)?;
    crate::projekt::geraete::musterklang::tafel_live(&bereinigt, &spuren)
        .map_err(|e| (ErrorCode::BadRequest, e))
}

/// Der Automationsname des Kanalfaders.
const KANAL_FADER_PARAMETER: &str = "fader";
/// Der des Effekt-Sends desselben Kanals.
const KANAL_SEND_PARAMETER: &str = "send";

/// Das Ziel, das ein Automationsname am Kanalzug bedeutet — oder `None`.
///
/// Zwei Bedingungen, beide notwendig, und die zweite prüft der
/// Aufrufer: Der Name muss [`KANAL_FADER_PARAMETER`] oder
/// [`KANAL_SEND_PARAMETER`] sein, *und* das Ziel der Spur muss ein Deck
/// dieses Dokuments sein (`decks[n].id`). Eine Spur namens `fader` auf
/// einem Muster bleibt damit wirkungslos, statt auf gut Glück einen Kanal
/// zu bewegen — dieselbe Strenge wie bei den zwei Stimmenparametern.
fn kanalziel_fuer(parameter: &str, adresse: u8) -> Option<crate::audio::AutomationsZiel> {
    match parameter {
        KANAL_FADER_PARAMETER => Some(crate::audio::AutomationsZiel::KanalFader { deck: adresse }),
        KANAL_SEND_PARAMETER => Some(crate::audio::AutomationsZiel::KanalSend { deck: adresse }),
        _ => None,
    }
}

/// Die Antwort auf `seqZeitlinieAktivieren`, ohne die Befehlsnummer.
struct Zeitlinienantwort {
    quelle: &'static str,
    spuren: u32,
    ereignisse: u64,
    stand: crate::server::protocol::EreignisStatus,
    spielend: bool,
    revision: Option<String>,
    muster: Option<String>,
    stream_epoche: u64,
    zeitlinien_epoche: u32,
    /// Der Plan gehört einem Auftrag, der auf eine Taktgrenze wartet.
    wartestelle: Option<Wartestelle>,
}

/// Wo ein Auftrag für eine Taktgrenze beim Planungsdienst steht.
struct Wartestelle {
    kennung: u64,
    /// Wie viele Takte noch; `None`: Er hat schon eingesetzt.
    rest_takte: Option<f64>,
    ende: Option<tokio::sync::oneshot::Receiver<()>>,
    quelle: Arc<crate::projekt::Project>,
}

/// Ein Projekt, wie die Aktivierung es einmal gelesen hat.
struct Gelesenes {
    projekt: crate::projekt::Project,
    revision: String,
}

/// Womit ein Auftrag der Aktivierung anfängt. Zwischen zwei Aufträgen liest der Haushalt Dateiköpfe oder holt
/// Audiofenster; was der vorige schon hat, nimmt der nächste mit. So wird je Aktivierung einmal gelesen und einmal
/// übersetzt, gleich auf wie viel sie warten muss.
enum Schaltstand {
    Ungelesen,
    Gelesen(Box<Gelesenes>, super::projekte::Quellkoepfe),
    Uebersetzt(
        Box<UebersetzteZeitlinie>,
        Box<super::zeitlinienclips::Clipvorrat>,
    ),
}

/// Womit er endet.
enum Schaltschritt {
    Geschaltet(Zeitlinienantwort),
    /// Quellen des Arrangements ohne Format.
    BrauchtKoepfe(Box<Gelesenes>, super::projekte::Kopfbedarf),
    /// Audioclips ohne Leihe.
    BrauchtFenster(Box<UebersetzteZeitlinie>, super::zeitlinienclips::Geplant),
}

/// Liest das gespeicherte Projekt für [`schalte_zeitlinie`].
///
/// Datei-I/O; gehört deshalb in einen Blocking-Worker und nie auf den Verbindungs-Task.
fn lies_fuer_zeitlinie(name: &str) -> Result<Gelesenes, (ErrorCode, String)> {
    if !super::projekte::name_erlaubt(name) {
        return Err((
            ErrorCode::BadRequest,
            format!("Projektname {name} ist nicht erlaubt"),
        ));
    }
    let stand = super::projekte::lies_kanonisch_in(&super::projekte::ordner(), name)
        .map_err(|grund| (ErrorCode::BadRequest, grund))?
        .ok_or_else(|| {
            (
                ErrorCode::BadRequest,
                format!("Projekt {name} gibt es nicht"),
            )
        })?;
    Ok(Gelesenes {
        projekt: stand.projekt,
        revision: stand.revision,
    })
}

/// Ob die Zeitlinie an dieser Adresse ein Arrangement ist. Nur dann spielen die Formate der Quellen eine Rolle; ein
/// Sequenzer wartet nicht auf Dateiköpfe, die er nicht braucht.
fn fuehrt_arrangement(projekt: &crate::projekt::Project, deck: Option<DeckId>) -> bool {
    match deck {
        None => projekt.global_sequencer.is_none(),
        Some(deck) => projekt.decks.iter().any(|d| {
            d.address == deck.index() as u8
                && d.transport.owner == crate::projekt::TransportOwner::Arrangement
        }),
    }
}

/// Der Teil ohne Datei: aus einem geladenen Projekt wird eine Zeitlinie.
fn stimmenplaetze(
    spuren: Vec<&crate::projekt::Track>,
    platz_bleibt: bool,
) -> Vec<(usize, &crate::projekt::Track)> {
    let spuren = spuren.into_iter();
    if platz_bleibt {
        spuren
            .take(crate::audio::MAX_STIMMEN)
            .enumerate()
            .filter(|(_, spur)| spur.enabled)
            .collect()
    } else {
        spuren
            .filter(|spur| spur.enabled)
            .take(crate::audio::MAX_STIMMEN)
            .enumerate()
            .collect()
    }
}

fn zeitlinie_aus_projekt(
    name: &str,
    projekt: &crate::projekt::Project,
    deck: Option<DeckId>,
    ab_takt: Option<f64>,
    abtastrate: u32,
) -> Result<UebersetzteZeitlinie, (ErrorCode, String)> {
    let plan = uebersetze_projekt(name, projekt, abtastrate)?;
    zeitlinie_aus_plan(name, Arc::new(projekt.clone()), plan, deck, ab_takt)
}

/// Die eine Übersetzung einer Aktivierung: Zeitlinie und Audiofenster kommen aus demselben Plan.
fn uebersetze_projekt(
    name: &str,
    projekt: &crate::projekt::Project,
    abtastrate: u32,
) -> Result<crate::projekt::planung::ProjectPlan, (ErrorCode, String)> {
    let beginn = std::time::Instant::now();
    let plan = crate::projekt::planung::compile_project(projekt, abtastrate)
        .map_err(|e| (ErrorCode::BadRequest, format!("{name}: {e}")))?;
    // Was beim Übersetzen auffiel, geht ins Laufprotokoll — wie die Hinweise
    // des Projektladers daneben. Ein eigenes Protokollfeld dafür wäre eine
    // Drahtänderung für etwas, das man einmal beim Einschalten liest.
    for hinweis in &plan.notices {
        warn!(projekt = %name, "Zeitlinie übersetzt mit Hinweis: {hinweis}");
    }
    info!(
        projekt = %plan.project_id.0,
        revision = plan.project_revision,
        ms = beginn.elapsed().as_millis() as u64,
        "Projekt in eine Zeitlinie übersetzt"
    );
    Ok(plan)
}

/// Aus dem Plan eines Projekts wird die Zeitlinie einer Adresse, mit allem, was ihr Anhängen braucht.
fn zeitlinie_aus_plan(
    name: &str,
    projektquelle: Arc<crate::projekt::Project>,
    mut plan: crate::projekt::planung::ProjectPlan,
    deck: Option<DeckId>,
    ab_takt: Option<f64>,
) -> Result<UebersetzteZeitlinie, (ErrorCode, String)> {
    use crate::projekt::planung::BlockPlanner;

    let projekt = &*projektquelle;
    // Audioclips: Ihre Fenster bindet nicht diese Funktion, sondern der geladene Vorrat
    // (`server/zeitlinienclips.rs`) beim Schalten. Hier wird nur gezählt, welche zur aktivierten Zeitlinie gehören.

    // Die Adresse wählt die Zeitlinie und die Spuren, die sie bedient.
    let (zeitlinie, quelle, deck_id) = match deck {
        Some(d) => {
            let adresse = d.index() as u8;
            let index = plan
                .decks
                .iter()
                .position(|p| p.deck_address == adresse)
                .ok_or_else(|| {
                    (
                        ErrorCode::BadRequest,
                        format!("Projekt {name} kennt Deck {} nicht", d.kurz()),
                    )
                })?;
            let deck_id = projekt
                .decks
                .iter()
                .find(|x| x.address == adresse)
                .map(|x| x.id.clone());
            let zeitlinie = plan.decks.swap_remove(index);
            // Dieselbe Unterscheidung wie unten beim globalen: Ein Deck auf
            // „Sequenzer" traegt seine Muster, eines auf „Arrangement" die
            // Clips seiner Spuren.
            let quelle = match zeitlinie.owner {
                crate::projekt::TransportOwner::Live => "deckSequenzer",
                crate::projekt::TransportOwner::Arrangement => "deckArrangement",
            };
            (zeitlinie, quelle, deck_id)
        }
        None => match plan.global_sequencer.take() {
            Some(zeitlinie) => (zeitlinie, "globalSequencer", None),
            None => (plan.global_arrangement, "globalArrangement", None),
        },
    };
    let ereignisse = zeitlinie.event_count() as u64;
    // Die Fenster der aktivierten Zeitlinie: Nur Arrangementzeitlinien tragen Audioclips, und ihre Fenster
    // tragen die Adresse ihres Besitzers.
    let (audiofenster, audioquellen) = if matches!(quelle, "deckArrangement" | "globalArrangement")
    {
        let eigene: Vec<_> = plan
            .resource_windows
            .iter()
            .filter(|f| f.deck_address == zeitlinie.deck_address)
            .collect();
        let mut quellen: Vec<(
            crate::projekt::ObjectId,
            crate::projekt::planung::ObjectHandle,
        )> = Vec::new();
        for f in &eigene {
            if let Some(id) = plan.registry.kennung(f.source)
                && !quellen.iter().any(|(_, h)| *h == f.source)
            {
                quellen.push((id.clone(), f.source));
            }
        }
        (eigene.len(), quellen)
    } else {
        (0, Vec::new())
    };
    let muster = if matches!(quelle, "deckSequenzer" | "globalSequencer") {
        let state = match deck {
            Some(d) => projekt
                .decks
                .iter()
                .find(|p| p.address == d.index() as u8)
                .and_then(|p| p.sequencer.as_ref()),
            None => projekt.global_sequencer.as_ref().map(|p| &p.state),
        };
        state
            .filter(|s| !s.chain_enabled || s.chain.is_empty())
            .map(|s| s.playing_pattern_id.0.clone())
    } else {
        None
    };

    // Spur i bedient Stimme i.
    let sequenzer = matches!(quelle, "deckSequenzer" | "globalSequencer");
    let spuren: Vec<_> = if sequenzer {
        seq_klangladen::besitzerspuren(projekt, deck)?
    } else {
        projekt
            .tracks
            .iter()
            .filter(|t| t.deck_id == deck_id)
            .collect()
    };
    let routen = stimmenplaetze(spuren.clone(), sequenzer)
        .into_iter()
        .map(|(i, t)| {
            plan.registry
                .handle(&t.id)
                .map(|griff| (griff, crate::audio::Stimme::von_index(i)))
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| (ErrorCode::BadRequest, format!("{name}: {e}")))?;

    // Genau zwei Automationsnamen kennt das Modell (`projekt/migration.rs`): die
    // Zwei-Punkt-Rampe auf den Pegel und die auf den Bassfilter. Nur hier eingetragene
    // Handles dürfen im Callback einen Regler bewegen — ein unbekannter Name bleibt
    // wirkungslos, statt auf gut Glück den nächstbesten zu treffen.
    let gain_parameter = plan.registry.parameter_handle("linearGain").ok();
    let filter_parameter = plan.registry.parameter_handle("bassFilter").ok();

    // Und die Kanalziele. Der Parameterhandle kommt aus dem Namen und ist für zwei
    // Decks derselbe; erst der Objekthandle des Decks trennt sie, deshalb steht er
    // hier daneben.
    let mut kanal_parameter: Vec<(_, _, _)> = Vec::new();
    for lane in &projekt.automation {
        let Some(deck) = projekt.decks.iter().find(|d| d.id == lane.target_id) else {
            continue;
        };
        let Some(ziel) = kanalziel_fuer(&lane.parameter, deck.address) else {
            continue;
        };
        let (Ok(parameter), Ok(objekt)) = (
            plan.registry.parameter_handle(&lane.parameter),
            plan.registry.handle(&lane.target_id),
        ) else {
            continue;
        };
        // Zwei Spuren mit demselben Namen auf demselben Deck sind im
        // Dokument möglich; eine doppelte Bindung wäre eine Absage. Die
        // erste gilt — und die zweite fährt denselben Regler ohnehin.
        if kanal_parameter
            .iter()
            .any(|&(p, o, _)| p == parameter && o == objekt)
        {
            continue;
        }
        kanal_parameter.push((parameter, objekt, ziel));
    }
    // Die Bahnen der Spuren dieser Zeitlinie: eine Bindung für Live und Offline. Was nichts bewegt, steht im
    // Laufprotokoll statt die Zeitlinie abzusagen.
    let im_stueck = crate::projekt::planung::kettenbahnen(projekt, deck.map(|d| d.index() as u8));
    let automation = crate::projekt::planung::binde_automation(
        &plan.registry,
        &spuren,
        projekt.automation.iter().chain(&im_stueck),
    );
    for hinweis in &automation.hinweise {
        warn!("{name}: {hinweis}");
    }

    let spielend = zeitlinie.initial_playing;
    let mut planer = BlockPlanner::new(zeitlinie)
        .map_err(|e| (ErrorCode::BadRequest, format!("{name}: {e}")))?;
    // Vier Viertel je Takt, wie bei `schnittSpielen`. Ein Sprung hinter das
    // Ende einer Schleife rastet hinein, statt ins Leere zu zeigen — das
    // macht `BlockPlanner::seek` selbst.
    if let Some(takt) = ab_takt {
        let position = crate::projekt::MusicalTime::from_quarters(takt * 4.0)
            .map_err(|e| (ErrorCode::BadRequest, e))?;
        planer
            .seek(position)
            .map_err(|e| (ErrorCode::BadRequest, format!("{name}: {e}")))?;
    }
    // Die Kennungen gehen mit dem Planer: Handles gelten nur in diesem Kompilat, und
    // ein Nachfolger findet die klingenden Noten dieses Plans ueber die Kennung
    // wieder.
    planer.merke_kennungen(Arc::new(plan.registry));
    let klang_tafel = if quelle == "globalSequencer" {
        klang_tafel_live(projekt)
            .map_err(|(code, e)| (code, format!("{name}: {e}")))?
            .map(Box::new)
    } else {
        None
    };
    Ok(UebersetzteZeitlinie {
        projektquelle,
        planer,
        routen,
        gain_parameter,
        filter_parameter,
        kanal_parameter,
        automation,
        ereignisse,
        quelle,
        spielend,
        revision: None,
        muster,
        audiofenster,
        audioquellen,
        klang_tafel,
    })
}

#[derive(Clone, Copy)]
struct ZeitlinienAuftrag {
    audio: crate::audio::EreignisAuftrag,
    rate: u32,
    spielen: Option<bool>,
    /// Den Lauf des Plans an dieser Adresse fortsetzen, statt ihn zu ersetzen.
    nahtlos: bool,
    einsatz: Einsatz,
}

/// Wann ein nahtloser Auftrag wirkt, und für welchen Plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Einsatz {
    /// Am nächsten Übergabepunkt, an derselben Stelle weiter.
    Sofort,
    /// Auf dem nächsten Vielfachen von so vielen Takten, bei seinem Takt 1.
    Taktgrenze { takte: u8 },
    /// Neuer Inhalt für den klingenden Plan, solange der genannte Auftrag noch wartet.
    Klingend { wartet: u64 },
    /// Neuer Inhalt für den wartenden.
    Wartend { wartet: u64 },
}

impl Einsatz {
    /// Der Auftrag an den Planungsdienst, bei einem neuen Wartenden samt dem Empfänger, der seine Grenze meldet.
    #[allow(clippy::type_complexity)]
    fn warteart(
        self,
        nummer: u64,
    ) -> Option<(
        crate::audio::Warteart,
        Option<tokio::sync::oneshot::Receiver<()>>,
    )> {
        use crate::audio::Warteart;
        match self {
            Self::Sofort => None,
            Self::Taktgrenze { takte } => {
                let (ende, gehoert) = tokio::sync::oneshot::channel();
                let art = Warteart::Neu {
                    kennung: nummer,
                    takte,
                    ende,
                };
                Some((art, Some(gehoert)))
            }
            Self::Klingend { wartet } => Some((Warteart::Klingend { wartet }, None)),
            Self::Wartend { wartet } => Some((Warteart::Wartend { wartet }, None)),
        }
    }

    /// Der Wartende, dessen Wahl dieser Auftrag spielt.
    fn wartender(self, nummer: u64) -> Option<u64> {
        match self {
            Self::Taktgrenze { .. } => Some(nummer),
            Self::Wartend { wartet } => Some(wartet),
            Self::Sofort | Self::Klingend { .. } => None,
        }
    }
}

/// Ob ein Auftrag für eine Taktgrenze noch der jüngste an seiner Adresse ist. Wer acht Muster schnell
/// durchklickt, hört auf der Eins das letzte; die davor werden gar nicht erst übersetzt.
fn wartet_noch(
    state: &AppState,
    adresse: u8,
    auftrag: &ZeitlinienAuftrag,
) -> Result<(), (ErrorCode, String)> {
    let nummer = auftrag.audio.nummer();
    let platz = self::adresse(DeckId::neu(adresse)).index();
    let gilt = !matches!(auftrag.einsatz, Einsatz::Taktgrenze { .. })
        || matches!(state.geraete_folger.wartet(platz), Some((k, _)) if k == nummer);
    gilt.then_some(()).ok_or_else(|| {
        (
            ErrorCode::Verworfen,
            "Ein neuerer Auftrag hat diesen Musterwechsel abgelöst".to_string(),
        )
    })
}

fn zeitlinien_fehler(error: crate::audio::EreignisFehler) -> (ErrorCode, String) {
    let code = match error {
        crate::audio::EreignisFehler::Ueberholt => ErrorCode::Verworfen,
        crate::audio::EreignisFehler::TransportUeberlastet => ErrorCode::Ueberlastet,
        _ => ErrorCode::BadRequest,
    };
    (code, error.to_string())
}
/// Empfangsreihenfolge vor Scheduler, Haushalt und Projekt-I/O sichern.
fn reserviere_zeitlinienauftrag(
    state: &AppState,
) -> Result<ZeitlinienAuftrag, (ErrorCode, String)> {
    let guard = state.audio();
    let audio = guard.as_ref().ok_or_else(|| {
        (
            ErrorCode::KeinAudio,
            state
                .audio_fehler
                .clone()
                .unwrap_or_else(|| "Audio-Ausgabe läuft nicht".into()),
        )
    })?;
    Ok(ZeitlinienAuftrag {
        audio: audio
            .reserviere_ereignisauftrag()
            .map_err(zeitlinien_fehler)?,
        rate: audio.abtastrate,
        spielen: None,
        nahtlos: false,
        einsatz: Einsatz::Sofort,
    })
}

/// Wohin eine Aktivierung schaltet: ein Wertepaket, damit [`schalte_zeitlinie`] mit dem Clipvorrat nicht acht
/// einzelne Parameter trägt.
#[derive(Clone, Copy)]
struct Zeitlinienziel {
    adresse: u8,
    deck: Option<DeckId>,
    ab_takt: Option<f64>,
}

/// Legt den Schwung, den gerade jemand zieht, in das geladene Modell. Die Datei bleibt, wie sie ist.
fn schwung_vorhoeren(
    projekt: &mut crate::projekt::Project,
    vorschau: &Schwungvorschau,
) -> Result<(), (ErrorCode, String)> {
    let absage = |grund: String| (ErrorCode::BadRequest, grund);
    vorschau.schwung.validate().map_err(absage)?;
    let muster = projekt
        .patterns
        .iter_mut()
        .find(|p| p.id == vorschau.muster)
        .ok_or_else(|| absage(format!("Muster {} fehlt", vorschau.muster.0)))?;
    muster.groove.shuffle = Some(vorschau.schwung.clone());
    Ok(())
}

/// Hängt die übersetzte Zeitlinie an den Planungsdienst.
///
/// Die Abtastrate wird zweimal gelesen: einmal für die Übersetzung und
/// einmal beim Anhängen. Kam dazwischen ein Gerätewechsel, sind alle Frames
/// der Zeitlinie für die falsche Rate gerechnet — dann wird abgesagt statt
/// verstimmt gespielt.
fn schalte_zeitlinie(
    state: &AppState,
    ziel: Zeitlinienziel,
    name: &str,
    soll_abbrechen: &dyn Fn() -> bool,
    auftrag: ZeitlinienAuftrag,
    stand: Schaltstand,
    vorschau: Option<&Planvorschau>,
) -> Result<Schaltschritt, (ErrorCode, String)> {
    let Zeitlinienziel {
        adresse,
        deck,
        ab_takt,
    } = ziel;
    #[cfg(test)]
    let _zaehlung = zeitlinienmessung::betreten(name);
    let abgebrochen = || {
        (
            ErrorCode::Verworfen,
            "Die Zeitlinie wurde nicht aktiviert: Der Auftrag wurde abgebrochen".to_string(),
        )
    };
    if soll_abbrechen() {
        return Err(abgebrochen());
    }
    let keine_ausgabe = || {
        (
            ErrorCode::KeinAudio,
            state
                .audio_fehler
                .clone()
                .unwrap_or_else(|| "Audio-Ausgabe läuft nicht".to_string()),
        )
    };
    // Der Griff fällt vor dem Lesen der Datei wieder: Ein Gerätewechsel
    // braucht dasselbe Schloss schreibend, und er darf nicht Sekunden auf
    // einen Dateizugriff warten.
    let rate = auftrag.rate;
    {
        let guard = state.audio();
        guard
            .as_ref()
            .ok_or_else(keine_ausgabe)?
            .pruefe_ereignisauftrag(auftrag.audio)
            .map_err(zeitlinien_fehler)?;
    }
    wartet_noch(state, adresse, &auftrag)?;
    let schalte = |uebersetzt, clips| {
        schalte_uebersetzte_zeitlinie(state, adresse, uebersetzt, soll_abbrechen, auftrag, clips)
            .map(Schaltschritt::Geschaltet)
    };
    let gelesen = match stand {
        Schaltstand::Uebersetzt(uebersetzt, clips) => return schalte(*uebersetzt, Some(*clips)),
        // Die Formate aus den Dateiköpfen: Ein Schnitt-v2-Dokument trägt keine Abtastrate, und ohne sie stünde
        // jeder `ClipStart` auf Quellframe 0. Nur nachgetragen, nie ersetzt.
        Schaltstand::Gelesen(mut gelesen, koepfe) => {
            super::projekte::koepfe_eintragen(&mut gelesen.projekt, &koepfe);
            gelesen
        }
        Schaltstand::Ungelesen => {
            let gelesen = Box::new(lies_fuer_zeitlinie(name)?);
            if fuehrt_arrangement(&gelesen.projekt, deck)
                && let Some(bedarf) = super::projekte::fehlende_koepfe(&gelesen.projekt)
            {
                return Ok(Schaltschritt::BrauchtKoepfe(gelesen, bedarf));
            }
            gelesen
        }
    };
    let Gelesenes {
        mut projekt,
        revision,
    } = *gelesen;
    seq_klangladen::setze_transport(&mut projekt, deck, auftrag.spielen)?;
    // Die jüngste Musterwahl, nicht die des eigenen Befehls: Ein älterer Auftrag, der erst jetzt rechnet, plante
    // sonst ein Muster, das niemand mehr will. Auch die Neuplanung des Folgers und `seqStart` nehmen sie hier.
    let platz = self::adresse(deck).index();
    let folger = &state.geraete_folger;
    match auftrag.einsatz.wartender(auftrag.audio.nummer()) {
        Some(wer) => folger.wartewahl_anwenden(platz, wer, name, &mut projekt, deck),
        None => folger.wahl_anwenden(platz, name, &mut projekt, deck),
    }
    .map_err(|grund| (ErrorCode::BadRequest, grund))?;
    if let Some(schwung) = vorschau.and_then(|v| v.schwung.as_ref()) {
        schwung_vorhoeren(&mut projekt, schwung)?;
    }
    let revision = stueck_vorschau::anwenden(vorschau, &mut projekt, deck, revision)?;
    let plan = uebersetze_projekt(name, &projekt, rate)?;
    let fenster = super::zeitlinienclips::plane(&projekt, &plan, adresse, rate);
    let mut uebersetzt = zeitlinie_aus_plan(name, Arc::new(projekt), plan, deck, ab_takt)?;
    uebersetzt.revision = Some(revision);
    if soll_abbrechen() {
        return Err(abgebrochen());
    }
    match fenster {
        Some(geplant) => Ok(Schaltschritt::BrauchtFenster(Box::new(uebersetzt), geplant)),
        None => schalte(uebersetzt, None),
    }
}

/// Gemeinsamer Übergabepunkt für reine Planung und das vorherige Klangladen. Die
/// vorbereiteten Klangbefehle stehen beim zweiten Weg bereits vor der Planfreigabe
/// im Ring.
fn schalte_uebersetzte_zeitlinie(
    state: &AppState,
    adresse: u8,
    mut uebersetzt: UebersetzteZeitlinie,
    soll_abbrechen: &dyn Fn() -> bool,
    auftrag: ZeitlinienAuftrag,
    clips: Option<super::zeitlinienclips::Clipvorrat>,
) -> Result<Zeitlinienantwort, (ErrorCode, String)> {
    let keine_ausgabe = || {
        (
            ErrorCode::KeinAudio,
            "Audio-Ausgabe läuft nicht".to_string(),
        )
    };
    let abgebrochen = || {
        (
            ErrorCode::Verworfen,
            "Die Zeitlinie wurde nicht aktiviert: Der Auftrag wurde abgebrochen".to_string(),
        )
    };
    let rate = auftrag.rate;
    let griff = state.audio();
    let audio = griff.as_ref().ok_or_else(keine_ausgabe)?;
    audio
        .pruefe_ereignisauftrag(auftrag.audio)
        .map_err(zeitlinien_fehler)?;
    if audio.abtastrate != rate {
        return Err((
            ErrorCode::Verworfen,
            "Das Ausgabegerät hat während der Übersetzung gewechselt".to_string(),
        ));
    }
    let mut routing = routing_fuer_zeitlinie(&uebersetzt)?;
    let spuren = uebersetzt.routen.len() as u32;
    if soll_abbrechen() {
        return Err(abgebrochen());
    }
    wartet_noch(state, adresse, &auftrag)?;
    // Audioclips: Gebunden wird die Arrangementzeitlinie der Adresse — global (Summe) oder eines Decks (sein
    // Kanal) — beim Ersetzen (nicht nahtlos), und nur ein Vorrat aus genau diesem Kompilat: dieselbe Revision, für
    // jede Kennung derselbe Handle. Alles andere bleibt stumm und steht unten in der Warnung, mit Grund.
    let audiofenster = uebersetzt.audiofenster;
    let mut clipgrund: Option<String> = None;
    let vorrat = match clips {
        Some(vorrat) => {
            match vorrat.fuer_plan(uebersetzt.revision.as_deref(), &uebersetzt.audioquellen) {
                Ok(x) => Some(x),
                Err(grund) => {
                    clipgrund = Some(grund);
                    None
                }
            }
        }
        None => None,
    };
    let mut gebunden_fenster = 0usize;
    let mut ungebunden = audiofenster;
    // Klang je Muster: Die Tafel geht vor dem Plan in den Ring, an den globalen Sequenzer.
    let mut klang_tafel = uebersetzt.klang_tafel.take().map(|tafel| {
        crate::commands::SeqBefehl::KlangTafel(Some(tafel)).an(crate::commands::Seqadresse::Global)
    });
    let tafel_verloren = || {
        warn!(
            "Klang je Muster: Der Befehlsring nahm die Tafel nicht an; es klingt der vorige Satz"
        );
    };
    // Tempo je Muster: Was der Plan nicht selbst stellt, geht mit ihm hinaus.
    let tempo = plantempo::Plantempo::von(
        &uebersetzt.projektquelle,
        state.seq_kontext.gespielt(adresse).as_deref(),
        DeckId::neu(adresse),
    );
    let mut planer = uebersetzt.planer;
    let antwort = |zeitlinien_epoche: u32, wartestelle: Option<Wartestelle>| {
        let stand = audio.ereignisstand().ok_or_else(|| {
            (
                ErrorCode::KeinAudio,
                "Der Planungsdienst läuft nicht".to_string(),
            )
        })?;
        Ok(Zeitlinienantwort {
            quelle: uebersetzt.quelle,
            spuren,
            ereignisse: uebersetzt.ereignisse,
            stand: stand.into(),
            spielend: uebersetzt.spielend,
            revision: uebersetzt.revision.clone(),
            muster: uebersetzt.muster.clone(),
            stream_epoche: stand.stream_epoche,
            zeitlinien_epoche,
            wartestelle,
        })
    };
    let im_kontext = |antwort: &Zeitlinienantwort| {
        state.seq_kontext.plan(
            adresse,
            antwort.stream_epoche,
            antwort.zeitlinien_epoche,
            antwort.revision.clone(),
            Arc::clone(&uebersetzt.projektquelle),
        );
    };
    // Auf der Eins: Der Auftrag wartet beim Planungsdienst, oder er bringt einem der beiden Pläne neuen Inhalt,
    // während einer wartet. Klingt nichts, auf dessen Takt er warten könnte, kommen Planer und Routing zurück, und er
    // wirkt sofort.
    let nummer = auftrag.audio.nummer();
    if let Some((art, ende)) = auftrag.einsatz.warteart(nummer)
        && auftrag.nahtlos
    {
        let neu = matches!(auftrag.einsatz, Einsatz::Taktgrenze { .. });
        if audiofenster == 0 {
            // Der klingende Plan nimmt seine Tafel mit wie bei jedem Tausch. Ein wartender braucht keine eigene: Sie trägt
            // alle Muster des Projekts, und nach jedem Schreiben schickt der Folger sie neu.
            if matches!(auftrag.einsatz, Einsatz::Klingend { .. })
                && let Some(befehl) = klang_tafel.take()
                && !audio.sende(befehl)
            {
                tafel_verloren();
            }
            let stelle = |rest_takte, ende| Wartestelle {
                kennung: auftrag.einsatz.wartender(nummer).unwrap_or(nummer),
                rest_takte,
                ende,
                quelle: Arc::clone(&uebersetzt.projektquelle),
            };
            match audio
                .stelle_ereignisplanung_an(adresse, planer, routing, auftrag.audio, art)
                .map_err(zeitlinien_fehler)?
            {
                crate::audio::Warteantwort::Wartet { epoche, rest_takte } => {
                    return antwort(epoche, Some(stelle(Some(rest_takte), ende)));
                }
                crate::audio::Warteantwort::Sofort { epoche } => {
                    if matches!(auftrag.einsatz, Einsatz::Wartend { .. }) {
                        return antwort(epoche, Some(stelle(None, None)));
                    }
                    if let Some(tempo) = tempo {
                        tempo.zieht_nach(state, audio, true);
                    }
                    let antwort = antwort(epoche, None)?;
                    im_kontext(&antwort);
                    return Ok(antwort);
                }
                crate::audio::Warteantwort::Vorbei => {
                    return Err((
                        ErrorCode::Verworfen,
                        "Die Taktgrenze war inzwischen erreicht".to_string(),
                    ));
                }
                crate::audio::Warteantwort::KeinLauf(zurueck) => (planer, routing) = *zurueck,
            }
        } else if !neu {
            return Err((
                ErrorCode::BadRequest,
                "Eine Zeitlinie mit Audioclips wird nicht neu geplant, während ein Muster wartet"
                    .to_string(),
            ));
        }
        state.geraete_folger.wartet_nicht(
            self::adresse(DeckId::neu(adresse)).index(),
            nummer,
            true,
        );
    }
    // Nahtlos: Klingt an der Adresse ein Plan, setzt der neue dessen Lauf fort und
    // behaelt die Epoche. Sonst - und ohne den Wunsch - ersetzt die Aktivierung den
    // Plan.
    let aktiviert = if auftrag.nahtlos {
        // Nahtlos mit Audioclips: Der Tausch behält die Epoche, aber nicht die Handles. Die neue Bank bedient
        // darum genau die Pakete dieses Auftrags und geht vor dem Tausch hinaus: Der Callback hängt klingende
        // Stimmen über den stabilen Fensterschlüssel in sie um (ohne Ausblendung) und liest Starts, die noch vom
        // Vorgänger im Ring stehen, aus dessen Bank.
        let bank = match vorrat {
            Some((fenster, instanzen, rest, grund)) if !fenster.is_empty() => {
                let n = fenster.len();
                match crate::audio::ZeitlinienClipbank::fuer_tausch(
                    adresse,
                    auftrag.audio.nummer(),
                    fenster,
                )
                .and_then(|b| b.mit_instanzen(instanzen))
                {
                    Ok(bank) => {
                        gebunden_fenster = n;
                        ungebunden = rest;
                        clipgrund = grund;
                        Some(Box::new(bank))
                    }
                    Err(e) => {
                        clipgrund = Some(e);
                        None
                    }
                }
            }
            Some((_, _, _, grund)) => {
                clipgrund = grund;
                None
            }
            None => None,
        };
        match bank {
            Some(bank) => {
                if !audio.sende(crate::commands::AudioBefehl::ZeitlinienClips(
                    adresse,
                    Some(bank),
                )) {
                    gebunden_fenster = 0;
                    ungebunden = audiofenster;
                    clipgrund = Some("Der Befehlsring nahm die Clipbank nicht an".into());
                }
            }
            None if audiofenster > 0 => {
                // Eine Bank des alten Kompilats darf die Starts des neuen nicht bedienen.
                let _ = audio.sende(crate::commands::AudioBefehl::ZeitlinienClips(adresse, None));
                clipgrund.get_or_insert_with(|| "kein Clipvorrat für den nahtlosen Tausch".into());
            }
            None => {}
        }
        if let Some(befehl) = klang_tafel
            && !audio.sende(befehl)
        {
            tafel_verloren();
        }
        let ergebnis = audio
            .tausche_ereignisplanung_nahtlos(adresse, planer, routing, auftrag.audio)
            .map(|(epoche, klingt)| {
                if let Some(tempo) = tempo {
                    tempo.zieht_nach(state, audio, klingt);
                }
                epoche
            });
        if ergebnis.is_err() && gebunden_fenster > 0 {
            // Kein Tausch: Die neue Bank bediente keinen Plan.
            let _ = audio.sende(crate::commands::AudioBefehl::ZeitlinienClips(adresse, None));
            gebunden_fenster = 0;
            ungebunden = audiofenster;
        }
        ergebnis
    } else {
        // Jede Adresse geht beim Ersetzen über den Stapel: Die neue Bank — oder das Räumen der alten — steht im
        // Ring vor der Freigabe ihrer Epoche. So kann kein Start der neuen Epoche eine fremde Bank treffen,
        // und ein Deck, das vom Arrangement zum Sequenzer wechselt, behält keine Bank.
        match audio.bereite_ereignisplanung_vor(adresse, planer, routing, auftrag.audio) {
            Err(e) => Err(e),
            Ok(epoche) => {
                let bank = match vorrat {
                    Some((fenster, instanzen, rest, grund)) if !fenster.is_empty() => {
                        let n = fenster.len();
                        // Hülle und Warp-Einstieg je Instanz gehen mit derselben Bank.
                        match crate::audio::ZeitlinienClipbank::neu(adresse, epoche, fenster)
                            .map(|b| b.mit_auftrag(auftrag.audio.nummer()))
                            .and_then(|b| b.mit_instanzen(instanzen))
                        {
                            Ok(bank) => {
                                gebunden_fenster = n;
                                ungebunden = rest;
                                clipgrund = grund;
                                Some(Box::new(bank))
                            }
                            Err(e) => {
                                clipgrund = Some(e);
                                None
                            }
                        }
                    }
                    Some((_, _, _, grund)) => {
                        clipgrund = grund;
                        None
                    }
                    None => None,
                };
                let mut befehle =
                    vec![crate::commands::AudioBefehl::ZeitlinienClips(adresse, bank)];
                befehle.extend(klang_tafel);
                befehle.extend(tempo.into_iter().flat_map(|t| t.befehle(state, false)));
                match audio.sende_alle_und_gib_plan_frei(befehle, adresse, epoche, auftrag.audio) {
                    Ok(()) => {
                        if let Some(tempo) = tempo {
                            tempo.in_den_spiegel(state);
                        }
                        Ok(epoche)
                    }
                    Err(e) => {
                        gebunden_fenster = 0;
                        ungebunden = audiofenster;
                        let _ = audio.verwirf_vorbereitete_ereignisplanung(adresse, auftrag.audio);
                        Err(e)
                    }
                }
            }
        }
    };
    let zeitlinien_epoche = aktiviert.map_err(zeitlinien_fehler)?;
    // Die Warnung steht nur, wo nicht gebunden ist: die Zahl der stummen Fenster und ihr Grund.
    if gebunden_fenster > 0 {
        info!(
            fenster = gebunden_fenster,
            epoche = zeitlinien_epoche,
            "Audioclips der Zeitlinie an Leihen gebunden"
        );
    }
    if ungebunden > 0 {
        let grund = clipgrund.unwrap_or_else(|| "kein Fenster geladen".into());
        warn!(
            fenster = ungebunden,
            "Die Zeitlinie plant Audioclips ohne gebundene PCM-Leihe — sie bleiben stumm: {grund}"
        );
    }
    let antwort = antwort(zeitlinien_epoche, None)?;
    im_kontext(&antwort);
    Ok(antwort)
}

fn routing_fuer_zeitlinie(
    uebersetzt: &UebersetzteZeitlinie,
) -> Result<crate::audio::EreignisRouting, (ErrorCode, String)> {
    let mut routing = crate::audio::EreignisRouting::neu(&uebersetzt.routen)
        .map_err(|e| (ErrorCode::BadRequest, e.to_string()))?;
    if let Some(parameter) = uebersetzt.gain_parameter {
        routing = routing
            .binde_parameter(parameter, crate::audio::AutomationsZiel::StimmeGain)
            .map_err(|e| (ErrorCode::BadRequest, e.to_string()))?;
    }
    if let Some(parameter) = uebersetzt.filter_parameter {
        routing = routing
            .binde_parameter(
                parameter,
                crate::audio::AutomationsZiel::StimmeFilter {
                    guete: dsp::Q_NEUTRAL,
                },
            )
            .map_err(|e| (ErrorCode::BadRequest, e.to_string()))?;
    }
    // Die Kanalziele an ihr Deck — je Spur eine Bindung, erkennbar am Objekthandle
    // des Decks und nicht nur am Namen.
    for &(parameter, objekt, ziel) in &uebersetzt.kanal_parameter {
        routing = routing
            .binde_parameter_an(parameter, objekt, ziel)
            .map_err(|e| (ErrorCode::BadRequest, e.to_string()))?;
    }
    // Die Spurbahnen hinter den festen Bindungen.
    let (routing, ausgelassen) = uebersetzt.automation.eintragen(routing);
    if ausgelassen > 0 {
        warn!(
            ausgelassen,
            "Zu viele Automationsziele: weitere Bahnen bleiben wirkungslos"
        );
    }
    Ok(routing)
}

/// Die Jobklasse der Zeitlinien-Aktivierung: wie die Clipwandlung `SichtbareWelle` — Rang 3, nicht interaktiv
/// (sie lässt die Live-Reserve der Deck-Blöcke in Ruhe: Der Auftrag wartet bis zu zwei Sekunden auf den
/// Planungsdienst und rechnet sonst wenig), ein Platz, sechs Wartende. Jede spätere Kalibrierung ändert diese eine
/// Zeile.
const ZEITLINIE_KLASSE: crate::ressourcen::Jobklasse = crate::ressourcen::Jobklasse::SichtbareWelle;

/// Die Arbeitsspitze einer Aktivierung — geschätzt, nicht gemessen: Inhalt der Projektdatei, geparstes Modell und
/// übersetzter Plan zusammen. Ein Projekt trägt höchstens 8 192 Clips (`MAX_CLIPS`) und ist in der Praxis Kilo- bis
/// wenige Mebibyte groß; 32 MiB (dieselbe Zahl wie bei der Clipwandlung, in derselben Klasse) sind ein Mehrfaches
/// davon. Die Datei selbst darf bis 64 MiB groß sein (`MAX_PROJECT_BYTES`) — ein solches Projekt überstiege die
/// Schätzung, und der Haushalt sähe es nicht.
const ZEITLINIE_ARBEIT_MAX_BYTES: u64 = 32 * 1024 * 1024;

/// Wie oft `aktiviere_zeitlinie` bei voller Klassenwarteschlange erneut anklopft: 1 200 Versuche im Abstand von 25 ms
/// sind 30 Sekunden — dieselbe Frist wie die Clipwandlung. Eine Zeitlinie, die nur wegen der Begrenzung nicht
/// aktiviert wird, wäre eine Regression.
const ZEITLINIE_KAPAZITAETSRETRIES: usize = 1_200;

/// Wie der Klang an einer Adresse zu dem Projekt steht, dessen Plan gleich auf ihm spielt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Klanglage {
    /// Er stammt aus diesem Projekt.
    Passt,
    /// Er stammt aus einem anderen: Die Aktivierung lädt den richtigen mit.
    Fremd,
    /// Die Engine trägt seit ihrem Start nur ihre Werkvorgabe: Die Aktivierung lädt den Klang mit.
    Leer,
    /// Noch kein Projektklang, aber jemand hat hier Klänge gestellt (Pult, Agent). Sie stehen in keiner Datei: Die
    /// Aktivierung nimmt sie nicht weg und sagt, womit sie spielt.
    VonHand,
}

fn klanglage(state: &AppState, seq_deck: Option<DeckId>, projekt: &str) -> Klanglage {
    let platz = adresse(seq_deck);
    match state.geraete_folger.herkunft(platz.index()) {
        Some((name, _)) if name == projekt => Klanglage::Passt,
        Some(_) => Klanglage::Fremd,
        None if state.seq(platz).seq_klang_ist_vorgabe() => Klanglage::Leer,
        None => Klanglage::VonHand,
    }
}

const KLANG_VON_HAND: &str = "Die Engine trägt noch keinen Klang eines Projekts; gespielt wird mit den Klängen, die an dieser Adresse stehen.";

fn nachladesatz(lage: Klanglage, projekt: &str, grund: Option<&str>) -> String {
    match (grund, lage == Klanglage::Leer) {
        (None, true) => format!(
            "Die Engine trug noch keinen Klang eines Projekts; geladen ist jetzt der von {projekt}."
        ),
        (None, false) => format!(
            "Der Klang stammte aus einem anderen Projekt; geladen ist jetzt der von {projekt}."
        ),
        (Some(grund), true) => format!(
            "Der Klang von {projekt} ließ sich nicht laden ({grund}); es klingen die Grundklänge der Engine."
        ),
        (Some(grund), false) => format!(
            "Der Klang von {projekt} ließ sich nicht laden ({grund}); es klingt der Klang des vorigen Projekts."
        ),
    }
}

/// Gescheitert plant sie ohne Klang — Start und Musterwechsel hängen nicht am
/// Klangladen —, und der Hinweis nennt den Grund.
#[allow(clippy::too_many_arguments)]
async fn nachgeladen(
    state: &Arc<AppState>,
    a: Event,
    id: u32,
    projekt: &str,
    seq_deck: Option<DeckId>,
    ab_takt: Option<f64>,
    spielen: Option<bool>,
    nahtlos: bool,
    lage: Klanglage,
) -> Event {
    if matches!(a, Event::SeqZeitlinie { aktiv: true, .. }) {
        return mit_hinweis(a, nachladesatz(lage, projekt, None));
    }
    // Überholt (eine neuere Pad- oder Musterwahl, ein Abbruch): Die neuere Wahl gilt, hier
    // wird nichts nachgeplant.
    let grund = match &a {
        Event::Error {
            code: ErrorCode::Verworfen,
            ..
        } => None,
        Event::Error { message, .. } => Some(message.clone()),
        _ => None,
    };
    let Some(grund) = grund else {
        return a;
    };
    let auftrag = reserviere_zeitlinienauftrag(state).map(|mut x| {
        x.spielen = spielen;
        x.nahtlos = nahtlos;
        x
    });
    let b = aktiviere_zeitlinie(state, id, projekt.to_string(), seq_deck, ab_takt, auftrag).await;
    mit_hinweis(b, nachladesatz(lage, projekt, Some(&grund)))
}

/// Hängt einen Satz an die Hinweise einer Zeitlinienmeldung; andere Ereignisse bleiben.
fn mit_hinweis(mut a: Event, satz: String) -> Event {
    if let Event::SeqZeitlinie { hinweise, .. } = &mut a {
        hinweise.push(satz);
    }
    a
}

/// Die lange Arbeit eines Befehls; sie läuft neben der Empfangsschleife und endet mit der Antwort.
type Arbeit = std::pin::Pin<Box<dyn Future<Output = Event> + Send>>;

/// Der Empfang von `seqZeitlinieAktivieren`. Hier steht, was in der Reihenfolge der Leitung gelten muss: Wahl,
/// Auftragsnummer, Klangabsicht, und wer noch auf eine Taktgrenze wartet. `Err` ist die sofortige Absage, in einer
/// `Box` (`clippy::result_large_err`).
fn nimm_aktivierung(
    state: &Arc<AppState>,
    session_id: u32,
    befehl: Command,
) -> Result<Arbeit, Box<Event>> {
    let Command::SeqZeitlinieAktivieren {
        id,
        projekt,
        seq_deck,
        ab_takt,
        klang_laden,
        spielen,
        nahtlos,
        folgen,
        muster,
        kette,
        schwung,
        stueck,
        wechsel_takte,
    } = befehl
    else {
        return Err(Box::new(fehler(
            0,
            ErrorCode::BadRequest,
            "Das ist kein Auftrag für eine Zeitlinie".into(),
        )));
    };
    let takte = match wechsel_takte.unwrap_or(0) {
        n @ (0 | 1 | 2 | 4 | 8 | 16) => n as u8,
        n => {
            return Err(Box::new(fehler(
                id,
                ErrorCode::BadRequest,
                format!("wechselTakte ist 0, 1, 2, 4, 8 oder 16, nicht {n}"),
            )));
        }
    };
    let platz = adresse(seq_deck).index();
    let wahl = spielwahl::Spielwahl::neu(muster, kette);
    // Stammt der geladene Klang aus einem anderen Projekt, oder trägt die Engine seit ihrem Start noch gar keinen, lädt
    // die Aktivierung ihn mit, statt auf fremdem Klang zu planen. Scheitert das, plant sie trotzdem und sagt es.
    let lage = if klang_laden {
        Klanglage::Passt
    } else {
        klanglage(state, seq_deck, &projekt)
    };
    let nachladen = matches!(lage, Klanglage::Fremd | Klanglage::Leer);
    let klang_laden = klang_laden || nachladen;
    if klang_laden && stueck.is_some() {
        let grund = stueck_vorschau::ERST_KLANG.to_string();
        return Err(Box::new(fehler(id, ErrorCode::BadRequest, grund)));
    }
    let mut auftrag = reserviere_zeitlinienauftrag(state).map(|mut a| {
        a.spielen = spielen;
        // Das Klangladen ersetzt den Plan; nahtlos gilt nur ohne es.
        a.nahtlos = nahtlos && !klang_laden;
        a
    });
    // Die Wahl gilt ab dem Empfang, nicht ab der Rechnung: Wer acht Muster schnell durchklickt, hört das letzte, gleich in
    // welcher Reihenfolge die Aufträge rechnen — jede Übersetzung liest die jüngste.
    //
    // Auf der Eins wartet nur, wer nahtlos tauscht und ein klingendes Muster desselben Projekts vor sich hat; sonst
    // wirkt der Auftrag wie ohne `wechselTakte`.
    let mut wartet = None;
    if let Ok(a) = &mut auftrag
        && takte > 0
        && a.nahtlos
        && spielen != Some(false)
        && let Some(klingt) = geraete_folger::klingende_wahl(state, platz)
        && klingt.0 == projekt
    {
        let nummer = a.audio.nummer();
        a.einsatz = Einsatz::Taktgrenze { takte };
        state
            .geraete_folger
            .stelle_an(platz, nummer, &projekt, wahl.clone(), klingt);
        wartet = Some(nummer);
    } else {
        state
            .geraete_folger
            .merke_wahl(platz, &projekt, wahl.clone());
    }
    // Wer bis eben wartete, fällt schon jetzt.
    if let Ok(a) = &auftrag
        && let Some(audio) = state.audio().as_ref()
    {
        audio.verwirf_wartende_ereignisplanung(ereignisadresse(seq_deck), a.audio);
    }
    let klangabsicht = klang_laden.then(|| seq_klangladen::reserviere(state, adresse(seq_deck)));
    // Der Folger wacht ab der ersten Bindung: Gerätewerte nach Taten, `folgen`.
    state.geraete_folger.starte(state);
    let zustand = Arc::clone(state);
    Ok(Box::pin(async move {
        let name = projekt.clone();
        let a = match klangabsicht {
            Some(absicht) => {
                seq_klangladen::aktivieren(
                    &zustand, id, projekt, seq_deck, ab_takt, auftrag, absicht,
                )
                .await
            }
            None => {
                let vorschau = Planvorschau::neu(schwung, stueck);
                aktiviere_zeitlinie_mit(&zustand, id, projekt, seq_deck, ab_takt, auftrag, vorschau)
                    .await
            }
        };
        let a = match lage {
            Klanglage::Passt => a,
            Klanglage::VonHand => mit_hinweis(a, KLANG_VON_HAND.to_string()),
            Klanglage::Fremd | Klanglage::Leer => {
                nachgeladen(
                    &zustand, a, id, &name, seq_deck, ab_takt, spielen, nahtlos, lage,
                )
                .await
            }
        };
        if matches!(a, Event::SeqZeitlinie { aktiv: true, .. }) {
            zustand
                .geraete_folger
                .setze_folgen(platz, folgen.then(|| name.clone()));
        } else if let Some(nummer) = wartet {
            // Abgesagt: Der klingende Plan bleibt bei seiner Wahl, und hier wartet niemand mehr.
            zustand.geraete_folger.wartet_nicht(platz, nummer, false);
            zustand.niemand_wartet_mehr(platz);
        } else if let Some(wahl) = &wahl {
            // Eine abgesagte Wahl hält nichts fest, solange keine neuere gilt.
            zustand.geraete_folger.vergiss_wahl(platz, &name, wahl);
        }
        zustand.melde_seq_zeitlinie(a, session_id, Some(name))
    }))
}

/// Ein Auftrag steht beim Planungsdienst und wartet: Was ab seiner Grenze gilt, liegt bereit, und ein Begleiter hört auf
/// sie. Zurück kommt die Antwort auf den Auftrag.
fn trage_wartenden_ein(
    state: &Arc<AppState>,
    platz: usize,
    mut ereignis: Event,
    stelle: Wartestelle,
) -> Event {
    let Wartestelle {
        kennung,
        rest_takte,
        ende,
        quelle,
    } = stelle;
    let danach = geraete_folger::Danach {
        ereignis: ereignis.clone(),
        quelle,
    };
    let schon_gehoert = state.geraete_folger.merke_danach(platz, kennung, danach);
    if let Some(ende) = ende {
        let state = Arc::downgrade(state);
        tokio::spawn(geraete_folger::begleite_wartenden(
            state, platz, kennung, ende,
        ));
    }
    let Event::SeqZeitlinie {
        adresse,
        stream_epoche,
        zeitlinien_epoche: Some(epoche),
        revision,
        wartet,
        rest_takte: rest,
        ..
    } = &mut ereignis
    else {
        return ereignis;
    };
    match schon_gehoert {
        Some(danach) => {
            let tempo = plantempo::Plantempo::von(
                &danach.quelle,
                state.seq_kontext.gespielt(*adresse).as_deref(),
                DeckId::neu(*adresse),
            );
            state.seq_kontext.plan(
                *adresse,
                *stream_epoche,
                *epoche,
                revision.clone(),
                danach.quelle,
            );
            if let (Some(tempo), Some(audio)) = (tempo, state.audio().as_ref()) {
                tempo.zieht_nach(state, audio, true);
            }
        }
        None => {
            *wartet = true;
            *rest = rest_takte;
        }
    }
    ereignis
}

/// Der Befehl `seqZeitlinieAktivieren`.
///
/// Lesen, Migrieren, Übersetzen und Vorfüllen laufen in einem Blocking-Worker: Das Vorfüllen wartet auf drei fertige
/// Planpakete des Planungsthreads, und ein tokio-Worker darf darauf nicht stehen.
///
/// Der Worker ist ein Auftrag des Haushalts: Klasse [`ZEITLINIE_KLASSE`], eine CPU-Einheit, eine I/O-Einheit
/// (die Projektdatei), [`ZEITLINIE_ARBEIT_MAX_BYTES`] Spitze, der Abbruch über den Schein ([`schalte_zeitlinie`]
/// fragt ihn zwischen den Schritten).
async fn aktiviere_zeitlinie(
    state: &Arc<AppState>,
    id: u32,
    projekt: String,
    deck: Option<DeckId>,
    ab_takt: Option<f64>,
    auftrag: Result<ZeitlinienAuftrag, (ErrorCode, String)>,
) -> Event {
    aktiviere_zeitlinie_mit(state, id, projekt, deck, ab_takt, auftrag, None).await
}

/// [`aktiviere_zeitlinie`] mit etwas, das nur in diesem Plan steht: ein Schwung, ein gebautes Stück.
async fn aktiviere_zeitlinie_mit(
    state: &Arc<AppState>,
    id: u32,
    projekt: String,
    deck: Option<DeckId>,
    ab_takt: Option<f64>,
    auftrag: Result<ZeitlinienAuftrag, (ErrorCode, String)>,
    vorschau: Option<Arc<Planvorschau>>,
) -> Event {
    let auftrag = match auftrag {
        Ok(value) => value,
        Err((code, message)) => return fehler(id, code, message),
    };
    klangbank::es_geht_los(adresse(deck).index());
    let ziel = Zeitlinienziel {
        adresse: ereignisadresse(deck),
        deck,
        ab_takt,
    };
    let mut stand = Schaltstand::Ungelesen;
    let ergebnis = loop {
        match schaltauftrag(state, &projekt, ziel, auftrag, stand, vorschau.clone()).await {
            Ok(Ok(Schaltschritt::Geschaltet(antwort))) => break Ok(Ok(antwort)),
            Ok(Ok(Schaltschritt::BrauchtKoepfe(gelesen, bedarf))) => {
                let koepfe = super::projekte::koepfe_holen(state, bedarf).await;
                stand = Schaltstand::Gelesen(gelesen, koepfe);
            }
            // Die Audioclips: Je Fenster der Arrangementzeitlinie — global oder eines Decks, auch beim nahtlosen
            // Tausch. Eigene Brokeraufträge, nie innerhalb des Workers: Ein Haushalt mit einem CPU-Platz bliebe sonst
            // stehen.
            Ok(Ok(Schaltschritt::BrauchtFenster(uebersetzt, geplant))) => {
                let revision = uebersetzt.revision.clone().unwrap_or_default();
                let vorrat =
                    super::zeitlinienclips::hole(state, revision, auftrag.rate, geplant).await;
                stand = Schaltstand::Uebersetzt(uebersetzt, Box::new(vorrat));
            }
            Ok(Err(fachlich)) => break Ok(Err(fachlich)),
            Err(e) => break Err(e),
        }
    };
    match ergebnis {
        Ok(Ok(antwort)) => {
            let ereignis = Event::SeqZeitlinie {
                id,
                transport_revision: 0,
                session_id: None,
                projekt: None,
                revision: antwort.revision,
                muster: antwort.muster,
                stream_epoche: antwort.stream_epoche,
                zeitlinien_epoche: Some(antwort.zeitlinien_epoche),
                aktiv: true,
                spielend: antwort.spielend,
                adresse: ziel.adresse,
                quelle: antwort.quelle,
                spuren: antwort.spuren,
                ereignisse: antwort.ereignisse,
                stand: antwort.stand,
                folgen: false,
                hinweise: Vec::new(),
                wartend: None,
                wartet: false,
                rest_takte: None,
            };
            match antwort.wartestelle {
                Some(stelle) => trage_wartenden_ein(state, adresse(deck).index(), ereignis, stelle),
                None => ereignis,
            }
        }
        Ok(Err((code, grund))) => fehler(id, code, grund),
        Err(e) => fehler(
            id,
            if ist_broker_kapazitaet(&e) {
                ErrorCode::Ueberlastet
            } else {
                ErrorCode::LadeFehler
            },
            format!("Die Zeitlinien-Übersetzung ist gefallen: {e}"),
        ),
    }
}

/// Ein Auftrag der Aktivierung im Haushalt ([`schalte_zeitlinie`]). Geht er wegen der Klassengrenze nicht an, bleibt sein
/// Stand für den nächsten Versuch liegen.
async fn schaltauftrag(
    state: &Arc<AppState>,
    projekt: &str,
    ziel: Zeitlinienziel,
    auftrag: ZeitlinienAuftrag,
    stand: Schaltstand,
    vorschau: Option<Arc<Planvorschau>>,
) -> Result<Result<Schaltschritt, (ErrorCode, String)>, crate::ressourcen::broker::Brokerfehler> {
    let ablage = Arc::new(std::sync::Mutex::new(stand));
    let mut versuch = 0;
    loop {
        let zustand = Arc::clone(state);
        let name = projekt.to_string();
        let ablage = Arc::clone(&ablage);
        let vorschau = vorschau.clone();
        let arbeit = state
            .ressourcen()
            .ausfuehren(
                crate::ressourcen::Bedarf {
                    klasse: ZEITLINIE_KLASSE,
                    cpu_einheiten: 1,
                    io_einheiten: 1,
                    bytes_spitze: ZEITLINIE_ARBEIT_MAX_BYTES,
                    bytes_ergebnis_max: 0,
                    ergebnis: None,
                    absicht: None,
                },
                move |schein| -> Result<Result<Schaltschritt, (ErrorCode, String)>, String> {
                    let stand = std::mem::replace(
                        &mut *ablage.lock().unwrap_or_else(|e| e.into_inner()),
                        Schaltstand::Ungelesen,
                    );
                    Ok(schalte_zeitlinie(
                        &zustand,
                        ziel,
                        &name,
                        &|| schein.soll_abbrechen(),
                        auftrag,
                        stand,
                        vorschau.as_deref(),
                    ))
                },
            )
            .await;
        match arbeit {
            Err(e) if ist_broker_kapazitaet(&e) && versuch < ZEITLINIE_KAPAZITAETSRETRIES => {
                versuch += 1;
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            anderes => return anderes,
        }
    }
}

/// Die Jobklasse der Clipwandlung: `SichtbareWelle` — Rang 3, nicht interaktiv (sie lässt die
/// Live-Reserve der Deck-Blöcke in Ruhe), ein Platz, sechs Wartende. Der Name passt nur halb —
/// gemeint sind Rang und Nichtinteraktivität; jede spätere Kalibrierung ändert diese eine Zeile.
#[cfg(test)]
const CLIP_WANDLUNG_KLASSE: crate::ressourcen::Jobklasse =
    crate::ressourcen::Jobklasse::SichtbareWelle;

/// Die Arbeitsspitze einer Clipwandlung — aus dem Code hergeleitet, nicht gemessen: `mono` (die
/// Mischung vor der Wandlung, höchstens 12 MiB bei einer Mono-Quelle) plus die Ausgabe
/// (`clip_fuer_geraet` gibt über `SEQUENZER_CLIP_PCM_BYTES_MAX` = 12 MiB `None`, also höchstens
/// 12 MiB) = 24 MiB; dazu der Kern (`kern_fuer(Stufe::Offline)`, einmal gebaut und geteilt, rund
/// 4 MiB). Der Rest bis 32 MiB ist Reserve. Das Original liegt schon im Speicher und zählt nicht.
#[cfg(test)]
const CLIP_WANDLUNG_ARBEIT_MAX_BYTES: u64 = 32 * 1024 * 1024;

/// Messhaken der Proben (nur Testbau): wie viele Clipwandlungen laufen zugleich.
///
/// Gezählt wird nur, was [`MESSRATE`] als Quellrate trägt: Die übrigen Tests laden ihre Clips mit
/// 44,1 oder 48 kHz und gehen an der Zählung — und an der künstlichen Dauer — vorbei. Der Haken ist
/// global, die Tests laufen parallel; nur so bleibt jeder für sich messbar.
#[cfg(test)]
pub(crate) mod clipwandlung_messung {
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::time::Duration;

    /// Die Quellrate, die der Haken zählt. Kein anderer Test benutzt sie.
    pub(crate) const MESSRATE: u32 = 22_050;
    static JETZT: AtomicUsize = AtomicUsize::new(0);
    static HOECHST: AtomicUsize = AtomicUsize::new(0);
    static GESAMT: AtomicUsize = AtomicUsize::new(0);
    static DAUER_MS: AtomicU64 = AtomicU64::new(0);

    /// Setzt die Zähler zurück und legt fest, wie lange jede gezählte Wandlung künstlich dauert — so
    /// lange, dass sich ihre Läufe überlappen, wenn nichts sie bremst.
    pub(crate) fn zuruecksetzen(dauer_ms: u64) {
        JETZT.store(0, Ordering::SeqCst);
        HOECHST.store(0, Ordering::SeqCst);
        GESAMT.store(0, Ordering::SeqCst);
        DAUER_MS.store(dauer_ms, Ordering::SeqCst);
    }

    /// Die größte Zahl gleichzeitig laufender Wandlungen seit `zuruecksetzen`.
    pub(crate) fn hoechst() -> usize {
        HOECHST.load(Ordering::SeqCst)
    }

    pub(crate) fn gesamt() -> usize {
        GESAMT.load(Ordering::SeqCst)
    }

    pub(crate) struct Betreten(bool);

    pub(crate) fn betreten(quellrate: u32) -> Betreten {
        if quellrate != MESSRATE {
            return Betreten(false);
        }
        GESAMT.fetch_add(1, Ordering::SeqCst);
        let jetzt = JETZT.fetch_add(1, Ordering::SeqCst) + 1;
        HOECHST.fetch_max(jetzt, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(DAUER_MS.load(Ordering::SeqCst)));
        Betreten(true)
    }

    impl Drop for Betreten {
        fn drop(&mut self) {
            if self.0 {
                JETZT.fetch_sub(1, Ordering::SeqCst);
            }
        }
    }
}

/// Messhaken der Proben (nur Testbau): wie viele Zeitlinien-Aktivierungen laufen zugleich.
///
/// Gezählt wird nur ein Projekt, dessen Name mit [`PRAEFIX`] beginnt: Die übrigen Tests schalten ihre Zeitlinien
/// ohne Zählung und ohne die künstliche Dauer. Der Haken ist global, die Tests laufen parallel; nur so bleibt jeder
/// für sich messbar.
#[cfg(test)]
pub(crate) mod zeitlinienmessung {
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::time::Duration;

    /// Der Anfang des Projektnamens, den der Haken zählt. Kein anderer Test benutzt ihn.
    pub(crate) const PRAEFIX: &str = "zeitlinien-messung-";
    static JETZT: AtomicUsize = AtomicUsize::new(0);
    static HOECHST: AtomicUsize = AtomicUsize::new(0);
    static GESAMT: AtomicUsize = AtomicUsize::new(0);
    static DAUER_MS: AtomicU64 = AtomicU64::new(0);

    /// Setzt die Zähler zurück und legt fest, wie lange jede gezählte Aktivierung künstlich dauert — so lange,
    /// dass sich ihre Läufe überlappen, wenn nichts sie bremst.
    pub(crate) fn zuruecksetzen(dauer_ms: u64) {
        JETZT.store(0, Ordering::SeqCst);
        HOECHST.store(0, Ordering::SeqCst);
        GESAMT.store(0, Ordering::SeqCst);
        DAUER_MS.store(dauer_ms, Ordering::SeqCst);
    }

    /// Die größte Zahl gleichzeitig laufender Aktivierungen seit `zuruecksetzen`.
    pub(crate) fn hoechst() -> usize {
        HOECHST.load(Ordering::SeqCst)
    }

    pub(crate) fn gesamt() -> usize {
        GESAMT.load(Ordering::SeqCst)
    }

    pub(crate) struct Betreten(bool);

    pub(crate) fn betreten(name: &str) -> Betreten {
        if !name.starts_with(PRAEFIX) {
            return Betreten(false);
        }
        GESAMT.fetch_add(1, Ordering::SeqCst);
        let jetzt = JETZT.fetch_add(1, Ordering::SeqCst) + 1;
        HOECHST.fetch_max(jetzt, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(DAUER_MS.load(Ordering::SeqCst)));
        Betreten(true)
    }

    impl Drop for Betreten {
        fn drop(&mut self) {
            if self.0 {
                JETZT.fetch_sub(1, Ordering::SeqCst);
            }
        }
    }
}

/// Legt einen Audio-Clip auf eine Sequenzer-Stimme.
///
/// Derselbe Decoder, dieselben erlaubten Endungen wie beim Deck — ein Clip
/// ist nichts anderes als ein sehr kurzer Track. Ohne Wellenform und
/// ohne Analyse: Ein Sample hat kein Beatgrid, das man bräuchte, und die
/// Tonart einer Kick ist keine Auskunft.
async fn lade_clip(
    state: &Arc<AppState>,
    id: u32,
    adresse: Seqadresse,
    ziel: crate::audio::Stimme,
    pfad: Option<String>,
    generation: u64,
) -> Event {
    if !state.hat_audio() {
        return fehler(
            id,
            ErrorCode::KeinAudio,
            state
                .audio_fehler
                .clone()
                .unwrap_or_else(|| "Audio-Ausgabe läuft nicht".to_string()),
        );
    }

    let Some(pfad) = pfad else {
        return state.in_audio_spiegel_folge(|| {
            if state.seq(adresse).seq_clip_generation(ziel) != generation {
                return fehler(
                    id,
                    ErrorCode::Ueberlastet,
                    "Clipwahl wurde durch eine neuere Absicht ersetzt".to_string(),
                );
            }
            let griff = state.audio();
            let Some(audio) = griff.as_ref() else {
                return fehler(
                    id,
                    ErrorCode::KeinAudio,
                    "Audio-Ausgabe läuft nicht".to_string(),
                );
            };
            if audio.sende(SeqBefehl::Clip(ziel, None).an(adresse)) {
                state.seq(adresse).setze_seq_clip(ziel, None);
                return Event::Ok { id };
            }
            fehler(
                id,
                ErrorCode::Ueberlastet,
                "Befehlspuffer voll, Clip nicht abgenommen".to_string(),
            )
        });
    };
    match bereite_original_clip_vor(state, id, adresse, ziel, pfad, generation).await {
        Ok(vorbereitet) => {
            slices::uebernehme_clip(state, id, adresse, ziel, vorbereitet, generation)
        }
        Err(e) => e.ereignis(),
    }
}

async fn bereite_original_clip_vor(
    state: &Arc<AppState>,
    id: u32,
    adresse: Seqadresse,
    ziel: crate::audio::Stimme,
    pfad: String,
    auftrag: impl Into<slices::Clipauftrag>,
) -> Result<slices::VorbereiteterSlice, slices::VorbereitungsFehler> {
    let auftrag: slices::Clipauftrag = auftrag.into();
    let generation = auftrag.generation();
    let pfad = PathBuf::from(pfad);
    if !endung_erlaubt(&pfad) {
        return Err(slices::vorbereitungsfehler(
            id,
            ErrorCode::BadRequest,
            format!(
                "Dateiendung nicht unterstützt. Erlaubt sind: {}",
                ERLAUBTE_ENDUNGEN.join(", ")
            ),
        ));
    }
    // Und erst danach: Darf dieser Pfad ueberhaupt gelesen werden?
    // Die Reihenfolge ist Absicht - die Endungsmeldung nennt keine Datei und
    // verraet nichts, die Pfadmeldung darf nichts verraten.
    let pfad = match pfad_erlaubt(&pfad, state) {
        Ok(p) => p,
        Err(grund) => {
            return Err(slices::vorbereitungsfehler(
                id,
                ErrorCode::BadRequest,
                grund,
            ));
        }
    };

    let name = pfad
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "unbenannt".to_string());

    let abbruch_state = Arc::clone(state);
    // Mit der Lease, bis der Clip im Speicher liegt. Die Lease hängt an `quelle` und fällt mit
    // ihr, am Ende dieser Funktion: nach dem Laden, nach der Kontrolle und nach dem Befehl an den
    // Callback.
    let quelle = match super::deck_stream::quelle_gehalten_anfordern(
        state,
        pfad.clone(),
        crate::ressourcen::Jobklasse::HoerbaresVorladen,
        Some(auftrag.absicht(adresse, ziel, 1)),
        move || abbruch_state.seq(adresse).seq_clip_generation(ziel) != generation,
    )
    .await
    {
        Ok((quelle, anker)) => quelle.mit_anker(anker),
        Err(e) => {
            return Err(
                slices::vorbereitungsfehler(id, ErrorCode::LadeFehler, e.to_string())
                    .aus_dem_broker(&e),
            );
        }
    };

    let info = quelle.info();
    if let Some(satz) = slices::zu_lang(info.frames.unwrap_or(0), info.kanaele, info.abtastrate) {
        return Err(slices::vorbereitungsfehler(id, ErrorCode::BadRequest, satz));
    }

    let Some(rate) = state.audio().as_ref().map(|a| a.abtastrate) else {
        return Err(slices::vorbereitungsfehler(
            id,
            ErrorCode::KeinAudio,
            "Audio-Ausgabe läuft nicht".into(),
        ));
    };
    let clip_schluessel = super::sampler_broker::source_key(quelle.schluessel().clone(), 0, rate);
    let fassung = quelle.fassung().clone();
    let kanonisch = quelle.pfad().to_path_buf();
    let Some(leseanker) = quelle.anker().cloned() else {
        return Err(slices::vorbereitungsfehler(
            id,
            ErrorCode::LadeFehler,
            "Clipquelle hat keinen gehaltenen Dateigriff".into(),
        ));
    };
    let original_max = crate::decode::SEQUENZER_CLIP_PCM_BYTES_MAX as u64;
    // 64 MiB Decoderreserve, einschließlich Original-PCM; der Bau der Quelle benötigt weniger.
    let anfrage = super::sampler_broker::quelle(
        state.ressourcen(),
        crate::ressourcen::Jobklasse::HoerbaresVorladen,
        clip_schluessel,
        Some(auftrag.absicht(adresse, ziel, 2)),
        rate,
        super::sampler_broker::Quellreserve {
            original_pcm_max: original_max,
            decoder_arbeit_max: 64 * 1024 * 1024 - original_max,
        },
        move |schein| {
            if schein.soll_abbrechen() {
                return Err("Clipwahl wurde ersetzt".to_string());
            }
            #[cfg(test)]
            crate::ressourcen::haltepunkt::an_der_datei(&kanonisch);
            let griff = crate::ressourcen::quellanker::GriffQuelle::neu(
                Arc::clone(&leseanker),
                fassung.laenge,
            );
            let puffer = crate::decode::lade_begrenzt_aus(
                &kanonisch,
                Box::new(griff),
                crate::decode::SEQUENZER_CLIP_PCM_BYTES_MAX,
            )
            .map_err(|e| e.to_string())?;
            let danach = leseanker.fassung().map_err(|e| e.to_string())?;
            if danach != fassung {
                return Err("Clipdatei wurde waehrend des Ladens geaendert".to_string());
            }
            Ok(puffer)
        },
    );
    let leihe = super::sampler_broker::warte_mit_abbruch(
        async { Ok::<_, String>(anfrage.await) },
        &|| state.seq(adresse).seq_clip_generation(ziel) != generation,
        "Clipwahl wurde durch eine neuere Absicht ersetzt",
    )
    .await
    .map_err(|e| slices::vorbereitungsfehler(id, ErrorCode::Ueberlastet, e))?
    .map_err(|e| {
        slices::vorbereitungsfehler(
            id,
            if ist_broker_kapazitaet(&e) {
                ErrorCode::Ueberlastet
            } else {
                ErrorCode::LadeFehler
            },
            e.to_string(),
        )
        .aus_dem_broker(&e)
    })?;
    if state.seq(adresse).seq_clip_generation(ziel) != generation {
        return Err(slices::vorbereitungsfehler(
            id,
            ErrorCode::Ueberlastet,
            "Clipwahl wurde durch eine neuere Absicht ersetzt".into(),
        ));
    }
    let track = crate::decode::TrackPuffer::aus_sampler_leihe(leihe.clone());
    Ok(slices::VorbereiteterSlice::original(
        name,
        pfad,
        Arc::clone(&track),
        track,
        leihe,
    ))
}

/// Traegt Encoder-Trim und Dekodierhinweis der Streamquelle ins `TrackInfo`.
///
/// Eine eigene Funktion, damit dieser Weg pruefbar ist, ohne eine beschaedigte
/// Datei zu brauchen. Getestet wird deshalb die Abbildung selbst — in beide
/// Richtungen, mit und ohne Hinweis.
fn dekodierfelder(nachweis: &Quellennachweis) -> (u32, u32, Option<String>) {
    (
        nachweis.enc_delay,
        nachweis.enc_padding,
        nachweis.hinweis.clone(),
    )
}

async fn lade_track(
    state: &Arc<AppState>,
    id: u32,
    deck: DeckId,
    pfad: String,
    generation: u64,
) -> Event {
    lade_track_intern(state, id, deck, pfad, generation, None, None).await
}

struct Uebergabeladung {
    request: super::seq_transfer::TransferRequest,
    frames: u64,
    rate: u32,
    abort: Arc<std::sync::atomic::AtomicBool>,
    /// Das Raster aus dem Projekt; `None` überlässt das Tempo der Analyse.
    tempo: Option<super::decktempo::DeckTempo>,
}

/// Lädt eine Übergabedatei des Transfers.
#[allow(clippy::too_many_arguments)] // Ein Auftrag, dessen Teile zusammen geprüft werden.
pub(in crate::server) async fn lade_transfer(
    state: &Arc<AppState>,
    request: super::seq_transfer::TransferRequest,
    generation: u64,
    path: PathBuf,
    frames: u64,
    rate: u32,
    abort: Arc<std::sync::atomic::AtomicBool>,
    tempo: Option<super::decktempo::DeckTempo>,
    expected: Option<(super::deckplan::TargetSnapshot, super::deckplan::SourceSeal)>,
) -> Event {
    let deck = request.ziel.deck;
    lade_track_intern(
        state,
        0,
        deck,
        path.to_string_lossy().into_owned(),
        generation,
        Some(Uebergabeladung {
            request,
            frames,
            rate,
            abort,
            tempo,
        }),
        expected,
    )
    .await
}

/// Schmale Einzeltransfer-Schnittstelle für den Deckplan.
pub(super) async fn transfer_single(
    state: &Arc<AppState>,
    id: u32,
    deck: DeckId,
    path: String,
    expected: &super::deckplan::TargetSnapshot,
    source: Option<&super::deckplan::SourceSeal>,
    replace: bool,
) -> Event {
    let Some(source) = source else {
        return fehler(id, ErrorCode::Verworfen, "Dateirevision fehlt".into());
    };
    if super::deckplan::source_seal(state, &path).as_ref() != Ok(source) {
        return fehler(
            id,
            ErrorCode::Verworfen,
            "Quelle seit Planung verändert".into(),
        );
    }
    let (generation, reserved) = {
        let _sequence = state.audio_spiegel_sperre();
        let handle = state.audio();
        let Some(audio) = handle.as_ref() else {
            return fehler(id, ErrorCode::KeinAudio, "Audio fehlt".into());
        };
        let _occupation = state.deck_belegung(deck);
        let current = super::deckplan::snapshot(state, audio, deck);
        if let Err(grund) = super::deckplan::freigabe_pruefen(&current, expected, replace) {
            return fehler(id, ErrorCode::Verworfen, grund.into());
        }
        let generation = state.neue_deck_generation(deck);
        let mut reserved = current;
        reserved.generation = generation;
        (generation, reserved)
    };
    lade_track_intern(
        state,
        id,
        deck,
        path,
        generation,
        None,
        Some((reserved, source.clone())),
    )
    .await
}

async fn lade_track_intern(
    state: &Arc<AppState>,
    id: u32,
    deck: DeckId,
    pfad: String,
    generation: u64,
    transfer: Option<Uebergabeladung>,
    expected: Option<(super::deckplan::TargetSnapshot, super::deckplan::SourceSeal)>,
) -> Event {
    if !state.hat_audio() {
        return fehler(
            id,
            ErrorCode::KeinAudio,
            state
                .audio_fehler
                .clone()
                .unwrap_or_else(|| "Audio-Ausgabe läuft nicht".to_string()),
        );
    }

    let pfad = PathBuf::from(pfad);
    if !endung_erlaubt(&pfad) {
        return fehler(
            id,
            ErrorCode::BadRequest,
            format!(
                "Dateiendung nicht unterstützt. Erlaubt sind: {}",
                ERLAUBTE_ENDUNGEN.join(", ")
            ),
        );
    }
    let pfad = match pfad_erlaubt(&pfad, state) {
        Ok(p) => p,
        Err(grund) => return fehler(id, ErrorCode::BadRequest, grund),
    };
    let name = pfad
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "unbenannt".to_string());
    let bibliothekspfad = crate::bibliothek::vereinheitliche(&pfad);
    let beginn = Instant::now();

    // Weder hier noch im Callback entsteht ein Vollpuffer der Datei.
    let quelle =
        match super::deck_stream::quelle_anfordern(state, deck, generation, pfad.clone()).await {
            Ok(quelle) => quelle,
            Err(e) => return lade_brokerfehler(id, e),
        };
    let quelleninfo = quelle.info();
    let frames = match quelleninfo.frames {
        Some(frames) if frames > 0 => frames,
        _ => {
            return fehler(
                id,
                ErrorCode::LadeFehler,
                "Die Audiospur enthält keine spielbaren Frames".to_string(),
            );
        }
    };
    let vorbereitet =
        match super::deck_stream::vorbereiten(state, deck, generation, quelle.clone()).await {
            Ok(vorbereitet) => vorbereitet,
            Err(_grund) if state.deck_generation(deck) != generation => {
                return fehler(
                    id,
                    ErrorCode::Verworfen,
                    "Ladevorgang verworfen: Für dieses Deck gilt inzwischen ein neuerer Befehl."
                        .to_string(),
                );
            }
            Err(grund) => return fehler(id, ErrorCode::LadeFehler, grund),
        };

    // Tempo/Beatgrid bleiben Bestandteil des Ladevertrags, damit Sync und Beatloop auf
    // jedem Deck direkt nach `trackLoaded` benutzbar sind.
    let (analyse, analyse_fenster_s) = match super::deck_stream::analyse_mit_kapazitaetsretry(
        state,
        deck,
        generation,
        quelle.clone(),
    )
    .await
    {
        // Die Fensterlaenge kommt aus derselben Rechnung, die den Decode begrenzt hat -
        // und ist `None`, sobald die Analyse die ganze Datei gesehen hat.
        Ok(ergebnis) => (*ergebnis.leihe, ergebnis.fenster_s),
        Err(e) if state.deck_generation(deck) != generation => {
            return lade_brokerfehler(id, e);
        }
        Err(e) => {
            warn!(deck = ?deck, fehler = %e, "Begrenzte Tempo-Analyse fehlgeschlagen, Track läuft ohne Raster");
            // Ohne Analyse gibt es auch kein Fenster zu melden: Der Satz am
            // Deck erklaert ein Teilergebnis, kein fehlendes.
            (None, None)
        }
    };

    let camelot = analyse
        .as_ref()
        .and_then(|a| a.tonart.as_ref())
        .map(|t| t.camelot());
    let geaendert = state.mit_bibliothek(|b| {
        crate::bibliothek::merke_analyse(
            b,
            &bibliothekspfad,
            analyse
                .as_ref()
                .filter(|a| a.tempo_belegt())
                .map(|a| a.grid.bpm()),
            camelot.as_deref(),
            gitter_fuer_bibliothek(analyse.as_ref()),
        )
    });
    if geaendert && let Some(e) = speichere_bibliothek_budgetiert(state).await {
        warn!(fehler = %e, "Bibliothek nicht gespeichert");
    }

    // Eine Übergabe kennt ihr Tempo: Es kommt aus dem Projekt und schlägt jede Schätzung am Klang.
    let projekttempo = transfer.as_ref().and_then(|t| t.tempo);
    let neues_grid = projekttempo
        .map(super::decktempo::DeckTempo::raster)
        .or_else(|| {
            analyse
                .as_ref()
                .filter(|a| a.tempo_belegt())
                .and_then(|a| Some((a.grid.downbeat_s()?, a.grid.interval_s)))
        });

    // Kurze Quellen erhalten ihre Uebersicht noch im Ladeauftrag. Bei langen
    // Quellen folgt sie nach dem hoerbaren Laden unter der niedrigeren
    // SichtbareWelle-Klasse; so blockiert eine achtstuendige Datei nicht den
    // ersten Ton.
    let wf_beginn = Instant::now();
    let wellenform = if frames <= crate::ressourcen::wellenfenster::PCM_FENSTER_FRAMES_MAX {
        match super::deck_stream::wellenform_anfordern(state, deck, generation, &quelle).await {
            Ok(welle) => Some(welle),
            Err(e) if state.deck_generation(deck) != generation => {
                return lade_brokerfehler(id, e);
            }
            Err(e) => {
                warn!(deck = ?deck, fehler = %e, "Deck-Wellenform wird nicht angezeigt");
                None
            }
        }
    } else {
        None
    };

    // Der Dateibeleg einer Deckplanzeile wird vor der Steuerfolge gerechnet:
    // `pfad_erlaubt` sammelt und kanonisiert alle Wurzeln und Bibliotheksordner —
    // Millisekunden, in denen sonst jeder Pultbefehl jeder Verbindung stuende. Unter
    // den Sperren wird nur noch verglichen.
    let beleg_jetzt = expected
        .as_ref()
        .map(|(_, source)| super::deckplan::source_seal(state, &source.path));

    // Trackbefehl, optionale Pitch-Uebernahme und Spiegel bilden gegenueber Sync und
    // einem Geraetewechsel eine einzige Folge. Erst nach einem erfolgreichen Ring-Push
    // wird irgendein sichtbarer Deckzustand ersetzt.
    let _audio_spiegel_folge = state.audio_spiegel_sperre();
    let audio_griff = state.audio();
    let _belegung = state.deck_belegung(deck);
    if let Some(Uebergabeladung {
        request,
        frames: expected_frames,
        rate,
        abort,
        ..
    }) = &transfer
    {
        if let Err(text) = super::seq_transfer::validate_target(
            state,
            audio_griff.as_ref(),
            request,
            Some(generation),
        ) {
            return fehler(id, ErrorCode::Verworfen, text);
        }
        if frames != *expected_frames || quelleninfo.abtastrate != *rate {
            return fehler(
                id,
                ErrorCode::LadeFehler,
                "Transferdatei hat nicht die geplante Länge oder Rate".into(),
            );
        }
        if abort.load(std::sync::atomic::Ordering::Acquire) {
            return fehler(
                id,
                ErrorCode::Verworfen,
                "Transfer abgebrochen; Deck bleibt unverändert".into(),
            );
        }
    }
    let Some(audio) = audio_griff.as_ref() else {
        return fehler(
            id,
            ErrorCode::KeinAudio,
            "Audio-Ausgabe läuft nicht".to_string(),
        );
    };
    // Die Sperrfolge F -> A -> B steht oben (A und B sind gehalten; validate_target
    // bekommt A mit, statt selbst einen zweiten Lesegriff zu nehmen).
    if state.deck_generation(deck) != generation {
        return fehler(
            id,
            ErrorCode::Verworfen,
            "Ladevorgang verworfen: Für dieses Deck gilt inzwischen ein neuerer Befehl."
                .to_string(),
        );
    }

    if let Some((expected, source)) = expected
        && (super::deckplan::snapshot(state, audio, deck) != expected
            || beleg_jetzt.as_ref().map(|b| b.as_ref()) != Some(Ok(&source)))
    {
        return fehler(
            id,
            ErrorCode::Verworfen,
            "Quell- oder Deckkonflikt während der Vorbereitung; Ziel bleibt erhalten".into(),
        );
    }

    let mut pitch_nach_laden = state.sync_grundpitch(deck);
    let ziel = state.mischung().tempo_bpm;
    if ziel > 0.0 && state.folgt_tempo(deck) {
        match kopplung_mit_beatgrid(deck, neues_grid, ziel) {
            Kopplung::Faktor(faktor) => pitch_nach_laden = Some(faktor),
            Kopplung::ZuWeit(meldung) => {
                warn!(meldung = %meldung, "Tempo-Kopplung gilt für diesen Track nicht")
            }
            Kopplung::Aussen => {}
        }
    }

    let super::deck_stream::Vorbereitet {
        griff: stream_griff,
        quelle: deck_quelle,
        residente_pcm_bytes,
    } = vorbereitet;
    let mut befehle = vec![AudioBefehl::DeckStreamLade(deck, deck_quelle)];
    if let Some(Uebergabeladung {
        request, frames, ..
    }) = &transfer
    {
        if matches!(
            request.modus,
            super::seq_transfer::TransferMode::Momentaufnahme
        ) {
            befehle.push(AudioBefehl::DeckLoop(deck, 0, *frames));
            befehle.push(AudioBefehl::DeckLoopNaht(deck, false));
        }
        befehle.push(AudioBefehl::DeckQuellMarke(deck, generation));
    }
    if let Some(pitch) = pitch_nach_laden {
        befehle.push(AudioBefehl::DeckPitch(deck, pitch));
    }
    if !audio.sende_alle(befehle) {
        return fehler(
            id,
            ErrorCode::Ueberlastet,
            "Befehlspuffer voll, Track nicht übernommen".to_string(),
        );
    }
    if let Some(pitch) = pitch_nach_laden {
        state.setze_deck_pitch_ziel(deck, pitch);
    }
    state.beende_korrektur(deck);
    drop(audio_griff);

    state.loesche_hotcues(deck);
    state.setze_deck_pfad(deck, Some(bibliothekspfad.clone()));
    let gemerkt = state.mit_bibliothek(|b| crate::bibliothek::hotcues_von(b, &bibliothekspfad));
    for (i, pos) in gemerkt.into_iter().enumerate() {
        if pos.is_some() {
            state.setze_hotcue(deck, i, pos);
        }
    }
    // Die titelgebundenen Marken kommen mit dem Titel — gelesen aus der Bibliothek,
    // dem Deck nur gezeigt.
    let titelmarken =
        state.mit_bibliothek(|b| crate::bibliothek::titel_marken_von(b, &bibliothekspfad));
    state.setze_titel_marken(deck, titelmarken);
    state.setze_beatgrid(deck, neues_grid);

    let (wellenform_url, wellenform_stride, wellenform_buckets, wellenform_bytes) = match wellenform
    {
        Some(super::deck_stream::Deckwellenform {
            welle,
            quellenfassung,
        }) => {
            let bytes = welle.bytes.capacity() as u64;
            let Some(url) =
                state.setze_wellenform_gehalten(deck, generation, welle.bytes, quellenfassung)
            else {
                return fehler(
                    id,
                    ErrorCode::Verworfen,
                    "Die Deck-Wellenform gehoert zu einem ueberholten Ladeauftrag.".to_string(),
                );
            };
            (url, welle.stride, welle.buckets, bytes)
        }
        None => {
            state.loesche_wellenform(deck);
            (String::new(), 0, 0, 0)
        }
    };
    let (enc_delay, enc_padding, dekodier_hinweis) = dekodierfelder(quelle.nachweis());
    let info = TrackInfo {
        generation,
        tempo_quelle: projekttempo,
        name,
        dauer_s: frames as f64 / f64::from(quelleninfo.abtastrate),
        abtastrate: quelleninfo.abtastrate,
        kanaele: quelleninfo.kanaele,
        frames,
        // Die Quellenprobe liest Delay und Padding aus dem Container
        // (`Track::delay`/`padding`, genau die Felder, aus denen auch der residente
        // Decoder sie nimmt) und legt sie in `PcmQuelle::nachweis()`.
        enc_delay,
        enc_padding,
        ladedauer_ms: beginn.elapsed().as_millis() as u64,
        speicher_mib: (residente_pcm_bytes + wellenform_bytes) as f32 / 1024.0 / 1024.0,
        wellenform_url,
        wellenform_stride,
        wellenform_buckets,
        wellenform_ms: if frames <= crate::ressourcen::wellenfenster::PCM_FENSTER_FRAMES_MAX {
            wf_beginn.elapsed().as_millis() as u64
        } else {
            0
        },
        analyse: analyse.map(Into::into),
        analyse_fenster_s,
        // Der Satz kommt aus derselben Quellenprobe. Er steht nur da, wenn ihr Paketlauf
        // wirklich ein Teilergebnis gesehen hat — und der laeuft nur fuer Quellen, deren
        // Container keine Laenge nennt.
        dekodier_hinweis,
    };
    state.setze_track_info(deck, Some(info.clone()));
    state.setze_deck_track(deck, None);
    state.setze_deck_stream(deck, Some(Arc::clone(&stream_griff)));

    let lange_welle = frames > crate::ressourcen::wellenfenster::PCM_FENSTER_FRAMES_MAX;
    drop(_belegung);
    drop(_audio_spiegel_folge);
    super::deck_stream::starte_pumpe(Arc::clone(state), deck, Arc::clone(&stream_griff));
    if lange_welle {
        super::deck_stream::starte_wellenform(
            Arc::clone(state),
            deck,
            generation,
            stream_griff,
            quelle,
        );
    }

    info!(
        deck = ?deck,
        datei = %pfad.display(),
        dauer_s = info.dauer_s,
        abtastrate = info.abtastrate,
        ladedauer_ms = info.ladedauer_ms,
        pcm_mib = residente_pcm_bytes as f64 / 1024.0 / 1024.0,
        bpm = info.analyse.as_ref().map(|a| a.bpm),
        tonart = info.analyse.as_ref().and_then(|a| a.tonart.as_ref()).map(|t| &t.camelot),
        "Track blockweise geladen"
    );
    Event::TrackLoaded {
        id,
        deck,
        track: info,
    }
}

fn lade_brokerfehler(id: u32, fehlerwert: crate::ressourcen::broker::Brokerfehler) -> Event {
    use crate::ressourcen::Ablehnung;
    use crate::ressourcen::broker::Brokerfehler;

    let code = match &fehlerwert {
        Brokerfehler::Abgebrochen
        | Brokerfehler::Ueberholt
        | Brokerfehler::Abgewiesen(Ablehnung::UeberholteAbsicht | Ablehnung::Abgebrochen) => {
            ErrorCode::Verworfen
        }
        Brokerfehler::Abgewiesen(
            Ablehnung::WarteschlangeVoll
            | Ablehnung::KlassenwarteschlangeVoll
            | Ablehnung::VerbraucherlisteVoll
            | Ablehnung::AbsichtslisteVoll,
        ) => ErrorCode::Ueberlastet,
        _ => ErrorCode::LadeFehler,
    };
    fehler(id, code, fehlerwert.to_string())
}

/// `titelMarke`: eine titelgebundene Marke lesen, setzen, benennen oder löschen.
///
/// Der Titel wird über `pfad` oder über das Deck adressiert, auf dem er liegt —
/// genau eines. Die Bibliothek ist die eine Quelle der Wahrheit; danach wird der
/// Spiegel jedes Decks mit demselben Pfad erneuert, und die Antwort nennt diese
/// Decks.
#[allow(clippy::too_many_arguments)]
fn beantworte_titel_marke(
    state: &AppState,
    id: u32,
    pfad: Option<String>,
    deck: Option<DeckId>,
    aktion: &str,
    marke: Option<u32>,
    s: Option<f64>,
    name: Option<String>,
) -> Event {
    use crate::bibliothek::TitelMarkenTat as Tat;
    let pfad = match (pfad, deck) {
        (Some(p), None) => crate::bibliothek::vereinheitliche(Path::new(&p)),
        (None, Some(d)) => match state.deck_pfad(d) {
            Some(p) => p,
            None => {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Auf Deck {} liegt kein Titel aus einer Datei", d.kurz()),
                );
            }
        },
        _ => {
            return fehler(
                id,
                ErrorCode::BadRequest,
                "titelMarke braucht genau eines: pfad oder deck".to_string(),
            );
        }
    };
    let ohne_marke = || {
        fehler(
            id,
            ErrorCode::BadRequest,
            format!("titelMarke {aktion} braucht die Kennung der Marke (marke)"),
        )
    };
    let tat = match aktion {
        "lesen" => None,
        "setzen" => {
            let Some(s) = s else {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    "titelMarke setzen braucht die Stelle s in Sekunden".to_string(),
                );
            };
            Some(Tat::Setzen { id: marke, s, name })
        }
        "benennen" => {
            let (Some(marke), Some(name)) = (marke, name) else {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    "titelMarke benennen braucht marke und name".to_string(),
                );
            };
            Some(Tat::Benennen { id: marke, name })
        }
        "loeschen" => {
            let Some(marke) = marke else {
                return ohne_marke();
            };
            Some(Tat::Loeschen { id: marke })
        }
        andere => {
            return fehler(
                id,
                ErrorCode::BadRequest,
                format!(
                    "titelMarke kennt die Aktion {andere:?} nicht - erlaubt: lesen, setzen, benennen, loeschen"
                ),
            );
        }
    };
    let (betroffen, speicherfehler) = match tat {
        None => (None, None),
        Some(tat) => {
            match state.mit_bibliothek(|b| crate::bibliothek::titel_marke(b, &pfad, tat)) {
                Err(e) => return fehler(id, ErrorCode::BadRequest, e),
                // Ein gescheitertes Speichern muss in die Antwort.
                Ok(m) => (Some(m), speichere_bibliothek(state)),
            }
        }
    };
    let marken = state.mit_bibliothek(|b| crate::bibliothek::titel_marken_von(b, &pfad));
    let decks = state.titel_marken_verteilen(&pfad, &marken);
    if let Some(m) = &betroffen {
        info!(
            aktion,
            marke = m.id,
            s = m.s,
            decks = decks.len(),
            "Titelmarke"
        );
    }
    Event::TitelMarken {
        id,
        pfad,
        marken,
        decks,
        marke: betroffen,
        speicherfehler,
    }
}

/// Wohin `setHotcue` den Cue legt: ohne `positionS` an die aktuelle Position, mit
/// `positionS` an diese Stelle der Quelle. Eine Stelle hinter dem Ende wird
/// abgelehnt, nicht geklemmt — ein Cue an einem anderen Ort als dem genannten wäre
/// eine stille Änderung.
fn hotcue_stelle(position_s: Option<f64>, jetzt_s: f64, dauer_s: f64) -> Result<f64, String> {
    let Some(s) = position_s else {
        return Ok(jetzt_s);
    };
    if !s.is_finite() || s < 0.0 {
        return Err(format!(
            "positionS {s} ist keine Stelle der Quelle (endlich, ab 0 s)"
        ));
    }
    if dauer_s > 0.0 && s > dauer_s {
        return Err(format!(
            "positionS {s:.3} s liegt hinter dem Ende des Titels ({dauer_s:.3} s)"
        ));
    }
    Ok(s)
}

#[cfg(test)]
mod hotcue_stelle_tests {
    use super::{Command, hotcue_stelle};

    #[test]
    fn ohne_position_s_gilt_die_aktuelle_position_wie_frueher() {
        assert_eq!(hotcue_stelle(None, 12.5, 180.0), Ok(12.5));
        // Ein alter Befehl ohne das Feld liest sich, das Feld fehlt.
        let alt: Command =
            serde_json::from_str(r#"{"type":"setHotcue","id":1,"deck":"a","index":2}"#).unwrap();
        assert!(matches!(
            alt,
            Command::SetHotcue {
                index: 2,
                position_s: None,
                ..
            }
        ));
    }

    #[test]
    fn mit_position_s_gilt_die_genannte_stelle_und_nichts_ausserhalb() {
        let neu: Command = serde_json::from_str(
            r#"{"type":"setHotcue","id":1,"deck":"b","index":0,"positionS":61.25}"#,
        )
        .unwrap();
        let Command::SetHotcue { position_s, .. } = neu else {
            panic!("kein setHotcue");
        };
        assert_eq!(hotcue_stelle(position_s, 3.0, 180.0), Ok(61.25));
        // Genau das Ende ist erlaubt, dahinter nicht; ohne bekannte Länge gilt nur ab 0.
        assert_eq!(hotcue_stelle(Some(180.0), 3.0, 180.0), Ok(180.0));
        assert!(hotcue_stelle(Some(180.5), 3.0, 180.0).is_err());
        assert_eq!(hotcue_stelle(Some(500.0), 3.0, 0.0), Ok(500.0));
        assert!(hotcue_stelle(Some(-0.1), 3.0, 180.0).is_err());
        assert!(hotcue_stelle(Some(f64::NAN), 3.0, 180.0).is_err());
        assert!(hotcue_stelle(Some(f64::INFINITY), 3.0, 0.0).is_err());
    }
}

/// Schreibt die Marken eines Decks in die Bibliothek.
///
/// Ein Deck ohne Track hat keinen Pfad — dann gibt es nichts zu merken. Geschrieben
/// wird die ganze Datei, wie bei jeder Playlist auch; das ist der Steuer-Pfad,
/// kein Callback.
fn merke_marken(state: &AppState, deck: DeckId) {
    let Some(pfad) = state.deck_pfad(deck) else {
        return;
    };
    let name = std::path::Path::new(&pfad)
        .file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| pfad.clone());
    let cues = state.hotcues(deck);
    let geaendert =
        state.mit_bibliothek(|b| crate::bibliothek::merke_hotcues(b, &pfad, &name, cues));
    if geaendert {
        // Ein Hotcue fällt im Takt: Die Empfangsschleife wartet dafür nicht auf die Platte.
        state.speichere_bibliothek_nebenher();
    }
}

/// Ob die Dateiendung zu einem Format gehört, das der Decoder kann.
pub(super) fn endung_erlaubt(pfad: &Path) -> bool {
    pfad.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .is_some_and(|e| ERLAUBTE_ENDUNGEN.contains(&e.as_str()))
}

/// Ob dieser Pfad überhaupt gelesen werden darf.
pub(crate) fn pfad_erlaubt(pfad: &Path, state: &AppState) -> Result<PathBuf, String> {
    pfad_erlaubt_mit_profil(pfad, state, crate::orte::heim())
}

/// Dieselbe Prüfung, aber mit dem Benutzerprofil als Argument.
///
/// Ein Test reicht `None` hinein und misst die Wurzel allein.
fn pfad_erlaubt_mit_profil(
    pfad: &Path,
    state: &AppState,
    profil: Option<PathBuf>,
) -> Result<PathBuf, String> {
    pfad_erlaubt_gegen(pfad, &wurzeln_sammeln(state, profil))
}

/// Die Wurzeln, gegen die [`pfad_erlaubt`] prüft. Dieselbe Liste wie dort, einmal
/// gesammelt.
pub(super) fn erlaubte_wurzeln(state: &AppState) -> Vec<PathBuf> {
    wurzeln_sammeln(state, crate::orte::heim())
}

/// [`pfad_erlaubt`] gegen eine mit [`erlaubte_wurzeln`] gesammelte Liste.
pub(super) fn pfad_erlaubt_in(pfad: &Path, wurzeln: &[PathBuf]) -> Result<PathBuf, String> {
    pfad_erlaubt_gegen(pfad, wurzeln)
}

/// Stellt die Liste der erlaubten Wurzeln zusammen — einmal.
///
/// Sie kostet: Jede Wurzel wird kanonisiert, und in der Liste steht der
/// Elternordner jedes Bibliothekseintrags.
///
/// Wer viele Pfade auf einmal prüft, ruft sie einmal und danach
/// [`pfad_erlaubt_gegen`] je Pfad.
fn wurzeln_sammeln(state: &AppState, profil: Option<PathBuf>) -> Vec<PathBuf> {
    let mut wurzeln: Vec<PathBuf> = Vec::new();
    let mut nimm = |p: PathBuf| {
        if let Ok(k) = p.canonicalize()
            && !wurzeln.contains(&k)
        {
            wurzeln.push(k);
        }
    };

    // `HADES_MUSIK`, der Datenordner und der Aufnahmeordner - beim Start gelesen,
    // nicht hier.
    for wurzel in state.wurzeln() {
        nimm(wurzel);
    }
    for e in state.bibliothek_eintraege() {
        if let Some(ordner) = Path::new(&e).parent() {
            nimm(ordner.to_path_buf());
        }
    }
    if let Some(profil) = profil {
        nimm(profil);
        // Unter Windows liegt der Ordner für Zwischendateien im Benutzerprofil, und die Proben verlassen sich darauf.
        #[cfg(all(test, not(windows)))]
        nimm(std::env::temp_dir());
    }
    wurzeln
}

/// Zeigt der Pfad auf einen anderen Rechner, den hier niemand kennt?
///
/// Schon das Nachsehen, ob es eine solche Datei gibt, meldet Windows bei dem genannten Server an. Eine zugeschickte Projektdatei
/// könnte so den Rechner nach draußen rufen lassen.
fn fremdes_netzziel(pfad: &Path, wurzeln: &[PathBuf]) -> bool {
    match netzziel(pfad) {
        None => false,
        Some(ziel) => {
            ziel.0.is_empty() || !wurzeln.iter().any(|w| netzziel(w).as_ref() == Some(&ziel))
        }
    }
}

/// Server und Freigabe eines Netzpfads, klein geschrieben; `None` auf einem Laufwerk und überall außerhalb von Windows. Gerätepfade
/// führen auf Umwegen auch ins Netz: Sie stehen für keinen Server und sind nie erlaubt.
fn netzziel(pfad: &Path) -> Option<(String, String)> {
    use std::path::{Component, Prefix};

    let klein = |s: &std::ffi::OsStr| s.to_string_lossy().to_lowercase();
    let Some(Component::Prefix(anfang)) = pfad.components().next() else {
        return None;
    };
    match anfang.kind() {
        Prefix::Disk(_) | Prefix::VerbatimDisk(_) => None,
        // Ein Datenträger ohne Buchstaben.
        Prefix::Verbatim(name) if klein(name).starts_with("volume{") => None,
        Prefix::UNC(server, freigabe) | Prefix::VerbatimUNC(server, freigabe) => {
            Some((klein(server), klein(freigabe)))
        }
        Prefix::Verbatim(_) | Prefix::DeviceNS(_) => Some(Default::default()),
    }
}

/// Ob der Pfad auf einen anderen Rechner zeigt (oder über einen Gerätepfad dorthin zeigen kann). Wer das nicht weiß, fragt die
/// Platte erst nach [`pfad_erlaubt_gegen`]: Schon das Nachsehen meldet Windows dort an.
pub(super) fn ist_netzpfad(pfad: &Path) -> bool {
    netzziel(pfad).is_some()
}

/// Dieselbe Prüfung gegen eine fertige Wurzelliste.
///
/// Die Entscheidung ist Wort für Wort die von [`pfad_erlaubt`]; getrennt
/// ist nur, was sich zwischen zwei Pfaden nicht ändert. Eine zweite
/// Fassung der Regel gibt es damit nicht — sie steht hier, und
/// `pfad_erlaubt` ruft sie.
fn pfad_erlaubt_gegen(pfad: &Path, wurzeln: &[PathBuf]) -> Result<PathBuf, String> {
    if fremdes_netzziel(pfad, wurzeln) {
        return Err("Datei nicht lesbar".to_string());
    }
    let echt = pfad
        .canonicalize()
        .map_err(|_| "Datei nicht lesbar".to_string())?;

    if wurzeln.iter().any(|w| echt.starts_with(w)) {
        return Ok(echt);
    }

    // Eine Meldung für „gibt es nicht" und „darfst du nicht".
    //
    // Zwei verschiedene Antworten wären genau das Orakel, das hier
    // geschlossen werden soll: Wer „nicht erlaubt" von „nicht gefunden"
    // unterscheiden kann, kann das Dateisystem abfragen, ohne je eine Datei
    // zu bekommen.
    Err("Datei nicht lesbar".to_string())
}

/// Dieselbe Prüfung für viele Orte auf einmal: die Wurzelliste entsteht einmal,
/// jeder Ort bekommt seinen aufgelösten Pfad oder `None`.
///
/// Für den Sicherungsweg der Projekte: Er hält das Format einer Quelle aus dem Kopf
/// ihrer Datei fest und darf dafür keine Datei öffnen, die `loadTrack` nicht auch
/// öffnen dürfte.
pub(crate) fn pfade_erlaubt(orte: &[String], state: &AppState) -> Vec<Option<PathBuf>> {
    let wurzeln = wurzeln_sammeln(state, crate::orte::heim());
    orte.iter()
        .map(|ort| pfad_erlaubt_gegen(Path::new(ort), &wurzeln).ok())
        .collect()
}

/// Schickt ein Ereignis als JSON.
async fn sende(socket: &mut WebSocket, ereignis: &Event) -> Result<(), Verbindungsende> {
    let json = match serde_json::to_string(ereignis) {
        Ok(j) => j,
        Err(e) => {
            // Kann nur passieren, wenn ein Ereignistyp nicht serialisierbar ist —
            // das wäre ein Programmierfehler, kein Laufzeitfall.
            warn!(fehler = %e, "Ereignis liess sich nicht serialisieren");
            return Err(Verbindungsende::Senden(format!(
                "Ereignis nicht darstellbar: {e}"
            )));
        }
    };
    socket
        .send(Message::Text(json.into()))
        .await
        .map_err(|e| Verbindungsende::Senden(e.to_string()))
}

/// Die Transportproben der Decks: echter Handler, echte Pumpe, echtes `Deck` — in
/// einer eigenen Datei, damit `ws.rs` nicht um jede weitere Probe wächst.
#[cfg(test)]
mod deck_transport_proben;

/// Pulte sichern und laden. Ein Untermodul von `ws`, damit es auf `geraetewechsel` zugreift.
pub(crate) mod pulte;

#[cfg(test)]
pub(in crate::server) mod tests {
    use super::*;
    use axum::http::HeaderValue;

    // Schlichte Drossel, nur als Testreferenz.
    fn fortschritt_melden_alt(stand: crate::schnitt::Fortschritt, zuletzt: &mut f32) -> bool {
        if stand.anteil < *zuletzt + 0.05 && stand.anteil < 1.0 {
            return false;
        }
        *zuletzt = stand.anteil;
        true
    }

    fn progress_auftrag(quelle: &Path, takte: usize) -> crate::schnitt::Auftrag {
        crate::schnitt::Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            master_db: 0.0,
            spuren: vec![crate::schnitt::Spur::default(); 4],
            clips: (0..takte)
                .map(|t| crate::schnitt::Clip {
                    pfad: quelle.to_path_buf(),
                    start_takt: t as f64,
                    laenge_takte: 1.0,
                    quelle_start_s: 0.0,
                    gain: 0.5,
                    spur: t % 4,
                    einblend_takte: 0.0,
                    ausblend_takte: 0.0,
                    einblend_kurve: None,
                    ausblend_kurve: None,
                    dehnung: 1.0,
                    lokaler_warp: None,
                })
                .collect(),
        }
    }

    fn progress_wunsch(stems: bool) -> crate::schnitt::Exportwunsch<'static> {
        crate::schnitt::Exportwunsch {
            wav_info: false,
            ordner_je_export: false,
            familie: false,
            stem_spuren: None,
            name: "progress",
            format: crate::schnitt::Format::Wav,
            bereich: None,
            stems,
            cue_sheet: false,
            marken: &[],
            zielrate: None,
            bitformat: crate::schnitt::Bitformat::Float32,
            dither: crate::schnitt::Dither::Auto,
            dither_seed: 0,
            namensvorlage: None,
            fahne: false,
            mastermix: None,
        }
    }

    #[test]
    fn fortschritt_unter_eins_hat_die_ganze_alte_drossel_und_bits() {
        let mut alt = -1.0f32;
        let mut neu = -1.0f32;
        let mut staende = Vec::new();
        for n in 0..=20 {
            let a = n as f32 * 0.05;
            for anteil in [a.next_down(), a, a.next_up()] {
                if anteil < 1.0 {
                    staende.push(crate::schnitt::Fortschritt {
                        anteil,
                        spur: Some(n % 4),
                        frames: n as u64 * 8192,
                        frames_gesamt: 2_880_000,
                    });
                }
            }
        }
        for stand in staende {
            assert_eq!(
                fortschritt_melden_alt(stand, &mut alt),
                schnitt_fortschritt_melden(stand, &mut neu),
                "unveraenderter Unter-1-Pfad: {stand:?}"
            );
            assert_eq!(alt.to_bits(), neu.to_bits());
        }
    }

    #[test]
    fn original_30_takte_writer_flutet_alt_aber_meldet_neu_einmal_volle_frames() {
        let ordner = crate::testordner::Testordner::neu("probe-30t-progress");
        let quelle = ordner.join("quelle.wav");
        schreibe_test_wav_mit_rate(&quelle, 96_000, 317.0, 48_000);
        let _export = crate::schnitt::export_ordner_umlenken(ordner.join("schnitte"));
        let mut alt = -1.0;
        let mut neu = -1.0;
        let mut alte_enden = 0;
        let mut neue_enden = Vec::new();
        let dateien = crate::schnitt::exportiere_mit_abbruch(
            &progress_auftrag(&quelle, 30),
            &progress_wunsch(false),
            &mut || false,
            &mut |stand| {
                if fortschritt_melden_alt(stand, &mut alt) && stand.anteil >= 1.0 {
                    alte_enden += 1;
                }
                if schnitt_fortschritt_melden(stand, &mut neu) && stand.anteil >= 1.0 {
                    neue_enden.push(stand);
                }
            },
        )
        .expect("tatsaechlicher unveraenderter Decoder/Renderer/WAV-Writer");
        assert_eq!(dateien.len(), 1);
        assert!(
            alte_enden >= 353,
            "alte Ausnahme muss echte Writerbloecke fluten: {alte_enden}"
        );
        assert_eq!(neue_enden.len(), 1);
        assert_eq!(neue_enden[0].frames, 2_880_000);
        assert_eq!(neue_enden[0].frames, neue_enden[0].frames_gesamt);
        assert_eq!(neue_enden[0].anteil.to_bits(), 1.0f32.to_bits());
        assert!(std::fs::metadata(&dateien[0].pfad).unwrap().len() >= 2_880_000 * 2 * 4);
        assert!(quelle.exists(), "Quelle bleibt erhalten");
    }

    #[test]
    fn echter_writer_abbruch_hat_keine_falsche_volle_fortschrittsmeldung() {
        let ordner = crate::testordner::Testordner::neu("cancel-progress");
        let quelle = ordner.join("quelle.wav");
        schreibe_test_wav_mit_rate(&quelle, 96_000, 317.0, 48_000);
        let ziel = ordner.join("schnitte");
        let _export = crate::schnitt::export_ordner_umlenken(ziel.clone());
        let cancel = std::cell::Cell::new(false);
        let mut alt = -1.0;
        let mut neu = -1.0;
        let mut altes_falsches_ende = false;
        let mut neue_enden = 0;
        let ergebnis = crate::schnitt::exportiere_mit_abbruch(
            &progress_auftrag(&quelle, 1),
            &progress_wunsch(false),
            &mut || cancel.get(),
            &mut |stand| {
                if fortschritt_melden_alt(stand, &mut alt) && stand.anteil >= 1.0 {
                    altes_falsches_ende |= stand.frames < stand.frames_gesamt;
                }
                if schnitt_fortschritt_melden(stand, &mut neu) && stand.anteil >= 1.0 {
                    neue_enden += 1;
                }
                if stand.frames > 0 && stand.frames < stand.frames_gesamt {
                    cancel.set(true);
                }
            },
        );
        assert!(matches!(
            ergebnis,
            Err(crate::schnitt::SchnittFehler::Abgebrochen)
        ));
        assert!(cancel.get(), "Abbruch erst nach einem echten Writerblock");
        assert!(
            altes_falsches_ende,
            "echter ALT-Gegenfall vor fertig geschriebener Datei"
        );
        assert_eq!(neue_enden, 0);
        assert_eq!(
            std::fs::read_dir(ziel).unwrap().count(),
            0,
            "echtes Tempcleanup"
        );
        assert!(quelle.exists());
    }

    #[test]
    fn stems_writer_meldet_nur_ein_gemeinsames_frameende() {
        let ordner = crate::testordner::Testordner::neu("stems-progress");
        let quelle = ordner.join("quelle.wav");
        schreibe_test_wav_mit_rate(&quelle, 96_000, 317.0, 48_000);
        let _export = crate::schnitt::export_ordner_umlenken(ordner.join("schnitte"));
        let mut zuletzt = -1.0;
        let mut enden = Vec::new();
        let dateien = crate::schnitt::exportiere_mit_abbruch(
            &progress_auftrag(&quelle, 2),
            &progress_wunsch(true),
            &mut || false,
            &mut |stand| {
                if schnitt_fortschritt_melden(stand, &mut zuletzt) && stand.anteil >= 1.0 {
                    enden.push(stand);
                }
            },
        )
        .expect("Mix und zwei echte Stems");
        assert_eq!(dateien.len(), 3);
        assert_eq!(enden.len(), 1);
        assert_eq!(enden[0].frames, enden[0].frames_gesamt);
        assert!(enden[0].frames > 0);
        let voller = enden[0];
        assert!(!schnitt_fortschritt_melden(voller, &mut zuletzt));
    }

    #[test]
    fn scan_delta_bewahrt_nebenlaeufige_bibliotheksaenderungen() {
        let mut bibliothek = crate::bibliothek::Bibliothek {
            eintraege: vec![
                crate::bibliothek::Eintrag {
                    pfad: "C:\\musik\\bekannt.wav".to_string(),
                    name: "Bekannt".to_string(),
                    bpm: Some(155.0),
                    ..Default::default()
                },
                crate::bibliothek::Eintrag {
                    pfad: "C:\\musik\\hotcue.wav".to_string(),
                    hotcues: [Some(1.25), None, None, None, None, None, None, None],
                    ..Default::default()
                },
            ],
            playlists: vec![crate::bibliothek::Playlist {
                name: "Live".to_string(),
                pfade: vec!["C:\\musik\\bekannt.wav".to_string()],
            }],
            ..Default::default()
        };
        let entdeckte = vec![
            // Eine parallele Suche hat denselben alten Eintrag gesehen.
            crate::bibliothek::Eintrag {
                pfad: "C:\\musik\\bekannt.wav".to_string(),
                name: "Bekannt".to_string(),
                bpm: None,
                ..Default::default()
            },
            // Ein Hotcue kann den Pfad parallel als Minimal-Eintrag anlegen.
            // Kopfmetadaten des Scans werden ergaenzt, Benutzer- und
            // Analysefelder aus der Scankopie dagegen nie uebernommen.
            crate::bibliothek::Eintrag {
                pfad: "C:\\musik\\hotcue.wav".to_string(),
                name: "Hotcue".to_string(),
                titel: Some("Titel".to_string()),
                interpret: Some("Interpret".to_string()),
                album: Some("Album".to_string()),
                dauer_s: Some(90.0),
                bpm: Some(999.0),
                bewertung: 5,
                tags: vec!["scanwert".to_string()],
                ..Default::default()
            },
            crate::bibliothek::Eintrag {
                pfad: "C:\\musik\\neu.wav".to_string(),
                name: "Neu".to_string(),
                ..Default::default()
            },
        ];
        let ergebnis = crate::bibliothek::Scanergebnis {
            neu: 3,
            bekannt: 3,
            unlesbar: 0,
            gesamt: 3,
            abgeschnitten: false,
        };

        let ergebnis = uebernehme_scan_delta(&mut bibliothek, entdeckte, ergebnis);

        assert_eq!(bibliothek.eintraege.len(), 3);
        let bekannt = bibliothek
            .eintraege
            .iter()
            .find(|eintrag| eintrag.pfad.ends_with("bekannt.wav"))
            .unwrap();
        assert_eq!(bekannt.bpm, Some(155.0));
        let hotcue = bibliothek
            .eintraege
            .iter()
            .find(|eintrag| eintrag.pfad.ends_with("hotcue.wav"))
            .unwrap();
        assert_eq!(hotcue.name, "Hotcue");
        assert_eq!(hotcue.titel.as_deref(), Some("Titel"));
        assert_eq!(hotcue.interpret.as_deref(), Some("Interpret"));
        assert_eq!(hotcue.album.as_deref(), Some("Album"));
        assert_eq!(hotcue.dauer_s, Some(90.0));
        assert_eq!(hotcue.hotcues[0], Some(1.25));
        assert_eq!(hotcue.bpm, None);
        assert_eq!(hotcue.bewertung, 0);
        assert!(hotcue.tags.is_empty());
        assert_eq!(bibliothek.playlists[0].name, "Live");
        assert_eq!(ergebnis.neu, 1);
        assert_eq!(ergebnis.bekannt, 5);
        assert_eq!(ergebnis.gesamt, 3);
    }

    /// Das Scrub-Fenster in allen drei Lagen — mitten drin, am Ende der
    /// Fläche und auf einer Fläche, die kürzer ist als das Fenster.
    ///
    /// Der Randfall ist der Grund für die Funktion: Am Ende rutscht das
    /// Fenster nach hinten statt zu schrumpfen, und der Kopf bleibt
    /// trotzdem am Zeiger. Ein gekürztes Fenster von drei Frames wäre im
    /// Callback fast je Block eine Naht.
    #[test]
    fn scrub_fenster_rutscht_am_ende_nach_hinten() {
        let frames = 192_000;
        // Mitten drin: das Fenster beginnt am Zeiger.
        assert_eq!(
            scrub_fenster(50_000, frames),
            Some((50_000, 50_000 + SCRUB_FRAMES, 50_000))
        );
        // Dicht vor dem Ende: `bis` klemmt, `von` rutscht mit, der Kopf
        // bleibt am Zeiger - er liegt IM Fenster, nicht an seinem Anfang.
        let zeiger = frames - 100;
        let (von, bis, start) = scrub_fenster(zeiger, frames).expect("ein Fenster");
        assert_eq!((von, bis), (frames - SCRUB_FRAMES, frames));
        assert_eq!(start, zeiger);
        assert!(von < start && start < bis, "der Kopf liegt im Fenster");
        // Genau am Ende: der Kopf darf nicht auf `bis` stehen, sonst
        // wickelte der Spieler sofort.
        let (_, bis2, start2) = scrub_fenster(frames, frames).expect("ein Fenster");
        assert_eq!((bis2, start2), (frames, frames - 1));
        // Kürzer als das Fenster: alles, was da ist.
        assert_eq!(scrub_fenster(0, 1000), Some((0, 1000, 0)));
        assert_eq!(scrub_fenster(900, 1000), Some((0, 1000, 900)));
        // Ohne Länge gibt es nichts zu hören.
        assert_eq!(scrub_fenster(0, 0), None);
    }

    /// Raeumt Ordner frueherer Testlaeufe weg: alle `hades-*` im
    /// Temp-Ordner (ws-test, schnitt, datei-test, marken, log ...), aelter
    /// als eine Stunde - die Altersgrenze schuetzt, was in Gebrauch ist. Ohne das hinterliesse jeder
    /// Lauf ein paar Ordner mit einer kleinen JSON - Wochen spaeter
    /// hunderte. Juengere bleiben: Sie gehoeren diesem Prozess oder einem
    /// `cargo test`, das gerade daneben laeuft.
    fn raeume_alte_testordner() {
        let Ok(eintraege) = std::fs::read_dir(std::env::temp_dir()) else {
            return;
        };
        let grenze = std::time::Duration::from_secs(3600);
        for e in eintraege.flatten() {
            if !e.file_name().to_string_lossy().starts_with("hades-") {
                continue;
            }
            let alt = e
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|d| d > grenze);
            if alt {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }

    /// Ein Zustand mit leerer Bibliothek in einem eigenen Ordner.
    ///
    /// `mit_audio` liest die Bibliothek aus `HADES_DATEN`; die wird hier gleich
    /// ersetzt. Sonst teilen sich alle Tests eine Datei, und wer Schlagworte schreibt,
    /// rennt mit dem, der eine leere Bibliothek erwartet.
    fn zustand() -> Arc<AppState> {
        baue_zustand(None)
    }

    #[test]
    fn stimmwahl_braucht_keinen_audio_callback() {
        let state = zustand();
        let answer =
            crate::server::urheber::als(crate::server::urheber::Urheber::Sitzung(7), || {
                beantworte(
                    &state,
                    Command::SeqStimmeWaehlen {
                        id: 825,
                        stimme: crate::server::protocol::Stimmwahl::BASS,
                        seq_deck: None,
                    },
                )
            });
        assert_eq!(
            serde_json::to_value(&answer).unwrap(),
            serde_json::json!({"type":"seqStimmeGewaehlt","id":825,
                "wahl":{"adresse":255,"stimme":3,"nr":1,"von":7}})
        );
        assert!(matches!(answer, Event::SeqStimmeGewaehlt { id: 825, wahl }
            if wahl.adresse == 255 && wahl.stimme == 3 && wahl.nr == 1));
        assert_eq!(state.stimmwahl.bericht().wahlen.len(), 1);
        // Eine Anzeige darf nicht ohne echte Verbindung behauptet werden.
        assert!(matches!(
            beantworte(
                &state,
                Command::SeqStimmeGezeigt {
                    id: 826,
                    stimme: crate::server::protocol::Stimmwahl::BASS,
                    seq_deck: None,
                    nr: 1,
                    wartet: false,
                }
            ),
            Event::Error { .. }
        ));
    }

    #[test]
    fn rasterrender_nennt_spur_und_fehlende_datei() {
        let (state, _ring) = zustand_mit_ring(32);
        let pfad = PathBuf::from("C:/gibt-es-nicht/clap.wav");
        // Der stumme Ersatz aus `slices::stiller_ersatz`: 64 Frames Stille.
        let still = Arc::new(crate::decode::TrackPuffer::aus_samples(
            vec![0.0; 128].into_boxed_slice(),
            2,
            48_000,
            64,
        ));
        let mut auftrag = crate::muster::auftrag_aus(&state, 1).unwrap();
        auftrag.clips[2] = Some(pfad);
        auftrag.clip_puffer[2] = Some(still);
        auftrag.muster[2] = Default::default();
        assert_eq!(raster_ohne_datei(&state, &auftrag), None);
        auftrag.muster[2][0] = true;
        assert_eq!(
            raster_ohne_datei(&state, &auftrag).unwrap(),
            "Spur 3: Die Datei „clap.wav“ fehlt."
        );
        state.geraete_folger.merke_stille(
            Seqadresse::Global.index(),
            vec!["Spur 3: „Clap“ bleibt still. Die Datei „clap.wav“ fehlt.".into()],
        );
        assert_eq!(
            raster_ohne_datei(&state, &auftrag).unwrap(),
            "Spur 3 „Clap“: Die Datei „clap.wav“ fehlt."
        );
    }

    /// Wie [`zustand`], aber mit Audiogriff — an einem Befehlsring, den
    /// der Test selbst vollschreiben kann
    /// ([`crate::audio::AudioHandle::fuer_test`]).
    ///
    /// Der Lese-Griff wandert mit heraus und muss beim Aufrufer am Leben
    /// bleiben, solange der Test läuft — darum ein benanntes `_lesegriff`
    /// und kein blosses `_`.
    pub(in crate::server) fn zustand_mit_ring(
        kapazitaet: usize,
    ) -> (Arc<AppState>, rtrb::Consumer<AudioBefehl>) {
        let (griff, empfaenger) = crate::audio::AudioHandle::fuer_test(kapazitaet);
        (baue_zustand(Some(griff)), empfaenger)
    }

    /// Wie [`zustand_mit_ring`], dazu der echte Callback samt Planungsdienst: Was ein Befehl tut, steht danach im Ton.
    pub(in crate::server) fn zustand_mit_callback(
        kapazitaet: usize,
        rate: u32,
    ) -> (Arc<AppState>, crate::audio::CallbackImTest) {
        let (griff, kette) = crate::audio::AudioHandle::fuer_test_mit_callback(kapazitaet, rate);
        (baue_zustand(Some(griff)), kette)
    }

    /// Wie [`zustand_mit_ring`], dazu ein laufender Planungsdienst: Eine Zeitlinie laesst sich an diesem
    /// Zustand wirklich aktivieren, sperren und von einem neueren Halt ueberholen. Der dritte Wert haelt die
    /// Callbackseite der Leitung und muss beim Aufrufer am Leben bleiben.
    pub(in crate::server) fn zustand_mit_planung(
        kapazitaet: usize,
    ) -> (
        Arc<AppState>,
        rtrb::Consumer<AudioBefehl>,
        crate::audio::PlanungImTest,
    ) {
        let (griff, empfaenger, planung) =
            crate::audio::AudioHandle::fuer_test_mit_planung(kapazitaet);
        (baue_zustand(Some(griff)), empfaenger, planung)
    }

    /// Liest den naechsten fachlichen Audiobefehl. `AudioHandle::sende`
    /// legt zur Latenzmessung regelmaessig eine `Zeitmarke` davor; die ist
    /// Infrastruktur und darf Aussagen ueber die Anzahl eines Klangwechsels
    /// nicht verfaelschen.
    pub(in crate::server) fn naechster_audiobefehl(
        lesegriff: &mut rtrb::Consumer<AudioBefehl>,
    ) -> Option<AudioBefehl> {
        loop {
            match lesegriff.pop() {
                Ok(AudioBefehl::Zeitmarke(_) | AudioBefehl::DeckTransportMarke(..)) => continue,
                Ok(befehl) => return Some(befehl),
                Err(_) => return None,
            }
        }
    }

    /// Quelle 192 kHz an einem Gerät mit 48 kHz, gewünscht +100 %: Das Deck spielt höchstens +16,67 %, und der Bericht
    /// sagt es (`pitchGrenze.maxProzent`, `begrenzt: true`), neben dem Wunsch (`pitchProzent` bleibt 100). Ein
    /// Wunsch unter der Grenze ist nicht begrenzt; mit Key-Lock und bei 96 kHz fehlt das Feld ganz (Kontrollen).
    /// `effektiveBpm` ist das klingende Tempo, also hinter der Grenze.
    #[test]
    fn der_statusbericht_nennt_die_pitch_grenze_und_den_keylock_deckel() {
        use std::sync::atomic::Ordering;
        let (s, _ring) = zustand_mit_ring(64);
        let griff = s.audio();
        let t = griff.as_ref().expect("Audiogriff").telemetrie();
        t.abtastrate.store(48_000, Ordering::Relaxed);
        let dt = &t.decks[DeckId::A.index()];
        dt.rate.store(192_000, Ordering::Relaxed);
        dt.setze_pitch(2.0);
        let deck = |s: &Arc<AppState>| s.status().expect("Statusbericht").decks[0].clone();

        let a = deck(&s);
        let g = a.pitch_grenze.expect("192 kHz an 48 kHz hat eine Grenze");
        assert!(
            (g.max_prozent - 100.0 / 6.0).abs() < 1e-6,
            "höchstens +16,67 %: {}",
            g.max_prozent
        );
        assert_eq!(g.grund, "quellrate");
        assert!(g.begrenzt, "+100 % liegen über der Grenze");
        let json = serde_json::to_value(&a).expect("serialisierbar");
        assert_eq!(json["pitchGrenze"]["begrenzt"], true);
        assert_eq!(json["pitchGrenze"]["grund"], "quellrate");
        assert!(
            (json["pitchGrenze"]["maxProzent"].as_f64().expect("Zahl") - 100.0 / 6.0).abs() < 1e-6
        );
        assert!(
            (json["pitchProzent"].as_f64().expect("Zahl") - 100.0).abs() < 1e-6,
            "der Wunsch bleibt stehen"
        );
        assert!(
            json.get("keylockDeckel").is_none(),
            "im Betrieb null: fehlt"
        );

        // Der Wunsch unter der Grenze ist nicht begrenzt.
        dt.setze_pitch(1.1);
        let g = deck(&s).pitch_grenze.expect("Grenze");
        assert!(!g.begrenzt, "+10 % liegen unter der Grenze");

        // Das klingende Tempo steht hinter der Grenze: ein Beatgrid mit 120 BPM, Wunsch +100 %.
        dt.setze_pitch(2.0);
        s.setze_beatgrid(DeckId::A, Some((0.0, 0.5)));
        let bpm = deck(&s).effektive_bpm.expect("Beatgrid");
        assert!(
            (bpm - 120.0 * 7.0 / 6.0).abs() < 1e-6,
            "klingend sind 120 · 7/6 = 140 BPM, nicht 240: {bpm}"
        );

        s.setze_keylock(DeckId::A, true);
        let a = deck(&s);
        assert!(a.pitch_grenze.is_none(), "mit Key-Lock keine Grenze");
        assert!((a.effektive_bpm.expect("Beatgrid") - 240.0).abs() < 1e-6);
        assert!(
            serde_json::to_value(&a)
                .expect("serialisierbar")
                .get("pitchGrenze")
                .is_none(),
            "das Feld fehlt auf dem Draht"
        );
        // Kontrolle 2: bei 96 kHz gibt es keine.
        s.setze_keylock(DeckId::A, false);
        dt.rate.store(96_000, Ordering::Relaxed);
        assert!(deck(&s).pitch_grenze.is_none(), "96 kHz: keine Grenze");

        // Der Deckel des Dehners: ein Wert über null steht auf dem Draht.
        dt.keylock_deckel.store(3, Ordering::Relaxed);
        let json = serde_json::to_value(deck(&s)).expect("serialisierbar");
        assert_eq!(json["keylockDeckel"], 3);
    }

    /// Auf dem Draht fehlt ein Zähler bei null und steht über null da; den festen Wert und die Form prüft
    /// `protocol::tests::die_zaehler_der_entsorgung_stehen_nur_ueber_null_auf_dem_draht`.
    #[test]
    fn der_statusbericht_nennt_die_zaehler_der_entsorgung() {
        let (s, _ring) = zustand_mit_ring(64);
        let vorher = crate::audio::entsorgung_stand();
        let bericht = s.status().expect("Statusbericht");
        let nachher = crate::audio::entsorgung_stand();
        let a = &bericht.audio;
        assert!(
            vorher.gebremst <= a.entsorgung_gebremst && a.entsorgung_gebremst <= nachher.gebremst,
            "gebremst: {} <= {} <= {}",
            vorher.gebremst,
            a.entsorgung_gebremst,
            nachher.gebremst
        );
        assert!(
            vorher.muell_belegt_max <= a.muell_belegt_max
                && a.muell_belegt_max <= nachher.muell_belegt_max,
            "muellBelegtMax: {} <= {} <= {}",
            vorher.muell_belegt_max,
            a.muell_belegt_max,
            nachher.muell_belegt_max
        );
        // Auf dem Draht: bei null fehlt der Schlüssel, über null trägt er den Wert des Berichts.
        let json = serde_json::to_value(a).expect("serialisierbar");
        match a.entsorgung_gebremst {
            0 => assert!(json.get("entsorgungGebremst").is_none()),
            n => assert_eq!(json["entsorgungGebremst"], n),
        }
        match a.muell_belegt_max {
            0 => assert!(json.get("muellBelegtMax").is_none()),
            n => assert_eq!(json["muellBelegtMax"], n),
        }
    }

    use crate::server::XfadeSeite;
    use crate::server::protocol::{Bandwahl, EffektWahl, Filterwahl, Kurvenwahl};

    /// Die drei Busse eines Laufs: Summe (stereo verschachtelt), Cue-Block, Booth-Block.
    type RestoreBusse = (Vec<f32>, Vec<f32>, Vec<f32>);

    /// Ein Sinus von `hz` und Amplitude 0,15 — der Track für den Spiegel und für den Mixer des Vergleichs.
    fn restore_ton(hz: f32) -> crate::decode::GeteilterTrack {
        restore_ton_mit(hz, 0.15)
    }

    /// Wie [`restore_ton`], mit einer Amplitude nach Wahl (die laute Szene des Limiters nimmt 0,9).
    fn restore_ton_mit(hz: f32, amplitude: f32) -> crate::decode::GeteilterTrack {
        let frames = 96_000usize;
        let mut daten = vec![0.0f32; frames * 2];
        for (i, paar) in daten.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let x = (std::f32::consts::TAU * hz * i as f32 / 48_000.0).sin() * amplitude;
            paar[0] = x;
            paar[1] = x;
        }
        Arc::new(crate::decode::TrackPuffer::fuer_test(
            daten.into_boxed_slice(),
            2,
            48_000,
            frames,
        ))
    }

    /// Setzt jeden hörbaren Parameter des Pults einmal, über das echte Protokoll (`beantworte`): Der Handler prüft,
    /// legt den Befehl in den Ring und trägt den Spiegel ein. Jeder Wert weicht von der Vorgabe ab, und jeder ist in
    /// der Szene unten zu hören (drei Töne auf den Kanälen A, B und C, ein Hall am Master, PFL auf B).
    ///
    /// Der Ring wird nach jedem Befehl geleert (die Befehle landen in `live`), so wie der Callback es tut: Sonst staut er,
    /// und der Sendespeicher hält die letzten absoluten Werte oberhalb seiner Marke zurück.
    fn restore_pult_setzen(
        s: &AppState,
        ring: &mut rtrb::Consumer<AudioBefehl>,
        live: &mut Vec<AudioBefehl>,
    ) {
        let mut sende = |c: Command| {
            let a = beantworte(s, c);
            assert!(
                !matches!(a, Event::Error { .. }),
                "der Handler weist einen Pultbefehl ab: {a:?}"
            );
            while let Some(b) = naechster_audiobefehl(ring) {
                live.push(b);
            }
        };
        let (a, b, c) = (DeckId::A, DeckId::B, DeckId::neu(2).expect("Kanal 3"));
        // Zuerst die Kanalzahl: Alles Weitere setzt je Kanal, und der Insert-Slot prüft sie.
        sende(Command::SetKanaele { id: 1, anzahl: 3 });
        sende(Command::SetDeckTrim {
            id: 2,
            deck: a,
            gain_db: 4.0,
        });
        sende(Command::SetDeckGain {
            id: 3,
            deck: b,
            gain_db: -4.0,
        });
        sende(Command::SetDeckSend {
            id: 4,
            deck: a,
            wert: 0.3,
        });
        sende(Command::SetDeckSend {
            id: 5,
            deck: b,
            wert: 0.8,
        });
        // EQ: Deck A mit gesperrter Mitte und Trennung am oberen Rand — der Ton von 440 Hz fällt dadurch in das untere Band;
        // Deck B mit weicher Kennlinie.
        sende(Command::SetEq {
            id: 6,
            deck: a,
            band: Bandwahl::Mid,
            wert: 0.2,
            isolator: true,
        });
        sende(Command::SetEqTrennung {
            id: 7,
            deck: a,
            tief_hz: 500.0,
            hoch_hz: 8000.0,
        });
        sende(Command::SetEqKennlinie {
            id: 8,
            deck: b,
            boost_db: 9.0,
            cut_db: -12.0,
        });
        sende(Command::SetEq {
            id: 9,
            deck: b,
            band: Bandwahl::Mid,
            wert: 0.3,
            isolator: false,
        });
        sende(Command::SetFilterTyp {
            id: 10,
            deck: b,
            typ: Filterwahl::Lp,
        });
        sende(Command::SetFilter {
            id: 11,
            deck: b,
            stellung: -0.4,
            guete: 1.2,
        });
        sende(Command::SetXfadeSeite {
            id: 12,
            deck: c,
            seite: XfadeSeite::A,
        });
        sende(Command::SetCrossfader {
            id: 13,
            position: 0.4,
            kurve: Kurvenwahl::Club,
            kurve_wert: None,
            cut_in: [0.0, 0.0],
            hamster: false,
        });
        sende(Command::SetKanalEffekt {
            id: 14,
            deck: a,
            typ: EffektWahl::Echo,
            umgangen: false,
            anteil: 0.4,
            beats: 0.5,
            laenge: 0.3,
            daempfung: 0.2,
        });
        sende(Command::SetPitch {
            id: 15,
            deck: a,
            prozent: 8.0,
        });
        sende(Command::SetKeylock {
            id: 16,
            deck: a,
            an: true,
        });
        sende(Command::SetEffekt {
            id: 17,
            typ: EffektWahl::Hall,
            send: 0.5,
            beats: 1.0,
            bpm: 120.0,
            laenge: 0.6,
            daempfung: 0.3,
        });
        sende(Command::SetMasterGain {
            id: 18,
            gain_db: -3.0,
        });
        sende(Command::SetMasterEq {
            id: 19,
            band: Bandwahl::Mid,
            wert: 0.3,
            isolator: false,
        });
        sende(Command::SetMasterFilter {
            id: 20,
            stellung: 0.6,
            guete: 1.0,
            typ: Filterwahl::Sweep,
        });
        sende(Command::SetLimiter { id: 21, stufe: 6 });
        sende(Command::SetMasterAusgang {
            id: 22,
            modus: crate::audio::master::Mastermodus::Saturator,
            drive_db: 12.0,
            qualitaet: crate::audio::master::Masterqualitaet::Standard,
        });
        sende(Command::SetPfl {
            id: 23,
            deck: b,
            an: true,
        });
        sende(Command::SetCueMix { id: 24, wert: 0.3 });
        sende(Command::SetCuePegel {
            id: 25,
            gain_db: -12.0,
        });
        sende(Command::SetBoothPegel {
            id: 26,
            gain_db: -9.0,
        });
    }

    /// (`AudioBefehl` ist nicht `Clone`: Jede Liste wird verbraucht.)
    fn restore_mixer(vorher: Vec<AudioBefehl>, befehle: Vec<AudioBefehl>) -> crate::audio::Mixer {
        let mut m = crate::audio::Mixer::neu(48_000.0);
        m.cue_einschalten();
        m.booth_einschalten();
        for b in vorher.into_iter().chain(befehle) {
            let _ = m.befehl(b);
        }
        for d in [DeckId::A, DeckId::B, DeckId::neu(2).expect("Kanal 3")] {
            let _ = m.befehl(AudioBefehl::DeckPlay(d));
        }
        m
    }

    /// Rendert blockweise (480 Frames) alle drei Busse.
    fn restore_render(m: &mut crate::audio::Mixer, frames: usize) -> RestoreBusse {
        let block = 480usize;
        let (mut aus_alles, mut cue_alles, mut booth_alles) = (Vec::new(), Vec::new(), Vec::new());
        let mut puffer = vec![0.0f32; block * 2];
        let mut cue = vec![0.0f32; block * 2];
        let mut booth = vec![0.0f32; block * 2];
        let mut fertig = 0;
        while fertig < frames {
            let jetzt = block.min(frames - fertig);
            let teil = &mut puffer[..jetzt * 2];
            let cue_teil = &mut cue[..jetzt * 2];
            let booth_teil = &mut booth[..jetzt * 2];
            teil.fill(0.0);
            cue_teil.fill(0.0);
            booth_teil.fill(0.0);
            m.rendere_mit_bussen_ereignissen(teil, 2, Some(cue_teil), Some(booth_teil), None);
            aus_alles.extend_from_slice(teil);
            cue_alles.extend_from_slice(cue_teil);
            booth_alles.extend_from_slice(booth_teil);
            fertig += jetzt;
        }
        (aus_alles, cue_alles, booth_alles)
    }

    /// Der größte Betrag der Differenz zweier Läufe über alle drei Busse, ab Frame `ab`.
    fn restore_abstand(a: &RestoreBusse, b: &RestoreBusse, ab: usize) -> f32 {
        let abstand = |x: &[f32], y: &[f32]| {
            x.iter()
                .zip(y)
                .skip(ab * 2)
                .fold(0.0f32, |m, (p, q)| m.max((p - q).abs()))
        };
        abstand(&a.0, &b.0)
            .max(abstand(&a.1, &b.1))
            .max(abstand(&a.2, &b.2))
    }

    /// Den vollständigen Pultzustand stellt der Neuaufbau nach einem Gerätewechsel her
    /// (`geraetewechsel::momentaufnahme` und `befehle`). Dieser Test fährt genau diesen Weg: Jeder hörbare Parameter
    /// des Pults wird über das echte Protokoll gesetzt (Handler, Ring, Spiegel); die Befehle des Handlers treffen einen
    /// Mixer (der Betriebsweg), die Momentaufnahme des Spiegels und ihre Befehlsliste einen zweiten (der Wiederaufbau).
    /// Nach dem Einschwingen (0,8 s) müssen beide in allen drei Bussen — Summe, Cue, Booth — gleich klingen (bis 1e-6).
    #[test]
    fn die_momentaufnahme_des_pults_ist_vollstaendig_und_jeder_vergessene_parameter_faellt_auf() {
        let (s, mut ring) = zustand_mit_ring(4_096);
        let toene = [
            (DeckId::A, restore_ton(440.0)),
            (DeckId::B, restore_ton(660.0)),
            (DeckId::neu(2).expect("Kanal 3"), restore_ton(880.0)),
        ];
        // Der Spiegel kennt die Tracks (sonst schweigt `deckbefehle`, auch zu Key-Lock und Pitch).
        for (d, t) in &toene {
            s.setze_deck_track(*d, Some(Arc::clone(t)));
        }
        // Betriebsweg: die Befehle des Handlers, hinter den Tracks.
        let mut live = Vec::new();
        restore_pult_setzen(&s, &mut ring, &mut live);
        let laden: Vec<AudioBefehl> = toene
            .iter()
            .map(|(d, t)| AudioBefehl::DeckLade(*d, Arc::clone(t)))
            .collect();
        // Wiederaufbau: die Momentaufnahme des Spiegels und ihre Befehlsliste.
        let auf = crate::server::geraetewechsel::momentaufnahme(&s).expect("Momentaufnahme");
        // Die Liste wird je Lauf neu erzeugt (`befehle` ist rein): `AudioBefehl` ist nicht `Clone`.
        let neue_liste = || crate::server::geraetewechsel::befehle(&auf, 48_000.0);
        let restore = neue_liste();
        let restore_anzahl = restore.len();
        let live_anzahl = live.len();
        // Für die Diagnose: die Befehle als Text (Besitzträger gekürzt — sie tragen ganze Tracks).
        let als_text = |b: &AudioBefehl| match b {
            AudioBefehl::DeckLade(..) | AudioBefehl::Seq(..) | AudioBefehl::SeqDeckSetzen(..) => {
                "<Besitz>".to_string()
            }
            _ => format!("{b:?}"),
        };
        let live_text: Vec<String> = live.iter().map(als_text).collect();
        let restore_text: Vec<String> = restore.iter().map(als_text).collect();

        let frames = 72_000;
        let ab = 38_400;
        let mut live_mixer = restore_mixer(laden, live);
        let betrieb = restore_render(&mut live_mixer, frames);
        let mut restore_mixer_voll = restore_mixer(Vec::new(), restore);
        let wieder = restore_render(&mut restore_mixer_voll, frames);
        let abstand = restore_abstand(&betrieb, &wieder, ab);
        if abstand > 1e-6 {
            // Die Befehle des Betriebswegs und, zu denselben Arten, die des Wiederaufbaus — das Auge findet den Unterschied.
            let arten: Vec<&str> = live_text
                .iter()
                .map(|s| s.split(['(', ' ']).next().unwrap_or(""))
                .collect();
            for s in &live_text {
                eprintln!("RESTORE-01 Betrieb:      {s}");
            }
            for s in &restore_text {
                if arten.contains(&s.split(['(', ' ']).next().unwrap_or("")) {
                    eprintln!("RESTORE-01 Wiederaufbau: {s}");
                }
            }
        }
        let rms: f32 = (betrieb.0.iter().skip(ab * 2).map(|x| x * x).sum::<f32>()
            / (betrieb.0.len() - ab * 2) as f32)
            .sqrt();
        eprintln!(
            "RESTORE-01: Betriebsweg gegen Wiederaufbau, größter Abstand ab 0,8 s {abstand:.2e} (Effektivwert der Summe {rms:.4}, {live_anzahl} Befehle des Handlers, {restore_anzahl} der Momentaufnahme)"
        );
        assert!(
            rms > 0.01,
            "die Szene klingt nicht (Effektivwert {rms}) — 'gleich' wäre eine Aussage über Stille"
        );
        assert!(
            abstand <= 1e-6,
            "Betriebsweg und Wiederaufbau klingen verschieden (Abstand {abstand:.2e}): ein Parameter fehlt oder weicht ab"
        );

        type Wahl = fn(&AudioBefehl) -> bool;
        let gruppen: [(&str, Wahl); 22] = [
            ("Kanalzahl", |b| matches!(b, AudioBefehl::KanaeleSetzen(_))),
            ("Trim", |b| matches!(b, AudioBefehl::DeckTrimDb(..))),
            ("Kanalfader", |b| matches!(b, AudioBefehl::DeckGainDb(..))),
            ("EQ-Bänder", |b| matches!(b, AudioBefehl::DeckEqGain(..))),
            ("EQ-Trennung", |b| {
                matches!(b, AudioBefehl::DeckEqTrennung(..))
            }),
            ("Filter-Stellung", |b| {
                matches!(b, AudioBefehl::DeckFilter(..))
            }),
            ("Filter-Art", |b| {
                matches!(b, AudioBefehl::DeckFilterTyp(..))
            }),
            ("Crossfader", |b| {
                matches!(b, AudioBefehl::Crossfader { .. })
            }),
            ("Crossfader-Seite", |b| {
                matches!(b, AudioBefehl::XfadeSeite(..))
            }),
            ("Sends", |b| matches!(b, AudioBefehl::DeckSendGain(..))),
            ("Inserts", |b| {
                matches!(b, AudioBefehl::KanalEffektSetzen { .. })
            }),
            ("Summenregler", |b| {
                matches!(b, AudioBefehl::MasterGainDb(_))
            }),
            ("Master-Isolator", |b| {
                matches!(b, AudioBefehl::MasterEqGain(..))
            }),
            ("Master-Filter", |b| {
                matches!(b, AudioBefehl::MasterFilter(..))
            }),
            ("Master-Modus und Drive", |b| {
                matches!(b, AudioBefehl::MasterAusgang(..))
            }),
            ("FX-Slot", |b| matches!(b, AudioBefehl::EffektSetzen { .. })),
            ("Key-Lock", |b| matches!(b, AudioBefehl::DeckKeylock(..))),
            ("Tempo", |b| matches!(b, AudioBefehl::DeckPitch(..))),
            ("PFL", |b| matches!(b, AudioBefehl::Pfl(..))),
            ("Cue/Master", |b| matches!(b, AudioBefehl::CueMix(_))),
            ("Kopfhörerpegel", |b| matches!(b, AudioBefehl::CuePegel(_))),
            ("Booth-Pegel", |b| matches!(b, AudioBefehl::BoothPegel(_))),
        ];
        let mut verfehlt = Vec::new();
        for (name, wahl) in gruppen {
            let anzahl = neue_liste().iter().filter(|b| wahl(b)).count();
            if anzahl == 0 {
                verfehlt.push(format!(
                    "{name}: die Liste des Wiederaufbaus enthält den Befehl gar nicht"
                ));
                continue;
            }
            let ohne: Vec<AudioBefehl> = neue_liste().into_iter().filter(|b| !wahl(b)).collect();
            let mut m = restore_mixer(Vec::new(), ohne);
            let lauf = restore_render(&mut m, frames);
            let a = restore_abstand(&betrieb, &lauf, ab);
            eprintln!("RESTORE-01 Mutante „{name}“ ({anzahl} Befehle fehlen): Abstand {a:.2e}");
            if a <= 1e-4 {
                verfehlt.push(format!(
                    "{name}: ohne diesen Parameter klingt es gleich ({a:.2e}) — die Szene misst ihn nicht"
                ));
            }
        }
        assert!(
            verfehlt.is_empty(),
            "Mutanten, die der Test nicht findet: {verfehlt:?}"
        );
    }

    /// Die Szene des großen Tests ist leise. Hier ist es dieselbe Szene — alle 26 Pultbefehle von Hand gesetzt, damit
    /// nichts auf einem Standardwert stehen bleibt, den der Mixer und die Mischung verschieden führen könnten —, nur
    /// sechsmal so laut (Amplitude 0,9).
    #[test]
    fn die_momentaufnahme_nennt_auch_den_limiter_in_einer_lauten_szene() {
        let (s, mut ring) = zustand_mit_ring(4_096);
        let toene = [
            (DeckId::A, restore_ton_mit(440.0, 0.9)),
            (DeckId::B, restore_ton_mit(660.0, 0.9)),
            (
                DeckId::neu(2).expect("Kanal 3"),
                restore_ton_mit(880.0, 0.9),
            ),
        ];
        for (d, t) in &toene {
            s.setze_deck_track(*d, Some(Arc::clone(t)));
        }
        let mut live = Vec::new();
        restore_pult_setzen(&s, &mut ring, &mut live);
        let laden: Vec<AudioBefehl> = toene
            .iter()
            .map(|(d, t)| AudioBefehl::DeckLade(*d, Arc::clone(t)))
            .collect();
        let auf = crate::server::geraetewechsel::momentaufnahme(&s).expect("Momentaufnahme");
        let neue_liste = || crate::server::geraetewechsel::befehle(&auf, 48_000.0);
        assert!(
            neue_liste()
                .iter()
                .any(|b| matches!(b, AudioBefehl::LimiterSetzen(6))),
            "die Liste des Wiederaufbaus enthält LimiterSetzen(6) nicht"
        );
        let frames = 72_000;
        let ab = 38_400;
        let mut betrieb_mixer = restore_mixer(laden, live);
        let betrieb = restore_render(&mut betrieb_mixer, frames);
        let mut wieder_mixer = restore_mixer(Vec::new(), neue_liste());
        let wieder = restore_render(&mut wieder_mixer, frames);
        let ohne: Vec<AudioBefehl> = neue_liste()
            .into_iter()
            .filter(|b| !matches!(b, AudioBefehl::LimiterSetzen(_)))
            .collect();
        let mut ohne_mixer = restore_mixer(Vec::new(), ohne);
        let ohne_limiter = restore_render(&mut ohne_mixer, frames);
        let abstand = restore_abstand(&betrieb, &wieder, ab);
        let mutante = restore_abstand(&betrieb, &ohne_limiter, ab);
        let rms: f32 = (betrieb.0.iter().skip(ab * 2).map(|x| x * x).sum::<f32>()
            / (betrieb.0.len() - ab * 2) as f32)
            .sqrt();
        let spitze = |b: &RestoreBusse| b.0.iter().skip(ab * 2).fold(0.0f32, |m, x| m.max(x.abs()));
        eprintln!(
            "RESTORE-01 Limiter (laute Szene): Betriebsweg gegen Wiederaufbau {abstand:.2e}, ohne den Befehl {mutante:.2e} (Effektivwert der Summe {rms:.4}; Spitzen: Betrieb {:.3}, Wiederaufbau {:.3}, ohne Limiter {:.3})",
            spitze(&betrieb),
            spitze(&wieder),
            spitze(&ohne_limiter)
        );
        assert!(rms > 0.01, "die Szene klingt nicht (Effektivwert {rms})");
        assert!(
            abstand <= 1e-6,
            "Betriebsweg und Wiederaufbau klingen verschieden (Abstand {abstand:.2e}): der Limiter fehlt oder weicht ab"
        );
        assert!(
            mutante > 1e-4,
            "ohne LimiterSetzen klingt es gleich ({mutante:.2e}) — die laute Szene misst den Limiter nicht"
        );
    }

    /// Der Test prüft, dass auch der Vorverstärker des Mithörens in der Momentaufnahme steht. `MikroWege` lässt sich hier
    /// nicht prüfen: Es braucht einen Ring und ein Eingangsgerät.
    #[test]
    fn die_momentaufnahme_nennt_auch_den_vorverstaerker_des_mithoerens() {
        let (s, _ring) = zustand_mit_ring(4_096);
        s.setze_mithoer_gain(-9.0).expect("Mithör-Pegel gesetzt");
        let auf = crate::server::geraetewechsel::momentaufnahme(&s).expect("Momentaufnahme");
        let liste = crate::server::geraetewechsel::befehle(&auf, 48_000.0);
        let faktor = crate::audio::dsp::db_zu_linear(-9.0);
        assert!(
            liste
                .iter()
                .any(|b| matches!(b, AudioBefehl::MikroGain(f) if (*f - faktor).abs() < 1e-6)),
            "MikroGain fehlt im Wiederaufbau"
        );
    }

    fn i8_ok(ereignis: Event) {
        assert!(matches!(ereignis, Event::Ok { .. }), "{ereignis:?}");
    }

    #[test]
    fn i8_settings_spiegelt_deck_mono_und_mithoeren_aus_dem_kanonischen_stand() {
        let (s, _ring) = zustand_mit_ring(64);
        let vorher = s.mischung_stand();
        s.setze_deck_inhalt(DeckId::B, super::super::protocol::Deckinhalt::Sequenzer);
        i8_ok(beantworte(&s, Command::SetMonoVorschau { id: 1, an: true }));
        i8_ok(beantworte(
            &s,
            Command::SetMicGain {
                id: 2,
                gain_db: -19.0,
            },
        ));
        let (m, stand, _) = s.mischung_mit_urhebern(vorher);
        assert_eq!(stand, vorher.wrapping_add(3));
        let draht = serde_json::to_value(beantworte(&s, Command::GetSettings { id: 3 }))
            .expect("Settings-Draht");
        assert_eq!(draht["mischung"], serde_json::to_value(m).unwrap());
        assert_eq!(draht["mischung"]["deckInhalt"][1], "sequenzer");
        assert_eq!(draht["mischung"]["monoVorschau"], true);
        assert_eq!(draht["mischung"]["mithoeren"]["db"], -19.0);
        assert_eq!(draht["mischung"]["mithoeren"]["anlage"], false);
        assert!(
            draht["mischung"]["mithoeren"]
                .get("ringUebergeben")
                .is_none()
        );
        let auf = crate::server::geraetewechsel::momentaufnahme(&s).expect("Momentaufnahme");
        assert!(
            auf.mono_vorschau,
            "Der noch nicht gelesene Ring verliert keinen Mono-Wunsch"
        );
        assert_eq!(auf.deck_inhalt, m.deck_inhalt);
        assert_eq!(auf.mithoeren.db, m.mithoeren.db);
    }

    /// Hörpegel und „Satt“ stehen im Spiegel, im Ring und in der Folge für einen neuen Ausgang.
    #[test]
    fn hoerpegel_und_satt_ueberstehen_den_geraetewechsel() {
        let (s, mut ring) = zustand_mit_ring(64);
        i8_ok(beantworte(&s, Command::SetSatt { id: 1, an: true }));
        i8_ok(beantworte(
            &s,
            Command::SeqGain {
                id: 2,
                gain_db: -27.5,
                seq_deck: None,
            },
        ));
        assert!(matches!(
            naechster_audiobefehl(&mut ring),
            Some(AudioBefehl::Satt(true))
        ));
        let m = s.mischung();
        assert_eq!((m.satt, m.seq_gain_db), (true, -27.5));
        let auf = crate::server::geraetewechsel::momentaufnahme(&s).expect("Momentaufnahme");
        let folge = crate::server::geraetewechsel::befehle(&auf, 48_000.0);
        assert!(folge.iter().any(|b| matches!(b, AudioBefehl::Satt(true))));
        assert!(folge.iter().any(|b| matches!(
            b,
            AudioBefehl::Seq(Seqadresse::Global, SeqBefehl::GainDb(db)) if *db == -27.5
        )));
    }

    #[test]
    fn i8_abgelehnter_mono_befehl_veraendert_weder_spiegel_noch_revision() {
        let (s, _ring) = zustand_mit_ring(8);
        i8_ok(beantworte(&s, Command::SetMonoVorschau { id: 1, an: true }));
        while s
            .audio()
            .as_ref()
            .expect("Audio")
            .sende(AudioBefehl::MonoVorschau(true))
        {}
        let vorher = s.mischung();
        let stand = s.mischung_stand();
        assert!(matches!(
            beantworte(&s, Command::SetMonoVorschau { id: 2, an: false }),
            Event::Error { .. }
        ));
        assert_eq!(s.mischung(), vorher);
        assert_eq!(s.mischung_stand(), stand);
    }

    /// Der Zustand eines Decks A für die Szenen des Laufwunsches: ein geladener Track, die Telemetrie des Callbacks (`laeuft`,
    /// `am_ende`), und der Ring, in dem die Befehle des Handlers liegen bleiben (der Rückstau: der Callback liest nicht).
    fn lauf_szene(laeuft: bool, am_ende: bool) -> (Arc<AppState>, rtrb::Consumer<AudioBefehl>) {
        let (s, ring) = zustand_mit_ring(64);
        s.setze_deck_track(DeckId::A, Some(restore_ton(440.0)));
        let t = s.audio();
        let kopf = &t.as_ref().expect("Audio").telemetrie().decks[0];
        kopf.laeuft
            .store(laeuft, std::sync::atomic::Ordering::Relaxed);
        kopf.am_ende
            .store(am_ende, std::sync::atomic::Ordering::Relaxed);
        drop(t);
        (s, ring)
    }

    /// `gestellt` des Decks A, wie es auf dem Draht steht.
    fn rest_wer_gestellt(s: &AppState) -> serde_json::Value {
        serde_json::to_value(&s.status().expect("Bericht").decks[0]).expect("JSON")["gestellt"]
            .clone()
    }

    /// Szene des Cue-Knopfs: Deck A mit dem 2-s-Ton bei 48 kHz, Telemetrie `laeuft` und `position`.
    fn cue_szene_stelle(s: &AppState, laeuft: bool, frame: u64) {
        use std::sync::atomic::Ordering::Relaxed;
        let t = s.audio();
        let kopf = &t.as_ref().expect("Audio").telemetrie().decks[0];
        kopf.hat_track.store(true, Relaxed);
        kopf.rate.store(48_000, Relaxed);
        kopf.frames.store(96_000, Relaxed);
        kopf.laeuft.store(laeuft, Relaxed);
        kopf.position.store(frame, Relaxed);
    }

    fn cue_szene_ring(ring: &mut rtrb::Consumer<AudioBefehl>) -> Vec<String> {
        std::iter::from_fn(|| naechster_audiobefehl(ring))
            .map(|b| format!("{b:?}"))
            .collect()
    }

    /// Der Laufwunsch eines noch nicht angewandten Plays gilt (der Ring wird hier nie gelesen) — ein Druck danach
    /// springt zurück.
    #[test]
    fn cue_knopf_setzt_springt_haelt_und_laesst_los() {
        let a = DeckId::A;
        let (s, mut ring) = lauf_szene(false, false);
        let ok = |e: Event| assert!(matches!(e, Event::Ok { .. }), "{e:?}");
        let cue = |id: u32, gedrueckt: bool| Command::Cue {
            id,
            deck: a,
            gedrueckt,
        };
        let deck_json = |s: &AppState| {
            serde_json::to_value(&s.status().expect("Bericht").decks[0]).expect("JSON")
        };

        // 1. Laufend, kein Cue-Punkt: der Druck ist genau `stop`.
        cue_szene_stelle(&s, true, 60_000);
        ok(beantworte(&s, cue(1, true)));
        assert_eq!(cue_szene_ring(&mut ring), ["DeckStop(DeckId(0))"]);
        let j = deck_json(&s);
        assert!(
            j.get("cueS").is_none() && j.get("cueHaelt").is_none(),
            "{j}"
        );
        // Loslassen ohne Halten: nichts im Ring.
        ok(beantworte(&s, cue(2, false)));
        assert!(cue_szene_ring(&mut ring).is_empty());

        // 2. Steht bei 0,5 s: Der Druck setzt den Cue-Punkt, ohne Befehl für den Callback.
        cue_szene_stelle(&s, false, 24_000);
        ok(beantworte(&s, cue(3, true)));
        assert!(cue_szene_ring(&mut ring).is_empty());
        assert_eq!(s.cue_punkt(a), Some(0.5));
        ok(beantworte(&s, cue(4, false)));
        assert!(cue_szene_ring(&mut ring).is_empty());

        // 3. Steht auf dem Cue-Punkt: spielt, solange gehalten; Loslassen springt zurück und hält an.
        ok(beantworte(&s, cue(5, true)));
        assert_eq!(cue_szene_ring(&mut ring), ["DeckPlay(DeckId(0))"]);
        let j = deck_json(&s);
        assert_eq!(j["cueS"], serde_json::json!(0.5));
        assert_eq!(j["cueHaelt"], serde_json::json!(true));
        cue_szene_stelle(&s, true, 30_000);
        ok(beantworte(&s, cue(6, false)));
        assert_eq!(cue_szene_ring(&mut ring), ["DeckStopBei(DeckId(0), 24000)"]);
        assert!(!s.cue_haelt(a));

        // 4. Laufend bei 1,5 s: Druck springt an den Cue-Punkt und hält an; der Punkt bleibt.
        cue_szene_stelle(&s, true, 72_000);
        ok(beantworte(&s, Command::Play { id: 7, deck: a }));
        assert_eq!(cue_szene_ring(&mut ring), ["DeckPlay(DeckId(0))"]);
        ok(beantworte(&s, cue(8, true)));
        assert_eq!(cue_szene_ring(&mut ring), ["DeckStopBei(DeckId(0), 24000)"]);
        assert_eq!(s.cue_punkt(a), Some(0.5));

        // 5. Der Laufwunsch des noch nicht angewandten Plays gilt, auch wenn die Telemetrie „steht“ meldet: Ohne den
        //    Wunsch hätte dieser Druck den Cue-Punkt auf 1,0 s gesetzt.
        ok(beantworte(&s, Command::Play { id: 9, deck: a }));
        cue_szene_ring(&mut ring);
        cue_szene_stelle(&s, false, 48_000);
        ok(beantworte(&s, cue(10, true)));
        assert_eq!(cue_szene_ring(&mut ring), ["DeckStopBei(DeckId(0), 24000)"]);
        assert_eq!(s.cue_punkt(a), Some(0.5));
    }

    /// Der Abriss einer anderen Sitzung lässt nichts los, und ohne Halten geschieht nichts. Kontrolle ohne
    /// `cue_loslassen` im Abrissweg: Nach dem Abriss liegt nichts im Ring, `cueHaelt` bleibt, das Deck spielt
    /// weiter.
    #[tokio::test]
    async fn cue_halten_endet_mit_dem_verbindungsabriss() {
        use crate::server::urheber::als_sitzung;
        let a = DeckId::A;
        let (s, mut ring) = lauf_szene(false, false);
        let cue = |gedrueckt: bool| Command::Cue {
            id: 1,
            deck: a,
            gedrueckt,
        };
        // Sitzung 7 setzt den Punkt bei 0,5 s und hält.
        cue_szene_stelle(&s, false, 24_000);
        als_sitzung(7, async {
            assert!(matches!(beantworte(&s, cue(true)), Event::Ok { .. }));
            assert!(matches!(beantworte(&s, cue(true)), Event::Ok { .. }));
        })
        .await;
        assert_eq!(cue_szene_ring(&mut ring), ["DeckPlay(DeckId(0))"]);
        assert!(s.cue_haelt(a));
        assert_eq!(s.cue_gehalten_von(7), vec![a]);
        assert!(s.cue_gehalten_von(8).is_empty());
        assert!(s.cue_gehalten_von(0).is_empty());
        cue_szene_stelle(&s, true, 40_000);

        // Sitzung 8 reisst ab: Sie hält nichts, nichts geschieht.
        assert_eq!(als_sitzung(8, cue_loslassen(&s, 8, 1)).await, 0);
        assert!(cue_szene_ring(&mut ring).is_empty());
        assert!(s.cue_haelt(a));

        // Sitzung 7 reisst ab: Rücksprung an 0,5 s und Halt, das Halten ist vorbei.
        assert_eq!(als_sitzung(7, cue_loslassen(&s, 7, 1)).await, 0);
        assert_eq!(cue_szene_ring(&mut ring), ["DeckStopBei(DeckId(0), 24000)"]);
        assert!(!s.cue_haelt(a));
        assert!(s.cue_gehalten_von(7).is_empty());
        assert_eq!(als_sitzung(7, cue_loslassen(&s, 7, 1)).await, 0);
        assert!(
            cue_szene_ring(&mut ring).is_empty(),
            "ein zweiter Abriss tut nichts"
        );

        // Ein Play einer anderen Sitzung beendet das Halten: Der Abriss der haltenden lässt das Deck dann laufen.
        cue_szene_stelle(&s, false, 24_000);
        als_sitzung(7, async {
            assert!(matches!(beantworte(&s, cue(true)), Event::Ok { .. }));
        })
        .await;
        assert_eq!(cue_szene_ring(&mut ring), ["DeckPlay(DeckId(0))"]);
        als_sitzung(8, async {
            assert!(matches!(
                beantworte(&s, Command::Play { id: 2, deck: a }),
                Event::Ok { .. }
            ));
        })
        .await;
        cue_szene_ring(&mut ring);
        assert!(s.cue_gehalten_von(7).is_empty());
        assert_eq!(als_sitzung(7, cue_loslassen(&s, 7, 1)).await, 0);
        assert!(cue_szene_ring(&mut ring).is_empty());
    }

    #[tokio::test]
    async fn griff_drop_landet_nur_auf_wunsch() {
        use crate::audio::{Griff, GriffDruck, GriffOrt, GriffStart};
        use crate::server::urheber::als_sitzung;
        let (s, mut ring) = zustand_mit_ring(16);
        let letzter = |ring: &mut rtrb::Consumer<AudioBefehl>| {
            std::iter::from_fn(|| naechster_audiobefehl(ring)).last()
        };
        let befehl = |json: &str| serde_json::from_str::<Command>(json).expect("Befehl");
        als_sitzung(7, async {
            let halten = r#"{"type":"griffHalten","id":1,"ort":"studio","griff":"drop","an":true,"start":"takt"}"#;
            assert!(matches!(beantworte(&s, befehl(halten)), Event::Ok { .. }));
        })
        .await;
        assert!(matches!(
            letzter(&mut ring),
            Some(AudioBefehl::GriffDruecken(
                GriffOrt::Studio,
                GriffDruck {
                    griff: Griff::Drop,
                    start: GriffStart::Sofort,
                    ..
                }
            ))
        ));
        let landen = r#"{"type":"griffLoesen","id":2,"ort":"studio","griff":"drop","landen":true}"#;
        assert!(matches!(beantworte(&s, befehl(landen)), Event::Ok { .. }));
        assert!(matches!(
            letzter(&mut ring),
            Some(AudioBefehl::GriffDruecken(
                GriffOrt::Studio,
                GriffDruck {
                    griff: Griff::Drop,
                    start: GriffStart::Takt,
                    ..
                }
            ))
        ));
        let abbruch = r#"{"type":"griffLoesen","id":3,"ort":"studio","griff":"drop"}"#;
        assert!(matches!(beantworte(&s, befehl(abbruch)), Event::Ok { .. }));
        let ist_abbruch = |b: Option<AudioBefehl>| {
            matches!(
                b,
                Some(AudioBefehl::GriffLoesen(
                    Some(GriffOrt::Studio),
                    Some(Griff::Drop)
                ))
            )
        };
        assert!(ist_abbruch(letzter(&mut ring)));
        assert_eq!(als_sitzung(7, griffe_loslassen(&s, 7, 1)).await, 0);
        assert!(ist_abbruch(letzter(&mut ring)), "der Abriss bricht ab");
        for falsch in [
            r#"{"type":"griffLoesen","id":4,"ort":"studio","griff":"stottern8","landen":true}"#,
            r#"{"type":"griffLoesen","id":5,"griff":"drop","landen":true}"#,
            r#"{"type":"griffLoesen","id":6,"ort":"studio","landen":true}"#,
        ] {
            assert!(matches!(
                beantworte(&s, befehl(falsch)),
                Event::Error {
                    code: ErrorCode::BadRequest,
                    ..
                }
            ));
        }
        assert!(letzter(&mut ring).is_none());
    }

    /// Meldet der Bericht noch den alten Track (der Load liegt im Ring), wäre seine Position keine Stelle im neuen — und
    /// der priorisierte Rücksprung überholte die Ladung. Kontrolle: derselbe Druck am angekommenen Track setzt den
    /// Punkt.
    #[test]
    fn cue_wartet_auf_den_angenommenen_load() {
        use std::sync::atomic::Ordering::Relaxed;
        let a = DeckId::A;
        let (s, mut ring) = lauf_szene(false, false);
        let cue = |id: u32, gedrueckt: bool| Command::Cue {
            id,
            deck: a,
            gedrueckt,
        };
        // Der angenommene Load: der 2-s-Ton bei 48 kHz (wie `restore_ton`).
        let generation = s.neue_deck_generation(a);
        s.setze_track_info(
            a,
            Some(TrackInfo {
                generation,
                tempo_quelle: None,
                name: "ton.wav".into(),
                dauer_s: 2.0,
                abtastrate: 48_000,
                kanaele: 2,
                frames: 96_000,
                enc_delay: 0,
                enc_padding: 0,
                ladedauer_ms: 0,
                speicher_mib: 0.7,
                wellenform_url: format!("/wellenform/{}?v={generation}", a.kurz()),
                wellenform_stride: 128,
                wellenform_buckets: 750,
                wellenform_ms: 0,
                analyse: None,
                analyse_fenster_s: None,
                dekodier_hinweis: None,
            }),
        );
        cue_szene_stelle(&s, false, 24_000);
        // Der Callback meldet noch einen anderen Track (1 s statt der angenommenen 2 s).
        {
            let t = s.audio();
            t.as_ref().expect("Audio").telemetrie().decks[0]
                .frames
                .store(48_000, Relaxed);
        }
        let e = beantworte(&s, cue(1, true));
        assert!(
            matches!(
                e,
                Event::Error {
                    code: ErrorCode::Verworfen,
                    ..
                }
            ),
            "{e:?}"
        );
        assert_eq!(s.cue_punkt(a), None, "kein Punkt aus dem alten Track");
        assert!(cue_szene_ring(&mut ring).is_empty());
        // Kontrolle: angekommen, derselbe Druck setzt den Punkt.
        cue_szene_stelle(&s, false, 24_000);
        assert!(matches!(beantworte(&s, cue(2, true)), Event::Ok { .. }));
        assert_eq!(s.cue_punkt(a), Some(0.5));
        // Im Lauf mit Punkt und wieder unterwegs: kein Rücksprung an den Punkt.
        cue_szene_stelle(&s, true, 60_000);
        {
            let t = s.audio();
            t.as_ref().expect("Audio").telemetrie().decks[0]
                .frames
                .store(48_000, Relaxed);
        }
        let e = beantworte(&s, cue(3, true));
        assert!(
            matches!(
                e,
                Event::Error {
                    code: ErrorCode::Verworfen,
                    ..
                }
            ),
            "{e:?}"
        );
        assert!(cue_szene_ring(&mut ring).is_empty());
    }

    #[test]
    fn cue_knopf_play_waehrend_des_haltens_und_trackwechsel() {
        let a = DeckId::A;
        let (s, mut ring) = lauf_szene(false, false);
        let ok = |e: Event| assert!(matches!(e, Event::Ok { .. }), "{e:?}");
        let cue = |id: u32, gedrueckt: bool| Command::Cue {
            id,
            deck: a,
            gedrueckt,
        };
        s.setze_cue_punkt(a, Some(0.25));
        cue_szene_stelle(&s, false, 12_000);
        ok(beantworte(&s, cue(1, true)));
        assert_eq!(cue_szene_ring(&mut ring), ["DeckPlay(DeckId(0))"]);
        assert!(s.cue_haelt(a));
        ok(beantworte(&s, Command::Play { id: 2, deck: a }));
        assert!(!s.cue_haelt(a), "Play beendet das Halten");
        cue_szene_ring(&mut ring);
        ok(beantworte(&s, cue(3, false)));
        assert!(
            cue_szene_ring(&mut ring).is_empty(),
            "nach Play springt das Loslassen nicht zurück"
        );

        // Kontrolle: ohne Play springt dasselbe Loslassen zurück.
        cue_szene_stelle(&s, false, 12_000);
        ok(beantworte(&s, Command::Pause { id: 4, deck: a }));
        cue_szene_ring(&mut ring);
        // Nach dem Pause-Wunsch steht das Deck auf dem Punkt: Druck spielt, Loslassen springt zurück.
        ok(beantworte(&s, cue(5, true)));
        assert_eq!(cue_szene_ring(&mut ring), ["DeckPlay(DeckId(0))"]);
        ok(beantworte(&s, cue(6, false)));
        assert_eq!(cue_szene_ring(&mut ring), ["DeckStopBei(DeckId(0), 12000)"]);

        // Ein Trackwechsel räumt Punkt und Halten.
        ok(beantworte(&s, cue(7, true)));
        assert!(s.cue_haelt(a));
        s.loesche_hotcues(a);
        assert_eq!(s.cue_punkt(a), None);
        assert!(!s.cue_haelt(a));

        // Ohne Track: ein Druck ist ein Fehler mit Satz, ein Loslassen ohne Halten nicht.
        let (leer, _ring) = zustand_mit_ring(8);
        assert!(matches!(
            beantworte(&leer, cue(8, true)),
            Event::Error { .. }
        ));
        ok(beantworte(&leer, cue(9, false)));
    }

    #[test]
    fn rest_wer_der_deckbericht_nennt_wer_gestellt_hat() {
        use crate::server::urheber::{self, Urheber};
        use serde_json::json;
        let a = DeckId::A;
        let (s, _ring) = lauf_szene(false, false);
        assert_eq!(
            rest_wer_gestellt(&s),
            json!({}),
            "niemand hat gestellt: ein leeres Objekt, kein fehlendes Feld"
        );
        let ok = |e: Event| assert!(matches!(e, Event::Ok { .. }), "{e:?}");
        ok(urheber::als(Urheber::Sitzung(7), || {
            beantworte(&s, Command::Play { id: 1, deck: a })
        }));
        ok(urheber::als(Urheber::Sitzung(3), || {
            beantworte(
                &s,
                Command::SetPitch {
                    id: 2,
                    deck: a,
                    prozent: 4.0,
                },
            )
        }));
        let g = rest_wer_gestellt(&s);
        assert_eq!(g["lauf"], json!({ "von": 7, "nr": 1 }));
        assert_eq!(g["tempo"], json!({ "von": 3, "nr": 1 }));
        assert!(
            g.get("sprung").is_none() && g.get("schleife").is_none(),
            "{g}"
        );

        // Stop hält an und spult zurück: Lauf und Sprung tragen den Urheber.
        ok(urheber::als(Urheber::Sitzung(3), || {
            beantworte(&s, Command::Stop { id: 3, deck: a })
        }));
        let g = rest_wer_gestellt(&s);
        assert_eq!(g["lauf"], json!({ "von": 3, "nr": 2 }));
        assert_eq!(g["sprung"], json!({ "von": 3, "nr": 1 }));

        // Ein abgewiesener Befehl hat nichts gestellt.
        let abgewiesen = urheber::als(Urheber::Sitzung(9), || {
            beantworte(
                &s,
                Command::Seek {
                    id: 4,
                    deck: a,
                    position_s: -1.0,
                },
            )
        });
        assert!(matches!(abgewiesen, Event::Error { .. }), "{abgewiesen:?}");
        assert_eq!(
            rest_wer_gestellt(&s)["sprung"],
            json!({ "von": 3, "nr": 1 })
        );

        // Ohne ausgewiesenen Handelnden behauptet die Engine nichts.
        ok(beantworte(&s, Command::Pause { id: 5, deck: a }));
        assert_eq!(
            rest_wer_gestellt(&s)["lauf"],
            json!({ "von": "unbekannt", "nr": 3, "sitzung": 3, "sitzungNr": 2 })
        );
        // Der Wächter weist sich als Engine aus: Was er am Tempo stellt, trägt ihren Namen.
        urheber::als(Urheber::Engine, || s.setze_deck_pitch_ziel(a, 1.05));
        assert_eq!(
            rest_wer_gestellt(&s)["tempo"],
            json!({ "von": "engine", "nr": 2, "sitzung": 3, "sitzungNr": 1 })
        );
    }

    /// Ob das Deck von selbst angehalten hat, liest der Steuerpfad an dem ab, was der
    /// Callback ohnehin veröffentlicht.
    #[test]
    fn rest_wer_was_die_engine_selbst_anhaelt_heisst_engine() {
        use crate::server::urheber::{self, Urheber};
        use serde_json::json;
        use std::sync::atomic::Ordering;
        let a = DeckId::A;
        let (s, _ring) = lauf_szene(false, false);
        // Was der Callback veröffentlicht: Lauf, Ende und die Nummer des zuletzt angewendeten Transportbefehls.
        let callback = |laeuft: bool, am_ende: bool, angewendet: u64| {
            let griff = s.audio();
            let k = &griff.as_ref().expect("Audio").telemetrie().decks[0];
            k.hat_track.store(true, Ordering::Relaxed);
            k.laeuft.store(laeuft, Ordering::Relaxed);
            k.am_ende.store(am_ende, Ordering::Relaxed);
            k.transport_angewendet.store(angewendet, Ordering::Release);
        };
        callback(false, false, 0);
        let ok = |e: Event| assert!(matches!(e, Event::Ok { .. }), "{e:?}");
        ok(urheber::als(Urheber::Sitzung(7), || {
            beantworte(&s, Command::Play { id: 1, deck: a })
        }));
        // Der Callback hat das Play noch nicht angewendet: Das Deck steht, aber niemand hat angehalten.
        assert_eq!(rest_wer_gestellt(&s)["lauf"], json!({ "von": 7, "nr": 1 }));
        // Angewendet, das Deck läuft.
        callback(true, false, 1);
        assert_eq!(rest_wer_gestellt(&s)["lauf"], json!({ "von": 7, "nr": 1 }));
        // Der Track endet: Die Engine hält an, kein Befehl.
        callback(false, true, 1);
        let engine = json!({ "von": "engine", "nr": 2, "sitzung": 7, "sitzungNr": 1 });
        assert_eq!(rest_wer_gestellt(&s)["lauf"], engine);
        // Jeder weitere Bericht zählt dieselbe Beobachtung nicht noch einmal.
        assert_eq!(rest_wer_gestellt(&s)["lauf"], engine);

        // Kontrolle: Hält eine Verbindung an, ist es keine Selbsthandlung der Engine — auch nicht, nachdem der
        // Callback die Pause angewendet hat.
        ok(urheber::als(Urheber::Sitzung(7), || {
            beantworte(&s, Command::Play { id: 2, deck: a })
        }));
        callback(true, false, 2);
        ok(urheber::als(Urheber::Sitzung(3), || {
            beantworte(&s, Command::Pause { id: 3, deck: a })
        }));
        callback(false, false, 3);
        assert_eq!(rest_wer_gestellt(&s)["lauf"], json!({ "von": 3, "nr": 4 }));
    }

    #[test]
    fn rest_wer_die_mischung_nennt_wer_gestellt_hat_und_der_bericht_die_absagen() {
        use crate::server::urheber::{self, Urheber};
        use serde_json::json;
        let (s, _ring) = zustand_mit_ring(64);
        let vorher = s.mischung_stand();
        urheber::als(Urheber::Sitzung(4), || {
            s.spiegle(|m| m.deck_gain_db[0] = -3.0)
        });
        urheber::als(Urheber::Sitzung(9), || {
            s.spiegle(|m| m.deck_gain_db[1] = -6.0)
        });
        let ereignis = |gesendet: u32| {
            let (mischung, stand, gestellt_von) = s.mischung_mit_urhebern(gesendet);
            (
                serde_json::to_value(Event::MischungGeaendert {
                    mischung,
                    gestellt_von,
                })
                .expect("JSON"),
                stand,
            )
        };
        let (draht, stand) = ereignis(vorher);
        assert_eq!(draht["type"], "mischungGeaendert");
        assert_eq!(stand, vorher.wrapping_add(2));
        assert_eq!(
            draht["gestelltVon"],
            json!([4, 9]),
            "zwei Verbindungen in einem Statustakt: beide, in der Reihenfolge des Stellens"
        );
        assert_eq!(draht["mischung"]["deckGainDb"][1], json!(-6.0));
        // Wer die erste Stellung schon kennt, bekommt nur den Urheber der zweiten.
        assert_eq!(
            ereignis(vorher.wrapping_add(1)).0["gestelltVon"],
            json!([9])
        );
        // Ohne ausgewiesenen Handelnden: `unbekannt`, nicht `engine`.
        s.spiegle(|m| m.deck_gain_db[0] = 0.0);
        assert_eq!(
            ereignis(vorher.wrapping_add(2)).0["gestelltVon"],
            json!(["unbekannt"])
        );

        // (c) Die Absagen im Statusbericht: fehlen, solange nichts im Wege steht (wie `mic.fehler`) …
        let draht = serde_json::to_value(s.status().expect("Bericht").zu_ereignis()).expect("JSON");
        let mut bericht = s.status().expect("Bericht");
        assert!(draht["cue"].is_object() && draht["cue"].get("fehler").is_none());
        assert!(draht["booth"].is_object() && draht["booth"].get("fehler").is_none());
        bericht.cue.fehler = Some("Kopfhörerausgang nicht gefunden".into());
        bericht.booth.fehler = Some("Booth-Ausgang nicht gefunden".into());
        let draht = serde_json::to_value(bericht.zu_ereignis()).expect("JSON");
        assert_eq!(draht["cue"]["fehler"], "Kopfhörerausgang nicht gefunden");
        assert_eq!(draht["booth"]["fehler"], "Booth-Ausgang nicht gefunden");
    }

    /// Ob das Deck A in der Momentaufnahme des Neuaufbaus läuft — die Frage, die der neue Strom beantwortet bekommt.
    fn laeuft_im_neuaufbau(s: &AppState) -> bool {
        crate::server::geraetewechsel::momentaufnahme(s)
            .expect("Momentaufnahme")
            .decks[0]
            .laeuft
    }

    /// Hier liegt der Befehl des Handlers im Ring und bleibt dort (der Rückstau), die Telemetrie zeigt das laufende
    /// Deck.
    ///
    /// Fünf Szenen, darunter: (1) Stop im Rückstau, (2) Pause im Rückstau — beide aus, obwohl die Telemetrie „läuft“
    /// zeigt; (3) Play im Rückstau — an, obwohl die Telemetrie „steht“ zeigt.
    #[test]
    fn ein_stop_im_rueckstau_geht_beim_geraetewechsel_nicht_verloren() {
        let a = DeckId::A;
        for mutant in [false, true] {
            let ergebnis = |s: &AppState| {
                s.laeuft_ziel_ignorieren_setzen(mutant);
                laeuft_im_neuaufbau(s)
            };
            // (1) Stop im Rückstau.
            let (s, mut ring) = lauf_szene(true, false);
            s.laeuft_ziel_ignorieren_setzen(mutant);
            assert!(matches!(
                antwort(&s, r#"{"type":"stop","id":1,"deck":"a"}"#),
                Event::Ok { .. }
            ));
            assert!(
                matches!(naechster_audiobefehl(&mut ring), Some(AudioBefehl::DeckStop(d)) if d == a),
                "der Stop liegt im Ring"
            );
            let stop = ergebnis(&s);
            // (2) Pause im Rückstau.
            let (s, mut ring) = lauf_szene(true, false);
            s.laeuft_ziel_ignorieren_setzen(mutant);
            assert!(matches!(
                antwort(&s, r#"{"type":"pause","id":2,"deck":"a"}"#),
                Event::Ok { .. }
            ));
            assert!(matches!(
                naechster_audiobefehl(&mut ring),
                Some(AudioBefehl::DeckPause(_))
            ));
            let pause = ergebnis(&s);
            // (3) Play im Rückstau: Das Deck steht noch, der Befehl liegt im Ring.
            let (s, mut ring) = lauf_szene(false, false);
            s.laeuft_ziel_ignorieren_setzen(mutant);
            assert!(matches!(
                antwort(&s, r#"{"type":"play","id":3,"deck":"a"}"#),
                Event::Ok { .. }
            ));
            assert!(matches!(
                naechster_audiobefehl(&mut ring),
                Some(AudioBefehl::DeckPlay(_))
            ));
            let play = ergebnis(&s);
            eprintln!(
                "Laufwunsch, Mutant {mutant}: Stop im Rückstau -> {stop}, Pause -> {pause}, Play -> {play}"
            );
            if mutant {
                assert!(
                    stop,
                    "Mutant: Der Stop im Rückstau müsste verloren gehen (das Deck läuft weiter)"
                );
                assert!(pause, "Mutant: Die Pause im Rückstau müsste verloren gehen");
                assert!(!play, "Mutant: Das Play im Rückstau müsste verloren gehen");
            } else {
                assert!(
                    !stop,
                    "Der Stop im Rückstau geht verloren: Das Deck läuft im neuen Strom weiter"
                );
                assert!(!pause, "Die Pause im Rückstau geht verloren");
                assert!(
                    play,
                    "Das Play im Rückstau geht verloren: Das Deck steht im neuen Strom"
                );
            }
        }
        let (s, mut ring) = lauf_szene(true, false);
        assert!(matches!(
            antwort(&s, r#"{"type":"play","id":4,"deck":"a"}"#),
            Event::Ok { .. }
        ));
        while naechster_audiobefehl(&mut ring).is_some() {}
        let kopf_stand = |s: &AppState, laeuft: bool, am_ende: bool| {
            let t = s.audio();
            let kopf = &t.as_ref().expect("Audio").telemetrie().decks[0];
            kopf.laeuft
                .store(laeuft, std::sync::atomic::Ordering::Relaxed);
            kopf.am_ende
                .store(am_ende, std::sync::atomic::Ordering::Relaxed);
        };
        kopf_stand(&s, false, true);
        {
            // Die Szene simuliert einen fertig abgearbeiteten Callback, nicht bloß Ring-Entnahme.
            let griff = s.audio();
            griff.as_ref().expect("Audio").telemetrie().decks[0]
                .transport_angewendet
                .store(
                    s.deck_laeuft_ziel_mit_nummer(a).1,
                    std::sync::atomic::Ordering::Release,
                );
        }
        assert!(
            !laeuft_im_neuaufbau(&s),
            "Ein Deck, das von selbst am Ende steht, läuft durch den alten Wunsch im neuen Strom wieder an"
        );
        // Kontrolle: Die naive Regel (der Wunsch gilt immer) ließe es anlaufen — die Szene sieht den Unterschied.
        let naiv = |wunsch: crate::server::state::LaufWunsch, telemetrie: bool| match wunsch {
            crate::server::state::LaufWunsch::An => true,
            crate::server::state::LaufWunsch::Aus => false,
            crate::server::state::LaufWunsch::Unbekannt => telemetrie,
        };
        assert!(
            naiv(s.deck_laeuft_ziel(a), false),
            "die naive Regel müsste das Deck am Ende anlaufen lassen"
        );
        // Ein neues Play am bestätigten Trackende darf im Neuaufbau nicht verloren gehen.
        assert!(matches!(
            antwort(&s, r#"{"type":"play","id":44,"deck":"a"}"#),
            Event::Ok { .. }
        ));
        assert!(
            laeuft_im_neuaufbau(&s),
            "neues Play ist noch nicht angewendet"
        );
        let auf = crate::server::geraetewechsel::momentaufnahme(&s).expect("Snapshot");
        assert_eq!(auf.decks[0].transport_nummer, 2);
        assert!(
            crate::server::geraetewechsel::befehle(&auf, 48_000.0)
                .iter()
                .any(|b| matches!(b, AudioBefehl::DeckTransportMarke(DeckId::A, 2)))
        );
        // (5) Ein neuer Track macht den Wunsch gegenstandslos: Das Deck steht nach dem Laden.
        let (s, mut ring) = lauf_szene(true, false);
        assert!(matches!(
            antwort(&s, r#"{"type":"play","id":5,"deck":"a"}"#),
            Event::Ok { .. }
        ));
        while naechster_audiobefehl(&mut ring).is_some() {}
        kopf_stand(&s, false, false);
        assert!(
            laeuft_im_neuaufbau(&s),
            "vor dem Laden gilt das Play im Ring"
        );
        s.setze_deck_track(a, Some(restore_ton(660.0)));
        assert!(
            !laeuft_im_neuaufbau(&s),
            "Nach einem neuen Track gilt die Telemetrie, nicht der Wunsch von vorhin"
        );
    }

    /// Liest alle fachlichen Befehle aus dem Ring (ohne Zeitmarken).
    fn ring_leeren(ring: &mut rtrb::Consumer<AudioBefehl>) -> Vec<AudioBefehl> {
        let mut liste = Vec::new();
        while let Some(b) = naechster_audiobefehl(ring) {
            liste.push(b);
        }
        liste
    }

    /// Ein zu kleiner Ring darf auch den ersten Pultparameter nicht übernehmen.
    #[test]
    fn ein_pult_wird_bei_zu_wenig_ringplatz_ganz_abgewiesen() {
        let ordner = crate::testordner::Testordner::neu("pult-atomar");
        let pfad = ordner.join("pulte");
        let (s, mut ring) = zustand_mit_ring(8);
        pulte::sichern_in(&s, &pfad, "Pult").expect("gesichert");
        let vorher = s.mischung();
        let Err((code, text)) = pulte::laden_in(&s, &pfad, "Pult") else {
            panic!("Das Pult passt nicht vollständig in den Ring");
        };
        assert!(matches!(code, ErrorCode::Ueberlastet));
        assert!(text.contains("nicht geladen"));
        assert!(
            ring_leeren(&mut ring).is_empty(),
            "Ein Teil des Pults ist trotzdem im Ring"
        );
        assert_eq!(s.mischung(), vorher, "Der Spiegel muss unverändert bleiben");
    }

    /// Der Betriebsweg: Jeder hörbare Parameter des Pults wird über das echte Protokoll gesetzt (die 26 Befehle der
    /// Momentaufnahme-Szene) und der Pultzustand gesichert. Ein neuer `AppState` lädt die Datei; seine Befehle treffen
    /// einen frischen Mixer. Nach dem Einschwingen (0,8 s) müssen beide in allen drei Bussen gleich klingen (bis 1e-6).
    #[test]
    fn ein_pult_uebersteht_sichern_neuen_zustand_und_laden() {
        let ordner = crate::testordner::Testordner::neu("pult-sichern");
        let pfad = ordner.join("pulte");
        let toene = [
            (DeckId::A, restore_ton(440.0)),
            (DeckId::B, restore_ton(660.0)),
            (DeckId::neu(2).expect("Kanal 3"), restore_ton(880.0)),
        ];
        let laden_befehle = || -> Vec<AudioBefehl> {
            toene
                .iter()
                .map(|(d, t)| AudioBefehl::DeckLade(*d, Arc::clone(t)))
                .collect()
        };
        // Betriebsweg: der Zustand, der gesichert wird. Das Tempo gehört nicht zum Pult und fällt aus der Folge.
        let (s1, mut ring1) = zustand_mit_ring(4_096);
        for (d, t) in &toene {
            s1.setze_deck_track(*d, Some(Arc::clone(t)));
        }
        let mut live = Vec::new();
        restore_pult_setzen(&s1, &mut ring1, &mut live);
        live.retain(|b| !matches!(b, AudioBefehl::DeckPitch(..)));
        pulte::sichern_in(&s1, &pfad, "Mein Pult").expect("gesichert");
        assert!(
            pfad.join("Mein Pult.pult.json").is_file(),
            "die Datei liegt unter dem Namen"
        );

        // Ein neuer Zustand lädt.
        let (s2, mut ring2) = zustand_mit_ring(4_096);
        for (d, t) in &toene {
            s2.setze_deck_track(*d, Some(Arc::clone(t)));
        }
        let angezahl = pulte::laden_in(&s2, &pfad, "Mein Pult").expect("geladen");
        let geladen = ring_leeren(&mut ring2);
        assert_eq!(geladen.len(), angezahl, "die Zahl der Befehle stimmt");
        assert!(
            geladen.iter().all(|b| pulte::ist_pultbefehl(b)
                || matches!(b, AudioBefehl::DeckKeylock(..) | AudioBefehl::Pfl(..))),
            "ins Ring geht nur der Pultteil — keine Tracks, Positionen, Sequenzer"
        );
        // Der Spiegel des neuen Zustands ist der gesicherte.
        assert_eq!(s2.mischung().filter, s1.mischung().filter);
        assert_eq!(s2.mischung().limiter, 6);
        assert!(
            s2.keylock(DeckId::A),
            "Key-Lock von Deck A steht im Spiegel"
        );

        let (frames, ab) = (72_000, 38_400);
        let mut m_live = restore_mixer(laden_befehle(), live);
        let betrieb = restore_render(&mut m_live, frames);
        let mut m_neu = restore_mixer(laden_befehle(), geladen);
        let wieder = restore_render(&mut m_neu, frames);
        let abstand = restore_abstand(&betrieb, &wieder, ab);
        let rms: f32 = (betrieb.0.iter().skip(ab * 2).map(|x| x * x).sum::<f32>()
            / (betrieb.0.len() - ab * 2) as f32)
            .sqrt();
        eprintln!(
            "Pult: Betriebsweg gegen geladenes Pult, größter Abstand ab 0,8 s {abstand:.2e} (Effektivwert der Summe {rms:.4}, {angezahl} Befehle)"
        );
        assert!(rms > 0.01, "die Szene klingt nicht ({rms})");
        assert!(
            abstand <= 1e-6,
            "Betriebsweg und geladenes Pult klingen verschieden ({abstand:.2e})"
        );

        let (s3, mut ring3) = zustand_mit_ring(4_096);
        for (d, t) in &toene {
            s3.setze_deck_track(*d, Some(Arc::clone(t)));
        }
        pulte::laden_in(&s3, &pfad, "Mein Pult").expect("geladen");
        let alle = ring_leeren(&mut ring3);
        let ohne_zustand: Vec<AudioBefehl> = alle
            .into_iter()
            .filter(|b| !matches!(b, AudioBefehl::DeckKeylock(..) | AudioBefehl::Pfl(..)))
            .collect();
        let mut m_ohne = restore_mixer(laden_befehle(), ohne_zustand);
        let lauf_ohne = restore_render(&mut m_ohne, frames);
        let mutant_zustand = restore_abstand(&betrieb, &lauf_ohne, ab);
        let mut m_leer = restore_mixer(laden_befehle(), Vec::new());
        let lauf_leer = restore_render(&mut m_leer, frames);
        let mutant_leer = restore_abstand(&betrieb, &lauf_leer, ab);
        eprintln!(
            "Pult, Mutanten: ohne Key-Lock und PFL {mutant_zustand:.2e}, ohne den ganzen Pultteil {mutant_leer:.2e}"
        );
        assert!(
            mutant_zustand > 1e-4,
            "ohne Key-Lock und PFL klingt es gleich ({mutant_zustand:.2e}) — die Szene misst sie nicht"
        );
        assert!(
            mutant_leer > 1e-4,
            "ohne den Pultteil klingt es gleich ({mutant_leer:.2e})"
        );

        // Fehlerfälle: Nichts ändert sich.
        let (s4, mut ring4) = zustand_mit_ring(4_096);
        let vorher = s4.mischung();
        let schreibe = |name: &str, inhalt: &str| {
            std::fs::create_dir_all(&pfad).expect("Ordner");
            std::fs::write(pfad.join(format!("{name}.pult.json")), inhalt).expect("Datei");
        };
        schreibe("morgen", r#"{"version":2,"limiter":3}"#);
        schreibe("kaputt", "{ das ist kein json");
        schreibe("ohneversion", r#"{"limiter":3}"#);
        let unsinn = pulte::PultDatei {
            version: 1,
            limiter: 9,
            ..Default::default()
        };
        schreibe("unsinn", &serde_json::to_string(&unsinn).expect("json"));
        for (name, wort) in [
            ("../boese", "Pfad"),
            ("..\\boese", "Pfad"),
            ("a/b", "Pfad"),
            ("C:x", "Pfad"),
            ("", "leer"),
            ("CON", "reserviert"),
            ("morgen", "Version 2"),
            ("kaputt", "beschädigt"),
            ("ohneversion", "keine Version"),
            ("unsinn", "Limiter"),
            ("gibtesnicht", "gibt es nicht"),
        ] {
            let Err((code, text)) = pulte::laden_in(&s4, &pfad, name) else {
                panic!("Das Pult {name:?} wurde geladen");
            };
            assert!(matches!(code, ErrorCode::BadRequest), "{name:?}: {code:?}");
            assert!(
                text.contains(wort),
                "{name:?}: der Satz nennt „{wort}“ nicht: {text}"
            );
            assert!(
                ring_leeren(&mut ring4).is_empty(),
                "{name:?}: Ein abgewiesenes Pult hat Befehle in den Ring gelegt"
            );
            assert_eq!(
                s4.mischung(),
                vorher,
                "{name:?}: Der Spiegel hat sich geändert"
            );
        }
        // Ein Name mit Pfadzeichen legt auch beim Sichern nichts an.
        assert!(pulte::sichern_in(&s4, &pfad, "../boese").is_err());
        assert!(!ordner.join("boese.pult.json").exists());
        assert!(!pfad.join("..").join("boese.pult.json").exists());
        // Eine Datei mit nur der Version lädt die Vorgabe der Mischung.
        schreibe("nurversion", r#"{"version":1}"#);
        pulte::laden_in(&s4, &pfad, "nurversion").expect("die Vorgabe lädt");
        assert_eq!(s4.mischung().limiter, 0);
        assert_eq!(
            s4.mischung().filter,
            crate::server::protocol::Mischung::default().filter
        );
    }

    /// Kein Prozess-/Soundkartennachweis; den liefert die separate native Station.
    #[test]
    fn pultdatei_vierdeck_insert_send_fahrt_nullt_am_callback() {
        use crate::audio::pult_referenz_pcm;

        let ordner = crate::testordner::Testordner::neu("pult-callback");
        let pfad = ordner.join("pulte");
        let toene = [
            (DeckId::A, restore_ton(440.0)),
            (DeckId::B, restore_ton(660.0)),
            (DeckId::neu(2).expect("Deck C"), restore_ton(880.0)),
            (
                DeckId::neu(3).expect("Deck D"),
                restore_ton_mit(1107.0, 0.13),
            ),
        ];
        let (alt, mut ring_alt) = zustand_mit_ring(4_096);
        for (deck, track) in &toene {
            alt.setze_deck_track(*deck, Some(Arc::clone(track)));
        }
        let mut live = Vec::new();
        restore_pult_setzen(&alt, &mut ring_alt, &mut live);
        // Tempo ist Laufzustand, kein Teil der Pultdatei. Beide Laeufe spielen
        // dieselben Quellen mit Faktor 1,0; der Pult-Keylock bleibt erhalten.
        live.retain(|befehl| !matches!(befehl, AudioBefehl::DeckPitch(..)));
        let d = DeckId::neu(3).expect("Deck D");
        for befehl in [
            Command::SetKanaele { id: 80, anzahl: 4 },
            Command::SetDeckGain {
                id: 81,
                deck: d,
                gain_db: -7.0,
            },
            Command::SetDeckSend {
                id: 82,
                deck: d,
                wert: 0.2,
            },
            Command::SetXfadeSeite {
                id: 83,
                deck: d,
                seite: XfadeSeite::Durch,
            },
            Command::SetKanalEffekt {
                id: 84,
                deck: d,
                typ: EffektWahl::Echo,
                umgangen: false,
                anteil: 0.55,
                beats: 0.25,
                laenge: 0.4,
                daempfung: 0.1,
            },
            Command::SetPfl {
                id: 85,
                deck: d,
                an: true,
            },
        ] {
            let antwort = beantworte(&alt, befehl);
            assert!(matches!(antwort, Event::Ok { .. }), "{antwort:?}");
            live.extend(ring_leeren(&mut ring_alt));
        }
        pulte::sichern_in(&alt, &pfad, "Vierdeck").expect("echte Pultdatei");
        let original = pulte::lies_in(&pfad, "Vierdeck").expect("gespeicherten Stand lesen");
        assert_eq!(original.aktive_kanaele, 4);
        assert_eq!(original.deck_send[0], 0.3);
        assert_eq!(original.deck_send[3], 0.2);
        assert!(!original.kanal_effekte[0].umgangen);
        assert!(!original.kanal_effekte[3].umgangen);

        let setup = |parameter: Vec<AudioBefehl>| {
            let mut alle = vec![AudioBefehl::KanaeleSetzen(4)];
            alle.extend(parameter);
            for (deck, track) in &toene {
                alle.push(AudioBefehl::DeckLade(*deck, Arc::clone(track)));
                alle.push(AudioBefehl::DeckPlay(*deck));
            }
            alle
        };
        let wiederaufbau = |name: &str| {
            let (neu, mut ring) = zustand_mit_ring(4_096);
            for (deck, track) in &toene {
                neu.setze_deck_track(*deck, Some(Arc::clone(track)));
            }
            let anzahl = pulte::laden_in(&neu, &pfad, name).expect("gespeicherte Datei laden");
            let befehle = ring_leeren(&mut ring);
            assert_eq!(
                befehle.len(),
                anzahl,
                "vollstaendiger angenommener Pultblock"
            );
            assert_eq!(
                neu.mischung().deck_send,
                pulte::lies_in(&pfad, name).unwrap().deck_send
            );
            befehle
        };
        let abstand = |a: &[f32], b: &[f32], breite: usize, ab: usize| {
            assert_eq!(a.len(), b.len());
            let (mut max, mut quadrate) = (0.0_f32, 0.0_f64);
            let mut n = 0;
            for (&x, &y) in a.iter().zip(b).skip(ab * breite) {
                assert!(x.is_finite() && y.is_finite());
                let rest = x - y;
                max = max.max(rest.abs());
                quadrate += f64::from(rest).powi(2);
                n += 1;
            }
            assert!(n > 0);
            (max, (quadrate / n as f64).sqrt())
        };
        let betrieb = pult_referenz_pcm(setup(live), true, 480);
        let rms = (betrieb
            .1
            .iter()
            .skip(38_400 * 2)
            .map(|x| f64::from(*x).powi(2))
            .sum::<f64>()
            / (betrieb.1.len() - 38_400 * 2) as f64)
            .sqrt();
        assert!(
            rms > 0.001,
            "die Referenzaufnahme darf nicht still sein: {rms}"
        );
        for block in [480, 1024] {
            let neu = pult_referenz_pcm(setup(wiederaufbau("Vierdeck")), true, block);
            for (name, a, b, breite) in [
                ("Master/Cue/Booth", &betrieb.0, &neu.0, 6),
                ("Masteraufnahme", &betrieb.1, &neu.1, 2),
            ] {
                let (max, rms) = abstand(a, b, breite, 38_400);
                eprintln!("KLANG Pultdatei {name}, Block {block}: max={max:.3e}, rms={rms:.3e}");
                assert!(
                    max <= 1e-6 && rms <= 10.0_f64.powf(-110.0 / 20.0),
                    "{name}: gespeicherter Stand veraendert PCM: max={max}, rms={rms}"
                );
            }
        }
        for (name, index, insert) in [
            ("Insert A fehlt", 0, true),
            ("Insert D fehlt", 3, true),
            ("Send A fehlt", 0, false),
            ("Send D fehlt", 3, false),
        ] {
            let mut mutant = original.clone();
            if insert {
                mutant.kanal_effekte[index].umgangen = true;
            } else {
                mutant.deck_send[index] = 1.0;
            }
            std::fs::write(
                pfad.join(format!("{name}.pult.json")),
                serde_json::to_string(&mutant).expect("Mutant JSON"),
            )
            .expect("Mutant speichern");
            let anders = pult_referenz_pcm(setup(wiederaufbau(name)), true, 480);
            let (max, _) = abstand(&betrieb.1, &anders.1, 2, 38_400);
            eprintln!("KLANG einzelne Dateimutante {name}: max={max:.3e}");
            assert!(
                max > 1e-4,
                "{name} ist in der echten Masteraufnahme nicht messbar: {max}"
            );
        }
        let ohne_fahrt = pult_referenz_pcm(setup(wiederaufbau("Vierdeck")), false, 480);
        let (max, _) = abstand(&betrieb.1, &ohne_fahrt.1, 2, 62_400);
        assert!(max > 1e-4, "Faderfahrt ist nicht hoerbar: {max}");
        // Falsche NULL-Ausrichtung darf nicht gruen werden.
        let (max, _) = abstand(
            &betrieb.1[2..],
            &betrieb.1[..betrieb.1.len() - 2],
            2,
            38_400,
        );
        assert!(
            max > 1e-4,
            "ein echter Einframeversatz muss die NULL-Grenze reissen: {max}"
        );
    }

    /// Ein Mixer spielt Deck A (440 Hz, Amplitude 0,9) mit Pult A (Tiefpass bei etwa 680 Hz, Kanalfader, ein gesperrtes
    /// Tiefband); eine Sekunde später kommt Pult B (Hochpass, anderer Fader, anderer EQ) — dieselben Befehle, die das
    /// Laden in den Ring legt, auf den laufenden Mixer. Gemessen wird der größte Sprung zwischen Nachbarframes im
    /// Zeitfenster nach dem Laden, gegen den größten Sprung der eingeschwungenen Sekunde davor (der natürliche Anstieg
    /// des Tons nach dem Pult A). Die Rampen gleiten (Fader, EQ), der Filterwechsel blendet.
    #[test]
    fn ein_pult_mitten_im_spiel_zu_laden_ist_eine_ueberblendung() {
        let ordner = crate::testordner::Testordner::neu("pult-ueberblendung");
        let pfad = ordner.join("pulte");
        std::fs::create_dir_all(&pfad).expect("Ordner");
        let mut a = pulte::PultDatei {
            version: 1,
            ..Default::default()
        };
        a.filter[0] = -0.5;
        a.deck_gain_db[0] = 0.0;
        a.eq[0] = [0.2, 0.5, 0.5];
        let mut b = a.clone();
        b.filter[0] = 0.5;
        b.deck_gain_db[0] = -6.0;
        b.eq[0] = [0.5, 0.5, 0.2];
        for (name, p) in [("a", &a), ("b", &b)] {
            std::fs::write(
                pfad.join(format!("{name}.pult.json")),
                serde_json::to_string(p).expect("json"),
            )
            .expect("Datei");
        }
        let ton = restore_ton_mit(440.0, 0.9);
        let (s, mut ring) = zustand_mit_ring(4_096);
        s.setze_deck_track(DeckId::A, Some(Arc::clone(&ton)));
        pulte::laden_in(&s, &pfad, "a").expect("Pult A");
        let befehle_a = ring_leeren(&mut ring);
        pulte::laden_in(&s, &pfad, "b").expect("Pult B");
        let befehle_b = ring_leeren(&mut ring);
        eprintln!(
            "Pult-Überblendung: {} und {} Befehle je Pult",
            befehle_a.len(),
            befehle_b.len()
        );

        let mut m = crate::audio::Mixer::neu(48_000.0);
        m.cue_einschalten();
        m.booth_einschalten();
        let _ = m.befehl(AudioBefehl::DeckLade(DeckId::A, Arc::clone(&ton)));
        for bef in befehle_a {
            let _ = m.befehl(bef);
        }
        let _ = m.befehl(AudioBefehl::DeckPlay(DeckId::A));
        let davor = restore_render(&mut m, 48_000);
        for bef in befehle_b {
            let _ = m.befehl(bef);
        }
        let danach = restore_render(&mut m, 24_000);
        let links = |v: &[f32]| -> Vec<f32> { v.iter().step_by(2).copied().collect() };
        let sprung = |v: &[f32]| {
            v.windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0f32, f32::max)
        };
        let eingeschwungen = links(&davor.0)[24_000..].to_vec();
        let referenz = sprung(&eingeschwungen);
        // Das Fenster beginnt mit dem letzten Frame vor dem Laden.
        let mut fenster = vec![*links(&davor.0).last().expect("Frames")];
        fenster.extend(links(&danach.0));
        let nach_laden = sprung(&fenster);
        eprintln!(
            "Pult-Überblendung: größter Sprung nach dem Laden {nach_laden:.4}, in der eingeschwungenen Sekunde davor {referenz:.4} (Verhältnis {:.2})",
            nach_laden / referenz
        );
        assert!(
            nach_laden <= 2.0 * referenz + 0.01,
            "Das Laden springt: {nach_laden:.4} gegen {referenz:.4} im Stand"
        );
    }

    /// Ein frischer Mixer und der Wiederaufbau einer unberührten Mischung müssen gleich klingen, sonst
    /// änderte schon ein Gerätewechsel den Klang eines Pults, das niemand anfasste. Genau ein Befehl macht
    /// den Unterschied, `MasterAusgang`.
    ///
    /// Der Mixer beginnt im Modus `Legacy` (`Masterausgang::neu`, `master.rs`: „Kompatibler
    /// Initialzustand“), der Spiegel führt `Transparent`.
    #[test]
    fn ein_frischer_mixer_und_der_wiederaufbau_einer_unberuehrten_mischung_klingen_gleich() {
        let toene = [
            (DeckId::A, restore_ton_mit(440.0, 0.9)),
            (DeckId::B, restore_ton_mit(660.0, 0.9)),
        ];
        let laden = || -> Vec<AudioBefehl> {
            toene
                .iter()
                .map(|(d, t)| AudioBefehl::DeckLade(*d, Arc::clone(t)))
                .collect()
        };
        let vorgabe = crate::server::protocol::Mischung::default();
        // Der Aufbau des Callbacks, aus der Vorgabe der Mischung statt aus einem Literal.
        let betriebsvorgabe = || {
            AudioBefehl::MasterAusgang(
                vorgabe.master_modus,
                crate::audio::dsp::db_zu_linear(vorgabe.master_drive_db),
                vorgabe.master_qualitaet,
            )
        };
        let (frames, ab) = (48_000usize, 24_000usize);
        let mut verfehlt = Vec::new();
        for limiter in [0u8, 6] {
            let (s, _ring) = zustand_mit_ring(4_096);
            for (d, t) in &toene {
                s.setze_deck_track(*d, Some(Arc::clone(t)));
            }
            if limiter > 0 {
                assert!(matches!(
                    antwort(
                        &s,
                        &format!(r#"{{"type":"setLimiter","id":1,"stufe":{limiter}}}"#)
                    ),
                    Event::Ok { .. }
                ));
            }
            let auf = crate::server::geraetewechsel::momentaufnahme(&s).expect("Momentaufnahme");
            let neue_liste = || crate::server::geraetewechsel::befehle(&auf, 48_000.0);
            let limiter_befehl = || -> Vec<AudioBefehl> {
                if limiter > 0 {
                    vec![AudioBefehl::LimiterSetzen(limiter)]
                } else {
                    Vec::new()
                }
            };
            let render = |vorher: Vec<AudioBefehl>, befehle: Vec<AudioBefehl>| {
                let mut m = restore_mixer(vorher, befehle);
                restore_render(&mut m, frames)
            };
            let wieder = render(Vec::new(), neue_liste());
            // (a) Der blanke Mixer (Legacy am Anfang).
            let blank = render(
                laden().into_iter().chain(limiter_befehl()).collect(),
                Vec::new(),
            );
            let a = restore_abstand(&blank, &wieder, ab);
            // (b) Der Mixer mit der Vorgabe der Mischung.
            let vorgabe_mixer = render(
                laden()
                    .into_iter()
                    .chain(std::iter::once(betriebsvorgabe()))
                    .chain(limiter_befehl())
                    .collect(),
                Vec::new(),
            );
            let b = restore_abstand(&vorgabe_mixer, &wieder, ab);
            eprintln!(
                "KLANG Standardwert (Limiter {limiter}): blanker Mixer gegen Wiederaufbau {a:.2e}, Mixer mit der Vorgabe der Mischung gegen Wiederaufbau {b:.2e}"
            );
            if a <= 1e-4 {
                verfehlt.push(format!(
                    "Limiter {limiter}: Der blanke Mixer klingt wie der Wiederaufbau ({a:.2e}) — das Maß sieht den Befund nicht"
                ));
            }
            if b > 1e-6 {
                verfehlt.push(format!(
                    "Limiter {limiter}: Der Mixer mit der Vorgabe der Mischung klingt anders als der Wiederaufbau ({b:.2e}): ein Standardwert weicht ab"
                ));
            }
            // Kontrollfall: Wiederaufbau ohne `MasterAusgang` gegen den Mixer MIT ihm.
            let ohne_modus: Vec<AudioBefehl> = neue_liste()
                .into_iter()
                .filter(|x| !matches!(x, AudioBefehl::MasterAusgang(..)))
                .collect();
            let ohne = render(Vec::new(), ohne_modus);
            let k = restore_abstand(&vorgabe_mixer, &ohne, ab);
            eprintln!(
                "KLANG Standardwert (Limiter {limiter}): Mixer mit der Vorgabe gegen Wiederaufbau ohne MasterAusgang {k:.2e}"
            );
            if k <= 1e-4 {
                verfehlt.push(format!(
                    "Limiter {limiter}: Der Wiederaufbau ohne MasterAusgang klingt wie der mit ihm ({k:.2e}) — Kontrollfall blind"
                ));
            }
        }
        // Die Bisektion: Welche Befehle der Liste ändern, einzeln auf den blanken Mixer gelegt, den Klang? (Ohne Besitzträger.)
        let blank = {
            let mut m = restore_mixer(laden(), Vec::new());
            restore_render(&mut m, frames / 2)
        };
        let (s, _ring) = zustand_mit_ring(4_096);
        for (d, t) in &toene {
            s.setze_deck_track(*d, Some(Arc::clone(t)));
        }
        let auf = crate::server::geraetewechsel::momentaufnahme(&s).expect("Momentaufnahme");
        let anzahl = crate::server::geraetewechsel::befehle(&auf, 48_000.0).len();
        let mut verursacher = std::collections::BTreeSet::new();
        for i in 0..anzahl {
            let Some(befehl) = crate::server::geraetewechsel::befehle(&auf, 48_000.0)
                .into_iter()
                .nth(i)
            else {
                continue;
            };
            if matches!(
                befehl,
                AudioBefehl::DeckLade(..) | AudioBefehl::Seq(..) | AudioBefehl::SeqDeckSetzen(..)
            ) {
                continue;
            }
            let name = format!("{befehl:?}");
            let name = name.split(['(', ' ', '{']).next().unwrap_or("").to_string();
            let mut m = restore_mixer(laden(), vec![befehl]);
            let lauf = restore_render(&mut m, frames / 2);
            if restore_abstand(&blank, &lauf, ab / 2) > 1e-6 {
                verursacher.insert(name);
            }
        }
        eprintln!(
            "KLANG Standardwert: Befehle, die einzeln den Klang des blanken Mixers ändern: {verursacher:?}"
        );
        assert_eq!(
            verursacher.iter().map(String::as_str).collect::<Vec<_>>(),
            vec!["MasterAusgang"],
            "Der eine Wert, der den Unterschied macht, ist der Modus des Masters (Mixer: Legacy, Mischung: Transparent)"
        );
        assert!(verfehlt.is_empty(), "{verfehlt:?}");
    }

    /// `MikroGain` und `MikroWege` im Wiederaufbau schalten den Mixer. Klingen kann es erst, wenn der Monitor-Ring des
    /// Mikrofons beim neuen Callback liegt. Grün: Der Ring des neuen Mikrofons ist übergeben (sein Puffer wanderte zum
    /// Callback) und der Wunsch steht.
    #[test]
    fn das_mithoeren_klingt_nach_dem_geraetewechsel_weiter() {
        let neuer_griff = |aktiv: bool| {
            let (griff, ring) = crate::audio::AudioHandle::fuer_test(64);
            let schreiber = if aktiv {
                let (mikro, schreiber) = crate::audio::eingang::Mikrofon::fuer_test_aktiv(48_000);
                *griff.mikro() = mikro;
                Some(schreiber)
            } else {
                None
            };
            (griff, ring, schreiber)
        };
        let puffer_da = |s: &AppState| {
            s.audio()
                .as_ref()
                .expect("Audio")
                .mikro()
                .monitor
                .puffer
                .is_some()
        };
        for (mutant, wunsch_an) in [(false, true), (true, true), (false, false)] {
            let (alt, _ring_alt, _schreiber_alt) = neuer_griff(true);
            let (s, _ring) = zustand_mit_ring(64);
            drop(s.tausche_audio(alt));
            if wunsch_an {
                s.setze_mithoeren(true, false).expect("Mithören an");
                assert!(!puffer_da(&s), "der Ring ging an den ersten Callback");
                assert!(s.mithoeren().ring_uebergeben);
            }
            let (neu, _ring_neu, _schreiber_neu) = neuer_griff(true);
            s.mithoeren_ohne_neuverbinden_setzen(mutant);
            drop(s.tausche_audio(neu));
            let uebergeben = !puffer_da(&s);
            eprintln!(
                "Mithören nach dem Wechsel: Mutant {mutant}, Wunsch Anlage {wunsch_an}: Ring beim neuen Callback {uebergeben}, Wunsch {:?}",
                s.mithoeren().anlage
            );
            match (mutant, wunsch_an) {
                (false, true) => {
                    assert!(
                        uebergeben,
                        "Der Ring kam nach dem Wechsel nicht beim neuen Callback an"
                    );
                    assert!(s.mithoeren().anlage, "Der Wunsch ging verloren");
                    assert!(s.mithoeren().ring_uebergeben);
                }
                (true, true) => {
                    assert!(!uebergeben, "Der Mutant übergibt den Ring doch");
                }
                _ => {
                    assert!(!uebergeben, "Ohne Wunsch wird kein Ring übergeben");
                    assert!(!s.mithoeren().anlage);
                }
            }
        }
        // Fehlerfall: Das neue Mikrofon ist inaktiv.
        let (alt, _ring_alt, _schreiber_alt) = neuer_griff(true);
        let (s, _ring) = zustand_mit_ring(64);
        drop(s.tausche_audio(alt));
        s.setze_mithoeren(true, false).expect("Mithören an");
        let (neu, _ring_neu, _) = neuer_griff(false);
        drop(s.tausche_audio(neu));
        assert!(
            !s.mithoeren().anlage && !s.mithoeren().kopfhoerer,
            "Ohne Mikrofon im neuen Strom darf der Spiegel nicht „Anlage“ sagen"
        );
    }

    #[test]
    fn nur_ein_unbestaetigter_transportwunsch_ueberlagert_die_telemetrie() {
        use crate::server::state::{LaufWunsch, laeuft_aus_transport};
        for (wunsch, angefordert, angewendet, laeuft, soll) in [
            (LaufWunsch::Unbekannt, 0, 0, false, false),
            (LaufWunsch::Unbekannt, 3, 2, true, true),
            (LaufWunsch::An, 3, 2, false, true),
            (LaufWunsch::Aus, 3, 2, true, false),
            (LaufWunsch::An, 3, 3, false, false),
            (LaufWunsch::Aus, 3, 3, true, true),
            (LaufWunsch::An, 3, 4, false, false),
        ] {
            assert_eq!(
                laeuft_aus_transport(wunsch, angefordert, angewendet, laeuft),
                soll
            );
        }
    }

    #[test]
    fn transport_und_marke_werden_atomar_angenommen_und_nur_dann_gespiegelt() {
        let (s, mut ring) = zustand_mit_ring(1);
        let vorher = s.deck_laeuft_ziel_mit_nummer(DeckId::A);
        assert!(matches!(
            antwort(&s, r#"{"type":"stop","id":400,"deck":"a"}"#),
            Event::Error {
                code: ErrorCode::Ueberlastet,
                ..
            }
        ));
        assert!(ring.pop().is_err());
        assert_eq!(s.deck_laeuft_ziel_mit_nummer(DeckId::A), vorher);
        let (s, mut ring) = zustand_mit_ring(8);
        assert!(matches!(
            antwort(&s, r#"{"type":"play","id":401,"deck":"a"}"#),
            Event::Ok { .. }
        ));
        assert_eq!(
            s.deck_laeuft_ziel_mit_nummer(DeckId::A),
            (super::super::state::LaufWunsch::An, 1)
        );
        let mut transport = Vec::new();
        while let Ok(b) = ring.pop() {
            if !matches!(b, AudioBefehl::Zeitmarke(_)) {
                transport.push(b);
            }
        }
        assert!(matches!(
            transport.as_slice(),
            [
                AudioBefehl::DeckPlay(DeckId::A),
                AudioBefehl::DeckTransportMarke(DeckId::A, 1)
            ]
        ));
        let griff = s.audio();
        assert_eq!(
            griff.as_ref().expect("Audio").telemetrie().decks[0]
                .transport_angewendet
                .load(std::sync::atomic::Ordering::Acquire),
            0
        );
    }

    #[test]
    fn deck_sequenzer_adresse_und_status_bleiben_fuer_c_und_d_getrennt() {
        let (s, mut ring) = zustand_mit_ring(64);
        for roh in [
            r#"{"type":"setKanaele","id":1,"anzahl":4}"#,
            r#"{"type":"deckInhalt","id":2,"deck":"c","inhalt":"sequenzer"}"#,
            r#"{"type":"deckInhalt","id":3,"deck":"d","inhalt":"sequenzer"}"#,
            r#"{"type":"seqStep","id":4,"seqDeck":"c","stimme":"kick","schritt":0,"an":true}"#,
            r#"{"type":"seqStep","id":5,"seqDeck":"d","stimme":"hihat","schritt":2,"an":true}"#,
        ] {
            assert!(matches!(antwort(&s, roh), Event::Ok { .. }), "{roh}");
        }
        let mut schritte = Vec::new();
        while let Some(befehl) = naechster_audiobefehl(&mut ring) {
            if let AudioBefehl::Seq(adresse, SeqBefehl::Schritt(stimme, schritt, true)) = befehl {
                schritte.push((adresse, stimme, schritt));
            }
        }
        assert_eq!(
            schritte,
            vec![
                (
                    Seqadresse::Deck(DeckId::neu(2).unwrap()),
                    crate::audio::Stimme::Kick,
                    0
                ),
                (
                    Seqadresse::Deck(DeckId::neu(3).unwrap()),
                    crate::audio::Stimme::HiHat,
                    2
                ),
            ]
        );
        assert!(
            s.status().unwrap().decks[2].sequenzer.is_none(),
            "Editor wartet auf Callbackbestaetigung"
        );
        for (index, bpm) in [(2, 111.0), (3, 137.0)] {
            let mut seq = crate::audio::Sequenzer::neu(48_000.0);
            seq.setze_bpm(bpm);
            seq.starte();
            s.audio().as_ref().unwrap().telemetrie().decks[index]
                .sequenzer
                .melde(Some(&seq));
        }
        let status = s.status().unwrap();
        let c = status.decks[2].sequenzer.as_ref().unwrap();
        let d = status.decks[3].sequenzer.as_ref().unwrap();
        assert!(c.muster[0][0] && !d.muster[0][0]);
        assert!(d.muster[2][2] && !c.muster[2][2]);
        assert_eq!((c.bpm, d.bpm), (111.0, 137.0));
        assert!(!status.sequenzer.muster[0][0]);
        assert!(matches!(
            antwort(
                &s,
                r#"{"type":"deckInhalt","id":6,"deck":"c","inhalt":"sequenzer"}"#
            ),
            Event::Ok { id: 6 }
        ));
        assert!(
            naechster_audiobefehl(&mut ring).is_none(),
            "erneute Auswahl erhaelt den Kasten und sein Muster"
        );
    }

    #[test]
    fn deckinhalt_absicht_kann_clipstapel_publishfolge_nicht_ueberholen() {
        use std::sync::mpsc;
        use std::time::Duration;

        let (s, mut ring) = zustand_mit_ring(64);
        assert!(matches!(
            antwort(&s, r#"{"type":"setKanaele","id":1,"anzahl":4}"#),
            Event::Ok { .. }
        ));
        assert!(matches!(
            antwort(
                &s,
                r#"{"type":"deckInhalt","id":2,"deck":"c","inhalt":"sequenzer"}"#
            ),
            Event::Ok { .. }
        ));
        while ring.pop().is_ok() {}

        let deck = DeckId::neu(2).unwrap();
        let adresse = Seqadresse::Deck(deck);
        let (pruefung, waehrend, blockiert, umschalten) = s.in_audio_spiegel_folge(|| {
            let vorher = s
                .seq(adresse)
                .seq_clip_generation(crate::audio::Stimme::Kick);
            let (gestartet_senden, gestartet_empfangen) = mpsc::channel();
            let (antwort_senden, antwort_empfangen) = mpsc::channel();
            let worker_state = Arc::clone(&s);
            let worker = std::thread::spawn(move || {
                gestartet_senden.send(()).unwrap();
                let event = antwort(
                    &worker_state,
                    r#"{"type":"deckInhalt","id":3,"deck":"c","inhalt":"track"}"#,
                );
                antwort_senden.send(event).unwrap();
            });
            gestartet_empfangen.recv().unwrap();
            let blockiert = matches!(
                antwort_empfangen.recv_timeout(Duration::from_millis(50)),
                Err(mpsc::RecvTimeoutError::Timeout)
            );
            let direkt_vor_publish = s
                .seq(adresse)
                .seq_clip_generation(crate::audio::Stimme::Kick);
            (
                vorher,
                direkt_vor_publish,
                blockiert,
                (worker, antwort_empfangen),
            )
        });
        let (worker, antwort_empfangen) = umschalten;
        let event = antwort_empfangen.recv().unwrap();
        worker.join().unwrap();

        assert!(
            blockiert,
            "Deckwechsel muss bis hinter den Stapel-Publish warten"
        );
        assert_eq!(
            pruefung, waehrend,
            "die Stapelpruefung bleibt bis Publish gueltig"
        );
        assert!(matches!(event, Event::Ok { id: 3 }));
        assert!(
            s.seq(adresse)
                .seq_clip_generation(crate::audio::Stimme::Kick)
                > pruefung,
            "der Deckwechsel verwirft danach alte Clipabsichten"
        );
        assert!(matches!(
            naechster_audiobefehl(&mut ring),
            Some(AudioBefehl::SeqDeckSetzen(ziel, None)) if ziel == deck
        ));
    }

    fn baue_zustand(audio: Option<crate::audio::AudioHandle>) -> Arc<AppState> {
        raeume_alte_testordner();
        static ZAEHLER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let nr = ZAEHLER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let ordner = crate::testordner::Testordner::neu(&format!("ws-test-{nr}"));
        let datei = ordner.join("bibliothek.json");
        // Der Waechter kann hier nicht in der Funktion bleiben. Der Ordner gehoert dem
        // zurueckgegebenen `AppState`, nicht diesem Aufruf; ein `Drop` am Ende von
        // `zustand()` loeschte ihn mitten im Test.
        WS_TESTORDNER.with(|v| v.borrow_mut().push(ordner));
        let s = AppState::mit_audio("127.0.0.1:7788", audio, None, false).unwrap();
        s.mit_bibliothek(|b| {
            *b = crate::bibliothek::lade_aus(datei);
        });
        s
    }

    thread_local! {
        /// Die Testordner dieses Threads, bis er endet.
        ///
        /// `thread_local` und nicht `static`: Ein `static` wird beim
        /// Prozessende nicht aufgeraeumt (Rust laesst statische Werte
        /// nicht fallen), ein `thread_local` beim Threadende schon. Und ein
        /// Testthread endet genau dann, wenn sein Test fertig ist - mit
        /// Erfolg wie mit Panic.
        static WS_TESTORDNER: std::cell::RefCell<Vec<crate::testordner::Testordner>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }

    fn koepfe(origin: Option<&str>, host: Option<&str>) -> HeaderMap {
        let mut h = HeaderMap::new();
        if let Some(o) = origin {
            h.insert("origin", HeaderValue::from_str(o).unwrap());
        }
        if let Some(x) = host {
            h.insert("host", HeaderValue::from_str(x).unwrap());
        }
        h
    }

    /// Der Handler reicht Tempo und Tonart durch und speichert.
    #[test]
    fn tempo_von_hand_geht_durch_und_wird_gespeichert() {
        let s = zustand();
        // Wohin `zustand()` diese Bibliothek gelegt hat.
        let ordner = s.mit_bibliothek(|b| b.datei.parent().unwrap().to_path_buf());
        let pfad = "C:/musik/handarbeit.wav".to_string();
        s.mit_bibliothek(|b| {
            b.eintraege.push(crate::bibliothek::Eintrag {
                pfad: pfad.clone(),
                name: "handarbeit.wav".to_string(),
                ..Default::default()
            })
        });

        let antwort = beantworte(
            &s,
            Command::LibSetzeAnalyse {
                id: 7,
                pfad: pfad.clone(),
                bpm: Some(Some(128.0)),
                camelot: Some(Some("8A".to_string())),
            },
        );
        let Event::Bibliothek {
            eintraege,
            meldung,
            meldung_schwer,
            ..
        } = antwort
        else {
            panic!("erwartet Event::Bibliothek, bekommen {antwort:?}");
        };
        assert!(
            meldung.is_none() && !meldung_schwer,
            "Speichern muss gelingen: {meldung:?}"
        );
        let e = eintraege
            .iter()
            .find(|e| e.pfad == pfad)
            .expect("der Eintrag steht in der Antwort");
        assert_eq!(e.bpm, Some(128.0), "bpm geht durch");
        assert_eq!(e.camelot.as_deref(), Some("8A"), "camelot geht durch");
        assert!(e.von_hand, "und der Eintrag ist als Handarbeit markiert");

        // Und auf der Platte steht es auch - sonst ist es beim naechsten
        // Start weg.
        let text = std::fs::read_to_string(ordner.join("bibliothek.json"))
            .expect("bibliothek.json wurde geschrieben");
        assert!(text.contains("\"vonHand\": true"), "vonHand in der Datei");
        assert!(text.contains("128"), "bpm in der Datei");
        let _ = std::fs::remove_dir_all(&ordner);
    }

    #[test]
    fn gueltige_verbindung_wird_durchgelassen() {
        let s = zustand();
        let q = WsQuery {
            token: s.token.clone(),
            fenster: None,
        };
        let h = koepfe(Some("http://127.0.0.1:7788"), Some("127.0.0.1:7788"));
        assert!(pruefe_herkunft(&s, &h, &q).is_ok());
    }

    #[test]
    fn fremde_webseite_wird_abgewiesen() {
        let s = zustand();
        let q = WsQuery {
            token: s.token.clone(),
            fenster: None,
        };
        let h = koepfe(Some("https://boese.example"), Some("127.0.0.1:7788"));
        assert_eq!(pruefe_herkunft(&s, &h, &q), Err("Origin nicht erlaubt"));
    }

    #[test]
    fn fehlender_origin_ist_kein_freifahrtschein() {
        let s = zustand();
        let q = WsQuery {
            token: s.token.clone(),
            fenster: None,
        };
        let h = koepfe(None, Some("127.0.0.1:7788"));
        assert_eq!(pruefe_herkunft(&s, &h, &q), Err("Origin-Kopf fehlt"));
    }

    #[test]
    fn fremder_host_wird_abgewiesen() {
        // DNS-Rebinding: Origin passt, Host nicht.
        let s = zustand();
        let q = WsQuery {
            token: s.token.clone(),
            fenster: None,
        };
        let h = koepfe(Some("http://127.0.0.1:7788"), Some("angreifer.example"));
        assert_eq!(pruefe_herkunft(&s, &h, &q), Err("Host nicht erlaubt"));
    }

    #[test]
    fn falsches_token_wird_abgewiesen() {
        let s = zustand();
        let q = WsQuery {
            token: "0".repeat(32),
            fenster: None,
        };
        let h = koepfe(Some("http://127.0.0.1:7788"), Some("127.0.0.1:7788"));
        assert_eq!(pruefe_herkunft(&s, &h, &q), Err("Token ungültig"));
    }

    /// Wie `bediene` eine Textnachricht behandelt, nur ohne Netzwerk und
    /// ohne den Ladepfad (der braucht einen Worker-Thread).
    pub(in crate::server) fn antwort(s: &AppState, json: &str) -> Event {
        match serde_json::from_str::<Command>(json) {
            Ok(befehl) => beantworte(s, befehl),
            Err(e) => Event::Error {
                id: None,
                code: ErrorCode::BadRequest,
                message: e.to_string(),
            },
        }
    }

    /// Zwei gueltige Beatlagen fuer die Sync-Vertragstests. Die Positionen
    /// liegen absichtlich auseinander, damit `syncPhase` einen echten Nudge
    /// statt eines wirkungslosen Pitchs 1,0 erzeugt.
    fn richte_sync_ein(s: &AppState, master_laeuft: bool, ziel_laeuft: bool) {
        use std::sync::atomic::Ordering;

        s.setze_sync_master(Some(DeckId::A));
        s.setze_beatgrid(DeckId::A, Some((0.0, 0.5)));
        s.setze_beatgrid(DeckId::B, Some((0.0, 0.46875)));

        let griff = s.audio();
        let audio = griff.as_ref().expect("Audiogriff fuer Sync-Test");
        let master = &audio.telemetrie().decks[DeckId::A.index()];
        master.rate.store(48_000, Ordering::Relaxed);
        master.position.store(4_800, Ordering::Relaxed);
        master.setze_pitch(1.0);
        master.laeuft.store(master_laeuft, Ordering::Relaxed);

        let ziel = &audio.telemetrie().decks[DeckId::B.index()];
        ziel.rate.store(48_000, Ordering::Relaxed);
        ziel.position.store(0, Ordering::Relaxed);
        ziel.setze_pitch(1.0);
        ziel.laeuft.store(ziel_laeuft, Ordering::Relaxed);
    }

    fn leere_ring(lesegriff: &mut rtrb::Consumer<AudioBefehl>) {
        while lesegriff.pop().is_ok() {}
    }

    fn erwarte_ueberlastet(ereignis: Event) {
        match ereignis {
            Event::Error { code, .. } => assert!(matches!(code, ErrorCode::Ueberlastet)),
            anderes => panic!("erwartet Ueberlastet, bekam {anderes:?}"),
        }
    }

    /// Angleichen mitten in einer Phasenkorrektur. Kontrolle: Ohne Korrektur geht er unverändert hinaus, und der
    /// Callback nimmt das Tempo des Augenblicks.
    #[test]
    fn angleichen_in_einer_korrektur_traegt_grundtempo_und_vorhalt() {
        let (s, mut ring) = zustand_mit_ring(64);
        richte_sync_ein(&s, true, true);
        s.setze_beatgrid(DeckId::B, Some((0.7, 0.5)));
        let mut gleiche_an = || -> (f32, f32) {
            leere_ring(&mut ring);
            let _ = antwort(&s, r#"{"type":"seqAngleichen","id":7,"deck":"b"}"#);
            match naechster_audiobefehl(&mut ring) {
                Some(AudioBefehl::Seq(
                    _,
                    SeqBefehl::Angleichen {
                        deck: DeckId::B,
                        anker_s,
                        grundpitch,
                        ..
                    },
                )) => (anker_s, grundpitch),
                anderes => panic!("erwartet Angleichen an B, bekam {anderes:?}"),
            }
        };
        assert_eq!(gleiche_an(), (0.7, 0.0), "Kontrolle ohne Korrektur");

        s.setze_deck_pitch_ziel(DeckId::B, 1.08);
        s.starte_korrektur(DeckId::B, 1.0, 4.0);
        let (anker_s, grundpitch) = gleiche_an();
        assert_eq!(grundpitch, 1.0);
        // 8 Prozent über höchstens vier Sekunden; nach unten Luft für einen langsamen Testlauf.
        let weg_s = 0.7 - f64::from(anker_s);
        assert!((0.1..=0.3201).contains(&weg_s), "Weg {weg_s} s");
    }

    // ── Akkorde auf der Klaviatur

    /// Zwei Tasten auf derselben Spur reisen mit verschiedener Nummer.
    ///
    /// Das ist der Draht des Akkords: Ohne die Nummer traegt der Ring
    /// zweimal denselben Schluessel, und die zweite Taste verdraengt die
    /// erste. Geprueft wird der Ringinhalt, nicht nur die Antwort — eine
    /// `Ok`-Meldung sagt nichts darueber, was im Callback ankommt.
    #[test]
    fn zwei_tasten_derselben_spur_reisen_mit_eigener_nummer() {
        let (s, mut lesegriff) = zustand_mit_ring(16);
        for (id, note, instanz) in [(1u32, 48u8, 7u16), (2, 52, 8)] {
            let json = format!(
                r#"{{"type":"seqNoteAn","id":{id},"stimme":"bass","note":{note},"velocity":100,"instanz":{instanz}}}"#
            );
            assert!(matches!(antwort(&s, &json), Event::Ok { .. }));
            match naechster_audiobefehl(&mut lesegriff).expect("NoteAn im Ring") {
                AudioBefehl::Seq(Seqadresse::Global, SeqBefehl::NoteAn(_, n, 100, Some(nr), 0)) => {
                    assert_eq!((n, nr), (note, instanz));
                }
                anderes => panic!("falscher Befehl: {anderes:?}"),
            }
        }

        // Das Note-Off nennt genau seinen Griff.
        assert!(matches!(
            antwort(
                &s,
                r#"{"type":"seqNoteAus","id":3,"stimme":"bass","note":48,"instanz":7}"#
            ),
            Event::Ok { id: 3 }
        ));
        match naechster_audiobefehl(&mut lesegriff).expect("NoteAus im Ring") {
            AudioBefehl::Seq(Seqadresse::Global, SeqBefehl::NoteAus(_, Some(griff))) => {
                assert_eq!(
                    griff,
                    Tastengriff {
                        note: 48,
                        instanz: 7
                    }
                );
            }
            anderes => panic!("falscher Befehl: {anderes:?}"),
        }
    }

    #[test]
    fn freies_vorhoeren_traegt_midi_0_und_127_unveraendert() {
        let (state, mut ring) = zustand_mit_ring(32);
        for note in [0, 127] {
            let an = format!(
                r#"{{"type":"seqNoteAn","id":1,"stimme":"bass","note":{note},"velocity":100,"instanz":9}}"#
            );
            assert!(matches!(antwort(&state, &an), Event::Ok { .. }));
            assert!(
                matches!(naechster_audiobefehl(&mut ring), Some(AudioBefehl::Seq(_, SeqBefehl::NoteAn(_, n, _, Some(9), _))) if n == note)
            );
            let aus = format!(
                r#"{{"type":"seqNoteAus","id":2,"stimme":"bass","note":{note},"instanz":9}}"#
            );
            assert!(matches!(antwort(&state, &aus), Event::Ok { .. }));
            assert!(
                matches!(naechster_audiobefehl(&mut ring), Some(AudioBefehl::Seq(_, SeqBefehl::NoteAus(_, Some(Tastengriff { note: n, instanz: 9 })))) if n == note)
            );
        }
        assert!(matches!(
            antwort(
                &state,
                r#"{"type":"seqNoteAn","id":3,"stimme":"bass","note":128,"velocity":100}"#
            ),
            Event::Error { .. }
        ));
        assert!(naechster_audiobefehl(&mut ring).is_none());
    }

    /// Die Rolle nennt beim Ziehen die Silbe der gegriffenen Note.
    #[test]
    fn eine_taste_nennt_ihre_silbe() {
        let (s, mut ring) = zustand_mit_ring(16);
        let taste = |silbe: u8| {
            format!(
                r#"{{"type":"seqNoteAn","id":1,"stimme":"bass","note":60,"velocity":100,"instanz":2,"silbe":{silbe}}}"#
            )
        };
        assert!(matches!(antwort(&s, &taste(5)), Event::Ok { .. }));
        assert!(matches!(
            naechster_audiobefehl(&mut ring),
            Some(AudioBefehl::Seq(
                _,
                SeqBefehl::NoteAn(_, 60, 100, Some(2), 5)
            ))
        ));
        for falsch in [0, 65] {
            assert!(matches!(antwort(&s, &taste(falsch)), Event::Error { .. }));
        }
        assert!(naechster_audiobefehl(&mut ring).is_none());
    }

    /// Ohne `instanz` gibt es keinen Griff.
    #[test]
    fn eine_klaviatur_ohne_nummer_bleibt_der_alte_draht() {
        let (s, mut lesegriff) = zustand_mit_ring(16);
        assert!(matches!(
            antwort(
                &s,
                r#"{"type":"seqNoteAn","id":1,"stimme":"bass","note":48,"velocity":100}"#
            ),
            Event::Ok { id: 1 }
        ));
        match naechster_audiobefehl(&mut lesegriff).expect("NoteAn im Ring") {
            AudioBefehl::Seq(Seqadresse::Global, SeqBefehl::NoteAn(_, 48, 100, None, 0)) => {}
            anderes => panic!("falscher Befehl: {anderes:?}"),
        }
        assert!(matches!(
            antwort(&s, r#"{"type":"seqNoteAus","id":2,"stimme":"bass"}"#),
            Event::Ok { id: 2 }
        ));
        match naechster_audiobefehl(&mut lesegriff).expect("NoteAus im Ring") {
            AudioBefehl::Seq(Seqadresse::Global, SeqBefehl::NoteAus(_, None)) => {}
            anderes => panic!("falscher Befehl: {anderes:?}"),
        }
    }

    /// Ein halber Griff wird abgewiesen, statt eine fremde Stimme zu treffen.
    ///
    /// Und die Kontrolle steht daneben: Derselbe Befehl mit beiden
    /// Feldern geht durch. Ohne sie belegte die Absage nur, dass irgendetwas
    /// abgewiesen wird.
    #[test]
    fn ein_halber_tastengriff_bekommt_eine_absage() {
        let (s, mut lesegriff) = zustand_mit_ring(16);
        for (id, json) in [
            (
                10u32,
                r#"{"type":"seqNoteAus","id":10,"stimme":"bass","note":48}"#,
            ),
            (
                11,
                r#"{"type":"seqNoteAus","id":11,"stimme":"bass","instanz":7}"#,
            ),
        ] {
            match antwort(&s, json) {
                Event::Error { code, message, .. } => {
                    assert!(matches!(code, ErrorCode::BadRequest));
                    assert_eq!(
                        message,
                        "seqNoteAus braucht note und instanz zusammen oder gar nicht"
                    );
                }
                anderes => panic!("erwartet Absage fuer {id}, bekam {anderes:?}"),
            }
            assert!(naechster_audiobefehl(&mut lesegriff).is_none());
        }

        // Eine Note ausserhalb des Umfangs ebenso — geprueft, nicht geklemmt.
        //
        // Der Umfang der Klaviatur ist der ganze MIDI-Umfang 0..=127. 128 liegt wie dort
        // ausserhalb.
        match antwort(
            &s,
            r#"{"type":"seqNoteAus","id":12,"stimme":"bass","note":128,"instanz":7}"#,
        ) {
            Event::Error { code, .. } => assert!(matches!(code, ErrorCode::BadRequest)),
            anderes => panic!("erwartet Absage, bekam {anderes:?}"),
        }
        assert!(naechster_audiobefehl(&mut lesegriff).is_none());

        // Die Kontrolle: vollstaendig und im Umfang.
        assert!(matches!(
            antwort(
                &s,
                r#"{"type":"seqNoteAus","id":13,"stimme":"bass","note":48,"instanz":7}"#
            ),
            Event::Ok { id: 13 }
        ));
        assert!(matches!(
            naechster_audiobefehl(&mut lesegriff),
            Some(AudioBefehl::Seq(_, SeqBefehl::NoteAus(_, Some(_))))
        ));
    }

    /// Ein Zustand, an dem die freie Aufnahme schreiben kann: Der Sequenzer
    /// „laeuft" (`nimm_auf` schreibt sonst nichts), und die Rate steht.
    fn zustand_mit_laufendem_sequenzer() -> (Arc<AppState>, rtrb::Consumer<AudioBefehl>) {
        use std::sync::atomic::Ordering;
        let (s, lesegriff) = zustand_mit_ring(64);
        {
            let griff = s.audio();
            let t = griff.as_ref().expect("Audiogriff im Test").telemetrie();
            t.seq_laeuft.store(true, Ordering::Relaxed);
            t.abtastrate.store(48_000, Ordering::Relaxed);
        }
        (s, lesegriff)
    }

    /// Was ein Tastendruck im Befehlsring hinterlassen hat: die Note, die
    /// klingt, und die Note, die als Schritt ins Muster geht.
    fn klang_und_schritt(lesegriff: &mut rtrb::Consumer<AudioBefehl>) -> (Option<u8>, Option<u8>) {
        let (mut klang, mut schritt) = (None, None);
        while let Some(befehl) = naechster_audiobefehl(lesegriff) {
            match befehl {
                AudioBefehl::Seq(_, SeqBefehl::NoteAn(_, note, ..)) => klang = Some(note),
                AudioBefehl::Seq(_, SeqBefehl::SchrittNote(_, _, note)) => schritt = Some(note),
                _ => {}
            }
        }
        (klang, schritt)
    }

    /// `seqNoteAn` nimmt den ganzen MIDI-Umfang an, das Schrittraster traegt 24 bis 60
    /// und klemmt alles andere.
    ///
    /// Geprueft wird zuerst der Mangel selbst: Geht nach dem Tastendruck
    /// eine Note ins Muster, dann steht dort die gespielte. Erst danach, wie
    /// die Absage aussieht.
    #[test]
    fn die_aufnahme_schreibt_nie_einen_anderen_ton_als_den_gespielten() {
        let raster = Some(crate::server::seq_aufnahme::Raster::Sechzehntel);
        let bass = crate::audio::Stimme::Bass.index();
        for note in [0u8, 23, 24, 48, 60, 61, 84, 127] {
            let (s, mut lesegriff) = zustand_mit_laufendem_sequenzer();
            let spiegel = s.seq(Seqadresse::Global);
            let vorher = (spiegel.seq_muster()[bass], spiegel.seq_noten_alle()[bass]);
            let befehl: Command = serde_json::from_str(&format!(
                r#"{{"type":"seqNoteAn","id":7,"stimme":"bass","note":{note},"velocity":100}}"#
            ))
            .unwrap();
            let antwort = beantworte_mit_aufnahme(&s, raster, befehl);
            let (klang, schritt) = klang_und_schritt(&mut lesegriff);
            let nachher = (spiegel.seq_muster()[bass], spiegel.seq_noten_alle()[bass]);

            // Der Mangel selbst — vor jeder Aussage darueber, wie die
            // Antwort aussieht.
            if schritt.is_some() {
                assert_eq!(
                    nachher.1[0], note,
                    "es klang {klang:?}, aufgenommen wurde Note {note}, im Muster steht {}",
                    nachher.1[0]
                );
            }

            if (crate::audio::MIN_NOTE..=crate::audio::MAX_NOTE).contains(&note) {
                assert!(
                    matches!(antwort, Event::Ok { id: 7 }),
                    "Note {note} liegt im Raster: {antwort:?}"
                );
                assert_eq!(klang, Some(note), "sie klingt");
                assert_eq!(schritt, Some(note), "und sie geht als Schritt in den Ring");
                assert!(nachher.0[0], "der Schritt ist gesetzt");
                assert_eq!(nachher.1[0], note, "mit der gespielten Tonhoehe");
            } else {
                match antwort {
                    Event::Error { code, message, .. } => {
                        assert!(matches!(code, ErrorCode::BadRequest));
                        assert!(
                            message.contains(&note.to_string())
                                && message.contains("24")
                                && message.contains("60")
                                && message.contains("Aufnahme"),
                            "die Absage nennt Ton, Umfang und Grund: {message}"
                        );
                    }
                    anderes => panic!(
                        "Note {note} bei laufender Aufnahme: erwartet eine Absage, bekam {anderes:?}"
                    ),
                }
                assert_eq!(klang, None, "eine abgewiesene Note klingt nicht");
                assert_eq!(schritt, None, "und sie setzt keine Zelle");
                assert_eq!(nachher, vorher, "das Muster bleibt, wie es war");
            }
        }
    }

    /// Die Kontrolle: Ohne Aufnahme bleibt der Umfang der Klaviatur der ganze
    /// MIDI-Umfang, und nichts geht ins Muster. Ohne sie belegte der Test darueber nur,
    /// dass irgendetwas abgewiesen wird — und nicht, dass der Melder einen Ton
    /// ausserhalb des Rasters ueberhaupt klingen sieht.
    #[test]
    fn ohne_aufnahme_spielt_die_klaviatur_den_ganzen_umfang() {
        let bass = crate::audio::Stimme::Bass.index();
        for note in [0u8, 23, 61, 84, 127] {
            let (s, mut lesegriff) = zustand_mit_laufendem_sequenzer();
            let spiegel = s.seq(Seqadresse::Global);
            let vorher = (spiegel.seq_muster()[bass], spiegel.seq_noten_alle()[bass]);
            let befehl: Command = serde_json::from_str(&format!(
                r#"{{"type":"seqNoteAn","id":7,"stimme":"bass","note":{note},"velocity":100}}"#
            ))
            .unwrap();
            let antwort = beantworte_mit_aufnahme(&s, None, befehl);
            assert!(
                matches!(antwort, Event::Ok { id: 7 }),
                "Note {note} ohne Aufnahme: {antwort:?}"
            );
            assert_eq!(klang_und_schritt(&mut lesegriff), (Some(note), None));
            let nachher = (spiegel.seq_muster()[bass], spiegel.seq_noten_alle()[bass]);
            assert_eq!(nachher, vorher, "ohne Aufnahme schreibt niemand ins Muster");
        }
    }

    /// `nimm_auf` klemmt auch dann nicht, wenn ein Aufrufer die Pruefung vergisst:
    /// Ein Ton ausserhalb des Rasters wird nicht geschrieben — weder in den Ring noch
    /// in den Spiegel.
    ///
    /// Die Kontrolle steht darunter.
    #[test]
    fn nimm_auf_schreibt_keinen_ton_ausserhalb_des_rasters() {
        use crate::server::seq_aufnahme::{Raster, nimm_auf};
        let (s, mut lesegriff) = zustand_mit_laufendem_sequenzer();
        let bass = crate::audio::Stimme::Bass;
        let spiegel = s.seq(Seqadresse::Global);
        let vorher = (
            spiegel.seq_muster()[bass.index()],
            spiegel.seq_noten_alle()[bass.index()],
        );
        for note in [0u8, 23, 61, 84, 127] {
            assert_eq!(
                nimm_auf(&s, Seqadresse::Global, Raster::Sechzehntel, bass, note, 100),
                None,
                "Note {note} kann kein Schritt tragen"
            );
            assert_eq!(klang_und_schritt(&mut lesegriff), (None, None));
            let nachher = (
                spiegel.seq_muster()[bass.index()],
                spiegel.seq_noten_alle()[bass.index()],
            );
            assert_eq!(nachher, vorher, "Note {note} hat das Muster veraendert");
        }
        assert_eq!(
            nimm_auf(&s, Seqadresse::Global, Raster::Sechzehntel, bass, 48, 100),
            Some(0)
        );
        assert_eq!(klang_und_schritt(&mut lesegriff), (None, Some(48)));
        assert!(spiegel.seq_muster()[bass.index()][0]);
        assert_eq!(spiegel.seq_noten_alle()[bass.index()][0], 48);
    }

    /// Aufgenommen wird der Schritt, den man hörte.
    #[test]
    fn die_aufnahme_meint_den_gehoerten_schritt() {
        use crate::server::seq_aufnahme::{Raster, nimm_auf};
        use std::sync::atomic::Ordering;
        let (s, _lesegriff) = zustand_mit_laufendem_sequenzer();
        let nimm = |sample: f64, latenz_us: u32| {
            {
                let griff = s.audio();
                let t = griff.as_ref().expect("Audiogriff im Test").telemetrie();
                t.setze_seq_bpm(138.0);
                t.seq_sample.store(sample as u64, Ordering::Relaxed);
                t.ausgabelatenz_us.store(latenz_us, Ordering::Relaxed);
            }
            let bass = crate::audio::Stimme::Bass;
            nimm_auf(&s, Seqadresse::Global, Raster::Sechzehntel, bass, 48, 100)
        };
        let schritt = 60.0 * 48_000.0 / (138.0 * 4.0);
        let gerechnet = 5.0 * schritt + 0.112 * 48_000.0;
        assert_eq!(nimm(gerechnet, 112_000), Some(5));
        assert_eq!(nimm(gerechnet, 0), Some(6), "Kontrolle");
        assert_eq!(nimm(480.0, 112_000), Some(0));
    }

    /// Ein migriertes Legacy-Muster wird zur globalen Sequenzer-Zeitlinie,
    /// und seine vier Spuren landen auf Kick, Snare, HiHat und Bass.
    ///
    /// Geprueft wird die Wahl der Adresse, nicht nur, dass es laeuft. Die globale
    /// Arrangementzeitlinie waere die falsche: Sie traegt `ClipStart`.
    #[test]
    fn zeitlinie_legt_die_spuren_des_globalen_sequenzers_auf_die_stimmen() {
        let roh = serde_json::json!({
            "bpm": 120.0,
            "laeuft": true,
            "stimmen": 4,
            "muster": [[true], [], [], [true]]
        });
        let projekt = crate::projekt::migration::migrate(&roh, "ws-muster").unwrap();
        let uebersetzt =
            super::zeitlinie_aus_projekt("ws-muster", &projekt, None, None, 48_000).unwrap();
        assert_eq!(uebersetzt.quelle, "globalSequencer");
        assert_eq!(uebersetzt.routen.len(), 4, "vier Spuren, vier Stimmen");
        assert_eq!(uebersetzt.routen[0].1, crate::audio::Stimme::Kick);
        assert_eq!(uebersetzt.routen[1].1, crate::audio::Stimme::Snare);
        assert_eq!(uebersetzt.routen[2].1, crate::audio::Stimme::HiHat);
        assert_eq!(uebersetzt.routen[3].1, crate::audio::Stimme::Bass);
        assert!(
            uebersetzt.ereignisse > 0,
            "zwei gesetzte Schritte ergeben Ereignisse"
        );
        // Kontrolle: Ein Projekt ohne Muster darf nicht dieselbe Quelle
        // melden, sonst misst die Zusicherung daruber nichts.
        let leer = crate::projekt::migration::migrate(
            &serde_json::json!({ "v": 2, "tempo": 120.0, "spuren": 1, "clips": [] }),
            "ws-leer",
        )
        .unwrap();
        let ohne = super::zeitlinie_aus_projekt("ws-leer", &leer, None, None, 48_000).unwrap();
        assert_eq!(ohne.quelle, "globalArrangement");
        assert!(ohne.muster.is_none());
    }

    #[test]
    fn zeitlinienbindung_nennt_das_gespielte_muster_und_verbirgt_aktive_ketten() {
        let mut projekt = crate::projekt::migration::migrate(
            &serde_json::json!({"bpm":120.0,"laeuft":true,"stimmen":4,"muster":[[true],[],[],[]]}),
            "ws-musterbindung",
        )
        .unwrap();
        let mut zweites = projekt.patterns[0].clone();
        zweites.id = crate::projekt::ObjectId(format!("{}:zweites", zweites.id.0));
        zweites.notes.clear();
        let gespielt = zweites.id.clone();
        projekt.patterns.push(zweites);
        let state = &mut projekt.global_sequencer.as_mut().unwrap().state;
        state.pattern_ids.push(gespielt.clone());
        state.playing_pattern_id = gespielt.clone();
        assert_ne!(state.selected_pattern_id, gespielt);
        state.chain_enabled = false;
        state.chain.clear();
        let einzeln = super::zeitlinie_aus_projekt("test", &projekt, None, None, 48_000).unwrap();
        assert_eq!(
            einzeln.muster.as_deref(),
            Some(gespielt.0.as_str()),
            "die Einzelmusterquelle nennt das gespielte statt des ausgewaehlten Musters"
        );
        let state = &mut projekt.global_sequencer.as_mut().unwrap().state;
        state.chain_enabled = true;
        state
            .chain
            .push(crate::projekt::PatternRepeat::new(gespielt.clone(), 2));
        let kette = super::zeitlinie_aus_projekt("test", &projekt, None, None, 48_000).unwrap();
        assert!(
            kette.muster.is_none(),
            "Kettenposition ist keine Einzelmusterposition"
        );
        projekt
            .global_sequencer
            .as_mut()
            .unwrap()
            .state
            .chain_enabled = false;
        let aus = super::zeitlinie_aus_projekt("test", &projekt, None, None, 48_000).unwrap();
        assert_eq!(aus.muster.as_deref(), Some(gespielt.0.as_str()));
    }

    /// Die Quelle sagt, was das Deck traegt — Muster oder Clips.
    ///
    /// Ein Projekt hat immer sechzehn Decks (`Project::with_id`); die Frage
    /// ist nie, ob es die Adresse gibt, sondern was an ihr haengt. Deck A
    /// steht hier auf „Sequenzer" und traegt Ereignisse; Deck B liegt auf
    /// Arrangement und traegt keine.
    #[test]
    fn zeitlinie_eines_decks_nennt_ihre_quelle() {
        let roh = serde_json::json!({
            "decks": [{
                "deck": "a",
                "inhalt": "sequenzer",
                "sequenzer": {
                    "bpm": 120.0,
                    "laeuft": true,
                    "stimmen": 4,
                    "muster": [[true], [], [], []]
                }
            }]
        });
        let mut projekt = crate::projekt::migration::migrate(&roh, "ws-deck").unwrap();
        // Deck B ausdruecklich auf Arrangement: Die Vorgabe jedes Decks ist
        // `TransportOwner::Live` (`TransportState::default`), und ohne diese
        // Zeile maesse die Kontrolle darunter denselben Weg wie Deck A.
        projekt.decks[1].transport.owner = crate::projekt::TransportOwner::Arrangement;
        let a = super::zeitlinie_aus_projekt("ws-deck", &projekt, Some(DeckId::A), None, 48_000)
            .unwrap();
        assert_eq!(a.quelle, "deckSequenzer");
        assert!(a.ereignisse > 0, "ein gesetzter Schritt ergibt Ereignisse");

        let b = super::zeitlinie_aus_projekt("ws-deck", &projekt, DeckId::neu(1), None, 48_000)
            .unwrap();
        assert_eq!(b.quelle, "deckArrangement");
        assert_eq!(b.ereignisse, 0, "ohne Clips traegt das Arrangement nichts");
    }

    /// Die Kontrolle steht in `seq_klangladen.rs`
    /// (`eigentuemerreihenfolge_behaelt_deaktivierte_stimmen_und_ueberspringt_audio`):
    /// Beim Sequenzer behaelt dieselbe ausgeschaltete erste Spur ihren Platz,
    /// und die zweite bleibt auf Stimme 2. Beide Regeln stehen nebeneinander.
    #[test]
    fn im_arrangement_ruecken_eingeschaltete_spuren_auf() {
        let mut projekt = crate::projekt::migration::migrate(
            &serde_json::json!({ "v": 2, "tempo": 120.0, "spuren": 3, "clips": [] }),
            "arrangement",
        )
        .unwrap();
        let global: Vec<usize> = projekt
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| t.deck_id.is_none())
            .map(|(i, _)| i)
            .collect();
        assert_eq!(global.len(), 3, "drei Spuren ohne Deck");
        let stimmen = |p: &crate::projekt::Project| -> Vec<usize> {
            let z = super::zeitlinie_aus_projekt("arrangement", p, None, None, 48_000).unwrap();
            assert_eq!(z.quelle, "globalArrangement");
            z.routen.iter().map(|route| route.1.index()).collect()
        };
        assert_eq!(
            stimmen(&projekt),
            [0, 1, 2],
            "alle an: Spur i bedient Stimme i"
        );

        projekt.tracks[global[0]].enabled = false;
        assert_eq!(
            stimmen(&projekt),
            [0, 1],
            "[A aus, B an, C an]: B liegt auf der ersten Stimme, C auf der zweiten"
        );

        projekt.tracks[global[0]].enabled = true;
        projekt.tracks[global[1]].enabled = false;
        assert_eq!(
            stimmen(&projekt),
            [0, 1],
            "[A an, B aus, C an]: C rueckt auf die zweite Stimme"
        );
    }

    /// Warum das Arrangement keine Plaetze haelt, an der reinen Funktion: eine Spur
    /// mehr, als es Stimmen gibt, die erste ausgeschaltet.
    ///
    /// Im Arrangement belegen die eingeschalteten alle Stimmen.
    #[test]
    fn stimmenplaetze_verbrauchen_im_arrangement_keine_stimme_fuer_ausgeschaltete() {
        let max = crate::audio::MAX_STIMMEN;
        let projekt = crate::projekt::migration::migrate(
            &serde_json::json!({ "v": 2, "tempo": 120.0, "spuren": 1, "clips": [] }),
            "plaetze",
        )
        .unwrap();
        let vorlage = projekt
            .tracks
            .iter()
            .find(|t| t.deck_id.is_none())
            .expect("eine Spur ohne Deck")
            .clone();
        let spuren: Vec<crate::projekt::Track> = (0..=max)
            .map(|i| {
                let mut spur = vorlage.clone();
                spur.id = crate::projekt::ObjectId(format!("spur-{i}"));
                spur.enabled = i != 0;
                spur
            })
            .collect();
        let namen = |plaetze: Vec<(usize, &crate::projekt::Track)>| -> Vec<(usize, String)> {
            plaetze
                .into_iter()
                .map(|(platz, spur)| (platz, spur.id.0.clone()))
                .collect()
        };

        let arrangement = namen(stimmenplaetze(spuren.iter().collect(), false));
        assert_eq!(
            arrangement.len(),
            max,
            "{max} eingeschaltete, {max} Stimmen"
        );
        assert_eq!(arrangement[0], (0, "spur-1".to_string()));
        assert_eq!(arrangement[max - 1], (max - 1, format!("spur-{max}")));

        let sequenzer = namen(stimmenplaetze(spuren.iter().collect(), true));
        assert_eq!(
            sequenzer.len(),
            max - 1,
            "Platz 1 bleibt leer, die letzte Spur bekommt keine Stimme"
        );
        assert_eq!(sequenzer[0], (1, "spur-1".to_string()));
        assert_eq!(sequenzer[max - 2], (max - 1, format!("spur-{}", max - 1)));
        assert!(!sequenzer.iter().any(|(_, id)| *id == format!("spur-{max}")));
    }

    /// `seqVoices` nimmt 16, 17, 31, 32, 33, 63 und 64 an, schickt ab der neunten Spur
    /// den Speicher mit und zieht Stimmenzahl und Spurbreite im Spiegel nach. 65 wird
    /// abgewiesen, bevor etwas geschieht: kein Befehl im Ring, Stimmenzahl und Breite
    /// im Spiegel unverändert.
    #[test]
    fn seq_voices_nimmt_bis_vierundsechzig_und_weist_fuenfundsechzig_vor_der_mutation_ab() {
        let (state, mut ring) = zustand_mit_ring(64);
        let spiegel = state.seq(Seqadresse::Global);
        assert_eq!(
            spiegel.seq_breite(),
            crate::audio::ALT_SPURBREITE,
            "ein frischer Sequenzer zeigt die Breite von gestern"
        );
        for (id, anzahl) in [
            (1u32, 16u8),
            (2, 17),
            (3, 31),
            (4, 32),
            (5, 33),
            (6, 63),
            (7, 64),
        ] {
            let antwort = beantworte(
                &state,
                Command::SeqVoices {
                    id,
                    anzahl,
                    seq_deck: None,
                },
            );
            assert!(
                matches!(antwort, Event::Ok { .. }),
                "{anzahl} Stimmen: {antwort:?}"
            );
            match naechster_audiobefehl(&mut ring) {
                Some(AudioBefehl::Seq(Seqadresse::Global, SeqBefehl::Spurspeicher(_, n))) => {
                    assert_eq!(n, anzahl, "der Speicher kommt mit der Zahl {anzahl}");
                }
                anders => panic!("{anzahl} Stimmen brauchen einen Spurspeicher: {anders:?}"),
            }
            assert_eq!(spiegel.seq_stimmen(), anzahl);
            assert_eq!(spiegel.seq_breite(), usize::from(anzahl).max(16));
        }
        let antwort = beantworte(
            &state,
            Command::SeqVoices {
                id: 5,
                anzahl: 65,
                seq_deck: None,
            },
        );
        assert!(
            matches!(
                antwort,
                Event::Error {
                    code: ErrorCode::BadRequest,
                    ..
                }
            ),
            "65 Stimmen gibt es nicht: {antwort:?}"
        );
        assert!(
            naechster_audiobefehl(&mut ring).is_none(),
            "die 65 geht nicht in den Ring"
        );
        assert_eq!(spiegel.seq_stimmen(), 64, "der Spiegel bleibt bei 64");
        assert_eq!(spiegel.seq_breite(), 64);

        // Zurück auf zwölf: Die Breite bleibt (die Spuren 13 bis 64 behalten
        // ihre Zeilen im Bericht und in der Datei), die Stimmenzahl folgt.
        assert!(matches!(
            beantworte(
                &state,
                Command::SeqVoices {
                    id: 6,
                    anzahl: 12,
                    seq_deck: None,
                },
            ),
            Event::Ok { .. }
        ));
        assert_eq!(spiegel.seq_stimmen(), 12);
        assert_eq!(spiegel.seq_breite(), 64, "die Breite schrumpft nicht");
    }

    /// Der globale Sequenzer und sechzehn Deck-Sequenzer mit je 16 Spuren füllen sie. Eine 17.
    /// Spur irgendwo wird abgewiesen, bevor etwas geschieht — kein Befehl im Ring, der Spiegel
    /// unverändert —, ebenso ein Deck, das mit zu vielen Spuren im Spiegel Sequenzer werden will.
    /// Kontrolle: Gibt ein anderer Sequenzer eine Spur ab, darf dieser 17; 32 an einem einzelnen
    /// Sequenzer bleiben möglich, solange die Summe stimmt.
    #[test]
    fn alle_sequenzer_zusammen_bleiben_unter_der_gesamtgrenze() {
        use crate::server::protocol::Deckinhalt;
        use crate::server::state::SPUREN_GESAMT_MAX;
        let (state, mut ring) = zustand_mit_ring(64);
        let deck_c = DeckId::neu(2).expect("Deck C");
        let deck_p = DeckId::neu(15).expect("Deck P");
        state.spiegle(|m| m.aktive_kanaele = crate::deck::MAX_KANAELE as u8);
        assert_eq!(SPUREN_GESAMT_MAX, 272);
        state.seq(Seqadresse::Global).setze_seq_stimmen(16);
        for deck in DeckId::alle() {
            state.setze_deck_inhalt(deck, Deckinhalt::Sequenzer);
            state.seq(Seqadresse::Deck(deck)).setze_seq_stimmen(16);
        }
        let stimmen = |id: u32, anzahl: u8, seq_deck: Option<DeckId>| {
            beantworte(
                &state,
                Command::SeqVoices {
                    id,
                    anzahl,
                    seq_deck,
                },
            )
        };
        let abgewiesen = |antwort: &Event| {
            matches!(
                antwort,
                Event::Error {
                    code: ErrorCode::BadRequest,
                    ..
                }
            )
        };

        // 272 belegt: eine 17. Spur am globalen und an Deck C geht nicht.
        let antwort = stimmen(1, 17, None);
        assert!(abgewiesen(&antwort), "{antwort:?}");
        let antwort = stimmen(2, 17, Some(deck_c));
        assert!(abgewiesen(&antwort), "{antwort:?}");
        assert!(naechster_audiobefehl(&mut ring).is_none(), "nichts im Ring");
        assert_eq!(state.seq(Seqadresse::Global).seq_stimmen(), 16);
        assert_eq!(state.seq(Seqadresse::Deck(deck_c)).seq_stimmen(), 16);
        // Gleich viele geht immer.
        assert!(matches!(stimmen(3, 16, None), Event::Ok { .. }));
        assert!(naechster_audiobefehl(&mut ring).is_some());

        // Kontrolle: Deck A gibt eine Spur ab, dann darf der globale 17.
        assert!(matches!(stimmen(4, 15, Some(DeckId::A)), Event::Ok { .. }));
        assert!(matches!(stimmen(5, 17, None), Event::Ok { .. }));
        while naechster_audiobefehl(&mut ring).is_some() {}

        // Ein Deck, das kein Sequenzer ist, zählt nicht: P auf Track macht 16 Spuren frei,
        // und der globale darf 32.
        state.setze_deck_inhalt(deck_p, Deckinhalt::Track);
        assert!(matches!(stimmen(6, 32, None), Event::Ok { .. }));
        while naechster_audiobefehl(&mut ring).is_some() {}

        // P zurück auf Sequenzer brächte seine 16 Spuren mit: 32 + 15 + 14 × 16 + 16 = 287.
        let antwort = beantworte(
            &state,
            Command::DeckInhalt {
                id: 7,
                deck: deck_p,
                inhalt: Deckinhalt::Sequenzer,
            },
        );
        assert!(abgewiesen(&antwort), "{antwort:?}");
        assert_eq!(state.deck_inhalt(deck_p), Deckinhalt::Track);
        assert!(
            naechster_audiobefehl(&mut ring).is_none(),
            "kein Sequenzer im Ring"
        );
        // Kontrolle: Mit einem Spiegel von einer Spur passt es (32 + 15 + 224 + 1 = 272).
        state.seq(Seqadresse::Deck(deck_p)).setze_seq_stimmen(1);
        assert!(matches!(
            beantworte(
                &state,
                Command::DeckInhalt {
                    id: 8,
                    deck: deck_p,
                    inhalt: Deckinhalt::Sequenzer,
                },
            ),
            Event::Ok { .. }
        ));
        assert_eq!(state.deck_inhalt(deck_p), Deckinhalt::Sequenzer);
    }

    /// Der Sequenzerbericht ist so breit wie der Sequenzer.
    ///
    /// Ohne Erweiterung trägt jede Liste je Spur sechzehn Einträge. Nach `seqVoices 20`
    /// sind es zwanzig, im Kanalzug ebenso, auch wenn die Spuren 17 bis 20 neutral
    /// stehen.
    #[test]
    fn der_sequenzerbericht_zeigt_sechzehn_spuren_bis_jemand_erweitert() {
        let (state, mut ring) = zustand_mit_ring(64);
        let laengen = |state: &Arc<AppState>| -> Vec<usize> {
            let s = state.status().expect("Statusbericht").sequenzer;
            vec![
                s.spielweisen.len(),
                s.muster.len(),
                s.noten_stimmen.len(),
                s.velocity.len(),
                s.ratchets.len(),
                s.choke.len(),
                s.klaenge.len(),
                s.klang_werte.len(),
                s.presets.len(),
                s.clip_namen.len(),
                s.clip_ausschnitte.len(),
            ]
        };
        let kanalzug_laenge = |state: &Arc<AppState>| {
            let wert =
                serde_json::to_value(state.status().expect("Statusbericht").zu_ereignis()).unwrap();
            wert["sequenzer"]["kanalzug"]["seqStimmeGainDb"]
                .as_array()
                .map(Vec::len)
        };
        assert_eq!(
            laengen(&state),
            vec![16; 11],
            "ohne Erweiterung sechzehn je Liste"
        );
        assert_eq!(kanalzug_laenge(&state), Some(16));

        assert!(matches!(
            beantworte(
                &state,
                Command::SeqVoices {
                    id: 1,
                    anzahl: 20,
                    seq_deck: None,
                },
            ),
            Event::Ok { .. }
        ));
        assert!(naechster_audiobefehl(&mut ring).is_some());
        assert_eq!(
            laengen(&state),
            vec![20; 11],
            "Spur 17 bis 20 stehen im Bericht"
        );
        assert_eq!(kanalzug_laenge(&state), Some(20));
    }

    /// Eine Automationsspur auf `fader` findet ihr Deck.
    ///
    /// Und zwei Spuren desselben Namens auf zwei Decks bekommen zwei
    /// Bindungen — der Parameterhandle ist fuer beide derselbe, erst der
    /// Objekthandle des Decks trennt sie.
    #[test]
    fn zeitlinie_bindet_fader_und_send_an_ihr_deck() {
        use crate::projekt::{
            AutomationLane, AutomationMode, AutomationPoint, Clip, ClipContent, MusicalTime,
            ObjectId,
        };

        let roh = serde_json::json!({
            "v": 2, "tempo": 120.0, "spuren": [{ "name": "A" }], "clips": []
        });
        let mut projekt = crate::projekt::migration::migrate(&roh, "ws-fader").unwrap();
        let audiospur = projekt.tracks[0].id.clone();
        let arrangement = projekt.root_arrangement_id.clone();
        // Ein leeres Projekt hat ein Arrangement der Laenge null; die Clips
        // unten brauchen Platz, sonst liegen sie hinter seinem Ende.
        // Und eine Automationsspur: `validation` verlangt, dass die
        // Inhaltsrolle des Clips zu der seiner Spur passt.
        let spur = ObjectId("automationsspur".into());
        let mut automationsspur = projekt.tracks[0].clone();
        automationsspur.id = spur.clone();
        automationsspur.name = "Automation".into();
        automationsspur.content = crate::projekt::TrackContent::Automation;
        projekt.tracks.push(automationsspur);
        if let Some(wurzel) = projekt
            .arrangements
            .iter_mut()
            .find(|a| a.id == arrangement)
        {
            wurzel.length = MusicalTime::ticks(7_680);
            wurzel.track_ids.push(spur.clone());
        }

        // Drei Spuren: Fader auf Deck A, Send auf Deck B, und eine dritte,
        // die auf eine Audiospur statt auf ein Deck zeigt.
        let ziele = [
            ("lane-a", "fader", projekt.decks[0].id.clone()),
            ("lane-b", "send", projekt.decks[1].id.clone()),
            ("lane-x", "fader", audiospur.clone()),
        ];
        for (id, parameter, ziel) in &ziele {
            projekt.automation.push(AutomationLane {
                id: ObjectId((*id).into()),
                target_id: ziel.clone(),
                effect_id: None,
                rhythmus: None,
                parameter: (*parameter).into(),
                enabled: true,
                mode: AutomationMode::Read,
                points: vec![
                    AutomationPoint {
                        id: ObjectId(format!("{id}:p0")),
                        at: MusicalTime::ZERO,
                        value: 1.0,
                        curve: "linear".into(),
                    },
                    AutomationPoint {
                        id: ObjectId(format!("{id}:p1")),
                        at: MusicalTime::ticks(1_920),
                        value: 0.2,
                        curve: "linear".into(),
                    },
                ],
            });
            projekt.clips.push(Clip {
                muted: false,
                color: None,
                id: ObjectId(format!("{id}:clip")),
                name: (*id).into(),
                arrangement_id: arrangement.clone(),
                track_id: spur.clone(),
                start: MusicalTime::ZERO,
                duration: MusicalTime::ticks(3_840),
                gain_db: 0.0,
                fades: crate::projekt::Fades::default(),
                content: ClipContent::Automation {
                    automation_id: ObjectId((*id).into()),
                    offset: MusicalTime::ZERO,
                },
                processing: Vec::new(),
                polarity: false,
                offset_ms: 0.0,
                pitch_semitones: 0.0,
                pitch_mode: crate::projekt::PitchMode::Speed,
            });
        }

        let uebersetzt =
            super::zeitlinie_aus_projekt("ws-fader", &projekt, None, None, 48_000).unwrap();
        assert!(
            uebersetzt.ereignisse > 0,
            "die Punkte der Spuren ergeben Ereignisse"
        );
        let ziele: Vec<crate::audio::AutomationsZiel> = uebersetzt
            .kanal_parameter
            .iter()
            .map(|&(_, _, ziel)| ziel)
            .collect();
        assert_eq!(
            ziele,
            vec![
                crate::audio::AutomationsZiel::KanalFader { deck: 0 },
                crate::audio::AutomationsZiel::KanalSend { deck: 1 },
            ],
            "die dritte Spur zeigt auf kein Deck und bleibt ungebunden"
        );
        // Zwei verschiedene Objekthandles — sonst traefen beide denselben
        // Kanal, und die Trennung waere nur behauptet.
        assert_ne!(
            uebersetzt.kanal_parameter[0].1,
            uebersetzt.kanal_parameter[1].1
        );
        // Und das Routing nimmt beide an.
        let mut routing = crate::audio::EreignisRouting::neu(&uebersetzt.routen).unwrap();
        for &(parameter, objekt, ziel) in &uebersetzt.kanal_parameter {
            routing = routing.binde_parameter_an(parameter, objekt, ziel).unwrap();
        }

        // Kontrolle: Ein unbekannter Parametername bindet nichts.
        for lane in &mut projekt.automation {
            lane.parameter = "lautstaerke".into();
        }
        let ohne = super::zeitlinie_aus_projekt("ws-fader", &projekt, None, None, 48_000).unwrap();
        assert!(ohne.kanal_parameter.is_empty());
    }

    /// Ohne laufende Ausgabe gibt es keinen Planungsdienst — und dann sagt
    /// `seqZeitlinieStopp` das, statt Erfolg zu melden.
    #[test]
    fn zeitlinie_stopp_ohne_planungsdienst_sagt_ab() {
        let (s, _lesegriff) = zustand_mit_ring(8);
        let ereignis = antwort(&s, r#"{"type":"seqZeitlinieStopp","id":7}"#);
        match ereignis {
            Event::Error { code, id, .. } => {
                assert!(matches!(code, ErrorCode::BadRequest));
                assert_eq!(id, Some(7));
            }
            anderes => panic!("erwartet eine Absage, bekam {anderes:?}"),
        }
    }

    /// Der Watch lässt die eigene Sitzung bewusst aus. Gebundener Start
    /// und Halt müssen ihr deshalb neben `ok` die neue Quittung liefern.
    #[test]
    fn gebundener_transport_liefert_eigene_zeitlinie_und_altes_ok() {
        for adresse in [255, 0, 15] {
            let (state, _ring) = zustand_mit_ring(8);
            for (schritt, spielend) in [true, false, true].into_iter().enumerate() {
                let quittung = Event::SeqZeitlinie {
                    id: 71 + schritt as u32,
                    transport_revision: 0,
                    session_id: None,
                    projekt: None,
                    revision: spielend.then(|| "revision".into()),
                    muster: None,
                    stream_epoche: 1,
                    zeitlinien_epoche: spielend.then_some(9),
                    aktiv: spielend,
                    spielend,
                    adresse,
                    quelle: "globalSequencer",
                    spuren: 1,
                    ereignisse: 8,
                    stand: super::super::protocol::EreignisStatus {
                        stream_epoche: 1,
                        geraeteframe: 0,
                        plan_unterlaeufe: 0,
                        spaete_ereignisse: 0,
                        rueckgabe_parkierungen: 0,
                        planungsfehler: 0,
                        vorgefuellte_pakete: 3,
                        dienst_beendet: false,
                    },
                    folgen: false,
                    hinweise: Vec::new(),
                    wartend: None,
                    wartet: false,
                    rest_takte: None,
                };
                let quittung = state.melde_seq_zeitlinie(
                    quittung,
                    42,
                    (schritt == 0).then(|| "gebunden".into()),
                );
                let (meldung, antwort) = super::gebundene_transportantwort(quittung);
                assert!(matches!(antwort, Event::Ok { id } if id == 71 + schritt as u32));
                let meldung = meldung.expect("eigene Sitzung braucht die Quittung vor ok");
                assert!(matches!(
                    &meldung,
                    Event::SeqZeitlinie {
                        session_id: Some(42), projekt: Some(name),
                        transport_revision, adresse: ziel, spielend: laeuft, ..
                    } if name == "gebunden" && *transport_revision == schritt as u64 + 1
                        && *ziel == adresse && *laeuft == spielend
                ));
                let speicher = state.seq_zeitlinien_abonnieren();
                let index = if adresse == 255 {
                    0
                } else {
                    usize::from(adresse) + 1
                };
                assert_eq!(
                    serde_json::to_value(&meldung).unwrap(),
                    serde_json::to_value(&speicher.borrow()[index]).unwrap(),
                    "eigene und fremde Sitzung erhalten dieselbe bestätigte Revision"
                );
            }
        }
        let absage = super::fehler(7, ErrorCode::BadRequest, "kein Plan".into());
        let (meldung, antwort) = super::gebundene_transportantwort(absage);
        assert!(meldung.is_none(), "Absage darf keinen Transport erfinden");
        assert!(matches!(antwort, Event::Error { id: Some(7), .. }));
    }

    /// `seqSpielweise` schickt Modus und Halt als zwei Befehle, und der
    /// Halt nur, wenn er im Befehl steht.
    #[test]
    fn spielweise_schickt_modus_und_halt_getrennt() {
        let (s, mut ring) = zustand_mit_ring(64);
        assert!(matches!(
            antwort(
                &s,
                r#"{"type":"seqSpielweise","id":1,"stimme":"bass","modus":"glide","sustain":true}"#
            ),
            Event::Ok { .. }
        ));
        let ersatz = naechster_audiobefehl(&mut ring);
        // 12 ms bei 48 kHz sind 576 Frames — die Umrechnung macht der
        // Steuer-Pfad, nicht der Callback.
        assert!(
            matches!(
                ersatz,
                Some(AudioBefehl::Seq(
                    Seqadresse::Global,
                    SeqBefehl::Spielweise(
                        crate::audio::Stimme::Bass,
                        crate::audio::StimmenModus::Glide { gleit_frames: 576 }
                    )
                ))
            ),
            "{ersatz:?}"
        );
        assert!(matches!(
            naechster_audiobefehl(&mut ring),
            Some(AudioBefehl::Seq(
                Seqadresse::Global,
                SeqBefehl::Sustain(crate::audio::Stimme::Bass, true)
            ))
        ));
        assert!(naechster_audiobefehl(&mut ring).is_none());

        // Ohne `sustain` bleibt der Halt unberuehrt: nur ein Befehl.
        assert!(matches!(
            antwort(
                &s,
                r#"{"type":"seqSpielweise","id":2,"stimme":"kick","modus":"mono","seqDeck":"b"}"#
            ),
            Event::Ok { .. }
        ));
        assert!(matches!(
            naechster_audiobefehl(&mut ring),
            Some(AudioBefehl::Seq(
                Seqadresse::Deck(DeckId::B),
                SeqBefehl::Spielweise(crate::audio::Stimme::Kick, crate::audio::StimmenModus::Mono)
            ))
        ));
        assert!(naechster_audiobefehl(&mut ring).is_none());
    }

    #[test]
    fn sync_phase_beginnt_korrektur_erst_nach_erfolgreichem_ring_push() {
        let (s, mut lesegriff) = zustand_mit_ring(8);
        richte_sync_ein(&s, true, true);
        s.audio().as_ref().expect("Audiogriff").ring_vollschreiben();

        erwarte_ueberlastet(antwort(&s, r#"{"type":"syncPhase","id":301,"deck":"b"}"#));
        assert_eq!(
            s.sync_grundpitch(DeckId::B),
            None,
            "ein verworfener Nudge darf keine Korrektur vortaeuschen"
        );

        leere_ring(&mut lesegriff);
        assert!(matches!(
            antwort(&s, r#"{"type":"syncPhase","id":302,"deck":"b"}"#),
            Event::Ok { id: 302 }
        ));
        assert_eq!(s.sync_grundpitch(DeckId::B), Some(1.0));
        match naechster_audiobefehl(&mut lesegriff).expect("Phasen-Pitch im Ring") {
            AudioBefehl::DeckPitch(DeckId::B, pitch) => {
                assert!(
                    pitch > 1.0,
                    "der Versatz braucht einen positiven Nudge: {pitch}"
                )
            }
            anderes => panic!("falscher Phasenbefehl: {anderes:?}"),
        }
    }

    #[test]
    fn sync_tempo_behaelt_korrektur_bei_vollem_ring_und_darf_im_stand_laufen() {
        let (s, mut lesegriff) = zustand_mit_ring(8);
        // Beide pausiert: Nur Phase braucht laufende Decks. Tempo kommt allein
        // aus den beiden Grids und bleibt im Stand bewusst erlaubt.
        richte_sync_ein(&s, false, false);
        s.starte_korrektur(DeckId::B, 1.07, 5.0);
        s.audio().as_ref().expect("Audiogriff").ring_vollschreiben();

        erwarte_ueberlastet(antwort(&s, r#"{"type":"syncTempo","id":303,"deck":"b"}"#));
        assert_eq!(
            s.sync_grundpitch(DeckId::B),
            Some(1.07),
            "ein verworfener Tempo-Pitch darf den laufenden Nudge nicht vergessen"
        );

        leere_ring(&mut lesegriff);
        assert!(matches!(
            antwort(&s, r#"{"type":"syncTempo","id":304,"deck":"b"}"#),
            Event::Ok { id: 304 }
        ));
        assert_eq!(
            s.sync_grundpitch(DeckId::B),
            None,
            "erst der eingereihte Tempo-Pitch beendet die alte Korrektur"
        );
        match naechster_audiobefehl(&mut lesegriff).expect("Tempo-Pitch im Ring") {
            AudioBefehl::DeckPitch(DeckId::B, pitch) => {
                assert!((pitch - 0.9375).abs() < 1e-12, "Tempo-Faktor: {pitch}")
            }
            anderes => panic!("falscher Tempobefehl: {anderes:?}"),
        }
    }

    #[test]
    fn unmittelbar_folgender_sync_nimmt_den_eingereihten_masterpitch() {
        use std::sync::atomic::Ordering;

        let (s, mut lesegriff) = zustand_mit_ring(32);
        let c = DeckId::neu(2).expect("Deck C");
        s.setze_beatgrid(DeckId::B, Some((0.0, 0.5)));
        s.setze_beatgrid(c, Some((0.0, 0.5)));
        {
            let griff = s.audio();
            let audio = griff.as_ref().expect("Audiogriff");
            for deck in [DeckId::B, c] {
                let dt = &audio.telemetrie().decks[deck.index()];
                dt.rate.store(48_000, Ordering::Relaxed);
                dt.position.store(0, Ordering::Relaxed);
            }
            // Das ist der alte Nudge, den die Callback-Telemetrie noch meldet.
            audio.telemetrie().decks[DeckId::B.index()].setze_pitch(0.92);
        }

        assert!(matches!(
            antwort(&s, r#"{"type":"setPitch","id":320,"deck":"b","prozent":0}"#),
            Event::Ok { id: 320 }
        ));
        assert!(matches!(
            antwort(&s, r#"{"type":"setSyncMaster","id":321,"deck":"b"}"#),
            Event::Ok { id: 321 }
        ));
        assert!(matches!(
            antwort(
                &s,
                r#"{"type":"setPitch","id":322,"deck":"c","prozent":-8}"#
            ),
            Event::Ok { id: 322 }
        ));
        assert!(matches!(
            antwort(&s, r#"{"type":"syncTempo","id":323,"deck":"c"}"#),
            Event::Ok { id: 323 }
        ));

        let befehle: Vec<_> = std::iter::from_fn(|| lesegriff.pop().ok()).collect();
        assert!(
            matches!(
                befehle.last(),
                Some(AudioBefehl::DeckPitch(ziel, faktor)) if *ziel == c && (*faktor - 1.0).abs() < 1e-12
            ),
            "unmittelbarer Sync muss den Ring-Sollwert des Masters nehmen: {befehle:?}"
        );
        assert_eq!(s.deck_pitch_ziel(DeckId::B), 1.0);
        assert_eq!(s.deck_pitch_ziel(c), 1.0);
        assert_eq!(
            s.deck_pitch(DeckId::B),
            0.92_f32 as f64,
            "die bestaetigte Ist-Telemetrie bleibt davon getrennt"
        );
    }

    #[test]
    fn dauer_sync_gleicht_beim_einschalten_auch_im_stand_das_tempo_an() {
        let (s, mut lesegriff) = zustand_mit_ring(8);
        richte_sync_ein(&s, false, false);

        assert!(matches!(
            antwort(
                &s,
                r#"{"type":"setSyncDauer","id":313,"deck":"b","an":true}"#
            ),
            Event::Ok { id: 313 }
        ));
        assert!(s.sync_dauer(DeckId::B), "Halten ist bestaetigt");
        match naechster_audiobefehl(&mut lesegriff).expect("Tempo-Pitch im Ring") {
            AudioBefehl::DeckPitch(DeckId::B, pitch) => {
                assert!((pitch - 0.9375).abs() < 1e-12, "Tempo-Faktor: {pitch}")
            }
            anderes => panic!("falscher Dauer-Sync-Befehl: {anderes:?}"),
        }
    }

    #[test]
    fn dauer_sync_waechter_bleibt_vor_der_ersten_telemetrie_am_zieltempo() {
        let (s, mut lesegriff) = zustand_mit_ring(16);
        richte_sync_ein(&s, true, true);

        assert!(matches!(
            antwort(
                &s,
                r#"{"type":"setSyncDauer","id":318,"deck":"b","an":true}"#
            ),
            Event::Ok { id: 318 }
        ));

        // Der Callback hat den ersten Pitch noch nicht abgearbeitet; der
        // Telemetrie-Spiegel meldet weiterhin den Handwert 1,0. Genau in
        // diesem Fenster darf der Waechter seinen Grundwert nicht wieder auf
        // 1,0 setzen.
        super::super::sync::tick_fuer_test(&s);

        match naechster_audiobefehl(&mut lesegriff).expect("Tempo beim Einschalten") {
            AudioBefehl::DeckPitch(DeckId::B, pitch) => {
                assert!((pitch - 0.9375).abs() < 1e-12, "Zieltempo: {pitch}")
            }
            anderes => panic!("falscher erster Dauer-Sync-Befehl: {anderes:?}"),
        }
        match naechster_audiobefehl(&mut lesegriff).expect("erster Nudge") {
            AudioBefehl::DeckPitch(DeckId::B, pitch) => assert!(
                pitch > 0.9375 && pitch < 1.0,
                "Nudge muss um das Zieltempo 0,9375 liegen: {pitch}"
            ),
            anderes => panic!("falscher Waechterbefehl: {anderes:?}"),
        }
        assert_eq!(s.sync_grundpitch(DeckId::B), Some(0.9375));

        s.starte_korrektur(DeckId::B, 0.9375, 0.0);
        super::super::sync::tick_fuer_test(&s);
        match naechster_audiobefehl(&mut lesegriff).expect("Rueckstellung") {
            AudioBefehl::DeckPitch(DeckId::B, pitch) => {
                assert!((pitch - 0.9375).abs() < 1e-12, "Rueckstellung: {pitch}")
            }
            anderes => panic!("falsche Rueckstellung: {anderes:?}"),
        }
        assert_eq!(s.sync_grundpitch(DeckId::B), None);
    }

    #[test]
    fn dauer_sync_bleibt_bei_vollem_ring_vollstaendig_aus() {
        let (s, mut lesegriff) = zustand_mit_ring(8);
        richte_sync_ein(&s, false, false);
        s.starte_korrektur(DeckId::B, 1.04, 5.0);
        s.audio().as_ref().expect("Audiogriff").ring_vollschreiben();

        erwarte_ueberlastet(antwort(
            &s,
            r#"{"type":"setSyncDauer","id":316,"deck":"b","an":true}"#,
        ));
        assert!(!s.sync_dauer(DeckId::B), "Halten bleibt aus");
        assert_eq!(
            s.sync_grundpitch(DeckId::B),
            Some(1.04),
            "der verworfene neue Grundpitch darf die alte Korrektur nicht vergessen"
        );

        leere_ring(&mut lesegriff);
        assert!(matches!(
            antwort(
                &s,
                r#"{"type":"setSyncDauer","id":317,"deck":"b","an":true}"#
            ),
            Event::Ok { id: 317 }
        ));
        assert!(s.sync_dauer(DeckId::B), "nach freiem Ring geht Halten an");
    }

    #[test]
    fn dauer_sync_laesst_sich_auch_ohne_master_und_bei_vollem_ring_ausschalten() {
        let (s, mut lesegriff) = zustand_mit_ring(8);
        s.setze_sync_dauer(DeckId::B, true);
        s.audio().as_ref().expect("Audiogriff").ring_vollschreiben();

        assert!(matches!(
            antwort(
                &s,
                r#"{"type":"setSyncDauer","id":319,"deck":"b","an":false}"#
            ),
            Event::Ok { id: 319 }
        ));
        assert!(!s.sync_dauer(DeckId::B));
        leere_ring(&mut lesegriff);
        assert!(naechster_audiobefehl(&mut lesegriff).is_none());
    }

    #[test]
    fn beat_jump_schickt_nur_den_relativabstand_in_den_callback() {
        use std::sync::atomic::Ordering;

        let (s, mut lesegriff) = zustand_mit_ring(8);
        s.setze_beatgrid(DeckId::B, Some((0.125, 0.5)));
        s.audio().as_ref().expect("Audiogriff").telemetrie().decks[DeckId::B.index()]
            .rate
            .store(48_000, Ordering::Relaxed);

        assert!(matches!(
            antwort(&s, r#"{"type":"beatJump","id":320,"deck":"b","beats":-4}"#),
            Event::Ok { id: 320 }
        ));
        match naechster_audiobefehl(&mut lesegriff).expect("Beat-Jump im Ring") {
            AudioBefehl::DeckSpringeRelativ(DeckId::B, frames) => {
                assert_eq!(frames, -96_000)
            }
            anderes => panic!("Beat-Jump war nicht relativ: {anderes:?}"),
        }
    }

    /// Die Grenze liegt bei ±65 536 Schlägen; darüber weist der Steuerpfad ab, und nichts erreicht den Callback.
    /// Der Weg der Weite hat keinen Engpass: 65 536 Schläge bei 60 BPM und 96 kHz sind 6 291 456 000 Frames —
    /// mehr, als `u32` und `i32` fassen, exakt im `i64` des Befehls.
    #[test]
    fn beat_jump_traegt_einen_ganzen_titel_weit_und_weist_darueber_ab() {
        use std::sync::atomic::Ordering;

        let (s, mut lesegriff) = zustand_mit_ring(8);
        let setze_rate = |hz: u32| {
            s.audio().as_ref().expect("Audiogriff").telemetrie().decks[DeckId::B.index()]
                .rate
                .store(hz, Ordering::Relaxed);
        };
        let erwarte_sprung = |lesegriff: &mut rtrb::Consumer<AudioBefehl>, erwartet: i64| {
            match naechster_audiobefehl(lesegriff).expect("Beat-Jump im Ring") {
                AudioBefehl::DeckSpringeRelativ(DeckId::B, frames) => assert_eq!(frames, erwartet),
                anderes => panic!("Beat-Jump war nicht relativ: {anderes:?}"),
            }
            leere_ring(lesegriff);
        };

        // Raster der Vorlage: 120 BPM, 48 kHz.
        s.setze_beatgrid(DeckId::B, Some((0.125, 0.5)));
        setze_rate(48_000);

        // 1024 Schläge sind 24 576 000 Frames.
        assert!(matches!(
            antwort(
                &s,
                r#"{"type":"beatJump","id":321,"deck":"b","beats":1024}"#
            ),
            Event::Ok { id: 321 }
        ));
        erwarte_sprung(&mut lesegriff, 24_576_000);

        // Die Grenze selbst gilt noch.
        assert!(matches!(
            antwort(
                &s,
                r#"{"type":"beatJump","id":322,"deck":"b","beats":-65536}"#
            ),
            Event::Ok { id: 322 }
        ));
        erwarte_sprung(&mut lesegriff, -1_572_864_000);

        // Darüber: abgewiesen vom Befehl (mit seiner id, nicht vom Parser), und kein Befehl im Ring.
        for (nummer, beats) in [(323_u32, "65537"), (324, "65536.5"), (325, "-65537")] {
            let json = format!(r#"{{"type":"beatJump","id":{nummer},"deck":"b","beats":{beats}}}"#);
            match antwort(&s, &json) {
                Event::Error {
                    id,
                    code: ErrorCode::BadRequest,
                    message,
                } => {
                    assert_eq!(id, Some(nummer), "{beats}: {message}");
                    assert!(message.contains("65 536"), "{beats}: {message}");
                }
                anderes => panic!("{beats} Schläge müssen abgewiesen werden, bekam {anderes:?}"),
            }
            assert!(
                naechster_audiobefehl(&mut lesegriff).is_none(),
                "{beats}: nichts darf den Callback erreichen"
            );
        }

        // Kein Überlauf: 60 BPM, 96 kHz, die ganze Weite in beide Richtungen.
        s.setze_beatgrid(DeckId::B, Some((0.0, 1.0)));
        setze_rate(96_000);
        for (nummer, beats, erwartet) in [
            (326_u32, 65_536_i64, 6_291_456_000_i64),
            (327, -65_536, -6_291_456_000),
        ] {
            let json = format!(r#"{{"type":"beatJump","id":{nummer},"deck":"b","beats":{beats}}}"#);
            assert!(
                matches!(antwort(&s, &json), Event::Ok { id } if id == nummer),
                "{beats} Schläge bei 60 BPM und 96 kHz"
            );
            assert!(
                erwartet.unsigned_abs() > u64::from(u32::MAX),
                "der Fall muss über 32 Bit hinausreichen, sonst belegt er nichts"
            );
            erwarte_sprung(&mut lesegriff, erwartet);
        }
    }

    #[test]
    fn sync_master_beendet_seine_korrektur_erst_nach_erfolgreichem_ring_push() {
        let (s, mut lesegriff) = zustand_mit_ring(8);
        s.setze_sync_master(Some(DeckId::B));
        s.starte_korrektur(DeckId::A, 1.07, 5.0);
        s.audio().as_ref().expect("Audiogriff").ring_vollschreiben();

        erwarte_ueberlastet(antwort(
            &s,
            r#"{"type":"setSyncMaster","id":314,"deck":"a"}"#,
        ));
        assert_eq!(s.sync_master(), Some(DeckId::B));
        assert_eq!(s.sync_grundpitch(DeckId::A), Some(1.07));

        leere_ring(&mut lesegriff);
        assert!(matches!(
            antwort(&s, r#"{"type":"setSyncMaster","id":315,"deck":"a"}"#),
            Event::Ok { id: 315 }
        ));
        assert_eq!(s.sync_master(), Some(DeckId::A));
        assert_eq!(s.sync_grundpitch(DeckId::A), None);
        match naechster_audiobefehl(&mut lesegriff).expect("Grundpitch im Ring") {
            AudioBefehl::DeckPitch(DeckId::A, pitch) => assert_eq!(pitch, 1.07),
            anderes => panic!("falscher Masterwechsel-Befehl: {anderes:?}"),
        }
    }

    #[test]
    fn sync_phase_benennt_pausierten_master_und_pausiertes_ziel() {
        let (s, mut lesegriff) = zustand_mit_ring(16);
        richte_sync_ein(&s, false, true);
        match antwort(&s, r#"{"type":"syncPhase","id":305,"deck":"b"}"#) {
            Event::Error { code, message, .. } => {
                assert!(matches!(code, ErrorCode::BadRequest));
                assert_eq!(
                    message,
                    "Phase-Sync braucht zwei laufende Decks: Master A ist pausiert"
                );
            }
            anderes => panic!("erwartet pausierten Master, bekam {anderes:?}"),
        }
        assert!(naechster_audiobefehl(&mut lesegriff).is_none());

        richte_sync_ein(&s, true, false);
        match antwort(&s, r#"{"type":"syncPhase","id":306,"deck":"b"}"#) {
            Event::Error { code, message, .. } => {
                assert!(matches!(code, ErrorCode::BadRequest));
                assert_eq!(
                    message,
                    "Phase-Sync braucht zwei laufende Decks: Deck B ist pausiert"
                );
            }
            anderes => panic!("erwartet pausiertes Ziel, bekam {anderes:?}"),
        }
        assert!(naechster_audiobefehl(&mut lesegriff).is_none());
        assert_eq!(s.sync_grundpitch(DeckId::B), None);
    }

    #[test]
    fn sync_waechter_behaelt_abgelaufene_korrektur_bis_rueckstellung_im_ring_liegt() {
        let (s, mut lesegriff) = zustand_mit_ring(8);
        s.starte_korrektur(DeckId::B, 1.07, 0.0);
        s.audio().as_ref().expect("Audiogriff").ring_vollschreiben();

        super::super::sync::tick_fuer_test(&s);
        assert_eq!(
            s.sync_grundpitch(DeckId::B),
            Some(1.07),
            "voller Ring: der naechste Takt muss die Rueckstellung erneut versuchen"
        );

        leere_ring(&mut lesegriff);
        super::super::sync::tick_fuer_test(&s);
        assert_eq!(
            s.sync_grundpitch(DeckId::B),
            None,
            "erfolgreich eingereihte Rueckstellung beendet die Korrektur"
        );
        match naechster_audiobefehl(&mut lesegriff).expect("Rueckstellung im Ring") {
            AudioBefehl::DeckPitch(DeckId::B, pitch) => assert_eq!(pitch, 1.07),
            anderes => panic!("falscher Waechterbefehl: {anderes:?}"),
        }
    }

    #[test]
    fn sync_korrektur_endet_bei_manuellem_pitch_erst_nach_erfolgreichem_ring_push() {
        let (s, mut lesegriff) = zustand_mit_ring(8);
        s.starte_korrektur(DeckId::B, 1.07, 5.0);
        s.audio().as_ref().expect("Audiogriff").ring_vollschreiben();

        erwarte_ueberlastet(antwort(
            &s,
            r#"{"type":"setPitch","id":307,"deck":"b","prozent":4}"#,
        ));
        assert_eq!(
            s.sync_grundpitch(DeckId::B),
            Some(1.07),
            "ein verworfener Handgriff darf den laufenden Nudge nicht vergessen"
        );

        leere_ring(&mut lesegriff);
        assert!(matches!(
            antwort(&s, r#"{"type":"setPitch","id":308,"deck":"b","prozent":4}"#),
            Event::Ok { id: 308 }
        ));
        assert_eq!(s.sync_grundpitch(DeckId::B), None);
        match naechster_audiobefehl(&mut lesegriff).expect("Hand-Pitch im Ring") {
            AudioBefehl::DeckPitch(DeckId::B, pitch) => {
                assert!((pitch - 1.04).abs() < 1e-12, "Hand-Pitch: {pitch}")
            }
            anderes => panic!("falscher Hand-Pitch-Befehl: {anderes:?}"),
        }
    }

    #[test]
    fn sync_korrektur_und_folge_schalter_bleiben_bei_vollem_ring_konsistent() {
        let (s, mut lesegriff) = zustand_mit_ring(8);
        deck_mit_tempo(&s, DeckId::A, 124.0);
        s.spiegle(|m| m.tempo_bpm = 130.0);
        s.starte_korrektur(DeckId::A, 1.03, 5.0);
        s.audio().as_ref().expect("Audiogriff").ring_vollschreiben();

        erwarte_ueberlastet(antwort(
            &s,
            r#"{"type":"setDeckFolgtTempo","id":309,"deck":"a","an":true}"#,
        ));
        assert!(!s.folgt_tempo(DeckId::A), "der Schalter bleibt aus");
        assert_eq!(s.sync_grundpitch(DeckId::A), Some(1.03));

        leere_ring(&mut lesegriff);
        assert!(matches!(
            antwort(
                &s,
                r#"{"type":"setDeckFolgtTempo","id":310,"deck":"a","an":true}"#
            ),
            Event::Ok { id: 310 }
        ));
        assert!(
            s.folgt_tempo(DeckId::A),
            "der Schalter ist jetzt wirklich an"
        );
        assert_eq!(s.sync_grundpitch(DeckId::A), None);
        match naechster_audiobefehl(&mut lesegriff).expect("Kopplungs-Pitch im Ring") {
            AudioBefehl::DeckPitch(DeckId::A, pitch) => assert!(
                (pitch - 130.0 / 124.0).abs() < 1e-12,
                "Kopplungs-Pitch: {pitch}"
            ),
            anderes => panic!("falscher Kopplungsbefehl: {anderes:?}"),
        }
    }

    #[test]
    fn sync_korrektur_und_gesamtpegel_bleiben_bei_verworfenem_set_tempo_konsistent() {
        let (s, mut lesegriff) = zustand_mit_ring(8);
        deck_mit_tempo(&s, DeckId::A, 124.0);
        s.setze_folgt_tempo(DeckId::A, true);
        s.starte_korrektur(DeckId::A, 1.02, 5.0);
        s.audio().as_ref().expect("Audiogriff").ring_vollschreiben();

        erwarte_ueberlastet(antwort(&s, r#"{"type":"setTempo","id":311,"bpm":130}"#));
        assert_eq!(
            s.mischung().tempo_bpm,
            0.0,
            "der Spiegel bleibt unveraendert"
        );
        assert_eq!(s.sync_grundpitch(DeckId::A), Some(1.02));

        leere_ring(&mut lesegriff);
        assert!(matches!(
            antwort(&s, r#"{"type":"setTempo","id":312,"bpm":130}"#),
            Event::Ok { id: 312 }
        ));
        assert_eq!(s.mischung().tempo_bpm, 130.0);
        assert_eq!(s.sync_grundpitch(DeckId::A), None);
        match naechster_audiobefehl(&mut lesegriff).expect("Gesamttempo-Pitch im Ring") {
            AudioBefehl::DeckPitch(DeckId::A, pitch) => assert!(
                (pitch - 130.0 / 124.0).abs() < 1e-12,
                "Gesamttempo-Pitch: {pitch}"
            ),
            anderes => panic!("falscher Gesamttempo-Befehl: {anderes:?}"),
        }
    }

    #[test]
    fn sync_set_tempo_schickt_bei_zu_kleinem_restring_gar_nichts() {
        let (s, mut lesegriff) = zustand_mit_ring(8);
        for deck in [DeckId::A, DeckId::B] {
            deck_mit_tempo(&s, deck, 124.0);
            s.setze_folgt_tempo(deck, true);
            s.starte_korrektur(deck, 1.02, 5.0);
        }
        s.audio().as_ref().expect("Audiogriff").ring_vollschreiben();
        let _ = lesegriff.pop().expect("genau einen Ringplatz freigeben");

        erwarte_ueberlastet(antwort(&s, r#"{"type":"setTempo","id":313,"bpm":130}"#));
        assert_eq!(s.mischung().tempo_bpm, 0.0);
        assert_eq!(s.sync_grundpitch(DeckId::A), Some(1.02));
        assert_eq!(s.sync_grundpitch(DeckId::B), Some(1.02));

        let mut fachliche = Vec::new();
        while let Some(befehl) = naechster_audiobefehl(&mut lesegriff) {
            fachliche.push(befehl);
        }
        assert!(
            fachliche
                .iter()
                .all(|b| matches!(b, AudioBefehl::TestTon(_))),
            "kein Teil des Gesamttempos darf im Ring stehen: {fachliche:?}"
        );
    }

    #[test]
    fn ping_wird_mit_pong_beantwortet() {
        let s = zustand();
        match antwort(&s, r#"{"type":"ping","id":42}"#) {
            Event::Pong { id, .. } => assert_eq!(id, 42),
            anderes => panic!("erwartet Pong, bekam {anderes:?}"),
        }
    }

    #[test]
    fn muell_wird_zum_fehlerereignis() {
        let s = zustand();
        match antwort(&s, "kein json") {
            Event::Error { code, .. } => {
                assert!(matches!(code, ErrorCode::BadRequest));
            }
            anderes => panic!("erwartet Error, bekam {anderes:?}"),
        }
    }

    #[test]
    fn ein_unlesbarer_befehl_behaelt_seine_nummer() {
        // Die Oberfläche führt ihre offenen Aufträge nach `id`. Ein Fehler ohne Nummer ist
        // keinem Befehl zuzuordnen — ein Ladevorgang bliebe dann für immer auf „wird
        // geladen …".
        assert_eq!(
            nur_die_id(r#"{"type":"setCrossfader","id":42,"kurve":"unfug"}"#),
            Some(42),
            "die Nummer steht im JSON, auch wenn der Kurvenname Unsinn ist"
        );
        assert_eq!(
            nur_die_id(r#"{"type":"setPitch","id":7,"deck":"a"}"#),
            Some(7),
            "auch wenn ein Feld fehlt"
        );
        // Ohne Nummer gibt es keine — und kaputtes JSON hat gar keine.
        assert_eq!(nur_die_id(r#"{"type":"ping"}"#), None);
        assert_eq!(nur_die_id("kein json"), None);
        assert_eq!(nur_die_id(r#"{"id":"keine zahl"}"#), None);
    }

    #[test]
    fn unbekannter_befehl_wird_zum_fehlerereignis() {
        let s = zustand();
        assert!(matches!(
            antwort(&s, r#"{"type":"gibtsNicht"}"#),
            Event::Error { .. }
        ));
    }

    #[test]
    fn deck_befehle_ohne_audio_melden_das_ehrlich() {
        // Der Testzustand hat keine Audio-Ausgabe. Die Antwort muss das sagen,
        // statt so zu tun, als sei der Befehl angekommen.
        let s = zustand();
        for json in [
            r#"{"type":"play","id":1,"deck":"a"}"#,
            r#"{"type":"pause","id":2,"deck":"b"}"#,
            r#"{"type":"stop","id":3,"deck":"a"}"#,
            r#"{"type":"testTon","id":4,"an":true}"#,
            r#"{"type":"setCrossfader","id":5,"position":0.0,"kurve":"mix"}"#,
            r#"{"type":"setMasterGain","id":6,"gainDb":0.0}"#,
            r#"{"type":"resetPeaks","id":7}"#,
        ] {
            match antwort(&s, json) {
                Event::Error { code, .. } => assert!(
                    matches!(code, ErrorCode::KeinAudio),
                    "erwartet KeinAudio bei {json}"
                ),
                anderes => panic!("erwartet Error bei {json}, bekam {anderes:?}"),
            }
        }
    }

    /// Die Formfelder werden geprüft, nicht still geklemmt.
    ///
    /// Geklemmt stünde in der gemeldeten Mischung eine andere Zahl als die
    /// geschickte — und die Oberfläche zeichnete eine Kurve, die niemand
    /// eingestellt hat. `BadRequest`, nicht `KeinAudio`: Die Prüfung liegt
    /// vor dem Audiopfad, sonst bestünde dieser Test auch ohne sie.
    #[test]
    fn eine_unsinnige_crossfader_form_wird_abgewiesen() {
        let s = zustand();
        for json in [
            r#"{"type":"setCrossfader","id":1,"position":0.0,"kurve":"club","kurveWert":1.5}"#,
            r#"{"type":"setCrossfader","id":2,"position":0.0,"kurve":"club","kurveWert":-0.1}"#,
            r#"{"type":"setCrossfader","id":3,"position":0.0,"kurve":"club","cutIn":[0.6,0.0]}"#,
            r#"{"type":"setCrossfader","id":4,"position":0.0,"kurve":"club","cutIn":[0.0,-0.2]}"#,
        ] {
            match antwort(&s, json) {
                Event::Error { code, .. } => assert!(
                    matches!(code, ErrorCode::BadRequest),
                    "erwartet BadRequest bei {json}, bekam {code:?}"
                ),
                anderes => panic!("erwartet Error bei {json}, bekam {anderes:?}"),
            }
        }
        // Die Kontrolle: Am oberen Rand ist alles noch gültig — sonst
        // bestände der Test auch mit einer Prüfung, die immer ablehnt.
        let gut = r#"{"type":"setCrossfader","id":5,"position":0.0,"kurve":"club","kurveWert":1.0,"cutIn":[0.5,0.5],"hamster":true}"#;
        match antwort(&s, gut) {
            Event::Error { code, .. } => assert!(
                matches!(code, ErrorCode::KeinAudio),
                "gültige Form darf nur an der fehlenden Ausgabe scheitern, nicht am Bereich"
            ),
            anderes => panic!("erwartet Error bei {gut}, bekam {anderes:?}"),
        }
    }

    #[test]
    fn klangfehler_nennt_die_vollstaendige_palette_aus_dem_katalog() {
        let s = zustand();
        match antwort(
            &s,
            r#"{"type":"seqKlang","id":81,"stimme":"snare","klang":"unbekannt!"}"#,
        ) {
            Event::Error { code, message, .. } => {
                assert!(matches!(code, ErrorCode::BadRequest));
                assert_eq!(
                    message,
                    format!(
                        "unbekannter Klang \"unbekannt!\" - erlaubt sind {}",
                        crate::audio::Klangart::erlaubte_namen()
                    )
                );
                for name in ["clap", "tom", "rim", "cowbell", "metalhat", "noise"] {
                    assert!(
                        message.contains(name),
                        "neuer Klang {name} fehlt: {message}"
                    );
                }
            }
            anderes => panic!("erwartet BadRequest, bekam {anderes:?}"),
        }
    }

    /// Der Status darf keinen anderen Makrowert bestaetigen als der Audiobefehl traegt.
    /// Gerade ausserhalb der UI ist dieser Vertrag wichtig.
    #[test]
    fn neue_klangparameter_werden_fuer_audio_und_spiegel_gleich_kanonisiert() {
        let (s, mut lesegriff) = zustand_mit_ring(16);
        let faelle = [
            ("ton", 99.0, crate::audio::KlangParam::Ton, 12.0),
            ("ton", -99.0, crate::audio::KlangParam::Ton, -12.0),
            ("dauer", -1.0, crate::audio::KlangParam::Dauer, 0.25),
            ("dauer", 99.0, crate::audio::KlangParam::Dauer, 4.0),
            ("druck", -1.0, crate::audio::KlangParam::Druck, 0.0),
            ("druck", 2.0, crate::audio::KlangParam::Druck, 1.0),
        ];

        for (nr, (name, roh, param, erwartet)) in faelle.into_iter().enumerate() {
            let json = format!(
                r#"{{"type":"seqKlangParam","id":{},"stimme":"snare","param":"{name}","wert":{roh}}}"#,
                90 + nr
            );
            match antwort(&s, &json) {
                Event::Ok { .. } => {}
                anderes => panic!("erwartet Ok fuer {json}, bekam {anderes:?}"),
            }

            match naechster_audiobefehl(&mut lesegriff).expect("Audiobefehl im Ring") {
                AudioBefehl::Seq(
                    Seqadresse::Global,
                    SeqBefehl::KlangParam(crate::audio::Stimme::Snare, gesendet, wert),
                ) => {
                    assert_eq!(gesendet, param);
                    assert_eq!(wert, erwartet, "Audiowert fuer {name} aus {roh}");
                }
                anderes => panic!("falscher Audiobefehl fuer {json}: {anderes:?}"),
            }

            assert_eq!(
                s.seq(Seqadresse::Global).seq_klangstand().1[crate::audio::Stimme::Snare.index()]
                    [param.index()],
                erwartet,
                "Spiegelwert fuer {name} aus {roh}"
            );
        }
    }

    fn klangwerte(paare: &[(&str, f32)]) -> Vec<KlangreglerWert> {
        paare
            .iter()
            .map(|(param, wert)| KlangreglerWert {
                param: (*param).to_string(),
                wert: *wert,
            })
            .collect()
    }

    fn atomarer_klangbefehl(
        id: u32,
        stimme: super::super::protocol::Stimmwahl,
        art: crate::audio::Klangart,
        werte: Vec<KlangreglerWert>,
    ) -> Command {
        Command::SeqKlang {
            id,
            stimme,
            klang: art.name().to_string(),
            werte: Some(werte),
            seq_deck: None,
        }
    }

    fn erwarte_bad_request(ereignis: Event, fall: &str) {
        match ereignis {
            Event::Error { code, .. } => assert!(
                matches!(code, ErrorCode::BadRequest),
                "{fall}: erwartet BadRequest, bekam {code:?}"
            ),
            anderes => panic!("{fall}: erwartet Error, bekam {anderes:?}"),
        }
    }

    /// Ein Preset ist auf der Leitung eine benannte Liste, im Ring aber genau
    /// ein festes Paket. Die Reihenfolge des JSON darf daran nichts aendern.
    #[test]
    fn atomarer_klangsatz_ordnet_beliebige_reihenfolge_in_genau_einen_ringbefehl() {
        let (s, mut lesegriff) = zustand_mit_ring(16);
        let roh = r#"{
            "type":"seqKlang",
            "id":101,
            "stimme":"snare",
            "klang":"clap",
            "werte":[
                {"param":"druck","wert":2.0},
                {"param":"dauer","wert":0.1},
                {"param":"ton","wert":99.0}
            ]
        }"#;

        match antwort(&s, roh) {
            Event::Ok { id } => assert_eq!(id, 101),
            anderes => panic!("erwartet Ok, bekam {anderes:?}"),
        }

        let erwartet = [12.0, 0.25, 1.0];
        match naechster_audiobefehl(&mut lesegriff).expect("ein Audiobefehl im Ring") {
            AudioBefehl::Seq(
                Seqadresse::Global,
                SeqBefehl::KlangSatz(
                    crate::audio::Stimme::Snare,
                    crate::audio::Klangart::Clap,
                    werte,
                ),
            ) => assert_eq!(
                werte, erwartet,
                "Namen werden in Reglerreihenfolge geordnet"
            ),
            anderes => panic!("falscher Audiobefehl: {anderes:?}"),
        }
        assert!(
            naechster_audiobefehl(&mut lesegriff).is_none(),
            "ein Presetwechsel darf keinen zweiten Teilbefehl erzeugen"
        );

        let (arten, werte, _) = s.seq(Seqadresse::Global).seq_klangstand();
        let spur = crate::audio::Stimme::Snare.index();
        assert_eq!(arten[spur], crate::audio::Klangart::Clap);
        for (param, wert) in crate::audio::Klangart::Clap.regler().iter().zip(erwartet) {
            assert_eq!(werte[spur][param.index()], wert);
        }
    }

    /// Jeder Fehler verwirft das Paket vor Ring und Spiegel. `NaN` und
    /// Unendlichkeiten entstehen nicht aus gueltigem JSON, koennen den
    /// internen Aufrufer aber trotzdem erreichen und gehoeren daher in die
    /// direkte Kontrolle.
    #[test]
    fn unvollstaendige_doppelte_fremde_unbekannte_und_nichtendliche_klangsaetze_sind_atomar_abgelehnt()
     {
        let (s, mut lesegriff) = zustand_mit_ring(32);
        let spiegel_vorher = s.seq(Seqadresse::Global).seq_klangstand();
        let faelle = vec![
            ("fehlend", klangwerte(&[("ton", 0.0), ("dauer", 1.0)])),
            (
                "doppelt",
                klangwerte(&[("ton", 0.0), ("ton", 1.0), ("dauer", 1.0), ("druck", 0.0)]),
            ),
            (
                "fremder bekannter Regler",
                klangwerte(&[
                    ("ton", 0.0),
                    ("dauer", 1.0),
                    ("druck", 0.0),
                    ("tiefe", 0.35),
                ]),
            ),
            (
                "unbekannter Regler",
                klangwerte(&[
                    ("ton", 0.0),
                    ("dauer", 1.0),
                    ("druck", 0.0),
                    ("donner", 1.0),
                ]),
            ),
            (
                "NaN",
                klangwerte(&[("ton", f32::NAN), ("dauer", 1.0), ("druck", 0.0)]),
            ),
            (
                "+unendlich",
                klangwerte(&[("ton", f32::INFINITY), ("dauer", 1.0), ("druck", 0.0)]),
            ),
            (
                "-unendlich",
                klangwerte(&[("ton", f32::NEG_INFINITY), ("dauer", 1.0), ("druck", 0.0)]),
            ),
        ];

        for (nr, (name, werte)) in faelle.into_iter().enumerate() {
            let befehl = atomarer_klangbefehl(
                110 + nr as u32,
                super::super::protocol::Stimmwahl::SNARE,
                crate::audio::Klangart::Clap,
                werte,
            );
            erwarte_bad_request(beantworte(&s, befehl), name);
            assert_eq!(
                s.seq(Seqadresse::Global).seq_klangstand(),
                spiegel_vorher,
                "{name}: kein Teil darf im Spiegel landen"
            );
            assert!(
                naechster_audiobefehl(&mut lesegriff).is_none(),
                "{name}: kein Teil darf im Ring landen"
            );
        }
    }

    /// Alte Oberflaechen schicken nur den Klangnamen. Dieser Drahtvertrag
    /// bleibt ein einzelner `Klang`-Befehl und laesst vorhandene Reglerwerte
    /// unangetastet.
    #[test]
    fn altes_seqklang_ohne_werte_bleibt_kompatibel() {
        let (s, mut lesegriff) = zustand_mit_ring(16);
        let stimme = crate::audio::Stimme::Snare;
        s.seq(Seqadresse::Global).setze_seq_klang_param(
            stimme,
            crate::audio::KlangParam::Druck,
            0.73,
        );
        let (_, werte_vorher, _) = s.seq(Seqadresse::Global).seq_klangstand();

        match antwort(
            &s,
            r#"{"type":"seqKlang","id":120,"stimme":"snare","klang":"metalhat"}"#,
        ) {
            Event::Ok { id } => assert_eq!(id, 120),
            anderes => panic!("erwartet Ok, bekam {anderes:?}"),
        }
        match naechster_audiobefehl(&mut lesegriff).expect("alter Klangbefehl im Ring") {
            AudioBefehl::Seq(
                Seqadresse::Global,
                SeqBefehl::Klang(crate::audio::Stimme::Snare, crate::audio::Klangart::MetalHat),
            ) => {}
            anderes => panic!("alter Vertrag erzeugt falschen Befehl: {anderes:?}"),
        }
        assert!(
            naechster_audiobefehl(&mut lesegriff).is_none(),
            "auch der alte Vertrag bleibt einzeln"
        );

        let (arten, werte_nachher, _) = s.seq(Seqadresse::Global).seq_klangstand();
        assert_eq!(arten[stimme.index()], crate::audio::Klangart::MetalHat);
        assert_eq!(
            werte_nachher[stimme.index()],
            werte_vorher[stimme.index()],
            "ohne `werte` werden bestehende Regler nicht zurueckgesetzt"
        );
    }

    #[test]
    fn voller_ring_laesst_klang_und_werte_gemeinsam_unveraendert() {
        let (s, mut lesegriff) = zustand_mit_ring(64);
        let erster = atomarer_klangbefehl(
            130,
            super::super::protocol::Stimmwahl::BASS,
            crate::audio::Klangart::Clap,
            klangwerte(&[("ton", -5.0), ("dauer", 0.75), ("druck", 0.2)]),
        );
        assert!(matches!(beantworte(&s, erster), Event::Ok { .. }));
        let _ = naechster_audiobefehl(&mut lesegriff).expect("Aufbau-Befehl aus dem Ring nehmen");
        let spiegel_vorher = s.seq(Seqadresse::Global).seq_klangstand();

        let anzahl = s.audio().as_ref().expect("Audiogriff").ring_vollschreiben();
        assert!(anzahl > 0, "der Ring muss vorher Platz gehabt haben");
        let zweiter = atomarer_klangbefehl(
            131,
            super::super::protocol::Stimmwahl::BASS,
            crate::audio::Klangart::Acid,
            klangwerte(&[("hoehe", 8.0), ("abfall", 0.02), ("guete", 7.0)]),
        );
        match beantworte(&s, zweiter) {
            Event::Error { code, .. } => assert!(matches!(code, ErrorCode::Ueberlastet)),
            anderes => panic!("erwartet Ueberlastet, bekam {anderes:?}"),
        }
        assert_eq!(
            s.seq(Seqadresse::Global).seq_klangstand(),
            spiegel_vorher,
            "ein abgewiesener Presetwechsel darf weder Art noch Werte teilen"
        );
    }

    /// Grün: Ein Leser schafft Platz, während der Befehl wartet, und beide Befehle liegen danach im Ring.
    /// Kontrollfälle: Ohne Platzmangel kommt alles im ersten Versuch an; ein Ring, der dauerhaft voll bleibt, meldet
    /// es nach den Versuchen (keine Endlosschleife).
    #[tokio::test]
    async fn alle_noten_aus_geht_beim_verbindungsende_nicht_still_verloren() {
        use std::sync::atomic::Ordering;
        let (s, mut lesegriff) = zustand_mit_ring(64);
        let mut adressen: [Option<Seqadresse>; SEQ_ADRESSEN] = [None; SEQ_ADRESSEN];
        for wohin in [Seqadresse::Global, Seqadresse::Deck(DeckId::B)] {
            adressen[wohin.index()] = Some(wohin);
        }
        let alle_noten_aus = |ring: &mut rtrb::Consumer<AudioBefehl>| -> Vec<Seqadresse> {
            let mut gesehen = Vec::new();
            while let Some(befehl) = naechster_audiobefehl(ring) {
                if let AudioBefehl::Seq(wohin, SeqBefehl::AlleNotenAus) = befehl {
                    gesehen.push(wohin);
                }
            }
            gesehen
        };

        // Kontrollfall: Platz ist da, ein Versuch genügt, beide Befehle kommen an.
        assert_eq!(noten_loslassen(&s, &adressen, 1).await, 0);
        assert_eq!(
            alle_noten_aus(&mut lesegriff).len(),
            2,
            "ohne Platzmangel kommt der Befehl an jede Adresse"
        );

        // Der Ring ist voll.
        let anzahl = s.audio().as_ref().expect("Audiogriff").ring_vollschreiben();
        assert!(anzahl > 0, "der Ring muss vorher Platz gehabt haben");
        let verworfen = |s: &Arc<AppState>| {
            s.audio()
                .as_ref()
                .expect("Audiogriff")
                .telemetrie()
                .verworfene_befehle
                .load(Ordering::Relaxed)
        };
        let vorher = verworfen(&s);
        assert_eq!(
            noten_loslassen(&s, &adressen, 1).await,
            2,
            "bei vollem Ring und einem Versuch kommt nichts an, und der Handler sagt es"
        );
        assert!(
            verworfen(&s) >= vorher + 2,
            "die abgewiesenen Befehle sind im Zähler der Telemetrie"
        );
        // Dauerhaft voll: Nach den Versuchen kommt die Meldung (Zahl), keine Endlosschleife.
        assert_eq!(noten_loslassen(&s, &adressen, 3).await, 2);

        // Grün: Ein Leser schafft Platz, während der Befehl wartet.
        let leser = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            for _ in 0..8 {
                let _ = lesegriff.pop();
            }
            lesegriff
        });
        assert_eq!(
            noten_loslassen(&s, &adressen, NOTEN_AUS_VERSUCHE).await,
            0,
            "mit Platz im Ring innerhalb der Versuche kommt der Befehl an"
        );
        let mut lesegriff = leser.await.expect("Leser beendet");
        let angekommen = alle_noten_aus(&mut lesegriff);
        assert_eq!(
            angekommen.len(),
            2,
            "beide Sequenzer bekamen ihr „alle Noten aus“: {angekommen:?}"
        );
        assert!(angekommen.contains(&Seqadresse::Global));
        assert!(angekommen.contains(&Seqadresse::Deck(DeckId::B)));
    }

    /// Der Katalog selbst ist die Testmatrix. So kann eine neue Klangart
    /// nicht hinzugefuegt werden, ohne ihren exakten atomaren Reglersatz
    /// durch den WebSocket-Vertrag zu schicken.
    #[test]
    fn jede_klangart_akzeptiert_genau_ihren_reglersatz() {
        let (s, mut lesegriff) = zustand_mit_ring(128);
        let stimme = crate::audio::Stimme::Kick;

        for (nr, art) in crate::audio::Klangart::ALLE.into_iter().enumerate() {
            let eingang: Vec<_> = art
                .regler()
                .iter()
                .rev()
                .map(|param| KlangreglerWert {
                    param: param.name().to_string(),
                    wert: param.vorgabe(),
                })
                .collect();
            let mut erwartet = [0.0; 3];
            for (platz, param) in art.regler().iter().enumerate() {
                erwartet[platz] = param.kanonisch(param.vorgabe());
            }

            let befehl = atomarer_klangbefehl(
                140 + nr as u32,
                super::super::protocol::Stimmwahl::KICK,
                art,
                eingang,
            );
            match beantworte(&s, befehl) {
                Event::Ok { .. } => {}
                anderes => panic!("{} mit exaktem Satz: {anderes:?}", art.name()),
            }
            match naechster_audiobefehl(&mut lesegriff).expect("Klangsazt im Ring") {
                AudioBefehl::Seq(
                    Seqadresse::Global,
                    SeqBefehl::KlangSatz(gesendete_stimme, gesendete_art, werte),
                ) => {
                    assert_eq!(gesendete_stimme, stimme);
                    assert_eq!(gesendete_art, art);
                    assert_eq!(werte, erwartet, "{}: geordnete Werte", art.name());
                }
                anderes => panic!("{}: falscher Audiobefehl {anderes:?}", art.name()),
            }
            assert!(
                naechster_audiobefehl(&mut lesegriff).is_none(),
                "{}: genau ein Befehl",
                art.name()
            );

            let (arten, werte, _) = s.seq(Seqadresse::Global).seq_klangstand();
            assert_eq!(arten[stimme.index()], art);
            for (platz, param) in art.regler().iter().enumerate() {
                assert_eq!(werte[stimme.index()][param.index()], erwartet[platz]);
            }

            // Die exakte Kontrolle: Bei Instrumenten mit Reglern fehlt der
            // letzte; `stumm` bekommt einen Regler, obwohl es keinen kennt.
            let falsche_werte = if art.regler().is_empty() {
                vec![KlangreglerWert {
                    param: crate::audio::KlangParam::Ton.name().to_string(),
                    wert: 0.0,
                }]
            } else {
                art.regler()[..art.regler().len() - 1]
                    .iter()
                    .map(|param| KlangreglerWert {
                        param: param.name().to_string(),
                        wert: param.vorgabe(),
                    })
                    .collect()
            };
            let spiegel_vorher = s.seq(Seqadresse::Global).seq_klangstand();
            erwarte_bad_request(
                beantworte(
                    &s,
                    atomarer_klangbefehl(
                        180 + nr as u32,
                        super::super::protocol::Stimmwahl::KICK,
                        art,
                        falsche_werte,
                    ),
                ),
                art.name(),
            );
            assert_eq!(s.seq(Seqadresse::Global).seq_klangstand(), spiegel_vorher);
            assert!(
                naechster_audiobefehl(&mut lesegriff).is_none(),
                "{}: falscher Satz im Ring",
                art.name()
            );
        }
    }

    /// Mehrere WebSocket-Verbindungen duerfen die Reihenfolge von Ring und
    /// Spiegel nicht auseinanderziehen. Der letzte Ringeintrag derselben
    /// Stimme muss daher genau der gemeinsam gelesene Spiegelstand sein.
    #[test]
    fn parallele_atomare_klangsaetze_lassen_ring_und_spiegel_in_gleicher_reihenfolge() {
        const PRO_FADEN: u32 = 400;
        // Neben den 800 fachlichen Befehlen setzt `AudioHandle` jede 16.
        // Sendung eine Latenzmarke. Der Ring muss beide Sorten aufnehmen,
        // damit dieser Test Reihenfolge misst und nicht Ueberlast.
        let (s, mut lesegriff) = zustand_mit_ring((PRO_FADEN as usize * 2) + 128);
        let links = Arc::clone(&s);
        let rechts = Arc::clone(&s);

        let faden_links = std::thread::spawn(move || {
            for id in 0..PRO_FADEN {
                let befehl = atomarer_klangbefehl(
                    1_000 + id,
                    super::super::protocol::Stimmwahl::SNARE,
                    crate::audio::Klangart::Clap,
                    klangwerte(&[("druck", 0.1), ("dauer", 0.8), ("ton", -4.0)]),
                );
                assert!(matches!(beantworte(&links, befehl), Event::Ok { .. }));
            }
        });
        let faden_rechts = std::thread::spawn(move || {
            for id in 0..PRO_FADEN {
                let befehl = atomarer_klangbefehl(
                    2_000 + id,
                    super::super::protocol::Stimmwahl::SNARE,
                    crate::audio::Klangart::Acid,
                    klangwerte(&[("guete", 6.0), ("hoehe", 7.0), ("abfall", 0.3)]),
                );
                assert!(matches!(beantworte(&rechts, befehl), Event::Ok { .. }));
            }
        });
        faden_links.join().expect("linker Steuerfaden");
        faden_rechts.join().expect("rechter Steuerfaden");

        let mut anzahl = 0;
        let mut letzter = None;
        while let Some(befehl) = naechster_audiobefehl(&mut lesegriff) {
            match befehl {
                AudioBefehl::Seq(
                    Seqadresse::Global,
                    SeqBefehl::KlangSatz(crate::audio::Stimme::Snare, art, werte),
                ) => {
                    anzahl += 1;
                    letzter = Some((art, werte));
                }
                anderes => panic!("unerwarteter Befehl im Stressring: {anderes:?}"),
            }
        }
        assert_eq!(anzahl, PRO_FADEN * 2, "kein Steuerbefehl ging verloren");
        let (letzte_art, letzte_werte) = letzter.expect("mindestens ein Klangsazt");
        let (arten, spiegelwerte, _) = s.seq(Seqadresse::Global).seq_klangstand();
        let spur = crate::audio::Stimme::Snare.index();
        assert_eq!(arten[spur], letzte_art, "letzte Art in Ring und Spiegel");
        for (platz, param) in letzte_art.regler().iter().enumerate() {
            assert_eq!(
                spiegelwerte[spur][param.index()],
                letzte_werte[platz],
                "letzter Wert {} in Ring und Spiegel",
                param.name()
            );
        }
    }

    #[test]
    fn der_gerundete_neutralwert_der_guete_wird_angenommen() {
        // Die Oberfläche schickt 0,707 als kleinsten Reglerwert.
        let s = zustand();
        for guete in ["0.5", "0.707", "0.7071", "0.70710678", "4.0"] {
            let json = format!(
                r#"{{"type":"setFilter","id":1,"deck":"a","stellung":0.0,"guete":{guete}}}"#
            );
            // Ohne Audio kommt `keinAudio` zurück — das ist in Ordnung.
            if let Event::Error { code, message, .. } = antwort(&s, &json) {
                assert!(
                    matches!(code, ErrorCode::KeinAudio),
                    "Güte {guete} wurde abgewiesen: {message}"
                );
            }
        }
    }

    /// Die Kanalzahl laesst sich stellen — und der Statusbericht folgt ihr.
    ///
    /// Ein Befehl, der abgesagt wird, darf nichts verstellt haben.
    #[test]
    fn eine_abgesagte_kanalzahl_verstellt_nichts() {
        let s = zustand();
        assert_eq!(
            s.aktive_kanaele(),
            crate::deck::VORGABE_KANAELE,
            "wer nichts stellt, bekommt die Vorgabe"
        );

        // Vier Kanaele waeren gueltig - aber ohne Audio-Ausgabe gibt es
        // nichts zu stellen.
        match antwort(&s, r#"{"type":"setKanaele","id":1,"anzahl":4}"#) {
            Event::Error { code, .. } => assert!(
                matches!(code, ErrorCode::KeinAudio),
                "ohne Ausgabe erwartet KeinAudio, bekam {code:?}"
            ),
            anderes => panic!("erwartet Error, bekam {anderes:?}"),
        }
        assert_eq!(
            s.aktive_kanaele(),
            crate::deck::VORGABE_KANAELE,
            "die abgesagte Zahl darf die gemeldete Kanalzahl nicht verstellt haben"
        );
    }

    // ── Spiegel erst nach dem Senden
    //
    // Vier Tests, ein Muster: erst die Kontrolle mit freiem Ring
    // (sonst bestuende jeder von ihnen auch dann, wenn der Befehl gar
    // nichts mehr taete), dann derselbe Befehl mit vollem Ring. Der
    // Spiegel muss danach den Wert von VORHER zeigen und der Befehl
    // `ueberlastet` melden.

    /// Eine echte, dekodierbare WAV: 16 Bit, Stereo, 44,1 kHz, Sinus.
    ///
    /// Echt und keine Attrappe, weil `lade_track` sonst am Decoder
    /// scheitert und den Ring nie erreicht — geprüft werden soll aber
    /// genau der Weg dahinter.
    fn schreibe_test_wav(pfad: &Path, frames: usize, hz: f32) {
        schreibe_test_wav_mit_rate(pfad, frames, hz, 44_100);
    }

    /// Dieselbe WAV mit waehlbarer Abtastrate. Eine Minute und eine halbe
    /// bei 44,1 kHz waeren 16 MiB je Lauf; die Rechnung, um die es geht
    /// (Fensterlaenge gegen Dateilaenge), ist von der Rate unabhaengig.
    fn schreibe_test_wav_mit_rate(pfad: &Path, frames: usize, hz: f32, rate: u32) {
        let daten = frames * 4;
        let mut b: Vec<u8> = Vec::with_capacity(44 + daten);
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&((36 + daten) as u32).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes()); // PCM
        b.extend_from_slice(&2u16.to_le_bytes()); // Kanaele
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&(rate * 4).to_le_bytes());
        b.extend_from_slice(&4u16.to_le_bytes()); // Blockausrichtung
        b.extend_from_slice(&16u16.to_le_bytes()); // Bit je Probe
        b.extend_from_slice(b"data");
        b.extend_from_slice(&(daten as u32).to_le_bytes());
        for n in 0..frames {
            let x = (std::f32::consts::TAU * hz * n as f32 / rate as f32).sin() * 0.5;
            let s = (x * 32_767.0) as i16;
            b.extend_from_slice(&s.to_le_bytes());
            b.extend_from_slice(&s.to_le_bytes());
        }
        std::fs::write(pfad, &b).expect("WAV schreiben");
    }

    // Echte Aufrufer, echter geteilter Samplerproducer und zum Vergleich die direkte
    // Await-Form. Das Tor sitzt nach Quell-/Bankvorbereitung im Decoder.
    async fn owned_pruefe_generationsabbruch_am_clipcaller(slice: bool) {
        use std::time::Duration;
        let o = crate::testordner::Testordner::neu(if slice {
            "owned-slice-consumer"
        } else {
            "owned-original-consumer"
        });
        let pfad = o.join(if slice {
            "owned-consumer-slice.wav"
        } else {
            "owned-consumer-original.wav"
        });
        let frames = 1024;
        schreibe_test_wav_mit_rate(&pfad, frames, 317.0, 48_000);
        let (state, mut ring) = zustand_mit_ring(128);
        state.erlaube_wurzel(o.to_path_buf());
        let adresse = Seqadresse::Global;
        let rate = state.audio().as_ref().unwrap().abtastrate;
        // Vorwärmen ist hier nur Testaufbau: Der Haltepunkt muss den echten
        // Samplerdecoder treffen, nicht die vorherige Kopf-/Bankprobe.
        let (kopf, _haltung) = crate::server::deck_stream::quelle_gehalten_anfordern(
            &state,
            pfad.clone(),
            crate::ressourcen::Jobklasse::HoerbaresVorladen,
            None,
            || false,
        )
        .await
        .unwrap();
        let _bank = crate::server::sampler_broker::banken(
            state.ressourcen(),
            crate::ressourcen::Jobklasse::HoerbaresVorladen,
        )
        .await
        .unwrap();
        let wahl = crate::audio::SampleAusschnitt {
            abtastrate: 48_000,
            anfang: 0,
            laenge: frames as u64,
            einblend_frames: 0,
            ausblend_frames: 0,
            einblend_kurve: crate::schnitt::Kurve::Linear,
            ausblend_kurve: crate::schnitt::Kurve::Linear,
        };
        let erste_generation = state
            .seq(adresse)
            .neue_seq_clip_generation(crate::audio::Stimme::Kick);
        let zweite_generation = state
            .seq(adresse)
            .neue_seq_clip_generation(crate::audio::Stimme::Snare);
        let tor = Arc::new(crate::ressourcen::haltepunkt::schliessen(&pfad));
        let spawn = |ziel, generation, id| {
            let state = Arc::clone(&state);
            let pfad = pfad.to_string_lossy().into_owned();
            tokio::spawn(async move {
                if slice {
                    slices::bereite_vor(&state, id, adresse, ziel, pfad, wahl, generation).await
                } else {
                    bereite_original_clip_vor(&state, id, adresse, ziel, pfad, generation).await
                }
            })
        };
        let erster = spawn(crate::audio::Stimme::Kick, erste_generation, 7301);
        let warte = Arc::clone(&tor);
        assert!(
            tokio::task::spawn_blocking(
                move || warte.warte_bis_ein_leser_steht(Duration::from_secs(15))
            )
            .await
            .unwrap()
        );
        let zweiter = spawn(crate::audio::Stimme::Snare, zweite_generation, 7302);
        // Zum Vergleich die direkte quelle.await-Form derselben Source. Sie darf keinen
        // zweiten Decoder starten und muss am Producerende warten.
        let key = crate::server::sampler_broker::source_key(
            kopf.schluessel().clone(),
            if slice { wahl.parameter_digest() } else { 0 },
            rate,
        );
        let mut alt = {
            let state = Arc::clone(&state);
            tokio::spawn(async move {
                crate::server::sampler_broker::quelle(
                    state.ressourcen(),
                    crate::ressourcen::Jobklasse::HoerbaresVorladen,
                    key,
                    None,
                    rate,
                    crate::server::sampler_broker::Quellreserve {
                        original_pcm_max: if slice {
                            (frames * 8) as u64
                        } else {
                            crate::decode::SEQUENZER_CLIP_PCM_BYTES_MAX as u64
                        },
                        decoder_arbeit_max: if slice {
                            crate::ressourcen::pcm_stream::PCM_BLOCK_ARBEIT_MAX_BYTES
                        } else {
                            64 * 1024 * 1024 - crate::decode::SEQUENZER_CLIP_PCM_BYTES_MAX as u64
                        },
                    },
                    |_| -> Result<crate::decode::TrackPuffer, String> {
                        panic!("ALT ist ausschließlich weiterer Verbraucher, kein zweiter Producer")
                    },
                )
                .await
            })
        };
        tokio::time::timeout(Duration::from_secs(5), async {
            while state.ressourcen().bilanz().offene_anfragen != 3 {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .expect("drei tatsächliche Verbraucher müssen denselben gehaltenen Producer erreichen");
        assert_eq!(tor.erreicht(), 1);
        assert_eq!(state.ressourcen().bilanz().registrierte_auftraege, 1);
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert!(
            !erster.is_finished() && !zweiter.is_finished(),
            "unveränderte Generation beendet keinen echten wartenden Caller"
        );
        let abgebrochen_vorher = state.ressourcen().bilanz().anfragen_abgebrochen;
        state
            .seq(adresse)
            .neue_seq_clip_generation(crate::audio::Stimme::Kick);
        let fehler = match tokio::time::timeout(Duration::from_millis(250), erster)
            .await
            .expect("Caller darf nicht auf das Producerende warten")
            .unwrap()
        {
            Ok(_) => panic!("veralteter Caller darf keine vorbereitete Quelle übernehmen"),
            Err(e) => e.ereignis(),
        };
        assert!(matches!(
            fehler,
            Event::Error {
                code: ErrorCode::Ueberlastet,
                ..
            }
        ));
        assert!(
            tokio::time::timeout(Duration::from_millis(80), &mut alt)
                .await
                .is_err(),
            "reale ALT-Await-Form bleibt am selben Producer hängen"
        );
        assert!(!zweiter.is_finished());
        assert_eq!(state.ressourcen().bilanz().offene_anfragen, 2);
        assert_eq!(
            state.ressourcen().bilanz().anfragen_abgebrochen,
            abgebrochen_vorher + 1
        );
        assert_eq!(state.ressourcen().haushalt().bilanz().laufend, 1);
        assert!(
            ring.pop().is_err(),
            "Vorbereitung/Abbruch erzeugt keinen Audiobefehl"
        );
        tor.oeffnen();
        let behalten = tokio::time::timeout(Duration::from_secs(15), zweiter)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let alt_source = tokio::time::timeout(Duration::from_secs(15), alt)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let behalten_track = match behalten.befehl(adresse, crate::audio::Stimme::Snare) {
            AudioBefehl::Seq(_, SeqBefehl::Clip(_, Some(track))) => track,
            _ => panic!("vorbereiteter Caller braucht einen tatsächlichen Clipbefehl"),
        };
        assert!(Arc::ptr_eq(
            &behalten_track,
            &crate::decode::TrackPuffer::aus_sampler_leihe(alt_source)
        ));
        assert_eq!(behalten_track.frames(), frames);
        assert!(matches!(
            slices::uebernehme_clip(
                &state,
                7302,
                adresse,
                crate::audio::Stimme::Snare,
                behalten,
                zweite_generation
            ),
            Event::Ok { id: 7302 }
        ));
        assert!(naechster_audiobefehl(&mut ring).is_some());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn owned_originalcaller_veraltete_generation_geht_geteilter_producer_bleibt() {
        owned_pruefe_generationsabbruch_am_clipcaller(false).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn owned_slicecaller_veraltete_generation_geht_geteilter_producer_bleibt() {
        owned_pruefe_generationsabbruch_am_clipcaller(true).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn owned_clipcaller_decodefehler_bleibt_ladefehler_ohne_uebernahme() {
        let o = crate::testordner::Testordner::neu("owned-consumer-decodefehler");
        let pfad = o.join("owned-leerer-sampler.wav");
        schreibe_test_wav_mit_rate(&pfad, 0, 317.0, 48_000);
        let (state, mut ring) = zustand_mit_ring(64);
        state.erlaube_wurzel(o.to_path_buf());
        let ziel = crate::audio::Stimme::Kick;
        let generation = state.seq(Seqadresse::Global).neue_seq_clip_generation(ziel);
        let fehler = match bereite_original_clip_vor(
            &state,
            7303,
            Seqadresse::Global,
            ziel,
            pfad.to_string_lossy().into_owned(),
            generation,
        )
        .await
        {
            Ok(_) => panic!("leere Source ist keine gültige Samplevorbereitung"),
            Err(e) => e.ereignis(),
        };
        assert!(matches!(
            fehler,
            Event::Error {
                code: ErrorCode::LadeFehler,
                ..
            }
        ));
        assert!(ring.pop().is_err());
        assert!(state.seq(Seqadresse::Global).seq_clip_tracks()[ziel.index()].is_none());
    }
    #[tokio::test]
    async fn lokale_warpteile_vom_draht_teilen_das_tatsaechliche_original_pcm() {
        let ordner = crate::testordner::Testordner::neu("ws-lokalwarp-cache");
        let pfad = ordner.join("lokal.wav");
        schreibe_test_wav(&pfad, 176_400, 317.0);
        let (s, _lesegriff) = zustand_mit_ring(64);
        let generation = s.schnitt_generation();
        let kontext = serde_json::json!({
            "phaseTakt": 0.0,
            "punkte": [
                { "quelleS": 0.0, "takt": 0.0 },
                { "quelleS": 2.0, "takt": 1.04 },
                { "quelleS": 4.0, "takt": 2.0 }
            ]
        });
        let payload = serde_json::json!({
            "pfad": pfad.to_string_lossy(), "startTakt": 0.0,
            "laengeTakte": 0.5, "warpKontext": kontext
        });
        let erster: crate::server::protocol::SchnittClip =
            serde_json::from_value(payload.clone()).unwrap();
        let a = schnitt_clip_vom_draht(erster, pfad.clone(), 120.0).unwrap();
        let map = Arc::clone(a.lokaler_warp.as_ref().unwrap());
        let mut teil = payload.clone();
        teil["startTakt"] = serde_json::json!(0.5);
        teil["quelleStartS"] = serde_json::json!(map.quellzeit(1.0));
        teil["warpKontext"]["phaseTakt"] = serde_json::json!(0.5);
        let b = schnitt_clip_vom_draht(
            serde_json::from_value(teil.clone()).unwrap(),
            pfad.clone(),
            120.0,
        )
        .unwrap();
        let a_basis = schnitt_quellbasis(&s, pfad.clone(), a.dehnung, a.lokaler_warp, generation)
            .await
            .unwrap();
        let b_basis = schnitt_quellbasis(&s, pfad.clone(), b.dehnung, b.lokaler_warp, generation)
            .await
            .unwrap();
        let (
            crate::schnitt_spieler::Quellbasis::Warp(a_pcm),
            crate::schnitt_spieler::Quellbasis::Warp(b_pcm),
        ) = (a_basis, b_basis)
        else {
            panic!("Lokale Dehnung muss echtes PCM liefern");
        };
        assert!(
            Arc::ptr_eq(&a_pcm.geteilter_wert(), &b_pcm.geteilter_wert()),
            "Teilclips teilen dieselbe vollständige numerische Abbildung"
        );
        let roh = crate::decode::lade_begrenzt(&pfad, 2 * 1024 * 1024).unwrap();
        let erwartet = crate::schnitt_warp::dehne_lokal_mit_abbruch(&roh, &map, || false).unwrap();
        assert_eq!(a_pcm.frames(), erwartet.frames());
        assert!((0..a_pcm.frames()).any(|i| a_pcm.frame(i).0.abs() > 0.3));
        for i in 0..erwartet.frames() {
            assert_eq!(
                a_pcm.frame(i),
                erwartet.frame(i),
                "Original-PCM am Frame {i}"
            );
        }
        teil["warpKontext"]["phaseTakt"] = serde_json::json!(0.51);
        assert!(
            schnitt_clip_vom_draht(serde_json::from_value(teil).unwrap(), pfad.clone(), 120.0)
                .is_err(),
            "Eine fremde Phase darf die Quellstelle nicht verschieben"
        );
        let mut unsortiert = payload;
        unsortiert["warpMarker"] = serde_json::json!([
            { "id": "zwei", "takt": 0.2, "quelleS": map.quellzeit(0.4) },
            { "id": "eins", "takt": 0.1, "quelleS": map.quellzeit(0.2) }
        ]);
        assert!(
            schnitt_clip_vom_draht(serde_json::from_value(unsortiert).unwrap(), pfad, 120.0)
                .is_err(),
            "Unsortierte sichtbare Marker sind kein gültiger Auftrag"
        );
    }

    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn live_warp_liest_beim_quellenaustausch_weiter_die_gehaltene_generation() {
        let ordner = crate::testordner::Testordner::neu("ws-warp-originalgriff");
        let pfad = ordner.join("original.wav");
        let neu = ordner.join("ersatz.wav");
        schreibe_test_wav(&pfad, 44_100, 317.0);
        schreibe_test_wav(&neu, 44_100, 997.0);
        let original = crate::decode::lade_begrenzt(&pfad, 1024 * 1024).unwrap();
        let erwartet = crate::schnitt_warp::dehne(&original, 1.05);
        let ersatz = crate::decode::lade_begrenzt(&neu, 1024 * 1024).unwrap();
        assert_ne!(
            original.frame(100),
            ersatz.frame(100),
            "Der Kontrollfall trägt wirklich andere Audiodaten"
        );
        let (s, _lesegriff) = zustand_mit_ring(64);
        let generation = s.schnitt_generation();
        let tor = crate::ressourcen::haltepunkt::schliessen(&pfad);
        let plan = {
            let s = Arc::clone(&s);
            let pfad = pfad.clone();
            tokio::spawn(async move { schnitt_quellbasis(&s, pfad, 1.05, None, generation).await })
        };
        assert!(tokio::task::block_in_place(
            || tor.warte_bis_ein_leser_steht(std::time::Duration::from_secs(10))
        ));
        std::fs::rename(&neu, &pfad).expect("Die Schreibsperre erlaubt den Austausch des Namens");
        tor.oeffnen();
        let crate::schnitt_spieler::Quellbasis::Warp(pcm) = plan
            .await
            .unwrap()
            .expect("Der gehaltene Originalauftrag bleibt gültig")
        else {
            panic!("Dehnung muss PCM liefern");
        };
        assert_eq!(pcm.frames(), erwartet.frames());
        for i in 0..erwartet.frames() {
            assert_eq!(
                pcm.frame(i),
                erwartet.frame(i),
                "Kein Ersatz-PCM am Frame {i}"
            );
        }
        let neu_geladen = crate::decode::lade_begrenzt(&pfad, 1024 * 1024).unwrap();
        assert_eq!(
            neu_geladen.frame(100),
            ersatz.frame(100),
            "Neue Aufträge lesen die neue Generation"
        );
    }

    // ── Clipströme halten ihre Quelle

    /// Versucht, die Datei zum Schreiben zu öffnen, wie es ein fremdes Programm täte. Der Griff wird
    /// sofort wieder geschlossen.
    #[cfg(windows)]
    fn fremdes_schreiben(pfad: &Path) -> Option<i32> {
        std::fs::OpenOptions::new()
            .write(true)
            .open(pfad)
            .err()
            .map(|e| e.raw_os_error().unwrap_or(-1))
    }

    /// Wartet, bis die Datei wieder beschreibbar ist (ein Broker-Job kann den Griff einen Atemzug
    /// länger tragen) — höchstens zwei Sekunden.
    #[cfg(windows)]
    async fn warte_bis_beschreibbar(pfad: &Path) -> bool {
        for _ in 0..40 {
            if fremdes_schreiben(pfad).is_none() {
                return true;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        false
    }

    /// Ein Clipstrom der Schnittfläche hält seine Quelle, bis der Plan fällt.
    ///
    /// Der Plan liest seine Clips Block für Block, solange er lebt — Sekunden bis Stunden nach der
    /// Quellenprobe.
    ///
    /// Mit Tempo-Angleich (Warp) trägt der Plan nur das gedehnte Ergebnis im Speicher; dort gilt die
    /// Lease für die Dauer der Arbeit, und danach ist die Datei frei.
    #[cfg(windows)]
    #[tokio::test]
    async fn ein_clipstrom_der_schnittflaeche_haelt_seine_quelle_bis_der_plan_faellt() {
        use crate::schnitt_spieler::Quellbasis;

        let ordner = crate::testordner::Testordner::neu("ws-clipstrom-lease");
        let pfad = ordner.join("q.wav");
        schreibe_test_wav(&pfad, 44_100, 440.0);
        let (s, _lesegriff) = zustand_mit_ring(64);
        let generation = s.schnitt_generation();
        assert_eq!(
            fremdes_schreiben(&pfad),
            None,
            "Voraussetzung: vorher ist die Datei frei"
        );

        let basis = schnitt_quellbasis(&s, pfad.to_path_buf(), 1.0, None, generation)
            .await
            .expect("Quellbasis ohne Angleich");
        assert!(
            matches!(basis, Quellbasis::Blockweise(_)),
            "ohne Angleich streamt der Clip"
        );
        assert_eq!(
            fremdes_schreiben(&pfad),
            Some(32),
            "solange der Plan den Clip hält, darf niemand die Quelle beschreiben"
        );
        drop(basis);
        assert!(
            warte_bis_beschreibbar(&pfad).await,
            "mit dem Plan fällt die Lease: Die Datei ist wieder frei"
        );

        // Mit Angleich: gedehnt im Speicher, die Datei ist nach der Arbeit frei.
        let warp = schnitt_quellbasis(&s, pfad.to_path_buf(), 1.05, None, generation)
            .await
            .expect("Quellbasis mit Angleich");
        assert!(
            matches!(warp, Quellbasis::Warp(_)),
            "mit Angleich trägt der Plan das gedehnte Ergebnis"
        );
        assert!(
            warte_bis_beschreibbar(&pfad).await,
            "der gedehnte Clip hält die Datei nicht fest"
        );
        drop(warp);
    }

    /// Vom ersten gescheiterten Versuch an (die Lease ist genommen) darf bis kurz vor die Rückkehr keiner
    /// mehr gelingen. Der Clip ist gross (11,2 MB PCM), damit das Laden lange genug dauert, um ein Fenster
    /// aufzuspannen.
    ///
    /// Ohne die gehaltene Lease gelängen die Versuche nach der Quellenprobe, während des Ladens.
    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn das_laden_eines_sequenzer_clips_haelt_die_quelle_bis_zum_ende_der_arbeit() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::{Duration, Instant};

        let ordner = crate::testordner::Testordner::neu("ws-clip-lease");
        let pfad = ordner.join("clip.wav");
        // 1,4 Mio Frames Stereo bei 44,1 kHz: 11,2 MB als f32-PCM, unter der Grenze von 12 MiB.
        schreibe_test_wav(&pfad, 1_400_000, 440.0);
        let (s, _lesegriff) = zustand_mit_ring(64);
        s.erlaube_wurzel(ordner.to_path_buf());
        let adresse = Seqadresse::Global;
        let ziel = crate::audio::Stimme::Kick;
        let generation = s.seq(adresse).neue_seq_clip_generation(ziel);

        let versuche = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(Instant, bool)>::new()));
        let halt = std::sync::Arc::new(AtomicBool::new(false));
        let beobachter = {
            let (versuche, halt, pfad) = (
                std::sync::Arc::clone(&versuche),
                std::sync::Arc::clone(&halt),
                pfad.to_path_buf(),
            );
            std::thread::spawn(move || {
                while !halt.load(Ordering::Relaxed) {
                    let t = Instant::now();
                    let ging = fremdes_schreiben(&pfad).is_none();
                    versuche.lock().unwrap().push((t, ging));
                    std::thread::sleep(Duration::from_micros(500));
                }
            })
        };
        let ereignis = lade_clip(
            &s,
            1,
            adresse,
            ziel,
            Some(pfad.to_string_lossy().into_owned()),
            generation,
        )
        .await;
        let ende = Instant::now();
        halt.store(true, Ordering::Relaxed);
        beobachter.join().unwrap();
        assert!(
            matches!(ereignis, Event::Ok { .. }),
            "der Clip muss laden: {ereignis:?}"
        );

        // Eine Kopie, kein Guard: Der Schluss des Tests wartet noch auf ein `.await`.
        let versuche: Vec<(Instant, bool)> = versuche.lock().unwrap().clone();
        let erster_fehlschlag = versuche
            .iter()
            .find(|(_, ging)| !ging)
            .map(|(t, _)| *t)
            .expect("die Lease wurde nie gesehen: Das Maß sieht die Arbeit nicht");
        let spaeter_gelungen: Vec<_> = versuche
            .iter()
            .filter(|(t, ging)| {
                *ging && *t > erster_fehlschlag && *t + Duration::from_millis(5) < ende
            })
            .collect();
        assert!(
            spaeter_gelungen.is_empty(),
            "nach {} Versuchen gelang {} mal ein fremdes Schreiben, nachdem die Lease einmal gehalten war \
             (Arbeitsdauer {:?} ab dem ersten Fehlschlag): Die Quelle war während des Ladens nicht gehalten",
            versuche.len(),
            spaeter_gelungen.len(),
            ende.duration_since(erster_fehlschlag)
        );
        assert!(
            warte_bis_beschreibbar(&pfad).await,
            "nach dem Befehl ist die Datei wieder frei"
        );
    }

    /// Ein Tor mitten im Lesen hält den Worker an, der Befehl wird abgebrochen, ein Schreiber versucht die
    /// Datei zu öffnen: gesperrt. Nach dem Ende des Workers: frei (der Kontrollfall).
    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn der_worker_des_clip_ladens_haelt_die_datei_auch_wenn_der_befehl_geht() {
        use std::time::{Duration, Instant};

        let ordner = crate::testordner::Testordner::neu("ws-clip-lease-worker");
        let pfad = ordner.join("clip-lease-worker.wav");
        schreibe_test_wav(&pfad, 20_000, 440.0);
        let (s, _lesegriff) = zustand_mit_ring(64);
        s.erlaube_wurzel(ordner.to_path_buf());
        let adresse = Seqadresse::Global;
        let ziel = crate::audio::Stimme::Kick;
        let generation = s.seq(adresse).neue_seq_clip_generation(ziel);
        let tor = crate::ressourcen::haltepunkt::schliessen(&pfad);

        let befehl = {
            let s = Arc::clone(&s);
            let pfad = pfad.to_string_lossy().into_owned();
            tokio::spawn(
                async move { lade_clip(&s, 1, adresse, ziel, Some(pfad), generation).await },
            )
        };
        let steht =
            tokio::task::block_in_place(|| tor.warte_bis_ein_leser_steht(Duration::from_secs(10)));
        assert!(steht, "der Worker erreicht das Tor nie");

        // Der Befehl geht: seine Future fällt, die Anfragewache meldet den letzten Verbraucher ab.
        befehl.abort();
        let _ = befehl.await;
        let waehrend = fremdes_schreiben(&pfad);

        // Erst jetzt darf der Worker enden.
        tor.oeffnen();
        let frist = Instant::now() + Duration::from_secs(10);
        while s.ressourcen().haushalt().bilanz().offen > 0 && Instant::now() < frist {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let offen = s.ressourcen().haushalt().bilanz().offen;

        assert_eq!(
            waehrend,
            Some(32),
            "Der Befehl ist weg, der Worker liest noch — und ein Schreiber darf in die Datei \
             ({waehrend:?}): Die Lease gehörte dem Befehl, nicht dem Worker"
        );
        assert_eq!(offen, 0, "Der Worker endet, nachdem das Tor offen ist");
        assert!(
            warte_bis_beschreibbar(&pfad).await,
            "Nach dem Ende des Workers ist die Datei wieder frei (Kontrollfall)"
        );
    }

    /// Der Ablauf ist der des Clip-Ladens: Ein Tor mitten im Lesen hält den Worker an, eine neuere
    /// Absicht (`neue_schnitt_generation`, der Weg im Betrieb) beendet den Plan, ein Schreiber versucht die
    /// Datei zu öffnen: gesperrt. Nach dem Ende des Workers: frei (der Kontrollfall — ohne ihn
    /// bestünde der Test auch bei einer Datei, die nie frei wird).
    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn der_worker_des_tempo_angleichs_haelt_die_datei_auch_wenn_der_plan_geht() {
        use std::time::{Duration, Instant};

        let ordner = crate::testordner::Testordner::neu("ws-warp-lease-worker");
        let pfad = ordner.join("warp-lease-worker.wav");
        schreibe_test_wav(&pfad, 20_000, 440.0);
        let (s, _lesegriff) = zustand_mit_ring(64);
        let generation = s.schnitt_generation();
        let tor = crate::ressourcen::haltepunkt::schliessen(&pfad);

        let plan = {
            let s = Arc::clone(&s);
            let pfad = pfad.to_path_buf();
            tokio::spawn(async move { schnitt_quellbasis(&s, pfad, 1.05, None, generation).await })
        };
        let steht =
            tokio::task::block_in_place(|| tor.warte_bis_ein_leser_steht(Duration::from_secs(10)));
        assert!(steht, "der Worker des Angleichs erreicht das Tor nie");

        // Eine neuere Absicht ersetzt den Plan: `warte_mit_abbruch` kehrt binnen eines Polls zurück,
        // `schnitt_quellbasis` endet — der Worker steht noch am Tor.
        let _ = s.neue_schnitt_generation();
        let ergebnis = plan.await.expect("der Plan-Task endet");
        assert!(
            ergebnis.is_err(),
            "der ersetzte Plan liefert keine Quellbasis"
        );
        let waehrend = fremdes_schreiben(&pfad);

        // Erst jetzt darf der Worker enden.
        tor.oeffnen();
        let frist = Instant::now() + Duration::from_secs(10);
        while s.ressourcen().haushalt().bilanz().offen > 0 && Instant::now() < frist {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let offen = s.ressourcen().haushalt().bilanz().offen;

        assert_eq!(
            waehrend,
            Some(32),
            "Der Plan ist weg, der Worker des Angleichs liest noch — und ein Schreiber darf in die \
             Datei ({waehrend:?}): Die Lease gehörte `schnitt_quellbasis`, nicht dem Worker"
        );
        assert_eq!(offen, 0, "Der Worker endet, nachdem das Tor offen ist");
        assert!(
            warte_bis_beschreibbar(&pfad).await,
            "Nach dem Ende des Workers ist die Datei wieder frei (Kontrollfall)"
        );
    }

    /// Originalframes/Fs/L/R bleiben erhalten; Callback und Spiegel halten denselben
    /// Source-Arc. Die wirkliche Mono-Samplerlesung folgt dem Gerät ohne PCM-Umetikettieren.
    #[tokio::test]
    async fn ein_geladener_clip_kommt_in_der_geraeterate_an_und_der_spiegel_behaelt_das_original() {
        let ordner = crate::testordner::Testordner::neu("ws-clip-rate");
        let (s, mut ring) = zustand_mit_ring(64);
        s.erlaube_wurzel(ordner.to_path_buf());
        let geraet = s.audio().as_ref().unwrap().abtastrate;
        let anders = if geraet == 44_100 { 48_000 } else { 44_100 };
        let adresse = Seqadresse::Global;
        let ziel = crate::audio::Stimme::Kick;
        let frames = 22_050;
        for (name, rate) in [("anders.wav", anders), ("gleich.wav", geraet)] {
            let pfad = ordner.join(name);
            schreibe_test_wav_mit_rate(&pfad, frames, 440.0, rate);
            let generation = s.seq(adresse).neue_seq_clip_generation(ziel);
            let event = lade_clip(
                &s,
                1,
                adresse,
                ziel,
                Some(pfad.to_string_lossy().into_owned()),
                generation,
            )
            .await;
            assert!(matches!(event, Event::Ok { .. }), "{event:?}");
            let Some(AudioBefehl::Seq(_, SeqBefehl::Clip(_, Some(callback)))) =
                naechster_audiobefehl(&mut ring)
            else {
                panic!("Clip fehlt")
            };
            let spiegel = s.seq(adresse).seq_clip_tracks()[ziel.index()]
                .clone()
                .unwrap();
            assert!(Arc::ptr_eq(&callback, &spiegel));
            assert_eq!(
                (callback.abtastrate(), callback.kanaele(), callback.frames()),
                (rate, 2, frames)
            );
            assert!(callback.sampler_passt_fuer_rate(geraet));
            let mut leser = crate::decode::SamplerLeser::default();
            let step = f64::from(rate) / f64::from(geraet);
            let n = (frames as f64 / step).floor() as usize;
            let ton: Vec<f32> = (0..n)
                .map(|i| {
                    callback
                        .sampler_mono(i as f64 * step, step, &mut leser)
                        .unwrap()
                })
                .collect();
            assert!(
                ton.iter().any(|x| x.abs() > 0.3),
                "vorbereiteter Abgriff muss klingen"
            );
            let crosses = ton.windows(2).filter(|p| p[0] <= 0.0 && p[1] > 0.0).count();
            let hz = crosses as f64 / (n as f64 / f64::from(geraet));
            assert!((hz - 440.0).abs() < 4.0, "{name}: {hz} Hz");
        }
    }

    /// Tatsächliche Sourcevorbereitung nach Gerätewechsel: Originalframes und L/R
    /// bleiben erhalten, die Leser sind vor Ringannahme für die Zielrate vorbereitet.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn ein_sequenzer_clip_kommt_nach_dem_geraetewechsel_in_der_rate_des_neuen_geraets_an() {
        use crate::server::geraetewechsel::{
            befehle_mit_clipwandlung, clips_fuer_rate, momentaufnahme,
        };

        let ordner = crate::testordner::Testordner::neu("ws-clip-geraetewechsel");
        let (s, mut lesegriff) = zustand_mit_ring(64);
        s.erlaube_wurzel(ordner.to_path_buf());
        let alt = s
            .audio()
            .as_ref()
            .map(|a| a.abtastrate)
            .expect("der Testzustand hat eine Ausgabe");
        // Drei verschiedene Raten: die Datei, das alte Gerät, das neue. (22 050 Hz gehört dem Messhaken
        // der Wandlungsprobe; hier kommt es nicht vor.)
        let neu = alt / 2;
        let datei = 32_000u32;
        assert!(datei != alt && datei != neu && alt != neu);
        let adresse = Seqadresse::Global;
        let mut stimmen = crate::audio::Stimme::alle_bis(2);
        let anders = stimmen.next().expect("Stimme 0");
        let gleich = stimmen.next().expect("Stimme 1");
        let frames = 16_000usize; // eine halbe Sekunde bei 32 kHz
        for (stimme, name, rate) in [(anders, "datei.wav", datei), (gleich, "neu.wav", neu)] {
            let pfad = ordner.join(name);
            schreibe_test_wav_mit_rate(&pfad, frames, 440.0, rate);
            let generation = s.seq(adresse).neue_seq_clip_generation(stimme);
            let ereignis = lade_clip(
                &s,
                1,
                adresse,
                stimme,
                Some(pfad.to_string_lossy().into_owned()),
                generation,
            )
            .await;
            assert!(matches!(ereignis, Event::Ok { .. }), "{name}: {ereignis:?}");
            // Den Befehl des Ladens aus dem Ring nehmen: Er gehört dem alten Stream.
            assert!(
                matches!(
                    naechster_audiobefehl(&mut lesegriff),
                    Some(AudioBefehl::Seq(_, SeqBefehl::Clip(_, Some(_))))
                ),
                "{name}: Im Ring liegt kein Clip-Befehl"
            );
        }

        // Der Wechsel: der Stand des alten Streams, die Wandlung auf die Rate des neuen, die Befehle für den neuen.
        let auf = momentaufnahme(&s).expect("der Testzustand hat eine Ausgabe");
        let wandlungen = clips_fuer_rate(&s, neu)
            .await
            .expect("neue Zielrate muss vollständig vorbereitet sein");
        let liste = befehle_mit_clipwandlung(&auf, neu as f32, &wandlungen);
        let clip_von = |stimme: crate::audio::Stimme| {
            liste
                .iter()
                .find_map(|b| match b {
                    AudioBefehl::Seq(a, SeqBefehl::Clip(st, Some(p)))
                        if *a == adresse && *st == stimme =>
                    {
                        Some(Arc::clone(p))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| {
                    panic!("Im Neuaufbau fehlt der Clip der Stimme {}", stimme.index())
                })
        };

        let puffer = clip_von(anders);
        assert!(puffer.sampler_passt_fuer_rate(neu));
        assert_eq!(
            (puffer.abtastrate(), puffer.frames(), puffer.kanaele()),
            (datei, frames, 2)
        );
        let mut leser = crate::decode::SamplerLeser::default();
        let step = f64::from(datei) / f64::from(neu);
        let n = (frames as f64 / step).floor() as usize;
        let ton: Vec<f32> = (0..n)
            .map(|i| {
                puffer
                    .sampler_mono(i as f64 * step, step, &mut leser)
                    .unwrap()
            })
            .collect();
        let crossings = ton.windows(2).filter(|p| p[0] <= 0.0 && p[1] > 0.0).count();
        let hz = crossings as f64 / (n as f64 / f64::from(neu));
        assert!(
            (hz - 440.0).abs() < 4.0,
            "wirkliche Zielratenlesung: {hz} Hz"
        );
        // Der Spiegel bleibt das Original (Dateirate, Stereo) — er dient dem nächsten Wechsel und dem Offline-Render.
        let spiegel = s.seq(adresse).seq_clip_tracks();
        let original = spiegel[anders.index()]
            .clone()
            .expect("der Spiegel trägt den Clip");
        assert_eq!(
            original.abtastrate(),
            datei,
            "der Spiegel behält das Original"
        );
        assert!(!Arc::ptr_eq(&puffer, &original));

        // Auch gleiche Originalrate braucht bei niedrigerem Ziel eine neue LOD-Vorbereitung.
        let unveraendert = clip_von(gleich);
        assert!(unveraendert.sampler_passt_fuer_rate(neu));
        let original_gleich = spiegel[gleich.index()]
            .clone()
            .expect("der Spiegel trägt den zweiten Clip");
        assert!(
            !Arc::ptr_eq(&unveraendert, &original_gleich),
            "Zielvorbereitung darf nicht durch bloß gleiche Originalrate ersetzt werden"
        );
    }

    /// Blockierter Haushalt beendet Vorbereiten innerhalb der Frist mit Fehler;
    /// der bisherige Stream und seine Quelle bleiben bis echtem Erfolg erhalten.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ein_blockierter_haushalt_haelt_den_neuaufbau_nicht_laenger_als_die_frist_auf() {
        use crate::server::geraetewechsel::{
            befehle_mit_clipwandlung, clips_fuer_rate_binnen, momentaufnahme,
        };
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::{Duration, Instant};

        let ordner = crate::testordner::Testordner::neu("ws-clip-frist");
        let (s, mut lesegriff) = zustand_mit_ring(64);
        s.erlaube_wurzel(ordner.to_path_buf());
        let alt = s
            .audio()
            .as_ref()
            .map(|a| a.abtastrate)
            .expect("der Testzustand hat eine Ausgabe");
        // Drei verschiedene Raten: die Datei, das alte Gerät, das neue (nicht 22 050 Hz: Messhaken).
        let neu = alt / 2;
        let datei = 32_000u32;
        assert!(datei != alt && datei != neu);
        let adresse = Seqadresse::Global;
        let ziel = crate::audio::Stimme::Kick;
        let pfad = ordner.join("frist.wav");
        schreibe_test_wav_mit_rate(&pfad, 16_000, 440.0, datei);
        let generation = s.seq(adresse).neue_seq_clip_generation(ziel);
        let ereignis = lade_clip(
            &s,
            1,
            adresse,
            ziel,
            Some(pfad.to_string_lossy().into_owned()),
            generation,
        )
        .await;
        assert!(matches!(ereignis, Event::Ok { .. }), "{ereignis:?}");
        // Der Befehl des Ladens gehört dem alten Stream.
        assert!(naechster_audiobefehl(&mut lesegriff).is_some());

        // Alle Wandlungsplätze belegen: je Platz ein Einmalauftrag derselben Klasse, ohne Absicht.
        // Wie viele es sind, sagt der Haushalt dieses Rechners.
        assert!(matches!(
            CLIP_WANDLUNG_KLASSE,
            crate::ressourcen::Jobklasse::SichtbareWelle
        ));
        let plaetze = s
            .ressourcen()
            .haushalt()
            .grenzen()
            .klassen
            .sichtbare_welle
            .laufend;
        assert!(plaetze >= 1, "die Klasse hat keinen Platz");
        let begonnen = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let frei = Arc::new(AtomicBool::new(false));
        struct Freigabe(Arc<AtomicBool>);
        impl Drop for Freigabe {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Release);
            }
        }
        let _freigabe = Freigabe(Arc::clone(&frei));
        let platzhalter: Vec<_> = (0..plaetze)
            .map(|_| {
                let s = Arc::clone(&s);
                let (begonnen, frei) = (Arc::clone(&begonnen), Arc::clone(&frei));
                tokio::spawn(async move {
                    s.ressourcen()
                        .ausfuehren(
                            crate::ressourcen::Bedarf {
                                klasse: CLIP_WANDLUNG_KLASSE,
                                cpu_einheiten: 1,
                                io_einheiten: 0,
                                bytes_spitze: CLIP_WANDLUNG_ARBEIT_MAX_BYTES,
                                bytes_ergebnis_max: 0,
                                ergebnis: None,
                                absicht: None,
                            },
                            move |_| {
                                begonnen.fetch_add(1, Ordering::AcqRel);
                                while !frei.load(Ordering::Acquire) {
                                    std::thread::sleep(Duration::from_millis(2));
                                }
                                Ok::<_, String>(())
                            },
                        )
                        .await
                })
            })
            .collect();
        for _ in 0..400 {
            if begonnen.load(Ordering::Acquire) == plaetze {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(
            begonnen.load(Ordering::Acquire),
            plaetze,
            "nicht jeder Platzhalter läuft an"
        );

        let clip_in =
            |auf: &crate::server::geraetewechsel::Momentaufnahme,
             wandlungen: &crate::server::geraetewechsel::ClipWandlungen| {
                befehle_mit_clipwandlung(auf, neu as f32, wandlungen)
                    .into_iter()
                    .find_map(|b| match b {
                        AudioBefehl::Seq(a, SeqBefehl::Clip(st, Some(p)))
                            if a == adresse && st == ziel =>
                        {
                            Some(p)
                        }
                        _ => None,
                    })
                    .expect("Im Neuaufbau fehlt der Clip")
            };
        let auf = momentaufnahme(&s).expect("der Testzustand hat eine Ausgabe");

        // Kein akzeptierter neuer Stream darf auf den unvorbereiteten Clip zurückfallen.
        let beginn = Instant::now();
        let ohne = tokio::time::timeout(
            Duration::from_secs(5),
            clips_fuer_rate_binnen(&s, neu, Duration::from_millis(300)),
        )
        .await
        .expect("der Neuaufbau hängt am belegten Haushalt: Die Frist gilt nicht");
        let dauer = beginn.elapsed();
        assert!(
            dauer >= Duration::from_millis(250) && dauer < Duration::from_secs(3),
            "der Aufruf kehrte nach {dauer:?} zurück, die Frist beträgt 300 ms"
        );
        assert!(
            ohne.is_err(),
            "unvorbereitete Source darf nicht als erfolgreicher Wechsel gelten"
        );
        assert_eq!(s.audio().as_ref().unwrap().abtastrate, alt);
        assert!(
            !s.seq(adresse).seq_clip_tracks()[ziel.index()]
                .as_ref()
                .unwrap()
                .sampler_passt_fuer_rate(neu)
        );

        // Kontrollfall: Die Plätze sind frei, derselbe Aufruf wandelt.
        frei.store(true, Ordering::Release);
        for p in platzhalter {
            p.await
                .expect("der Platzhalter endet")
                .expect("der Platzhalter ist ohne Fehler");
        }
        let mit = clips_fuer_rate_binnen(&s, neu, Duration::from_secs(10))
            .await
            .expect("freie Kapazität bereitet die Quelle wirklich vor");
        let vorbereitet = clip_in(&auf, &mit);
        assert!(vorbereitet.sampler_passt_fuer_rate(neu));
        assert_eq!(
            (
                vorbereitet.abtastrate(),
                vorbereitet.kanaele(),
                vorbereitet.frames()
            ),
            (datei, 2, 16_000)
        );
    }

    /// Eine neuere Clipwahl auf dieselbe Stimme bekommt ihre gewandelte Fassung.
    ///
    /// Der Ablauf am Produktionsweg: Die alte Wandlung ist ein Platzhalter mit derselben Absicht (Bereich und
    /// Generation des alten Befehls), derselben Klasse und derselben Spitze wie `wandle_clip_budgetiert`; er läuft und
    /// steht. Die neuere Clipwahl (`lade_clip`, höhere Generation) kommt: Der Platzhalter sieht das Abbruchflag, die
    /// Wandlung des neuen Befehls wartet auf den Platz, bekommt ihn, wenn der Platzhalter endet — und der Callback
    /// bekommt den gewandelten Puffer (Mono, Geräterate).
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn eine_neuere_clipwahl_waehrend_der_wandlung_der_alten_bekommt_ihre_gewandelte_fassung()
    {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::Duration;

        let ordner = crate::testordner::Testordner::neu("ws-clip-neuere-wahl");
        let (s, mut lesegriff) = zustand_mit_ring(64);
        s.erlaube_wurzel(ordner.to_path_buf());
        let geraet = s
            .audio()
            .as_ref()
            .map(|a| a.abtastrate)
            .expect("der Testzustand hat eine Ausgabe");
        // Weder die Geräterate noch die 22 050 Hz des Messhakens.
        let datei = if geraet == 32_000 { 44_100 } else { 32_000 };
        let adresse = Seqadresse::Global;
        let ziel = crate::audio::Stimme::Kick;
        let pfad = ordner.join("neuere-wahl.wav");
        schreibe_test_wav_mit_rate(&pfad, 16_000, 440.0, datei);

        // Die alte Wandlung: derselbe Bedarf, dieselbe Absicht (alte Generation) — sie läuft und steht.
        let alte_generation = s.seq(adresse).neue_seq_clip_generation(ziel);
        let begonnen = Arc::new(AtomicBool::new(false));
        let sah_abbruch = Arc::new(AtomicBool::new(false));
        let frei = Arc::new(AtomicBool::new(false));
        struct Freigabe(Arc<AtomicBool>);
        impl Drop for Freigabe {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Release);
            }
        }
        let _freigabe = Freigabe(Arc::clone(&frei));
        let platzhalter = {
            let s = Arc::clone(&s);
            let (begonnen, sah_abbruch, frei) = (
                Arc::clone(&begonnen),
                Arc::clone(&sah_abbruch),
                Arc::clone(&frei),
            );
            tokio::spawn(async move {
                s.ressourcen()
                    .ausfuehren(
                        crate::ressourcen::Bedarf {
                            klasse: CLIP_WANDLUNG_KLASSE,
                            cpu_einheiten: 1,
                            io_einheiten: 0,
                            bytes_spitze: CLIP_WANDLUNG_ARBEIT_MAX_BYTES,
                            bytes_ergebnis_max: 0,
                            ergebnis: None,
                            absicht: Some(crate::ressourcen::Absicht {
                                bereich: format!("seq:{}:clip:{}", adresse.index(), ziel.index()),
                                generation: alte_generation
                                    .saturating_mul(4)
                                    .saturating_add(2)
                                    .max(1),
                            }),
                        },
                        move |schein| {
                            begonnen.store(true, Ordering::Release);
                            while !frei.load(Ordering::Acquire) {
                                if schein.soll_abbrechen() {
                                    sah_abbruch.store(true, Ordering::Release);
                                }
                                std::thread::sleep(Duration::from_millis(2));
                            }
                            Ok::<_, String>(())
                        },
                    )
                    .await
            })
        };
        for _ in 0..400 {
            if begonnen.load(Ordering::Acquire) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(
            begonnen.load(Ordering::Acquire),
            "die alte Wandlung läuft nie an"
        );

        // Die neuere Clipwahl auf dieselbe Stimme.
        let neue_generation = s.seq(adresse).neue_seq_clip_generation(ziel);
        let wahl = {
            let s = Arc::clone(&s);
            let pfad = pfad.to_string_lossy().into_owned();
            tokio::spawn(async move {
                lade_clip(&s, 1, adresse, ziel, Some(pfad), neue_generation).await
            })
        };
        // Der Platzhalter wird ersetzt: Er sieht das Abbruchflag und endet für seinen Aufrufer mit `Ueberholt`.
        for _ in 0..600 {
            if sah_abbruch.load(Ordering::Acquire) || wahl.is_finished() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(
            sah_abbruch.load(Ordering::Acquire),
            "die neuere Clipwahl ersetzt die alte Wandlung nicht (Befehl schon fertig: {})",
            wahl.is_finished()
        );
        assert!(
            matches!(
                platzhalter.await.expect("der Platzhalter endet"),
                Err(crate::ressourcen::broker::Brokerfehler::Ueberholt)
            ),
            "der Aufrufer der alten Wandlung bekommt `Ueberholt`"
        );

        // Der Platzhalter endet, die Wandlung des neuen Befehls bekommt den Platz.
        frei.store(true, Ordering::Release);
        let ereignis = tokio::time::timeout(Duration::from_secs(10), wahl)
            .await
            .expect("die neuere Clipwahl endet")
            .expect("der Befehl stirbt nicht");
        assert!(
            matches!(ereignis, Event::Ok { .. }),
            "die neuere Clipwahl muss laden: {ereignis:?}"
        );
        let Some(AudioBefehl::Seq(_, SeqBefehl::Clip(_, Some(callback)))) =
            naechster_audiobefehl(&mut lesegriff)
        else {
            panic!("Im Ring liegt kein Clip-Befehl");
        };
        assert!(
            callback.sampler_passt_fuer_rate(geraet),
            "keine stille lineare Ersatzquelle"
        );
        assert_eq!(
            (callback.abtastrate(), callback.kanaele(), callback.frames()),
            (datei, 2, 16_000)
        );
        let mut reader = crate::decode::SamplerLeser::default();
        assert!(
            callback
                .sampler_mono(1000.0, f64::from(datei) / f64::from(geraet), &mut reader)
                .unwrap()
                .is_finite()
        );
    }

    /// Die Aktivierung einer Zeitlinie steht unter dem Haushalt. Sechs Befehle `seqZeitlinieAktivieren` kommen
    /// zugleich; jede Aktivierung dauert künstlich 120 ms (Messhaken `zeitlinienmessung`, nur Testbau, nur für Projekte
    /// mit dem Präfix), damit sich ihre Läufe überlappen, wenn nichts sie bremst. Gemessen wird die größte Zahl
    /// gleichzeitig laufender Aktivierungen.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn gleichzeitige_zeitlinienaktivierungen_stehen_unter_dem_haushalt() {
        use super::zeitlinienmessung as messung;

        let (s, _ring) = zustand_mit_ring(64);
        let erlaubt = s
            .ressourcen()
            .haushalt()
            .grenzen()
            .klassen
            .sichtbare_welle
            .laufend;

        // Der Haken muss die Überlappung sehen — sonst sagte die Zahl unten nichts.
        assert!(
            erlaubt < 6,
            "die Kontrolle braucht ein Klassenlimit unter sechs, sonst ist nichts zu begrenzen"
        );
        messung::zuruecksetzen(120);
        let alte: Vec<_> = (0..6u32)
            .map(|i| {
                let zustand = Arc::clone(&s);
                let name = format!("{}alt-{i}", messung::PRAEFIX);
                let auftrag = reserviere_zeitlinienauftrag(&zustand).unwrap();
                tokio::task::spawn_blocking(move || {
                    schalte_zeitlinie(
                        &zustand,
                        Zeitlinienziel {
                            adresse: ereignisadresse(None),
                            deck: None,
                            ab_takt: None,
                        },
                        &name,
                        &|| false,
                        auftrag,
                        Schaltstand::Ungelesen,
                        None,
                    )
                })
            })
            .collect();
        for alt in alte {
            let _ = alt.await.expect("der alte Weg darf nicht fallen");
        }
        let ohne_haushalt = messung::hoechst();
        assert_eq!(
            messung::gesamt(),
            6,
            "Kontrolle des Melders: Der alte Weg muss alle sechs zählen"
        );
        assert!(
            ohne_haushalt > erlaubt,
            "Der Haken sieht am alten Weg keine Überlappung ({ohne_haushalt} zugleich, Klasse erlaubt {erlaubt}): \
             er misst nichts"
        );

        messung::zuruecksetzen(120);
        let mut aufgaben = Vec::new();
        for i in 0..6u32 {
            let zustand = Arc::clone(&s);
            let auftrag = reserviere_zeitlinienauftrag(&zustand);
            aufgaben.push(tokio::spawn(async move {
                aktiviere_zeitlinie(
                    &zustand,
                    1 + i,
                    format!("{}{i}", messung::PRAEFIX),
                    None,
                    None,
                    auftrag,
                )
                .await
            }));
        }
        let mut meldungen = Vec::new();
        for (i, aufgabe) in aufgaben.into_iter().enumerate() {
            let ereignis = aufgabe.await.expect("die Aufgabe darf nicht fallen");
            match ereignis {
                Event::Error { code, message, .. } => {
                    assert!(
                        !matches!(code, ErrorCode::Ueberlastet),
                        "Aktivierung {i} darf nicht an der Begrenzung scheitern, sie muss warten: {message}"
                    );
                    meldungen.push(format!("{i}: {code:?} {message}"));
                }
                anderes => {
                    panic!("Ohne Projektdatei muss die Aktivierung fachlich scheitern: {anderes:?}")
                }
            }
        }
        assert_eq!(
            messung::gesamt(),
            6,
            "Kontrolle des Melders: Jede Aktivierung muss gezählt worden sein; die Antworten: {meldungen:?}"
        );
        assert_eq!(
            ZEITLINIE_KLASSE,
            crate::ressourcen::Jobklasse::SichtbareWelle,
            "die Grenze unten gilt der Klasse `sichtbare_welle`"
        );
        eprintln!(
            "ohne Haushalt (spawn_blocking) {ohne_haushalt} von 6 zugleich, am Haushalt {} (die Klasse erlaubt {erlaubt})",
            messung::hoechst()
        );
        assert!(
            messung::hoechst() >= 1 && messung::hoechst() <= erlaubt,
            "{} Aktivierungen liefen zugleich, die Klasse erlaubt {erlaubt}: Die Aktivierung steht nicht unter dem Haushalt",
            messung::hoechst()
        );
        let bilanz = s.ressourcen().haushalt().bilanz();
        assert_eq!(bilanz.laufend, 0, "kein Auftrag läuft mehr");
        assert_eq!(
            (bilanz.cpu_belegt, bilanz.io_belegt, bilanz.bytes_belegt),
            (0, 0, 0),
            "CPU, I/O und Bytes sind zurückgegeben"
        );
    }

    /// Die Wandlung eines Sequenzer-Clips steht unter dem Haushalt. Acht Stimmen laden zugleich einen
    /// Clip, dessen Rate nicht die des Geräts ist; jede Wandlung dauert künstlich 120 ms (Messhaken
    /// `clipwandlung_messung`, nur Testbau), damit sich ihre Läufe überlappen, wenn nichts sie bremst.
    /// Gemessen wird die größte Zahl gleichzeitig laufender Wandlungen.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn gleichzeitige_clipwandlungen_stehen_unter_dem_haushalt() {
        use super::clipwandlung_messung as messung;

        let ordner = crate::testordner::Testordner::neu("ws-clip-haushalt");
        let (s, _lesegriff) = zustand_mit_ring(64);
        s.erlaube_wurzel(ordner.to_path_buf());
        let geraet = s
            .audio()
            .as_ref()
            .map(|a| a.abtastrate)
            .expect("der Testzustand hat eine Ausgabe");
        assert_ne!(
            geraet,
            messung::MESSRATE,
            "die Messrate muss gewandelt werden"
        );

        let stimmen: Vec<crate::audio::Stimme> = [
            crate::audio::Stimme::Kick,
            crate::audio::Stimme::Snare,
            crate::audio::Stimme::HiHat,
            crate::audio::Stimme::Bass,
        ]
        .into_iter()
        .chain((0..4).map(crate::audio::Stimme::Frei))
        .collect();
        messung::zuruecksetzen(120);
        let mut aufgaben = Vec::new();
        for (i, ziel) in stimmen.iter().copied().enumerate() {
            let pfad = ordner.join(format!("clip-{i}.wav"));
            // Eine Sekunde bei der Messrate: klein genug, dass die Dekodierung nie der Engpass ist.
            schreibe_test_wav_mit_rate(&pfad, 22_050, 220.0 + 20.0 * i as f32, messung::MESSRATE);
            let generation = s.seq(Seqadresse::Global).neue_seq_clip_generation(ziel);
            let zustand = Arc::clone(&s);
            aufgaben.push(tokio::spawn(async move {
                lade_clip(
                    &zustand,
                    1 + i as u32,
                    Seqadresse::Global,
                    ziel,
                    Some(pfad.to_string_lossy().into_owned()),
                    generation,
                )
                .await
            }));
        }
        for (i, aufgabe) in aufgaben.into_iter().enumerate() {
            let ereignis = aufgabe.await.expect("die Ladeaufgabe darf nicht fallen");
            assert!(
                matches!(ereignis, Event::Ok { .. }),
                "Clip {i} muss laden, auch wenn er warten muss: {ereignis:?}"
            );
        }

        assert_eq!(
            messung::gesamt(),
            stimmen.len(),
            "Kontrolle des Melders: Jede Wandlung muss gezählt worden sein"
        );
        // Die Grenze unten ist die Grenze der Klasse der Wandlung — nicht die irgendeiner anderen.
        assert_eq!(
            CLIP_WANDLUNG_KLASSE,
            crate::ressourcen::Jobklasse::SichtbareWelle,
            "die Grenze unten gilt der Klasse `sichtbare_welle`"
        );
        let erlaubt = s
            .ressourcen()
            .haushalt()
            .grenzen()
            .klassen
            .sichtbare_welle
            .laufend;
        assert!(
            messung::hoechst() >= 1 && messung::hoechst() <= erlaubt,
            "{} Wandlungen liefen zugleich, die Klasse erlaubt {erlaubt}: Die Wandlung steht nicht unter dem Haushalt",
            messung::hoechst()
        );

        // Ausgangsbelegung: Nach dem letzten Clip läuft nichts mehr, und CPU und I/O sind zurück.
        let bilanz = s.ressourcen().haushalt().bilanz();
        assert_eq!(bilanz.laufend, 0, "kein Auftrag läuft mehr");
        assert_eq!(
            (bilanz.cpu_belegt, bilanz.io_belegt),
            (0, 0),
            "CPU und I/O sind zurückgegeben"
        );
    }

    /// Ein Clip als JSON, wie die Fläche ihn schickt, mit oder ohne Tonhöhen-Feld — der echte Draht,
    /// nicht ein von Hand gebauter Clip.
    fn draht_clip(
        pfad: &Path,
        start: f64,
        laenge: f64,
        quelle: f64,
        halbtoene: Option<f64>,
    ) -> crate::server::protocol::SchnittClip {
        let tonhoehe = halbtoene.map_or(String::new(), |h| {
            format!(r#","tonhoeheHalbtoene":{h},"tonhoeheModus":"geschwindigkeit""#)
        });
        serde_json::from_str(&format!(
            r#"{{"pfad":{:?},"startTakt":{start},"laengeTakte":{laenge},"quelleStartS":{quelle},"gain":0.9{tonhoehe}}}"#,
            pfad.to_string_lossy()
        ))
        .expect("ein Clip vom Draht")
    }

    /// Die Nutzlast der Fläche wird zur Kette, wenn sie die Tonhöhe schickt — und nur dann. Der
    /// echte Weg: JSON → `SchnittClip` → `schnitt_clips_vom_draht` → `Auftrag` → Bounce.
    ///
    /// * Mit `tonhoeheHalbtoene` an beiden Clips: eine Kette, und der Bounce ist bis auf 1e-6 der
    ///   ganze Clip.
    #[test]
    fn die_nutzlast_der_flaeche_wird_zur_kette_wenn_sie_die_tonhoehe_schickt_und_nur_dann() {
        let ordner = crate::testordner::Testordner::neu("ws-kette");
        let datei = ordner.join("q.wav");
        schreibe_test_wav(&datei, 88_200, 440.0);
        let tempo = 120.0; // ein Takt = 2 s
        let pfade = |n: usize| vec![datei.to_path_buf(); n];
        let render = |clips: Vec<crate::schnitt::Clip>| {
            crate::schnitt::rendere(&crate::schnitt::Auftrag {
                tempo,
                abtastrate: 48_000,
                clips,
                spuren: Vec::new(),
                master_db: 0.0,
            })
            .expect("rendern")
        };
        let ganz = render(
            schnitt_clips_vom_draht(
                vec![draht_clip(&datei, 0.0, 1.0, 0.0, Some(0.0))],
                pfade(1),
                tempo,
            )
            .unwrap(),
        );

        // Mit Tonhöhe an beiden: eine Kette, der ganze Clip.
        let geteilt = |links: Option<f64>, rechts: Option<f64>| {
            vec![
                draht_clip(&datei, 0.0, 0.4, 0.0, links),
                draht_clip(&datei, 0.4, 0.6, 0.8, rechts),
            ]
        };
        let kette =
            schnitt_clips_vom_draht(geteilt(Some(0.0), Some(0.0)), pfade(2), tempo).unwrap();
        assert_eq!(kette.len(), 1, "zwei neutrale Stücke sind eine Kette");
        let kette_pcm = render(kette);
        assert_eq!(kette_pcm.frames, ganz.frames);
        let abweichung = kette_pcm
            .pcm
            .iter()
            .zip(&ganz.pcm)
            .map(|(x, y)| f64::from((x - y).abs()))
            .fold(0.0, f64::max);
        assert!(
            abweichung <= 1e-6,
            "die Kette der Nutzlast weicht um {abweichung} vom ganzen Clip ab"
        );
        assert!(
            ganz.pcm.iter().any(|x| x.abs() > 0.1),
            "der Ton lebt: sonst bewiese der Vergleich nichts"
        );

        let ohne = schnitt_clips_vom_draht(geteilt(None, None), pfade(2), tempo).unwrap();
        assert_eq!(ohne.len(), 2, "ohne Tonhöhen-Feld bleibt jeder Clip");
        let ohne_pcm = render(ohne);
        assert!(
            ohne_pcm
                .pcm
                .iter()
                .zip(&ganz.pcm)
                .any(|(x, y)| (x - y).abs() > 0.05),
            "ohne die Kette reisst die Hülle die Naht auf"
        );

        // Kontrollen mit Feld: Jede Abweichung hält die Stücke auseinander.
        assert_eq!(
            schnitt_clips_vom_draht(geteilt(Some(0.0), Some(1.0)), pfade(2), tempo)
                .unwrap()
                .len(),
            2,
            "eine andere Tonhöhe trennt die Naht"
        );
        assert_eq!(
            schnitt_clips_vom_draht(geteilt(Some(0.0), None), pfade(2), tempo)
                .unwrap()
                .len(),
            2,
            "ein einzelner Clip ohne Feld macht seine Naht unbekannt"
        );
        let mut mit_fade = geteilt(Some(0.0), Some(0.0));
        mit_fade[0].ausblend_takte = 0.05;
        assert_eq!(
            schnitt_clips_vom_draht(mit_fade, pfade(2), tempo)
                .unwrap()
                .len(),
            2,
            "ein Fade an der Naht bleibt Absicht"
        );
        let mut mit_sprung = geteilt(Some(0.0), Some(0.0));
        mit_sprung[1].quelle_start_s = 0.8 + 1.0 / 48_000.0;
        assert_eq!(
            schnitt_clips_vom_draht(mit_sprung, pfade(2), tempo)
                .unwrap()
                .len(),
            2,
            "ein Quellversatz von einem Sample trennt die Naht"
        );
    }

    // ── Encoder-Trim und Dekodierhinweis

    /// Der Hinweis der Quelle landet im `trackLoaded`.
    ///
    /// Geprueft wird die Abbildung, nicht eine Datei. Mit Kontrolle — ein leerer
    /// Nachweis darf weder eine Zahl noch einen Satz erfinden.
    #[test]
    fn der_dekodierhinweis_der_quelle_steht_im_trackloaded() {
        assert_eq!(
            dekodierfelder(&Quellennachweis::default()),
            (0, 0, None),
            "eine heile Quelle traegt nichts ein"
        );

        let (enc_delay, enc_padding, dekodier_hinweis) = dekodierfelder(&Quellennachweis {
            enc_delay: 576,
            enc_padding: 1_152,
            hinweis: Some("ein beschädigtes Paket wurde übersprungen".to_string()),
        });
        let json = serde_json::to_string(&Event::TrackLoaded {
            id: 9,
            deck: DeckId::A,
            track: TrackInfo {
                generation: 1,
                tempo_quelle: None,
                name: "halb.mp3".into(),
                dauer_s: 12.0,
                abtastrate: 44_100,
                kanaele: 2,
                frames: 529_200,
                enc_delay,
                enc_padding,
                ladedauer_ms: 12,
                speicher_mib: 1.5,
                wellenform_url: "/wellenform/a?v=1".into(),
                wellenform_stride: 128,
                wellenform_buckets: 4_134,
                wellenform_ms: 3,
                analyse: None,
                analyse_fenster_s: None,
                dekodier_hinweis,
            },
        })
        .unwrap();
        assert!(json.contains(r#""encDelay":576"#), "{json}");
        assert!(json.contains(r#""encPadding":1152"#), "{json}");
        assert!(
            json.contains(r#""dekodierHinweis":"ein beschädigtes Paket wurde übersprungen""#),
            "der Satz geht unveraendert an die Oberflaeche: {json}"
        );
    }

    /// TrackLoaded bestaetigt die Loadannahme im Ring. Ein unmittelbar folgender
    /// Sekundenloop darf keinen schon publizierten Callbackbericht voraussetzen und
    /// muss hinter genau diesem Load angewendet werden.
    #[tokio::test]
    async fn lade_loop_folgt_trackloaded_ohne_callback_telemetrie() {
        let ordner = crate::testordner::Testordner::neu("ws-loop-trackloaded");
        let pfad = ordner.join("quelle.wav");
        schreibe_test_wav_mit_rate(&pfad, 48_000, 440.0, 48_000);
        let (s, mut ring) = zustand_mit_ring(64);
        s.erlaube_wurzel(ordner.to_path_buf());
        let deck = DeckId::A;
        let generation = s.neue_deck_generation(deck);
        let geladen = lade_track(
            &s,
            47002,
            deck,
            pfad.to_string_lossy().into_owned(),
            generation,
        )
        .await;
        assert!(matches!(geladen, Event::TrackLoaded { .. }), "{geladen:?}");
        {
            let griff = s.audio();
            let t = griff.as_ref().expect("Audiogriff").telemetrie();
            let dt = &t.decks[0];
            assert!(!dt.hat_track.load(std::sync::atomic::Ordering::Relaxed));
            assert_eq!(dt.rate.load(std::sync::atomic::Ordering::Relaxed), 0);
        }
        // Der UI-Status kennt bereits den gehaltenen Stream; die Callbackrate
        // fehlt weiterhin. Beide Quellen werden getrennt und echt gelesen.
        let vorher = s.status().expect("Audiogriff");
        assert!(vorher.decks[0].hat_track);
        assert_eq!(vorher.decks[0].track_rate, 0);
        let info = s.track_info(deck).expect("angenommene Quelle");
        assert_eq!(info.generation, generation);
        assert_eq!(info.abtastrate, 48_000);
        let ereignis = antwort(
            &s,
            r#"{"type":"setLoop","id":47003,"deck":"a","vonS":0.125,"bisS":0.625}"#,
        );
        assert!(matches!(ereignis, Event::Ok { id: 47003 }), "{ereignis:?}");
        let mut mixer = crate::audio::Mixer::neu(48_000.0);
        let mut geladen = false;
        let mut loop_gesehen = false;
        while let Some(befehl) = naechster_audiobefehl(&mut ring) {
            if matches!(&befehl, AudioBefehl::DeckStreamLade(d, _) if *d == deck) {
                geladen = true;
            }
            if let AudioBefehl::DeckLoop(d, von, bis) = &befehl {
                assert!(
                    geladen,
                    "Die Schleife muss ihrem Load im echten Ring folgen"
                );
                assert_eq!((*d, *von, *bis), (deck, 6_000, 30_000));
                loop_gesehen = true;
            }
            drop(mixer.befehl(befehl));
        }
        assert!(loop_gesehen);
        assert_eq!(mixer.deck(deck).loop_grenzen(), Some((6_000, 30_000)));
        assert!(matches!(
            antwort(&s, r#"{"type":"unloadTrack","id":47004,"deck":"a"}"#),
            Event::Ok { .. }
        ));
    }

    /// Die neue Quelle ist angenommen, der echte Mixer hat noch die alte.
    /// Sekunden muessen mit der neuen Quellrate in Quellframes umgesetzt werden.
    #[tokio::test]
    async fn lade_loop_nimmt_neue_quellrate_und_generation_vor_callback() {
        let ordner = crate::testordner::Testordner::neu("ws-loop-neue-rate");
        let erste = ordner.join("erste.wav");
        let zweite = ordner.join("zweite.wav");
        schreibe_test_wav_mit_rate(&erste, 48_000, 440.0, 48_000);
        schreibe_test_wav_mit_rate(&zweite, 96_000, 880.0, 96_000);
        let (s, mut ring) = zustand_mit_ring(64);
        s.erlaube_wurzel(ordner.to_path_buf());
        let deck = DeckId::A;
        let mut mixer = crate::audio::Mixer::neu(48_000.0);
        let g1 = s.neue_deck_generation(deck);
        assert!(matches!(
            lade_track(&s, 1, deck, erste.to_string_lossy().into_owned(), g1).await,
            Event::TrackLoaded { .. }
        ));
        while let Some(befehl) = naechster_audiobefehl(&mut ring) {
            drop(mixer.befehl(befehl));
        }
        assert_eq!(mixer.deck(deck).track_rate(), 48_000);
        let g2 = s.neue_deck_generation(deck);
        assert_ne!(g1, g2);
        assert!(matches!(
            lade_track(&s, 2, deck, zweite.to_string_lossy().into_owned(), g2).await,
            Event::TrackLoaded { .. }
        ));
        assert_eq!(
            mixer.deck(deck).track_rate(),
            48_000,
            "Load B ist noch nicht angewendet"
        );
        let info = s.track_info(deck).expect("Load B ist angenommen");
        assert_eq!(info.generation, g2);
        assert_eq!(info.abtastrate, 96_000);
        let ereignis = antwort(
            &s,
            r#"{"type":"setLoop","id":3,"deck":"a","vonS":0.125,"bisS":0.625}"#,
        );
        assert!(matches!(ereignis, Event::Ok { id: 3 }), "{ereignis:?}");
        let mut load_b_gesehen = false;
        let mut loop_gesehen = false;
        while let Some(befehl) = naechster_audiobefehl(&mut ring) {
            if matches!(&befehl, AudioBefehl::DeckStreamLade(d, _) if *d == deck) {
                load_b_gesehen = true;
            }
            if let AudioBefehl::DeckLoop(d, von, bis) = &befehl {
                assert!(load_b_gesehen, "Loop folgt dem angenommenen Load B");
                assert_eq!((*d, *von, *bis), (deck, 12_000, 60_000));
                loop_gesehen = true;
            }
            drop(mixer.befehl(befehl));
        }
        assert!(loop_gesehen);
        assert_eq!(mixer.deck(deck).track_rate(), 96_000);
        assert_eq!(mixer.deck(deck).loop_grenzen(), Some((12_000, 60_000)));
        assert!(matches!(
            antwort(&s, r#"{"type":"unloadTrack","id":4,"deck":"a"}"#),
            Event::Ok { .. }
        ));
    }

    /// Wie bei `setLoop` kommen Rate und Generation aus dem angenommenen Load (`befehlsrate`), unter dem Sendegate
    /// nachgeprüft.
    ///
    /// `setBeatloop` rechnet zusätzlich mit der Position aus der Callbacktelemetrie, und die ist nach einem Reload
    /// die des alten Tracks: Es sagt ab, statt zu raten.
    async fn deck_direkt_nach_trackloaded(
        name: &str,
    ) -> (
        Arc<AppState>,
        rtrb::Consumer<AudioBefehl>,
        crate::testordner::Testordner,
    ) {
        let ordner = crate::testordner::Testordner::neu(name);
        let pfad = ordner.join("quelle.wav");
        schreibe_test_wav_mit_rate(&pfad, 48_000, 440.0, 48_000);
        let (s, ring) = zustand_mit_ring(64);
        s.erlaube_wurzel(ordner.to_path_buf());
        let deck = DeckId::A;
        let generation = s.neue_deck_generation(deck);
        let geladen = lade_track(
            &s,
            47100,
            deck,
            pfad.to_string_lossy().into_owned(),
            generation,
        )
        .await;
        assert!(matches!(geladen, Event::TrackLoaded { .. }), "{geladen:?}");
        assert_eq!(s.status().expect("Audiogriff").decks[0].track_rate, 0);
        assert_eq!(
            s.track_info(deck).expect("angenommene Quelle").abtastrate,
            48_000
        );
        (s, ring, ordner)
    }

    fn befehl_hinter_dem_load(
        ring: &mut rtrb::Consumer<AudioBefehl>,
        gesucht: impl Fn(&AudioBefehl) -> bool,
    ) -> bool {
        let mut geladen = false;
        let mut gefunden = false;
        while let Some(befehl) = naechster_audiobefehl(ring) {
            if matches!(&befehl, AudioBefehl::DeckStreamLade(d, _) if *d == DeckId::A) {
                geladen = true;
            }
            if gesucht(&befehl) {
                assert!(geladen, "Der Befehl muss seinem Load im echten Ring folgen");
                gefunden = true;
            }
        }
        gefunden
    }

    #[tokio::test]
    async fn lade_seek_folgt_trackloaded_ohne_callback_telemetrie() {
        let (s, mut ring, _ordner) = deck_direkt_nach_trackloaded("ws-seek-trackloaded").await;
        let ereignis = antwort(
            &s,
            r#"{"type":"seek","id":47103,"deck":"a","positionS":0.5}"#,
        );
        assert!(matches!(ereignis, Event::Ok { id: 47103 }), "{ereignis:?}");
        assert!(
            befehl_hinter_dem_load(&mut ring, |b| matches!(
                b,
                AudioBefehl::DeckSuche(d, frame) if *d == DeckId::A && *frame == 24_000
            )),
            "der Sprung auf 0,5 s (24 000 Frames) stand nicht im Ring"
        );
        assert!(matches!(
            antwort(&s, r#"{"type":"unloadTrack","id":47104,"deck":"a"}"#),
            Event::Ok { .. }
        ));
    }

    #[tokio::test]
    async fn lade_beatjump_folgt_trackloaded_ohne_callback_telemetrie() {
        let (s, mut ring, _ordner) = deck_direkt_nach_trackloaded("ws-beatjump-trackloaded").await;
        // Das Gitter setzt sonst die Analyse; die Testquelle (ein Ton) hat keines. 120 bpm: ein Beat sind 0,5 s,
        // zwei Beats 48 000 Frames.
        s.setze_beatgrid(DeckId::A, Some((0.0, 0.5)));
        let ereignis = antwort(&s, r#"{"type":"beatJump","id":47203,"deck":"a","beats":2}"#);
        assert!(matches!(ereignis, Event::Ok { id: 47203 }), "{ereignis:?}");
        assert!(
            befehl_hinter_dem_load(&mut ring, |b| matches!(
                b,
                AudioBefehl::DeckSpringeRelativ(d, delta) if *d == DeckId::A && *delta == 48_000
            )),
            "der Sprung um zwei Beats (48 000 Frames) stand nicht im Ring"
        );
        assert!(matches!(
            antwort(&s, r#"{"type":"unloadTrack","id":47204,"deck":"a"}"#),
            Event::Ok { .. }
        ));
    }

    #[tokio::test]
    async fn lade_hotcue_sprung_folgt_trackloaded_ohne_callback_telemetrie() {
        let (s, mut ring, _ordner) = deck_direkt_nach_trackloaded("ws-hotcue-trackloaded").await;
        // Die Marke liegt bei 0,25 s; gesetzt wird sie am Zustand, wie ein früheres Laden sie aus der Bibliothek holt.
        assert!(s.setze_hotcue(DeckId::A, 0, Some(0.25)));
        let ereignis = antwort(
            &s,
            r#"{"type":"jumpHotcue","id":47303,"deck":"a","index":0}"#,
        );
        assert!(matches!(ereignis, Event::Ok { id: 47303 }), "{ereignis:?}");
        assert!(
            befehl_hinter_dem_load(&mut ring, |b| matches!(
                b,
                AudioBefehl::DeckSuche(d, frame) if *d == DeckId::A && *frame == 12_000
            )),
            "der Sprung auf die Marke bei 0,25 s (12 000 Frames) stand nicht im Ring"
        );
        assert!(matches!(
            antwort(&s, r#"{"type":"unloadTrack","id":47304,"deck":"a"}"#),
            Event::Ok { .. }
        ));
    }

    #[tokio::test]
    async fn lade_loop_erfindet_keinen_track_nach_abgewiesenem_load_oder_unload() {
        let (s, mut ring) = zustand_mit_ring(64);
        let loop_json = r#"{"type":"setLoop","id":5,"deck":"a","vonS":0.125,"bisS":0.625}"#;
        assert!(matches!(
            antwort(&s, loop_json),
            Event::Error {
                code: ErrorCode::BadRequest,
                ..
            }
        ));
        let ordner = crate::testordner::Testordner::neu("ws-loop-kein-track");
        let pfad = ordner.join("quelle.wav");
        schreibe_test_wav_mit_rate(&pfad, 48_000, 440.0, 48_000);
        s.erlaube_wurzel(ordner.to_path_buf());
        assert!(s.audio().as_ref().unwrap().ring_vollschreiben() > 0);
        let deck = DeckId::A;
        let generation = s.neue_deck_generation(deck);
        assert!(matches!(
            lade_track(&s, 6, deck, pfad.to_string_lossy().into_owned(), generation).await,
            Event::Error {
                code: ErrorCode::Ueberlastet,
                ..
            }
        ));
        assert!(s.track_info(deck).is_none());
        assert!(matches!(
            antwort(&s, loop_json),
            Event::Error {
                code: ErrorCode::BadRequest,
                ..
            }
        ));
        leere_ring(&mut ring);
        let generation = s.neue_deck_generation(deck);
        assert!(matches!(
            lade_track(&s, 7, deck, pfad.to_string_lossy().into_owned(), generation).await,
            Event::TrackLoaded { .. }
        ));
        assert!(matches!(antwort(&s, loop_json), Event::Ok { .. }));
        assert!(matches!(
            antwort(&s, r#"{"type":"unloadTrack","id":8,"deck":"a"}"#),
            Event::Ok { .. }
        ));
        assert!(s.track_info(deck).is_none());
        assert!(matches!(
            antwort(&s, loop_json),
            Event::Error {
                code: ErrorCode::BadRequest,
                ..
            }
        ));
    }

    /// Ein voller Ring bleibt ein echter Ueberlastfehler. Ein verworfener
    /// Reload erhoeht die Absichtsgeneration, ersetzt aber nicht den Track,
    /// dessen angenommene Generation und Quellrate weiterhin gueltig sind.
    #[tokio::test]
    async fn lade_loop_voller_ring_und_verworfener_reload_behalten_quelle() {
        let ordner = crate::testordner::Testordner::neu("ws-loop-voller-ring");
        let erste = ordner.join("erste.wav");
        let zweite = ordner.join("zweite.wav");
        schreibe_test_wav_mit_rate(&erste, 48_000, 440.0, 48_000);
        schreibe_test_wav_mit_rate(&zweite, 96_000, 880.0, 96_000);
        let (s, mut ring) = zustand_mit_ring(64);
        s.erlaube_wurzel(ordner.to_path_buf());
        let deck = DeckId::A;
        let g1 = s.neue_deck_generation(deck);
        assert!(matches!(
            lade_track(&s, 9, deck, erste.to_string_lossy().into_owned(), g1).await,
            Event::TrackLoaded { .. }
        ));
        let basis = super::super::protocol::Loopbasis {
            art: super::super::protocol::LoopbasisArt::Gesamt,
            bpm: 120.0,
            beats: 4.0,
        };
        s.setze_loop_basis(deck, Some(basis));
        assert!(s.audio().as_ref().unwrap().ring_vollschreiben() > 0);
        let loop_json = r#"{"type":"setLoop","id":10,"deck":"a","vonS":0.125,"bisS":0.625}"#;
        let ereignis = antwort(&s, loop_json);
        assert!(
            matches!(
                ereignis,
                Event::Error {
                    code: ErrorCode::Ueberlastet,
                    ..
                }
            ),
            "{ereignis:?}"
        );
        assert_eq!(s.loop_basis(deck), Some(basis), "kein falscher Nachtrag");
        assert_eq!(s.track_info(deck).unwrap().generation, g1);
        let g2 = s.neue_deck_generation(deck);
        assert_ne!(g1, g2);
        assert!(matches!(
            lade_track(&s, 11, deck, zweite.to_string_lossy().into_owned(), g2).await,
            Event::Error {
                code: ErrorCode::Ueberlastet,
                ..
            }
        ));
        let info = s.track_info(deck).expect("alter angenommener Track bleibt");
        assert_eq!((info.generation, info.abtastrate), (g1, 48_000));
        assert_eq!(s.deck_generation(deck), g2, "fehlgeschlagene neue Absicht");
        leere_ring(&mut ring);
        assert!(matches!(antwort(&s, loop_json), Event::Ok { .. }));
        assert_eq!(s.loop_basis(deck), None);
        match naechster_audiobefehl(&mut ring) {
            Some(AudioBefehl::DeckLoop(d, von, bis)) => {
                assert_eq!((d, von, bis), (deck, 6_000, 30_000));
            }
            anderes => panic!("erwartet echten Loop der alten Quelle, bekam {anderes:?}"),
        }
        assert!(naechster_audiobefehl(&mut ring).is_none());
        assert!(matches!(
            antwort(&s, r#"{"type":"unloadTrack","id":12,"deck":"a"}"#),
            Event::Ok { .. }
        ));
    }

    // `seek`, `beatJump` und `jumpHotcue` brauchen vom Callback nur die Rate und bekommen sie aus dem angenommenen
    // Load. `setBeatloop` braucht auch Position und Tempo, und die gibt es nur im Bericht des Callbacks — und der
    // beschreibt nach einem Load bis zu eine Periode lang noch das Deck davor.

    fn ring_anwenden(
        ring: &mut rtrb::Consumer<AudioBefehl>,
        mixer: &mut crate::audio::Mixer,
    ) -> Vec<(DeckId, u64, u64)> {
        let mut schleifen = Vec::new();
        while let Some(befehl) = naechster_audiobefehl(ring) {
            if let AudioBefehl::DeckLoop(d, von, bis) | AudioBefehl::DeckBeatloop(d, von, bis) =
                &befehl
            {
                schleifen.push((*d, *von, *bis));
            }
            drop(mixer.befehl(befehl));
        }
        schleifen
    }

    /// Was der Callback nach einem Block veröffentlicht, soweit der Beatloop es liest (`callback.rs`, `melde`): ob ein
    /// Track da ist, seine Rate, seine Länge und die Position.
    fn callback_meldet(s: &AppState, mixer: &crate::audio::Mixer, deck: DeckId, position: u64) {
        use std::sync::atomic::Ordering::Relaxed;
        let griff = s.audio();
        let dt = &griff.as_ref().expect("Audiogriff").telemetrie().decks[deck.index()];
        let d = mixer.deck(deck);
        dt.hat_track.store(d.hat_track(), Relaxed);
        dt.rate.store(d.track_rate(), Relaxed);
        dt.frames.store(d.frames_u64(), Relaxed);
        dt.position.store(position, Relaxed);
    }

    fn erwarte_verworfen(ereignis: &Event, id: u32, schleifen: &[(DeckId, u64, u64)]) {
        match ereignis {
            Event::Error {
                id: Some(i),
                code: ErrorCode::Verworfen,
                message,
            } if *i == id => {
                assert!(message.contains("noch nicht angekommen"), "{message}");
            }
            anderes => panic!(
                "erwartet error/verworfen für Befehl {id}, bekam {anderes:?}; Schleifen im Ring: {schleifen:?}"
            ),
        }
    }

    /// Deck A im Zustand „Reload vor dem Callback“: Der Callback meldet noch den alten Track — zwei Sekunden, die
    /// Position bei 1,5 s —, angenommen ist der neue (eine Sekunde, gleiche Rate), dessen Load noch im Ring wartet.
    /// Beide Quellen laufen über den echten Ladeweg; der alte Load ist auf einen echten Mixer angewendet, Rate und Länge
    /// des Berichts stammen aus dessen Deck. Das Gitter (120 bpm) setzt der Test, die Tonquelle hat keins.
    async fn reload_vor_dem_callback(
        name: &str,
    ) -> (
        Arc<AppState>,
        rtrb::Consumer<AudioBefehl>,
        crate::audio::Mixer,
        crate::testordner::Testordner,
    ) {
        let ordner = crate::testordner::Testordner::neu(name);
        let alt = ordner.join("alt.wav");
        let neu = ordner.join("neu.wav");
        schreibe_test_wav_mit_rate(&alt, 96_000, 440.0, 48_000);
        schreibe_test_wav_mit_rate(&neu, 48_000, 880.0, 48_000);
        let (s, mut ring) = zustand_mit_ring(64);
        s.erlaube_wurzel(ordner.to_path_buf());
        let deck = DeckId::A;
        let mut mixer = crate::audio::Mixer::neu(48_000.0);
        let g1 = s.neue_deck_generation(deck);
        assert!(matches!(
            lade_track(&s, 47500, deck, alt.to_string_lossy().into_owned(), g1).await,
            Event::TrackLoaded { .. }
        ));
        ring_anwenden(&mut ring, &mut mixer);
        callback_meldet(&s, &mixer, deck, 72_000);
        let g2 = s.neue_deck_generation(deck);
        assert!(matches!(
            lade_track(&s, 47501, deck, neu.to_string_lossy().into_owned(), g2).await,
            Event::TrackLoaded { .. }
        ));
        s.setze_beatgrid(deck, Some((0.0, 0.5)));
        // Der Bericht beschreibt den alten Track ...
        let bericht = s.status().expect("Audiogriff");
        assert_eq!(bericht.decks[0].track_rate, 48_000);
        assert!(
            bericht.decks[0].dauer_s > 1.9,
            "{}",
            bericht.decks[0].dauer_s
        );
        // ... angenommen ist der neue.
        let info = s.track_info(deck).expect("angenommene Quelle");
        assert_eq!(info.generation, g2);
        assert!(info.frames < 60_000, "{}", info.frames);
        (s, ring, mixer, ordner)
    }

    /// Der erste Load auf einem leeren Deck: angenommen und im Ring, aber der Callback meldet noch kein Deck
    /// (`trackRate` 0).
    #[tokio::test]
    async fn lade_beatloop_sagt_ab_solange_der_callback_den_ersten_track_nicht_meldet() {
        let (s, mut ring, _ordner) = deck_direkt_nach_trackloaded("ws-beatloop-erster-load").await;
        assert!(s.status().expect("Audiogriff").decks[0].hat_track);
        let ereignis = antwort(
            &s,
            r#"{"type":"setBeatloop","id":47401,"deck":"a","beats":4}"#,
        );
        let mut mixer = crate::audio::Mixer::neu(48_000.0);
        let schleifen = ring_anwenden(&mut ring, &mut mixer);
        erwarte_verworfen(&ereignis, 47401, &schleifen);
        assert!(schleifen.is_empty(), "{schleifen:?}");
    }

    /// Der Reload: Der Callback meldet noch den alten Track mit seiner Position (1,5 s = 72 000 Frames), angenommen ist
    /// ein kürzerer.
    #[tokio::test]
    async fn lade_beatloop_sagt_beim_reload_ab_solange_der_callback_den_alten_track_meldet() {
        let (s, mut ring, mut mixer, _ordner) = reload_vor_dem_callback("ws-beatloop-reload").await;
        let ereignis = antwort(
            &s,
            r#"{"type":"setBeatloop","id":47402,"deck":"a","beats":0.5}"#,
        );
        let schleifen = ring_anwenden(&mut ring, &mut mixer);
        erwarte_verworfen(&ereignis, 47402, &schleifen);
        assert!(schleifen.is_empty(), "{schleifen:?}");
        assert_eq!(mixer.deck(DeckId::A).loop_grenzen(), None);
    }

    /// Danach geht es durch: Der Callback wendet den Ring an, der neue Track ist im Deck, und der Bericht nennt seine
    /// Rate und Länge (aus dem echten Deck). Die Schleife liegt an der Position des neuen Tracks (0,6 s): bei
    /// 120 bpm rastet sie auf den Beat bei 0,5 s und ist eine halbe Beat lang — 24 000 bis 36 000 Frames.
    #[tokio::test]
    async fn lade_beatloop_folgt_dem_nachgezogenen_callback_mit_position_des_neuen_tracks() {
        let (s, mut ring, mut mixer, _ordner) =
            reload_vor_dem_callback("ws-beatloop-nachgezogen").await;
        let deck = DeckId::A;
        assert!(ring_anwenden(&mut ring, &mut mixer).is_empty());
        let info = s.track_info(deck).expect("angenommene Quelle");
        assert_eq!(
            mixer.deck(deck).frames_u64(),
            info.frames,
            "Load B ist im Deck angewendet"
        );
        callback_meldet(&s, &mixer, deck, 28_800);
        let ereignis = antwort(
            &s,
            r#"{"type":"setBeatloop","id":47403,"deck":"a","beats":0.5}"#,
        );
        assert!(matches!(ereignis, Event::Ok { id: 47403 }), "{ereignis:?}");
        let schleifen = ring_anwenden(&mut ring, &mut mixer);
        assert_eq!(schleifen, vec![(deck, 24_000, 36_000)]);
        assert_eq!(mixer.deck(deck).loop_grenzen(), Some((24_000, 36_000)));
    }

    /// `setLoop` mit `imTakt`: Ein laufendes Deck bekommt die Schleife über Schläge samt Basis, ein stehendes
    /// springt an ihren Anfang, und ohne das Feld bleibt der freie Bereich. Der nächste Druck auf eine Länge behält
    /// den Anfang.
    #[tokio::test]
    async fn set_loop_im_takt_haelt_das_laufende_deck_und_behaelt_beim_halbieren_den_anfang() {
        use std::sync::atomic::Ordering::Relaxed;
        let (s, mut ring, mut mixer, _ordner) = reload_vor_dem_callback("ws-setloop-im-takt").await;
        let deck = DeckId::A;
        ring_anwenden(&mut ring, &mut mixer);
        callback_meldet(&s, &mixer, deck, 20_000);
        let melde = |laeuft: bool, schleife: bool| {
            let griff = s.audio();
            let dt = &griff.as_ref().expect("Audiogriff").telemetrie().decks[deck.index()];
            dt.laeuft.store(laeuft, Relaxed);
            dt.loop_von.store(0, Relaxed);
            dt.loop_bis.store(24_000, Relaxed);
            dt.loop_an.store(schleife, Relaxed);
        };
        let im_takt = r#"{"type":"setLoop","id":1,"deck":"a","vonS":0,"bisS":0.5,"imTakt":true}"#;
        let frei = r#"{"type":"setLoop","id":1,"deck":"a","vonS":0,"bisS":0.5}"#;
        for (roh, laeuft, schlaege) in [
            (im_takt, true, true),
            (im_takt, false, true),
            (frei, true, false),
        ] {
            melde(laeuft, false);
            assert!(matches!(antwort(&s, roh), Event::Ok { .. }), "{roh}");
            let befehl = naechster_audiobefehl(&mut ring).expect("Schleife im Ring");
            if laeuft && schlaege {
                assert!(matches!(befehl, AudioBefehl::DeckBeatloop(d, 0, 24_000) if d == deck));
            } else {
                assert!(matches!(befehl, AudioBefehl::DeckLoop(d, 0, 24_000) if d == deck));
            }
            assert_eq!(s.loop_basis(deck).map(|b| b.beats), schlaege.then_some(1.0));
        }
        // Halbieren bei 0,42 s: mit Basis bleibt der Anfang bei 0, die freie Schleife rastet neu bei 0,5 s.
        for (roh, von) in [(im_takt, 0), (frei, 24_000)] {
            melde(true, false);
            assert!(matches!(antwort(&s, roh), Event::Ok { .. }), "{roh}");
            melde(true, true);
            ring_anwenden(&mut ring, &mut mixer);
            let ereignis = antwort(
                &s,
                r#"{"type":"setBeatloop","id":2,"deck":"a","beats":0.5}"#,
            );
            assert!(matches!(ereignis, Event::Ok { .. }), "{ereignis:?}");
            assert_eq!(
                ring_anwenden(&mut ring, &mut mixer),
                vec![(deck, von, von + 12_000)],
                "{roh}"
            );
        }
    }

    /// Ohne angenommenen Load gilt der Bericht des Callbacks (Wege und Proben, die nur die Telemetrie setzen):
    /// Die Schleife folgt der Position, die er meldet — hier 1,5 s bei 120 bpm.
    #[test]
    fn lade_beatloop_ohne_angenommenen_load_gilt_der_callback_bericht_wie_bisher() {
        use std::sync::atomic::Ordering::Relaxed;
        let (s, mut ring) = zustand_mit_ring(8);
        let deck = DeckId::A;
        s.setze_beatgrid(deck, Some((0.0, 0.5)));
        {
            let griff = s.audio();
            let dt = &griff.as_ref().expect("Audiogriff").telemetrie().decks[deck.index()];
            dt.hat_track.store(true, Relaxed);
            dt.rate.store(48_000, Relaxed);
            dt.frames.store(96_000, Relaxed);
            dt.position.store(72_000, Relaxed);
        }
        assert!(s.track_info(deck).is_none(), "kein angenommener Load");
        let ereignis = antwort(
            &s,
            r#"{"type":"setBeatloop","id":47404,"deck":"a","beats":0.5}"#,
        );
        assert!(matches!(ereignis, Event::Ok { id: 47404 }), "{ereignis:?}");
        let mut mixer = crate::audio::Mixer::neu(48_000.0);
        assert_eq!(
            ring_anwenden(&mut ring, &mut mixer),
            vec![(deck, 72_000, 84_000)]
        );
    }

    /// Die Ladegeneration im Bericht stammt aus dem Griff des Steuerpfads, den `lade_track` mit dem `track_info`
    /// setzt — in `lade_track` liegen die zwei Setzer ein paar Zeilen auseinander. Trägt `track_info` eine andere
    /// Generation als der Griff, den der Bericht nennt, sagt der Befehl ab, auch wenn Rate und Länge schon stimmen.
    #[tokio::test]
    async fn lade_beatloop_sagt_ab_wenn_die_ladegeneration_des_berichts_abweicht() {
        let (s, mut ring, _ordner) = deck_direkt_nach_trackloaded("ws-beatloop-generation").await;
        let deck = DeckId::A;
        let mut mixer = crate::audio::Mixer::neu(48_000.0);
        ring_anwenden(&mut ring, &mut mixer);
        callback_meldet(&s, &mixer, deck, 0);
        let mut info = s.track_info(deck).expect("angenommene Quelle");
        info.generation += 1;
        s.setze_track_info(deck, Some(info));
        let ereignis = antwort(
            &s,
            r#"{"type":"setBeatloop","id":47405,"deck":"a","beats":4}"#,
        );
        let schleifen = ring_anwenden(&mut ring, &mut mixer);
        erwarte_verworfen(&ereignis, 47405, &schleifen);
        assert!(schleifen.is_empty(), "{schleifen:?}");
    }

    /// Der Vergleich selbst, Fall für Fall an einem echten Bericht: Rate, Länge (schon ein Frame zählt) und
    /// Ladegeneration einzeln verfehlt; ohne Generation im Bericht (keine Streamquelle) entscheiden Rate und Länge;
    /// ohne angenommenen Load gilt der Bericht, wie er ist. Der Kontrollfall steht zuerst — ein Vergleich, der nie
    /// „gleich“ sagt, bewiese mit seinen Absagen nichts.
    #[tokio::test]
    async fn lade_beatloop_vergleich_findet_jede_abweichung_und_laesst_das_uebrige_durch() {
        let (s, _ring, _ordner) = deck_direkt_nach_trackloaded("ws-beatloop-vergleich").await;
        let deck = DeckId::A;
        let info = s.track_info(deck).expect("angenommene Quelle");
        let rate = f64::from(info.abtastrate);
        let gleich = {
            let mut d = s.status().expect("Audiogriff").decks[0].clone();
            d.track_rate = info.abtastrate;
            d.dauer_s = info.frames as f64 / rate;
            d
        };
        let erwartet = Ok(Some((deck, info.generation, info.abtastrate)));
        assert_eq!(
            bericht_zum_angenommenen_load(&s, deck, &gleich),
            erwartet,
            "Kontrollfall: derselbe Track im Bericht"
        );
        let mit = |aendern: &dyn Fn(&mut crate::server::protocol::DeckStatus)| {
            let mut d = gleich.clone();
            aendern(&mut d);
            bericht_zum_angenommenen_load(&s, deck, &d)
        };
        assert!(mit(&|d| d.track_rate = 44_100).is_err(), "andere Rate");
        assert!(mit(&|d| d.track_rate = 0).is_err(), "noch kein Deck");
        assert!(
            mit(&|d| d.dauer_s = (info.frames + 1) as f64 / rate).is_err(),
            "ein Frame länger"
        );
        assert!(
            mit(&|d| d.dauer_s = (info.frames - 1) as f64 / rate).is_err(),
            "ein Frame kürzer"
        );
        assert!(mit(&|d| d.dauer_s = 0.0).is_err(), "Länge null");
        assert!(
            mit(&|d| d.stream.lade_generation = Some(info.generation + 1)).is_err(),
            "andere Ladegeneration"
        );
        assert_eq!(
            mit(&|d| d.stream.lade_generation = None),
            erwartet,
            "ohne Streamquelle entscheiden Rate und Länge"
        );
        assert_eq!(
            bericht_zum_angenommenen_load(&s, DeckId::B, &gleich),
            Ok(None),
            "Deck B hat keinen angenommenen Load: der Bericht gilt, wie er ist"
        );
    }

    /// Und derselbe Weg mit einer echten Datei: Eine heile WAV traegt weder
    /// Delay noch Padding noch einen Hinweis — das Deck bekommt drei ehrliche
    /// Leerwerte statt erfundener.
    #[tokio::test]
    async fn eine_heile_wav_bekommt_keinen_erfundenen_dekodierhinweis() {
        let ordner = crate::testordner::Testordner::neu("ws-dekodierhinweis");
        let pfad = ordner.join("heil.wav");
        schreibe_test_wav(&pfad, 22_050, 440.0);

        let (s, _lesegriff) = zustand_mit_ring(64);
        s.erlaube_wurzel(ordner.to_path_buf());
        let deck = DeckId::A;
        let generation = s.neue_deck_generation(deck);
        let geladen =
            lade_track(&s, 1, deck, pfad.to_string_lossy().into_owned(), generation).await;
        match geladen {
            Event::TrackLoaded { track, .. } => {
                assert_eq!(track.enc_delay, 0);
                assert_eq!(track.enc_padding, 0);
                assert_eq!(
                    track.dekodier_hinweis, None,
                    "eine heile Quelle bekommt keinen Hinweis angedichtet"
                );
            }
            anderes => panic!("erwartet TrackLoaded, bekam {anderes:?}"),
        }
    }

    /// Ein Track, der laenger ist als das Analysefenster, sagt es.
    ///
    /// Der Test misst beide Enden in einem Lauf. Eine halbe Sekunde passt ganz ins
    /// Fenster: Dann gibt es nichts zu melden, und das Feld fehlt im JSON ganz.
    #[tokio::test]
    async fn ein_langer_track_nennt_sein_analysefenster() {
        let ordner = crate::testordner::Testordner::neu("ws-analysefenster");
        let kurz = ordner.join("kurz.wav");
        let lang = ordner.join("lang.wav");
        schreibe_test_wav(&kurz, 22_050, 440.0);
        // 91 Sekunden bei 8 kHz - eine Sekunde mehr als das Fenster.
        schreibe_test_wav_mit_rate(&lang, 91 * 8_000, 220.0, 8_000);

        let (s, _lesegriff) = zustand_mit_ring(64);
        s.erlaube_wurzel(ordner.to_path_buf());

        let deck = DeckId::A;
        let generation = s.neue_deck_generation(deck);
        let Event::TrackLoaded { track, .. } =
            lade_track(&s, 1, deck, kurz.to_string_lossy().into_owned(), generation).await
        else {
            panic!("die kurze Quelle wurde nicht geladen");
        };
        assert_eq!(
            track.analyse_fenster_s, None,
            "eine halbe Sekunde passt ganz ins Analysefenster - dann gibt es nichts zu melden"
        );
        let json = serde_json::to_string(&Event::TrackLoaded {
            id: 1,
            deck,
            track: track.clone(),
        })
        .unwrap();
        assert!(
            !json.contains("analyseFensterS"),
            "additiv heisst: im Normalfall gar nicht da: {json}"
        );

        let generation = s.neue_deck_generation(deck);
        let Event::TrackLoaded { track, .. } =
            lade_track(&s, 2, deck, lang.to_string_lossy().into_owned(), generation).await
        else {
            panic!("die lange Quelle wurde nicht geladen");
        };
        assert_eq!(
            track.analyse_fenster_s,
            Some(90),
            "91 Sekunden passen nicht ins 90-Sekunden-Fenster"
        );
        let json = serde_json::to_string(&Event::TrackLoaded { id: 2, deck, track }).unwrap();
        assert!(
            json.contains(r#""analyseFensterS":90"#),
            "die Zahl geht an die Oberflaeche: {json}"
        );
    }

    /// Der Deckzustand gilt erst, wenn `DeckLade` im Ring liegt.
    ///
    /// Der Test lädt deshalb zwei verschiedene Dateien: Die zweite
    /// muss den Spiegel der ersten unberührt lassen.
    #[tokio::test]
    async fn ein_verworfenes_decklade_laesst_den_deckzustand_stehen() {
        let ordner = crate::testordner::Testordner::neu("ws-decklade");
        let erste = ordner.join("erste.wav");
        let zweite = ordner.join("zweite.wav");
        schreibe_test_wav(&erste, 22_050, 440.0);
        schreibe_test_wav(&zweite, 44_100, 880.0);

        let (s, _lesegriff) = zustand_mit_ring(64);
        s.erlaube_wurzel(ordner.to_path_buf());
        let deck = DeckId::A;

        // --- Kontrolle: freier Ring, der Track kommt an --- Die Generation zieht sonst
        // die Befehlsschleife; hier zieht sie der Test - genauso vor dem Aufruf.
        s.starte_korrektur(deck, 1.07, 5.0);
        let g1 = s.neue_deck_generation(deck);
        let gut = lade_track(&s, 1, deck, erste.to_string_lossy().into_owned(), g1).await;
        assert!(
            matches!(gut, Event::TrackLoaded { .. }),
            "mit freiem Ring muss der Track ankommen, bekam {gut:?}"
        );
        assert_eq!(
            s.sync_grundpitch(deck),
            None,
            "der erfolgreiche Trackersatz beendet die alte Phasenkorrektur"
        );
        let pfad_vorher = s.deck_pfad(deck).expect("der Pfad steht im Spiegel");
        let welle_vorher = s.wellenform(deck).expect("die Welle steht im Spiegel");
        // Eine Marke, die ein neuer Track wegraeumen wuerde.
        s.setze_hotcue(deck, 0, Some(1.25));

        // --- und jetzt mit vollem Ring ---
        s.starte_korrektur(deck, 1.11, 5.0);
        let n = s.audio().as_ref().expect("Audiogriff").ring_vollschreiben();
        assert!(n > 0, "der Ring muss vorher Platz gehabt haben");

        let g2 = s.neue_deck_generation(deck);
        let schlecht = lade_track(&s, 2, deck, zweite.to_string_lossy().into_owned(), g2).await;
        match schlecht {
            Event::Error { code, .. } => assert!(
                matches!(code, ErrorCode::Ueberlastet),
                "erwartet ueberlastet, bekam {code:?}"
            ),
            anderes => panic!("erwartet Error, bekam {anderes:?}"),
        }
        assert_eq!(
            s.deck_pfad(deck).as_deref(),
            Some(pfad_vorher.as_str()),
            "der gemeldete Pfad gehoert dem Track, der klingt"
        );
        assert_eq!(
            s.wellenform(deck).as_deref(),
            Some(&welle_vorher[..]),
            "die Welle gehoert dem Track, der klingt"
        );
        assert_eq!(
            s.hotcue(deck, 0),
            Some(1.25),
            "ein verworfener Ladebefehl raeumt keine Marke weg"
        );
        assert_eq!(
            s.sync_grundpitch(deck),
            Some(1.11),
            "ein verworfener Trackersatz behaelt die laufende Korrektur"
        );
    }

    /// Ein Entladen waehrend des Ladens gewinnt.
    ///
    /// Der Ablauf: `loadTrack` mit `id 100` starten, unmittelbar `unloadTrack` mit `id
    /// 101` senden. Der spaetere Decodeabschluss darf nicht gegen die neuere Absicht
    /// gewinnen.
    #[tokio::test]
    async fn ein_entladen_waehrend_des_ladens_gewinnt() {
        let ordner = crate::testordner::Testordner::neu("ws-entladen");
        let datei = ordner.join("lang.wav");
        schreibe_test_wav(&datei, 22_050, 440.0);

        let (s, _lesegriff) = zustand_mit_ring(64);
        s.erlaube_wurzel(ordner.to_path_buf());
        let deck = DeckId::A;
        let pfad = datei.to_string_lossy().into_owned();

        // --- Kontrolle: niemand kommt dazwischen ---
        let g0 = s.neue_deck_generation(deck);
        let ohne = lade_track(&s, 99, deck, pfad.clone(), g0).await;
        assert!(
            matches!(ohne, Event::TrackLoaded { .. }),
            "ohne Entladen dazwischen muss der Track ankommen, bekam {ohne:?}"
        );
        assert!(s.deck_pfad(deck).is_some(), "und im Spiegel stehen");

        // --- und jetzt der Ablauf ---
        // 1. `loadTrack 100` betritt die Befehlsschleife: Generation gezogen.
        let g100 = s.neue_deck_generation(deck);
        // 2. `unloadTrack 101` kommt hinterher und wird sofort bearbeitet -
        //    die Schleife laeuft weiter, waehrend der Decoder noch arbeitet.
        s.vergiss_track(deck);
        assert!(s.deck_pfad(deck).is_none(), "das Deck ist jetzt leer");
        // 3. Erst jetzt wird der Ladevorgang fertig.
        let spaet = lade_track(&s, 100, deck, pfad, g100).await;

        match spaet {
            Event::Error { id, code, .. } => {
                assert_eq!(id, Some(100), "die Absage gehoert zum Ladebefehl");
                assert!(
                    matches!(code, ErrorCode::Verworfen),
                    "erwartet verworfen, bekam {code:?}"
                );
            }
            anderes => panic!("erwartet Error, bekam {anderes:?}"),
        }
        assert!(
            s.deck_pfad(deck).is_none(),
            "das Deck muss leer bleiben - der Mensch hat es entladen"
        );
        assert!(
            !s.track_infos().iter().any(|(d, _)| *d == deck),
            "und es darf keine Trackinfo melden, die niemand mehr will"
        );
        assert!(
            s.wellenform(deck).is_none(),
            "und keine Welle eines Tracks, der nicht klingt"
        );
    }

    /// Zwei `loadTrack` auf dasselbe Deck, der erste dauert laenger. Ohne Generation
    /// gewaenne der, der zuletzt fertig wird. Und ein neuerer, gescheiterter
    /// Ladevorgang zaehlt genauso.
    #[tokio::test]
    async fn der_aeltere_ladevorgang_verliert_auch_gegen_einen_gescheiterten() {
        let ordner = crate::testordner::Testordner::neu("ws-zwei");
        let erste = ordner.join("erste.wav");
        let zweite = ordner.join("zweite.wav");
        schreibe_test_wav(&erste, 22_050, 440.0);
        schreibe_test_wav(&zweite, 44_100, 880.0);

        let (s, _lesegriff) = zustand_mit_ring(64);
        s.erlaube_wurzel(ordner.to_path_buf());
        let deck = DeckId::A;

        // Zwei Befehle, in dieser Reihenfolge angemeldet.
        let g1 = s.neue_deck_generation(deck);
        let g2 = s.neue_deck_generation(deck);

        // Der zweite wird zuerst fertig - er ist der neueste, er gilt.
        let neu = lade_track(&s, 2, deck, zweite.to_string_lossy().into_owned(), g2).await;
        assert!(
            matches!(neu, Event::TrackLoaded { .. }),
            "der neueste Ladevorgang muss ankommen, bekam {neu:?}"
        );
        let steht = s.deck_pfad(deck).expect("er steht im Spiegel");

        // Und jetzt trudelt der erste ein.
        let alt = lade_track(&s, 1, deck, erste.to_string_lossy().into_owned(), g1).await;
        match alt {
            Event::Error { code, .. } => assert!(
                matches!(code, ErrorCode::Verworfen),
                "erwartet verworfen, bekam {code:?}"
            ),
            anderes => panic!("erwartet Error, bekam {anderes:?}"),
        }
        assert_eq!(
            s.deck_pfad(deck).as_deref(),
            Some(steht.as_str()),
            "auf dem Deck liegt weiter der Track, den zuletzt jemand wollte"
        );

        // --- Und derselbe Ablauf mit einem gescheiterten neueren Befehl ---
        let g3 = s.neue_deck_generation(deck);
        let g4 = s.neue_deck_generation(deck);
        let kaputt = lade_track(
            &s,
            4,
            deck,
            ordner
                .join("gibt-es-nicht.wav")
                .to_string_lossy()
                .into_owned(),
            g4,
        )
        .await;
        assert!(
            matches!(kaputt, Event::Error { .. }),
            "eine fehlende Datei muss scheitern, bekam {kaputt:?}"
        );
        let alt2 = lade_track(&s, 3, deck, erste.to_string_lossy().into_owned(), g3).await;
        match alt2 {
            Event::Error { code, .. } => assert!(
                matches!(code, ErrorCode::Verworfen),
                "auch hinter einem gescheiterten neueren Befehl: verworfen, bekam {code:?}"
            ),
            anderes => panic!("erwartet Error, bekam {anderes:?}"),
        }
        assert_eq!(
            s.deck_pfad(deck).as_deref(),
            Some(steht.as_str()),
            "ein gescheiterter Ladeversuch aendert das Deck nicht - und laesst \
             den alten trotzdem nicht mehr durch"
        );
    }

    /// Ein verworfenes `setKanaele` verstellt nichts.
    #[test]
    fn ein_verworfenes_setkanaele_laesst_kanalzahl_und_zuweisung_stehen() {
        let (s, _lesegriff) = zustand_mit_ring(64);

        // Kontrolle: mit freiem Ring geht es durch.
        match antwort(&s, r#"{"type":"setKanaele","id":1,"anzahl":8}"#) {
            Event::Ok { .. } => {}
            anderes => panic!("erwartet Ok, bekam {anderes:?}"),
        }
        assert_eq!(s.aktive_kanaele(), 8, "mit freiem Ring gilt die neue Zahl");

        // Zwei Dinge, die ein durchgekommenes `setKanaele` wegraeumen
        // wuerde: der Track auf Kanal 6 und die Zuweisung auf denselben.
        //
        // Die Kanalzahl allein taugt hier nicht als Melder.
        let weg = crate::deck::DeckId::neu(5).expect("Kanal 6 gibt es");
        s.setze_deck_pfad(weg, Some("C:/musik/laeuft-noch.wav".to_string()));
        s.spiegle(|m| m.seq_ziel = Some(5));

        let n = s.audio().as_ref().expect("Audiogriff").ring_vollschreiben();
        assert!(n > 0, "der Ring muss vorher Platz gehabt haben");

        match antwort(&s, r#"{"type":"setKanaele","id":2,"anzahl":2}"#) {
            Event::Error { code, .. } => assert!(
                matches!(code, ErrorCode::Ueberlastet),
                "erwartet ueberlastet, bekam {code:?}"
            ),
            anderes => panic!("erwartet Error, bekam {anderes:?}"),
        }
        assert_eq!(s.aktive_kanaele(), 8, "die abgesagte Zahl gilt nicht");
        assert_eq!(
            s.deck_pfad(weg).as_deref(),
            Some("C:/musik/laeuft-noch.wav"),
            "ein Kanal, den niemand abgeschaltet hat, hat seinen Track noch"
        );
        assert_eq!(
            s.mischung().seq_ziel,
            Some(5),
            "und die Sequenzer-Zuweisung faellt nicht mit einer Zahl, die nicht gilt"
        );
    }

    /// Ein verworfener Befehl traegt nichts in den Zustand — die siebzehn Stellen
    /// neben der Mischung.
    ///
    /// Der Test faehrt sechs verschiedene Arten durch dieselbe Naht - Deckinhalt,
    /// Key-Lock, Loop-Basis, Musterplatz, Schrittnote und Klang. Sechs und nicht alle
    /// siebzehn: Sie gehen alle durch `Nachtrag::wende_an`, und was fuer sechs davon
    /// gilt, gilt fuer die Verzweigung.
    #[test]
    fn ein_verworfener_befehl_traegt_nichts_in_den_zustand() {
        let (s, _lesegriff) = zustand_mit_ring(64);
        let deck = DeckId::A;

        // --- Ausgangslage, ueber den freien Ring gesetzt ---
        s.setze_deck_pfad(deck, Some("C:/musik/laeuft.wav".to_string()));
        match antwort(&s, r#"{"type":"setKeylock","id":1,"deck":"a","an":true}"#) {
            Event::Ok { .. } => {}
            anderes => panic!("erwartet Ok, bekam {anderes:?}"),
        }
        match antwort(&s, r#"{"type":"seqSlot","id":2,"slot":3}"#) {
            Event::Ok { .. } => {}
            anderes => panic!("erwartet Ok, bekam {anderes:?}"),
        }
        match antwort(
            &s,
            r#"{"type":"seqStepNote","id":3,"stimme":"bass","schritt":0,"note":40}"#,
        ) {
            Event::Ok { .. } => {}
            anderes => panic!("erwartet Ok, bekam {anderes:?}"),
        }
        match antwort(
            &s,
            r#"{"type":"seqKlang","id":4,"stimme":"bass","klang":"kick"}"#,
        ) {
            Event::Ok { .. } => {}
            anderes => panic!("erwartet Ok, bekam {anderes:?}"),
        }
        s.setze_loop_basis(
            deck,
            Some(super::super::protocol::Loopbasis {
                bpm: 128.0,
                beats: 4.0,
                art: super::super::protocol::LoopbasisArt::Grid,
            }),
        );

        // Was jetzt steht, muss den vollen Ring ueberleben.
        assert!(s.keylock(deck), "Aufbau: Key-Lock ist an");
        assert_eq!(
            s.seq(Seqadresse::Global).seq_platz(),
            3,
            "Aufbau: Platz 3 wird bearbeitet"
        );
        // Der Index kommt aus dem Code, nicht aus einer Zahl. Stimme::Bass ist die
        // vierte Stimme (Kick, Snare, HiHat, Bass), nicht die erste.
        let bass = crate::audio::Stimme::Bass.index();
        assert_eq!(
            s.seq(Seqadresse::Global).seq_noten_alle()[bass][0],
            40,
            "Aufbau: Note 40 auf Schritt 0"
        );
        assert_eq!(
            s.seq(Seqadresse::Global).seq_klangstand().0[bass],
            crate::audio::Klangart::Kick,
            "Aufbau: Kick auf der Bass-Stimme"
        );
        assert!(
            s.loop_basis(deck).is_some(),
            "Aufbau: eine Beat-Basis steht"
        );
        let generation_vorher = s.deck_generation(deck);

        // --- und jetzt mit vollem Ring ---
        let n = s.audio().as_ref().expect("Audiogriff").ring_vollschreiben();
        assert!(n > 0, "der Ring muss vorher Platz gehabt haben");

        for (nr, roh) in [
            r#"{"type":"setKeylock","id":10,"deck":"a","an":false}"#,
            r#"{"type":"seqSlot","id":11,"slot":5}"#,
            r#"{"type":"seqStepNote","id":12,"stimme":"bass","schritt":0,"note":52}"#,
            r#"{"type":"seqKlang","id":13,"stimme":"bass","klang":"snare"}"#,
            r#"{"type":"clearLoop","id":14,"deck":"a"}"#,
            r#"{"type":"unloadTrack","id":15,"deck":"a"}"#,
        ]
        .iter()
        .enumerate()
        {
            match antwort(&s, roh) {
                Event::Error { code, .. } => assert!(
                    matches!(code, ErrorCode::Ueberlastet),
                    "Befehl {nr}: erwartet ueberlastet, bekam {code:?}"
                ),
                anderes => panic!("Befehl {nr}: erwartet Error, bekam {anderes:?}"),
            }
        }

        assert!(
            s.keylock(deck),
            "ein verworfenes setKeylock darf das Key-Lock nicht abschalten"
        );
        assert_eq!(
            s.seq(Seqadresse::Global).seq_platz(),
            3,
            "ein verworfenes seqPattern darf den Platz nicht umstellen - sonst \
             schriebe der naechste seqStep in ein Muster, das niemand gewaehlt hat"
        );
        assert_eq!(
            s.seq(Seqadresse::Global).seq_noten_alle()[bass][0],
            40,
            "ein verworfenes seqStepNote darf die Note nicht aendern"
        );
        assert_eq!(
            s.seq(Seqadresse::Global).seq_klangstand().0[bass],
            crate::audio::Klangart::Kick,
            "ein verworfenes seqKlang darf den Klang nicht tauschen"
        );
        assert!(
            s.loop_basis(deck).is_some(),
            "ein verworfenes clearLoop darf die Beat-Basis nicht wegraeumen"
        );
        assert_eq!(
            s.deck_pfad(deck).as_deref(),
            Some("C:/musik/laeuft.wav"),
            "ein verworfenes unloadTrack darf das Deck nicht leeren"
        );
        assert_eq!(
            s.deck_generation(deck),
            generation_vorher,
            "und es darf die Deck-Generation nicht hochzaehlen - \
             sonst wuerfe eine Absage einen laufenden Ladevorgang um"
        );
    }

    /// Die Kontrolle: Kommt der Befehl AN, wird sehr wohl eingetragen.
    ///
    /// Ohne sie bestuende der Test darueber auch dann, wenn gar nichts eingetragen
    /// wuerde — und die Oberflaeche saehe nach jedem Bericht wieder den alten Wert,
    /// waehrend der Sequenzer laengst den neuen spielt.
    #[test]
    fn ein_angekommener_befehl_wird_sehr_wohl_eingetragen() {
        let (s, _lesegriff) = zustand_mit_ring(256);
        let deck = DeckId::A;
        s.setze_deck_pfad(deck, Some("C:/musik/laeuft.wav".to_string()));
        let generation_vorher = s.deck_generation(deck);

        for roh in [
            r#"{"type":"setKeylock","id":1,"deck":"a","an":true}"#,
            r#"{"type":"seqSlot","id":2,"slot":5}"#,
            r#"{"type":"seqStepNote","id":3,"stimme":"bass","schritt":0,"note":52}"#,
            r#"{"type":"seqKlang","id":4,"stimme":"bass","klang":"snare"}"#,
            r#"{"type":"unloadTrack","id":5,"deck":"a"}"#,
        ] {
            match antwort(&s, roh) {
                Event::Ok { .. } => {}
                anderes => panic!("erwartet Ok fuer {roh}, bekam {anderes:?}"),
            }
        }

        assert!(s.keylock(deck), "das Key-Lock ist jetzt an");
        assert_eq!(
            s.seq(Seqadresse::Global).seq_platz(),
            5,
            "Platz 5 wird jetzt bearbeitet"
        );
        let bass = crate::audio::Stimme::Bass.index();
        assert_eq!(
            s.seq(Seqadresse::Global).seq_noten_alle()[bass][0],
            52,
            "die neue Note steht"
        );
        assert_eq!(
            s.seq(Seqadresse::Global).seq_klangstand().0[bass],
            crate::audio::Klangart::Snare,
            "der neue Klang steht"
        );
        assert!(s.deck_pfad(deck).is_none(), "und das Deck ist leer");
        assert!(
            s.deck_generation(deck) > generation_vorher,
            "ein angekommenes unloadTrack zaehlt die Deck-Generation hoch"
        );
    }

    /// Die andere Haelfte: Kommt `setKanaele` an, faellt die Zuweisung sehr wohl.
    ///
    /// Der Test darueber bestuende auch, wenn `Spiegel::Kanaele` die Zuweisung nie
    /// fallen liesse.
    #[test]
    fn ein_angekommenes_setkanaele_loest_die_zuweisung_seines_kanals() {
        let (s, _lesegriff) = zustand_mit_ring(256);
        match antwort(&s, r#"{"type":"setKanaele","id":1,"anzahl":8}"#) {
            Event::Ok { .. } => {}
            anderes => panic!("erwartet Ok, bekam {anderes:?}"),
        }
        s.spiegle(|m| m.seq_ziel = Some(5));
        match antwort(&s, r#"{"type":"setKanaele","id":2,"anzahl":4}"#) {
            Event::Ok { .. } => {}
            anderes => panic!("erwartet Ok, bekam {anderes:?}"),
        }
        assert_eq!(s.aktive_kanaele(), 4, "vier Kanaele");
        assert_eq!(
            s.mischung().seq_ziel,
            None,
            "Kanal 6 gibt es nicht mehr, also auch die Zuweisung nicht"
        );

        // Und ein Ziel, das weiterlaeuft, bleibt stehen.
        s.spiegle(|m| m.seq_ziel = Some(1));
        match antwort(&s, r#"{"type":"setKanaele","id":3,"anzahl":2}"#) {
            Event::Ok { .. } => {}
            anderes => panic!("erwartet Ok, bekam {anderes:?}"),
        }
        assert_eq!(
            s.mischung().seq_ziel,
            Some(1),
            "Kanal 2 laeuft weiter, die Zuweisung auch"
        );
    }

    /// Ein verworfener Schritt steht nicht im Muster.
    #[test]
    fn verworfene_seq_schritte_stehen_nicht_im_muster() {
        let (s, _lesegriff) = zustand_mit_ring(256);

        // Kontrolle: mit freiem Ring steht die Fuellung im Spiegel.
        for json in [
            r#"{"type":"seqFill","id":1,"stimme":"kick","jeder":4}"#,
            r#"{"type":"seqFill","id":2,"stimme":"snare","jeder":4,"versatz":1}"#,
            r#"{"type":"seqCopy","id":3,"von":"kick","nach":"hihat"}"#,
        ] {
            match antwort(&s, json) {
                Event::Ok { .. } => {}
                anderes => panic!("erwartet Ok bei {json}, bekam {anderes:?}"),
            }
        }
        let kick = s.seq(Seqadresse::Global).seq_muster()[0];
        let snare = s.seq(Seqadresse::Global).seq_muster()[1];
        assert!(kick[0] && !kick[1], "vier auf den Boden: 0 an, 1 aus");
        assert!(!snare[0] && snare[1], "um eins versetzt: 0 aus, 1 an");
        assert_eq!(
            s.seq(Seqadresse::Global).seq_muster()[2],
            kick,
            "mit freiem Ring wird kopiert"
        );

        let n = s.audio().as_ref().expect("Audiogriff").ring_vollschreiben();
        assert!(n > 0, "der Ring muss vorher Platz gehabt haben");

        for json in [
            r#"{"type":"seqFill","id":4,"stimme":"kick","jeder":4,"versatz":1}"#,
            r#"{"type":"seqCopy","id":5,"von":"kick","nach":"snare"}"#,
        ] {
            match antwort(&s, json) {
                Event::Error { code, .. } => assert!(
                    matches!(code, ErrorCode::Ueberlastet),
                    "erwartet ueberlastet bei {json}, bekam {code:?}"
                ),
                anderes => panic!("erwartet Error bei {json}, bekam {anderes:?}"),
            }
        }
        assert_eq!(
            s.seq(Seqadresse::Global).seq_muster()[0],
            kick,
            "die Fuellung kam nie an"
        );
        assert_eq!(
            s.seq(Seqadresse::Global).seq_muster()[1],
            snare,
            "die Kopie kam nie an"
        );
    }

    /// Ein verworfener Effektbefehl steht nicht im Bericht.
    #[test]
    fn verworfene_effektbefehle_stehen_nicht_im_bericht() {
        let (s, _lesegriff) = zustand_mit_ring(64);
        let deck = DeckId::A;

        // Kontrolle: mit freiem Ring stehen beide Slots im Bericht.
        for json in [
            r#"{"type":"setEffekt","id":1,"typ":"echo","send":0.5,"beats":1.0,"bpm":120.0,"laenge":2.0,"daempfung":0.3}"#,
            r#"{"type":"setKanalEffekt","id":2,"deck":"a","typ":"echo","umgangen":false,"anteil":0.4,"beats":1.0,"laenge":2.0,"daempfung":0.3}"#,
        ] {
            match antwort(&s, json) {
                Event::Ok { .. } => {}
                anderes => panic!("erwartet Ok bei {json}, bekam {anderes:?}"),
            }
        }
        assert_eq!(s.effekt().send, 0.5, "der Master-Slot steht im Bericht");
        assert_eq!(
            s.kanal_effekt(deck).anteil,
            0.4,
            "der Kanal-Slot steht im Bericht"
        );

        let n = s.audio().as_ref().expect("Audiogriff").ring_vollschreiben();
        assert!(n > 0, "der Ring muss vorher Platz gehabt haben");

        for json in [
            r#"{"type":"setEffekt","id":3,"typ":"echo","send":0.9,"beats":1.0,"bpm":120.0,"laenge":2.0,"daempfung":0.3}"#,
            r#"{"type":"setKanalEffekt","id":4,"deck":"a","typ":"echo","umgangen":false,"anteil":0.9,"beats":1.0,"laenge":2.0,"daempfung":0.3}"#,
        ] {
            match antwort(&s, json) {
                Event::Error { code, .. } => assert!(
                    matches!(code, ErrorCode::Ueberlastet),
                    "erwartet ueberlastet bei {json}, bekam {code:?}"
                ),
                anderes => panic!("erwartet Error bei {json}, bekam {anderes:?}"),
            }
        }
        assert_eq!(s.effekt().send, 0.5, "der Master-Slot behaelt, was klingt");
        assert_eq!(
            s.kanal_effekt(deck).anteil,
            0.4,
            "der Kanal-Slot behaelt, was klingt"
        );
    }

    /// Ein Sequenzer-Ziel jenseits der aktiven Kanäle wird abgesagt.
    ///
    /// Dasselbe Muster wie bei der Kanalzahl darunter und aus demselben
    /// Grund: Ein still auf Kanal 1 zurechtgebogenes „Kanal 3“ liesse die
    /// Oberfläche eine Zuweisung zeigen, die die Engine gar nicht hat.
    ///
    /// Die Kontrolle steht im selben Test.
    #[test]
    fn seq_ziel_ausserhalb_wird_abgewiesen() {
        let s = zustand();
        assert_eq!(
            s.aktive_kanaele(),
            crate::deck::VORGABE_KANAELE,
            "die Vorgabe sind zwei Kanäle — „c“ gibt es also nicht"
        );

        match antwort(&s, r#"{"type":"seqZiel","id":1,"deck":"c"}"#) {
            Event::Error { code, .. } => assert!(
                matches!(code, ErrorCode::BadRequest),
                "erwartet BadRequest, bekam {code:?}"
            ),
            anderes => panic!("erwartet Error, bekam {anderes:?}"),
        }
        assert_eq!(
            s.mischung().seq_ziel,
            None,
            "eine abgesagte Zuweisung darf den Spiegel nicht verstellt haben"
        );

        // Kontrolle: Kanal „b“ gibt es. Er scheitert an der fehlenden
        // Ausgabe, nicht am Bereich.
        match antwort(&s, r#"{"type":"seqZiel","id":2,"deck":"b"}"#) {
            Event::Error { code, .. } => assert!(
                matches!(code, ErrorCode::KeinAudio),
                "ein gültiger Kanal darf nicht am Bereich scheitern, bekam {code:?}"
            ),
            anderes => panic!("erwartet Error, bekam {anderes:?}"),
        }
    }

    /// Eine Kanalzahl ausserhalb der Grenzen wird abgesagt, nicht geklemmt.
    ///
    /// Stilles Zurechtbiegen waere fuer die Bedienung verwirrend: Der Regler
    /// behielte scheinbar seinen Wert, und die Engine taete etwas anderes.
    #[test]
    fn eine_unmoegliche_kanalzahl_wird_abgesagt() {
        let s = zustand();
        for json in [
            r#"{"type":"setKanaele","id":1,"anzahl":0}"#,
            r#"{"type":"setKanaele","id":2,"anzahl":17}"#,
            r#"{"type":"setKanaele","id":3,"anzahl":255}"#,
        ] {
            match antwort(&s, json) {
                Event::Error { code, .. } => assert!(
                    matches!(code, ErrorCode::BadRequest),
                    "erwartet BadRequest bei {json}"
                ),
                anderes => panic!("erwartet Error bei {json}, bekam {anderes:?}"),
            }
        }
        assert_eq!(
            s.aktive_kanaele(),
            crate::deck::VORGABE_KANAELE,
            "eine abgesagte Zahl darf nichts verstellt haben"
        );
    }

    /// Ein Stimmenpegel ausserhalb von -60..+6 dB wird abgesagt, nicht geklemmt.
    ///
    /// Dasselbe Muster wie `eine_unmoegliche_kanalzahl_wird_abgesagt` und aus demselben
    /// Grund: Stilles Zurechtbiegen liesse den Fader auf einem Wert stehen, den die
    /// Engine gar nicht hat.
    ///
    /// Die Unterscheidung traegt der Fehlercode, und das ist hier keine Feinheit:
    /// `zustand()` hat kein Audio, also endet jeder durchgelassene Befehl in
    /// `KeinAudio`.
    #[test]
    fn ein_unmoeglicher_stimmenpegel_wird_abgesagt() {
        let s = zustand();

        // Die Kontrolle zuerst: Beide Anschlaege sind gueltig und muessen
        // durch die Pruefung kommen - erkennbar daran, dass sie erst am
        // fehlenden Audio scheitern.
        for json in [
            r#"{"type":"seqStimmeGain","id":1,"stimme":"kick","gainDb":-60.0}"#,
            r#"{"type":"seqStimmeGain","id":2,"stimme":"bass","gainDb":6.0}"#,
        ] {
            match antwort(&s, json) {
                Event::Error { code, .. } => assert!(
                    matches!(code, ErrorCode::KeinAudio),
                    "die Anschlaege selbst sind gueltig, erwartet KeinAudio bei {json}"
                ),
                anderes => panic!("erwartet KeinAudio bei {json}, bekam {anderes:?}"),
            }
        }

        for json in [
            r#"{"type":"seqStimmeGain","id":3,"stimme":"kick","gainDb":-60.5}"#,
            r#"{"type":"seqStimmeGain","id":4,"stimme":"snare","gainDb":6.5}"#,
            r#"{"type":"seqStimmeGain","id":5,"stimme":"hihat","gainDb":1000.0}"#,
        ] {
            match antwort(&s, json) {
                Event::Error { code, .. } => assert!(
                    matches!(code, ErrorCode::BadRequest),
                    "erwartet BadRequest bei {json}"
                ),
                anderes => panic!("erwartet Error bei {json}, bekam {anderes:?}"),
            }
        }

        assert_eq!(
            s.mischung().seq_stimme_gain_db,
            [0.0; crate::audio::MAX_STIMMEN],
            "eine abgesagte Zahl darf den Spiegel nicht verstellt haben"
        );
    }

    /// `seqClipTonhoehe` wird geprueft, nicht geklemmt - und was angenommen ist, steht
    /// danach im Spiegel der Mischung.
    ///
    /// Die Unterscheidung traegt wie beim Stimmenpegel der Fehlercode:
    /// `zustand()` hat kein Audio, ein durchgelassener Befehl endet also in
    /// `KeinAudio`, ein abgewiesener in `BadRequest`.
    #[test]
    fn eine_unmoegliche_clip_tonhoehe_wird_abgesagt() {
        let s = zustand();

        // Die Kontrolle zuerst: Beide Anschlaege und ein gebrochener Wert
        // sind gueltig.
        for json in [
            r#"{"type":"seqClipTonhoehe","id":1,"stimme":"kick","halbtoene":-24.0}"#,
            r#"{"type":"seqClipTonhoehe","id":2,"stimme":"bass","halbtoene":24.0}"#,
            r#"{"type":"seqClipTonhoehe","id":3,"stimme":"snare","halbtoene":0.5}"#,
        ] {
            match antwort(&s, json) {
                Event::Error { code, .. } => assert!(
                    matches!(code, ErrorCode::KeinAudio),
                    "gueltige Tonhoehe, erwartet KeinAudio bei {json}"
                ),
                anderes => panic!("erwartet KeinAudio bei {json}, bekam {anderes:?}"),
            }
        }

        for json in [
            r#"{"type":"seqClipTonhoehe","id":4,"stimme":"kick","halbtoene":-24.5}"#,
            r#"{"type":"seqClipTonhoehe","id":5,"stimme":"snare","halbtoene":24.01}"#,
            r#"{"type":"seqClipTonhoehe","id":6,"stimme":"hihat","halbtoene":1000.0}"#,
        ] {
            match antwort(&s, json) {
                Event::Error { code, .. } => assert!(
                    matches!(code, ErrorCode::BadRequest),
                    "erwartet BadRequest bei {json}"
                ),
                anderes => panic!("erwartet Error bei {json}, bekam {anderes:?}"),
            }
        }
        assert_eq!(
            s.mischung().seq_clip_tonhoehe,
            [0.0; crate::audio::MAX_STIMMEN],
            "eine abgesagte Zahl darf den Spiegel nicht verstellt haben"
        );

        // Der Spiegel selbst: Der angenommene Befehl traegt seine Zahl an
        // den Platz seiner Stimme - und nur dorthin.
        let befehl: Command = serde_json::from_str(
            r#"{"type":"seqClipTonhoehe","id":7,"stimme":"bass","halbtoene":-3.5}"#,
        )
        .expect("der Befehl laesst sich lesen");
        let mut m = Mischung::default();
        Spiegel::aus(&befehl)
            .expect("seqClipTonhoehe aendert die Mischung")
            .wende_an(&mut m);
        let bass = crate::audio::Stimme::Bass.index();
        for (i, halbtoene) in m.seq_clip_tonhoehe.iter().enumerate() {
            assert_eq!(*halbtoene, if i == bass { -3.5 } else { 0.0 }, "Stimme {i}");
        }
        // Und am Draht heisst das Feld `seqClipTonhoehe`.
        let json = serde_json::to_value(m).expect("die Mischung laesst sich schreiben");
        assert_eq!(json["seqClipTonhoehe"][bass], -3.5);
    }

    /// Schlagworte gehen am Draht hin und kommen im Ereignis zurueck.
    ///
    /// Geprueft wird die Antwort, nicht der Zustand: Was die Oberflaeche
    /// nicht zu sehen bekommt, gibt es fuer sie nicht.
    #[test]
    fn schlagworte_gehen_hin_und_kommen_zurueck() {
        let s = zustand();

        // Ohne Track in der Bibliothek gibt es nichts zu beschlagworten -
        // und das muss eine Absage sein, keine stille Nichtstuerei.
        match antwort(
            &s,
            r#"{"type":"libTags","id":1,"pfad":"C:/gibtsnicht.wav","tags":["warmup"]}"#,
        ) {
            Event::Error { code, .. } => assert!(matches!(code, ErrorCode::BadRequest)),
            anderes => panic!("erwartet Error, bekam {anderes:?}"),
        }

        // Ein Schlagwort mit Steuerzeichen wird abgewiesen.
        match antwort(
            &s,
            "{\"type\":\"libTags\",\"id\":2,\"pfad\":\"C:/a.wav\",\"tags\":[\"a\\u0007b\"]}",
        ) {
            Event::Error { code, .. } => assert!(matches!(code, ErrorCode::BadRequest)),
            anderes => panic!("erwartet Error, bekam {anderes:?}"),
        }
    }

    /// Eine Smart-Kiste merkt sich die Frage und meldet sie zurueck.
    ///
    /// Kaeme nur der Name zurueck, koennte die Oberflaeche nicht erklaeren, warum ein
    /// Track drin ist.
    #[test]
    fn eine_smartkiste_merkt_sich_die_frage() {
        let s = zustand();

        match antwort(
            &s,
            r#"{"type":"libSmart","id":1,"name":"Warmup","abfrage":"bpm:>=120 tag:warmup"}"#,
        ) {
            Event::Bibliothek { smartkisten, .. } => {
                assert_eq!(smartkisten.len(), 1);
                assert_eq!(smartkisten[0].name, "Warmup");
                assert_eq!(
                    smartkisten[0].abfrage, "bpm:>=120 tag:warmup",
                    "die Abfrage muss mitkommen, sonst ist die Kiste eine Blackbox"
                );
            }
            anderes => panic!("erwartet Bibliothek, bekam {anderes:?}"),
        }

        // Eine leere Abfrage loescht sie wieder.
        match antwort(
            &s,
            r#"{"type":"libSmart","id":2,"name":"Warmup","abfrage":""}"#,
        ) {
            Event::Bibliothek { smartkisten, .. } => assert!(smartkisten.is_empty()),
            anderes => panic!("erwartet Bibliothek, bekam {anderes:?}"),
        }

        // Ein leerer Name ist keine Kiste.
        match antwort(
            &s,
            r#"{"type":"libSmart","id":3,"name":"  ","abfrage":"tag:x"}"#,
        ) {
            Event::Error { code, .. } => assert!(matches!(code, ErrorCode::BadRequest)),
            anderes => panic!("erwartet Error, bekam {anderes:?}"),
        }
    }

    /// Die Trefferliste traegt die Schlagworte mit, und `alleTags` sagt, was
    /// es ueberhaupt gibt.
    #[test]
    fn die_liste_traegt_schlagworte_und_nennt_alle() {
        let s = zustand();
        match antwort(&s, r#"{"type":"libList","id":1}"#) {
            Event::Bibliothek {
                alle_tags,
                smartkisten,
                ..
            } => {
                // Leere Bibliothek: beide Listen leer, aber vorhanden. Ein
                // fehlendes Feld waere fuer die Oberflaeche ein Sonderfall
                // mehr.
                assert!(alle_tags.is_empty());
                assert!(smartkisten.is_empty());
            }
            anderes => panic!("erwartet Bibliothek, bekam {anderes:?}"),
        }
    }

    #[test]
    fn bibliotheksseiten_sortieren_vor_offset_und_lassen_die_pultordnung_stehen() {
        let s = zustand();
        s.mit_bibliothek(|b| {
            for (name, bpm) in [("a", 150.0), ("b", 120.0), ("c", 130.0)] {
                b.eintraege.push(crate::bibliothek::Eintrag {
                    pfad: name.into(),
                    name: name.into(),
                    bpm: Some(bpm),
                    ..Default::default()
                });
            }
        });
        s.setze_bib_sortierung(crate::bibliothek::Sortierung::Bewertung, true);
        let Event::Bibliothek {
            eintraege,
            offset,
            limit,
            treffer,
            tag_staende,
            ..
        } = antwort(
            &s,
            r#"{"type":"libList","id":1,"sortierung":"bpm","nurLesen":true,"offset":1,"limit":1}"#,
        )
        else {
            panic!("Bibliotheksseite fehlt")
        };
        assert_eq!((offset, limit, treffer), (1, 1, 3));
        assert_eq!(eintraege.len(), 1);
        assert_eq!(eintraege[0].name, "c");
        assert!(tag_staende.contains_key("c"));
        assert_eq!(
            s.bib_sortierung(),
            (crate::bibliothek::Sortierung::Bewertung, true)
        );
        assert!(matches!(
            antwort(&s, r#"{"type":"libList","id":2,"limit":501}"#),
            Event::Error { .. }
        ));
        assert!(matches!(
            antwort(&s, r#"{"type":"libList","id":3,"offset":20001}"#),
            Event::Error { .. }
        ));
    }

    #[test]
    fn stapelsnapshot_nennt_gezaehlten_fortschritt_und_behaelt_abbruchgesamt() {
        let s = zustand();
        assert!(s.stapel_beginnen());
        let lauf = s.stapel_stand().lauf;
        assert_eq!(s.stapel_stand().gesamt, None);
        s.stapel_fortschritt(2, 7, Some("laeuft.wav".into()));
        s.stapel_abbrechen();
        s.stapel_beenden();
        let Event::Bibliothek { analyse, .. } =
            antwort(&s, r#"{"type":"libList","id":1,"nurLesen":true,"limit":1}"#)
        else {
            panic!("Snapshot fehlt")
        };
        assert_eq!(analyse.lauf, lauf);
        assert_eq!(analyse.fertig, 2);
        assert_eq!(analyse.gesamt, Some(7));
        assert!(!analyse.laeuft);
        assert!(analyse.abgebrochen);
        assert!(s.stapel_beginnen());
        let neu = s.stapel_stand();
        assert!(neu.lauf > lauf);
        assert_eq!(neu.fertig, 0);
        assert!(!neu.abgebrochen);
        let alt = format!(r#"{{"type":"libAnalyseStop","id":2,"lauf":{lauf}}}"#);
        assert!(matches!(
            antwort(&s, &alt),
            Event::Error {
                code: ErrorCode::Verworfen,
                ..
            }
        ));
        assert!(
            !s.stapel_soll_abbrechen(),
            "ein alter Job stoppt keinen Nachfolger"
        );
    }

    /// Ein Kanal laesst sich auf eine Crossfader-Seite legen.
    ///
    /// Ohne das betraefe der Crossfader nur Deck A und B.
    #[test]
    fn ein_kanal_laesst_sich_auf_eine_crossfader_seite_legen() {
        let s = zustand();

        let m = s.mischung();
        assert_eq!(m.xfade_seite[0], super::super::protocol::XfadeSeite::A);
        assert_eq!(m.xfade_seite[1], super::super::protocol::XfadeSeite::B);
        assert_eq!(m.xfade_seite[2], super::super::protocol::XfadeSeite::Durch);

        // Ohne Audio-Ausgabe wird abgesagt - und dann darf sich nichts
        // verstellt haben (derselbe Weg wie bei setKanaele).
        match antwort(
            &s,
            r#"{"type":"setXfadeSeite","id":1,"deck":"c","seite":"a"}"#,
        ) {
            Event::Error { code, .. } => assert!(matches!(code, ErrorCode::KeinAudio)),
            anderes => panic!("erwartet Error, bekam {anderes:?}"),
        }
        assert_eq!(
            s.mischung().xfade_seite[2],
            super::super::protocol::XfadeSeite::Durch,
            "eine abgesagte Zuweisung darf nichts verstellt haben"
        );
    }

    /// Eine unbekannte Seite wird abgewiesen, nicht stillschweigend gedeutet.
    #[test]
    fn eine_unbekannte_crossfader_seite_wird_abgewiesen() {
        let s = zustand();
        match antwort(
            &s,
            r#"{"type":"setXfadeSeite","id":1,"deck":"a","seite":"mitte"}"#,
        ) {
            Event::Error { code, .. } => assert!(matches!(code, ErrorCode::BadRequest)),
            anderes => panic!("erwartet Error, bekam {anderes:?}"),
        }
    }

    /// Die Pfadprüfung lässt nichts ausserhalb der Wurzeln durch — und
    /// verrät nicht, ob es die Datei gibt.
    #[test]
    fn pfadpruefung_laesst_nichts_von_ausserhalb_durch() {
        let s = zustand();

        // Direkt gegen `pfad_erlaubt`, nicht ueber `antwort`: `loadTrack` wird gesondert
        // verarbeitet (es laedt eine Datei und ist deshalb nicht Teil des synchronen
        // Befehlswegs).
        for pfad in [
            // Raw-Strings: Windows-Pfade in Rust-Quelltext ohne verdoppelte Backslashes.
            r"C:\Windows\System32\config\SAM.wav",
            r"\\fremder-rechner\freigabe\beute.wav",
            r"C:\Users\jemand-anders\Geheim\x.wav",
            // Der Ausbruch ueber `..` - der Grund fuer `canonicalize()`.
            r"daten\..\..\Windows\System32\x.wav",
        ] {
            let ergebnis = pfad_erlaubt(std::path::Path::new(pfad), &s);
            match ergebnis {
                Err(meldung) => assert_eq!(
                    meldung, "Datei nicht lesbar",
                    "die Meldung darf nicht verraten, WARUM abgelehnt wurde ({pfad})"
                ),
                Ok(p) => panic!("{pfad} haette abgelehnt werden muessen, kam durch als {p:?}"),
            }
        }
    }

    /// Kontrolle: Eine Datei innerhalb einer Wurzel wird nicht von der
    /// Pfadprüfung abgewiesen.
    ///
    /// Ohne sie wäre der Test darüber wertlos — er bestünde auch dann, wenn
    /// die Prüfung schlicht alles ablehnt.
    #[test]
    fn pfadpruefung_laesst_die_eigene_datei_durch() {
        let ordner = crate::testordner::Testordner::neu("pfadprobe");
        let datei = ordner.join("erlaubt.wav");
        std::fs::write(&datei, b"nicht wirklich wav").expect("Testdatei");

        // Der Ordner wird zur Wurzel erklärt - am Zustand, nicht in der Umgebung.
        let s = zustand();
        s.erlaube_wurzel(ordner.to_path_buf());
        let echt = pfad_erlaubt(&datei, &s);
        assert!(
            echt.is_ok(),
            "eine Datei in HADES_MUSIK muss durchkommen, bekam {echt:?}"
        );

        // Und der Gegenfall aus demselben Lauf: derselbe Ordner, aber ein
        // Ausbruch über `..` - das ist der Grund für `canonicalize()`.
        let ausbruch = ordner.join("..").join("..").join("Windows").join("x.wav");
        assert!(
            pfad_erlaubt(&ausbruch, &s).is_err(),
            "ein Ausbruch über .. muss scheitern"
        );

        let _ = std::fs::remove_file(&datei);
    }

    /// Ein fremder Server wird am Text erkannt, bevor Windows ihn anspricht. Die eigene Freigabe bleibt erreichbar.
    #[cfg(windows)]
    #[test]
    fn ein_fremder_netzpfad_wird_nie_angefasst() {
        let wurzeln = [
            PathBuf::from(r"\\?\C:\Musik"),
            PathBuf::from(r"\\?\UNC\Platte\Musik\Sommer"),
        ];
        for fremd in [
            r"\\boese.example\x\y.wav",
            "//boese.example/x/y.wav",
            r"\\?\UNC\boese.example\x\y.wav",
            r"\\platte\andere\y.wav",
            r"\\.\UNC\boese.example\x\y.wav",
            r"\\?\GLOBALROOT\Device\Mup\boese.example\x\y.wav",
        ] {
            assert!(fremdes_netzziel(Path::new(fremd), &wurzeln), "{fremd}");
            assert!(ist_netzpfad(Path::new(fremd)), "{fremd}");
        }
        for eigen in [
            r"C:\Musik\a.wav",
            r"\\?\C:\Musik\a.wav",
            "a.wav",
            r"\\PLATTE\musik\Sommer\a.wav",
            r"\\?\UNC\platte\MUSIK\a.wav",
            r"\\?\Volume{0b1}\a.wav",
        ] {
            assert!(!fremdes_netzziel(Path::new(eigen), &wurzeln), "{eigen}");
        }
        // Und der ganze Weg sagt denselben Satz wie bei jeder anderen verbotenen Datei, ohne auf das Netz zu warten.
        let beginn = std::time::Instant::now();
        assert_eq!(
            pfad_erlaubt_gegen(Path::new(r"\\boese.example\x\y.wav"), &wurzeln),
            Err("Datei nicht lesbar".to_string())
        );
        assert!(beginn.elapsed() < std::time::Duration::from_millis(200));
    }

    /// Eine Wurzel aus der Umgebung trägt auch ohne `USERPROFILE` — und
    /// draussen bleibt draussen.
    ///
    /// Warum über `pfad_erlaubt_mit_profil` und nicht über `pfad_erlaubt`.
    /// `USERPROFILE` umzubiegen geht nicht: prozessweit, und in Edition 2024 ist
    /// `set_var` `unsafe`.
    #[test]
    fn eine_wurzel_gilt_auch_ohne_benutzerprofil() {
        let ordner = crate::testordner::Testordner::neu("aufnahmewurzel");
        let datei = ordner.join("mein-set-mikro.wav");
        std::fs::write(&datei, b"nicht wirklich wav").expect("Testdatei");

        let s = zustand();
        s.erlaube_wurzel(ordner.to_path_buf());

        let drin = pfad_erlaubt_mit_profil(&datei, &s, None);
        assert!(
            drin.is_ok(),
            "eine Aufnahme unter ihrer eigenen Wurzel muss ohne USERPROFILE durchkommen, bekam {drin:?}"
        );

        // Kontrolle: Ohne Profil wird nicht etwa alles erlaubt. Eine Datei
        // ausserhalb jeder Wurzel bleibt draussen, und die Meldung verrät
        // weiter nicht, warum.
        let draussen = crate::testordner::Testordner::neu("nichtwurzel");
        let fremd = draussen.join("fremd.wav");
        std::fs::write(&fremd, b"nicht wirklich wav").expect("Testdatei");
        match pfad_erlaubt_mit_profil(&fremd, &s, None) {
            Err(meldung) => assert_eq!(meldung, "Datei nicht lesbar"),
            Ok(p) => panic!("eine Datei ausserhalb jeder Wurzel kam durch als {p:?}"),
        }

        let _ = std::fs::remove_file(&datei);
        let _ = std::fs::remove_file(&fremd);
        let _ = std::fs::remove_dir(&ordner);
        let _ = std::fs::remove_dir(&draussen);
    }

    /// Der Bounce liest nur, was `pfad_erlaubt` durchlässt — und prüft nur
    /// Clips, die klingen würden.
    ///
    /// Fall 2 und 3 sind die Kontrolle zur Regel (stumm wird nicht gelesen), Fall 5
    /// die Kontrolle zum Melder.
    #[test]
    fn bounce_prueft_die_clippfade_wie_das_laden() {
        let s = zustand();
        let ordner = crate::testordner::Testordner::neu("bouncepfad");
        let erlaubt = ordner.join("erlaubt.wav");
        std::fs::write(&erlaubt, b"nicht wirklich wav").expect("Testdatei");
        s.erlaube_wurzel(ordner.to_path_buf());

        let clip = |pfad: &str, spur: usize| crate::server::protocol::SchnittClip {
            stumm: false,
            pfad: pfad.to_string(),
            start_takt: 0.0,
            laenge_takte: 1.0,
            quelle_start_s: 0.0,
            gain: 1.0,
            spur,
            einblend_takte: 0.0,
            ausblend_takte: 0.0,
            einblend_kurve: None,
            ausblend_kurve: None,
            dehnung: 1.0,
            warp_marker: Vec::new(),
            warp_kontext: None,
            polaritaet: false,
            versatz_ms: 0.0,
            tonhoehe_halbtoene: None,
            tonhoehe_modus: None,
        };
        let spur = |stumm: bool, db: f32| crate::schnitt::Spur {
            stumm,
            solo: false,
            db,
            pan: 0.0,
            kette: Default::default(),
            eingefroren: false,
            pegelbahn: Default::default(),
        };
        let spuren = [spur(false, 0.0), spur(true, 0.0), spur(false, -60.0)];
        let verboten = r"C:\Windows\System32\config\SAM.wav";
        let erlaubt_s = erlaubt.to_str().expect("Pfad als Text");

        // 1. Verboten auf hörbarer Spur: abgewiesen, mit der einen Meldung.
        assert_eq!(
            schnitt_pfade_pruefen(&[clip(verboten, 0)], &spuren, &s),
            Err("Datei nicht lesbar".to_string()),
            "hoerbar + verboten muss scheitern"
        );
        // 2. Derselbe Pfad auf stummer Spur: nicht geprüft, weil nie geöffnet.
        let p = schnitt_pfade_pruefen(&[clip(verboten, 1)], &spuren, &s)
            .expect("eine stumme Spur wird nicht gelesen, also nicht geprueft");
        assert_eq!(p[0], PathBuf::from(verboten));
        // 3. Faderfuss (−60 dB) zählt wie stumm — die Regel aus `klingt`.
        assert!(schnitt_pfade_pruefen(&[clip(verboten, 2)], &spuren, &s).is_ok());
        // 4. Spur ausserhalb der Liste: keine Spurstufe, wird gerendert, also geprüft.
        assert!(schnitt_pfade_pruefen(&[clip(verboten, 7)], &spuren, &s).is_err());
        // 5. Kontrolle: die erlaubte Datei kommt durch — kanonisch.
        let ok = schnitt_pfade_pruefen(&[clip(erlaubt_s, 0)], &spuren, &s).expect("erlaubt");
        assert_eq!(ok[0], erlaubt.canonicalize().expect("kanonisch"));
        // 6. Ein Verbotener unter mehreren reisst den ganzen Auftrag: kein halber Bounce.
        assert!(
            schnitt_pfade_pruefen(&[clip(erlaubt_s, 0), clip(verboten, 0)], &spuren, &s).is_err()
        );

        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Der Aufnahmename lässt nichts durch, was Windows anders versteht,
    /// als es aussieht.
    #[test]
    fn aufnahmename_weist_geraete_und_streams_ab() {
        let s = zustand();
        for name in [
            // ADS: landet in einem Alternate Data Stream, unsichtbar im
            // Explorer und in keiner Grössenangabe enthalten.
            "set:versteckt",
            // Gerätenamen — File::create öffnet das Gerät.
            "CON",
            "nul.wav",
            "PRN",
            "com1.WAV",
            // Zeichen, die Windows im Dateinamen verbietet.
            "mit|strich",
            "frage?zeichen",
        ] {
            let json = format!(r#"{{"type":"recStart","id":1,"name":"{name}"}}"#);
            match antwort(&s, &json) {
                Event::Error { code, .. } => assert!(
                    matches!(code, ErrorCode::BadRequest),
                    "erwartet BadRequest bei {name}"
                ),
                anderes => panic!("{name} haette abgelehnt werden muessen, bekam {anderes:?}"),
            }
        }
    }

    /// Kontrolle: Ein gewöhnlicher Name kommt weiterhin durch.
    ///
    /// Ohne sie bestünde der Test darüber auch dann, wenn die Prüfung
    /// schlicht jeden Namen ablehnt.
    #[test]
    fn aufnahmename_laesst_gewoehnliche_namen_durch() {
        let s = zustand();
        for name in ["Set 2026-09-01", "mein_mix", "Abschluss.wav"] {
            let json = format!(r#"{{"type":"recStart","id":1,"name":"{name}"}}"#);
            // Ohne Audio-Ausgabe scheitert die Aufnahme an etwas anderem.
            if let Event::Error { message, .. } = antwort(&s, &json) {
                assert!(
                    !message.contains("Windows anders versteht"),
                    "{name} wurde von der Namenspruefung abgewiesen: {message}"
                );
            }
        }
    }

    #[test]
    fn werte_ausserhalb_des_bereichs_werden_abgelehnt() {
        let s = zustand();
        for json in [
            r#"{"type":"setFreq","id":1,"hz":19.0}"#,
            r#"{"type":"setFreq","id":2,"hz":20001.0}"#,
            r#"{"type":"setGain","id":3,"gainDb":0.5}"#,
            r#"{"type":"setGain","id":4,"gainDb":-61.0}"#,
            r#"{"type":"setDeckGain","id":5,"gainDb":6.0}"#,
            r#"{"type":"seek","id":6,"positionS":-1.0}"#,
        ] {
            match antwort(&s, json) {
                Event::Error { code, .. } => assert!(
                    matches!(code, ErrorCode::BadRequest),
                    "erwartet BadRequest bei {json}"
                ),
                anderes => panic!("erwartet Error bei {json}, bekam {anderes:?}"),
            }
        }
    }

    /// Tatsächlicher Beenden-Handler: Timeout darf kein Notify oder
    /// Exportende auslösen, ein späterer erfolgreicher Abschluss dagegen schon.
    #[tokio::test]
    async fn beenden_timeout_antwortet_fehler_ohne_shutdownsignal() {
        use crate::audio::AudioHandle;
        use crate::server::protocol::Aufnahmequelle;
        use std::sync::atomic::Ordering;
        use std::time::Duration;
        let (handle, _befehle) = AudioHandle::fuer_test(64);
        let (mut producer, consumer) = rtrb::RingBuffer::<f32>::new(64);
        *handle.aufnahme_puffer.lock().unwrap() = Some(consumer);
        let an = Arc::clone(&handle.aufnahme_an);
        let grenze = Arc::clone(&handle.aufnahme_grenze);
        let s = AppState::mit_audio("127.0.0.1:0", Some(handle), None, true).unwrap();
        let ordner = crate::testordner::Testordner::neu("beenden-timeout");
        let pfad = ordner.join("take.wav");
        s.starte_aufnahmen(&pfad, Aufnahmequelle::Master).unwrap();
        let wache = grenze.eintritt(&an).unwrap();
        let lauf = s.exporte().starte(ExportArt::Schnitt, 5, 11);
        match antwort(&s, r#"{"type":"beenden","id":7701}"#) {
            Event::Error {
                id,
                code: ErrorCode::BadRequest,
                message,
            } => {
                assert_eq!(id, Some(7701));
                assert!(message.contains("echten Abgriff"));
            }
            anderes => panic!("kein Beenden-Ok vor tatsächlichem Abschluss: {anderes:?}"),
        }
        assert!(!an.load(Ordering::SeqCst));
        assert_eq!(s.laufende_aufnahmen().len(), 1);
        assert!(
            !lauf.soll_abbrechen(),
            "fehlgeschlagenes Beenden ist kein Exportende"
        );
        assert!(
            tokio::time::timeout(Duration::from_millis(30), s.warte_auf_beenden())
                .await
                .is_err(),
            "Timeout darf keinen Shutdown auslösen"
        );
        // Letzter tatsächlicher Ringpush des schon angenommenen Abgriffs.
        producer
            .write_chunk_uninit(2)
            .unwrap()
            .fill_from_iter([0.25f32, -0.5]);
        drop(wache);
        match antwort(&s, r#"{"type":"beenden","id":7702}"#) {
            Event::Ok { id } => assert_eq!(id, 7702),
            anderes => panic!("erneutes Beenden nach Austritt: {anderes:?}"),
        }
        tokio::time::timeout(Duration::from_secs(2), s.warte_auf_beenden())
            .await
            .unwrap();
        assert!(lauf.soll_abbrechen());
        let wav = std::fs::read(pfad).unwrap();
        assert_eq!(wav.len(), 52);
        assert_eq!(&wav[44..48], &0.25f32.to_le_bytes());
        assert_eq!(&wav[48..52], &(-0.5f32).to_le_bytes());
        let neu = ordner.join("darf-nicht-entstehen.wav");
        let fehler = s
            .starte_aufnahmen(&neu, Aufnahmequelle::Master)
            .unwrap_err();
        assert!(
            fehler.contains("Engine wird beendet"),
            "auch das Fenster zwischen Writerjoin und Shutdown bleibt geschlossen"
        );
        assert!(!neu.exists());
    }

    /// Tatsächliche gemeinsame main-Schlussfuture hinter Fenster/Strg+C:
    /// sie bleibt bis zur Aufnahmegrenze offen und sichert den letzten Frame.
    #[tokio::test]
    async fn fensterende_wartet_auf_aufnahmeabschluss_und_sperrt_neustart() {
        use crate::audio::AudioHandle;
        use crate::server::protocol::Aufnahmequelle;
        use std::sync::atomic::Ordering;
        use std::time::Duration;
        let (handle, _befehle) = AudioHandle::fuer_test(64);
        let (mut producer, consumer) = rtrb::RingBuffer::<f32>::new(64);
        *handle.aufnahme_puffer.lock().unwrap() = Some(consumer);
        let an = Arc::clone(&handle.aufnahme_an);
        let grenze = Arc::clone(&handle.aufnahme_grenze);
        let s = AppState::mit_audio("127.0.0.1:0", Some(handle), None, true).unwrap();
        let ordner = crate::testordner::Testordner::neu("fensterende");
        let pfad = ordner.join("take.wav");
        s.starte_aufnahmen(&pfad, Aufnahmequelle::Master).unwrap();
        let wache = grenze.eintritt(&an).unwrap();
        let (melder, empfaenger) = tokio::sync::oneshot::channel();
        let schluss = tokio::spawn(crate::schlusssignal(Some(empfaenger), Arc::clone(&s)));
        melder.send(crate::Fensterende::Geschlossen).unwrap();
        tokio::time::timeout(Duration::from_secs(10), async {
            while an.load(Ordering::SeqCst) {
                assert!(
                    !schluss.is_finished(),
                    "alter Fensterpfad endet ohne Recordstop"
                );
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .unwrap();
        assert!(!schluss.is_finished());
        assert!(s.aufnahme_status().is_some());
        producer
            .write_chunk_uninit(2)
            .unwrap()
            .fill_from_iter([0.25f32, -0.5]);
        drop(wache);
        tokio::time::timeout(Duration::from_secs(10), schluss)
            .await
            .unwrap()
            .unwrap();
        assert!(s.aufnahme_status().is_none());
        let wav = std::fs::read(pfad).unwrap();
        assert_eq!(wav.len(), 52);
        assert_eq!(&wav[44..48], &0.25f32.to_le_bytes());
        assert_eq!(&wav[48..52], &(-0.5f32).to_le_bytes());
        let neu = ordner.join("darf-nicht-entstehen.wav");
        assert!(
            s.starte_aufnahmen(&neu, Aufnahmequelle::Master)
                .unwrap_err()
                .contains("Engine wird beendet")
        );
        assert!(!neu.exists());
    }

    #[tokio::test]
    async fn beenden_quittiert_und_loest_das_herunterfahren_aus() {
        use std::time::Duration;
        let s = zustand();

        // Ohne diese Hälfte bestünde der Test auch bei einem Auslöser, der immer feuert —
        // und die Engine ginge beim ersten beliebigen Befehl aus.
        let vorher = tokio::time::timeout(Duration::from_millis(200), s.warte_auf_beenden()).await;
        assert!(vorher.is_err(), "vor dem Befehl war schon Schluss angesagt");

        match antwort(&s, r#"{"type":"beenden","id":77}"#) {
            Event::Ok { id } => assert_eq!(id, 77, "die Quittung trägt die Nummer des Befehls"),
            anderes => panic!("erwartet Ok, bekam {anderes:?}"),
        }

        let nachher = tokio::time::timeout(Duration::from_secs(2), s.warte_auf_beenden()).await;
        assert!(nachher.is_ok(), "der Befehl hat nichts ausgelöst");
    }

    /// `beenden` bricht die laufenden Exporte ab und sagt es allen Verbindungen: Die Fahne steht, die Quittung
    /// `exportAbgebrochen` trägt den Grund `engineEnde`, und die Antwort auf den Befehl bleibt die Quittung des
    /// Beendens. Kontrolle: Vor dem Befehl steht keine Fahne, und ein anderer Befehl (hier ein Ping) bricht
    /// nichts ab — sonst bräche jeder beliebige Befehl die Exporte ab.
    #[tokio::test]
    async fn beenden_bricht_laufende_exporte_ab_und_sagt_es_allen() {
        use std::time::Duration;
        let s = zustand();
        let mut hoerer = s.exporte().abonnieren();
        let lauf = s.exporte().starte(ExportArt::Schnitt, 5, 11);
        assert!(matches!(
            hoerer.recv().await,
            Ok(Event::ExportGestartet { sitzung: 5, .. })
        ));

        // Kontrolle: ein anderer Befehl lässt den Export in Ruhe.
        let _ = antwort(&s, r#"{"type":"ping","id":1}"#);
        assert!(!lauf.soll_abbrechen(), "ein Ping bricht nichts ab");
        assert!(hoerer.try_recv().is_err(), "und sagt nichts an alle");

        match antwort(&s, r#"{"type":"beenden","id":78}"#) {
            Event::Ok { id } => assert_eq!(id, 78, "die Antwort bleibt die Quittung des Beendens"),
            anderes => panic!("erwartet Ok, bekam {anderes:?}"),
        }
        assert!(lauf.soll_abbrechen(), "das Ende der Engine setzt die Fahne");
        match tokio::time::timeout(Duration::from_secs(1), hoerer.recv()).await {
            Ok(Ok(Event::ExportAbgebrochen {
                sitzung: 5,
                grund: "engineEnde",
                beendet: false,
                ..
            })) => {}
            anderes => panic!("erwartet exportAbgebrochen mit engineEnde, bekam {anderes:?}"),
        }
        assert!(
            s.exporte().stand()[0].abbruch,
            "der Export steht bis zum Ende der Arbeit mit `abbruch` im Bericht"
        );
        drop(lauf);
        assert_eq!(
            s.exporte().laufende(),
            0,
            "mit der Arbeit fällt der Eintrag"
        );
    }

    /// Das Ende des Fensters (und Strg+C) beenden laufende Exporte ebenso sauber wie der Befehl `beenden`: Das
    /// Schlusssignal in `main.rs` hat drei Auslöser. Hier löst das Fenster aus (ein `oneshot`, wie `oeffne_fenster`
    /// es meldet; Strg+C läuft durch dieselbe Zeile nach dem `select!`): Die Fahne steht, die Quittung
    /// `exportAbgebrochen` trägt `engineEnde` und geht an alle Verbindungen. Kontrolle: Solange nichts auslöst,
    /// kehrt das Signal nicht zurück, die Fahne steht nicht, und nichts geht an alle — sonst bräche jedes beliebige
    /// Warten die Exporte ab.
    #[tokio::test]
    async fn das_schlusssignal_bricht_laufende_exporte_ab_auch_ohne_den_befehl() {
        use std::time::Duration;
        let s = zustand();
        let mut hoerer = s.exporte().abonnieren();
        let lauf = s.exporte().starte(ExportArt::Schnitt, 5, 11);
        assert!(matches!(
            hoerer.recv().await,
            Ok(Event::ExportGestartet { sitzung: 5, .. })
        ));

        let (melder, empfaenger) = tokio::sync::oneshot::channel();
        let schluss = crate::schlusssignal(Some(empfaenger), Arc::clone(&s));
        tokio::pin!(schluss);

        // Kontrolle: ohne Auslöser kehrt das Signal nicht zurück, und nichts wird abgebrochen.
        tokio::select! {
            () = &mut schluss => panic!("das Schlusssignal kam ohne Auslöser"),
            () = tokio::time::sleep(Duration::from_millis(200)) => {}
        }
        assert!(!lauf.soll_abbrechen(), "ohne Schluss bricht nichts ab");
        assert!(hoerer.try_recv().is_err(), "und nichts geht an alle");

        melder
            .send(crate::Fensterende::Geschlossen)
            .expect("das Schlusssignal wartet noch");
        tokio::time::timeout(Duration::from_secs(2), &mut schluss)
            .await
            .expect("das Schlusssignal kehrt nach dem Fensterende zurück");
        assert!(
            lauf.soll_abbrechen(),
            "das Ende des Fensters setzt die Fahne des Exports"
        );
        match tokio::time::timeout(Duration::from_secs(1), hoerer.recv()).await {
            Ok(Ok(Event::ExportAbgebrochen {
                sitzung: 5,
                grund: "engineEnde",
                beendet: false,
                ..
            })) => {}
            anderes => panic!("erwartet exportAbgebrochen mit engineEnde, bekam {anderes:?}"),
        }
        drop(lauf);
        assert_eq!(
            s.exporte().laufende(),
            0,
            "mit der Arbeit fällt der Eintrag"
        );
    }

    /// Die Pegelfahrt kommt vom Draht in die Spur — oder wird abgewiesen: `spuren[].pegelBahn` (Punkte mit `takt`,
    /// `wert`, `kurve`) wird zur `Pegelbahn` der Spur, geordnet und geklemmt. Und `deny_unknown_fields` bleibt: ein
    /// Tippfehler im Namen des Feldes wird abgewiesen.
    #[test]
    fn die_pegelfahrt_kommt_vom_draht_in_die_spur_oder_wird_abgewiesen() {
        use crate::server::protocol::{SchnittBahnPunkt, SchnittSpur};
        let spur = |json: &str| -> SchnittSpur {
            serde_json::from_str(json).expect("die Spur lässt sich lesen")
        };
        // Mit Fahrt: Punkte werden geordnet (hier verkehrt herum geschickt), der Wert geklemmt, die Kurve übersetzt.
        let mit = schnitt_spuren_vom_draht(vec![spur(
            r#"{"pan":0.5,"pegelBahn":[{"takt":2,"wert":1.5},{"takt":1,"wert":0.25,"kurve":"gehalten"},{"takt":0,"wert":1}]}"#,
        )])
        .expect("eine Fahrt");
        let punkte = mit[0].pegelbahn.punkte();
        assert_eq!(punkte.len(), 3);
        assert_eq!(
            punkte.iter().map(|p| p.takt).collect::<Vec<_>>(),
            [0.0, 1.0, 2.0],
            "nach Takt geordnet"
        );
        assert_eq!(punkte[2].wert, 1.0, "1,5 wird auf 1 geklemmt");
        assert_eq!(
            punkte[1].kurve,
            crate::projekt::automation::Kurve::Gehalten,
            "die Kurve des Drahts"
        );
        assert_eq!(
            punkte[0].kurve,
            crate::projekt::automation::Kurve::Linear,
            "ohne Kurve gilt linear"
        );
        assert_eq!(
            mit[0].pan, 0.5,
            "die übrigen Felder gehen unverändert durch"
        );
        // Ohne das Feld: keine Fahrt.
        let ohne = schnitt_spuren_vom_draht(vec![spur(r#"{"db":-3}"#)]).expect("ohne Fahrt");
        assert!(ohne[0].pegelbahn.ist_leer(), "ohne pegelBahn keine Fahrt");
        // Abgewiesen, mit der Nummer der Spur (die zweite).
        let abweisen = |bahn: &str| -> String {
            schnitt_spuren_vom_draht(vec![
                spur("{}"),
                spur(&format!(r#"{{"pegelBahn":{bahn}}}"#)),
            ])
            .expect_err("das ist keine Fahrt")
        };
        let leer = abweisen("[]");
        assert!(
            leer.contains("Spur 2") && leer.contains("keinen Punkt"),
            "{leer}"
        );
        let kurve = abweisen(r#"[{"takt":0,"wert":1,"kurve":"sprung"}]"#);
        assert!(
            kurve.contains("Spur 2") && kurve.contains("sprung"),
            "{kurve}"
        );
        let viele = format!(
            "[{}]",
            (0..257)
                .map(|i| format!(r#"{{"takt":{i},"wert":0.5}}"#))
                .collect::<Vec<_>>()
                .join(",")
        );
        let zu_viele = abweisen(&viele);
        assert!(
            zu_viele.contains("Spur 2") && zu_viele.contains("zu viele"),
            "{zu_viele}"
        );
        // Ein Punkt ohne endliche Zahl kommt über JSON nie an; die Übersetzung weist ihn trotzdem ab.
        let nan = schnitt_spuren_vom_draht(vec![SchnittSpur {
            pegel_bahn: Some(vec![SchnittBahnPunkt {
                takt: f64::NAN,
                wert: 1.0,
                kurve: None,
            }]),
            ..SchnittSpur::default()
        }])
        .expect_err("NaN ist keine Fahrt");
        assert!(nan.contains("Spur 1") && nan.contains("endliche"), "{nan}");
        // Der Name des Feldes: Ein Tippfehler wird abgewiesen, nicht überlesen.
        assert!(
            serde_json::from_str::<SchnittSpur>(r#"{"pegelbahn":[]}"#).is_err(),
            "deny_unknown_fields"
        );
    }

    /// Die Hand an der Pegelfahrt kommt vom Draht in die Fahrt — oder wird abgewiesen: `spuren[].pegelHand` (`wert`,
    /// `vonTakt`, `bisTakt`) wird zur Strecke der Hand an der `Pegelbahn` der Spur. Abgewiesen wird, mit der Nummer der
    /// Spur: eine Hand ohne Fahrt, ein Ende, das nicht hinter dem Anfang liegt, ein Anfang vor der Fläche, eine Zahl ohne
    /// Endlichkeit. Und `deny_unknown_fields` bleibt.
    #[test]
    fn die_hand_an_der_pegelfahrt_kommt_vom_draht_oder_wird_abgewiesen() {
        use crate::schnitt::PegelHand;
        use crate::server::protocol::{SchnittHand, SchnittSpur};
        let spur = |json: &str| -> SchnittSpur {
            serde_json::from_str(json).expect("die Spur lässt sich lesen")
        };
        let fahrt = r#""pegelBahn":[{"takt":0,"wert":1},{"takt":2,"wert":0.25}]"#;
        // Mit Fahrt und Hand: Wert, Anfang und Ende kommen an; der Wert wird geklemmt (2 wird 1).
        let mit = schnitt_spuren_vom_draht(vec![spur(&format!(
            r#"{{{fahrt},"pegelHand":{{"wert":0.6,"vonTakt":0.5,"bisTakt":1}}}}"#
        ))])
        .expect("Fahrt mit Hand");
        assert_eq!(
            mit[0].pegelbahn.hand(),
            Some(PegelHand {
                wert: 0.6,
                von: 0.5,
                bis: Some(1.0)
            })
        );
        let offen = schnitt_spuren_vom_draht(vec![spur(&format!(
            r#"{{{fahrt},"pegelHand":{{"wert":2,"vonTakt":0}}}}"#
        ))])
        .expect("die Hand hält noch");
        assert_eq!(
            offen[0].pegelbahn.hand(),
            Some(PegelHand {
                wert: 1.0,
                von: 0.0,
                bis: None
            }),
            "ohne bisTakt hält die Hand noch; 2 wird auf 1 geklemmt"
        );
        // Ohne das Feld: keine Hand.
        let ohne =
            schnitt_spuren_vom_draht(vec![spur(&format!("{{{fahrt}}}"))]).expect("ohne Hand");
        assert!(
            ohne[0].pegelbahn.hand().is_none(),
            "ohne pegelHand keine Hand"
        );
        // Abgewiesen, mit der Nummer der Spur (die zweite).
        let abweisen = |spur2: &str| -> String {
            schnitt_spuren_vom_draht(vec![spur("{}"), spur(spur2)]).expect_err("das ist keine Hand")
        };
        let ohne_fahrt = abweisen(r#"{"pegelHand":{"wert":0.5,"vonTakt":0}}"#);
        assert!(
            ohne_fahrt.contains("Spur 2") && ohne_fahrt.contains("keine"),
            "{ohne_fahrt}"
        );
        let ende_vorn = abweisen(&format!(
            r#"{{{fahrt},"pegelHand":{{"wert":0.5,"vonTakt":1,"bisTakt":1}}}}"#
        ));
        assert!(
            ende_vorn.contains("Spur 2") && ende_vorn.contains("endet nicht hinter"),
            "{ende_vorn}"
        );
        let vor_der_flaeche = abweisen(&format!(
            r#"{{{fahrt},"pegelHand":{{"wert":0.5,"vonTakt":-1}}}}"#
        ));
        assert!(
            vor_der_flaeche.contains("Spur 2") && vor_der_flaeche.contains("vor der Fläche"),
            "{vor_der_flaeche}"
        );
        // Eine Zahl ohne Endlichkeit kommt über JSON nie an; die Übersetzung weist sie trotzdem ab.
        let nan = schnitt_spuren_vom_draht(vec![SchnittSpur {
            pegel_bahn: Some(vec![crate::server::protocol::SchnittBahnPunkt {
                takt: 0.0,
                wert: 1.0,
                kurve: None,
            }]),
            pegel_hand: Some(SchnittHand {
                wert: f64::NAN,
                von_takt: 0.0,
                bis_takt: None,
            }),
            ..SchnittSpur::default()
        }])
        .expect_err("NaN ist keine Hand");
        assert!(nan.contains("Spur 1") && nan.contains("endlich"), "{nan}");
        // Der Name des Feldes: Ein Tippfehler wird abgewiesen, nicht überlesen.
        assert!(
            serde_json::from_str::<SchnittSpur>(r#"{"pegelhand":{}}"#).is_err(),
            "deny_unknown_fields"
        );
    }

    #[test]
    fn beenden_braucht_keinen_audiopfad() {
        // `zustand()` hat kein Audio. Liefe der Befehl in den gemeinsamen Ausgang am Ende
        // von `beantworte`, käme `keinAudio` zurück — und die Engine liesse sich genau
        // dann nicht beenden, wenn die Soundkarte fehlt.
        let s = zustand();
        assert!(
            matches!(
                antwort(&s, r#"{"type":"beenden","id":1}"#),
                Event::Ok { .. }
            ),
            "beenden darf nicht am fehlenden Audio scheitern"
        );
    }

    #[test]
    fn endungspruefung_laesst_nur_audioformate_durch() {
        for gut in ["a.mp3", "B.WAV", "pfad/zu/lied.flac", "x.m4a"] {
            assert!(endung_erlaubt(Path::new(gut)), "{gut} sollte erlaubt sein");
        }
        for schlecht in [
            "geheim.txt",
            "C:/Windows/System32/config/SAM",
            "ohne_endung",
            "x.exe",
        ] {
            assert!(
                !endung_erlaubt(Path::new(schlecht)),
                "{schlecht} darf nicht erlaubt sein"
            );
        }
    }

    /// `libAnalyse` ist lesbar — mit Liste und ohne.
    ///
    /// Das fehlende `pfade` muss `None` ergeben und nicht abgewiesen werden:
    /// Genau diese Form ist der Normalfall („alle Lücken"). Kontrolle
    /// darunter: Ein `pfade` vom falschen Typ wird sehr wohl abgewiesen —
    /// sonst bewiese der Test nur, dass serde alles durchwinkt.
    #[test]
    fn lib_analyse_ist_mit_und_ohne_pfade_lesbar() {
        match serde_json::from_str::<Command>(r#"{"type":"libAnalyse","id":7}"#) {
            Ok(Command::LibAnalyse { id, pfade }) => {
                assert_eq!(id, 7);
                assert_eq!(pfade, None, "ohne Feld heisst: alle Luecken");
            }
            anderes => panic!("erwartet LibAnalyse, bekam {anderes:?}"),
        }
        match serde_json::from_str::<Command>(
            r#"{"type":"libAnalyse","id":8,"pfade":["C:/musik/a.wav"]}"#,
        ) {
            Ok(Command::LibAnalyse { pfade, .. }) => {
                assert_eq!(pfade.as_deref(), Some(&["C:/musik/a.wav".to_string()][..]));
            }
            anderes => panic!("erwartet LibAnalyse, bekam {anderes:?}"),
        }
        assert!(
            serde_json::from_str::<Command>(r#"{"type":"libAnalyse","id":9,"pfade":5}"#).is_err(),
            "eine Zahl ist keine Pfadliste - waere das lesbar, sagte der Test oben nichts"
        );
    }

    /// `libAnalyseStop` setzt das Abbruch-Flag und meldet `ok`.
    ///
    /// Ohne laufenden Stapel ausdruecklich kein Fehler.
    #[test]
    fn lib_analyse_stop_setzt_das_flag() {
        let s = zustand();
        assert!(!s.stapel_soll_abbrechen(), "vorher steht nichts an");
        match antwort(&s, r#"{"type":"libAnalyseStop","id":11}"#) {
            Event::Ok { id } => assert_eq!(id, 11),
            anderes => panic!("erwartet Ok, bekam {anderes:?}"),
        }
        assert!(s.stapel_soll_abbrechen(), "nachher steht der Abbruch an");
    }

    /// Es laeuft hoechstens eine Stapelanalyse.
    ///
    /// Der Test prueft beide Richtungen: der zweite Anlauf scheitert, und nach
    /// `stapel_beenden` geht es wieder — sonst bestuende er auch fuer eine Sperre, die
    /// sich nie oeffnet.
    #[test]
    fn nur_ein_stapel_zur_zeit() {
        let s = zustand();
        assert!(s.stapel_beginnen(), "der erste Lauf darf");
        assert!(!s.stapel_beginnen(), "der zweite nicht");
        s.stapel_beenden();
        assert!(s.stapel_beginnen(), "danach wieder");

        // Und ein alter Abbruchwunsch darf den neuen Lauf nicht sofort
        // beenden - genau dafuer raeumt `stapel_beginnen` das Flag weg.
        s.stapel_abbrechen();
        s.stapel_beenden();
        assert!(s.stapel_beginnen());
        assert!(
            !s.stapel_soll_abbrechen(),
            "ein neuer Lauf faengt ohne Abbruchwunsch an"
        );
    }

    // ── Tempo-Kopplung

    /// Ein Deck mit Beatgrid. Ob es der Kopplung folgt, sagt allein
    /// `setze_folgt_tempo`.
    fn deck_mit_tempo(s: &AppState, deck: DeckId, bpm: f64) {
        s.setze_beatgrid(deck, Some((0.0, 60.0 / bpm)));
    }

    fn track_ohne_tempo(s: &AppState, deck: DeckId) -> u64 {
        use std::sync::atomic::Ordering;
        let generation = s.neue_deck_generation(deck);
        s.setze_track_info(
            deck,
            Some(TrackInfo {
                generation,
                tempo_quelle: None,
                name: "aufnahme.wav".into(),
                dauer_s: 16.0,
                abtastrate: 48_000,
                kanaele: 1,
                frames: 768_000,
                enc_delay: 0,
                enc_padding: 0,
                ladedauer_ms: 0,
                speicher_mib: 3.0,
                wellenform_url: format!("/wellenform/{}?v={generation}", deck.kurz()),
                wellenform_stride: 128,
                wellenform_buckets: 6000,
                wellenform_ms: 0,
                analyse: None,
                analyse_fenster_s: None,
                dekodier_hinweis: None,
            }),
        );
        let griff = s.audio();
        let dt = &griff.as_ref().unwrap().telemetrie().decks[deck.index()];
        dt.hat_track.store(true, Ordering::Relaxed);
        dt.rate.store(48_000, Ordering::Relaxed);
        dt.frames.store(768_000, Ordering::Relaxed);
        dt.setze_pitch(1.0);
        generation
    }

    #[test]
    fn transfer_loopframes_bleiben_ungerundet_und_binden_sich_an_die_quelle() {
        let (s, mut ring) = zustand_mit_ring(32);
        let generation = track_ohne_tempo(&s, DeckId::A);
        let request = serde_json::json!({"type":"setLoopFrames","id":1,"deck":"a",
            "quelleVersion":generation,"vonFrame":12345,"bisFrame":234567})
        .to_string();
        assert!(matches!(antwort(&s, &request), Event::Ok { .. }));
        assert!(matches!(
            naechster_audiobefehl(&mut ring),
            Some(AudioBefehl::DeckLoop(DeckId::A, 12345, 234567))
        ));
        let stale = request.replace(
            &format!("\"quelleVersion\":{generation}"),
            &format!("\"quelleVersion\":{}", generation + 1),
        );
        assert!(matches!(
            antwort(&s, &stale),
            Event::Error {
                code: ErrorCode::Verworfen,
                ..
            }
        ));
        assert!(naechster_audiobefehl(&mut ring).is_none());
    }

    #[test]
    fn i8_slip_draht_prueft_track_und_stellt_den_echten_deckbefehl_in_den_ring() {
        let (s, mut ring) = zustand_mit_ring(32);
        assert!(matches!(
            antwort(&s, r#"{"type":"setSlip","id":1,"deck":"a","an":true}"#),
            Event::Error {
                code: ErrorCode::BadRequest,
                ..
            }
        ));
        assert!(naechster_audiobefehl(&mut ring).is_none());
        track_ohne_tempo(&s, DeckId::A);
        i8_ok(antwort(
            &s,
            r#"{"type":"setSlip","id":2,"deck":"a","an":true}"#,
        ));
        assert!(matches!(
            naechster_audiobefehl(&mut ring),
            Some(AudioBefehl::DeckSlip(DeckId::A, true))
        ));
        s.setze_deck_inhalt(DeckId::A, super::super::protocol::Deckinhalt::Sequenzer);
        assert!(matches!(
            antwort(&s, r#"{"type":"setSlip","id":3,"deck":"a","an":true}"#),
            Event::Error { .. }
        ));
        i8_ok(antwort(
            &s,
            r#"{"type":"setSlip","id":4,"deck":"a","an":false}"#,
        ));
        assert!(matches!(
            naechster_audiobefehl(&mut ring),
            Some(AudioBefehl::DeckSlip(DeckId::A, false))
        ));
    }

    #[test]
    fn decktempo_macht_aufnahme_auf_a_bis_p_musikalisch_bedienbar() {
        let (s, mut ring) = zustand_mit_ring(32);
        s.spiegle(|m| m.aktive_kanaele = crate::deck::MAX_KANAELE as u8);
        for deck in DeckId::alle() {
            let generation = track_ohne_tempo(&s, deck);
            let k = deck.kurz();
            let kommando = format!(
                r#"{{"type":"setDeckTempo","id":20,"deck":"{k}","quelleVersion":{generation},"bpm":120,"anchorS":0.125}}"#
            );
            match antwort(&s, &kommando) {
                Event::TrackLoaded {
                    deck: ziel, track, ..
                } => {
                    assert_eq!(ziel, deck);
                    assert_eq!(track.generation, generation);
                    assert_eq!(track.tempo_quelle.unwrap().bpm, 120.0);
                    assert!(track.analyse.is_none(), "keine erfundene Analyse");
                }
                anderes => panic!("manuelles Tempo fuer {k}: {anderes:?}"),
            }
            assert_eq!(s.beatgrid(deck), Some((0.125, 0.5)));
            assert!(
                naechster_audiobefehl(&mut ring).is_none(),
                "kein Pitchwechsel ohne Kopplung"
            );
            assert!(matches!(
                antwort(
                    &s,
                    &format!(r#"{{"type":"setBeatloop","id":21,"deck":"{k}","beats":2}}"#)
                ),
                Event::Ok { .. }
            ));
            assert!(
                matches!(naechster_audiobefehl(&mut ring), Some(AudioBefehl::DeckBeatloop(d, von, bis)) if d == deck && bis - von == 48_000)
            );
            assert!(matches!(
                antwort(
                    &s,
                    &format!(r#"{{"type":"beatJump","id":22,"deck":"{k}","beats":-2}}"#)
                ),
                Event::Ok { .. }
            ));
            assert!(
                matches!(naechster_audiobefehl(&mut ring), Some(AudioBefehl::DeckSpringeRelativ(d, delta)) if d == deck && delta == -48_000)
            );
            assert!(naechster_audiobefehl(&mut ring).is_none());
        }
    }

    #[test]
    fn decktempo_bleibt_bei_vollem_ring_und_neuer_quellgeneration_unveraendert() {
        let (s, mut ring) = zustand_mit_ring(8);
        let generation = track_ohne_tempo(&s, DeckId::B);
        s.starte_korrektur(DeckId::B, 1.07, 2.0);
        let vorher = s.track_stand();
        let json = format!(
            r#"{{"type":"setDeckTempo","id":23,"deck":"b","quelleVersion":{generation},"bpm":128,"anchorS":0,"art":"tap"}}"#
        );
        s.audio().as_ref().unwrap().ring_vollschreiben();
        erwarte_ueberlastet(antwort(&s, &json));
        assert_eq!(s.track_stand(), vorher);
        assert!(s.track_info(DeckId::B).unwrap().tempo_quelle.is_none());
        assert_eq!(s.sync_grundpitch(DeckId::B), Some(1.07));
        leere_ring(&mut ring);
        assert!(matches!(antwort(&s, &json), Event::TrackLoaded { .. }));
        assert_eq!(s.sync_grundpitch(DeckId::B), None);
        assert!(
            matches!(naechster_audiobefehl(&mut ring), Some(AudioBefehl::DeckPitch(DeckId::B, p)) if p == 1.07)
        );
        assert_eq!(
            s.track_info(DeckId::B).unwrap().tempo_quelle.unwrap().art,
            super::super::decktempo::Tempoart::Tap
        );
        s.neue_deck_generation(DeckId::B);
        assert!(
            matches!(antwort(&s, &json), Event::TrackLoaded { .. }),
            "fehlgeschlagene neue Ladeabsicht sperrt den erhaltenen Track nicht"
        );
        track_ohne_tempo(&s, DeckId::B);
        let nachher = s.track_stand();
        assert!(matches!(
            antwort(&s, &json),
            Event::Error {
                code: ErrorCode::Verworfen,
                ..
            }
        ));
        assert_eq!(s.track_stand(), nachher);
        assert!(naechster_audiobefehl(&mut ring).is_none());
    }

    #[test]
    fn decktempo_ueberschreibt_keinen_noch_nicht_gemeldeten_handpitch() {
        let (s, mut ring) = zustand_mit_ring(16);
        let generation = track_ohne_tempo(&s, DeckId::A);
        assert!(matches!(
            antwort(&s, r#"{"type":"setPitch","id":27,"deck":"a","prozent":8}"#),
            Event::Ok { .. }
        ));
        let quelle = format!(
            r#"{{"type":"setDeckTempo","id":28,"deck":"a","quelleVersion":{generation},"bpm":140,"anchorS":0}}"#
        );
        assert!(matches!(antwort(&s, &quelle), Event::TrackLoaded { .. }));
        assert!(
            matches!(naechster_audiobefehl(&mut ring), Some(AudioBefehl::DeckPitch(DeckId::A, p)) if (p - 1.08).abs() < 1e-12)
        );
        assert!(
            naechster_audiobefehl(&mut ring).is_none(),
            "kein Ruecksetzen auf den veralteten Telemetriepitch 1.0"
        );
    }

    #[test]
    fn decktempo_stellt_echte_analyse_wieder_her_und_halten_nimmt_neue_quelle() {
        let (s, mut ring) = zustand_mit_ring(16);
        track_ohne_tempo(&s, DeckId::A);
        let generation = track_ohne_tempo(&s, DeckId::B);
        s.setze_beatgrid(DeckId::A, Some((0.0, 0.5)));
        s.setze_sync_master(Some(DeckId::A));
        s.setze_sync_dauer(DeckId::B, true);
        let setze = format!(
            r#"{{"type":"setDeckTempo","id":24,"deck":"b","quelleVersion":{generation},"bpm":100,"anchorS":0}}"#
        );
        assert!(matches!(antwort(&s, &setze), Event::TrackLoaded { .. }));
        assert!(
            matches!(naechster_audiobefehl(&mut ring), Some(AudioBefehl::DeckPitch(DeckId::B, p)) if (p - 1.2).abs() < 1e-12)
        );
        assert!(s.sync_dauer(DeckId::B));
        let reset = format!(
            r#"{{"type":"setDeckTempo","id":25,"deck":"b","quelleVersion":{generation},"bpm":null,"anchorS":0}}"#
        );
        assert!(matches!(antwort(&s, &reset), Event::TrackLoaded { .. }));
        assert_eq!(s.beatgrid(DeckId::B), None);
        assert!(s.track_info(DeckId::B).unwrap().analyse.is_none());
        assert!(s.track_info(DeckId::B).unwrap().tempo_quelle.is_none());
    }

    #[test]
    fn decktempo_behaelt_ausdrueckliche_gesamt_kopplung() {
        let (s, mut ring) = zustand_mit_ring(16);
        let generation = track_ohne_tempo(&s, DeckId::A);
        s.spiegle(|m| m.tempo_bpm = 120.0);
        s.setze_folgt_tempo(DeckId::A, true);
        let json = format!(
            r#"{{"type":"setDeckTempo","id":26,"deck":"a","quelleVersion":{generation},"bpm":100,"anchorS":0}}"#
        );
        assert!(matches!(antwort(&s, &json), Event::TrackLoaded { .. }));
        assert!(
            matches!(naechster_audiobefehl(&mut ring), Some(AudioBefehl::DeckPitch(DeckId::A, p)) if (p - 1.2).abs() < 1e-12)
        );
        let unmoeglich = json.replace("\"bpm\":100", "\"bpm\":20");
        assert!(matches!(
            antwort(&s, &unmoeglich),
            Event::Error {
                code: ErrorCode::BadRequest,
                ..
            }
        ));
        assert_eq!(s.beatgrid(DeckId::A), Some((0.0, 0.6)));
        assert!(naechster_audiobefehl(&mut ring).is_none());
    }

    /// Alle `DeckPitch` aus einer Befehlsliste, in ihrer Reihenfolge.
    fn pitches(befehle: &[AudioBefehl]) -> Vec<(DeckId, f64)> {
        befehle
            .iter()
            .filter_map(|b| match b {
                AudioBefehl::DeckPitch(d, f) => Some((*d, *f)),
                _ => None,
            })
            .collect()
    }

    /// Zwei Decks, die dem Gesamttempo folgen, 124 und 128 BPM, Kopplung
    /// auf 126: Beide bekommen genau `126 / bpm_track`.
    ///
    /// Die Zahl wird gegen die Formel geprueft und nicht gegen eine
    /// abgeschriebene Konstante — eine abgeschriebene bestuende auch, wenn
    /// die Rechnung Zaehler und Nenner vertauschte und der Test mitwanderte.
    #[test]
    fn kopplung_setzt_beide_decks_auf_das_gemeinsame_tempo() {
        let s = zustand();
        s.setze_folgt_tempo(DeckId::A, true);
        s.setze_folgt_tempo(DeckId::B, true);
        deck_mit_tempo(&s, DeckId::A, 124.0);
        deck_mit_tempo(&s, DeckId::B, 128.0);

        let befehle = kopplungs_befehle(&s, 126.0).expect("beide Decks erreichen 126 BPM");
        let p = pitches(&befehle);
        assert_eq!(p.len(), 2, "genau zwei Decks folgen: {befehle:?}");
        assert_eq!(p[0].0, DeckId::A);
        assert!(
            (p[0].1 - 126.0 / 124.0).abs() < 1e-6,
            "Deck A bekommt 126/124, nicht {}",
            p[0].1
        );
        assert_eq!(p[1].0, DeckId::B);
        assert!(
            (p[1].1 - 126.0 / 128.0).abs() < 1e-6,
            "Deck B bekommt 126/128, nicht {}",
            p[1].1
        );
        // Und A wird wirklich schneller, B langsamer - haette die Rechnung
        // Zaehler und Nenner vertauscht, stimmten beide Betraege und beide
        // Richtungen waeren falsch.
        assert!(p[0].1 > 1.0 && p[1].1 < 1.0, "die Richtungen stimmen");
    }

    /// Halbieren und Verdoppeln behalten den Anfang, solange der Kopf in der laufenden Schleife steht.
    /// Kontrolle: Ohne laufende Schleife rastet der nächste Druck an der Stelle des Kopfs.
    #[test]
    fn halbieren_und_verdoppeln_behalten_den_anfang_der_schleife() {
        let druck = |laufend: Option<(f64, f64)>, stelle: f64, beats: f64| {
            let neu = beatloop_grenzen(
                Some((0.0, 0.5)),
                stelle,
                0.0,
                beats,
                (LoopbasisArt::Sequenzer, 128.0),
            );
            let (von, bis, basis) = behalte_schleifenanfang(neu, laufend, stelle);
            assert!((basis.beats - beats).abs() < 1e-9);
            (von, bis)
        };
        assert_eq!(druck(Some((8.0, 10.0)), 9.3, 2.0), (8.0, 9.0), "4 auf 2");
        assert_eq!(druck(Some((8.0, 9.0)), 8.8, 1.0), (8.0, 8.5), "2 auf 1");
        assert_eq!(druck(Some((8.0, 9.0)), 8.8, 4.0), (8.0, 10.0), "2 auf 4");
        assert_eq!(druck(None, 9.3, 2.0), (9.5, 10.5), "ohne Schleife am Kopf");
        assert_eq!(
            druck(Some((2.0, 4.0)), 9.3, 2.0),
            (9.5, 10.5),
            "die Schleife liegt woanders"
        );
    }

    /// Eine Schleife zwischen zwei Schlägen trägt ihre Schläge als Basis; krumme Längen und Decks ohne Raster sind frei.
    #[test]
    fn eine_gerastete_schleife_kennt_ihre_schlaege() {
        let grid = Some((0.1, 0.5));
        let basis = schleife_in_schlaegen(grid, 4.1, 5.6).expect("drei Schläge");
        assert_eq!(basis.art, LoopbasisArt::Grid);
        assert!((basis.beats - 3.0).abs() < 1e-9 && (basis.bpm - 120.0).abs() < 1e-9);
        assert!(schleife_in_schlaegen(grid, 4.1, 5.4).is_none(), "krumm");
        assert!(
            schleife_in_schlaegen(grid, 4.1, 4.101).is_none(),
            "kein ganzer Schlag"
        );
        assert!(
            schleife_in_schlaegen(None, 4.1, 5.6).is_none(),
            "ohne Raster"
        );
    }

    /// Mit Beatgrid rastet die Schleife auf dem naechstgelegenen Schlag.
    #[test]
    fn beatloop_mit_grid_rastet_und_ignoriert_den_pitch() {
        // 120 BPM = 0,5 s je Beat, Anker bei 0. Position 2,6 s liegt naeher an
        // Beat 5 (2,5 s) als an Beat 6 (3,0 s).
        let (von, bis, basis) = beatloop_grenzen(
            Some((0.0, 0.5)),
            2.6,
            25.0,
            4.0,
            (LoopbasisArt::Sequenzer, 128.0),
        );
        assert!((von - 2.5).abs() < 1e-9, "gerastet auf 2,5 s, nicht {von}");
        // Vier Beats sind vier Beats - der Pitch aendert die DATEIlaenge nicht.
        assert!(
            (bis - von - 2.0).abs() < 1e-9,
            "2,0 Dateisekunden, nicht {}",
            bis - von
        );
        assert_eq!(basis.art, LoopbasisArt::Grid);
        assert!((basis.bpm - 120.0).abs() < 1e-9);
        assert!((basis.beats - 4.0).abs() < 1e-9);
    }

    /// Unter einem Schlag rastet die Schleife auf ihrer eigenen Länge und umschließt damit fast immer den Zeiger; darüber
    /// bleibt es beim Schlag.
    #[test]
    fn beatloop_unter_einem_schlag_rastet_auf_seiner_laenge() {
        let grenzen = |stelle: f64, beats: f64| {
            let (von, bis, _) = beatloop_grenzen(
                Some((0.0, 0.5)),
                stelle,
                0.0,
                beats,
                (LoopbasisArt::Sequenzer, 128.0),
            );
            (von, bis)
        };
        for (stelle, beats, von) in [
            (2.63, 0.25, 2.625),
            (2.70, 0.25, 2.75),
            (2.68, 0.125, 2.6875),
            (2.63, 1.0, 2.5),
            (2.76, 1.0, 3.0),
            (2.76, 8.0, 3.0),
        ] {
            let ist = grenzen(stelle, beats);
            assert!(
                (ist.0 - von).abs() < 1e-9 && (ist.1 - von - beats * 0.5).abs() < 1e-9,
                "{beats} Schläge bei {stelle}: {ist:?}"
            );
            assert!((stelle - ist.0).abs() <= 0.25 * beats.min(1.0) + 1e-9);
        }
    }

    /// Ohne Beatgrid: ab der aktuellen Stelle, nach der Uhr des Hauses.
    #[test]
    fn beatloop_ohne_grid_nimmt_die_zeitbasis_und_rechnet_den_pitch_ein() {
        // Die Rechnung: 4 Beats bei 120 BPM, +25 % -> 2,5
        // Dateisekunden = 2 hoerbare Sekunden.
        let (von, bis, basis) =
            beatloop_grenzen(None, 7.3, 25.0, 4.0, (LoopbasisArt::Gesamt, 120.0));
        assert!((von - 7.3).abs() < 1e-9, "beginnt bei 7,3 s, nicht {von}");
        assert!(
            (bis - von - 2.5).abs() < 1e-9,
            "2,5 Dateisekunden, nicht {}",
            bis - von
        );
        assert_eq!(basis.art, LoopbasisArt::Gesamt);
        assert!((basis.bpm - 120.0).abs() < 1e-9);
        assert!(
            (basis.beats - 4.0).abs() < 1e-9,
            "die NOMINELLE Zahl bleibt 4"
        );

        // Ohne Pitch dieselbe Zahl in Datei- und Hoerzeit.
        let (_, bis0, _) = beatloop_grenzen(None, 0.0, 0.0, 4.0, (LoopbasisArt::Gesamt, 120.0));
        assert!((bis0 - 2.0).abs() < 1e-9, "2,0 s, nicht {bis0}");

        // Und langsamer wird sie kuerzer in der Datei.
        let (_, bism, _) = beatloop_grenzen(None, 0.0, -25.0, 4.0, (LoopbasisArt::Gesamt, 120.0));
        assert!((bism - 1.5).abs() < 1e-9, "1,5 s, nicht {bism}");
    }

    /// Ein unbrauchbares Grid ist wie keines - und wird nicht durch Null geteilt.
    #[test]
    fn beatloop_mit_kaputtem_grid_faellt_auf_die_zeitbasis_zurueck() {
        for grid in [Some((0.0, 0.0)), Some((0.0, f64::NAN)), None] {
            let (_, _, basis) =
                beatloop_grenzen(grid, 1.0, 0.0, 4.0, (LoopbasisArt::Sequenzer, 128.0));
            assert_eq!(basis.art, LoopbasisArt::Sequenzer, "bei {grid:?}");
        }
    }

    /// Ein unsinniger Pitch macht die Schleife nicht unsinnig.
    ///
    /// `pitch_prozent` kommt aus der Telemetrie und ist dort durch
    /// `MIN_PITCH`/`MAX_PITCH` beschraenkt - NaN kann also nicht ankommen. Der
    /// Rueckfall auf 1,0 steht trotzdem in der Funktion und wird hier geprueft.
    #[test]
    fn beatloop_ohne_grid_faengt_einen_unsinnigen_pitch_ab() {
        for p in [f64::NAN, f64::INFINITY, -100.0, -250.0] {
            let (von, bis, _) = beatloop_grenzen(None, 3.0, p, 4.0, (LoopbasisArt::Gesamt, 120.0));
            assert!((von - 3.0).abs() < 1e-9, "Anfang bleibt, bei Pitch {p}");
            assert!(
                (bis - von - 2.0).abs() < 1e-9,
                "Rueckfall auf Pitch 1,0 -> 2,0 s, bei {p} kam {}",
                bis - von
            );
        }
    }

    /// Die Uhr des Hauses: erst das Gesamttempo, sonst der Sequenzer.
    #[test]
    fn die_zeitbasis_nimmt_das_gesamttempo_wenn_es_laeuft() {
        let s = zustand();
        // Ohne laufende Kopplung: der Sequenzer, Vorgabe 128.
        let (art, bpm) = s.loop_zeitbasis();
        assert_eq!(art, LoopbasisArt::Sequenzer);
        assert!((bpm - 128.0).abs() < 1e-9, "Vorgabe 128, nicht {bpm}");

        s.spiegle(|m| m.tempo_bpm = 126.0);
        let (art, bpm) = s.loop_zeitbasis();
        assert_eq!(art, LoopbasisArt::Gesamt);
        assert!((bpm - 126.0).abs() < 1e-9, "126, nicht {bpm}");

        // Und die Null schaltet zurueck - `tempo_bpm == 0` heisst "aus".
        s.spiegle(|m| m.tempo_bpm = 0.0);
        assert_eq!(s.loop_zeitbasis().0, LoopbasisArt::Sequenzer);
    }

    /// Jeder Kanal nimmt sein eigenes Tempo.
    ///
    /// Das ist der ganze Unterschied zum Master-Slot: Der braucht eine
    /// Rangfolge, weil an der Summe kein bestimmtes Deck haengt. Ein Insert
    /// im Kanalzug haengt an genau einem — und wenn Deck A auf 124 und
    /// Deck B auf 128 laeuft, muessen zwei verschiedene Zahlen herauskommen.
    #[test]
    fn jedes_kanal_echo_nimmt_das_tempo_seines_eigenen_decks() {
        let s = zustand();
        s.setze_beatgrid(DeckId::A, Some((0.0, 60.0 / 124.0)));
        s.setze_beatgrid(DeckId::B, Some((0.0, 60.0 / 128.0)));

        let (art_a, bpm_a) = s.echo_zeitbasis(DeckId::A);
        let (art_b, bpm_b) = s.echo_zeitbasis(DeckId::B);
        assert_eq!(art_a, LoopbasisArt::Grid);
        assert_eq!(art_b, LoopbasisArt::Grid);
        assert!((bpm_a - 124.0).abs() < 1e-9, "A auf 124, nicht {bpm_a}");
        assert!((bpm_b - 128.0).abs() < 1e-9, "B auf 128, nicht {bpm_b}");
        assert!(
            (bpm_a - bpm_b).abs() > 1.0,
            "zwei Decks, zwei Zahlen — sonst misst der Test nichts"
        );

        // Und die Zeit folgt: ein Achtel bei 124 ist laenger als bei 128.
        let zeit = |bpm: f64| crate::audio::dsp_sekunden_aus_beats(bpm, 0.5);
        assert!((zeit(bpm_a) - 60.0 / 124.0 * 0.5).abs() < 1e-9);
        assert!(zeit(bpm_a) > zeit(bpm_b));
    }

    /// Ein neues Tempo zieht die Zeit nach.
    ///
    /// Der Fall, den der Waechter aus `echotempo.rs` zehnmal je Sekunde prueft: eine
    /// neue Analyse, ein Tempo von Hand oder ein frisch geladener Track aendern das
    /// Grid — die Echozeit muss mitgehen.
    #[test]
    fn ein_neues_beatgrid_aendert_die_echozeit() {
        let s = zustand();
        s.setze_beatgrid(DeckId::A, Some((0.0, 60.0 / 120.0)));
        let vorher = s.echo_zeitbasis(DeckId::A).1;
        s.setze_beatgrid(DeckId::A, Some((0.0, 60.0 / 174.0)));
        let nachher = s.echo_zeitbasis(DeckId::A).1;
        assert!((vorher - 120.0).abs() < 1e-9, "120, nicht {vorher}");
        assert!((nachher - 174.0).abs() < 1e-9, "174, nicht {nachher}");
        let zeit = |bpm: f64| crate::audio::dsp_sekunden_aus_beats(bpm, 0.5);
        assert!(
            (zeit(vorher) - zeit(nachher)).abs() > 0.0001,
            "der Unterschied muss ueber der Schwelle des Waechters liegen"
        );
    }

    /// Ein Deck ohne Beatgrid faellt auf die benannte Zeitbasis zurueck — dieselbe
    /// wie die Beatloop, nie auf das Tempo des Nachbardecks: Das aenderte sich still,
    /// sobald dort jemand einen Track laedt, und im Kanalzug staende eine Zahl ohne
    /// Bezugsrahmen.
    #[test]
    fn ein_deck_ohne_grid_nimmt_die_benannte_zeitbasis() {
        let s = zustand();
        s.setze_beatgrid(DeckId::A, Some((0.0, 60.0 / 124.0)));
        s.setze_beatgrid(DeckId::B, None);

        // Ohne Gesamttempo: der Sequenzer, Vorgabe 128 — und ausdruecklich
        // nicht die 124 von Deck A.
        let (art, bpm) = s.echo_zeitbasis(DeckId::B);
        assert_eq!(art, LoopbasisArt::Sequenzer);
        assert!((bpm - 128.0).abs() < 1e-9, "128, nicht {bpm}");

        // Mit Gesamttempo: das Gesamttempo.
        s.spiegle(|m| m.tempo_bpm = 126.0);
        let (art, bpm) = s.echo_zeitbasis(DeckId::B);
        assert_eq!(art, LoopbasisArt::Gesamt);
        assert!((bpm - 126.0).abs() < 1e-9, "126, nicht {bpm}");

        // Kontrolle: Deck A behaelt sein Grid, auch wenn das Gesamttempo
        // laeuft. Sonst pruefte der Test nur, dass alle dasselbe bekommen.
        assert_eq!(s.echo_zeitbasis(DeckId::A).0, LoopbasisArt::Grid);
    }

    /// Der Waechter macht keine Bedienung platt.
    ///
    /// Er liest den Slot, rechnet, sendet und schreibt zurueck — und zwischen Lesen und
    /// Zurueckschreiben kann ein WebSocket-Handler auf einem anderen Strang den Slot
    /// veraendert haben. Deshalb setzt er nur Tempo und Bezug.
    #[test]
    fn der_waechter_setzt_nur_tempo_und_bezug() {
        use crate::server::protocol::{EffektWahl, KanalEffektBericht};
        let s = zustand();
        // Der Stand, den eine Hand gerade gesetzt hat.
        let bedient = KanalEffektBericht {
            typ: EffektWahl::Hall,
            umgangen: false,
            anteil: 0.42,
            beats: 2.0,
            laenge: 0.7,
            daempfung: 0.9,
            ..KanalEffektBericht::default()
        };
        s.setze_kanal_effekt(DeckId::A, bedient);

        s.setze_kanal_echo_tempo(DeckId::A, LoopbasisArt::Grid, 174.0);
        let danach = s.kanal_effekt(DeckId::A);
        assert!((danach.bpm - 174.0).abs() < 1e-9, "das Tempo geht durch");
        assert_eq!(danach.bpm_bezug, LoopbasisArt::Grid);
        assert_eq!(danach.typ, EffektWahl::Hall, "der Typ bleibt");
        assert!(!danach.umgangen, "der Schalter bleibt");
        assert!((danach.anteil - 0.42).abs() < 1e-6, "der Anteil bleibt");
        assert!((danach.beats - 2.0).abs() < 1e-9, "die Beats bleiben");
        assert!((danach.laenge - 0.7).abs() < 1e-6, "die Fahne bleibt");
        assert!((danach.daempfung - 0.9).abs() < 1e-6, "die Hoehen bleiben");

        // Kontrolle: Der ganze Bericht macht sie sehr wohl platt — sonst
        // pruefte der Test nur, dass Schreiben ueberhaupt wirkt.
        s.setze_kanal_effekt(DeckId::A, KanalEffektBericht::default());
        assert!(s.kanal_effekt(DeckId::A).umgangen, "und das ist der Grund");
    }

    /// Der Sequenzer bekommt das Zieltempo unveraendert — auch ganz ohne Deck.
    #[test]
    fn kopplung_gibt_dem_sequenzer_sein_tempo() {
        let s = zustand();
        let befehle = kopplungs_befehle(&s, 126.0).expect("ohne Deck gibt es nichts abzulehnen");
        assert_eq!(befehle.len(), 1, "ohne folgendes Deck bleibt genau einer");
        match befehle[0] {
            AudioBefehl::Seq(_, SeqBefehl::Bpm(bpm)) => assert!(
                (bpm - 126.0).abs() < 1e-9,
                "der Sequenzer bekommt 126, nicht {bpm}"
            ),
            ref anderes => panic!("erwartet SeqBpm, bekam {anderes:?}"),
        }
    }

    /// Ohne Beatgrid folgt ein Deck nicht — und es wird nichts geraten.
    ///
    /// Kontrolle im selben Test: Dasselbe Deck mit Beatgrid bekommt sehr wohl
    /// einen Befehl. Sonst bestuende der Test auch fuer eine Kopplung, die
    /// ueberhaupt kein Deck erreicht.
    #[test]
    fn kopplung_laesst_ein_deck_ohne_beatgrid_aus() {
        let s = zustand();
        s.setze_folgt_tempo(DeckId::A, true);
        s.setze_beatgrid(DeckId::A, None);

        let ohne = kopplungs_befehle(&s, 126.0).expect("kein Grid ist kein Fehler");
        assert!(
            pitches(&ohne).is_empty(),
            "ohne Beatgrid kein DeckPitch: {ohne:?}"
        );
        assert_eq!(
            kopplung_fuer(&s, DeckId::A, 126.0),
            Kopplung::Aussen,
            "und das Deck gilt als aussen stehend"
        );

        deck_mit_tempo(&s, DeckId::A, 124.0);
        let mit = kopplungs_befehle(&s, 126.0).expect("mit Grid geht es");
        assert_eq!(pitches(&mit).len(), 1, "mit Beatgrid folgt es: {mit:?}");
    }

    /// Ein Deck, das nicht folgt, bleibt in Ruhe — auch mit Beatgrid.
    #[test]
    fn kopplung_laesst_ein_deck_ohne_folge_schalter_in_ruhe() {
        let s = zustand();
        deck_mit_tempo(&s, DeckId::B, 128.0);
        let befehle = kopplungs_befehle(&s, 126.0).expect("nichts abzulehnen");
        assert!(
            pitches(&befehle).is_empty(),
            "ohne Folge-Schalter kein DeckPitch: {befehle:?}"
        );
    }

    /// Kontrolle im selben Test: Dasselbe Deck mit gesetztem Folge-Schalter
    /// bekommt sehr wohl einen `DeckPitch`. Ohne sie bestuende der Test auch
    /// fuer eine Kopplung, die ueberhaupt kein Deck erreicht.
    #[test]
    fn sync_allein_laesst_das_deck_bei_seinem_tempo() {
        let s = zustand();
        s.setze_sync_master(Some(DeckId::A));
        s.setze_sync_dauer(DeckId::B, true);
        deck_mit_tempo(&s, DeckId::A, 124.0);
        deck_mit_tempo(&s, DeckId::B, 128.0);

        let nur_sync = kopplungs_befehle(&s, 126.0).expect("nichts abzulehnen");
        assert!(
            pitches(&nur_sync).is_empty(),
            "Sync-Bezug allein ist kein Folgen mehr: {nur_sync:?}"
        );
        assert_eq!(
            nur_sync.len(),
            1,
            "genau der Sequenzer bleibt uebrig: {nur_sync:?}"
        );

        s.setze_folgt_tempo(DeckId::B, true);
        let mit_schalter = kopplungs_befehle(&s, 126.0).expect("nichts abzulehnen");
        let p = pitches(&mit_schalter);
        assert_eq!(
            p.len(),
            1,
            "nur das geschaltete Deck folgt: {mit_schalter:?}"
        );
        assert_eq!(p[0].0, DeckId::B, "und zwar genau B");
    }

    /// Der Schalter braucht keinen Sync: Ein Deck ohne jeden Sync-Bezug
    /// folgt dem Gesamttempo, sobald sein Schalter an ist.
    #[test]
    fn folge_schalter_wirkt_ohne_sync() {
        let s = zustand();
        deck_mit_tempo(&s, DeckId::A, 124.0);
        assert_eq!(s.sync_master(), None, "kein Tempogeber im Spiel");
        s.setze_folgt_tempo(DeckId::A, true);

        match kopplung_fuer(&s, DeckId::A, 126.0) {
            Kopplung::Faktor(f) => assert!(
                (f - 126.0 / 124.0).abs() < 1e-6,
                "auch ohne Sync gilt 126/124, nicht {f}"
            ),
            anderes => panic!("erwartet Faktor, bekam {anderes:?}"),
        }
    }

    /// Der Befehl setzt den Schalter, und der Statusbericht zeigt ihn.
    #[test]
    fn setze_deck_folgt_tempo_schaltet_und_meldet() {
        let s = zustand();
        assert!(
            !s.folgt_tempo(DeckId::A),
            "die Vorgabe ist aus - wer nichts anfasst, behaelt sein Tempo"
        );
        match antwort(
            &s,
            r#"{"type":"setDeckFolgtTempo","id":7,"deck":"a","an":true}"#,
        ) {
            Event::Ok { id } => assert_eq!(id, 7),
            anderes => panic!("erwartet Ok, bekam {anderes:?}"),
        }
        assert!(s.folgt_tempo(DeckId::A), "danach folgt Deck A");
        assert!(
            !s.folgt_tempo(DeckId::B),
            "und zwar nur A - der Schalter gilt je Deck"
        );

        match antwort(
            &s,
            r#"{"type":"setDeckFolgtTempo","id":8,"deck":"a","an":false}"#,
        ) {
            Event::Ok { .. } => {}
            anderes => panic!("erwartet Ok, bekam {anderes:?}"),
        }
        assert!(!s.folgt_tempo(DeckId::A), "und wieder aus");
    }

    /// Ein Ziel, das ein folgendes Deck nur mit mehr als ±50 % erreichte,
    /// wird abgelehnt und gemeldet — nicht still gekappt.
    #[test]
    fn kopplung_lehnt_ab_was_ausserhalb_der_pitchgrenze_liegt() {
        let s = zustand();
        s.setze_folgt_tempo(DeckId::A, true);
        // 60 BPM auf 200 waeren Faktor 3,33.
        deck_mit_tempo(&s, DeckId::A, 60.0);

        let meldung = kopplungs_befehle(&s, 200.0).expect_err("3,33 ist ausserhalb ±50 %");
        assert!(
            meldung.contains("Deck A") && meldung.contains("50"),
            "die Meldung sagt WELCHES Deck und WARUM: {meldung}"
        );
        // Und die Grenze liegt wirklich bei ±50 % und nicht irgendwo: 90 BPM
        // auf einem 60-BPM-Deck ist Faktor 1,5 und damit gerade noch drin.
        let gerade_noch = kopplungs_befehle(&s, 90.0).expect("Faktor 1,5 ist die Grenze selbst");
        assert_eq!(pitches(&gerade_noch).len(), 1, "1,5 geht noch durch");
    }

    /// Reihenfolge 1 — alle Folger aus, Gesamttempo 200, dann „Gesamt" an
    /// einem 124-BPM-Deck.
    #[test]
    fn folge_schalter_lehnt_unerreichbares_gesamttempo_ab() {
        let (s, mut lesegriff) = zustand_mit_ring(8);
        deck_mit_tempo(&s, DeckId::A, 124.0);
        // Die Kopplung laeuft schon: 200 / 124 = 1,61 und damit ueber 1,5.
        s.spiegle(|m| m.tempo_bpm = 200.0);

        match antwort(
            &s,
            r#"{"type":"setDeckFolgtTempo","id":11,"deck":"a","an":true}"#,
        ) {
            Event::Error { id, code, message } => {
                assert_eq!(id, Some(11));
                assert!(matches!(code, ErrorCode::BadRequest), "{code:?}");
                assert!(
                    message.contains("unerreichbar")
                        && message.contains("200")
                        && message.contains("124"),
                    "die Absage nennt das Wort, das Ziel und das Deck-Tempo: {message}"
                );
            }
            anderes => panic!("erwartet Error, bekam {anderes:?}"),
        }
        assert!(
            !s.folgt_tempo(DeckId::A),
            "und das Flag bleibt AUS - sonst behauptet der Deckkopf ein Folgen, das nicht stattfindet"
        );

        // Kontrolle im selben Test: ein ERREICHBARES Ziel wird angenommen.
        // Ohne sie bestuende dieser Test auch fuer einen Schalter, der gar
        // nichts mehr annimmt.
        s.spiegle(|m| m.tempo_bpm = 130.0);
        match antwort(
            &s,
            r#"{"type":"setDeckFolgtTempo","id":12,"deck":"a","an":true}"#,
        ) {
            Event::Ok { id } => assert_eq!(id, 12),
            anderes => panic!("130 / 124 ist erreichbar - erwartet Ok, bekam {anderes:?}"),
        }
        assert!(s.folgt_tempo(DeckId::A), "danach folgt Deck A wirklich");
        match naechster_audiobefehl(&mut lesegriff).expect("nachgezogener Pitch im Ring") {
            AudioBefehl::DeckPitch(DeckId::A, pitch) => assert!(
                (pitch - 130.0 / 124.0).abs() < 1e-12,
                "erreichbarer Zielpitch: {pitch}"
            ),
            anderes => panic!("falscher Kopplungsbefehl: {anderes:?}"),
        }
    }

    /// Reihenfolge 2 — das Deck folgt schon, dann wird das Gesamttempo auf
    /// einen unerreichbaren Wert gestellt.
    ///
    /// `setTempo` wird abgelehnt und nennt das Deck. Das Deck geht nicht bis an seine
    /// Grenze — ein Regler auf 200 und ein Deck auf 186 wären zwei Zahlen, von denen
    /// nur eine sichtbar ist.
    #[test]
    fn setze_tempo_lehnt_ab_wenn_ein_folgendes_deck_es_nicht_erreicht() {
        let s = zustand();
        deck_mit_tempo(&s, DeckId::A, 124.0);
        s.setze_folgt_tempo(DeckId::A, true);

        match antwort(&s, r#"{"type":"setTempo","id":21,"bpm":200}"#) {
            Event::Error { id, code, message } => {
                assert_eq!(id, Some(21));
                assert!(matches!(code, ErrorCode::BadRequest), "{code:?}");
                assert!(
                    message.contains("Deck A") && message.contains("unerreichbar"),
                    "die Absage sagt, WELCHES Deck es nicht kann: {message}"
                );
            }
            anderes => panic!("erwartet Error, bekam {anderes:?}"),
        }
        assert!(
            s.folgt_tempo(DeckId::A),
            "abgelehnt ist nicht abgeschaltet - der Schalter bleibt, wie der Mensch ihn gestellt hat"
        );
        assert_eq!(
            s.mischung().tempo_bpm,
            0.0,
            "und die gemeldete Kopplung bleibt aus - der Regler hat nichts zu zeigen"
        );

        // Kontrolle: Ein erreichbares Ziel kommt an dieser Pruefung vorbei.
        match antwort(&s, r#"{"type":"setTempo","id":22,"bpm":130}"#) {
            Event::Error { code, message, .. } => assert!(
                matches!(code, ErrorCode::KeinAudio),
                "130 / 124 ist erreichbar - es darf nur noch am Audiopfad scheitern: {code:?} {message}"
            ),
            anderes => panic!("erwartet KeinAudio, bekam {anderes:?}"),
        }
    }

    /// Der Bereich 60…200 wird geprueft, und die Null schaltet aus.
    #[test]
    fn setze_tempo_prueft_den_bereich_und_kennt_die_null() {
        let s = zustand();
        match antwort(&s, r#"{"type":"setTempo","id":3,"bpm":250}"#) {
            Event::Error { code, message, .. } => {
                assert!(matches!(code, ErrorCode::BadRequest), "badRequest");
                assert!(message.contains("60"), "die Grenze steht drin: {message}");
            }
            anderes => panic!("erwartet Error, bekam {anderes:?}"),
        }
        // Die Null ist kein Reglerwert, sondern der Ausschalter - sie darf
        // nicht an derselben Grenze scheitern.
        s.spiegle(|m| m.tempo_bpm = 126.0);
        match antwort(&s, r#"{"type":"setTempo","id":4,"bpm":0}"#) {
            Event::Ok { id } => assert_eq!(id, 4),
            anderes => panic!("erwartet Ok, bekam {anderes:?}"),
        }
        assert_eq!(
            s.mischung().tempo_bpm,
            0.0,
            "der Spiegel steht danach auf aus"
        );
    }

    /// Eine Datei, die es wirklich gibt und die trotzdem draussen liegt.
    ///
    /// Bei einer Datei, die es nicht gibt, scheitert `canonicalize()` schon in der
    /// ersten Zeile von `pfad_erlaubt`, und die Wurzelpruefung darunter kommt nie dran.
    #[test]
    fn pfadpruefung_weist_eine_existierende_datei_von_ausserhalb_ab() {
        let draussen = std::path::Path::new(if cfg!(windows) {
            r"C:\Windows\System32\drivers\etc\hosts"
        } else {
            "/etc/hosts"
        });
        assert!(
            draussen.exists(),
            "{draussen:?} muss es geben, sonst misst dieser Test dasselbe wie der Test darueber: nichts"
        );

        let ordner = crate::testordner::Testordner::neu("pfad-echt");
        let drinnen = ordner.join("eigen.wav");
        std::fs::write(&drinnen, b"nicht wirklich wav").expect("Testdatei");

        let s = zustand();
        s.erlaube_wurzel(ordner.to_path_buf());

        // Die abgelehnte Datei existiert - `canonicalize()` gelingt also, und abgelehnt
        // wird sie erst von der Wurzelpruefung.
        match pfad_erlaubt(draussen, &s) {
            Err(meldung) => assert_eq!(
                meldung, "Datei nicht lesbar",
                "dieselbe Meldung wie bei einer fehlenden Datei - sonst waere sie ein Existenz-Orakel"
            ),
            Ok(p) => panic!("{draussen:?} liegt ausserhalb jeder Wurzel, kam aber durch als {p:?}"),
        }

        assert!(
            pfad_erlaubt(&drinnen, &s).is_ok(),
            "die Kontrolle: eine echte Datei in einer erlaubten Wurzel muss durchkommen"
        );
        assert!(draussen.exists(), "die fremde Datei muss unangetastet sein");

        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Ein unendlicher oder unbestimmter Pegel kommt nicht durch.
    ///
    /// Ohne die Kontrolle bestuende der Test auch dann, wenn `pruefe` einfach alles
    /// ablehnte.
    #[test]
    fn ein_unendlicher_sequenzerpegel_kommt_nicht_durch() {
        for schlecht in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(
                pruefe(
                    schlecht,
                    MIN_GAIN_DB,
                    MAX_GAIN_DB,
                    "Sequenzer-Lautstärke",
                    "dB"
                )
                .is_err(),
                "{schlecht} kam durch"
            );
        }
        // Und ausserhalb des Bereichs ebenso.
        assert!(pruefe(MAX_GAIN_DB + 1.0, MIN_GAIN_DB, MAX_GAIN_DB, "x", "dB").is_err());
        assert!(pruefe(MIN_GAIN_DB - 1.0, MIN_GAIN_DB, MAX_GAIN_DB, "x", "dB").is_err());
        // Kontrolle: der Normalfall geht durch.
        assert!(pruefe(-6.0, MIN_GAIN_DB, MAX_GAIN_DB, "x", "dB").is_ok());
        assert!(pruefe(MIN_GAIN_DB, MIN_GAIN_DB, MAX_GAIN_DB, "x", "dB").is_ok());
        assert!(pruefe(MAX_GAIN_DB, MIN_GAIN_DB, MAX_GAIN_DB, "x", "dB").is_ok());
    }

    /// Ein Sequenzer-Tempo aus dem Nichts kommt nicht in den Spiegel.
    #[test]
    fn ein_unsinniges_tempo_kommt_nicht_in_den_spiegel() {
        let sp = crate::server::state::SeqSpiegel::neu();
        let vorher = sp.seq_bpm();
        for schlecht in [f64::NAN, f64::INFINITY, 0.0, -140.0] {
            sp.setze_seq_bpm(schlecht);
            assert_eq!(sp.seq_bpm(), vorher, "{schlecht} kam in den Spiegel");
        }
        // Kontrolle: ein gueltiges Tempo kommt sehr wohl an.
        sp.setze_seq_bpm(90.0);
        assert!((sp.seq_bpm() - 90.0).abs() < 1e-9);
    }
    #[test]
    fn schleife_und_heilsprung_scheitern_bei_restring_gemeinsam() {
        let (handle, mut ring) = crate::audio::AudioHandle::fuer_test(64);
        handle.ring_vollschreiben();
        assert!(ring.pop().is_ok());
        handle
            .schnitt_stand
            .pos
            .store(500, std::sync::atomic::Ordering::Relaxed);
        let mut s = super::super::state::SchnittSteuerung {
            epoche: 7,
            schleife: Some((10, 50)),
            ..Default::default()
        };
        assert!(!schnitt_schleife(&mut s, &handle, 100, 200));
        assert_eq!(s.epoche, 7);
        assert_eq!(s.schleife, Some((10, 50)));
        assert!(s.annahme.is_none());
        while let Some(befehl) = naechster_audiobefehl(&mut ring) {
            assert!(matches!(befehl, AudioBefehl::TestTon(false)));
        }
    }

    #[test]
    fn schleife_hinter_der_naht_nimmt_den_heilsprung_mit_an() {
        let (handle, mut ring) = crate::audio::AudioHandle::fuer_test(64);
        handle
            .schnitt_stand
            .pos
            .store(200, std::sync::atomic::Ordering::Relaxed);
        let mut s = super::super::state::SchnittSteuerung {
            epoche: 7,
            ..Default::default()
        };
        assert!(schnitt_schleife(&mut s, &handle, 100, 200));
        assert_eq!(s.epoche, 8);
        assert_eq!(s.schleife, Some((100, 200)));
        assert!(s.annahme.is_some());
        assert!(matches!(
            naechster_audiobefehl(&mut ring),
            Some(AudioBefehl::SchnittLoop(100, 200))
        ));
        assert!(matches!(
            naechster_audiobefehl(&mut ring),
            Some(AudioBefehl::SchnittSpringen(100, 8))
        ));
        assert!(naechster_audiobefehl(&mut ring).is_none());
    }

    #[test]
    fn schleife_vor_der_naht_braucht_keinen_sprung() {
        let (handle, mut ring) = crate::audio::AudioHandle::fuer_test(64);
        let mut s = super::super::state::SchnittSteuerung {
            epoche: 7,
            ..Default::default()
        };
        assert!(schnitt_schleife(&mut s, &handle, 100, 200));
        assert_eq!(s.epoche, 7);
        assert!(matches!(
            naechster_audiobefehl(&mut ring),
            Some(AudioBefehl::SchnittLoop(100, 200))
        ));
        assert!(naechster_audiobefehl(&mut ring).is_none());
    }

    // Gerätelos, aber durch `schnitt_transport` — denselben Weg wie ein
    // `schnittTransport` vom Draht —, an einem Ring, den der Test selbst füllt.

    fn zustand_b() -> (Arc<AppState>, rtrb::Consumer<AudioBefehl>) {
        let (state, ring) = zustand_mit_ring(64);
        {
            let mut s = state.schnitt.lock().unwrap();
            s.plan = Some(abschluss_leerer_plan(384_000, 96_000.0));
            s.frames = 384_000;
            s.je_takt = 96_000.0;
            s.schleife = Some((192_000, 288_000));
            s.epoche = 7;
        }
        (state, ring)
    }

    fn transport_b(state: &AppState, id: u32, aktion: SchnittAktion, takt: Option<f64>) -> Event {
        schnitt_transport(state, id, aktion, takt, None, None)
    }

    /// Schleife, gemerkter Scrub, Epoche, Epoche der letzten Annahme, Zahl der Pakete.
    type O10Spiegel = (
        Option<(u64, u64)>,
        Option<Option<(u64, u64)>>,
        u32,
        Option<u32>,
        u64,
    );

    fn spiegel_b(state: &AppState) -> O10Spiegel {
        let s = state.schnitt.lock().unwrap();
        (
            s.schleife,
            s.scrub_vorher,
            s.epoche,
            s.annahme.map(|a| a.epoche),
            s.pakete,
        )
    }

    fn ring_b(ring: &mut rtrb::Consumer<AudioBefehl>) -> Vec<AudioBefehl> {
        std::iter::from_fn(|| naechster_audiobefehl(ring)).collect()
    }

    fn vollschreiben_b(state: &AppState) {
        let audio = state.audio();
        audio.as_ref().unwrap().ring_vollschreiben();
    }

    fn abgelehnt_b(e: &Event) -> bool {
        matches!(
            e,
            Event::Error {
                code: ErrorCode::Ueberlastet,
                ..
            }
        )
    }

    #[test]
    fn scrub_freier_ring_ein_paket_und_rueckweg_mit_quittung() {
        let (state, mut ring) = zustand_b();
        // Takt 1 = Frame 96 000: Fenster 96 000..100 096, der Kopf am Zeiger.
        let e = transport_b(&state, 1, SchnittAktion::Scrub, Some(1.0));
        assert!(
            matches!(e, Event::SchnittAngenommen { id: 1, annahme } if annahme.epoche == 8),
            "{e:?}"
        );
        let b = ring_b(&mut ring);
        assert!(
            matches!(
                b.as_slice(),
                [
                    AudioBefehl::SchnittLoop(96_000, 100_096),
                    AudioBefehl::SchnittSpringen(96_000, 8),
                    AudioBefehl::SchnittPlay(true)
                ]
            ),
            "{b:?}"
        );
        assert_eq!(
            spiegel_b(&state),
            (
                Some((96_000, 100_096)),
                Some(Some((192_000, 288_000))),
                8,
                Some(8),
                1
            )
        );
        let e = transport_b(&state, 2, SchnittAktion::Scrub, Some(1.5));
        assert!(matches!(e, Event::SchnittAngenommen { id: 2, annahme } if annahme.epoche == 9));
        assert_eq!(ring_b(&mut ring).len(), 3);
        assert_eq!(
            spiegel_b(&state),
            (
                Some((144_000, 148_096)),
                Some(Some((192_000, 288_000))),
                9,
                Some(9),
                2
            )
        );
        // Loslassen bei Takt 1,5 — vor der Naht der alten Schleife: Pause,
        // Schleife zurück und Sprung an die Stelle, ein Paket.
        let e = transport_b(&state, 3, SchnittAktion::ScrubAus, Some(1.5));
        assert!(matches!(e, Event::SchnittAngenommen { id: 3, annahme } if annahme.epoche == 10));
        let b = ring_b(&mut ring);
        assert!(
            matches!(
                b.as_slice(),
                [
                    AudioBefehl::SchnittPlay(false),
                    AudioBefehl::SchnittLoop(192_000, 288_000),
                    AudioBefehl::SchnittSpringen(144_000, 10)
                ]
            ),
            "{b:?}"
        );
        assert_eq!(
            spiegel_b(&state),
            (Some((192_000, 288_000)), None, 10, Some(10), 3)
        );
        // Ein `scrubAus` aus dem Nichts sendet nichts — und quittiert mit `ok`,
        // nicht mit der Annahme des Pakets davor.
        let e = transport_b(&state, 4, SchnittAktion::ScrubAus, Some(3.5));
        assert!(matches!(e, Event::Ok { id: 4 }), "{e:?}");
        assert!(ring_b(&mut ring).is_empty());
        assert_eq!(
            spiegel_b(&state),
            (Some((192_000, 288_000)), None, 10, Some(10), 3)
        );
    }

    #[test]
    fn loslassen_hinter_der_naht_springt_an_den_schleifenanfang() {
        let (state, mut ring) = zustand_b();
        assert!(!abgelehnt_b(&transport_b(
            &state,
            1,
            SchnittAktion::Scrub,
            Some(3.5)
        )));
        ring_b(&mut ring);
        let e = transport_b(&state, 2, SchnittAktion::ScrubAus, Some(3.5));
        assert!(matches!(e, Event::SchnittAngenommen { .. }));
        let b = ring_b(&mut ring);
        assert!(
            matches!(
                b.as_slice(),
                [
                    AudioBefehl::SchnittPlay(false),
                    AudioBefehl::SchnittLoop(192_000, 288_000),
                    AudioBefehl::SchnittSpringen(192_000, 9)
                ]
            ),
            "{b:?}"
        );
        state.schnitt.lock().unwrap().schleife = None;
        assert!(!abgelehnt_b(&transport_b(
            &state,
            3,
            SchnittAktion::Scrub,
            Some(1.0)
        )));
        ring_b(&mut ring);
        assert!(!abgelehnt_b(&transport_b(
            &state,
            4,
            SchnittAktion::ScrubAus,
            Some(1.25)
        )));
        let b = ring_b(&mut ring);
        assert!(
            matches!(
                b.as_slice(),
                [
                    AudioBefehl::SchnittPlay(false),
                    AudioBefehl::SchnittLoopAus,
                    AudioBefehl::SchnittSpringen(120_000, 11)
                ]
            ),
            "{b:?}"
        );
        assert_eq!(spiegel_b(&state).0, None);
        assert_eq!(spiegel_b(&state).1, None);
    }

    /// Voller Ring und jeder Restring: Ein Scrub geht ganz oder gar nicht
    /// hinein. Abgelehnt ändert er nichts — keine Naht im Ring, kein gemerkter
    /// Scrub, keine Epoche, keine neue Annahme. Kontrolle ist derselbe Lauf:
    /// Bei genug Platz muss er angenommen werden, sonst misst die Schleife nichts.
    #[test]
    fn scrub_bei_vollem_und_restring_ganz_oder_gar_nicht() {
        let (state, mut ring) = zustand_b();
        vollschreiben_b(&state);
        let vorher = spiegel_b(&state);
        let mut abgelehnt = 0;
        let mut angenommen_bei = None;
        for frei in 0..64 {
            let e = transport_b(&state, 100 + frei, SchnittAktion::Scrub, Some(1.0));
            if abgelehnt_b(&e) {
                abgelehnt += 1;
                assert_eq!(
                    spiegel_b(&state),
                    vorher,
                    "Restring {frei}: halber Scrubzustand"
                );
                // Den Ring um einen Platz leeren; was herauskommt, ist Füllung.
                assert!(matches!(
                    ring.pop(),
                    Ok(AudioBefehl::TestTon(false) | AudioBefehl::Zeitmarke(_))
                ));
                continue;
            }
            assert!(
                matches!(e, Event::SchnittAngenommen { annahme, .. } if annahme.epoche == 8),
                "{e:?}"
            );
            angenommen_bei = Some(frei);
            break;
        }
        assert!(abgelehnt >= 3, "der volle Ring hat gar nicht abgelehnt");
        assert!(
            angenommen_bei.is_some(),
            "auch ein leerer werdender Ring nahm nie an"
        );
        let rest = ring_b(&mut ring);
        let fach: Vec<_> = rest
            .iter()
            .filter(|b| !matches!(b, AudioBefehl::TestTon(false)))
            .collect();
        assert!(
            matches!(
                fach.as_slice(),
                [
                    AudioBefehl::SchnittLoop(96_000, 100_096),
                    AudioBefehl::SchnittSpringen(96_000, 8),
                    AudioBefehl::SchnittPlay(true)
                ]
            ),
            "{fach:?}"
        );
        assert_eq!(
            spiegel_b(&state),
            (
                Some((96_000, 100_096)),
                Some(Some((192_000, 288_000))),
                8,
                Some(8),
                1
            )
        );
        // Danach hält ein `scrubAus` aus dem Nichts nichts an.
        let (state2, mut ring2) = zustand_b();
        vollschreiben_b(&state2);
        assert!(abgelehnt_b(&transport_b(
            &state2,
            1,
            SchnittAktion::Scrub,
            Some(1.0)
        )));
        ring_b(&mut ring2);
        assert!(matches!(
            transport_b(&state2, 2, SchnittAktion::ScrubAus, None),
            Event::Ok { id: 2 }
        ));
        assert!(
            ring_b(&mut ring2).is_empty(),
            "scrubAus nach abgelehntem Scrub hielt an"
        );
    }

    /// Das Loslassen bei vollem Ring.
    #[test]
    fn loslassen_bei_vollem_ring_bleibt_offen_und_wiederholt_sich() {
        let (state, mut ring) = zustand_b();
        assert!(!abgelehnt_b(&transport_b(
            &state,
            1,
            SchnittAktion::Scrub,
            Some(1.0)
        )));
        ring_b(&mut ring);
        let offen = spiegel_b(&state);
        vollschreiben_b(&state);
        let e = transport_b(&state, 2, SchnittAktion::ScrubAus, Some(1.0));
        assert!(abgelehnt_b(&e), "{e:?}");
        assert_eq!(spiegel_b(&state), offen, "halbes Loslassen");
        assert!(
            ring_b(&mut ring)
                .iter()
                .all(|b| matches!(b, AudioBefehl::TestTon(false))),
            "ein Teil des Loslassens lag im Ring"
        );
        let e = transport_b(&state, 3, SchnittAktion::ScrubAus, Some(1.0));
        assert!(matches!(e, Event::SchnittAngenommen { id: 3, .. }), "{e:?}");
        assert_eq!(
            spiegel_b(&state),
            (Some((192_000, 288_000)), None, 9, Some(9), 2)
        );
    }

    /// Stop als Paket, und ein offener Scrub endet mit ihm: Ohne `scrubAus`
    /// (ein MCP-Lauf, der nur `stop` schickt) bliebe sonst das 85-ms-Fenster
    /// die Schleife. Bei vollem Ring ändert Stop nichts.
    #[test]
    fn stop_beendet_offenen_scrub_als_ein_paket() {
        let (state, mut ring) = zustand_b();
        assert!(!abgelehnt_b(&transport_b(
            &state,
            1,
            SchnittAktion::Scrub,
            Some(1.0)
        )));
        ring_b(&mut ring);
        let offen = spiegel_b(&state);
        vollschreiben_b(&state);
        assert!(abgelehnt_b(&transport_b(
            &state,
            2,
            SchnittAktion::Stop,
            None
        )));
        assert_eq!(spiegel_b(&state), offen);
        ring_b(&mut ring);
        let e = transport_b(&state, 3, SchnittAktion::Stop, None);
        assert!(matches!(e, Event::SchnittAngenommen { id: 3, annahme } if annahme.epoche == 9));
        let b = ring_b(&mut ring);
        assert!(
            matches!(
                b.as_slice(),
                [
                    AudioBefehl::SchnittPlay(false),
                    AudioBefehl::SchnittLoop(192_000, 288_000),
                    AudioBefehl::SchnittSpringen(0, 9)
                ]
            ),
            "{b:?}"
        );
        assert_eq!(
            spiegel_b(&state),
            (Some((192_000, 288_000)), None, 9, Some(9), 2)
        );
        // Ohne offenen Scrub: nur Pause und Sprung, die Schleife bleibt.
        let e = transport_b(&state, 4, SchnittAktion::Stop, None);
        assert!(matches!(e, Event::SchnittAngenommen { id: 4, .. }));
        let b = ring_b(&mut ring);
        assert!(
            matches!(
                b.as_slice(),
                [
                    AudioBefehl::SchnittPlay(false),
                    AudioBefehl::SchnittSpringen(0, 10)
                ]
            ),
            "{b:?}"
        );
    }

    #[test]
    fn verbindungsplaetze_begrenzt_und_freigegeben() {
        let s = zustand();
        let grenze = super::drossel::MAX_VERBINDUNGEN;
        let plaetze: Vec<_> = std::thread::scope(|faeden| {
            let griffe: Vec<_> = (0..grenze + 8)
                .map(|_| faeden.spawn(|| s.verbindung_belegen(grenze)))
                .collect();
            griffe
                .into_iter()
                .filter_map(|g| g.join().unwrap())
                .collect()
        });
        assert_eq!(plaetze.len(), grenze, "genau die Grenze, auch gleichzeitig");
        assert_eq!(s.ws_verbindungen(), grenze);
        assert!(s.verbindung_belegen(grenze).is_none());
        drop(plaetze);
        assert_eq!(s.ws_verbindungen(), 0);
        assert!(s.verbindung_belegen(grenze).is_some());
        assert_eq!(s.ws_verbindungen(), 0, "der unbenannte Platz fiel sofort");
    }

    /// Entladen bei vollem Ring: abgelehnt, und die Fläche bleibt.
    #[test]
    fn entladen_ganz_oder_gar_nicht() {
        let (state, mut ring) = zustand_b();
        vollschreiben_b(&state);
        let e = schnitt_entladen(&state, 5);
        assert!(abgelehnt_b(&e), "{e:?}");
        {
            let s = state.schnitt.lock().unwrap();
            assert!(s.plan.is_some() && s.schleife == Some((192_000, 288_000)) && s.epoche == 7);
        }
        assert!(
            ring_b(&mut ring)
                .iter()
                .all(|b| matches!(b, AudioBefehl::TestTon(false)))
        );
        assert!(matches!(schnitt_entladen(&state, 6), Event::Ok { id: 6 }));
        let b = ring_b(&mut ring);
        assert!(
            matches!(
                b.as_slice(),
                [
                    AudioBefehl::SchnittPlay(false),
                    AudioBefehl::SchnittLoopAus,
                    AudioBefehl::SchnittSpringen(0, 8)
                ]
            ),
            "{b:?}"
        );
        let s = state.schnitt.lock().unwrap();
        assert!(s.plan.is_none() && s.schleife.is_none() && s.scrub_vorher.is_none());
    }

    fn abschluss_leerer_plan(frames: usize, je_takt: f64) -> Arc<crate::schnitt_renderer::Plan> {
        Arc::new(crate::schnitt_renderer::Plan::neu(
            crate::schnitt_spieler::Abspielliste {
                frames,
                je_takt,
                abtastrate: 48_000,
                clips: Vec::new(),
                ketten: Vec::new(),
                bahnen: Vec::new(),
            },
            Vec::new(),
        ))
    }
    #[test]
    fn schnitt_plan_master_ende_und_loop_kommen_bei_restring_nur_gemeinsam_an() {
        let (handle, mut ring) = crate::audio::AudioHandle::fuer_test(64);
        handle.ring_vollschreiben();
        assert!(ring.pop().is_ok());
        assert!(ring.pop().is_ok());
        let alt = abschluss_leerer_plan(384_000, 96_000.0);
        let neu = abschluss_leerer_plan(288_000, 96_000.0);
        let mut s = super::super::state::SchnittSteuerung {
            plan: Some(Arc::clone(&alt)),
            frames: 384_000,
            je_takt: 96_000.0,
            schleife: Some((192_000, 288_000)),
            scrub_vorher: Some(Some((96_000, 192_000))),
            ..Default::default()
        };
        let mut map = crate::projekt::TempoMap::constant(120.0);
        map.0.push(crate::projekt::zeit::TempoPoint {
            at: crate::projekt::MusicalTime::ticks(3840),
            bpm: 240.0,
        });
        let uhr = crate::projekt::schnittuhr::SchnittUhr::neu(120.0, Some(&map)).unwrap();
        assert!(!plan_einsetzen(
            &mut s,
            &handle,
            Arc::clone(&neu),
            288_000,
            -12.0,
            Some(0.0),
            Some(&uhr)
        ));
        assert!(Arc::ptr_eq(s.plan.as_ref().unwrap(), &alt));
        assert_eq!(s.frames, 384_000);
        assert_eq!(s.schleife, Some((192_000, 288_000)));
        assert_eq!(s.scrub_vorher, Some(Some((96_000, 192_000))));
        while let Some(befehl) = naechster_audiobefehl(&mut ring) {
            assert!(
                matches!(befehl, AudioBefehl::TestTon(false)),
                "Kein halber Plan im Ring: {befehl:?}"
            );
        }
        assert!(plan_einsetzen(
            &mut s,
            &handle,
            neu,
            288_000,
            -12.0,
            Some(0.0),
            Some(&uhr)
        ));
        assert_eq!(s.frames, 288_000);
        assert_eq!(s.schleife, Some((144_000, 192_000)));
        assert_eq!(s.scrub_vorher, Some(Some((96_000, 144_000))));
        assert!(matches!(
            naechster_audiobefehl(&mut ring),
            Some(AudioBefehl::SchnittSpringen(0, _))
        ));
        assert!(
            matches!(naechster_audiobefehl(&mut ring),Some(AudioBefehl::SchnittMasterDb(db)) if db == -12.0)
        );
        assert!(matches!(
            naechster_audiobefehl(&mut ring),
            Some(AudioBefehl::SchnittFrames(288_000))
        ));
        assert!(matches!(
            naechster_audiobefehl(&mut ring),
            Some(AudioBefehl::SchnittLoop(144_000, 192_000))
        ));
        assert!(naechster_audiobefehl(&mut ring).is_none());
    }
    #[test]
    fn neue_tempouhr_behaelt_musikalischen_abspielkopf_und_loop() {
        use std::sync::atomic::Ordering;
        let (handle, mut ring) = crate::audio::AudioHandle::fuer_test(64);
        handle.schnitt_stand.pos.store(240_000, Ordering::Relaxed);
        handle.schnitt_stand.laeuft.store(true, Ordering::Relaxed);
        let mut s = super::super::state::SchnittSteuerung {
            plan: Some(abschluss_leerer_plan(384_000, 96_000.0)),
            frames: 384_000,
            je_takt: 96_000.0,
            uhr: Some(Arc::new(
                crate::projekt::schnittuhr::SchnittUhr::neu(120.0, None).unwrap(),
            )),
            schleife: Some((192_000, 288_000)),
            ..Default::default()
        };
        let mut map = crate::projekt::TempoMap::constant(120.0);
        map.0.push(crate::projekt::zeit::TempoPoint {
            at: crate::projekt::MusicalTime::ticks(3840),
            bpm: 240.0,
        });
        let uhr = Arc::new(crate::projekt::schnittuhr::SchnittUhr::neu(120.0, Some(&map)).unwrap());
        assert!(plan_einsetzen(
            &mut s,
            &handle,
            abschluss_leerer_plan(240_000, 96_000.0),
            240_000,
            0.0,
            None,
            Some(&uhr)
        ));
        assert!(
            matches!(
                naechster_audiobefehl(&mut ring),
                Some(AudioBefehl::SchnittSpringen(168_000, _))
            ),
            "2,5 Takte sollen 3,5 Sekunden sein"
        );
        assert!(matches!(
            naechster_audiobefehl(&mut ring),
            Some(AudioBefehl::SchnittMasterDb(_))
        ));
        assert!(matches!(
            naechster_audiobefehl(&mut ring),
            Some(AudioBefehl::SchnittFrames(240_000))
        ));
        assert!(matches!(
            naechster_audiobefehl(&mut ring),
            Some(AudioBefehl::SchnittLoop(144_000, 192_000))
        ));
        s.uhr = Some(uhr);
        s.je_takt = 96_000.0;
        assert_eq!(s.takt_an_frame(168_000, 48_000), Some(2.5));
        assert_eq!(s.takt_an_frame(s.schleife.unwrap().0, 48_000), Some(2.0));
        assert_eq!(s.takt_an_frame(s.schleife.unwrap().1, 48_000), Some(3.0));
    }
    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn neuer_vollplan_liest_neue_generation_auch_bei_identischem_pfadspeicher() {
        let ordner = crate::testordner::Testordner::neu("schnitt-vollplan-generation");
        let pfad = ordner.join("a.wav");
        let ersatz = ordner.join("b.wav");
        schreibe_test_wav(&pfad, 44_100, 317.0);
        schreibe_test_wav(&ersatz, 44_100, 997.0);
        let (s, mut ring) = zustand_mit_ring(64);
        s.erlaube_wurzel(ordner.to_path_buf());
        let befehl = |id| {
            serde_json::from_value(serde_json::json!({"type":"schnittSpielen","id":id,"tempo":120.0,"clips":[
            {"pfad":pfad.to_string_lossy(),"startTakt":0.0,"laengeTakte":0.25,"dehnung":1.05}],"spuren":[],"masterDb":0.0})).unwrap()
        };
        let generation = s.neue_schnitt_generation();
        let antwort = spiele_schnitt(&s, befehl(100), generation).await;
        assert!(
            matches!(antwort, Event::SchnittBereit { .. }),
            "Erster voller Plan: {antwort:?}"
        );
        let alt = Arc::clone(s.schnitt.lock().unwrap().plan.as_ref().unwrap());
        while naechster_audiobefehl(&mut ring).is_some() {}
        std::fs::rename(&ersatz, &pfad).expect("Held-Original erlaubt Austausch des Namens");
        let generation = s.neue_schnitt_generation();
        let antwort = spiele_schnitt(&s, befehl(101), generation).await;
        assert!(
            matches!(antwort, Event::SchnittBereit { .. }),
            "Neuer voller Plan: {antwort:?}"
        );
        let neu = Arc::clone(s.schnitt.lock().unwrap().plan.as_ref().unwrap());
        let mut vorher = vec![0.0; 48_000];
        let mut nachher = vec![0.0; 48_000];
        let mut ka = crate::schnitt_kette::Ketten::neu(&alt.liste.ketten, 48_000, 24_000);
        let mut kb = crate::schnitt_kette::Ketten::neu(&neu.liste.ketten, 48_000, 24_000);
        crate::schnitt_spieler::rendere_fenster(&alt.liste, &alt.quellen, 0, &mut vorher, &mut ka);
        crate::schnitt_spieler::rendere_fenster(&neu.liste, &neu.quellen, 0, &mut nachher, &mut kb);
        assert!(vorher.iter().any(|v| v.abs() > 0.1));
        assert!(nachher.iter().any(|v| v.abs() > 0.1));
        assert!(
            vorher
                .iter()
                .zip(&nachher)
                .any(|(a, b)| (a - b).abs() > 0.3),
            "Der volle Folgerender darf nicht A wiederverwenden"
        );
        let original = crate::decode::lade_begrenzt(&pfad, 1024 * 1024).unwrap();
        let erwartetes_pcm = Arc::new(crate::schnitt_warp::dehne(&original, 1.05));
        let quellen: Vec<_> = neu
            .liste
            .clips
            .iter()
            .map(|c| crate::schnitt_spieler::Quelle::binde(c, Arc::clone(&erwartetes_pcm), 48_000))
            .collect();
        let mut erwartet = vec![0.0; 48_000];
        let mut k = crate::schnitt_kette::Ketten::neu(&neu.liste.ketten, 48_000, 24_000);
        crate::schnitt_spieler::rendere_fenster(&neu.liste, &quellen, 0, &mut erwartet, &mut k);
        assert_eq!(
            nachher, erwartet,
            "Tatsächliches PCM der neuen Fassungsquelle"
        );
    }

    #[tokio::test]
    async fn variable_tempouhr_teilt_original_warp_ohne_neue_pcm_nahte() {
        use crate::projekt::{MusicalTime, TempoMap, schnittuhr::SchnittUhr, zeit::TempoPoint};
        let ordner = crate::testordner::Testordner::neu("schnitt-variable-warp-nahte");
        let pfad = ordner.join("q.wav");
        schreibe_test_wav(&pfad, 176_400, 317.0);
        let (s, _ring) = zustand_mit_ring(64);
        s.erlaube_wurzel(ordner.to_path_buf());
        let mut map = TempoMap::constant(120.0);
        map.0.push(TempoPoint {
            at: MusicalTime::ticks(3840),
            bpm: 125.0,
        });
        let uhr = SchnittUhr::neu(120.0, Some(&map)).unwrap();
        let context: crate::schnitt_warp::WarpKontext =
            serde_json::from_value(serde_json::json!({"phaseTakt":0.0,"punkte":[
            {"quelleS":0.0,"takt":0.0},{"quelleS":2.0,"takt":1.0},{"quelleS":4.0,"takt":2.0}]}))
            .unwrap();
        let mapping = uhr.lokaler_warp(&context, 0.0, 0.0, 1.0).unwrap();
        let full: crate::server::protocol::SchnittClip = serde_json::from_value(
            serde_json::json!({"pfad":pfad.to_string_lossy(),"startTakt":0.0,
            "laengeTakte":2.0,"warpKontext":context,"tonhoeheHalbtoene":0.0}),
        )
        .unwrap();
        let parts=(0..8).map(|i|{let start=f64::from(i)*0.25;let mut context=context.clone();context.phase_takt=Some(start);
            serde_json::from_value(serde_json::json!({"pfad":pfad.to_string_lossy(),"startTakt":start,"laengeTakte":0.25,
            "quelleStartS":mapping.quellzeit(uhr.sekunden(start).unwrap()),"warpKontext":context,"tonhoeheHalbtoene":0.0})).unwrap()
        }).collect();
        let a = schnitt_auftrag(&uhr, vec![full], Vec::new(), 0.0, 48_000, &s).unwrap();
        let b = schnitt_auftrag(&uhr, parts, Vec::new(), 0.0, 48_000, &s).unwrap();
        assert_eq!(a.clips.len(), 1);
        assert_eq!(
            b.clips.len(),
            1,
            "Innere Splitkante ist keine neue Mikroblende"
        );
        let la = crate::schnitt_spieler::baue(&a).unwrap();
        let lb = crate::schnitt_spieler::baue(&b).unwrap();
        assert_eq!(la.frames, 188_160);
        assert_eq!(la.frames, lb.frames);
        let basis = schnitt_quellbasis(
            &s,
            pfad,
            1.0,
            Some(Arc::new(mapping)),
            s.schnitt_generation(),
        )
        .await
        .unwrap();
        let qa: Vec<_> = la
            .clips
            .iter()
            .map(|c| crate::schnitt_spieler::Quelle::binde_basis(c, basis.clone(), 48_000))
            .collect();
        let qb: Vec<_> = lb
            .clips
            .iter()
            .map(|c| crate::schnitt_spieler::Quelle::binde_basis(c, basis.clone(), 48_000))
            .collect();
        let mut pcm_a = vec![0.0; la.frames * 2];
        let mut pcm_b = vec![0.0; lb.frames * 2];
        let mut ka = crate::schnitt_kette::Ketten::neu(&la.ketten, 48_000, la.frames);
        let mut kb = crate::schnitt_kette::Ketten::neu(&lb.ketten, 48_000, lb.frames);
        crate::schnitt_spieler::rendere_fenster(&la, &qa, 0, &mut pcm_a, &mut ka);
        crate::schnitt_spieler::rendere_fenster(&lb, &qb, 0, &mut pcm_b, &mut kb);
        assert!(pcm_a.iter().any(|v| v.abs() > 0.1));
        assert_eq!(
            pcm_a, pcm_b,
            "Tatsächliches StereoPCM über acht Teilclips und einen Tempowechsel"
        );
        let old_scalar = schnitt_clip_vom_draht(
            serde_json::from_value(
                serde_json::json!({"pfad":"q.wav","startTakt":1.0,"laengeTakte":1.0}),
            )
            .unwrap(),
            PathBuf::from("q.wav"),
            120.0,
        )
        .unwrap();
        assert_ne!(
            a.clips[0].laenge_takte, 2.0,
            "Kontrolle: 120 BPM allein verfehlt das tatsächliche Dateiende"
        );
        assert_eq!(old_scalar.laenge_takte, 1.0);
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn geraetetausch_schnitt_verwirft_alten_plan_auch_bei_gleicher_rate() {
        let ordner = crate::testordner::Testordner::neu("schnitt-geraetetausch");
        let pfad = ordner.join("quelle.wav");
        schreibe_test_wav(&pfad, 20_000, 440.0);
        let (state, mut alter_ring) = zustand_mit_ring(64);
        state.erlaube_wurzel(ordner.to_path_buf());
        let befehl = |id| {
            serde_json::from_value(serde_json::json!({
                "type":"schnittSpielen", "id":id, "tempo":120.0,
                "clips":[{"pfad":pfad.to_string_lossy(),"startTakt":0.0,"laengeTakte":0.125}],
                "spuren":[],"masterDb":0.0
            }))
            .unwrap()
        };
        let alte_generation = state.neue_schnitt_generation();
        assert!(matches!(
            spiele_schnitt(&state, befehl(701), alte_generation).await,
            Event::SchnittBereit { .. }
        ));
        let (alter_stand, alte_rate) = {
            let audio = state.audio();
            let handle = audio.as_ref().unwrap();
            (Arc::clone(&handle.schnitt_stand), handle.abtastrate)
        };
        {
            let mut s = state.schnitt.lock().unwrap();
            assert!(s.renderer.is_some() && s.plan.is_some() && s.auftrag.is_some());
            assert!(!s.quellen.is_empty());
            s.schleife = Some((10, 20));
            s.scrub_vorher = Some(Some((30, 40)));
        }
        while alter_ring.pop().is_ok() {}
        let (neu, mut neuer_ring) = crate::audio::AudioHandle::fuer_test(64);
        assert_eq!(
            neu.abtastrate, alte_rate,
            "Gleiche Rate ist keine Geräteidentität"
        );
        let neuer_stand = Arc::clone(&neu.schnitt_stand);
        drop(state.tausche_audio(neu));
        {
            let audio = state.audio();
            let handle = audio.as_ref().unwrap();
            assert!(Arc::ptr_eq(&handle.schnitt_stand, &neuer_stand));
            assert!(!Arc::ptr_eq(&handle.schnitt_stand, &alter_stand));
            assert_ne!(
                state.schnitt_generation(),
                alte_generation,
                "Ein öffentliches neues Handle darf nie die alte Schnittgeneration tragen"
            );
            let s = state.schnitt.lock().unwrap();
            assert!(s.renderer.is_none() && s.plan.is_none() && s.auftrag.is_none());
            assert!(s.uhr.is_none() && s.quellen.is_empty());
            assert_eq!((s.epoche, s.frames), (0, 0));
            assert_eq!(s.je_takt, 0.0);
            assert!(s.schleife.is_none() && s.scrub_vorher.is_none());
        }
        assert!(matches!(
            spiele_schnitt(&state, befehl(702), alte_generation).await,
            Event::Error {
                code: ErrorCode::Verworfen,
                ..
            }
        ));
        assert!(
            neuer_ring.pop().is_err(),
            "Alter Abschluss darf nichts in neuen Ring senden"
        );
        let neue_generation = state.neue_schnitt_generation();
        assert!(matches!(
            spiele_schnitt(&state, befehl(703), neue_generation).await,
            Event::SchnittBereit { .. }
        ));
        assert!(
            neuer_ring.pop().is_ok(),
            "Neuer Auftrag muss am neuen Ring angenommen werden"
        );
        assert!(
            alter_ring.pop().is_err(),
            "Neuer Auftrag darf nicht zum alten Ring gehen"
        );
    }

    #[test]
    fn product_adapter_bestehende_regler_fx_pitch_und_keylock_bleiben_identisch() {
        use serde_json::json;
        let (normal_griff, mut normal_ring) =
            crate::audio::AudioHandle::fuer_reglermessung_test(512, 7);
        let (produkt_griff, mut produkt_ring) =
            crate::audio::AudioHandle::fuer_reglermessung_test(512, 7);
        let normal = baue_zustand(Some(normal_griff));
        let produkt = baue_zustand(Some(produkt_griff));
        normal.spiegle(|m| m.aktive_kanaele = 16);
        produkt.spiegle(|m| m.aktive_kanaele = 16);
        let mut palette = normalregler_palette();
        palette.extend([
            json!({"type":"setPitch","deck":"a","prozent":4.0}),
            json!({"type":"setKeylock","deck":"a","an":true}),
            json!({"type":"setXfadeSeite","deck":"a","seite":"a"}),
            json!({"type":"setEffekt","typ":"echo","send":0.3,"beats":0.5,"bpm":120.0,"laenge":0.4,"daempfung":0.3}),
            json!({"type":"setKanalEffekt","deck":"a","typ":"echo","umgangen":false,"anteil":0.3,"beats":0.5,"laenge":0.4,"daempfung":0.3}),
        ]);
        for (i, mut roh) in palette.into_iter().enumerate() {
            let id = i as u32 + 100;
            roh["id"] = json!(id);
            let alt: Command = serde_json::from_value(roh.clone()).unwrap();
            let neu: Command = serde_json::from_value(roh).unwrap();
            assert!(matches!(beantworte(&normal, alt), Event::Ok { .. }));
            assert!(matches!(
                beantworte_reglermessung(
                    &produkt,
                    Command::ReglerVerfolgt {
                        id,
                        stream_generation: 7,
                        regler: Box::new(neu)
                    },
                    81
                ),
                Event::ReglerAntwort {
                    angenommen: true,
                    quittung: Some(_),
                    ..
                }
            ));
            let alt = naechster_audiobefehl(&mut normal_ring).unwrap();
            let neu = naechster_audiobefehl(&mut produkt_ring).unwrap();
            assert_eq!(format!("{alt:?}"), format!("{neu:?}"));
            assert_eq!(
                serde_json::to_value(normal.mischung()).unwrap(),
                serde_json::to_value(produkt.mischung()).unwrap()
            );
        }
        // Queuefixture hat ausdrücklich noch kein Callbackterminal.
        assert!(
            produkt
                .audio()
                .as_ref()
                .unwrap()
                .reglerprodukt_holen_own(81)
                .is_empty()
        );
    }
    #[test]
    fn product_adapter_stream_id_fx_cas_und_nested_reject_senden_nichts() {
        use serde_json::json;
        let (griff, mut ring) = crate::audio::AudioHandle::fuer_reglermessung_test(64, 7);
        let s = baue_zustand(Some(griff));
        for (id, stream, child) in [
            (
                10,
                8,
                json!({"type":"setDeckGain","id":10,"deck":"a","gainDb":-3.0}),
            ),
            (
                11,
                7,
                json!({"type":"setDeckGain","id":12,"deck":"a","gainDb":-3.0}),
            ),
            (
                13,
                7,
                json!({"type":"setDeckGain","id":13,"deck":"a","gainDb":9.0}),
            ),
            (
                14,
                8,
                json!({"type":"setEffekt","id":14,"typ":"echo","send":0.3,"beats":0.5,"bpm":120.0,"laenge":0.4,"daempfung":0.3}),
            ),
            (
                15,
                8,
                json!({"type":"setKanalEffekt","id":15,"deck":"a","typ":"echo","anteil":0.3,"beats":0.5,"laenge":0.4,"daempfung":0.3}),
            ),
            (
                16,
                7,
                json!({"type":"reglerVerfolgt","id":16,"streamGeneration":7,"regler":{"type":"setDeckGain","id":16,"deck":"a","gainDb":-3.0}}),
            ),
        ] {
            let cmd = Command::ReglerVerfolgt {
                id,
                stream_generation: stream,
                regler: Box::new(serde_json::from_value(child).unwrap()),
            };
            assert!(matches!(
                beantworte_reglermessung(&s, cmd, 81),
                Event::ReglerAntwort {
                    angenommen: false,
                    quittung: None,
                    ..
                }
            ));
            assert!(ring.pop().is_err());
        }
    }

    fn normalregler_palette() -> Vec<serde_json::Value> {
        use serde_json::json;
        let mut palette = Vec::new();
        for deck in DeckId::alle() {
            for (typ, feld, wert) in [
                ("setDeckGain", "gainDb", -9.0),
                ("setDeckTrim", "gainDb", 3.0),
                ("setDeckSend", "wert", 0.25),
            ] {
                let mut j = json!({"type":typ,"deck":deck.kurz()});
                j[feld] = json!(wert);
                palette.push(j);
            }
            for band in ["low", "mid", "high"] {
                palette.push(json!({"type":"setEq","deck":deck.kurz(),"band":band,"wert":0.7,"isolator":true}));
            }
            palette
                .push(json!({"type":"setFilter","deck":deck.kurz(),"stellung":0.25,"guete":0.7}));
        }
        palette.extend([
            json!({"type":"setCrossfader","position":0.2,"kurve":"club","kurveWert":0.4,"cutIn":[0.1,0.2],"hamster":true}),
            json!({"type":"setMasterGain","gainDb":-3.0}),
            json!({"type":"setCueMix","wert":0.4}),json!({"type":"setCuePegel","gainDb":-6.0}),
            json!({"type":"setBoothPegel","gainDb":-12.0}),json!({"type":"setMicGain","gainDb":-18.0}),
            json!({"type":"setMasterFilter","stellung":-0.25,"guete":0.7,"typ":"sweep"}),
        ]);
        for band in ["low", "mid", "high"] {
            palette.push(json!({"type":"setMasterEq","band":band,"wert":0.65,"isolator":true}));
        }
        assert_eq!(palette.len(), crate::commands::SCHLUESSEL_ZAHL);
        palette
    }

    #[test]
    fn own_adapter_alle_122_keys_mic_und_normalisierung_bleiben_identisch() {
        let (normal_griff, mut normal_ring) =
            crate::audio::AudioHandle::fuer_reglermessung_test(512, 7);
        let (mess_griff, mut mess_ring) =
            crate::audio::AudioHandle::fuer_reglermessung_test(512, 7);
        let normal = baue_zustand(Some(normal_griff));
        let mess = baue_zustand(Some(mess_griff));
        normal.spiegle(|m| m.aktive_kanaele = 16);
        mess.spiegle(|m| m.aktive_kanaele = 16);
        assert!(matches!(
            beantworte_reglermessung(
                &mess,
                Command::ReglerMessungStart {
                    id: 1,
                    stream_generation: 7
                },
                81
            ),
            Event::Ok { id: 1 }
        ));
        let mut keys = std::collections::BTreeSet::new();
        for (i, mut roh) in normalregler_palette().into_iter().enumerate() {
            let id = i as u32 + 100;
            roh["id"] = serde_json::json!(id);
            let alt: Command = serde_json::from_value(roh.clone()).unwrap();
            let neu: Command = serde_json::from_value(roh).unwrap();
            assert!(matches!(beantworte(&normal, alt), Event::Ok { .. }));
            match beantworte_reglermessung(
                &mess,
                Command::ReglerGemessen {
                    id,
                    stream_generation: 7,
                    regler: Box::new(neu),
                },
                81,
            ) {
                Event::ReglerAntwort {
                    id: own,
                    sitzung: 81,
                    angenommen: true,
                    quittung: Some(q),
                    code: None,
                    ..
                } => {
                    assert_eq!(
                        (own, q.sitzung, q.auftrag, q.stream_generation),
                        (id, 81, id, 7)
                    );
                    assert!(keys.insert(q.schluessel));
                }
                antwort => panic!("fehlender eigener Beleg: {antwort:?}"),
            }
            let alt = naechster_audiobefehl(&mut normal_ring).unwrap();
            let neu = naechster_audiobefehl(&mut mess_ring).unwrap();
            assert_eq!(
                format!("{alt:?}"),
                format!("{neu:?}"),
                "Messung veraendert AudioBefehl"
            );
            assert_eq!(
                serde_json::to_value(normal.mischung()).unwrap(),
                serde_json::to_value(mess.mischung()).unwrap(),
                "Messung veraendert Normalisierung/Spiegel"
            );
        }
        assert_eq!(keys.len(), 122);
        assert_eq!(
            normal.mithoeren().db,
            mess.mithoeren().db,
            "Micwunsch bleibt identisch"
        );
        assert!(matches!(
            beantworte_reglermessung(
                &mess,
                Command::ReglerMessungEnde {
                    id: 2,
                    stream_generation: 7
                },
                81
            ),
            Event::Ok { .. }
        ));
        match beantworte_reglermessung(
            &mess,
            Command::ReglerMessungHolen {
                id: 3,
                stream_generation: 7,
            },
            81,
        ) {
            Event::ReglerMessung { bericht, .. } => {
                assert_eq!(bericht.zeilen.len(), 122);
                assert!(
                    bericht
                        .zeilen
                        .iter()
                        .all(|z| z.ende == crate::audio::ReglerEnde::Offen)
                );
            }
            antwort => panic!("Kein eigenes Abholergebnis {antwort:?}"),
        }
        // ClientAck am echten Sender ist ausdruecklich noch keine Callbackanwendung.
    }

    #[test]
    fn own_adapter_cas_validation_nested_owner_und_disconnect() {
        let (griff, mut ring) = crate::audio::AudioHandle::fuer_reglermessung_test(64, 7);
        let s = baue_zustand(Some(griff));
        assert!(matches!(
            beantworte_reglermessung(
                &s,
                Command::ReglerMessungStart {
                    id: 1,
                    stream_generation: 7
                },
                81
            ),
            Event::Ok { .. }
        ));
        for (id, stream, child) in [
            (
                10,
                8,
                serde_json::json!({"type":"setDeckGain","id":10,"deck":"a","gainDb":-3.0}),
            ),
            (
                11,
                7,
                serde_json::json!({"type":"setDeckGain","id":11,"deck":"a","gainDb":9.0}),
            ),
            (
                12,
                7,
                serde_json::json!({"type":"setDeckGain","id":13,"deck":"a","gainDb":-3.0}),
            ),
            (14, 7, serde_json::json!({"type":"stop","id":14,"deck":"a"})),
            (
                15,
                7,
                serde_json::json!({"type":"reglerMessungStart","id":15,"streamGeneration":7}),
            ),
            (
                16,
                8,
                serde_json::json!({"type":"setMicGain","id":16,"gainDb":-3.0}),
            ),
            (
                17,
                7,
                serde_json::json!({"type":"setMicGain","id":17,"gainDb":9.0}),
            ),
        ] {
            let cmd = Command::ReglerGemessen {
                id,
                stream_generation: stream,
                regler: Box::new(serde_json::from_value(child).unwrap()),
            };
            assert!(matches!(
                beantworte_reglermessung(&s, cmd, 81),
                Event::ReglerAntwort {
                    angenommen: false,
                    quittung: None,
                    ..
                }
            ));
            assert!(
                ring.pop().is_err(),
                "abgewiesener Umschlag darf nicht senden"
            );
        }
        assert!(matches!(
            beantworte_reglermessung(
                &s,
                Command::ReglerMessungHolen {
                    id: 20,
                    stream_generation: 7
                },
                82
            ),
            Event::Error {
                code: ErrorCode::Verworfen,
                ..
            }
        ));
        s.audio().as_ref().unwrap().reglermessung_abbruch_own(82);
        assert!(
            s.audio()
                .as_ref()
                .unwrap()
                .reglerbericht_own(81)
                .unwrap()
                .aktiv
        );
        s.audio().as_ref().unwrap().reglermessung_abbruch_own(81);
        let bericht = s.audio().as_ref().unwrap().reglerbericht_own(81).unwrap();
        assert!(bericht.abgebrochen);
        assert!(!bericht.aktiv);
        // Gleicher echter normale Sendepfad arbeitet nach Messabbruch weiter.
        assert!(matches!(
            beantworte(
                &s,
                serde_json::from_str(r#"{"type":"setDeckGain","id":21,"deck":"a","gainDb":-3.0}"#)
                    .unwrap()
            ),
            Event::Ok { .. }
        ));
        assert!(naechster_audiobefehl(&mut ring).is_some());
    }
}

/// `pruefstandFehler` mit `meldung` am Draht.
#[cfg(test)]
mod pruefstand_meldung_b {
    use super::tests::antwort;
    use super::*;
    use std::sync::atomic::Ordering;

    fn absage(ereignis: Event) -> String {
        match ereignis {
            Event::Error {
                code: ErrorCode::BadRequest,
                message,
                ..
            } => message,
            anderes => panic!("erwartet badRequest, bekam {anderes:?}"),
        }
    }

    /// Die Ablehnung der Echtzeitpriorität ist in einer stummen Engine auslösbar, geht durch den Melder des
    /// Hauptstroms und lässt den Neuaufbau-Grund unberührt. Kontrollfälle: dieselbe Meldung in einer lauten
    /// Engine, ein unbekannter Name, ein unbekannter Strom, `grund` und `meldung` zugleich, keins von beiden und
    /// `strom` mit `grund` werden abgewiesen und setzen nichts.
    #[test]
    fn pruefstandfehler_spielt_die_verweigerte_echtzeit_nach() {
        let (laut_griff, _ring_laut) = crate::audio::AudioHandle::fuer_test(16);
        let laut = AppState::mit_audio("127.0.0.1:0", Some(laut_griff), None, false).unwrap();
        let text = absage(antwort(
            &laut,
            r#"{"type":"pruefstandFehler","id":1,"meldung":"echtzeitVerweigert"}"#,
        ));
        assert!(text.contains("HADES_STUMM=1"), "{text}");
        assert!(
            !laut
                .audio()
                .as_ref()
                .unwrap()
                .telemetrie()
                .echtzeit_verweigert
                .load(Ordering::Acquire)
        );

        let (griff, _ring) = crate::audio::AudioHandle::fuer_test(16);
        let s = AppState::mit_audio("127.0.0.1:0", Some(griff), None, true).unwrap();
        let gesetzt = || {
            s.audio()
                .as_ref()
                .unwrap()
                .telemetrie()
                .echtzeit_verweigert
                .load(Ordering::Acquire)
        };
        for (json, erwartet) in [
            (
                r#"{"type":"pruefstandFehler","id":2,"meldung":"realtimeDenied"}"#,
                "keine bekannte Meldung",
            ),
            (
                r#"{"type":"pruefstandFehler","id":3,"meldung":"echtzeitVerweigert","strom":"master"}"#,
                "kein bekannter Strom",
            ),
            (
                r#"{"type":"pruefstandFehler","id":4,"grund":5,"meldung":"echtzeitVerweigert"}"#,
                "nicht beides",
            ),
            (
                r#"{"type":"pruefstandFehler","id":5}"#,
                "grund oder meldung",
            ),
            (
                r#"{"type":"pruefstandFehler","id":6,"grund":5,"strom":"cue"}"#,
                "strom gilt nur mit meldung",
            ),
            (
                r#"{"type":"pruefstandFehler","id":7,"meldung":"echtzeitVerweigert","strom":"booth"}"#,
                "kein Booth-Strom",
            ),
        ] {
            let text = absage(antwort(&s, json));
            assert!(text.contains(erwartet), "{json}: {text}");
            assert!(!gesetzt(), "eine Absage setzt nichts: {json}");
        }

        match antwort(
            &s,
            r#"{"type":"pruefstandFehler","id":8,"meldung":"echtzeitVerweigert"}"#,
        ) {
            Event::Ok { id } => assert_eq!(id, 8),
            anderes => panic!("erwartet ok, bekam {anderes:?}"),
        }
        let griff = s.audio();
        let handle = griff.as_ref().unwrap();
        assert!(
            handle
                .telemetrie()
                .echtzeit_verweigert
                .load(Ordering::Acquire)
        );
        assert_eq!(handle.geraeteprofil().echtzeit_verweigert, Some(true));
        assert_eq!(
            handle.telemetrie().neuaufbau_grund.load(Ordering::Relaxed),
            crate::audio::neuaufbaugrund::KEINER,
            "die Ablehnung verlangt keinen Neuaufbau"
        );
        drop(griff);

        assert!(matches!(
            antwort(&s, r#"{"type":"pruefstandFehler","id":9,"grund":5}"#),
            Event::Ok { id: 9 }
        ));
        assert_eq!(
            s.audio()
                .as_ref()
                .unwrap()
                .telemetrie()
                .neuaufbau_grund
                .load(Ordering::Relaxed),
            crate::audio::neuaufbaugrund::PRUEFSTAND
        );
    }
}
