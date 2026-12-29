//! `GET /beatgeraete`: der Katalog der Hades-Beatgeräte.
//!
//! Die Antwort ist `geraete::katalog_json()` selbst, keine Kopie. Schutz wie bei
//! den übrigen lesenden Routen: ohne Token dieselbe Absage wie ein unbekannter
//! Pfad.

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;

use super::AppState;
use crate::audio::geraete;

/// Eigene Presets: `GET /beatgeraet-presets`, `PUT`/`DELETE /beatgeraet-preset`.
pub(super) mod presets;

#[derive(Deserialize)]
pub(super) struct Anfrage {
    #[serde(default)]
    token: String,
}

pub(super) async fn katalog(
    State(state): State<Arc<AppState>>,
    Query(a): Query<Anfrage>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return (StatusCode::NOT_FOUND, "Katalog nicht lesbar").into_response();
    }
    katalog_antwort()
}

/// `GET /klangbaenke`: je Klangbank Nummer, Name, Zustand (`ruht`, `laedt`, `bereit`, `fehlt`) und der Satz
/// dazu. Rein lesend; lädt keine Bank.
pub(super) async fn klangbaenke(
    State(state): State<Arc<AppState>>,
    Query(a): Query<Anfrage>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return (StatusCode::NOT_FOUND, "Klangbänke nicht lesbar").into_response();
    }
    (
        [(header::CACHE_CONTROL, "no-store")],
        axum::Json(crate::audio::klangbank::als_json()),
    )
        .into_response()
}

/// Die Antwort ohne Token-Prüfung, damit sie ohne Zustand prüfbar ist.
/// `ETag` ist die Fassung des Katalogs; `no-store`, weil eine neue Engine einen
/// neuen Katalog bringen kann und ein Fenster nie mit einem alten rechnen soll.
fn katalog_antwort() -> Response {
    (
        [
            (header::CACHE_CONTROL, "no-store".to_string()),
            (header::ETAG, format!("\"{}\"", geraete::KATALOG_VERSION)),
        ],
        axum::Json(geraete::katalog_json()),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn der_katalog_kommt_mit_etag_und_ohne_zwischenspeicher() {
        let antwort = katalog_antwort();
        assert_eq!(antwort.status(), StatusCode::OK);
        assert_eq!(antwort.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(antwort.headers()[header::ETAG], "\"2\"");
        assert_eq!(antwort.headers()[header::CONTENT_TYPE], "application/json");
        let bytes = axum::body::to_bytes(antwort.into_body(), usize::MAX)
            .await
            .expect("Rumpf");
        let wert: serde_json::Value = serde_json::from_slice(&bytes).expect("JSON");
        // Die Vertragsdatei hält `der_katalog_ist_die_vertragsdatei` gleich.
        assert_eq!(
            wert,
            geraete::katalog_json(),
            "die Antwort ist der Katalog selbst"
        );
        assert_eq!(wert["version"], geraete::KATALOG_VERSION);
        let arten: Vec<&str> = wert["geraetearten"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["art"].as_str())
            .collect();
        assert_eq!(
            arten,
            [
                "analogdrums",
                "lightdrums",
                "acidbass",
                "monosynth",
                "clubdrums",
                "supersaw",
                "transitionfx",
                "choir",
                "strings",
                "brass",
                "guitar",
                "percussion",
                "keys",
                "wavetable",
                "tutti",
                "slicer",
                "stringbass",
                "phasesynth"
            ]
        );
    }
}
