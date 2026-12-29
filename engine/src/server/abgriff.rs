//! `GET /abgriff`: die Bilder des Live-Abgriffs als WebSocket.
//!
//! Hinein gehen Textnachrichten, jede eine Wahl:
//!
//! ```text
//! {"quelle":"summe"}
//! {"quelle":"spur","seqDeck":"global","stimme":30,"bilder":30}
//! {"quelle":"deck","deck":"a"}
//! {"quelle":"ohneKick","seqDeck":"global"}
//! {"quelle":"studio"}
//! ```
//!
//! Heraus gehen Bilder fester Länge (Aufbau in `audio/abgriff/bild.rs`), nur die der eigenen Quelle und höchstens so
//! viele, wie verlangt. Jedes nennt seine Quelle: Wer auf derselben Verbindung eine andere wählt, erkennt daran das erste
//! Bild der neuen. Steht alles still — kein Ton, keine Stimme, kein Transport —, geht ein stilles Bild einmal hinaus und
//! danach nur noch jede halbe Sekunde; ebenso das leere Bild, solange keine Ausgabe läuft.

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use tokio::sync::watch;
use tracing::warn;

use super::state::AppState;
use super::ws::{WsQuery, pruefe_herkunft};
use crate::audio::MAX_STIMMEN;
use crate::audio::abgriff::{self, Abgriff, Bild, Bytefolge, Stelle, Zuschauer};
use crate::audio::klangbank;
use crate::deck::DeckId;

/// Bilder je Sekunde ohne eigene Angabe.
const BILDER: u32 = 30;

/// So oft geht ein Bild hinaus, wenn es nichts zu zeigen gibt.
const STILLE_ALLE: Duration = Duration::from_millis(500);

/// Nimmt der Empfänger so lange nichts ab, endet die Verbindung.
const SENDEFRIST: Duration = Duration::from_secs(5);

/// Eine Wahl ist ein Satz, kein Dokument.
const MAX_NACHRICHT: usize = 4096;

pub async fn upgrade(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<WsQuery>,
    ws: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    let Ok(ws) = ws else {
        return StatusCode::NO_CONTENT.into_response();
    };
    if let Err(grund) = pruefe_herkunft(&state, &headers, &query) {
        warn!(grund, "Live-Abgriff abgewiesen");
        return (StatusCode::FORBIDDEN, grund).into_response();
    }
    ws.max_message_size(MAX_NACHRICHT)
        .max_frame_size(MAX_NACHRICHT)
        .on_upgrade(move |socket| bediene(socket, state))
}

async fn bediene(mut socket: WebSocket, state: Arc<AppState>) {
    let mut blick = Blick::default();
    let mut pause = tokio::time::interval(STILLE_ALLE);
    loop {
        let antwort = tokio::select! {
            nachricht = socket.recv() => match nachricht {
                Some(Ok(Message::Text(text))) => match lies_wahl(&text) {
                    Ok(wahl) => {
                        blick.waehle(wahl);
                        wahl.weckt(klangbank::fasse_an);
                        None
                    }
                    Err(grund) => {
                        let absage = serde_json::json!({ "fehler": grund });
                        Some(Message::text(absage.to_string()))
                    }
                },
                None | Some(Err(_) | Ok(Message::Close(_))) => return,
                Some(Ok(_)) => None,
            },
            bild = blick.naechstes() => blick.nimm(&bild, Instant::now()).map(Message::Binary),
            _ = pause.tick() => {
                if let Some(wahl) = blick.wahl {
                    wahl.weckt(klangbank::bleibt_dran);
                }
                blick.stille().map(Message::Binary)
            }
        };
        // Nach jedem Ereignis: Die erste Wahl meldet an, ein Gerätewechsel meldet um.
        if !blick.melde_an(abgriff_der_ausgabe(&state)) {
            let voll = CloseFrame {
                code: 1013,
                reason: "zu viele Zuschauer am Live-Abgriff".into(),
            };
            sende(&mut socket, Message::Close(Some(voll))).await;
            return;
        }
        if let Some(antwort) = antwort
            && !sende(&mut socket, antwort).await
        {
            return;
        }
    }
}

async fn sende(socket: &mut WebSocket, nachricht: Message) -> bool {
    let gesendet = tokio::time::timeout(SENDEFRIST, socket.send(nachricht)).await;
    matches!(gesendet, Ok(Ok(())))
}

/// Der Abgriff der laufenden Ausgabe. Eigene Funktion, damit der Lesegriff nie über ein `await` lebt.
fn abgriff_der_ausgabe(state: &AppState) -> Option<Arc<Abgriff>> {
    state.audio().as_ref()?.abgriff().cloned()
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Wahl {
    stelle: Stelle,
    bilder: u32,
}

impl Wahl {
    /// Wer einer Spur zusieht, hat ihr Gerät, ihre Noten oder ihre Effekte offen: Ihre Klangbänke sind wach, bevor er die
    /// erste Taste drückt, und bleiben es, solange er hinsieht.
    fn weckt(self, wie: fn(usize, usize)) {
        if let Stelle::Spur { adresse, stimme } = self.stelle {
            // Hier heißt der globale Sequenzer 255, dort steht er vor den Decks (`Seqadresse::index`).
            let platz = match adresse {
                abgriff::GLOBAL => 0,
                deck => 1 + usize::from(deck),
            };
            wie(platz, usize::from(stimme));
        }
    }
}

/// Eine Wahl, wie sie auf dem Draht steht.
#[derive(Deserialize)]
struct Nachricht {
    #[serde(flatten)]
    quelle: Quelle,
    bilder: Option<f64>,
}

#[derive(Deserialize)]
#[serde(tag = "quelle", rename_all = "camelCase")]
enum Quelle {
    Summe,
    #[serde(rename_all = "camelCase")]
    Spur {
        seq_deck: Option<String>,
        stimme: u8,
    },
    Deck {
        deck: DeckId,
    },
    /// Alles, was durch den Clubfilter eines Sequenzers geht.
    #[serde(rename_all = "camelCase")]
    OhneKick {
        seq_deck: Option<String>,
    },
    /// Das Stück des Studios vor dem Hörpegel.
    Studio,
}

/// Die Adresse eines Sequenzers: `global` (auch ohne Angabe) oder ein Deck.
fn adresse(seq_deck: Option<&str>) -> Result<u8, String> {
    match seq_deck {
        None | Some("global") => Ok(abgriff::GLOBAL),
        Some(deck) => DeckId::von_kurz(deck)
            .map(|deck| deck.index() as u8)
            .ok_or_else(|| format!("unbekannter Sequenzer {deck:?}")),
    }
}

fn lies_wahl(text: &str) -> Result<Wahl, String> {
    let nachricht: Nachricht = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let stelle = match nachricht.quelle {
        Quelle::Summe => Stelle::Summe,
        Quelle::Studio => Stelle::Studio,
        Quelle::Deck { deck } => Stelle::Kanal(deck.index() as u8),
        Quelle::OhneKick { seq_deck } => Stelle::OhneKick(adresse(seq_deck.as_deref())?),
        Quelle::Spur { seq_deck, stimme } => {
            let adresse = adresse(seq_deck.as_deref())?;
            if usize::from(stimme) >= MAX_STIMMEN {
                return Err(format!(
                    "Stimme {stimme} gibt es nicht, gezählt wird von 0 bis {}",
                    MAX_STIMMEN - 1
                ));
            }
            Stelle::Spur { adresse, stimme }
        }
    };
    let bilder = nachricht.bilder.map_or(BILDER, |zahl| zahl as u32);
    Ok(Wahl {
        stelle,
        bilder: bilder.clamp(abgriff::BILDER_MIN, abgriff::BILDER_MAX),
    })
}

#[derive(Debug, Default)]
struct Blick {
    wahl: Option<Wahl>,
    /// Der Platz am Abgriff der laufenden Ausgabe.
    platz: Option<(Zuschauer, watch::Receiver<Bild>)>,
    faellig: Option<Instant>,
    /// Im letzten Bild bewegte sich nichts.
    still: bool,
    frisch: bool,
    nummer: u32,
    /// Bis wohin die letzte Hülle reichte ([`Feinspur::huelle`](abgriff::Feinspur::huelle)).
    gezeigt: f64,
}

impl Blick {
    /// Den Platz dazu gibt [`Self::melde_an`].
    fn waehle(&mut self, wahl: Wahl) {
        // Dieselbe Quelle mit neuer Rate schließt an, eine andere zählt für sich und zeigt sich auch still sofort.
        if self.wahl.is_none_or(|bisher| bisher.stelle != wahl.stelle) {
            self.gezeigt = 0.0;
            self.still = false;
        }
        self.wahl = Some(wahl);
        self.faellig = None;
    }

    /// Hält den Platz am Abgriff der laufenden Ausgabe, sobald es eine Wahl gibt. `false`: Alle Plätze sind belegt.
    fn melde_an(&mut self, abgriff: Option<Arc<Abgriff>>) -> bool {
        let Some(wahl) = self.wahl else {
            return true;
        };
        let Some(abgriff) = abgriff else {
            self.platz = None;
            return true;
        };
        if let Some((zuschauer, _)) = &self.platz
            && zuschauer.sieht(&abgriff, wahl.stelle, wahl.bilder)
        {
            return true;
        }
        // Erst der neue, dann geht der alte: Dieselbe Quelle behält so ihre Messstelle und ihr Bild. Ist alles belegt,
        // macht der eigene alte Platz den neuen frei.
        let neu = abgriff.zuschauen(wahl.stelle, wahl.bilder).or_else(|| {
            self.platz = None;
            abgriff.zuschauen(wahl.stelle, wahl.bilder)
        });
        self.platz = neu.map(|zuschauer| {
            let bilder = zuschauer.bilder();
            (zuschauer, bilder)
        });
        self.platz.is_some()
    }

    /// Das nächste Bild des Fadens. Ohne Platz kommt keines.
    async fn naechstes(&mut self) -> Bild {
        if let Some((_, bilder)) = &mut self.platz
            && bilder.changed().await.is_ok()
        {
            return *bilder.borrow_and_update();
        }
        std::future::pending().await
    }

    /// Was von einem Bild des Fadens auf die Leitung geht.
    fn nimm(&mut self, bild: &Bild, jetzt: Instant) -> Option<Bytes> {
        let wahl = self.wahl?;
        let takt = Duration::from_secs(1) / wahl.bilder;
        let faellig = self.faellig.unwrap_or(jetzt);
        // Die Messstelle kann eben erst umgestellt sein, dann kommt noch ein Bild ihrer alten Quelle. Und ein Viertel
        // Takt Spielraum: Der Faden wacht nie auf die Mikrosekunde genau auf.
        if bild.stelle != wahl.stelle || (!bild.lebt && self.still) || jetzt + takt / 4 < faellig {
            return None;
        }
        self.faellig = Some((faellig + takt).max(jetzt));
        self.still = !bild.lebt;
        self.frisch = true;
        let mut bytes = bild.bytes;
        self.gezeigt = bild.fein.huelle(&mut bytes, self.gezeigt, wahl.bilder);
        Some(self.nummeriert(bytes))
    }

    /// Das leere Bild nach einer halben Sekunde ohne eines. Sein Merker sagt, ob die eigene Quelle gemessen wird.
    fn stille(&mut self) -> Option<Bytes> {
        let wahl = self.wahl?;
        if std::mem::take(&mut self.frisch) {
            return None;
        }
        self.still = true;
        let merker = if self.platz.is_some() {
            abgriff::MERKER_GEWUENSCHT
        } else {
            0
        };
        Some(self.nummeriert(abgriff::stilles_bild(merker, wahl.stelle.kode())))
    }

    /// Gezählt wird je Verbindung, ab 1: Eine Lücke auf der Leitung ist dann eine Lücke in der Zahl.
    fn nummeriert(&mut self, mut bytes: Bytefolge) -> Bytes {
        self.nummer = self.nummer.wrapping_add(1);
        abgriff::nummeriere(&mut bytes, self.nummer);
        Bytes::copy_from_slice(&bytes)
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpStream};
    use std::sync::atomic::AtomicBool;

    use super::*;

    const LAUT: u8 = abgriff::MERKER_SIGNAL | abgriff::MERKER_GEWUENSCHT;
    const LEISE: u8 = abgriff::MERKER_GEWUENSCHT;

    #[test]
    fn eine_wahl_liest_sich_wie_die_oberflaeche_sie_schreibt() {
        let spur = |adresse, stimme| Stelle::Spur { adresse, stimme };
        for (text, stelle, bilder) in [
            (r#"{"quelle":"summe"}"#, Stelle::Summe, 30),
            (r#"{"quelle":"studio"}"#, Stelle::Studio, 30),
            (
                r#"{"quelle":"spur","seqDeck":"global","stimme":30,"bilder":45}"#,
                spur(abgriff::GLOBAL, 30),
                45,
            ),
            (
                r#"{"quelle":"spur","seqDeck":"p","stimme":63,"bilder":500}"#,
                spur(15, 63),
                60,
            ),
            (
                r#"{"bilder":-1,"stimme":0,"quelle":"spur"}"#,
                spur(abgriff::GLOBAL, 0),
                15,
            ),
            (r#"{"quelle":"deck","deck":"b"}"#, Stelle::Kanal(1), 30),
            (
                r#"{"quelle":"ohneKick","seqDeck":"global"}"#,
                Stelle::OhneKick(abgriff::GLOBAL),
                30,
            ),
            (
                r#"{"quelle":"ohneKick","seqDeck":"c"}"#,
                Stelle::OhneKick(2),
                30,
            ),
        ] {
            assert_eq!(lies_wahl(text), Ok(Wahl { stelle, bilder }), "{text}");
        }
        for unsinn in [
            "",
            "7",
            "{}",
            r#"{"quelle":"alles"}"#,
            r#"{"quelle":"deck"}"#,
            r#"{"quelle":"deck","deck":"q"}"#,
            r#"{"quelle":"spur"}"#,
            r#"{"quelle":"spur","seqDeck":"q","stimme":1}"#,
            r#"{"quelle":"spur","stimme":64}"#,
            r#"{"quelle":"spur","stimme":-1}"#,
            r#"{"quelle":"summe","bilder":"viele"}"#,
        ] {
            assert!(lies_wahl(unsinn).is_err(), "{unsinn}");
        }
    }

    /// Ein Abgriff, dessen Faden sofort endet: Die Bilder kommen aus dem Test.
    fn abgriff_ohne_faden() -> Arc<Abgriff> {
        let (_, leser) = abgriff::baue(48_000);
        abgriff::starte(leser, Arc::new(AtomicBool::new(true)), None).expect("Faden")
    }

    fn bild(stelle: Stelle, merker: u8) -> Bild {
        Bild {
            stelle,
            bytes: abgriff::stilles_bild(merker, stelle.kode()),
            fein: abgriff::Feinspur::LEER,
            lebt: merker & abgriff::MERKER_SIGNAL != 0,
        }
    }

    #[test]
    fn hinaus_geht_nur_das_eigene_und_stille_nur_einmal() {
        let abgriff = abgriff_ohne_faden();
        let eigene = Stelle::Kanal(0);
        let mut blick = Blick::default();
        assert!(blick.melde_an(Some(Arc::clone(&abgriff))));
        assert!(blick.platz.is_none(), "ohne Wahl kein Platz");
        assert!(blick.stille().is_none());
        blick.waehle(Wahl {
            stelle: eigene,
            bilder: 30,
        });
        assert!(blick.melde_an(Some(Arc::clone(&abgriff))));

        let start = Instant::now();
        let mut nimm = |stelle, merker, ms| {
            let bytes = blick.nimm(&bild(stelle, merker), start + Duration::from_millis(ms))?;
            Some((bytes[3], bytes[12]))
        };
        assert_eq!(nimm(Stelle::Kanal(1), LAUT, 0), None, "eine fremde Stelle");
        assert_eq!(nimm(eigene, LAUT, 0), Some((LAUT, 1)));
        assert_eq!(nimm(eigene, LAUT, 16), None, "zu früh für dreißig");
        assert_eq!(nimm(eigene, LAUT, 30), Some((LAUT, 2)));
        assert_eq!(nimm(eigene, LEISE, 70), Some((LEISE, 3)));
        assert_eq!(nimm(eigene, LEISE, 110), None, "Stille nur einmal");
        assert_eq!(nimm(eigene, LAUT, 111), Some((LAUT, 4)));

        let merker = |blick: &mut Blick| blick.stille().map(|bytes| bytes[3]);
        assert_eq!(merker(&mut blick), None, "eben ging eines hinaus");
        assert_eq!(merker(&mut blick), Some(LEISE));
        let _anderer = abgriff.zuschauen(Stelle::Kanal(1), 30);
        assert_eq!(merker(&mut blick), Some(LEISE), "ein anderer stört nicht");
        assert!(blick.melde_an(None));
        assert_eq!(merker(&mut blick), Some(0), "keine Ausgabe");
    }

    /// Bei laufendem Transport gehen auch stille Bilder im Takt hinaus: Eine Welle über dem Takt muss die Pause schreiben.
    #[test]
    fn eine_pause_im_lauf_ist_kein_standbild() {
        let mut blick = Blick::default();
        let stelle = Stelle::Kanal(0);
        blick.waehle(Wahl { stelle, bilder: 60 });
        let start = Instant::now();
        let pause = Bild {
            lebt: true,
            ..bild(stelle, LEISE)
        };
        for i in 0..5 {
            assert!(
                blick
                    .nimm(&pause, start + Duration::from_millis(17 * i))
                    .is_some()
            );
        }
    }

    /// Umwählen auf derselben Verbindung. Der alte Platz wird frei, das erste Bild der neuen Quelle geht sofort
    /// hinaus, auch wenn es still ist, und keines der alten mehr.
    #[test]
    fn umwaehlen_gibt_den_alten_platz_frei() {
        let abgriff = abgriff_ohne_faden();
        let mut blick = Blick::default();
        let start = Instant::now();
        for (i, stelle) in (0..40).map(|i| (i, Stelle::Kanal(i % 16))) {
            blick.waehle(Wahl { stelle, bilder: 60 });
            assert!(blick.melde_an(Some(Arc::clone(&abgriff))), "{i}");
            let alte = bild(Stelle::Kanal((i + 15) % 16), LAUT);
            assert!(blick.nimm(&alte, start).is_none(), "{i}");
            let bytes = blick.nimm(&bild(stelle, LEISE), start).expect("sofort");
            assert_eq!(bytes[1588..1592], stelle.kode().to_le_bytes());
        }
        // Alle Plätze voll, einer davon der eigene: Auch dann geht es.
        let voll: Vec<_> = (0..)
            .map_while(|s| {
                let spur = Stelle::Spur {
                    adresse: 0,
                    stimme: s,
                };
                abgriff.zuschauen(spur, 30)
            })
            .collect();
        assert_eq!(voll.len(), abgriff::PLAETZE - 1);
        blick.waehle(Wahl {
            stelle: Stelle::Summe,
            bilder: 60,
        });
        assert!(blick.melde_an(Some(Arc::clone(&abgriff))));
        let mut zweiter = Blick::default();
        zweiter.waehle(Wahl {
            stelle: Stelle::Kanal(3),
            bilder: 60,
        });
        assert!(!zweiter.melde_an(Some(abgriff)), "voll ist voll");
    }

    /// Der Faden rechnet so oft, wie der eiligste Zuschauer es verlangt; die anderen bekommen ihre eigene Rate.
    #[test]
    fn jede_verbindung_bekommt_ihre_rate() {
        let start = Instant::now();
        for (bilder, erwartet) in [(15, 14..=16), (30, 29..=31), (45, 44..=46), (60, 60..=60)] {
            let mut blick = Blick::default();
            blick.waehle(Wahl {
                stelle: Stelle::Summe,
                bilder,
            });
            let bild = bild(Stelle::Summe, LAUT);
            let gesendet = (0..60)
                .filter(|i| {
                    let jetzt = start + Duration::from_secs(1) * *i / 60;
                    blick.nimm(&bild, jetzt).is_some()
                })
                .count();
            assert!(erwartet.contains(&gesendet), "{bilder}: {gesendet}");
        }
    }

    #[test]
    fn eine_neue_rate_unterbricht_die_huelle_nicht() {
        let mut blick = Blick::default();
        let mut waehle = |stelle, bilder| {
            blick.waehle(Wahl { stelle, bilder });
            std::mem::replace(&mut blick.gezeigt, 7.0)
        };
        assert_eq!(waehle(Stelle::Summe, 30), 0.0);
        assert_eq!(waehle(Stelle::Summe, 60), 7.0);
        assert_eq!(waehle(Stelle::Kanal(0), 60), 0.0);
    }

    /// Schickt eine Anfrage und liest den Kopf der Antwort. Zurück kommen die Verbindung und die Statuszeile.
    fn frage(adresse: SocketAddr, ziel: &str, kopf: &str) -> (TcpStream, String) {
        let mut verbindung = TcpStream::connect(adresse).expect("verbinden");
        verbindung
            .set_read_timeout(Some(Duration::from_secs(20)))
            .expect("Zeitgrenze");
        write!(verbindung, "GET {ziel} HTTP/1.1\r\n{kopf}\r\n").expect("senden");
        let mut antwort = Vec::new();
        let mut byte = [0];
        while !antwort.ends_with(b"\r\n\r\n") {
            verbindung.read_exact(&mut byte).expect("ein ganzer Kopf");
            antwort.push(byte[0]);
        }
        let antwort = String::from_utf8(antwort).expect("der Kopf ist Text");
        let zeile = antwort.lines().next().unwrap_or_default().to_owned();
        (verbindung, zeile)
    }

    /// Am echten Router, über eine echte Verbindung: die Frage nach dem Weg, die Absagen und ein Bild.
    #[tokio::test]
    async fn der_weg_antwortet_und_schickt_bilder() {
        const HOST: &str = "127.0.0.1:7848";
        let state = AppState::mit_audio(HOST, None, None, true).unwrap();
        let ziel = format!("/abgriff?token={}", state.token);
        let lauscher = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ein freier Port");
        let adresse = lauscher.local_addr().expect("Adresse");
        let server =
            tokio::spawn(async move { axum::serve(lauscher, crate::server::router(state)).await });
        tokio::task::spawn_blocking(move || {
            let schlicht = format!("Host: {HOST}\r\n");
            let handschlag = format!(
                "{schlicht}Connection: Upgrade\r\nUpgrade: websocket\r\n\
                 Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n"
            );
            let eigen = format!("{handschlag}Origin: http://{HOST}\r\n");
            let fremd = format!("{handschlag}Origin: http://example.invalid\r\n");
            for (ziel, kopf, status) in [
                (ziel.as_str(), &schlicht, "204"),
                ("/abgriff", &schlicht, "204"),
                ("/abgriff-gibt-es-nicht", &schlicht, "404"),
                ("/abgriff?token=falsch", &eigen, "403"),
                (ziel.as_str(), &fremd, "403"),
                (ziel.as_str(), &handschlag, "403"),
            ] {
                let (_, zeile) = frage(adresse, ziel, kopf);
                assert_eq!(zeile.split(' ').nth(1), Some(status), "{ziel} {kopf}");
            }

            let (mut verbindung, zeile) = frage(adresse, &ziel, &eigen);
            assert_eq!(zeile.split(' ').nth(1), Some("101"));
            // Ein Textrahmen vom Client (RFC 6455, 5.2): maskiert, hier mit der Maske 0.
            let wahl = br#"{"quelle":"deck","deck":"a"}"#;
            let kopf = [0x81, 0x80 | wahl.len() as u8, 0, 0, 0, 0];
            verbindung.write_all(&kopf).expect("Rahmen");
            verbindung.write_all(wahl).expect("Wahl");
            // Ohne Ausgabe kommt das leere Bild: ein Binärrahmen mit 1720 Byte, kein Merker, Nummer 1, die Quelle.
            let mut rahmen = [0; 4 + 1720];
            verbindung.read_exact(&mut rahmen).expect("ein Bild");
            assert_eq!(rahmen[..4], [0x82, 126, 0x06, 0xB8]);
            assert_eq!(rahmen[4..8], *b"HA\x07\x00");
            assert_eq!(rahmen[16..20], [1, 0, 0, 0]);
            assert_eq!(rahmen[4 + 1588..][..4], [0, 0, 2, 0]);
        })
        .await
        .expect("die Anfragen laufen durch");
        server.abort();
    }
}
