//! Benannte Anordnungen und Pinnwand im Datenordner sichern.
//!
//! Steuer-Pfad. Dateizugriff in einem Blockier-Faden von tokio — nichts davon im Callback.
//!
//! Eine Datei, ausdrücklich geschrieben. `<HADES_DATEN>/anordnungen.json`, nur auf den Griff „Im Datenordner
//! sichern“ hin.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};

use super::state::AppState;

/// Die Fassung der Hülle. Eine Datei mit höherer Version wird nicht still gelesen (sie käme von einer neueren
/// Engine); eine ohne Version gilt als beschädigt.
pub const VERSION: u64 = 1;

/// Der Dateiname im Datenordner.
const DATEI: &str = "anordnungen.json";

/// Mehr als das nimmt die Route nicht an. Zwölf Layouts der Oberfläche mit sechzehn Decks sind rund 60 KiB;
/// die Grenze lässt das Dreissigfache, ohne einen Fehlgriff den Datenordner füllen zu lassen.
const MAX_BYTES: usize = 2 * 1024 * 1024;

/// Höchstens so viele Layouts. Die Oberfläche hält zwölf (`MAX_LAYOUTS` in `panels.js`); die Hülle prüft nur eine
/// Obergrenze, damit eine spätere Oberfläche mehr halten darf, ohne die Engine zu ändern.
const MAX_LAYOUTS: usize = 64;

/// Längster Name in Zeichen (die Oberfläche kürzt auf 24).
const MAX_NAME: usize = 48;

/// Wo die Datei liegt: `daten/anordnungen.json`, mit `HADES_DATEN` umstellbar (wie Pulte und Muster).
pub fn datei() -> PathBuf {
    crate::orte::daten().join(DATEI)
}

/// Der Fehler einer Prüfung: der Status für den Draht und ein ganzer Satz.
type Absage = (StatusCode, String);

/// Prüft die Hülle eines Archivs und gibt die Zahl der Layouts zurück. `aus_datei` unterscheidet nur den Satz.
///
/// Nur gelesen, nie umgebaut: `serde_json` ordnet die Schlüssel eines `Map` ohne das Feature `preserve_order`
/// alphabetisch, und ein neu geschriebenes Dokument gäbe Blatt, Plätze und Archiv in anderer Reihenfolge zurück,
/// als die Oberfläche sie gesichert hat.
fn pruefen(wert: &Value, aus_datei: bool) -> Result<usize, Absage> {
    let wo = if aus_datei {
        "Die gesicherten Anordnungen"
    } else {
        "Die Anordnungen"
    };
    let Value::Object(obj) = wert else {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("{wo} sind kein JSON-Objekt"),
        ));
    };
    let version = match obj.get("version") {
        Some(Value::Number(n)) => n.as_u64().unwrap_or(0),
        _ => 0,
    };
    if version == 0 {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("{wo} nennen keine Version"),
        ));
    }
    if version > VERSION {
        return Err((
            StatusCode::CONFLICT,
            format!(
                "{wo} sind Version {version} — diese Engine liest bis Version {VERSION} und lässt die Datei unberührt"
            ),
        ));
    }
    let Some(Value::Object(layouts)) = obj.get("layouts") else {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("{wo} tragen kein Feld „layouts“ mit einem Objekt"),
        ));
    };
    if layouts.len() > MAX_LAYOUTS {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "{wo} tragen {} Layouts — höchstens {MAX_LAYOUTS}",
                layouts.len()
            ),
        ));
    }
    for (name, layout) in layouts {
        let zeichen = name.chars().count();
        if name.trim().is_empty() || zeichen > MAX_NAME || name.chars().any(char::is_control) {
            return Err((
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("{wo} tragen einen leeren, zu langen oder unlesbaren Namen"),
            ));
        }
        if !layout.is_object() {
            return Err((
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("Das Layout „{name}“ ist kein Objekt"),
            ));
        }
    }
    match obj.get("pinnwand") {
        None | Some(Value::Null) | Some(Value::Object(_)) => {}
        Some(_) => {
            return Err((
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("{wo} tragen eine Pinnwand, die kein Objekt ist"),
            ));
        }
    }
    Ok(layouts.len())
}

/// Liest und prüft die Datei — ohne etwas zu ändern — und gibt ihren Text zurück (ohne BOM).
fn lies(pfad: &Path) -> Result<String, Absage> {
    let roh = match std::fs::read_to_string(pfad) {
        Ok(roh) => roh,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err((
                StatusCode::NOT_FOUND,
                "Im Datenordner liegen noch keine gesicherten Anordnungen".to_string(),
            ));
        }
        Err(e) => {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Die gesicherten Anordnungen sind nicht lesbar: {e}"),
            ));
        }
    };
    // Ein Byte-Order-Mark (Notepad, PowerShell 5.1) lässt serde_json die ganze Datei abweisen.
    let sauber = roh.strip_prefix('\u{feff}').unwrap_or(&roh);
    let wert: Value = serde_json::from_str(sauber).map_err(|e| {
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("Die gesicherten Anordnungen sind beschädigt und wurden nicht gelesen: {e}"),
        )
    })?;
    pruefen(&wert, true)?;
    Ok(sauber.to_string())
}

/// Schreibt atomar: eine Nebendatei mit eindeutigem Namen im selben Ordner, dann umbenannt (ersetzt die alte).
fn schreibe_atomar(pfad: &Path, inhalt: &str) -> Result<(), String> {
    static LAUFNUMMER: AtomicU64 = AtomicU64::new(0);
    let ordner = pfad.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(ordner).map_err(|e| format!("Datenordner nicht anlegbar: {e}"))?;
    let n = LAUFNUMMER.fetch_add(1, Ordering::Relaxed);
    let vorlaeufig = ordner.join(format!("{DATEI}.{}-{n}.tmp", std::process::id()));
    std::fs::write(&vorlaeufig, inhalt).map_err(|e| {
        let _ = std::fs::remove_file(&vorlaeufig);
        format!("nicht schreibbar: {e}")
    })?;
    std::fs::rename(&vorlaeufig, pfad).map_err(|e| {
        let _ = std::fs::remove_file(&vorlaeufig);
        format!("nicht umbenennbar: {e}")
    })
}

/// Prüft eine angebotene Sicherung, stempelt sie und schreibt sie. Gibt die Quittung zurück.
fn sichere(pfad: &Path, koerper: &str, jetzt_ms: u64) -> Result<Value, Absage> {
    if koerper.len() > MAX_BYTES {
        return Err((
            StatusCode::PAYLOAD_TOO_LARGE,
            format!(
                "Die Anordnungen sind {} Bytes gross — höchstens {MAX_BYTES}",
                koerper.len()
            ),
        ));
    }
    let wert: Value = serde_json::from_str(koerper).map_err(|e| {
        (
            StatusCode::BAD_REQUEST,
            format!("Die Anordnungen sind kein lesbares JSON: {e}"),
        )
    })?;
    let anzahl = pruefen(&wert, false)?;
    if wert.get("gesichert").is_some() {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            "Das Feld „gesichert“ setzt die Engine, nicht der Client".to_string(),
        ));
    }
    // Die Engine stempelt, nicht der Client: Die Uhr des Datenordners ist die der Engine. Der Stempel wird vor den
    // Text des Clients gesetzt, der sonst Zeichen für Zeichen bleibt (Grund an `pruefen`).
    let rest = koerper.trim_start();
    let Some(rest) = rest.strip_prefix('{') else {
        return Err((
            StatusCode::BAD_REQUEST,
            "Die Anordnungen beginnen nicht mit einem Objekt".to_string(),
        ));
    };
    let text = format!("{{\"gesichert\":{jetzt_ms},{rest}");
    schreibe_atomar(pfad, &text).map_err(|grund| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Die Anordnungen wurden nicht gesichert: {grund}"),
        )
    })?;
    Ok(json!({ "gesichert": jetzt_ms, "layouts": anzahl, "bytes": text.len() }))
}

fn jetzt_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[derive(Deserialize)]
pub(super) struct Anfrage {
    #[serde(default)]
    token: String,
}

fn antwort(ergebnis: Result<Value, Absage>) -> Response {
    match ergebnis {
        Ok(wert) => ([(header::CACHE_CONTROL, "no-store")], axum::Json(wert)).into_response(),
        Err((status, satz)) => (status, satz).into_response(),
    }
}

/// `GET /anordnungen?token=…` — die gesicherte Datei, geprüft; 404 mit einem Satz, solange nichts gesichert ist.
pub(super) async fn lesen(
    State(state): State<Arc<AppState>>,
    Query(a): Query<Anfrage>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let pfad = datei();
    let ergebnis = tokio::task::spawn_blocking(move || lies(&pfad))
        .await
        .unwrap_or_else(|e| Err((StatusCode::INTERNAL_SERVER_ERROR, e.to_string())));
    match ergebnis {
        Ok(text) => (
            [
                (header::CACHE_CONTROL, "no-store"),
                (header::CONTENT_TYPE, "application/json; charset=utf-8"),
            ],
            text,
        )
            .into_response(),
        Err((status, satz)) => (status, satz).into_response(),
    }
}

/// `PUT /anordnungen?token=…` — sichert das ganze Archiv samt Pinnwand; ersetzt die vorige Datei atomar.
pub(super) async fn schreiben(
    State(state): State<Arc<AppState>>,
    Query(a): Query<Anfrage>,
    koerper: String,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let pfad = datei();
    let ergebnis = tokio::task::spawn_blocking(move || sichere(&pfad, &koerper, jetzt_ms()))
        .await
        .unwrap_or_else(|e| Err((StatusCode::INTERNAL_SERVER_ERROR, e.to_string())));
    antwort(ergebnis)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Map;

    fn ordner(name: &str) -> PathBuf {
        let o =
            std::env::temp_dir().join(format!("hades-anordnungen-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&o);
        std::fs::create_dir_all(&o).expect("Testordner");
        o
    }

    fn archiv() -> String {
        json!({
            "version": 1,
            "layouts": {
                "Auflegen": { "fassung": 2, "blatt": { "zeilen": [1] }, "decks": ["a", "b"], "pultVorlage": "727" },
                "Alt": { "modus": "raster", "sichtbar": { "mixer": true } }
            },
            "pinnwand": { "v": 1, "karten": [ { "pfad": "x.wav", "name": "X", "x": 0, "y": 0 } ] }
        })
        .to_string()
    }

    #[test]
    fn sichern_und_lesen_ergeben_dasselbe_archiv_mit_stempel() {
        let o = ordner("rund");
        let pfad = o.join(DATEI);
        let quittung = sichere(&pfad, &archiv(), 1234).expect("gesichert");
        assert_eq!(quittung["layouts"], 2);
        assert_eq!(quittung["gesichert"], 1234);
        let text = lies(&pfad).expect("gelesen");
        // Der Text des Clients bleibt Zeichen für Zeichen, nur der Stempel steht davor.
        assert_eq!(text, format!("{{\"gesichert\":1234,{}", &archiv()[1..]));
        let gelesen: Value = serde_json::from_str(&text).expect("JSON");
        assert_eq!(gelesen["gesichert"], 1234);
        assert_eq!(gelesen["layouts"]["Auflegen"]["pultVorlage"], "727");
        assert_eq!(
            gelesen["layouts"]["Alt"],
            json!({ "modus": "raster", "sichtbar": { "mixer": true } })
        );
        assert_eq!(gelesen["pinnwand"]["karten"][0]["pfad"], "x.wav");
        // Keine Nebendatei bleibt liegen.
        let reste = std::fs::read_dir(&o)
            .expect("Ordner")
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .count();
        assert_eq!(reste, 0);
        let _ = std::fs::remove_dir_all(&o);
    }

    #[test]
    fn ohne_datei_kommt_404_mit_einem_satz() {
        let o = ordner("leer");
        let (status, satz) = lies(&o.join(DATEI)).expect_err("keine Datei");
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(satz.contains("noch keine"));
        let _ = std::fs::remove_dir_all(&o);
    }

    #[test]
    fn eine_abgewiesene_sicherung_laesst_die_alte_datei_stehen() {
        let o = ordner("abweisen");
        let pfad = o.join(DATEI);
        sichere(&pfad, &archiv(), 1).expect("erste Sicherung");
        let vorher = std::fs::read(&pfad).expect("Datei");
        for schlecht in [
            "kein json".to_string(),
            json!([1, 2]).to_string(),
            json!({ "layouts": {} }).to_string(),
            json!({ "version": 2, "layouts": {} }).to_string(),
            json!({ "version": 1, "layouts": [] }).to_string(),
            json!({ "version": 1, "layouts": { "": {} } }).to_string(),
            json!({ "version": 1, "layouts": { "a": 3 } }).to_string(),
            json!({ "version": 1, "layouts": {}, "pinnwand": [1] }).to_string(),
            json!({ "version": 1, "layouts": { "x".repeat(MAX_NAME + 1): {} } }).to_string(),
        ] {
            assert!(
                sichere(&pfad, &schlecht, 2).is_err(),
                "angenommen: {schlecht}"
            );
        }
        let zu_viele: Map<String, Value> = (0..=MAX_LAYOUTS)
            .map(|i| (format!("L{i}"), json!({})))
            .collect();
        let zu_viele = json!({ "version": 1, "layouts": zu_viele }).to_string();
        assert!(sichere(&pfad, &zu_viele, 2).is_err());
        let gross = format!(
            "{{\"version\":1,\"layouts\":{{}},\"x\":\"{}\"}}",
            "a".repeat(MAX_BYTES)
        );
        assert_eq!(
            sichere(&pfad, &gross, 2).expect_err("zu gross").0,
            StatusCode::PAYLOAD_TOO_LARGE
        );
        assert_eq!(std::fs::read(&pfad).expect("Datei"), vorher);
        let _ = std::fs::remove_dir_all(&o);
    }

    /// Ohne Sitzungstoken gibt die Route nichts heraus und nimmt nichts an — dieselbe stumme 404 wie bei
    /// einem unbekannten Pfad, bevor eine Datei angefasst wird.
    #[tokio::test]
    async fn ohne_token_weder_lesen_noch_schreiben() {
        let state = AppState::mit_audio("127.0.0.1:7997", None, None, true).unwrap();
        let r = lesen(
            State(state.clone()),
            Query(Anfrage {
                token: "falsch".into(),
            }),
        )
        .await;
        assert_eq!(r.status(), StatusCode::NOT_FOUND);
        let r = schreiben(
            State(state),
            Query(Anfrage {
                token: "falsch".into(),
            }),
            archiv(),
        )
        .await;
        assert_eq!(r.status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn eine_neuere_oder_beschaedigte_datei_wird_nicht_still_gelesen() {
        let o = ordner("neuer");
        let pfad = o.join(DATEI);
        std::fs::write(&pfad, json!({ "version": 9, "layouts": {} }).to_string()).expect("Datei");
        assert_eq!(lies(&pfad).expect_err("neuer").0, StatusCode::CONFLICT);
        std::fs::write(&pfad, "{ halb").expect("Datei");
        assert_eq!(
            lies(&pfad).expect_err("kaputt").0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        // Ein BOM vor der Klammer ist kein Schaden.
        std::fs::write(&pfad, format!("\u{feff}{}", archiv())).expect("Datei");
        assert!(lies(&pfad).is_ok());
        // Unbekannte Felder einer späteren Oberfläche gehen beim Sichern nicht verloren.
        let mehr = json!({ "version": 1, "layouts": {}, "neu": { "a": 1 } }).to_string();
        sichere(&pfad, &mehr, 5).expect("gesichert");
        let gelesen: Value = serde_json::from_str(&lies(&pfad).expect("gelesen")).expect("JSON");
        assert_eq!(gelesen["neu"]["a"], 1);
        assert!(gelesen.get("pinnwand").is_none());
        // Einen Stempel des Clients nimmt die Engine nicht an.
        let gestempelt = json!({ "version": 1, "layouts": {}, "gesichert": 7 }).to_string();
        assert!(sichere(&pfad, &gestempelt, 6).is_err());
        let _ = std::fs::remove_dir_all(&o);
    }
}
