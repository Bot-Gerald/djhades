//! Diagnoseablauf: eine Kennung über Adapter, Engine und Grafik.
//!
//! Ein Ring hält die letzten [`PLAETZE`] Einträge; `GET /diagnose?id=` liest die einer Kennung.
//!
//! Nach Zweck begrenzt: keine Abfrage (also kein Pfad, kein Token), kein Rumpf, keine
//! Audiodaten. Steuer- pfad, kein Audiozugriff; das Schloss ist kurz und nie über ein `await`
//! gehalten.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use axum::extract::{Query, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;

use super::AppState;

pub(super) const KOPF: &str = "x-hades-diagnose-id";
const PLAETZE: usize = 256;

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Eintrag {
    id: String,
    methode: String,
    route: String,
    status: u16,
    dauer_ms: u64,
    unix_ms: u64,
}

static RING: OnceLock<Mutex<VecDeque<Eintrag>>> = OnceLock::new();

fn ring() -> std::sync::MutexGuard<'static, VecDeque<Eintrag>> {
    RING.get_or_init(|| Mutex::new(VecDeque::with_capacity(PLAETZE)))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Eine Kennung, wie Adapter (`M-…`) und Grafik (`G-…`) sie vergeben: kurz, ASCII, ohne Pfad.
fn kennung_taugt(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn einreihen(r: &mut VecDeque<Eintrag>, eintrag: Eintrag) {
    while r.len() >= PLAETZE {
        r.pop_front();
    }
    r.push_back(eintrag);
}

fn merke(eintrag: Eintrag) {
    einreihen(&mut ring(), eintrag);
}

/// Zeichnet jede Anfrage auf, die eine Diagnosekennung trägt — oder deren Antwort eine trägt.
pub(super) async fn begleiten(anfrage: Request, weiter: Next) -> Response {
    let gefragt = anfrage
        .headers()
        .get(KOPF)
        .and_then(|v| v.to_str().ok())
        .filter(|v| kennung_taugt(v))
        .map(str::to_owned);
    let methode = anfrage.method().to_string();
    let route = anfrage.uri().path().to_owned();
    let start = Instant::now();
    let mut antwort = weiter.run(anfrage).await;
    let geantwortet = antwort
        .headers()
        .get(KOPF)
        .and_then(|v| v.to_str().ok())
        .filter(|v| kennung_taugt(v))
        .map(str::to_owned);
    let unix_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
    let dauer_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    for id in [gefragt.clone(), geantwortet]
        .into_iter()
        .flatten()
        .collect::<std::collections::BTreeSet<_>>()
    {
        merke(Eintrag {
            id,
            methode: methode.clone(),
            route: route.clone(),
            status: antwort.status().as_u16(),
            dauer_ms,
            unix_ms,
        });
    }
    // Die Kennung des Fragenden kommt zurück, wenn die Antwort keine eigene trägt.
    if let Some(id) = gefragt
        && !antwort.headers().contains_key(KOPF)
        && let Ok(wert) = HeaderValue::from_str(&id)
    {
        antwort.headers_mut().insert(KOPF, wert);
    }
    antwort
}

#[derive(Deserialize)]
pub(super) struct Anfrage {
    #[serde(default)]
    token: String,
    #[serde(default)]
    id: String,
}

/// `GET /diagnose?id=` — die Einträge einer Kennung, älteste zuerst.
pub(super) async fn lesen(
    State(state): State<Arc<AppState>>,
    Query(a): Query<Anfrage>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return (StatusCode::NOT_FOUND, "nicht gefunden").into_response();
    }
    if !kennung_taugt(&a.id) {
        return (
            StatusCode::BAD_REQUEST,
            "id braucht 1 bis 64 Zeichen aus A-Z, a-z, 0-9, - und _",
        )
            .into_response();
    }
    let eintraege: Vec<Eintrag> = ring().iter().filter(|e| e.id == a.id).cloned().collect();
    (
        [(header::CACHE_CONTROL, "no-store")],
        axum::Json(serde_json::json!({"id": a.id, "eintraege": eintraege, "plaetze": PLAETZE,
            "grenze": "Nur HTTP-Wege mit dieser Kennung und Grafikdiagnosen; Live-Befehle tragen ihre eigene Nummer."})),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn diagnose_haelt_kennung_route_und_status_ohne_abfrage_fest() {
        use axum::Router;
        use axum::routing::get;
        let app: Router = Router::new()
            .route(
                "/probe",
                get(|| async { (StatusCode::IM_A_TEAPOT, "kaputt") }),
            )
            .route(
                "/grafik",
                get(|| async { (StatusCode::UNPROCESSABLE_ENTITY, [(KOPF, "G-1-77")], "x") }),
            )
            .layer(axum::middleware::from_fn(begleiten));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let adresse = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let ruf = |pfad: &str, kopf: Option<&str>| {
            let mut text = format!("GET {pfad} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n");
            if let Some(k) = kopf {
                text.push_str(&format!("{KOPF}: {k}\r\n"));
            }
            text.push_str("\r\n");
            async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let mut s = tokio::net::TcpStream::connect(adresse).await.unwrap();
                s.write_all(text.as_bytes()).await.unwrap();
                let mut roh = String::new();
                s.read_to_string(&mut roh).await.unwrap();
                roh
            }
        };
        let antwort = ruf("/probe?pfad=C:/geheim.wav&token=abc", Some("M-9-1")).await;
        assert!(antwort.contains("418"), "{antwort}");
        assert!(
            antwort
                .to_lowercase()
                .contains("x-hades-diagnose-id: m-9-1")
        );
        ruf("/grafik", None).await;
        ruf("/probe", Some("../boese")).await;
        server.abort();
        let r = ring();
        let m: Vec<_> = r.iter().filter(|e| e.id == "M-9-1").collect();
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].route, "/probe", "keine Abfrage, kein Pfad, kein Token");
        assert_eq!(m[0].status, 418);
        assert!(r.iter().any(|e| e.id == "G-1-77" && e.status == 422));
        assert!(
            !r.iter().any(|e| e.id.contains("..")),
            "eine schlechte Kennung zählt nicht"
        );
    }

    /// Am eigenen Ring, nicht am geteilten: Parallele Tests sollen sich nicht verdrängen.
    #[test]
    fn der_ring_haelt_die_letzten_plaetze() {
        let mut r = VecDeque::new();
        for i in 0..PLAETZE + 3 {
            einreihen(
                &mut r,
                Eintrag {
                    id: format!("R-{i}"),
                    methode: "GET".into(),
                    route: "/r".into(),
                    status: 200,
                    dauer_ms: 0,
                    unix_ms: 0,
                },
            );
        }
        assert_eq!(r.len(), PLAETZE);
        assert!(!r.iter().any(|e| e.id == "R-0"), "der älteste fällt heraus");
        assert_eq!(r.back().unwrap().id, format!("R-{}", PLAETZE + 2));
    }
}
