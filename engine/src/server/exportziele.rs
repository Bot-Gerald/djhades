//! Konfigurierte Exportziele lesen, ohne Ordner anzulegen oder Dateien anzufassen.
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::{Query, Request, State};
use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

mod familie;

use super::dateidienst;
use super::protocol::Dateibeleg;
use super::state::AppState;

#[path = "seq_vorschau.rs"]
mod preview;

#[derive(Deserialize)]
struct Anfrage {
    #[serde(default)]
    token: String,
}

#[derive(Deserialize)]
struct DateiAnfrage {
    #[serde(default)]
    token: String,
    #[serde(default)]
    pfad: String,
}

pub(super) fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .merge(preview::routes())
        .route("/exporte/ziele", get(ziele))
        .route("/exporte/datei", get(datei))
        .route(
            "/exporte/familie",
            get(familie::lesen_route).post(familie::registrieren_route),
        )
}

async fn ziele(State(state): State<Arc<AppState>>, Query(a): Query<Anfrage>) -> Response {
    if !state.token_stimmt(&a.token) {
        return (StatusCode::NOT_FOUND, "nicht gefunden").into_response();
    }
    let basis = match std::env::current_dir() {
        Ok(p) => p,
        Err(e) => return (StatusCode::SERVICE_UNAVAILABLE, e.to_string()).into_response(),
    };
    let absolut = |p: PathBuf| {
        let pfad = if p.is_absolute() { p } else { basis.join(p) };
        pfad.to_string_lossy().replace('\\', "/")
    };
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({
            "beats":absolut(crate::muster::beat_ordner()),
            // Messrender, außerhalb der Bibliothek und auf 1 GiB begrenzt.
            "proben":absolut(crate::muster::proben_ordner()),
            "schnitte":absolut(crate::schnitt::ordner()),
            "aufnahmen":absolut(super::aufnahmen::ordner()),
            // Die A/B-Paare, ausserhalb jeder Bibliothekswurzel.
            "vorschau":absolut(preview::vorschau_ordner()),
            "faehigkeiten": capabilities(state.ressourcen().haushalt()),
            "ueberschreiben":{"vorgabe":false,"feld":"ueberschreiben","expliziterErsatz":true}
        })),
    )
        .into_response()
}

/// Kompilierte Grenzen der tatsächlich antwortenden Engine. Budgets sind
/// Ablehnungsgrenzen, keine Zusage über freien Speicher oder Renderdauer.
fn capabilities(household: &crate::ressourcen::Haushalt) -> serde_json::Value {
    let limits = household.grenzen();
    let (balance, _) = household.bilanz_und_reserve();
    json!({
        "fassung": 1,
        "protokoll": super::protocol::PROTOCOL_VERSION,
        "engineVersion": env!("CARGO_PKG_VERSION"),
        "ressourcen": {
            "cpuEinheiten": limits.cpu_einheiten,
            "ioEinheiten": limits.io_einheiten,
            "bytesGesamt": limits.bytes_gesamt,
            "bytesJeJob": limits.bytes_je_job,
            "cacheBytes": limits.cache_bytes,
            "offeneJobsMaximum": limits.offene_jobs,
            "reserveCpuLive": limits.reserve_cpu_live,
            "reserveIoLive": limits.reserve_io_live,
            "reserveBytesLive": limits.reserve_bytes_live,
            "cpuBelegt": balance.cpu_belegt,
            "ioBelegt": balance.io_belegt,
            "bytesBelegt": balance.bytes_belegt,
            "bytesResident": balance.bytes_resident,
            "wartend": balance.wartend,
            "laufend": balance.laufend,
            "hinweis": "Momentaufnahme des Ressourcenhaushalts, kein freier Betriebssystemspeicher und keine Reservierung."
        },
        "grenzen": {
            "stimmenMaximum": crate::audio::MAX_STIMMEN,
            "schritteJeTakt": crate::audio::SCHRITTE,
            "musterPlaetze": crate::audio::SLOTS,
            // Die Kette des Rasters; die eines Projekts ist länger.
            "kettenglieder": crate::audio::KETTE_MAX,
            "projektKettenglieder": crate::projekt::SequencerState::CHAIN_MAX,
            "beatRasterTakte": crate::muster::MAX_TAKTE,
            // Durchläufe einer Folge rechnet nur der kanonische Projekt-/Deckweg, und der
            // erlaubt 256.
            "beatFolgenDurchlaeufe": super::seq_rendern::DURCHLAEUFE_HOECHSTENS,
            "beatProjektTakte": super::seq_rendern::TAKTE_HOECHSTENS,
            "beatRate": crate::muster::BEAT_RATE,
            "schnittSekunden": crate::schnitt::MAX_SEKUNDEN,
            "schnittRaten": crate::schnitt::ZIELRATEN,
            "arrangementSpuren": crate::projekt::MAX_TRACKS_PER_ARRANGEMENT,
            "projektClips": crate::projekt::MAX_CLIPS,
            "verschachtelung": crate::projekt::MAX_NESTING_DEPTH,
            // axum-core 0.5.6: DefaultBodyLimit für Bytes, am Projektrouter nicht überschrieben.
            "projektPutBytes": super::projekte::PROJEKT_RUMPF_MAX,
            // KanonischerKanal, StereoInstrumentMix und Gruppenbus prüfen unabhängig auf 32.
            "aktiveEffekteJeRender": 32
        },
        "renderbudgets": {
            "rasterArbeitBytes": crate::muster::RENDER_ARBEIT_MAX_BYTES,
            "studioPcmBytes": crate::audio::DATEIVORSCHAU_MAX_BYTES,
            // Die Arrangementbusse rechnen in Fenstern fester Länge; ihr Vorrat hängt von der
            // Fenstergröße ab, nicht von der Projektdauer. Das 128-MiB-Ganzbudget gilt nur im
            // Referenzpfad der Proben (`ARRANGEMENT_BUS_MAX_BYTES`, cfg(test)).
            "arrangementBusFensterFrames": crate::audio::mustervorhoeren::BUSFENSTER_FRAMES,
            "schnittJobBytes": crate::schnitt::EXPORT_JOB_MAX_BYTES,
            "hinweis": "Zusätzliche Quellen-, Effekt- und Workerreserven zählen mit. Budgets sind keine Dauer- oder Erfolgsgarantie."
        },
        "exportwege": {
            "beat": {"format": "wav", "quellen": ["rasterGlobal", "liveGlobal", "liveDeck", "projektGlobal", "projektDeck"],
                "takteSemantik": "Raster: Takte; kanonischer Live-/Projektweg: Durchläufe der ganzen Musterfolge/Kette"},
            "schnitt": {"formate": ["wav", "flac"], "stems": true,
                "hinweis": "Bereich und Stems bleiben durch das Renderbudget begrenzt."},
            "transfer": {"liveRouting": true, "dateiAufLeeresDeck": true,
                "hinweis": "Live-Routing ist keine Datei. Deckladen braucht zusätzlich spielen.",
                // Die Wege von `/seq-transfer`.
                "modi": TRANSFERMODI,
                "konfliktregeln": ["nur-wenn-leer", "ersetzen-wenn-gestoppt"],
                "abbrechen": true, "loopFrames": true},
            "deckplan": {"routen": ["/deckplan", "/deckplan/ausfuehren", "/deckplan/start"],
                "zeilenMaximum": crate::deck::MAX_KANAELE,
                "gruppenstart": {"zeilenMinimum": 2, "quelleInGeraeterate": true,
                    "keylockAus": true, "pitchNeutral": true},
                "hinweis": "Der Gruppenstart verlangt Dateien in der Rate des Ausgabegeräts; Sequenzer-Renders haben fest 48 kHz."},
            "sequenzerStems": {"befehl": "seqRendern.stems", "abgriffe": STEMABGRIFFE,
                "tail": ["abschneiden", "fest", "schwellwert"], "gruppenMaximum": 32,
                "format": "wav-float32", "rate": crate::muster::BEAT_RATE, "gestreamt": false,
                "manifest": "<name>.stems.json",
                "hinweis": "Stems liegen ganz im Arbeitsraum; lange Bereiche scheitern am Budget je Auftrag."},
            "streaming": {"wege": ["projekt", "seqDeck"], "raster": false, "transferRender": true,
                "schnittBeiBudgetueberlauf": true,
                "fahneMaxS": crate::audio::mustervorhoeren::FAHNE_MAX_S,
                // `schnitt::stream_pcm::pruefe_wav_frames`: Datenbytes höchstens u32::MAX − 36.
                "wavFloat32StereoFramesMax": WAV_FLOAT32_STEREO_FRAMES_MAX,
                "hinweis": "WAV bleibt RIFF; darüber FLAC oder einen kleineren Bereich wählen."},
            "exportfamilie": {"route": "/exporte/familie",
                "manifest": "<master>.wav.familie.json",
                "rollen": ["masterWav", "hoerMp3", "uploadKopie"],
                "entstehtBei": ["schnittExportWav"], "endpruefung": "schnittFertig.dateien[].endpruefung",
                "hinweis": "Sequenzer-Beats, Stems und FLAC bekommen keine Familie."},
            "vorschau": {"route": "/exporte/vorschau", "sekundenMaximum": 30,
                "paareMaximum": preview::MAX_PAIRS, "abbrechbar": true,
                "ordner": "vorschau", "hinweis": "A/B-Paar mit RMS-Abgleich, kein Hörurteil."}
        }
    })
}

/// Die Modi von `/seq-transfer` (`TransferMode`, kebab-case). Ein Test hält sie gegen die
/// Deserialisierung, damit diese Liste nicht still veraltet.
const TRANSFERMODI: [&str; 4] = [
    "live-verbinden",
    "momentaufnahme",
    "fest-rendern",
    "projekt-binden",
];

/// Die Abgriffe der Sequenzer-Stems (`SignalAbgriff`, camelCase); ebenfalls vom Test gehalten.
const STEMABGRIFFE: [&str; 4] = ["instrument", "vorFader", "nachKanal", "mix"];

/// Die RIFF-Grenze in Frames für 32-Bit-Stereo: Datenbytes höchstens `u32::MAX - 36`.
const WAV_FLOAT32_STEREO_FRAMES_MAX: u64 = (u32::MAX as u64 - 36) / 8;

// ── Die Kopie einer Exportdatei

/// Die Ordner, aus denen eine Kopie kommen darf: Schnitte, Beats, Messrender, Aufnahmen und
/// die Vorschaupaare, damit die Vorschauseite ihre A/B-Dateien abspielt. Dieselben wie
/// `/exporte/ziele`.
fn exportwurzeln() -> [PathBuf; 5] {
    [
        crate::schnitt::ordner(),
        crate::muster::beat_ordner(),
        crate::muster::proben_ordner(),
        super::aufnahmen::ordner(),
        preview::vorschau_ordner(),
    ]
}

/// Ob `pfad` eine kopierbare Exportdatei ist — und wenn ja, ihr echter Pfad.
///
/// Aufgelöst, dann verglichen. `canonicalize` nimmt `..`, Verknüpfungen und Gross-/Kleinschreibung heraus; erst der
/// aufgelöste Pfad muss in einer aufgelösten Wurzel liegen.
pub(super) fn kopierbar(pfad: &Path, wurzeln: &[PathBuf]) -> Result<PathBuf, &'static str> {
    if pfad.as_os_str().is_empty() {
        return Err("kein Pfad angegeben");
    }
    let endung = pfad
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    if !matches!(endung.as_deref(), Some("wav" | "flac" | "cue")) {
        return Err("kopiert werden nur WAV, FLAC und Cue-Sheets aus den Exportordnern");
    }
    let echt = std::fs::canonicalize(pfad).map_err(|_| "die Datei gibt es nicht")?;
    if !echt.is_file() {
        return Err("das ist keine Datei");
    }
    let drin = wurzeln
        .iter()
        .filter_map(|w| std::fs::canonicalize(w).ok())
        .any(|w| echt.starts_with(&w));
    if drin {
        Ok(echt)
    } else {
        Err("die Datei liegt in keinem Exportordner")
    }
}

/// Ein Dateiname für `Content-Disposition`, der in einem Kopfwert stehen kann: nur ASCII-Buchstaben, Ziffern, `.`,
/// `-` und `_`; alles andere wird `_`.
fn download_name(pfad: &Path) -> String {
    let name = pfad
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let sicher: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if sicher.is_empty() {
        "export".to_string()
    } else {
        sicher
    }
}

/// `GET /exporte/datei?token=…&pfad=…` — die Bytes einer fertigen Exportdatei, als Kopie zum Speichern.
///
/// Nur lesend: Die Route öffnet die Datei zum Lesen und schreibt nirgends hin; das Original bleibt Byte für Byte, wie es
/// ist. `X-Hades-Bytes` nennt die Grösse aus dem Beleg — dieselbe Zahl, die `schnittFertig` in `beleg.bytes` trägt —,
/// damit die Oberfläche eine Kopie erst dann „gespeichert“ nennt, wenn sie vollständig ist.
async fn datei(
    State(state): State<Arc<AppState>>,
    Query(a): Query<DateiAnfrage>,
    anfrage: Request,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return (StatusCode::NOT_FOUND, "nicht gefunden").into_response();
    }
    let gewuenscht = PathBuf::from(a.pfad);
    let pruefung = tokio::task::spawn_blocking(move || {
        let pfad = kopierbar(&gewuenscht, &exportwurzeln())
            .map_err(|grund| (StatusCode::FORBIDDEN, grund.to_string()))?;
        let beleg = dateibeleg(&pfad).map_err(|grund| (StatusCode::CONFLICT, grund))?;
        Ok::<_, (StatusCode, String)>((pfad, beleg))
    })
    .await;
    let (pfad, beleg) = match pruefung {
        Ok(Ok(x)) => x,
        Ok(Err((code, grund))) => {
            return (code, [(header::CACHE_CONTROL, "no-store")], grund).into_response();
        }
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    };
    let name = download_name(&pfad);
    let (anfrage, _) = anfrage.into_parts();
    let mut antwort = dateidienst::datei(anfrage, None, move || Ok(pfad)).await;
    let kopf = antwort.headers_mut();
    kopf.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Ok(wert) = HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")) {
        kopf.insert(header::CONTENT_DISPOSITION, wert);
    }
    let bytes = HeaderValue::from(beleg.bytes);
    kopf.insert(HeaderName::from_static("x-hades-bytes"), bytes);
    antwort
}

// ── Der Beleg von der Platte

/// Wie viel vom Anfang einer Datei für den Kopf gelesen wird. Ein WAV-Kopf der Engine ist 44 Bytes lang; fremde Blöcke
/// davor (`LIST`, `fact`) passen weit hinein.
const KOPF_MAX: u64 = 64 * 1024;

/// Was eine Exportdatei auf der Platte wirklich ist — Bytes aus den Metadaten, Frames, Rate, Kanäle und Bits aus
/// ihrem Kopf. Für das Ergebnis eines Exports (`schnittFertig.dateien[].beleg`) und die Kopie (`X-Hades-Bytes`).
///
/// Ein Fehler ist ein Satz, kein stilles Fehlen: Eine Datei, die es nicht gibt, deren Kopf nicht lesbar ist oder die
/// kürzer ist, als ihr Kopf sagt, bekommt keinen Beleg — und die Oberfläche nennt sie „nicht bestätigt“.
pub(super) fn dateibeleg(pfad: &Path) -> Result<Dateibeleg, String> {
    let name = pfad.file_name().map_or_else(
        || pfad.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let meta = std::fs::metadata(pfad).map_err(|e| format!("{name}: nicht lesbar ({e})"))?;
    if !meta.is_file() {
        return Err(format!("{name}: keine Datei"));
    }
    let bytes = meta.len();
    let endung = pfad
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if endung == "cue" {
        return Ok(Dateibeleg {
            art: "cue",
            bytes,
            frames: None,
            abtastrate: None,
            kanaele: None,
            bits: None,
        });
    }
    let mut kopf = Vec::new();
    std::fs::File::open(pfad)
        .and_then(|f| f.take(KOPF_MAX).read_to_end(&mut kopf))
        .map_err(|e| format!("{name}: Kopf nicht lesbar ({e})"))?;
    let beleg = match endung.as_str() {
        "wav" => wav_beleg(&kopf, bytes),
        "flac" => flac_beleg(&kopf, bytes),
        _ => None,
    };
    beleg.ok_or_else(|| {
        format!("{name}: kein vollständiger {endung}-Kopf oder kürzer, als der Kopf sagt")
    })
}

fn u16_le(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))
}

fn u32_le(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

/// Liest `fmt ` und `data` eines RIFF/WAVE-Kopfs. Blöcke dazwischen werden übersprungen (auf gerade Länge aufgefüllt).
/// `None`, wenn ein Block fehlt oder `data` mehr Bytes ankündigt, als die Datei hat.
fn wav_beleg(kopf: &[u8], bytes: u64) -> Option<Dateibeleg> {
    if kopf.get(0..4)? != b"RIFF" || kopf.get(8..12)? != b"WAVE" {
        return None;
    }
    let mut fmt: Option<(u16, u32, u16, u16)> = None;
    let mut i = 12usize;
    while i + 8 <= kopf.len() {
        let id = &kopf[i..i + 4];
        let groesse = u64::from(u32_le(kopf, i + 4)?);
        let inhalt = i + 8;
        if id == b"fmt " {
            let kanaele = u16_le(kopf, inhalt + 2)?;
            let rate = u32_le(kopf, inhalt + 4)?;
            let block = u16_le(kopf, inhalt + 12)?;
            let bits = u16_le(kopf, inhalt + 14)?;
            fmt = Some((kanaele, rate, block, bits));
        } else if id == b"data" {
            let (kanaele, rate, block, bits) = fmt?;
            if kanaele == 0 || rate == 0 || block == 0 {
                return None;
            }
            let vorhanden = bytes.saturating_sub(inhalt as u64);
            // 0xFFFFFFFF heisst „Länge steht woanders“: dann zählt, was da ist.
            let daten = if groesse == u64::from(u32::MAX) {
                vorhanden
            } else if groesse > vorhanden {
                return None;
            } else {
                groesse
            };
            return Some(Dateibeleg {
                art: "wav",
                bytes,
                frames: Some(daten / u64::from(block)),
                abtastrate: Some(rate),
                kanaele: Some(kanaele),
                bits: Some(bits),
            });
        }
        i = inhalt.checked_add(usize::try_from(groesse + (groesse & 1)).ok()?)?;
    }
    None
}

/// Liest den `STREAMINFO`-Block, der in jeder FLAC-Datei der erste ist (FLAC-Format, „METADATA_BLOCK_STREAMINFO“:
/// 20 Bit Rate, 3 Bit Kanäle − 1, 5 Bit Bits − 1, 36 Bit Samples je Kanal). `frames` fehlt, wenn die Zahl 0 ist
/// (unbekannt).
fn flac_beleg(kopf: &[u8], bytes: u64) -> Option<Dateibeleg> {
    if kopf.get(0..4)? != b"fLaC" || kopf.get(4)? & 0x7F != 0 {
        return None;
    }
    let b = kopf.get(18..26)?;
    let rate = (u32::from(b[0]) << 12) | (u32::from(b[1]) << 4) | (u32::from(b[2]) >> 4);
    let kanaele = u16::from((b[2] >> 1) & 0x07) + 1;
    let bits = u16::from(((b[2] & 0x01) << 4) | (b[3] >> 4)) + 1;
    let frames = (u64::from(b[3] & 0x0F) << 32)
        | (u64::from(b[4]) << 24)
        | (u64::from(b[5]) << 16)
        | (u64::from(b[6]) << 8)
        | u64::from(b[7]);
    if rate == 0 {
        return None;
    }
    Some(Dateibeleg {
        art: "flac",
        bytes,
        frames: (frames > 0).then_some(frames),
        abtastrate: Some(rate),
        kanaele: Some(kanaele),
        bits: Some(bits),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_capabilities_nennen_die_kompilierten_enginegrenzen_und_budgets() {
        let household =
            crate::ressourcen::Haushalt::neu(crate::ressourcen::Grenzen::speicherschonend())
                .unwrap();
        let value = capabilities(&household);
        assert_eq!(value["fassung"], 1);
        assert_eq!(value["protokoll"], super::super::protocol::PROTOCOL_VERSION);
        assert_eq!(value["engineVersion"], env!("CARGO_PKG_VERSION"));
        assert_eq!(
            value["grenzen"]["stimmenMaximum"],
            crate::audio::MAX_STIMMEN
        );
        assert_eq!(
            value["grenzen"]["beatRasterTakte"],
            crate::muster::MAX_TAKTE
        );
        assert_eq!(value["grenzen"]["projektPutBytes"], 16 * 1024 * 1024);
        assert_eq!(
            value["renderbudgets"]["rasterArbeitBytes"],
            crate::muster::RENDER_ARBEIT_MAX_BYTES
        );
        assert_eq!(
            value["renderbudgets"]["schnittJobBytes"],
            crate::schnitt::EXPORT_JOB_MAX_BYTES
        );
        assert_eq!(value["exportwege"]["schnitt"]["stems"], true);
        assert!(
            value["exportwege"]["beat"]["takteSemantik"]
                .as_str()
                .unwrap()
                .contains("Durchläufe")
        );
    }

    /// Die Wörter der Wege sind die des Drahts — gehalten gegen die Deserialisierung der
    /// Engine selbst und gegen die RIFF-Prüfung, nicht abgeschrieben.
    #[test]
    fn capabilities_nennen_die_welle_2_wege_mit_den_woertern_der_engine() {
        let household =
            crate::ressourcen::Haushalt::neu(crate::ressourcen::Grenzen::speicherschonend())
                .unwrap();
        let wege = capabilities(&household)["exportwege"].clone();
        for modus in wege["transfer"]["modi"].as_array().unwrap() {
            serde_json::from_value::<super::super::seq_transfer::TransferMode>(modus.clone())
                .unwrap_or_else(|e| panic!("{modus}: {e}"));
        }
        assert_eq!(wege["transfer"]["modi"].as_array().unwrap().len(), 4);
        for abgriff in wege["sequenzerStems"]["abgriffe"].as_array().unwrap() {
            serde_json::from_value::<super::super::seq_stems::SignalAbgriff>(abgriff.clone())
                .unwrap_or_else(|e| panic!("{abgriff}: {e}"));
        }
        let frames = wege["streaming"]["wavFloat32StereoFramesMax"]
            .as_u64()
            .unwrap();
        assert!(crate::schnitt::stream_pcm::pruefe_wav_frames(frames, 32).is_ok());
        assert!(crate::schnitt::stream_pcm::pruefe_wav_frames(frames + 1, 32).is_err());
        assert_eq!(wege["deckplan"]["zeilenMaximum"], crate::deck::MAX_KANAELE);
        assert_eq!(wege["vorschau"]["paareMaximum"], preview::MAX_PAIRS);
        let grenzen = capabilities(&household)["grenzen"].clone();
        assert_eq!(grenzen["beatFolgenDurchlaeufe"], 256);
        assert_eq!(grenzen["beatProjektTakte"], 4096);
        assert_eq!(grenzen["beatRasterTakte"], crate::muster::MAX_TAKTE);
        // Die Vorschaupaare sind eine Exportwurzel, damit die Seite sie abspielt.
        assert!(exportwurzeln().contains(&preview::vorschau_ordner()));
        assert!(exportwurzeln().contains(&crate::muster::proben_ordner()));
    }

    #[test]
    fn mcp_capabilities_ressourcen_folgen_dem_aktiven_haushalt() {
        let mut limits = crate::ressourcen::Grenzen::speicherschonend();
        limits.cpu_einheiten = 3;
        let household = crate::ressourcen::Haushalt::neu(limits).unwrap();
        let value = capabilities(&household);
        assert_eq!(value["ressourcen"]["cpuEinheiten"], 3);
        assert_eq!(value["ressourcen"]["bytesGesamt"], limits.bytes_gesamt);
        assert_eq!(
            value["ressourcen"]["reserveBytesLive"],
            limits.reserve_bytes_live
        );
        assert_eq!(value["ressourcen"]["laufend"], 0);
    }

    /// Ein WAV-Kopf wie der der Engine (44 Bytes, Float32 = Formatart 3), dazu `frames` Frames Stille.
    fn wav(
        kanaele: u16,
        rate: u32,
        bits: u16,
        frames: u32,
        zusatz: Option<(&[u8; 4], &[u8])>,
    ) -> Vec<u8> {
        let block = kanaele * bits / 8;
        let daten = frames * u32::from(block);
        let mut v = Vec::new();
        v.extend_from_slice(b"RIFF");
        v.extend_from_slice(&0u32.to_le_bytes());
        v.extend_from_slice(b"WAVE");
        v.extend_from_slice(b"fmt ");
        v.extend_from_slice(&16u32.to_le_bytes());
        v.extend_from_slice(&3u16.to_le_bytes());
        v.extend_from_slice(&kanaele.to_le_bytes());
        v.extend_from_slice(&rate.to_le_bytes());
        v.extend_from_slice(&(rate * u32::from(block)).to_le_bytes());
        v.extend_from_slice(&block.to_le_bytes());
        v.extend_from_slice(&bits.to_le_bytes());
        if let Some((id, inhalt)) = zusatz {
            v.extend_from_slice(id);
            v.extend_from_slice(&(inhalt.len() as u32).to_le_bytes());
            v.extend_from_slice(inhalt);
            if inhalt.len() % 2 == 1 {
                v.push(0);
            }
        }
        v.extend_from_slice(b"data");
        v.extend_from_slice(&daten.to_le_bytes());
        v.resize(v.len() + daten as usize, 0);
        let riff = (v.len() - 8) as u32;
        v[4..8].copy_from_slice(&riff.to_le_bytes());
        v
    }

    #[test]
    fn wav_beleg_liest_frames_rate_kanaele_und_bits() {
        let d = wav(2, 48_000, 32, 192_000, None);
        let b = wav_beleg(&d, d.len() as u64).expect("lesbarer Kopf");
        assert_eq!(b.art, "wav");
        assert_eq!(b.bytes, 44 + 192_000 * 8);
        assert_eq!(b.frames, Some(192_000));
        assert_eq!(b.abtastrate, Some(48_000));
        assert_eq!(b.kanaele, Some(2));
        assert_eq!(b.bits, Some(32));
    }

    #[test]
    fn wav_beleg_springt_ueber_fremde_bloecke_mit_ungerader_laenge() {
        let d = wav(2, 44_100, 16, 1000, Some((b"LIST", &b"abc"[..])));
        let b = wav_beleg(&d, d.len() as u64).expect("LIST davor ist erlaubt");
        assert_eq!(b.frames, Some(1000));
        assert_eq!(b.abtastrate, Some(44_100));
        assert_eq!(b.bits, Some(16));
    }

    /// Rot, wenn die Datei kürzer ist, als ihr Kopf sagt — und die Kontrolle: dieselbe Datei ganz ist belegt.
    #[test]
    fn wav_beleg_weist_eine_abgeschnittene_datei_ab() {
        let d = wav(2, 48_000, 32, 100, None);
        assert!(
            wav_beleg(&d, d.len() as u64).is_some(),
            "Kontrolle: ganz ist sie lesbar"
        );
        let kurz = &d[..d.len() - 8];
        assert_eq!(
            wav_beleg(kurz, kurz.len() as u64),
            None,
            "acht Bytes zu wenig"
        );
        assert_eq!(wav_beleg(b"RIFX\0\0\0\0WAVE", 12), None, "kein RIFF");
        assert_eq!(wav_beleg(&d[..30], 30), None, "Kopf ohne data");
    }

    #[test]
    fn flac_beleg_liest_streaminfo() {
        // STREAMINFO: 44100 Hz, 2 Kanäle, 24 Bit, 123456 Samples je Kanal.
        let (rate, kanaele, bits, frames) = (44_100u64, 2u64, 24u64, 123_456u64);
        let feld = (rate << 44) | ((kanaele - 1) << 41) | ((bits - 1) << 36) | frames;
        let mut d = Vec::new();
        d.extend_from_slice(b"fLaC");
        d.extend_from_slice(&[0x80, 0, 0, 34]);
        d.extend_from_slice(&[0; 10]);
        d.extend_from_slice(&feld.to_be_bytes());
        d.extend_from_slice(&[0; 16]);
        let b = flac_beleg(&d, 5000).expect("STREAMINFO lesbar");
        assert_eq!(b.art, "flac");
        assert_eq!(b.bytes, 5000);
        assert_eq!(b.abtastrate, Some(44_100));
        assert_eq!(b.kanaele, Some(2));
        assert_eq!(b.bits, Some(24));
        assert_eq!(b.frames, Some(123_456));
        // Kontrolle: ein anderer erster Block ist kein STREAMINFO.
        d[4] = 0x84;
        assert_eq!(flac_beleg(&d, 5000), None);
    }

    fn testordner(name: &str) -> PathBuf {
        let o = std::env::temp_dir().join(format!("hades-probe-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&o);
        std::fs::create_dir_all(&o).unwrap();
        o
    }

    /// Nur aus den Exportordnern, nur Exportdateien — und ein `..`, der hinausführt, bleibt draussen.
    #[test]
    fn kopierbar_nimmt_nur_exportdateien_aus_den_wurzeln() {
        let wurzel = testordner("wurzel");
        let fremd = testordner("fremd");
        let drin = wurzel.join("mix.wav");
        let draussen = fremd.join("geheim.wav");
        let text = wurzel.join("notiz.txt");
        for p in [&drin, &draussen, &text] {
            std::fs::write(p, b"x").unwrap();
        }
        let wurzeln = [wurzel.clone()];
        assert_eq!(
            kopierbar(&drin, &wurzeln).unwrap(),
            std::fs::canonicalize(&drin).unwrap()
        );
        assert!(kopierbar(&draussen, &wurzeln).is_err(), "fremder Ordner");
        let ausbruch = wurzel
            .join("..")
            .join(fremd.file_name().unwrap())
            .join("geheim.wav");
        assert!(kopierbar(&ausbruch, &wurzeln).is_err(), "Ausbruch mit ..");
        assert!(kopierbar(&text, &wurzeln).is_err(), "keine Exportdatei");
        assert!(
            kopierbar(&wurzel.join("fehlt.wav"), &wurzeln).is_err(),
            "gibt es nicht"
        );
        assert!(kopierbar(Path::new(""), &wurzeln).is_err(), "leer");
        // Kontrolle: Mit dem fremden Ordner als Wurzel ist dieselbe Datei kopierbar — die Wache misst die Wurzel.
        assert!(kopierbar(&draussen, std::slice::from_ref(&fremd)).is_ok());
        let _ = std::fs::remove_dir_all(&wurzel);
        let _ = std::fs::remove_dir_all(&fremd);
    }

    #[test]
    fn dateibeleg_liest_die_platte_und_sagt_warum_nicht() {
        let o = testordner("beleg");
        let p = o.join("mix.wav");
        std::fs::write(&p, wav(2, 48_000, 32, 480, None)).unwrap();
        let b = dateibeleg(&p).unwrap();
        assert_eq!((b.bytes, b.frames), (44 + 480 * 8, Some(480)));
        let cue = o.join("mix.cue");
        std::fs::write(&cue, b"TITLE \"x\"\n").unwrap();
        assert_eq!(dateibeleg(&cue).unwrap().art, "cue");
        let grund = dateibeleg(&o.join("fehlt.wav")).unwrap_err();
        assert!(grund.contains("fehlt.wav"), "{grund}");
        std::fs::write(&p, b"RIFF").unwrap();
        assert!(dateibeleg(&p).is_err(), "kaputter Kopf");
        let _ = std::fs::remove_dir_all(&o);
    }

    #[test]
    fn download_name_ist_ascii() {
        assert_eq!(
            download_name(Path::new("C:/x/mix-t1-3.wav")),
            "mix-t1-3.wav"
        );
        assert_eq!(
            download_name(Path::new("C:/x/Übergang 1.wav")),
            "_bergang_1.wav"
        );
    }
}
