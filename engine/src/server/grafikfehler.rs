//! Lokale Grafikdiagnosen im Steuerpfad, ohne Audiozugriff.
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use axum::extract::Request;
use axum::http::{HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

const HEADER: &str = "x-hades-diagnose-id";
static FOLGE: AtomicU64 = AtomicU64::new(1);
type Deckfehler = HashMap<crate::deck::DeckId, (u64, String, String)>;
static DECKFEHLER: OnceLock<Mutex<Deckfehler>> = OnceLock::new();
static PRUEFVERSUCHE: OnceLock<Mutex<HashMap<String, u8>>> = OnceLock::new();

fn kennung() -> String {
    format!(
        "G-{}-{}",
        std::process::id(),
        FOLGE.fetch_add(1, Ordering::Relaxed)
    )
}

pub(super) fn merke_deckfehler(
    deck: crate::deck::DeckId,
    generation: u64,
    fehler: &impl std::fmt::Display,
) {
    let id = kennung();
    tracing::warn!(diagnose_id = %id, ?deck, generation, %fehler, "Deck-Wellenform fehlgeschlagen");
    DECKFEHLER
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(
            deck,
            (
                generation,
                id,
                fehler.to_string().chars().take(300).collect(),
            ),
        );
}

pub(super) fn deckfehler(deck: crate::deck::DeckId, generation: u64) -> Option<Response> {
    let buch = DECKFEHLER
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (stand, id, grund) = buch.get(&deck)?;
    (*stand == generation).then(|| {
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            [(HEADER, id.clone())],
            format!("Wellenform konnte nicht vorbereitet werden: {grund}"),
        )
            .into_response()
    })
}

pub(super) fn deckfehler_entfernen(deck: crate::deck::DeckId, generation: u64) -> bool {
    let mut buch = DECKFEHLER
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if buch
        .get(&deck)
        .is_some_and(|(stand, _, _)| *stand == generation)
    {
        buch.remove(&deck);
        true
    } else {
        false
    }
}

fn grafikroute(pfad: &str) -> bool {
    pfad.starts_with("/wellenform/")
        || matches!(
            pfad,
            "/wellenform-datei" | "/wellen-ausschnitt" | "/wellen-samples" | "/spektrogramm"
        )
}

fn antwort_mit_diagnose(mut antwort: Response, pfad: &str) -> Response {
    if antwort.status().is_client_error() || antwort.status().is_server_error() {
        let id =
            antwort.headers().get(HEADER).cloned().unwrap_or_else(|| {
                HeaderValue::from_str(&kennung()).expect("ASCII-Diagnosekennung")
            });
        tracing::warn!(diagnose_id = ?id, route = pfad, status = %antwort.status(), "Grafikabruf fehlgeschlagen");
        antwort.headers_mut().insert(HEADER, id);
        antwort
            .headers_mut()
            .insert("cache-control", HeaderValue::from_static("no-store"));
    }
    antwort
}

/// Prueffehler nur in einer ausdruecklich isolierten, stummen Engine.
/// Keine URL-/Token-/Dateipfade im Diagnoselog.
pub(super) async fn begleiten(anfrage: Request, weiter: Next) -> Response {
    let pfad = anfrage.uri().path().to_owned();
    let pruefschluessel = anfrage.uri().to_string();
    if !grafikroute(&pfad) {
        return weiter.run(anfrage).await;
    }
    let isoliert = std::env::var("HADES_STUMM").as_deref() == Ok("1")
        && std::env::var("HADES_FENSTER").as_deref() == Ok("0")
        && std::env::var("HADES_ADDR")
            .is_ok_and(|s| s.starts_with("127.0.0.1:") && !s.ends_with(":7788"))
        && std::env::var_os("HADES_DATEN").is_some()
        && std::env::var_os("HADES_AUFNAHMEN").is_some();
    let prueffehler = isoliert
        && match std::env::var("HADES_PRUEF_GRAFIK").as_deref() {
            Ok("fehler") => true,
            Ok("dreimal") => {
                let mut buch = PRUEFVERSUCHE
                    .get_or_init(Mutex::default)
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let versuch = buch.entry(pruefschluessel).or_default();
                *versuch = versuch.saturating_add(1);
                *versuch <= 3
            }
            _ => false,
        };
    let antwort = if prueffehler {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "Simulierter Grafikfehler (Pruefschalter).",
        )
            .into_response()
    } else {
        weiter.run(anfrage).await
    };
    let antwort = antwort_mit_diagnose(antwort, &pfad);
    if isoliert
        && let Ok(wert) = std::env::var("HADES_PRUEF_GRAFIK_VERZOEGERUNG_MS")
        && let Ok(ms) = wert.parse::<u64>()
    {
        // Nach dem Handler warten: Der Koerper gehoert noch zum alten Track/Fenster.
        tokio::time::sleep(std::time::Duration::from_millis(ms.min(5_000))).await;
    }
    antwort
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nur_grafikrouten_bekommen_diagnosen() {
        for route in [
            "/wellenform/a",
            "/wellenform-datei",
            "/wellen-ausschnitt",
            "/wellen-samples",
            "/spektrogramm",
        ] {
            assert!(grafikroute(route));
        }
        assert!(!grafikroute("/ws"));
        assert!(!grafikroute("/projekt"));
    }

    #[test]
    fn fehlerkennung_bleibt_erhalten_erfolg_bleibt_unveraendert() {
        let fehler = antwort_mit_diagnose(
            (StatusCode::BAD_REQUEST, "kaputt").into_response(),
            "/wellen-samples",
        );
        let id = fehler.headers()[HEADER].clone();
        let erneut = antwort_mit_diagnose(fehler, "/wellen-samples");
        assert_eq!(erneut.headers()[HEADER], id);
        assert!(
            antwort_mit_diagnose("gut".into_response(), "/wellen-samples")
                .headers()
                .get(HEADER)
                .is_none()
        );
    }

    #[test]
    fn deckfehler_ist_generationsgebunden_und_nur_einmal_wiederholbar() {
        let deck = crate::deck::DeckId::A;
        merke_deckfehler(deck, u64::MAX, &"Prueffehler");
        let id = deckfehler(deck, u64::MAX).unwrap().headers()[HEADER].clone();
        assert_eq!(deckfehler(deck, u64::MAX).unwrap().headers()[HEADER], id);
        assert!(deckfehler(deck, u64::MAX - 1).is_none());
        assert!(!deckfehler_entfernen(deck, u64::MAX - 1));
        assert!(deckfehler_entfernen(deck, u64::MAX));
        assert!(!deckfehler_entfernen(deck, u64::MAX));
    }
}
