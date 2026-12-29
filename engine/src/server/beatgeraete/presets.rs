//! Eigene Presets der Beatgeräte: `GET /beatgeraet-presets`, `PUT
//! /beatgeraet-preset`, `DELETE /beatgeraet-preset`.
//!
//! Ablage je Geräteart in `daten/beatgeraet-presets/<art>/<datei>.json`. Der Name
//! bleibt im Inhalt wörtlich; der Dateiname ist eine umkehrbare Schreibweise
//! davon ([`dateiname`]): Zeichen, die Windows im Dateinamen nicht annimmt, stehen
//! als `%XX` ihrer UTF-8-Bytes, `%` selbst ebenso. So bekommen zwei verschiedene
//! Namen nie dieselbe Datei („a<b“ und „a>b“ wären mit einem Ersatzzeichen eine).
//! Gelöscht wird nicht, sondern nach `<art>/geloescht/` verschoben.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::AppState;
use crate::audio::geraete::{self, GeraeteArt};

/// Höchstgrösse eines Preset-Rumpfs.
pub(in crate::server) const RUMPF_MAX: usize = 16 * 1024;
/// Länge eines Presetnamens in Zeichen.
const NAME_MAX: usize = 40;
/// Der Unterordner für gelöschte Presets.
pub(in crate::server) const GELOESCHT: &str = "geloescht";
/// Pegelbereich einer Sequenzerstimme in dB, wie in den Taten.
const PEGEL_MIN_DB: f64 = -60.0;
const PEGEL_MAX_DB: f64 = 0.0;

type Absage = (StatusCode, String);

/// Der Ordner aller eigenen Presets (neben `projekte`, unter `HADES_DATEN`).
pub(in crate::server) fn ordner() -> PathBuf {
    crate::orte::daten().join("beatgeraet-presets")
}

/// Ob ein Name als Presetname taugt: 1 bis 40 Zeichen, kein Steuerzeichen, nicht
/// nur Leerraum. Der Name selbst wird nie umgeschrieben.
fn name_pruefen(name: &str) -> Result<(), Absage> {
    let zeichen = name.chars().count();
    if zeichen == 0 || zeichen > NAME_MAX || name.trim().is_empty() {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("Ein Presetname hat 1 bis {NAME_MAX} Zeichen."),
        ));
    }
    if name.chars().any(char::is_control) {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            "Ein Presetname enthält keine Steuerzeichen.".into(),
        ));
    }
    Ok(())
}

/// Die Dateischreibweise eines Namens: Buchstaben und Ziffern (auch Umlaute),
/// `_`, `-` und innere Leerzeichen bleiben; alles andere wird `%XX` je UTF-8-Byte.
/// Ein Leerzeichen am Rand und das erste Zeichen eines unter Windows reservierten
/// Namens (`CON`, `NUL`, `COM1` …) werden ebenfalls umgeschrieben.
pub(in crate::server) fn dateiname(name: &str) -> String {
    const RESERVIERT: [&str; 4] = ["CON", "PRN", "AUX", "NUL"];
    let gross = name.to_ascii_uppercase();
    let stamm = gross.split('.').next().unwrap_or_default();
    let reserviert = RESERVIERT.contains(&stamm)
        || ((stamm.starts_with("COM") || stamm.starts_with("LPT"))
            && stamm.len() == 4
            && stamm.as_bytes()[3].is_ascii_digit());
    let letzte = name.chars().count().saturating_sub(1);
    let mut aus = String::with_capacity(name.len());
    for (i, c) in name.chars().enumerate() {
        let bleibt = (c.is_alphanumeric() || c == '_' || c == '-' || c == ' ')
            && !(c == ' ' && (i == 0 || i == letzte))
            && !(i == 0 && reserviert);
        if bleibt {
            aus.push(c);
        } else {
            let mut puffer = [0u8; 4];
            for b in c.encode_utf8(&mut puffer).bytes() {
                aus.push_str(&format!("%{b:02X}"));
            }
        }
    }
    aus
}

fn art_lesen(art: &str) -> Result<GeraeteArt, Absage> {
    geraete::art_von_name(art).ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            format!("Die Geräteart „{art}“ kennt diese Fassung nicht."),
        )
    })
}

fn pfad(ordner: &Path, art: GeraeteArt, name: &str) -> PathBuf {
    ordner
        .join(art.name())
        .join(format!("{}.json", dateiname(name)))
}

/// Liest ein eigenes Preset: `{werte, pegelDb}` aus seiner Datei. `None`, wenn es
/// die Datei nicht gibt oder sie einen anderen Namen trägt.
pub(in crate::server) fn lies_eigenes(
    ordner: &Path,
    art: GeraeteArt,
    name: &str,
) -> Result<Option<Value>, String> {
    let datei = pfad(ordner, art, name);
    let text = match std::fs::read_to_string(&datei) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("Das Preset „{name}“ ist nicht lesbar: {e}")),
    };
    let wert: Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("Das Preset „{name}“ ist beschädigt: {e}"))?;
    if wert.get("name").and_then(Value::as_str) != Some(name) {
        return Ok(None);
    }
    Ok(Some(json!({
        "werte": wert.get("werte").cloned().unwrap_or_else(|| json!({})),
        "pegelDb": wert.get("pegelDb").cloned().unwrap_or_else(|| json!({})),
    })))
}

/// Werk- und eigene Presets einer Geräteart.
fn liste(ordner: &Path, art: GeraeteArt) -> Value {
    let werk: Vec<Value> = art
        .def()
        .presets
        .iter()
        .map(|p| json!({ "kennung": p.kennung, "name": p.name }))
        .collect();
    let mut eigene: Vec<(String, u64)> = Vec::new();
    if let Ok(eintraege) = std::fs::read_dir(ordner.join(art.name())) {
        for eintrag in eintraege.flatten() {
            let p = eintrag.path();
            if p.extension().and_then(|e| e.to_str()) != Some("json") || !p.is_file() {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&p) else {
                continue;
            };
            let Ok(wert) = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}'))
            else {
                continue;
            };
            let Some(name) = wert.get("name").and_then(Value::as_str) else {
                continue;
            };
            // Nur eine Datei, deren Name zu ihrem Inhalt passt: sonst fände PUT/DELETE sie nie.
            if p.file_stem().and_then(|s| s.to_str()) != Some(dateiname(name).as_str()) {
                continue;
            }
            let am = wert.get("geaendertAm").and_then(Value::as_u64).unwrap_or(0);
            eigene.push((name.to_string(), am));
        }
    }
    eigene.sort_by(|a, b| {
        a.0.to_lowercase()
            .cmp(&b.0.to_lowercase())
            .then(a.0.cmp(&b.0))
    });
    json!({
        "art": art.name(),
        "werk": werk,
        "eigene": eigene
            .into_iter()
            .map(|(name, am)| json!({ "name": name, "geaendertAm": am }))
            .collect::<Vec<_>>(),
    })
}

/// Prüft einen Rumpf gegen den Katalog: Rollen der Art, Kennungen der Tafel ihrer
/// Stimme, Zahlen. Begrenzte Werte werden gespeichert, wie sie gelten, und als
/// Satz in `hinweise` genannt; eine unbekannte Rolle oder Kennung ist eine Absage.
fn pruefe_rumpf(art: GeraeteArt, rumpf: &Value) -> Result<(Value, Value, Vec<String>), Absage> {
    let nicht = |satz: String| (StatusCode::UNPROCESSABLE_ENTITY, satz);
    let leer = Map::new();
    let objekt = |feld: &str| match rumpf.get(feld) {
        None | Some(Value::Null) => Ok(&leer),
        Some(Value::Object(o)) => Ok(o),
        Some(_) => Err((
            StatusCode::BAD_REQUEST,
            format!("{feld} ist ein Objekt je Rolle"),
        )),
    };
    let werte_roh = objekt("werte")?;
    let pegel_roh = objekt("pegelDb")?;
    let mut hinweise = Vec::new();
    let mut werte = Map::new();
    for (rolle, eintraege) in werte_roh {
        let def = art.def().rolle(rolle).ok_or_else(|| {
            nicht(format!(
                "Die Rolle „{rolle}“ gehört nicht zu {}.",
                art.def().anzeigename
            ))
        })?;
        let Value::Object(eintraege) = eintraege else {
            return Err((
                StatusCode::BAD_REQUEST,
                format!("werte.{rolle} ist ein Objekt {{kennung: wert}}"),
            ));
        };
        let mut rollenwerte = Map::new();
        for (kennung, wert) in eintraege {
            let zahl = wert.as_f64().ok_or_else(|| {
                nicht(format!(
                    "Der Wert für „{kennung}“ von {} ist keine Zahl.",
                    def.anzeigename
                ))
            })?;
            let (index, _, hinweis) =
                geraete::wert_pruefen(def.stimme, kennung, zahl).map_err(nicht)?;
            let p = &geraete::tafel(def.stimme)[usize::from(index)];
            let gueltig = match p.stufen {
                Some(stufen) => zahl.round().clamp(0.0, (stufen.len() - 1) as f64),
                None => zahl.clamp(p.min, p.max),
            };
            hinweise.extend(hinweis.map(|h| format!("{}: {h}", def.anzeigename)));
            rollenwerte.insert(kennung.clone(), json!(gueltig));
        }
        werte.insert(rolle.clone(), Value::Object(rollenwerte));
    }
    let mut pegel = Map::new();
    for (rolle, db) in pegel_roh {
        let def = art.def().rolle(rolle).ok_or_else(|| {
            nicht(format!(
                "Die Rolle „{rolle}“ gehört nicht zu {}.",
                art.def().anzeigename
            ))
        })?;
        let db = db
            .as_f64()
            .filter(|d| d.is_finite())
            .ok_or_else(|| nicht(format!("Der Pegel von {} ist keine Zahl.", def.anzeigename)))?;
        let gueltig = db.clamp(PEGEL_MIN_DB, PEGEL_MAX_DB);
        if gueltig != db {
            hinweise.push(format!(
                "Pegel von {} auf {gueltig} dB begrenzt (erlaubt {PEGEL_MIN_DB} bis {PEGEL_MAX_DB} dB).",
                def.anzeigename
            ));
        }
        pegel.insert(rolle.clone(), json!(gueltig));
    }
    Ok((Value::Object(werte), Value::Object(pegel), hinweise))
}

fn schreibe_atomar(pfad: &Path, inhalt: &str) -> Result<(), String> {
    static LAUFNUMMER: AtomicU64 = AtomicU64::new(0);
    let ordner = pfad.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(ordner).map_err(|e| format!("Presetordner nicht anlegbar: {e}"))?;
    let n = LAUFNUMMER.fetch_add(1, Ordering::Relaxed);
    let vorlaeufig = ordner.join(format!(".preset.{}-{n}.tmp", std::process::id()));
    std::fs::write(&vorlaeufig, inhalt).map_err(|e| {
        let _ = std::fs::remove_file(&vorlaeufig);
        format!("nicht schreibbar: {e}")
    })?;
    std::fs::rename(&vorlaeufig, pfad).map_err(|e| {
        let _ = std::fs::remove_file(&vorlaeufig);
        format!("nicht umbenennbar: {e}")
    })
}

fn jetzt_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Sichert ein eigenes Preset. `neu`: ein vorhandenes gleichen Namens ist ein
/// Konflikt (409), sonst wird es ersetzt.
fn sichere(
    ordner: &Path,
    art: GeraeteArt,
    name: &str,
    neu: bool,
    rumpf: &str,
) -> Result<Value, Absage> {
    name_pruefen(name)?;
    if rumpf.len() > RUMPF_MAX {
        return Err((
            StatusCode::PAYLOAD_TOO_LARGE,
            format!(
                "Ein Preset hat höchstens {RUMPF_MAX} Bytes, dieses {}.",
                rumpf.len()
            ),
        ));
    }
    let wert: Value = serde_json::from_str(rumpf.trim_start_matches('\u{feff}')).map_err(|e| {
        (
            StatusCode::BAD_REQUEST,
            format!("Das Preset ist kein lesbares JSON: {e}"),
        )
    })?;
    if !wert.is_object() {
        return Err((
            StatusCode::BAD_REQUEST,
            "Das Preset ist ein Objekt {werte, pegelDb}".into(),
        ));
    }
    let (werte, pegel, hinweise) = pruefe_rumpf(art, &wert)?;
    let ziel = pfad(ordner, art, name);
    if neu && ziel.exists() {
        return Err((
            StatusCode::CONFLICT,
            format!(
                "Ein Preset „{name}“ für {} gibt es schon.",
                art.def().anzeigename
            ),
        ));
    }
    let am = jetzt_ms();
    let inhalt = json!({
        "version": 1,
        "art": art.name(),
        "name": name,
        "geaendertAm": am,
        "werte": werte,
        "pegelDb": pegel,
    });
    schreibe_atomar(&ziel, &inhalt.to_string()).map_err(|grund| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Das Preset „{name}“ wurde nicht gesichert: {grund}"),
        )
    })?;
    Ok(json!({ "art": art.name(), "name": name, "geaendertAm": am, "hinweise": hinweise }))
}

/// Verschiebt ein eigenes Preset nach `<art>/geloescht/`. Liegt dort schon eines
/// gleichen Namens, bekommt das neue eine Nummer: Gelöschtes wird nie überschrieben.
fn loesche(ordner: &Path, art: GeraeteArt, name: &str) -> Result<(), Absage> {
    name_pruefen(name)?;
    let quelle = pfad(ordner, art, name);
    if !quelle.is_file() {
        return Err((
            StatusCode::NOT_FOUND,
            format!(
                "Ein Preset „{name}“ für {} gibt es nicht.",
                art.def().anzeigename
            ),
        ));
    }
    let papierkorb = ordner.join(art.name()).join(GELOESCHT);
    std::fs::create_dir_all(&papierkorb).map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Der Ordner für gelöschte Presets ist nicht anlegbar: {e}"),
        )
    })?;
    let stamm = dateiname(name);
    let mut ziel = papierkorb.join(format!("{stamm}.json"));
    let mut n = 2u32;
    while ziel.exists() {
        ziel = papierkorb.join(format!("{stamm}~{n}.json"));
        n += 1;
    }
    std::fs::rename(&quelle, &ziel).map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Das Preset „{name}“ wurde nicht verschoben: {e}"),
        )
    })
}

#[derive(Deserialize)]
pub(in crate::server) struct ListeAnfrage {
    #[serde(default)]
    token: String,
    art: String,
}

#[derive(Deserialize)]
pub(in crate::server) struct PresetAnfrage {
    #[serde(default)]
    token: String,
    art: String,
    name: String,
    #[serde(default)]
    neu: Option<String>,
}

fn json_antwort(status: StatusCode, wert: &Value) -> Response {
    (
        status,
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::CONTENT_TYPE, "application/json; charset=utf-8"),
        ],
        wert.to_string(),
    )
        .into_response()
}

/// `GET /beatgeraet-presets?art=`.
pub(in crate::server) async fn presets(
    State(state): State<Arc<AppState>>,
    Query(a): Query<ListeAnfrage>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let art = match art_lesen(&a.art) {
        Ok(art) => art,
        Err(absage) => return absage.into_response(),
    };
    let ordner = ordner();
    match tokio::task::spawn_blocking(move || liste(&ordner, art)).await {
        Ok(wert) => json_antwort(StatusCode::OK, &wert),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

/// `PUT /beatgeraet-preset?art=&name=&neu=1`.
pub(in crate::server) async fn preset_sichern(
    State(state): State<Arc<AppState>>,
    Query(a): Query<PresetAnfrage>,
    rumpf: String,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let art = match art_lesen(&a.art) {
        Ok(art) => art,
        Err(absage) => return absage.into_response(),
    };
    let neu = a.neu.as_deref() == Some("1");
    let ordner = ordner();
    let name = a.name;
    match tokio::task::spawn_blocking(move || sichere(&ordner, art, &name, neu, &rumpf)).await {
        Ok(Ok(wert)) => json_antwort(StatusCode::CREATED, &wert),
        Ok(Err(absage)) => absage.into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

/// `DELETE /beatgeraet-preset?art=&name=`: verschiebt nach `geloescht`.
pub(in crate::server) async fn preset_loeschen(
    State(state): State<Arc<AppState>>,
    Query(a): Query<PresetAnfrage>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let art = match art_lesen(&a.art) {
        Ok(art) => art,
        Err(absage) => return absage.into_response(),
    };
    let ordner = ordner();
    let name = a.name;
    match tokio::task::spawn_blocking(move || loesche(&ordner, art, &name)).await {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(absage)) => absage.into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAEURE: &str = "Säure ÄÖÜß <>&\"'";

    #[test]
    fn ein_preset_mit_sonderzeichen_kommt_rundweg_gleich_und_loeschen_verschiebt() {
        let o = crate::testordner::Testordner::neu("beatgeraet-presets");
        let art = GeraeteArt::AnalogDrums;
        let rumpf = json!({
            "werte": { "snare": { "snare.snappy": 0.85, "drum.tuneSemitones": -3 },
                       "kick": { "kick.tuneHz": 47.5 } },
            "pegelDb": { "snare": -7.5, "kick": -4 }
        })
        .to_string();
        let quittung = sichere(&o, art, SAEURE, true, &rumpf).expect("gesichert");
        assert_eq!(quittung["name"], SAEURE);
        assert_eq!(quittung["hinweise"], json!([]));

        let l = liste(&o, art);
        let namen: Vec<&str> = l["eigene"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["name"].as_str().unwrap())
            .collect();
        assert_eq!(namen, [SAEURE], "der Name kommt wörtlich zurück");
        assert_eq!(l["werk"][0]["kennung"], "kerberos-grund");

        let gelesen = lies_eigenes(&o, art, SAEURE).unwrap().expect("da");
        assert_eq!(gelesen["werte"]["snare"]["snare.snappy"], 0.85);
        assert_eq!(gelesen["werte"]["snare"]["drum.tuneSemitones"], -3.0);
        assert_eq!(gelesen["werte"]["kick"]["kick.tuneHz"], 47.5);
        assert_eq!(gelesen["pegelDb"]["snare"], -7.5);

        // Ein ähnlicher Name ist ein anderes Preset und eine andere Datei.
        let aehnlich = "Säure ÄÖÜß ______";
        sichere(&o, art, aehnlich, true, &rumpf).expect("ein zweites Preset");
        assert_ne!(dateiname(SAEURE), dateiname(aehnlich));
        assert_eq!(liste(&o, art)["eigene"].as_array().unwrap().len(), 2);

        // neu=1 auf einen vorhandenen Namen ist ein Konflikt, ohne neu wird ersetzt.
        let konflikt = sichere(&o, art, SAEURE, true, &rumpf).unwrap_err();
        assert_eq!(konflikt.0, StatusCode::CONFLICT);
        sichere(&o, art, SAEURE, false, &rumpf).expect("ersetzt");

        loesche(&o, art, SAEURE).expect("verschoben");
        assert!(lies_eigenes(&o, art, SAEURE).unwrap().is_none());
        let papierkorb = o.join("analogdrums").join(GELOESCHT);
        let verschoben = papierkorb.join(format!("{}.json", dateiname(SAEURE)));
        let inhalt: Value =
            serde_json::from_str(&std::fs::read_to_string(&verschoben).expect("im Papierkorb"))
                .unwrap();
        assert_eq!(inhalt["name"], SAEURE, "verschoben, nicht gelöscht");
        // Ein zweites Löschen desselben Namens überschreibt den Papierkorb nicht.
        sichere(&o, art, SAEURE, true, &rumpf).expect("wieder angelegt");
        loesche(&o, art, SAEURE).expect("noch einmal verschoben");
        assert!(
            papierkorb
                .join(format!("{}~2.json", dateiname(SAEURE)))
                .is_file()
        );
        let namen: Vec<String> = liste(&o, art)["eigene"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(namen, [aehnlich], "der Papierkorb zählt nicht zur Liste");
        assert_eq!(
            loesche(&o, art, SAEURE).unwrap_err().0,
            StatusCode::NOT_FOUND
        );
    }

    #[test]
    fn die_dateischreibweise_ist_umkehrbar_eindeutig_und_windowsfest() {
        assert_eq!(dateiname("Kerberos 2"), "Kerberos 2");
        assert_eq!(dateiname("a<b"), "a%3Cb");
        assert_eq!(dateiname("a>b"), "a%3Eb");
        assert_eq!(dateiname("50%"), "50%25");
        assert_eq!(dateiname(" rand "), "%20rand%20");
        assert_eq!(dateiname("con"), "%63on");
        assert_eq!(dateiname("COM1"), "%43OM1");
        assert_eq!(dateiname("Comet"), "Comet");
        assert_eq!(dateiname("a.b"), "a%2Eb");
        for verboten in ['<', '>', ':', '"', '/', '\\', '|', '?', '*'] {
            assert!(!dateiname(&format!("x{verboten}y")).contains(verboten));
        }
    }

    #[test]
    fn der_rumpf_wird_gegen_den_katalog_geprueft() {
        let o = crate::testordner::Testordner::neu("beatgeraet-presets-pruef");
        let art = GeraeteArt::AcidBass;
        let fremd = json!({ "werte": { "bass": { "kick.tuneHz": 50 } } }).to_string();
        let a = sichere(&o, art, "Fremd", true, &fremd).unwrap_err();
        assert_eq!(a.0, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(a.1.contains("kick.tuneHz"), "{}", a.1);
        let rolle = json!({ "werte": { "kick": {} } }).to_string();
        assert_eq!(
            sichere(&o, art, "Rolle", true, &rolle).unwrap_err().0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        let zu_hoch = json!({ "werte": { "bass": { "filter.resonance": 3 } },
                              "pegelDb": { "bass": 6 } })
        .to_string();
        let q = sichere(&o, art, "Begrenzt", true, &zu_hoch).expect("begrenzt gesichert");
        assert_eq!(q["hinweise"].as_array().unwrap().len(), 2);
        let gelesen = lies_eigenes(&o, art, "Begrenzt").unwrap().unwrap();
        assert_eq!(gelesen["werte"]["bass"]["filter.resonance"], 1.0);
        assert_eq!(gelesen["pegelDb"]["bass"], 0.0);
        let gross = format!("{{\"werte\":{{}},\"x\":\"{}\"}}", "a".repeat(RUMPF_MAX));
        assert_eq!(
            sichere(&o, art, "Gross", true, &gross).unwrap_err().0,
            StatusCode::PAYLOAD_TOO_LARGE
        );
        assert_eq!(
            sichere(&o, art, "", true, "{}").unwrap_err().0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            sichere(&o, art, &"x".repeat(41), true, "{}").unwrap_err().0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
}
