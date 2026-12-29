//! Der Steuer-Pfad: HTTP liefert die Oberfläche aus, WebSocket trägt die Befehle.

/// Ausdrückliches Aufräumen nie übernommener abgeleiteter Dateien.
mod abgeleitet_aufraeumen;
/// `GET /abgriff`: die Bilder des Live-Abgriffs als WebSocket.
mod abgriff;
mod analyse_auftraege;
/// Benannte Layouts und Pinnwand ausdrücklich im Datenordner sichern.
mod anordnungen;
mod arrangement_audio;
mod aufnahme_pruefung;
mod aufnahmen;
/// `GET /beatgeraete`: der Katalog der Beatgeräte.
mod beatgeraete;
mod datei_analyse;
/// „Datei öffnen …“: das Dateifenster von Windows für die Oberfläche.
mod dateidialog;
/// Die Oberfläche und fertige Audiodateien von der Platte.
mod dateidienst;
mod deck_stream;
mod deckplan;
mod deckstueck;
mod decktempo;
/// Eine Diagnosekennung über Adapter, Engine und Grafik.
mod diagnose;
/// Das Echo eines Kanals rastet auf das Tempo seines Decks.
mod echotempo;
mod effektfolgen;
mod exportziele;
mod geraetewechsel;
mod grafikfehler;
mod griffe;
// Der Regler am Lautsprecher des Studios überdauert Stück und Neustart.
mod hoerpegel;
/// Die Host-Schranke vor jedem Weg, gegen DNS-Rebinding.
mod hostschutz;
mod kontext;
mod mustervorhoeren;
/// Der automatische Neuaufbau nach einem Geräteausfall.
mod neuaufbau;
/// Die Route des Ohrs: was die Summe gerade tut und wer in ihr klingt.
mod ohr;
mod projekte;
mod protocol;
/// Die Aufnahme dessen, was andere Programme am Rechner spielen.
mod rechneraufnahme;
mod sampler_broker;
mod sampler_worker;
/// Die freie Aufnahme in den Sequenzer.
mod seq_aufnahme;
mod seq_freeze;
mod seq_herkunft;
/// Wie eine Spur über ihr Muster klingt, gerechnet, bevor sie erklingt.
mod seq_klangbild;
mod seq_kontext;
/// `seqKreis`: Takte, die rundlaufen.
mod seq_kreis;
mod seq_projekt;
/// `seqRendern` mit `projekt`: der Beat des Studios als Datei.
mod seq_rendern;
mod seq_stems;
mod seq_transfer;
/// Das Startpult: einmal je Lauf ein gesichertes Pult laden, sobald die Ausgabe läuft.
mod startpult;
mod state;
/// Ein Statusbild je Takt für alle Verbindungen.
mod statusbild;
/// Die gewählte Stimme des Sequenzers, eine Wahl je Adresse.
mod stimme;
mod stimmwahl;
/// Ein gebautes Stück hören, bevor es geschrieben ist.
mod stueck_vorschau;
mod sync;
/// Wer hat es gestellt: der Urheber einer Änderung, im Steuerpfad geführt.
mod urheber;
mod vergleich;
pub(crate) mod vorhoeren;
mod wellen;
mod ws;
mod zeitlinienclips;
/// Dieselbe Bank als Bank eines nahtlosen Tauschs.
#[cfg(test)]
pub(crate) use zeitlinienclips::bank_fuer_tausch_test as zeitlinienbank_fuer_tausch_test;
/// Der Bankbau ohne Haushalt für den Render-Vergleich am echten Mixer.
#[cfg(test)]
pub(crate) use zeitlinienclips::bank_fuer_test as zeitlinienbank_fuer_test;

pub use protocol::{Deckinhalt, GespeichertesMuster, PROTOCOL_VERSION, XfadeSeite};
// Der Offline-Render (`muster::rechne`) braucht das Effektpaar der Stimmen:
// dieselbe Wahl, dieselbe Rechnung wie der Steuer-Pfad. Ein zweiter Weg zu
// denselben Sekunden waere eine zweite Wahrheit ueber den Klang.
pub use protocol::{EffektWahl, seq_fx_werte};
// Der Stimmenkanalzug eines Projekts, wie ihn das Klangladen liest.
pub(crate) use state::projekt_kanalzug;

// Nur die Tests bauen eine Rampe von Hand zusammen: Im Produktionsweg kommt sie
// aus dem Spiegel des angesprochenen Sequenzers
// (`state.seq(..).seq_automation().into()`), und dort nennt niemand den Typ beim
// Namen. Ohne `cfg(test)` waere das in einem Binary ein toter Re-Export.
pub use echotempo::starte_waechter as starte_echotempo_waechter;
pub use hoerpegel::{sichere as sichere_hoerpegel, starte as starte_hoerpegel};
pub use neuaufbau::starte_neuaufbau_waechter;
#[cfg(test)]
pub use protocol::{AutoZielWahl, AutomationBericht};
#[cfg(test)]
pub(crate) use sampler_broker::{
    Quellreserve as SamplerQuellreserve, quelle as sampler_quelle_fuer_test,
    source_key as sampler_source_key_fuer_test,
};
pub use startpult::starte_startpult_waechter;
pub use state::{ANZAHL_HOTCUES, AppState, Groove, SeqKanalzug};
pub use sync::starte_waechter;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::Router;
use axum::extract::{Path as Pfad, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use tracing::error;

/// Platzhalter in `ui/index.html`, der beim Ausliefern durch das Sitzungstoken
/// ersetzt wird. Steht bewusst in der Datei und nicht im Code, damit die
/// Oberfläche ohne Engine im Browser geöffnet werden kann, ohne dass ein
/// echtes Token im Quelltext liegt.
const TOKEN_PLATZHALTER: &str = "%HADES_TOKEN%";

/// Platzhalter für die Nonce der Content-Security-Policy.
///
/// Sie steht im `nonce`-Attribut des einen Inline-Skripts jeder Seite — des
/// Fünfzeilers, der das Thema aus `localStorage` liest, bevor das erste
/// Bild steht. Ohne ihn müsste `script-src` entweder `'unsafe-inline'`
/// erlauben (dann schützt die Richtlinie nichts mehr) oder das Skript in
/// eine Datei wandern (dann steht ein blockierender Rundlauf im kritischen
/// Pfad, und beim Start blitzt das dunkle Pult auf).
const NONCE_PLATZHALTER: &str = "%HADES_NONCE%";

/// Die Content-Security-Policy jeder ausgelieferten Seite.
///
/// `{n}` wird durch die Nonce dieser einen Antwort ersetzt, `{zeigt}` und `{in}`
/// durch die Rahmenregel der Seite.
const CSP_VORLAGE: &str = "default-src 'none'; \
     script-src 'self' 'nonce-{n}'; \
     style-src 'self'; \
     img-src 'self' data:; \
     connect-src 'self' ws://127.0.0.1:* ws://localhost:*; \
     font-src 'self'; \
     frame-src {zeigt}; \
     frame-ancestors {in}; \
     base-uri 'none'; \
     form-action 'none'";

/// Welche Seite in welcher liegen darf.
///
/// Der Schnitt ist ein Reiter des Hauptfensters und liegt dort in einem `<iframe>`.
/// Dafür genügt genau ein Paar: Die Hauptseite darf Seiten der eigenen Herkunft
/// zeigen, und der Schnitt darf in einer Seite der eigenen Herkunft liegen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rahmen {
    /// Zeigt keine Seite in einem Rahmen und liegt in keinem.
    Keiner,
    /// Die Hauptseite: Sie zeigt den Schnitt.
    Zeigt,
    /// Der Schnitt: Er liegt in der Hauptseite.
    Liegt,
}

impl Rahmen {
    fn von(datei: &str) -> Self {
        match datei {
            "index.html" => Rahmen::Zeigt,
            "schnitt.html" => Rahmen::Liegt,
            _ => Rahmen::Keiner,
        }
    }

    /// Die Werte für `frame-src`, `frame-ancestors` und `X-Frame-Options`.
    fn werte(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Rahmen::Keiner => ("'none'", "'none'", "DENY"),
            Rahmen::Zeigt => ("'self'", "'none'", "DENY"),
            Rahmen::Liegt => ("'none'", "'self'", "SAMEORIGIN"),
        }
    }

    /// Die vollständige Richtlinie einer Antwort.
    fn csp(self, nonce: &str) -> String {
        let (zeigt, in_wem, _) = self.werte();
        CSP_VORLAGE
            .replace("{n}", nonce)
            .replace("{zeigt}", zeigt)
            .replace("{in}", in_wem)
    }
}

/// Zieht eine frische Nonce für genau eine Auslieferung.
///
/// Je Antwort neu. Eine Nonce, die sich wiederholt, könnte aus einer früheren
/// Antwort abgeschrieben und in ein eingeschleustes Skript gesetzt werden.
fn csp_nonce() -> String {
    let mut bytes = [0u8; 16];
    if crate::zufall::fuelle(&mut bytes).is_err() {
        return String::new();
    }
    let mut s = String::with_capacity(32);
    for b in bytes {
        use std::fmt::Write as _;
        // schreibt in einen String, kann nicht fehlschlagen
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// Wo die Oberfläche liegt: `HADES_UI_DIR`, sonst beim Programm, sonst `ui` im
/// Arbeitsordner.
pub fn ui_verzeichnis() -> PathBuf {
    crate::orte::ui()
}

/// Baut die Routen.
///
/// `/` und `/index.html` gehen durch den Token-Handler, alles andere holt der
/// Dateidienst aus dem UI-Verzeichnis. Er lässt keinen Pfad hinaus und liefert jede
/// Datei so, dass der Browser vor der Benutzung nachfragt.
pub fn router(state: Arc<AppState>) -> Router {
    let analysebuch = Arc::new(analyse_auftraege::Auftragsbuch::default());
    let dateien = dateidienst::oberflaeche(ui_verzeichnis());

    Router::new()
        .route("/", get(index))
        .route("/index.html", get(index))
        // Eindeutige Zuordnung der antwortenden Engine zu EXE, UI und versiegeltem
        // Runtimepaket. Die Route bleibt rein lesend und die Engine bindet ausschliesslich
        // an Loopback.
        .route("/laufzeit", get(laufzeit))
        .route("/diagnose", get(diagnose::lesen))
        // Die Schnittfläche. Eigene Seite, eigenes Fenster - und darum
        // nicht in `panels.js` als Tafel registriert: Sie soll nicht bei
        // den anderen Tafeln auftauchen.
        .route("/schnitt.html", get(schnitt))
        // Die 3D-Ansicht eines Decks: eigene Seite, eigenes Fenster, über `liefere_html`.
        .route("/welle3d.html", get(welle3d))
        .route("/ws", get(ws::upgrade))
        // Die Messbilder für Live-Ansichten, mit derselben Prüfung der Herkunft wie `/ws`.
        .route("/abgriff", get(abgriff::upgrade))
        .route("/wellenform/{deck}", get(wellenform))
        .route("/wellenform-datei", get(wellenform_datei))
        .route("/datei-analyse", get(datei_analyse::lesen))
        .route("/wellen-ausschnitt", get(wellen_ausschnitt))
        .route("/wellen-samples", get(wellen_samples))
        // Slice-Vorschlaege der Schnittseite. Dieselbe Tokenpruefung und dasselbe
        // `pfad_erlaubt` wie die drei Wellenrouten darueber - sie nimmt ebenfalls einen
        // vom Client gewaehlten Pfad entgegen.
        .route("/schnitt-slices", get(schnitt_slices))
        .route("/schnitt-lautheit", get(schnitt_lautheit))
        // Noten- und Groove-Vorschlaege aus Audio. Dieselbe Tokenpruefung und dasselbe
        // `pfad_erlaubt` wie die Routen darueber.
        .route("/noten-vorschlag", get(noten_vorschlag))
        .route(
            "/noten-vorschlag-abbruch",
            axum::routing::post(noten_abbruch),
        )
        // Spektrogramm und spektrale Daempfung. Ihre Handler stehen in `wellen.rs` neben
        // dem Weg von der Route zum Auftrag.
        .merge(wellen::spektrum_routen())
        // Die Quellentrennung. Die Routen sind da, das Werkzeug ist aus: Ohne den
        // Schalter antwortet `/stems-trennen` mit einem Satz statt mit einer Rechnung.
        .merge(wellen::stems_routen())
        // Gesang umformen: Auftrag, Fortschritt, Abbruch; das Original bleibt.
        .merge(stimme::routen())
        // Das Ohr: `GET /ohr`. Rein lesend, mit Token — die Antwort beschreibt, was gerade gespielt
        // wird.
        .merge(ohr::routes(state.clone()))
        .merge(exportziele::routes())
        .merge(deckplan::routes())
        .merge(dateidialog::routes())
        .merge(analyse_auftraege::routes())
        // Die Schnittprojekte. Vier Routen, dieselbe Tokenpruefung wie oben: Der Client
        // sucht sich hier einen Namen aus.
        .route("/aufnahmen", get(aufnahmen::liste))
        .route("/projekte", get(projekte::liste))
        // Was im Papierkorb liegt, nur lesend; zurück geht es mit `/projekt-zurueckholen`.
        .route("/projekte-geloescht", get(projekte::papierkorb::geloeschte))
        .route("/projekt-staende", get(projekte::staende::liste))
        .route("/projekt-stand", get(projekte::staende::lesen))
        // Der Katalog der Beatgeräte, rein lesend, mit Token.
        .route("/beatgeraete", get(beatgeraete::katalog))
        // Der Stand der Klangbänke: geladen, lädt, fehlt.
        .route("/klangbaenke", get(beatgeraete::klangbaenke))
        // Eigene Presets der Beatgeräte: Liste, Sichern, in den Papierkorb.
        .route("/beatgeraet-presets", get(beatgeraete::presets::presets))
        .route(
            "/beatgeraet-preset",
            axum::routing::put(beatgeraete::presets::preset_sichern)
                .delete(beatgeraete::presets::preset_loeschen),
        )
        .route("/seq-projekt", get(seq_projekt::snapshot))
        .route("/seq-freeze", axum::routing::put(seq_freeze::prepare))
        .route("/seq-klangbild", get(seq_klangbild::lesen))
        .route(
            "/abgeleitet-aufraeumen",
            get(abgeleitet_aufraeumen::trockenlauf).post(abgeleitet_aufraeumen::loeschlauf),
        )
        .route(
            "/seq-transfer",
            get(seq_transfer::read).put(seq_transfer::start),
        )
        .route("/seq-transfer/abbrechen", post(seq_transfer::cancel))
        .route("/seq-transfer/zurueck", post(seq_transfer::zurueck))
        .route("/seq-herkunft", get(seq_herkunft::lesen))
        // Die benannten Anordnungen der Oberfläche samt Pinnwand, ausdrücklich gesichert.
        .route(
            "/anordnungen",
            get(anordnungen::lesen).put(anordnungen::schreiben),
        )
        .route(
            "/kanal-effekte",
            get(effektfolgen::lesen).put(effektfolgen::schreiben),
        )
        .route(
            "/seq-kontext",
            get(seq_kontext::lesen).put(seq_kontext::melden),
        )
        .route(
            "/projekt-paket/vorbereiten",
            get(projekte::pakete::vorbereiten),
        )
        .route("/projekt-paket", post(projekte::pakete::starten))
        .route("/projekt-paket/status", get(projekte::pakete::status))
        .route(
            "/projekt-paket/abbrechen",
            post(projekte::pakete::abbrechen),
        )
        .route("/projekt-paket/oeffnen", post(projekte::pakete::oeffnen))
        .route(
            "/projekt",
            get(projekte::lesen)
                .put(projekte::sichern_route)
                .delete(projekte::loeschen),
        )
        .route(
            "/projekt-zurueckholen",
            post(projekte::papierkorb::zurueckholen),
        )
        .fallback_service(dateien)
        .layer(axum::middleware::from_fn_with_state(
            (state.clone(), analysebuch.clone()),
            analyse_auftraege::schuetzen,
        ))
        .layer(axum::Extension(analysebuch))
        .layer(axum::middleware::from_fn(grafikfehler::begleiten))
        // Aussen um die Grafikdiagnose: Sie sieht deren Kennung im Antwortkopf.
        .layer(axum::middleware::from_fn(diagnose::begleiten))
        // Ganz außen: Unter fremdem Rechnernamen antwortet kein Weg, auch nicht die Seite mit dem Token.
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            hostschutz::pruefen,
        ))
        .with_state(state)
}

/// Liefert die Identitaet genau des Prozesses, der diese Antwort erzeugt.
///
/// Ein Release-Starter setzt `HADES_RUNTIME_MANIFEST`. Der Inhalt bleibt Teil der
/// Antwort, damit Quellcommit und Datei-Hashes gegen das aktive Paket geprueft
/// werden koennen.
async fn laufzeit() -> Response {
    match laufzeit_bericht() {
        Ok(bericht) => ([(header::CACHE_CONTROL, "no-store")], axum::Json(bericht)).into_response(),
        Err(grund) => (StatusCode::INTERNAL_SERVER_ERROR, grund).into_response(),
    }
}

fn laufzeit_bericht() -> Result<serde_json::Value, String> {
    let exe =
        std::env::current_exe().map_err(|e| format!("Enginepfad ist nicht bestimmbar: {e}"))?;
    let ui = absoluter_laufzeitpfad(ui_verzeichnis())?;
    let manifest_pfad = manifest_pfad();
    let manifest = match manifest_pfad.as_deref() {
        Some(pfad) => Some(manifest_lesen(pfad)?),
        None => None,
    };
    let legacy = manifest.is_none();
    let fassung = fassungsangaben(&exe, &ui, manifest_pfad.as_deref());
    Ok(serde_json::json!({
        "pid": std::process::id(),
        "engineVersion": env!("CARGO_PKG_VERSION"),
        "protocolVersion": PROTOCOL_VERSION,
        "executable": exe,
        "uiDirectory": ui,
        "runtimeManifestPath": manifest_pfad,
        "runtimeManifest": manifest,
        "legacy": legacy,
        "runtimeBundle": fassung.paket,
        "buildProfile": fassung.profil,
        "executableBytes": fassung.exe_bytes,
        "executableModifiedUnixMs": fassung.exe_geaendert_ms,
        "executableInBundle": fassung.exe_im_paket,
        "uiDirectoryInBundle": fassung.ui_im_paket,
        "leistungsprofil": crate::ressourcen::performance_profile::current(),
    }))
}

/// Wo das Manifest des laufenden Pakets liegt. Ohne Paket `None`. Der Starter nennt es; in einem heruntergeladenen Paket liegt es
/// neben der Oberfläche.
fn manifest_pfad() -> Option<PathBuf> {
    std::env::var_os("HADES_RUNTIME_MANIFEST")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            let neben = ui_verzeichnis().parent()?.join("manifest.json");
            neben.is_file().then_some(neben)
        })
}

/// Das Manifest, wenn die Engine wirklich die Oberfläche dieses Pakets ausliefert. Nur dann gelten seine Prüfsummen für sie.
fn manifest_der_oberflaeche() -> Option<serde_json::Value> {
    let pfad = manifest_pfad()?;
    let ui = absoluter_laufzeitpfad(ui_verzeichnis()).ok()?;
    gleicher_ort(&ui, &pfad.parent()?.join("ui")).then_some(())?;
    manifest_lesen(&pfad).ok()
}

/// Liest das Paketmanifest. Ein UTF-8-BOM davor wird abgeschnitten.
fn manifest_lesen(pfad: &Path) -> Result<serde_json::Value, String> {
    let bytes =
        std::fs::read(pfad).map_err(|e| format!("Runtime-Manifest ist nicht lesbar: {e}"))?;
    let ohne_bom = bytes
        .strip_prefix(b"\xEF\xBB\xBF")
        .unwrap_or(bytes.as_slice());
    serde_json::from_slice::<serde_json::Value>(ohne_bom)
        .map_err(|e| format!("Runtime-Manifest ist kein gueltiges JSON: {e}"))
}

/// Jedes Feld ist eine Beobachtung am laufenden Prozess, keine Behauptung: Was sich
/// nicht feststellen laesst, ist `None` und am Draht `null`.
#[derive(Debug, PartialEq)]
struct Fassungsangaben {
    /// `runtimeBundle`: die Kennung des Pakets — der Ordner, in dem `manifest.json`
    /// liegt.
    paket: Option<String>,
    profil: &'static str,
    /// `executableBytes`: Groesse der laufenden EXE.
    exe_bytes: Option<u64>,
    /// `executableModifiedUnixMs`: Aenderungszeit der EXE — bei einem Paket
    /// die Zeit des Baus, weil `Copy-Item` sie mitnimmt.
    exe_geaendert_ms: Option<u64>,
    /// `executableInBundle`: Liegt die laufende EXE im Paketordner? Ohne
    /// Paket `None`.
    exe_im_paket: Option<bool>,
    /// `uiDirectoryInBundle`: Liefert die Engine genau `<paket>/ui` aus? Nur
    /// dann gelten die Summen des Manifests fuer die Dateien, die sie
    /// ausliefert. Ohne Paket `None`.
    ui_im_paket: Option<bool>,
}

fn fassungsangaben(exe: &Path, ui: &Path, manifest_pfad: Option<&Path>) -> Fassungsangaben {
    let paketordner = manifest_pfad.and_then(Path::parent);
    let datei = std::fs::metadata(exe).ok();
    Fassungsangaben {
        paket: paketordner
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned()),
        profil: if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        exe_bytes: datei.as_ref().map(std::fs::Metadata::len),
        exe_geaendert_ms: datei
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|zeit| zeit.duration_since(std::time::UNIX_EPOCH).ok())
            .and_then(|dauer| u64::try_from(dauer.as_millis()).ok()),
        exe_im_paket: paketordner.map(|ordner| liegt_in(exe, ordner)),
        ui_im_paket: paketordner.map(|ordner| gleicher_ort(ui, &ordner.join("ui"))),
    }
}

/// Liegt `pfad` in `ordner`? Beide ueber `canonicalize` aufgeloest — unter
/// Windows also ohne `..`, mit der Schreibung, die auf der Platte steht, und
/// ohne Kurznamen. Was sich nicht aufloesen laesst (geloescht, nie da),
/// liegt nirgends.
fn liegt_in(pfad: &Path, ordner: &Path) -> bool {
    match (std::fs::canonicalize(pfad), std::fs::canonicalize(ordner)) {
        (Ok(pfad), Ok(ordner)) => pfad.starts_with(ordner),
        _ => false,
    }
}

/// Bezeichnen zwei Pfade denselben Ort? Aufgeloest wie bei `liegt_in`.
fn gleicher_ort(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

fn absoluter_laufzeitpfad(pfad: PathBuf) -> Result<PathBuf, String> {
    if pfad.is_absolute() {
        Ok(pfad)
    } else {
        std::env::current_dir()
            .map(|basis| basis.join(pfad))
            .map_err(|e| format!("Arbeitsverzeichnis ist nicht bestimmbar: {e}"))
    }
}

/// Liefert die Wellenform eines Decks als binäre `.wfm`-Datei aus.
///
/// Bewusst über HTTP und nicht durch den WebSocket: Ein Fünf-Minuten-Track hat rund
/// 100.000 Spitzenwerte. Als JSON durch die Leitung geschoben friert die Oberfläche
/// beim Laden 10–30 ms ein und ruckelt danach durch die Speicherbereinigung.
#[derive(serde::Deserialize, Default)]
struct WellenVersionsAnfrage {
    v: Option<u32>,
}

async fn wellenform(
    State(state): State<Arc<AppState>>,
    Pfad(deck): Pfad<String>,
    Query(anfrage): Query<WellenVersionsAnfrage>,
) -> Response {
    let Some(id) = crate::deck::DeckId::von_kurz(&deck) else {
        return (StatusCode::NOT_FOUND, "unbekanntes Deck").into_response();
    };
    match state.deck_wellenstand(id) {
        Some(welle) if anfrage.v.is_some_and(|v| v != welle.stand) => (
            StatusCode::CONFLICT,
            "Die angefragte Deck-Wellenform wurde ersetzt.",
        )
            .into_response(),
        Some(welle) => (
            [
                (header::CONTENT_TYPE, "application/octet-stream"),
                // Altclients ohne v erhalten den aktuellen belegten Stand.
                (header::CACHE_CONTROL, "no-cache"),
            ],
            [
                ("x-hades-wellen-stand", welle.stand.to_string()),
                (
                    "x-hades-track-generation",
                    welle.track_generation.to_string(),
                ),
                ("x-hades-quellen-fassung", welle.quellenfassung),
            ],
            welle.bytes.to_vec(),
        )
            .into_response(),
        None => match state.track_info(id) {
            Some(info) => {
                if let Some(fehler) = grafikfehler::deckfehler(id, info.generation) {
                    // Nur ein neuer HTTP-Versuch startet den fehlgeschlagenen Hintergrundjob erneut.
                    deck_stream::wiederhole_wellenform(state.clone(), id, info.generation);
                    fehler
                } else {
                    (
                        StatusCode::SERVICE_UNAVAILABLE,
                        "Wellenform wird vorbereitet.",
                    )
                        .into_response()
                }
            }
            None => (StatusCode::NOT_FOUND, "kein Track in diesem Deck").into_response(),
        },
    }
}

/// Wonach `/wellenform-datei` gefragt wird.
#[derive(serde::Deserialize)]
struct WellenAnfrage {
    pfad: String,
    /// Dasselbe Sitzungstoken wie beim WebSocket. Siehe `wellenform_datei`.
    #[serde(default)]
    token: String,
    /// Nur der gehaltene Originalkopf fuer den Relink-Vergleich, ohne Pyramidenrechnung.
    #[serde(default)]
    kopf: bool,
}

/// Liefert die Wellenform einer beliebigen Datei — nicht nur eines Decks.
async fn wellenform_datei(
    State(state): State<Arc<AppState>>,
    Query(anfrage): Query<WellenAnfrage>,
) -> Response {
    // Dasselbe Token wie am WebSocket — wie bei `/wellen-ausschnitt`, das es aus
    // demselben Grund verlangt.
    if !state.token_stimmt(&anfrage.token) {
        // Dieselbe Meldung wie bei einem verbotenen Pfad. Zwei verschiedene Antworten
        // waeren ein Orakel.
        return (StatusCode::NOT_FOUND, "Datei nicht lesbar").into_response();
    }

    let roh = std::path::PathBuf::from(&anfrage.pfad);
    let erlaubt = match crate::server::ws::pfad_erlaubt(&roh, &state) {
        Ok(p) => p,
        Err(grund) => return (StatusCode::NOT_FOUND, grund).into_response(),
    };

    // Rate, Originalkanaele und spielbare Frames stammen aus derselben budgetierten
    // Quellenprobe unter Haltung; HWS1 dagegen ist immer Stereo.
    if anfrage.kopf {
        return match wellen::quellenkopf(state.ressourcen(), erlaubt).await {
            Ok((kopf, haltung)) => {
                let mut antwort = (
                    [(header::CACHE_CONTROL, "private, no-cache")],
                    axum::Json(serde_json::json!({
                        "abtastrate": kopf.abtastrate,
                        "kanaele": kopf.kanaele,
                        "frames": kopf.frames,
                    })),
                )
                    .into_response();
                // Derselbe Kopf wie an der Welle, aus der gehaltenen Fassung derselben Probe. Eine offene Schnittseite
                // fragt damit beim Zurückkehren, ob ihre gezeichnete Welle noch zur Datei gehört — ohne die Welle neu zu
                // holen.
                if let Some(fassung) = wellen::wellen_quellenfassung(haltung.fassung())
                    && let Ok(wert) = axum::http::HeaderValue::from_str(&fassung)
                {
                    antwort
                        .headers_mut()
                        .insert("x-hades-quellen-fassung", wert);
                }
                antwort
            }
            Err(e) => wellen::auftragsfehler_antwort(&e),
        };
    }

    // Identische kalte Anfragen teilen Quellenprobe und Gesamtwelle. Wird die
    // HTTP-Zukunft abgebrochen, meldet die Brokerwache ihren Verbraucher ab; der
    // letzte Verbraucher setzt damit das kooperative Abbruchsignal für Decoder- und
    // Pyramidenfenster.
    let arbeit = wellen::gesamtwellenform(state.ressourcen(), erlaubt).await;

    match arbeit {
        Ok(leihe) => (
            [
                (header::CONTENT_TYPE, "application/octet-stream"),
                // Der Browser muss nachfragen, weil dieselbe Pfad-URL später
                // eine neue Dateifassung bezeichnen kann. Der Broker erkennt
                // die Fassung und liefert den Cachetreffer ohne Neuberechnung.
                (header::CACHE_CONTROL, "private, no-cache"),
            ],
            [(
                "x-hades-quellen-fassung",
                leihe.quellenfassung().to_string(),
            )],
            wellen::antwortbytes(leihe),
        )
            .into_response(),
        Err(crate::ressourcen::broker::Brokerfehler::Worker(e)) => {
            error!(fehler = %e, "Wellenform-Analyse abgestuerzt");
            (StatusCode::INTERNAL_SERVER_ERROR, "Analyse abgestürzt").into_response()
        }
        Err(e) => wellen::auftragsfehler_antwort(&e),
    }
}

/// Wonach `/wellen-ausschnitt` gefragt wird.
#[derive(serde::Deserialize)]
struct AusschnittAnfrage {
    pfad: String,
    /// Anfang des sichtbaren Bereichs in Sekunden.
    von_s: f64,
    /// Ende des sichtbaren Bereichs in Sekunden. Muss größer sein als `von_s`.
    bis_s: f64,
    /// Wieviele Spalten die Anzeige höchstens zeichnen will.
    spalten: u32,
    /// Dasselbe Sitzungstoken wie beim WebSocket. Siehe `wellenform_datei`.
    #[serde(default)]
    token: String,
    /// `1` verlangt die drei Bandwerte je Spalte.
    ///
    /// Als Text und nicht als Zahl: Steht etwas anderes darin, soll die Route antworten
    /// wie ohne den Parameter und nicht mit einem Deserialisierungsfehler abbrechen.
    /// Die Oberfläche kann die Farbe damit abschalten, ohne dass die Engine davon
    /// wissen muss.
    #[serde(default)]
    farbe: String,
    /// `1` verlangt zusätzlich ein Onset-Byte je Spalte.
    ///
    /// Aus demselben Grund Text wie `farbe`: Ein unbekannter Wert wirkt wie keiner,
    /// statt die Anfrage abzuweisen.
    #[serde(default)]
    onsets: String,
}

/// Kleinste und größte Spaltenzahl, die entgegengenommen wird.
///
/// Die Stufen liegen um den Faktor acht auseinander. Damit eine Datenspalte nie
/// breiter wird als ein Pixel, braucht das breiteste Bild des Schnitts (4096 px)
/// darum bis zu 32.768 Spalten (328 kB).
const SPALTEN_MIN: u32 = 1;
const SPALTEN_MAX: u32 = 32_768;

/// Liefert einen Zeitausschnitt der Detailwelle als binären Block.
///
/// ## Warum neben `/wellenform-datei` und nicht darin
///
/// Die `.wfm`-Datei trägt eine Höhe je Bucket, `max(|L|,|R|)`. Die Detailwelle
/// im Schnitt zeigt links oben und rechts unten und braucht dafür vier Extremwerte
/// und zwei Effektivwerte je Spalte.
async fn wellen_ausschnitt(
    State(state): State<Arc<AppState>>,
    Query(anfrage): Query<AusschnittAnfrage>,
) -> Response {
    if !state.token_stimmt(&anfrage.token) {
        return (StatusCode::NOT_FOUND, "Datei nicht lesbar").into_response();
    }

    if !anfrage.von_s.is_finite() || !anfrage.bis_s.is_finite() || anfrage.bis_s <= anfrage.von_s {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            "bis_s muss groesser als von_s sein",
        )
            .into_response();
    }
    let spalten = anfrage.spalten.clamp(SPALTEN_MIN, SPALTEN_MAX);
    let mit_farbe = anfrage.farbe == "1";
    let mit_onsets = anfrage.onsets == "1";

    let roh = std::path::PathBuf::from(&anfrage.pfad);
    let erlaubt = match crate::server::ws::pfad_erlaubt(&roh, &state) {
        Ok(p) => p,
        Err(grund) => return (StatusCode::NOT_FOUND, grund).into_response(),
    };

    // Der globale Broker fasst identische Kacheln zusammen, priorisiert sie und
    // rechnet ihre feste Speicherobergrenze vor dem Worker an. Diese Route besitzt
    // damit keinen Voll-PCM-Fehlpfad.
    let arbeit = wellen::pyramidenfenster(
        state.ressourcen(),
        erlaubt,
        None,
        crate::ressourcen::wellenfenster::Pyramidenanfrage {
            von_s: anfrage.von_s,
            bis_s: anfrage.bis_s,
            spalten,
            mit_farbe,
            mit_onsets,
        },
        None,
    )
    .await;

    match arbeit {
        Ok(leihe) => (
            [
                (header::CONTENT_TYPE, "application/octet-stream"),
                // Gleicher Pfad und Zeitspanne konnen eine neue Fassung tragen;
                // der Browser fragt den versionierten Broker erneut.
                (header::CACHE_CONTROL, "private, no-cache"),
            ],
            [(
                "x-hades-quellen-fassung",
                leihe.quellenfassung().to_string(),
            )],
            wellen::antwortbytes(leihe),
        )
            .into_response(),
        Err(crate::ressourcen::broker::Brokerfehler::Worker(e)) => {
            error!(fehler = %e, "Pyramiden-Rechnung abgestürzt");
            (StatusCode::INTERNAL_SERVER_ERROR, "Analyse abgestürzt").into_response()
        }
        Err(e) => wellen::auftragsfehler_antwort(&e),
    }
}

/// Wonach `/wellen-samples` gefragt wird.
#[derive(serde::Deserialize)]
struct SampleAnfrage {
    pfad: String,
    /// Erster Frame — dieselbe Zeitbasis wie `HWP1`, also nach dem
    /// Trimmen von Encoder-Delay und Padding.
    von_frame: u64,
    /// Wieviele Frames gewünscht sind. Über `ANZAHL_MAX` (65.536, in
    /// `analyze/samples.rs`) wird geklemmt — dort und nicht hier, damit die
    /// Grenze bei der Serialisierung steht, die sie einhalten muss.
    anzahl: u32,
    /// Dasselbe Sitzungstoken wie beim WebSocket. Siehe `wellenform_datei`.
    #[serde(default)]
    token: String,
}

/// Liefert rohe Abtastwerte als binären Block — die Stufe unter der Pyramide.
///
/// ## Warum neben `/wellen-ausschnitt` und nicht darin
///
/// `HWP1` trägt je Spalte vier Extremwerte, zwei Effektivwerte und drei Bandspitzen
/// auf einer Dezibel-Kennlinie; `HWS1` trägt je Frame zwei lineare `i16`.
/// Das ist ein anderes Datum, kein feineres — ein Stem-Plot zeigt die Wellenform,
/// nicht ihre Lautheit, und ein Sinus durch eine Dezibel-Kennlinie gezogen sähe aus
/// wie ein Rechteck.
async fn wellen_samples(
    State(state): State<Arc<AppState>>,
    Query(anfrage): Query<SampleAnfrage>,
) -> Response {
    if !state.token_stimmt(&anfrage.token) {
        return (StatusCode::NOT_FOUND, "Datei nicht lesbar").into_response();
    }
    if anfrage.anzahl == 0 {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            "anzahl muss groesser als 0 sein",
        )
            .into_response();
    }

    let roh = std::path::PathBuf::from(&anfrage.pfad);
    let erlaubt = match crate::server::ws::pfad_erlaubt(&roh, &state) {
        Ok(p) => p,
        Err(grund) => return (StatusCode::NOT_FOUND, grund).into_response(),
    };

    // HWS1 wird direkt aus dem verlangten, auf 65.536 Frames begrenzten
    // Decodefenster geschrieben. Es entsteht weder hier noch im Adapter eine
    // Samplefassung des ganzen Tracks.
    let arbeit = wellen::samplefenster(
        state.ressourcen(),
        erlaubt,
        None,
        anfrage.von_frame,
        anfrage.anzahl,
        None,
    )
    .await;

    match arbeit {
        Ok(leihe) => (
            [
                (header::CONTENT_TYPE, "application/octet-stream"),
                // Pfad, Anfang und Anzahl enthalten keine Inhaltsfassung;
                // der Browser muss neue Quellgenerationen erneut anfragen.
                (header::CACHE_CONTROL, "private, no-cache"),
            ],
            [(
                "x-hades-quellen-fassung",
                leihe.quellenfassung().to_string(),
            )],
            wellen::antwortbytes(leihe),
        )
            .into_response(),
        Err(crate::ressourcen::broker::Brokerfehler::Worker(e)) => {
            error!(fehler = %e, "Sample-Fenster abgestuerzt");
            (StatusCode::INTERNAL_SERVER_ERROR, "Analyse abgestürzt").into_response()
        }
        Err(e) => wellen::auftragsfehler_antwort(&e),
    }
}

/// Abtastrate und Länge der Quelle für die drei Routen, die einen Bereich in Sekunden bekommen und in Frames
/// rechnen müssen (`/schnitt-slices`, `/schnitt-lautheit`, `/noten-vorschlag`) — gelesen im Haushalt unter der
/// Haltung ([`wellen::quellenkopf`]) und nicht im Handler auf dem Executor. `Err` ist die fertige Antwort: 423
/// mit dem Satz für eine gesperrte Datei, sonst 422. Sie liegt in einer `Box` (`clippy::result_large_err`, wie
/// bei `projektformat`): Die Aufrufer entpacken sie mit `*`, direkt bevor sie sie zurückgeben.
async fn quellenkopf_oder_antwort(
    state: &AppState,
    pfad: &std::path::Path,
) -> Result<(u32, Option<u64>, wellen::Analysequelle), Box<Response>> {
    #[cfg(test)]
    if crate::ressourcen::mutanten::aktiv("kopfleser_alt") {
        return match crate::ressourcen::wellenfenster::metadaten(pfad) {
            Ok(kopf) if kopf.abtastrate > 0 => Ok((
                kopf.abtastrate,
                kopf.frames,
                wellen::Analysequelle::Pfad(pfad.to_path_buf()),
            )),
            _ => Err(Box::new(
                (StatusCode::UNPROCESSABLE_ENTITY, "keine lesbare Abtastrate").into_response(),
            )),
        };
    }
    match wellen::quellenkopf(state.ressourcen(), pfad.to_path_buf()).await {
        Ok((kopf, haltung)) if kopf.abtastrate > 0 => {
            Ok((kopf.abtastrate, kopf.frames, haltung.into()))
        }
        Err(e @ crate::ressourcen::broker::Brokerfehler::QuelleBelegt) => {
            Err(Box::new(wellen::auftragsfehler_antwort(&e)))
        }
        _ => Err(Box::new(
            (StatusCode::UNPROCESSABLE_ENTITY, "keine lesbare Abtastrate").into_response(),
        )),
    }
}

/// Wonach `/schnitt-slices` gefragt wird.
///
/// Alle Einstellungen sind `Option`. Wer nichts mitschickt, bekommt die Vorgabe
/// aus [`crate::analyze::Slicewahl`] — und die trifft Wert für Wert die
/// Spitzenauswahl, die schon in den Onset-Ticks der Kachel steckt.
#[derive(serde::Deserialize)]
struct SliceAnfrage {
    pfad: String,
    /// Dasselbe Sitzungstoken wie beim WebSocket. Siehe `wellenform_datei`.
    #[serde(default)]
    token: String,
    /// 0 bis 1 — grösser findet mehr.
    #[serde(default)]
    empfindlichkeit: Option<f32>,
    /// Mindestabstand zweier Einsätze in Sekunden.
    #[serde(default)]
    abstand_s: Option<f64>,
    /// Projekttempo für das Muster. Fehlt es, kommt kein Muster zurück.
    #[serde(default)]
    tempo: Option<f64>,
    /// Schritte je Takt im Muster. Vorgabe sind sechzehn — dieselbe Zahl wie
    /// `SEQ_SCHRITTE` in der Oberfläche.
    #[serde(default)]
    schritte: Option<u32>,
    /// Beginn des Bereichs in Sekunden ab Dateianfang.
    #[serde(default)]
    von_s: Option<f64>,
    /// Ende des Bereichs in Sekunden. Höchstens ein Fenster hinter `von_s`.
    #[serde(default)]
    bis_s: Option<f64>,
}

/// Was eine Analyse-Antwort zusätzlich sagt, wenn der Aufrufer einen Bereich
/// genannt hat.
///
/// `dateiS` ist die Länge der Datei (`null`, wenn der Container sie nicht
/// nennt), `bereichMaxS` die Länge, die ein Aufruf höchstens sieht. Mit
/// beiden und `bisS` läuft ein Aufrufer eine lange Datei Abschnitt für
/// Abschnitt ab: der nächste beginnt bei `bisS`, und fertig ist er, wenn
/// `bisS` die `dateiS` erreicht.
fn bereichsfelder(antwort: &mut serde_json::Value, rate: u32, frames: Option<u64>, max: u64) {
    let Some(felder) = antwort.as_object_mut() else {
        return;
    };
    let fs = f64::from(rate);
    felder.insert(
        "dateiS".to_string(),
        serde_json::Value::from(frames.map(|f| f as f64 / fs)),
    );
    felder.insert(
        "bereichMaxS".to_string(),
        serde_json::Value::from(max as f64 / fs),
    );
}

/// Vorgabe der Schrittzahl — sechzehn, wie ein Muster des Sequenzers.
const SLICE_SCHRITTE_VORGABE: u32 = 16;

/// Liefert die Einsätze einer Quelle als Slice-Vorschläge — und daraus auf Wunsch
/// ein Sequenzermuster.
///
/// ## Warum HTTP und nicht ein Befehl im Protokoll
///
/// Aus demselben Grund wie `/wellen-ausschnitt`: Die Frage stellt eine Kachel über
/// eine Datei, die Antwort ist eine Zahlenreihe, und der WebSocket-Rückkanal trägt
/// den Statusbericht zehnmal je Sekunde. Eine Analyse, die Sekunden dauern kann,
/// gehört nicht in dieselbe Leitung.
async fn schnitt_slices(
    State(state): State<Arc<AppState>>,
    Query(anfrage): Query<SliceAnfrage>,
) -> Response {
    if !state.token_stimmt(&anfrage.token) {
        return (StatusCode::NOT_FOUND, "Datei nicht lesbar").into_response();
    }
    let roh = std::path::PathBuf::from(&anfrage.pfad);
    let erlaubt = match crate::server::ws::pfad_erlaubt(&roh, &state) {
        Ok(p) => p,
        Err(grund) => return (StatusCode::NOT_FOUND, grund).into_response(),
    };

    let vorgabe = crate::analyze::Slicewahl::default();
    let wahl = crate::analyze::Slicewahl {
        empfindlichkeit: anfrage.empfindlichkeit.unwrap_or(vorgabe.empfindlichkeit),
        mindest_abstand_s: anfrage.abstand_s.unwrap_or(vorgabe.mindest_abstand_s),
    }
    .sauber();

    // Die Abtastrate kommt aus dem Container und nicht aus dem Ergebnis: Die
    // Einsaetze stehen in Frames, und ohne Rate gibt es keine Sekunden.
    let (rate, frames, quelle) = match quellenkopf_oder_antwort(&state, &erlaubt).await {
        Ok(kopf) => kopf,
        Err(antwort) => return *antwort,
    };

    // Der Bereich: ohne Angabe die ersten 90 s, sonst dort, wo der Aufrufer ihn
    // hinlegt - in Frames der Datei.
    let grenze = crate::ressourcen::wellenfenster::ANALYSE_FENSTER_FRAMES_MAX;
    let bereich_genannt = anfrage.von_s.is_some() || anfrage.bis_s.is_some();
    let bereich = crate::ressourcen::wellenfenster::analysebereich(
        anfrage.von_s,
        anfrage.bis_s,
        rate,
        frames,
        grenze,
        crate::ressourcen::wellenfenster::analyse_vorlauf_frames(rate),
    );

    let arbeit = wellen::slicefenster(state.ressourcen(), quelle, bereich, wahl).await;
    let leihe = match arbeit {
        Ok(l) => l,
        Err(crate::ressourcen::broker::Brokerfehler::Worker(e)) => {
            error!(fehler = %e, "Slice-Vorschlaege abgestuerzt");
            return (StatusCode::INTERNAL_SERVER_ERROR, "Analyse abgestürzt").into_response();
        }
        Err(e) => return wellen::auftragsfehler_antwort(&e),
    };

    let fs = f64::from(rate);
    // Sekunden der Datei: Der Worker hat den Vorlauf schon abgezogen.
    let einsaetze: Vec<f64> = leihe
        .einsaetze
        .iter()
        .map(|o| o.frame as f64 / fs)
        .collect();
    let staerken: Vec<u8> = leihe.einsaetze.iter().map(|o| o.staerke).collect();
    let schritte = anfrage.schritte.unwrap_or(SLICE_SCHRITTE_VORGABE) as usize;
    // Das Muster zaehlt ab dem Bereichsanfang. Ohne Bereich ist das null,
    // und `s - 0,0` aendert kein Bit.
    let von_s = leihe.von_frame as f64 / fs;
    let muster = anfrage.tempo.and_then(|t| {
        let ab_bereich: Vec<f64> = einsaetze.iter().map(|s| s - von_s).collect();
        crate::schnitt::pattern_aus_einsaetzen(&ab_bereich, t, schritte)
    });
    // Bei einer Datei unter 90 s ist es die ganze Datei, und `gekuerzt` sagt das: Die
    // Oberfläche soll nur dann von „den ersten n Sekunden" sprechen, wenn tatsächlich
    // etwas fehlt.
    let gerechnet = frames.map_or(grenze, |f| f.min(grenze));
    let fenster_s = gerechnet as f64 / fs;
    let gekuerzt = frames.is_some_and(|f| f > grenze);

    let mut antwort = serde_json::json!({
        "abtastrate": rate,
        "fensterS": fenster_s,
        "gekuerzt": gekuerzt,
        "empfindlichkeit": wahl.empfindlichkeit,
        "abstandS": wahl.mindest_abstand_s,
        "quellenFassung": leihe.quellen_fassung.clone(),
        "einsaetze": einsaetze,
        "staerken": staerken,
        "muster": muster,
    });
    if bereich_genannt {
        if let Some(felder) = antwort.as_object_mut() {
            felder.insert("vonS".to_string(), serde_json::Value::from(von_s));
            felder.insert(
                "bisS".to_string(),
                serde_json::Value::from(leihe.bis_frame as f64 / fs),
            );
        }
        bereichsfelder(&mut antwort, rate, frames, grenze);
    }

    (
        [(header::CACHE_CONTROL, "private, no-cache")],
        axum::Json(antwort),
    )
        .into_response()
}

/// Wonach `/schnitt-lautheit` gefragt wird.
///
/// Der Messbereich steht in der Anfrage, nicht in einer Vorgabe. Wer
/// `vonS`/`bisS` weglässt, misst das ganze Analysefenster — und bekommt das in der
/// Antwort auch so gesagt.
#[derive(serde::Deserialize)]
struct LautheitAnfrage {
    pfad: String,
    /// Dasselbe Sitzungstoken wie beim WebSocket. Siehe `wellenform_datei`.
    #[serde(default)]
    token: String,
    /// Beginn des Messbereichs in Sekunden ab Dateianfang.
    #[serde(default)]
    von_s: Option<f64>,
    /// Ende des Messbereichs in Sekunden.
    #[serde(default)]
    bis_s: Option<f64>,
    /// Das Lautheitsziel, gegen das der Vorschlag rechnet.
    #[serde(default)]
    ziel_lufs: Option<f64>,
    /// Das Spitzenziel in dBTP.
    #[serde(default)]
    ziel_dbtp: Option<f64>,
}

/// Misst Lautheit und Spitze eines Bereichs — und schlägt daraus zwei Verstärkungen
/// vor.
///
/// ## Warum HTTP und nicht ein Befehl im Protokoll
///
/// Derselbe Grund wie bei `/schnitt-slices`: Die Frage stellt eine Kachel über eine
/// Datei, die Antwort ist eine Handvoll Zahlen, und der Rückkanal des WebSockets
/// trägt den Statusbericht zehnmal je Sekunde.
async fn schnitt_lautheit(
    State(state): State<Arc<AppState>>,
    Query(anfrage): Query<LautheitAnfrage>,
) -> Response {
    if !state.token_stimmt(&anfrage.token) {
        return (StatusCode::NOT_FOUND, "Datei nicht lesbar").into_response();
    }
    let roh = std::path::PathBuf::from(&anfrage.pfad);
    let erlaubt = match crate::server::ws::pfad_erlaubt(&roh, &state) {
        Ok(p) => p,
        Err(grund) => return (StatusCode::NOT_FOUND, grund).into_response(),
    };
    let (rate, frames, quelle) = match quellenkopf_oder_antwort(&state, &erlaubt).await {
        Ok(kopf) => kopf,
        Err(antwort) => return *antwort,
    };
    let grenze = crate::ressourcen::wellenfenster::ANALYSE_FENSTER_FRAMES_MAX;
    // Sekunden → Frames. Negatives und Unendliches fällt auf die Ränder zurück; die
    // Reihenfolge wird erzwungen, nicht vorausgesetzt.
    let gesamt = frames.map_or(grenze, |f| f.min(grenze));
    let bereich_genannt = anfrage.von_s.is_some() || anfrage.bis_s.is_some();
    let bereich = crate::ressourcen::wellenfenster::analysebereich(
        anfrage.von_s,
        anfrage.bis_s,
        rate,
        frames,
        grenze,
        crate::ressourcen::wellenfenster::analyse_vorlauf_frames(rate),
    );

    let leihe = match wellen::lautheitsfenster(state.ressourcen(), quelle, bereich).await {
        Ok(l) => l,
        Err(crate::ressourcen::broker::Brokerfehler::Worker(e)) => {
            error!(fehler = %e, "Lautheitsmessung abgestuerzt");
            return (StatusCode::INTERNAL_SERVER_ERROR, "Analyse abgestürzt").into_response();
        }
        Err(e) => return wellen::auftragsfehler_antwort(&e),
    };
    let m = *leihe;
    use crate::projekt::pegel;
    let ziel_lufs = anfrage
        .ziel_lufs
        .filter(|x| x.is_finite())
        .unwrap_or(pegel::ZIEL_LUFS_VORGABE);
    let ziel_dbtp = anfrage
        .ziel_dbtp
        .filter(|x| x.is_finite())
        .unwrap_or(pegel::ZIEL_DBTP_VORGABE);
    let lufs_vorschlag = m
        .integriert_lufs
        .and_then(|ist| pegel::lautheitsziel(ist, ziel_lufs));
    let peak_vorschlag = pegel::spitzenziel(m.true_peak_dbtp, ziel_dbtp);
    let vorschlag_json = |v: Option<pegel::Vorschlag>| match v {
        Some(v) => serde_json::json!({
            "gemessen": v.gemessen,
            "ziel": v.ziel,
            "aenderungDb": v.aenderung_db,
            "geklemmt": v.geklemmt,
        }),
        None => serde_json::Value::Null,
    };

    let mut antwort = serde_json::json!({
        "abtastrate": rate,
        // Der Messbereich, und zwar der wirklich gemessene — in Sekunden der Datei.
        "vonS": m.bereich.von_frame as f64 / f64::from(rate),
        "bisS": m.bereich.bis_frame as f64 / f64::from(rate),
        "dauerS": m.bereich.sekunden(),
        "fensterS": gesamt as f64 / f64::from(rate),
        "gekuerzt": frames.is_some_and(|f| f > grenze),
        "integriertLufs": m.integriert_lufs,
        "momentanLufs": m.momentan_max_lufs,
        "kurzzeitLufs": m.kurzzeit_max_lufs,
        "truePeakDbtp": m.true_peak_dbtp,
        "samplePeakDbfs": m.sample_peak_dbfs,
        "bloecke": m.bloecke,
        "bloeckeGezaehlt": m.bloecke_gezaehlt,
        "lautheit": vorschlag_json(lufs_vorschlag),
        "spitze": vorschlag_json(peak_vorschlag),
        // Kanalidentität desselben Bereichs.
        "stereo": m.stereo.map(|s| crate::analyze::stereobild::befund(&s)),
    });
    if bereich_genannt {
        bereichsfelder(&mut antwort, rate, frames, grenze);
    }

    (
        [(header::CACHE_CONTROL, "private, no-cache")],
        axum::Json(antwort),
    )
        .into_response()
}

/// Wonach `/noten-vorschlag` gefragt wird.
///
/// Alle Einstellungen sind `Option`. Wer nichts mitschickt, bekommt die
/// Vorgabe aus [`crate::analyze::tonhoehe::Tonhoehenwahl`] — eine zweite
/// Vorgabe hier wäre eine zweite Wahrheit darüber, was „ein Ton" ist.
#[derive(serde::Deserialize)]
struct NotenAnfrage {
    pfad: String,
    /// Dasselbe Sitzungstoken wie beim WebSocket. Siehe `wellenform_datei`.
    #[serde(default)]
    token: String,
    /// Beginn des Bereichs in Sekunden ab Dateianfang.
    #[serde(default)]
    von_s: Option<f64>,
    /// Ende des Bereichs in Sekunden.
    #[serde(default)]
    bis_s: Option<f64>,
    /// Das Tempo, in dem die Ticks gerechnet werden. Fehlt es, kommen keine.
    #[serde(default)]
    tempo: Option<f64>,
    /// Die absolute YIN-Schwelle, 0,01…0,9.
    #[serde(default)]
    schwelle: Option<f32>,
    /// Die tiefste gesuchte Tonhöhe in Hertz.
    #[serde(default)]
    min_hz: Option<f64>,
    /// Die höchste gesuchte Tonhöhe in Hertz.
    #[serde(default)]
    max_hz: Option<f64>,
    /// Die Auftragsnummer, unter der dieser Lauf abgebrochen werden kann.
    ///
    /// Sie zählt beim Aufrufer hoch. Eine höhere Nummer löst die vorige im
    /// selben Bereich ab — so bricht die nächste Frage die vorige ab, ohne
    /// dass jemand einen Knopf drücken muss.
    #[serde(default)]
    auftrag: Option<u64>,
}

/// Wonach `/noten-vorschlag-abbruch` gefragt wird.
#[derive(serde::Deserialize)]
struct NotenAbbruch {
    #[serde(default)]
    token: String,
    /// Die Nummer des Auftrags, der aufhören soll.
    auftrag: u64,
}

/// Schlägt Noten und einen Groove für einen Bereich einer Quelle vor.
///
/// ## Warum HTTP und nicht ein Befehl im Protokoll
///
/// Derselbe Grund wie bei `/schnitt-slices` und `/schnitt-lautheit`: Die Frage
/// stellt eine Klappe über eine Datei, die Antwort ist eine Liste von Zahlen, und
/// der Rückkanal des WebSockets trägt den Statusbericht zehnmal je Sekunde.
async fn noten_vorschlag(
    State(state): State<Arc<AppState>>,
    Query(anfrage): Query<NotenAnfrage>,
) -> Response {
    if !state.token_stimmt(&anfrage.token) {
        return (StatusCode::NOT_FOUND, "Datei nicht lesbar").into_response();
    }
    let roh = std::path::PathBuf::from(&anfrage.pfad);
    let erlaubt = match crate::server::ws::pfad_erlaubt(&roh, &state) {
        Ok(p) => p,
        Err(grund) => return (StatusCode::NOT_FOUND, grund).into_response(),
    };
    let (rate, frames, quelle) = match quellenkopf_oder_antwort(&state, &erlaubt).await {
        Ok(kopf) => kopf,
        Err(antwort) => return *antwort,
    };

    let vorgabe = crate::analyze::tonhoehe::Tonhoehenwahl::default();
    let wahl = crate::analyze::tonhoehe::Tonhoehenwahl {
        schwelle: anfrage.schwelle.unwrap_or(vorgabe.schwelle),
        min_hz: anfrage.min_hz.unwrap_or(vorgabe.min_hz),
        max_hz: anfrage.max_hz.unwrap_or(vorgabe.max_hz),
        mindest_dauer_s: vorgabe.mindest_dauer_s,
    }
    .sauber();

    let grenze = crate::ressourcen::wellenfenster::ANALYSE_FENSTER_FRAMES_MAX;
    let gesamt = frames.map_or(grenze, |f| f.min(grenze));
    // Der Bereich ist begrenzt, und die Antwort sagt es. Wer 90 Sekunden verlangt,
    // bekommt 60 — und liest das an `bisS`, statt es zu raten.
    let hoechstens = (wellen::NOTEN_FENSTER_S_MAX * f64::from(rate)).round() as u64;
    let bereich_genannt = anfrage.von_s.is_some() || anfrage.bis_s.is_some();
    let bereich = crate::ressourcen::wellenfenster::analysebereich(
        anfrage.von_s,
        anfrage.bis_s,
        rate,
        frames,
        hoechstens,
        crate::ressourcen::wellenfenster::analyse_vorlauf_frames(rate),
    );
    let (von, bis) = (bereich.von, bereich.bis);

    let absicht = anfrage
        .auftrag
        .filter(|n| *n > 0)
        .map(|generation| crate::ressourcen::Absicht {
            bereich: wellen::NOTEN_BEREICH.to_string(),
            generation,
        });

    let leihe = match wellen::notenfenster(state.ressourcen(), quelle, bereich, wahl, absicht).await
    {
        Ok(l) => l,
        Err(crate::ressourcen::broker::Brokerfehler::Worker(e)) => {
            error!(fehler = %e, "Notenvorschlag abgestuerzt");
            return (StatusCode::INTERNAL_SERVER_ERROR, "Analyse abgestürzt").into_response();
        }
        Err(e) => return wellen::auftragsfehler_antwort(&e),
    };

    let fs = f64::from(rate);
    // Sekunden → Ticks, und nur mit einem Tempo, das jemand genannt hat.
    let tempo = anfrage
        .tempo
        .filter(|t| t.is_finite() && (20.0..=300.0).contains(t));
    let ticks = |sekunden: f64| -> Option<i64> {
        tempo.map(|t| (sekunden * t / 60.0 * f64::from(crate::projekt::PPQ)).round() as i64)
    };

    // `startS` und die Ticks zaehlen ab dem Bereichsanfang - so legt die Rolle die
    // Noten in ihr Muster. Wer einen Bereich genannt hat, bekommt daneben
    // `startDateiS`: die Stelle in der Datei.
    let von_s = von as f64 / fs;
    let noten: Vec<serde_json::Value> = leihe
        .noten
        .iter()
        .map(|n| {
            let start_s = n.start_frame as f64 / fs;
            let dauer_s = n.dauer_frames as f64 / fs;
            let mut note = serde_json::json!({
                "startS": start_s,
                "dauerS": dauer_s,
                "startTicks": ticks(start_s),
                "dauerTicks": ticks(dauer_s),
                "midi": n.midi,
                "velocity": n.velocity,
                "unsicherheit": n.unsicherheit,
                "cent": n.cent,
                "anschlagBelegt": n.anschlag_belegt,
                "dauerGekappt": n.dauer_gekappt,
                "rahmen": n.rahmen,
            });
            if bereich_genannt && let Some(felder) = note.as_object_mut() {
                felder.insert(
                    "startDateiS".to_string(),
                    serde_json::Value::from(von_s + start_s),
                );
            }
            note
        })
        .collect();
    let groove_s: Vec<f64> = leihe.einsaetze.iter().map(|f| *f as f64 / fs).collect();
    let groove: Option<Vec<i64>> = tempo.map(|_| {
        groove_s
            .iter()
            .map(|s| ticks(*s).unwrap_or_default())
            .collect()
    });

    let mut antwort = serde_json::json!({
        "abtastrate": rate,
        "monophon": true,
        "vonS": von_s,
        "bisS": bis as f64 / fs,
        "fensterS": gesamt as f64 / fs,
        "gekuerzt": frames.is_some_and(|f| f > grenze) || bis < gesamt,
        "tempo": tempo,
        "ppq": crate::projekt::PPQ,
        "schwelle": wahl.schwelle,
        "minHz": wahl.min_hz,
        "maxHz": wahl.max_hz,
        "rahmen": leihe.rahmen,
        "stimmhaft": leihe.stimmhaft,
        "arbeitBytes": leihe.arbeit_bytes,
        "noten": noten,
        "grooveS": groove_s,
        "groove": groove,
    });
    if bereich_genannt {
        if let Some(felder) = antwort.as_object_mut() {
            let in_der_datei: Vec<f64> = groove_s.iter().map(|s| von_s + s).collect();
            felder.insert(
                "grooveDateiS".to_string(),
                serde_json::Value::from(in_der_datei),
            );
        }
        bereichsfelder(&mut antwort, rate, frames, hoechstens);
    }

    (
        [(header::CACHE_CONTROL, "private, no-cache")],
        axum::Json(antwort),
    )
        .into_response()
}

/// Bricht einen laufenden Notenvorschlag ab.
///
/// Der Abbruch ist kooperativ und nicht tödlich: Er setzt im Bereich
/// `noten-vorschlag` eine höhere Generation, und der laufende Auftrag sieht
/// beim nächsten Blick, dass niemand mehr wartet. Genau derselbe Weg, auf
/// dem ein Entladen seinen Ladevorgang beendet (`vergiss_track`).
async fn noten_abbruch(
    State(state): State<Arc<AppState>>,
    Query(anfrage): Query<NotenAbbruch>,
) -> Response {
    if !state.token_stimmt(&anfrage.token) {
        return (StatusCode::NOT_FOUND, "Datei nicht lesbar").into_response();
    }
    if anfrage.auftrag == 0 {
        return (StatusCode::BAD_REQUEST, "auftrag beginnt bei 1").into_response();
    }
    let ergebnis = state
        .ressourcen()
        .absicht_verwerfen(crate::ressourcen::Absicht {
            bereich: wellen::NOTEN_BEREICH.to_string(),
            generation: anfrage.auftrag,
        });
    let (verworfen, grund) = match ergebnis {
        Ok(true) => (true, String::new()),
        Ok(false) => (false, "kein Auftrag unter dieser Nummer".to_string()),
        Err(e) => (false, format!("{e:?}")),
    };
    (
        [(header::CACHE_CONTROL, "private, no-cache")],
        axum::Json(serde_json::json!({
            "verworfen": verworfen,
            "auftrag": anfrage.auftrag,
            "grund": grund,
        })),
    )
        .into_response()
}

/// Liefert `index.html` aus und setzt dabei das Sitzungstoken ein.
///
/// Die Datei wird bei jeder Anfrage frisch gelesen. Das kostet bei einem
/// Werkzeug mit einem Benutzer nichts und erspart im Gegenzug den Neustart
/// nach jeder Änderung an der Oberfläche.
async fn index(State(state): State<Arc<AppState>>) -> Response {
    liefere_html("index.html", &state).await
}

/// Liefert die Schnittfläche aus — dieselbe Behandlung wie `index.html`.
///
/// Eine eigene Seite und nicht `/?schnitt=1`. Der Parameter lüde die ganze
/// Hauptseite samt Pult in ein Fenster, das alles davon wieder unterdrücken müsste.
async fn schnitt(State(state): State<Arc<AppState>>) -> Response {
    liefere_html("schnitt.html", &state).await
}

/// Liefert die 3D-Ansicht eines Decks aus — dieselbe Behandlung wie `index.html`
/// und die Schnittfläche.
///
/// Eine eigene Seite und nicht `/?panel=`. Ein Panel-Fenster zöge das ganze
/// Pult in jedes 3D-Fenster; die Seite braucht davon nur die Verbindung zur Engine
/// und ihre eigenen Module.
async fn welle3d(State(state): State<Arc<AppState>>) -> Response {
    liefere_html("welle3d.html", &state).await
}

/// Der gemeinsame Weg für jede Seite, die das Sitzungstoken trägt.
///
/// Ein Helfer und keine zweite Kopie. Die drei Kopfzeilen unten sind
/// Sicherheitsentscheidungen; zwei Handler mit je eigener Liste würden irgendwann
/// auseinanderlaufen, und niemand merkte es.
async fn liefere_html(datei: &str, state: &AppState) -> Response {
    let pfad = ui_verzeichnis().join(datei);
    match tokio::fs::read_to_string(&pfad).await {
        // Drei Header auf der einen Antwort, die das Token trägt, darunter
        // `X-Frame-Options` und die CSP mit `frame-ancestors`.
        Ok(inhalt) => seitenantwort(inhalt, Rahmen::von(datei), &state.token),
        Err(e) => {
            error!(pfad = %pfad.display(), fehler = %e, datei, "Seite nicht lesbar");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!(
                    "Die Oberfläche von DJ HADES fehlt: {}\n\n\
                     Meist ist das Paket nicht ganz entpackt. Bitte alle Dateien daraus in einen Ordner legen und \
                     DJ HADES von dort starten.",
                    pfad.display()
                ),
            )
                .into_response()
        }
    }
}

/// Die Antwort mit einer Seite: Token und Nonce eingesetzt, die drei
/// Kopfzeilen davor (siehe [`liefere_html`]).
fn seitenantwort(inhalt: String, rahmen: Rahmen, token: &str) -> Response {
    let nonce = csp_nonce();
    (
        [
            (header::X_FRAME_OPTIONS, rahmen.werte().2.to_string()),
            (header::CONTENT_SECURITY_POLICY, rahmen.csp(&nonce)),
            (header::CACHE_CONTROL, "no-store".to_string()),
        ],
        Html(
            dateidienst::mit_festen_adressen(inhalt, dateidienst::paket())
                .replace(TOKEN_PLATZHALTER, token)
                .replace(NONCE_PLATZHALTER, &nonce),
        ),
    )
        .into_response()
}

/// Prüft beim Start, ob die Oberfläche am erwarteten Ort liegt.
///
/// Lieber sofort eine klare Meldung als später eine leere Seite im Browser.
pub fn pruefe_ui_verzeichnis(pfad: &Path) -> Result<(), String> {
    if !pfad.is_dir() {
        return Err(format!("UI-Verzeichnis {} existiert nicht", pfad.display()));
    }
    if !pfad.join("index.html").is_file() {
        return Err(format!("{}/index.html fehlt", pfad.display()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn relink_kopf_meldet_originalkanaele_und_behaelt_zugriffsschutz() {
        let ordner = crate::testordner::Testordner::neu("relink-kopf");
        let state = AppState::mit_audio("127.0.0.1:7796", None, None, false).unwrap();
        state.erlaube_wurzel(ordner.to_path_buf());
        for kanaele in [1_u16, 2] {
            let datei = ordner.join(format!("quelle-{kanaele}.wav"));
            let mut wav =
                crate::aufnahme::WavSchreiber::neu_mit_bits(&datei, 44_100, kanaele, 32).unwrap();
            wav.schreibe(&vec![0.25; 32 * usize::from(kanaele)])
                .unwrap();
            wav.sichere().unwrap();
            drop(wav);
            let antwort = wellenform_datei(
                State(state.clone()),
                Query(WellenAnfrage {
                    pfad: datei.to_string_lossy().to_string(),
                    token: state.token.clone(),
                    kopf: true,
                }),
            )
            .await;
            assert_eq!(antwort.status(), StatusCode::OK);
            let json: serde_json::Value = serde_json::from_slice(
                &axum::body::to_bytes(antwort.into_body(), 4096)
                    .await
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(json["kanaele"], kanaele);
            assert_eq!(json["abtastrate"], 44_100);
            assert_eq!(json["frames"], 32);
            let ohne_token = wellenform_datei(
                State(state.clone()),
                Query(WellenAnfrage {
                    pfad: datei.to_string_lossy().to_string(),
                    token: "falsch".into(),
                    kopf: true,
                }),
            )
            .await;
            assert_eq!(ohne_token.status(), StatusCode::NOT_FOUND);
        }
        let fremd = wellenform_datei(
            State(state.clone()),
            Query(WellenAnfrage {
                pfad: "C:/Windows/System32/config/SAM.wav".into(),
                token: state.token.clone(),
                kopf: true,
            }),
        )
        .await;
        assert_eq!(fremd.status(), StatusCode::NOT_FOUND);
    }

    #[cfg_attr(not(windows), allow(dead_code))] // nur die Proben für Windows brauchen sie
    async fn kopfroute(state: Arc<AppState>, pfad: &Path, art: u8) -> Response {
        let pfad = pfad.to_string_lossy().to_string();
        let token = state.token.clone();
        match art {
            0 => {
                schnitt_slices(
                    State(state),
                    Query(SliceAnfrage {
                        pfad,
                        token,
                        empfindlichkeit: None,
                        abstand_s: None,
                        tempo: None,
                        schritte: None,
                        von_s: None,
                        bis_s: None,
                    }),
                )
                .await
            }
            1 => {
                schnitt_lautheit(
                    State(state),
                    Query(LautheitAnfrage {
                        pfad,
                        token,
                        von_s: None,
                        bis_s: None,
                        ziel_lufs: None,
                        ziel_dbtp: None,
                    }),
                )
                .await
            }
            _ => {
                noten_vorschlag(
                    State(state),
                    Query(NotenAnfrage {
                        pfad,
                        token,
                        von_s: None,
                        bis_s: None,
                        tempo: None,
                        schwelle: None,
                        min_hz: None,
                        max_hz: None,
                        auftrag: None,
                    }),
                )
                .await
            }
        }
    }

    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn slice_lautheit_noten_behalten_kopf_und_analyse_derselben_quelle() {
        for art in 0..3_u8 {
            let ordner = crate::testordner::Testordner::neu(&format!("kopf-analyse-{art}"));
            let pfad = ordner.join(format!("kopf-quelle-{art}.wav"));
            let b = ordner.join("ersatz.wav");
            struct OhneChangeTime(PathBuf);
            impl Drop for OhneChangeTime {
                fn drop(&mut self) {
                    crate::ressourcen::dateifassung::setze_ohne_aenderungszeit(&self.0, false);
                }
            }
            crate::ressourcen::dateifassung::setze_ohne_aenderungszeit(&pfad, true);
            let _ohne_changetime = OhneChangeTime(pfad.clone());
            let pcm: Vec<f32> = (0..48_000_usize)
                .flat_map(|n| {
                    let aktiv = [5000, 20000, 35000]
                        .iter()
                        .any(|start| n >= *start && n < *start + 9600);
                    let x = if aktiv {
                        (std::f32::consts::TAU * 440.0 * n as f32 / 48_000.0).sin() * 0.2
                    } else {
                        0.0
                    };
                    [x, x]
                })
                .collect();
            let mut a_wav =
                crate::aufnahme::WavSchreiber::neu_mit_bits(&pfad, 48_000, 2, 32).unwrap();
            a_wav.schreibe(&pcm).unwrap();
            a_wav.sichere().unwrap();
            drop(a_wav);
            let mut b_wav = crate::aufnahme::WavSchreiber::neu_mit_bits(&b, 8000, 2, 32).unwrap();
            b_wav.schreibe(&vec![0.0; 8000]).unwrap();
            b_wav.sichere().unwrap();
            drop(b_wav);
            let s = AppState::mit_audio("127.0.0.1:7796", None, None, false).unwrap();
            s.erlaube_wurzel(ordner.to_path_buf());
            let vorher = kopfroute(s.clone(), &pfad, art).await;
            assert_eq!(vorher.status(), StatusCode::OK);
            let a_json: serde_json::Value = serde_json::from_slice(
                &axum::body::to_bytes(vorher.into_body(), usize::MAX)
                    .await
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(a_json["abtastrate"], 48_000);
            if art == 0 {
                assert!(
                    !a_json["einsaetze"].as_array().unwrap().is_empty(),
                    "A-Onsets trennen die Nullmutante B"
                );
            }
            let tor = crate::ressourcen::haltepunkt::schliessen(
                &pfad.with_extension("kopf-vor-resultat"),
            );
            let lauf = {
                let s = s.clone();
                let pfad = pfad.clone();
                tokio::spawn(async move { kopfroute(s, &pfad, art).await })
            };
            assert!(
                tokio::task::block_in_place(
                    || tor.warte_bis_ein_leser_steht(std::time::Duration::from_secs(10))
                ),
                "HTTP hat echten A-Kopf gelesen und haelt noch A"
            );
            assert_eq!(
                std::fs::OpenOptions::new()
                    .write(true)
                    .open(&pfad)
                    .unwrap_err()
                    .raw_os_error(),
                Some(32)
            );
            std::fs::rename(&b, &pfad).unwrap();
            tor.oeffnen();
            let nach = tokio::time::timeout(std::time::Duration::from_secs(10), lauf)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(nach.status(), StatusCode::OK);
            let nach_json: serde_json::Value = serde_json::from_slice(
                &axum::body::to_bytes(nach.into_body(), usize::MAX)
                    .await
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(
                nach_json, a_json,
                "Kopf, Framefenster und tatsaechlicher Befund bleiben A fuer Route{art}"
            );
            let frisch = kopfroute(s, &pfad, art).await;
            assert_eq!(frisch.status(), StatusCode::OK);
            let b_json: serde_json::Value = serde_json::from_slice(
                &axum::body::to_bytes(frisch.into_body(), usize::MAX)
                    .await
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(b_json["abtastrate"], 8000);
            assert_ne!(
                b_json, a_json,
                "neue ausdrueckliche Pfadfrage liefert tatsaechliche B-Quelle"
            );
        }
    }

    // ── Ein Bereich irgendwo in der Datei

    /// Eine Quelle, die laenger ist als das Analysefenster: 8 kHz Mono,
    /// 550 s (4.400.000 Frames gegen 4.320.000 im Fenster), 8,8 MB.
    ///
    /// Alles, was klingt, liegt hinter dem Fenster - die ersten 540 s sind Stille.
    /// Drei Klicks bei 545,0 / 545,5 / 546,0 s und ein A (440 Hz) von 547 bis 549 s.
    fn lange_quelle(ordner: &Path) -> PathBuf {
        const RATE: usize = 8_000;
        let mut pcm = vec![0.0_f32; 550 * RATE];
        for start_s in [545.0_f64, 545.5, 546.0] {
            let start = (start_s * RATE as f64) as usize;
            for k in 0..RATE / 100 {
                let t = k as f32 / RATE as f32;
                pcm[start + k] =
                    (std::f32::consts::TAU * 1000.0 * t).sin() * (-t * 400.0).exp() * 0.8;
            }
        }
        for (k, wert) in pcm[547 * RATE..549 * RATE].iter_mut().enumerate() {
            let t = k as f32 / RATE as f32;
            *wert = (std::f32::consts::TAU * 440.0 * t).sin() * 0.25;
        }
        let pfad = ordner.join("lang.wav");
        let mut wav =
            crate::aufnahme::WavSchreiber::neu_mit_bits(&pfad, RATE as u32, 1, 16).unwrap();
        wav.schreibe(&pcm).unwrap();
        wav.sichere().unwrap();
        pfad
    }

    async fn json_b(antwort: Response) -> serde_json::Value {
        assert_eq!(antwort.status(), StatusCode::OK);
        serde_json::from_slice(
            &axum::body::to_bytes(antwort.into_body(), usize::MAX)
                .await
                .unwrap(),
        )
        .unwrap()
    }

    #[tokio::test]
    async fn lautheit_misst_einen_bereich_hinter_dem_fenster() {
        let ordner = crate::testordner::Testordner::neu("route-lautheit");
        let pfad = lange_quelle(&ordner);
        let s = AppState::mit_audio("127.0.0.1:7796", None, None, false).unwrap();
        s.erlaube_wurzel(ordner.to_path_buf());
        let frage = |von_s, bis_s| LautheitAnfrage {
            pfad: pfad.to_string_lossy().to_string(),
            token: s.token.clone(),
            von_s,
            bis_s,
            ziel_lufs: None,
            ziel_dbtp: None,
        };
        // Der Ton bei 547-549 s liegt 7 s hinter dem Fenster (540 s).
        let ton = json_b(
            schnitt_lautheit(State(s.clone()), Query(frage(Some(547.0), Some(549.0)))).await,
        )
        .await;
        assert_eq!(ton["vonS"], 547.0, "{ton}");
        assert_eq!(ton["bisS"], 549.0, "{ton}");
        assert_eq!(ton["dauerS"], 2.0, "{ton}");
        let lufs = ton["integriertLufs"]
            .as_f64()
            .unwrap_or_else(|| panic!("keine Lautheit fuer den Ton hinter dem Fenster: {ton}"));
        assert!((-25.0..-5.0).contains(&lufs), "{lufs} LUFS");
        // Kontrolle: zwei Sekunden Stille an anderer Stelle derselben
        // Datei sind nicht messbar. Wer immer dieselbe Zahl liefert, faellt.
        let still = json_b(
            schnitt_lautheit(State(s.clone()), Query(frage(Some(542.0), Some(544.0)))).await,
        )
        .await;
        assert_eq!(still["vonS"], 542.0, "{still}");
        assert!(still["integriertLufs"].is_null(), "{still}");
        let ohne = json_b(schnitt_lautheit(State(s.clone()), Query(frage(None, None))).await).await;
        assert_eq!(ohne["vonS"], 0.0, "{ohne}");
        assert_eq!(ohne["bisS"], 540.0, "{ohne}");
        assert_eq!(ohne["fensterS"], 540.0, "{ohne}");
        assert_eq!(ohne["gekuerzt"], true, "{ohne}");
        assert!(ohne["integriertLufs"].is_null(), "{ohne}");
        assert!(ohne.get("dateiS").is_none(), "{ohne}");
        assert_eq!(ton["dateiS"], 550.0, "{ton}");
        assert_eq!(ton["bereichMaxS"], 540.0, "{ton}");
    }

    #[tokio::test]
    async fn einsaetze_hinter_dem_fenster_stehen_in_dateizeit() {
        let ordner = crate::testordner::Testordner::neu("route-slices");
        let pfad = lange_quelle(&ordner);
        let s = AppState::mit_audio("127.0.0.1:7796", None, None, false).unwrap();
        s.erlaube_wurzel(ordner.to_path_buf());
        let frage = |von_s, bis_s| SliceAnfrage {
            pfad: pfad.to_string_lossy().to_string(),
            token: s.token.clone(),
            empfindlichkeit: None,
            abstand_s: None,
            tempo: Some(120.0),
            schritte: None,
            von_s,
            bis_s,
        };
        // Ohne Angabe: die ersten 540 s, und die sind still. Die Antwort
        // traegt den Quellenbeleg genau dieser Analyse.
        let ohne = json_b(schnitt_slices(State(s.clone()), Query(frage(None, None))).await).await;
        assert_eq!(ohne["fensterS"], 540.0, "{ohne}");
        assert_eq!(ohne["gekuerzt"], true, "{ohne}");
        assert!(
            ohne["quellenFassung"]
                .as_str()
                .is_some_and(|s| !s.is_empty()),
            "{ohne}"
        );
        assert_eq!(ohne["einsaetze"].as_array().unwrap().len(), 0, "{ohne}");
        let mut namen: Vec<&str> = ohne
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        namen.sort_unstable();
        assert_eq!(
            namen,
            [
                "abstandS",
                "abtastrate",
                "einsaetze",
                "empfindlichkeit",
                "fensterS",
                "gekuerzt",
                "muster",
                "quellenFassung",
                "staerken"
            ]
        );

        // Mit Bereich: 544 bis 550 s. Drei Klicks und der Tonbeginn.
        let hinten =
            json_b(schnitt_slices(State(s.clone()), Query(frage(Some(544.0), Some(550.0)))).await)
                .await;
        assert_eq!(hinten["vonS"], 544.0, "{hinten}");
        assert_eq!(hinten["bisS"], 550.0, "{hinten}");
        assert_eq!(hinten["dateiS"], 550.0, "{hinten}");
        assert_eq!(hinten["quellenFassung"], ohne["quellenFassung"]);
        assert_eq!(hinten["bereichMaxS"], 540.0, "{hinten}");
        let zeiten: Vec<f64> = hinten["einsaetze"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_f64().unwrap())
            .collect();
        // Zeiten der Datei, nicht des Fensters: 545, nicht 1.
        // Die Klicks auf 10 ms; der Tonbeginn weicher (ein Sinus hat keine
        // Flanke, an der das Nachschaerfen haelt - 50 ms sind ein Fenster).
        let soll = [(545.0, 0.01), (545.5, 0.01), (546.0, 0.01), (547.0, 0.05)];
        assert_eq!(zeiten.len(), soll.len(), "{zeiten:?}");
        for (ist, (soll, toleranz)) in zeiten.iter().zip(soll) {
            assert!(
                (ist - soll).abs() <= toleranz,
                "{ist} statt {soll} ({zeiten:?})"
            );
        }
        // Das Muster zaehlt ab dem Bereichsanfang.
        assert_eq!(hinten["muster"][8], true, "{hinten}");

        // Kontrolle: Ein Bereich mitten im stehenden Ton hat keinen Einsatz
        // an seiner Kante - dort ist kein Anschlag, nur ein Schnitt.
        let im_ton =
            json_b(schnitt_slices(State(s.clone()), Query(frage(Some(547.5), Some(548.5)))).await)
                .await;
        assert_eq!(im_ton["einsaetze"].as_array().unwrap().len(), 0, "{im_ton}");
        assert_eq!(im_ton["vonS"], 547.5, "{im_ton}");
    }

    #[tokio::test]
    async fn noten_hinter_dem_fenster_nennen_ihre_stelle_in_der_datei() {
        let ordner = crate::testordner::Testordner::neu("route-noten");
        let pfad = lange_quelle(&ordner);
        let s = AppState::mit_audio("127.0.0.1:7796", None, None, false).unwrap();
        s.erlaube_wurzel(ordner.to_path_buf());
        let antwort = json_b(
            noten_vorschlag(
                State(s.clone()),
                Query(NotenAnfrage {
                    pfad: pfad.to_string_lossy().to_string(),
                    token: s.token.clone(),
                    von_s: Some(546.5),
                    bis_s: Some(549.5),
                    tempo: None,
                    schwelle: None,
                    min_hz: None,
                    max_hz: None,
                    auftrag: None,
                }),
            )
            .await,
        )
        .await;
        assert_eq!(antwort["vonS"], 546.5, "{antwort}");
        assert_eq!(antwort["bisS"], 549.5, "{antwort}");
        assert_eq!(antwort["dateiS"], 550.0, "{antwort}");
        assert_eq!(antwort["bereichMaxS"], 60.0, "{antwort}");
        let noten = antwort["noten"].as_array().unwrap();
        assert!(
            !noten.is_empty(),
            "keine Note hinter dem Fenster: {antwort}"
        );
        // Das A bei 440 Hz, eine halbe Sekunde nach dem Bereichsanfang -
        // und in der Datei bei 547 s.
        assert!(noten.iter().all(|n| n["midi"] == 69), "{antwort}");
        let start = noten[0]["startS"].as_f64().unwrap();
        let in_der_datei = noten[0]["startDateiS"].as_f64().unwrap();
        assert!((start - 0.5).abs() <= 0.15, "startS {start}");
        assert!(
            (in_der_datei - 547.0).abs() <= 0.15,
            "startDateiS {in_der_datei}"
        );
        assert!((in_der_datei - start - 546.5).abs() < 1e-9);
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn sampleheader_gehoert_zur_antwortlease_nicht_zum_spaeteren_pfad() {
        let ordner = crate::testordner::Testordner::neu("header-lease");
        let pfad = ordner.join("quelle.wav");
        let ersatz = ordner.join("ersatz.wav");
        let alt = ordner.join("alte-quelle.wav");
        schreibe_wav(&pfad, 44_100, 100.0);
        schreibe_wav(&ersatz, 44_100, 1000.0);
        let s = AppState::mit_audio("127.0.0.1:7796", None, None, false).unwrap();
        s.erlaube_wurzel(ordner.to_path_buf());
        let erwartet_a = wellen::samplefenster(s.ressourcen(), pfad.clone(), None, 1000, 32, None)
            .await
            .unwrap();
        let bytes_a = erwartet_a.as_slice().to_vec();
        let fassung_a = erwartet_a.quellenfassung().to_string();
        for (antwort, magic) in [
            (
                wellenform_datei(
                    State(s.clone()),
                    Query(WellenAnfrage {
                        pfad: pfad.to_string_lossy().to_string(),
                        token: s.token.clone(),
                        kopf: false,
                    }),
                )
                .await,
                &b"HWF1"[..],
            ),
            (
                wellen_ausschnitt(
                    State(s.clone()),
                    Query(AusschnittAnfrage {
                        pfad: pfad.to_string_lossy().to_string(),
                        von_s: 0.0,
                        bis_s: 1.0,
                        spalten: 64,
                        token: s.token.clone(),
                        farbe: "1".into(),
                        onsets: "1".into(),
                    }),
                )
                .await,
                &b"HWP1"[..],
            ),
        ] {
            assert_eq!(antwort.status(), StatusCode::OK);
            assert_eq!(
                antwort.headers()["x-hades-quellen-fassung"],
                fassung_a.as_str()
            );
            assert_eq!(
                antwort.headers()[header::CACHE_CONTROL],
                "private, no-cache"
            );
            let bytes = axum::body::to_bytes(antwort.into_body(), usize::MAX)
                .await
                .unwrap();
            assert_eq!(&bytes[..4], magic, "Byteformate bleiben unveraendert");
        }
        let antwort_a = hole_samples(&s, &pfad, 1000, 32, s.token.clone()).await;
        assert_eq!(antwort_a.status(), StatusCode::OK);
        assert_eq!(
            antwort_a.headers()["x-hades-quellen-fassung"],
            fassung_a.as_str()
        );
        assert_eq!(
            antwort_a.headers()[header::CACHE_CONTROL],
            "private, no-cache"
        );
        std::fs::rename(&pfad, &alt).unwrap();
        std::fs::rename(&ersatz, &pfad).unwrap();
        let bytes = axum::body::to_bytes(antwort_a.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(
            &bytes[..],
            bytes_a.as_slice(),
            "gehaltene Antwort bleibt A nach Pfadwechsel"
        );
        let antwort_b = hole_samples(&s, &pfad, 1000, 32, s.token.clone()).await;
        assert_eq!(antwort_b.status(), StatusCode::OK);
        let fassung_b = antwort_b.headers()["x-hades-quellen-fassung"]
            .to_str()
            .unwrap()
            .to_string();
        assert_ne!(
            fassung_b, fassung_a,
            "neue Pfadquelle B traegt einen anderen echten Beleg"
        );
        let bytes_b = axum::body::to_bytes(antwort_b.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_ne!(
            &bytes_b[..],
            bytes_a.as_slice(),
            "Negativorakel sind unterschiedliche echte PCM"
        );
    }

    /// Der Dateikopf nennt dieselbe Quellenfassung wie die Welle derselben Datei - und nach neuem Inhalt unter
    /// gleichem Pfad eine andere. Nur so kann eine offene Schnittseite mit dem billigen Kopf erkennen, dass ihre
    /// gezeichnete Welle veraltet ist. Die Kontrolle steckt im zweiten Teil: Wuerde der Kopf eine feste oder gar keine
    /// Fassung nennen, fiele `assert_ne!` (beziehungsweise der Zugriff auf den Kopf).
    #[cfg(windows)]
    #[tokio::test]
    async fn der_dateikopf_nennt_dieselbe_quellenfassung_wie_die_welle() {
        async fn frage(s: &Arc<AppState>, pfad: &std::path::Path, kopf: bool) -> Response {
            wellenform_datei(
                State(s.clone()),
                Query(WellenAnfrage {
                    pfad: pfad.to_string_lossy().to_string(),
                    token: s.token.clone(),
                    kopf,
                }),
            )
            .await
        }
        fn fassung(antwort: &Response) -> String {
            antwort.headers()["x-hades-quellen-fassung"]
                .to_str()
                .unwrap()
                .to_string()
        }
        let ordner = crate::testordner::Testordner::neu("kopf-fassung");
        let pfad = ordner.join("quelle.wav");
        let ersatz = ordner.join("ersatz.wav");
        let alt = ordner.join("alte-quelle.wav");
        schreibe_wav(&pfad, 44_100, 100.0);
        schreibe_wav(&ersatz, 44_100, 1000.0);
        let s = AppState::mit_audio("127.0.0.1:7796", None, None, false).unwrap();
        s.erlaube_wurzel(ordner.to_path_buf());
        let welle_a = frage(&s, &pfad, false).await;
        let kopf_a = frage(&s, &pfad, true).await;
        assert_eq!(welle_a.status(), StatusCode::OK);
        assert_eq!(kopf_a.status(), StatusCode::OK);
        assert_eq!(
            fassung(&kopf_a),
            fassung(&welle_a),
            "Kopf und Welle derselben Datei nennen dieselbe Fassung"
        );
        assert_eq!(kopf_a.headers()[header::CACHE_CONTROL], "private, no-cache");
        let a_fassung = fassung(&kopf_a);
        let roh = axum::body::to_bytes(kopf_a.into_body(), usize::MAX)
            .await
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&roh).unwrap();
        assert_eq!(json["abtastrate"], 44_100);
        assert!(json["kanaele"].as_u64().is_some_and(|k| k > 0), "{json}");
        assert!(json["frames"].as_u64().is_some_and(|f| f > 0), "{json}");
        // Neuer Inhalt unter gleichem Pfad: der Kopf nennt eine andere Fassung, und dieselbe wie die neue Welle.
        std::fs::rename(&pfad, &alt).unwrap();
        std::fs::rename(&ersatz, &pfad).unwrap();
        let kopf_b = frage(&s, &pfad, true).await;
        let welle_b = frage(&s, &pfad, false).await;
        assert_eq!(kopf_b.status(), StatusCode::OK);
        assert_eq!(welle_b.status(), StatusCode::OK);
        assert_ne!(
            fassung(&kopf_b),
            a_fassung,
            "neuer Inhalt unter gleichem Pfad ist eine neue Fassung"
        );
        assert_eq!(fassung(&kopf_b), fassung(&welle_b));
    }

    #[tokio::test]
    async fn deckroute_lehnt_altes_v_ab_und_quittiert_atomare_herkunft() {
        let ordner = crate::testordner::Testordner::neu("deck-header");
        let pfad = ordner.join("quelle.wav");
        schreibe_wav(&pfad, 44_100, 440.0);
        let s = AppState::mit_audio("127.0.0.1:7796", None, None, false).unwrap();
        let generation = s.neue_deck_generation(crate::deck::DeckId::A);
        let hwf = wellen::gesamtwellenform(s.ressourcen(), pfad)
            .await
            .unwrap();
        let quelle = hwf.quellenfassung().to_string();
        let original = hwf.as_slice().to_vec();
        let url_a = s
            .setze_wellenform_gehalten(
                crate::deck::DeckId::A,
                generation,
                original.clone(),
                quelle.clone(),
            )
            .unwrap();
        let stand_a = url_a.split("?v=").nth(1).unwrap().parse().unwrap();
        let antwort_a = wellenform(
            State(s.clone()),
            Pfad("a".into()),
            Query(WellenVersionsAnfrage { v: Some(stand_a) }),
        )
        .await;
        assert_eq!(antwort_a.status(), StatusCode::OK);
        assert_eq!(
            antwort_a.headers()["x-hades-wellen-stand"],
            stand_a.to_string().as_str()
        );
        assert_eq!(
            antwort_a.headers()["x-hades-track-generation"],
            generation.to_string().as_str()
        );
        assert_eq!(
            antwort_a.headers()["x-hades-quellen-fassung"],
            quelle.as_str()
        );
        // Dieselbe Trackgeneration kann eine spaetere Hintergrundwelle publizieren.
        let url_b = s
            .setze_wellenform_gehalten(
                crate::deck::DeckId::A,
                generation,
                original.clone(),
                quelle.clone(),
            )
            .unwrap();
        let stand_b = url_b.split("?v=").nth(1).unwrap().parse().unwrap();
        assert_ne!(stand_a, stand_b);
        let alt = wellenform(
            State(s.clone()),
            Pfad("a".into()),
            Query(WellenVersionsAnfrage { v: Some(stand_a) }),
        )
        .await;
        assert_eq!(
            alt.status(),
            StatusCode::CONFLICT,
            "alte URL gibt keine neuen Slotbytes vor"
        );
        let neu = wellenform(
            State(s.clone()),
            Pfad("a".into()),
            Query(WellenVersionsAnfrage { v: Some(stand_b) }),
        )
        .await;
        assert_eq!(neu.status(), StatusCode::OK);
        assert_eq!(
            neu.headers()["x-hades-wellen-stand"],
            stand_b.to_string().as_str()
        );
        let data = axum::body::to_bytes(neu.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(&data[..], original.as_slice());
        let naechste = s.neue_deck_generation(crate::deck::DeckId::A);
        assert!(
            s.setze_wellenform_gehalten(crate::deck::DeckId::A, generation, vec![0], quelle)
                .is_none(),
            "ueberholter Produzent kann aktuellen Slot nicht ersetzen"
        );
        assert!(naechste > generation);
        let legacy = wellenform(
            State(s),
            Pfad("a".into()),
            Query(WellenVersionsAnfrage::default()),
        )
        .await;
        assert_eq!(
            legacy.status(),
            StatusCode::OK,
            "Altclient bekommt belegten aktuellen Slot, keine erfundene neue Generation"
        );
        assert_eq!(
            legacy.headers()["x-hades-track-generation"],
            generation.to_string().as_str()
        );
    }

    #[test]
    fn fehlendes_verzeichnis_wird_erkannt() {
        let ergebnis = pruefe_ui_verzeichnis(Path::new("gibt-es-nicht-12345"));
        assert!(ergebnis.is_err());
    }

    /// Der Handler weist ab, was `pfad_erlaubt` ablehnt.
    ///
    /// Dass die Prüfung selbst hält, zeigt ein eigener Test (`ws.rs`,
    /// `pfadpruefung_laesst_nichts_von_ausserhalb_durch`).
    #[tokio::test]
    async fn wellenform_datei_weist_fremde_pfade_ab() {
        let s = AppState::mit_audio("127.0.0.1:7791", None, None, false).unwrap();

        for pfad in [
            r"C:\Windows\System32\config\SAM.wav",
            r"C:\Users\jemand-anders\Geheim\x.wav",
            r"daten\..\..\Windows\System32\x.wav",
        ] {
            let antwort = wellenform_datei(
                State(s.clone()),
                Query(WellenAnfrage {
                    pfad: pfad.to_string(),
                    token: s.token.clone(),
                    kopf: false,
                }),
            )
            .await;
            assert_eq!(
                antwort.status(),
                StatusCode::NOT_FOUND,
                "{pfad} haette 404 bekommen muessen"
            );
        }
    }

    /// Ohne Sitzungstoken liefert die Route nichts — auch nicht für eine
    /// Datei, die sie sonst herausgäbe.
    ///
    /// `ws.rs` prüft das Token beim Verbindungsaufbau, die HTTP-Route bei jeder
    /// Anfrage.
    #[tokio::test]
    async fn wellenform_datei_verlangt_das_sitzungstoken() {
        let ordner = crate::testordner::Testordner::neu("wellentoken");
        let datei = ordner.join("keine-echte.wav");
        std::fs::write(&datei, b"das ist kein WAV").expect("Testdatei");

        // Den eigenen Testordner ausdrücklich freigeben: TEMP kann außerhalb
        // von USERPROFILE liegen. Hier soll nur das Token den Unterschied machen.
        let s = AppState::mit_audio("127.0.0.1:7794", None, None, false).unwrap();
        s.erlaube_wurzel(ordner.to_path_buf());

        let ohne = wellenform_datei(
            State(s.clone()),
            Query(WellenAnfrage {
                pfad: datei.to_string_lossy().to_string(),
                token: "falsch".to_string(),
                kopf: false,
            }),
        )
        .await;
        assert_eq!(
            ohne.status(),
            StatusCode::NOT_FOUND,
            "ohne gueltiges Token darf die Route nichts sagen"
        );

        let mit = wellenform_datei(
            State(s.clone()),
            Query(WellenAnfrage {
                pfad: datei.to_string_lossy().to_string(),
                token: s.token.clone(),
                kopf: false,
            }),
        )
        .await;
        // 422: durch die Pfadpruefung, gescheitert erst am Decoder. Damit
        // steht fest, dass oben das TOKEN abgewiesen hat und nicht der Pfad.
        assert_eq!(
            mit.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "mit gueltigem Token muss dieselbe Datei bis zum Decoder kommen"
        );
    }

    /// Eine Datei, die es wirklich gibt und die trotzdem nicht gelesen
    /// werden darf.
    #[tokio::test]
    async fn wellenform_datei_weist_eine_existierende_fremddatei_ab() {
        let system = std::env::var_os("WINDIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| if cfg!(windows) { r"C:\Windows" } else { "/etc" }.into());

        let fremd = std::fs::read_dir(&system)
            .expect("der Ordner des Systems ist lesbar")
            .flatten()
            .find(|e| e.path().is_file())
            .map(|e| e.path());

        // Kein stilles Ueberspringen: Ohne diese Datei prueft der Test
        // nichts, und das muss man sehen.
        let fremd =
            fremd.expect("im Ordner des Systems liegt keine Datei - dieser Test braucht eine");
        assert!(
            fremd.exists(),
            "{fremd:?} muss es geben, sonst misst der Test canonicalize"
        );

        let s = AppState::mit_audio("127.0.0.1:7793", None, None, false).unwrap();
        let antwort = wellenform_datei(
            State(s.clone()),
            Query(WellenAnfrage {
                pfad: fremd.to_string_lossy().to_string(),
                token: s.token.clone(),
                kopf: false,
            }),
        )
        .await;

        // 404 und nicht 422. Der Unterschied ist der ganze Test.
        assert_eq!(
            antwort.status(),
            StatusCode::NOT_FOUND,
            "{fremd:?} existiert, liegt aber ausserhalb jeder Wurzel und muss abgewiesen werden"
        );
    }

    /// Die Kontrolle: Eine erlaubte, aber unlesbare Datei kommt durch die
    /// Pfadprüfung und scheitert erst am Decoder.
    ///
    /// Ohne sie bestünde der Test darüber auch dann, wenn der Handler
    /// schlicht immer 404 lieferte — dann wäre die Route tot und niemand
    /// merkte es.
    #[tokio::test]
    async fn wellenform_datei_kommt_bis_zum_decoder() {
        let ordner = crate::testordner::Testordner::neu("wellenroute");
        let datei = ordner.join("keine-echte.wav");
        std::fs::write(&datei, b"das ist kein WAV").expect("Testdatei");

        let s = AppState::mit_audio("127.0.0.1:7792", None, None, false).unwrap();
        // Der Ordner wird zur Wurzel erklaert - am Zustand, nicht in der Umgebung.
        s.erlaube_wurzel(ordner.to_path_buf());

        let antwort = wellenform_datei(
            State(s.clone()),
            Query(WellenAnfrage {
                pfad: datei.to_string_lossy().to_string(),
                token: s.token.clone(),
                kopf: false,
            }),
        )
        .await;

        // 422 und nicht 404. Der Unterschied ist der ganze Punkt: Die Pfadpruefung hat
        // die Datei durchgelassen, erst der Decoder hat abgelehnt.
        assert_eq!(
            antwort.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "eine erlaubte, aber kaputte Datei muss am Decoder scheitern, nicht an der Pfadpruefung"
        );
    }

    /// Baut eine echte, dekodierbare WAV-Datei: 16 Bit, Stereo, 44,1 kHz.
    ///
    /// Eine echte Datei und keine Attrappe, weil der Beleg sonst nichts über
    /// den Decoder sagt — und weil `nach_bytes` erst dann überhaupt Spalten
    /// zu schreiben hat.
    #[cfg(test)]
    fn schreibe_wav(pfad: &Path, frames: usize, hz: f32) {
        let daten = frames * 4;
        let mut b: Vec<u8> = Vec::with_capacity(44 + daten);
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&((36 + daten) as u32).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes()); // PCM
        b.extend_from_slice(&2u16.to_le_bytes()); // Kanaele
        b.extend_from_slice(&44_100u32.to_le_bytes());
        b.extend_from_slice(&(44_100u32 * 4).to_le_bytes());
        b.extend_from_slice(&4u16.to_le_bytes()); // Blockausrichtung
        b.extend_from_slice(&16u16.to_le_bytes()); // Bit je Probe
        b.extend_from_slice(b"data");
        b.extend_from_slice(&(daten as u32).to_le_bytes());
        for n in 0..frames {
            let x = (std::f32::consts::TAU * hz * n as f32 / 44_100.0).sin() * 0.5;
            let s = (x * 32_767.0) as i16;
            b.extend_from_slice(&s.to_le_bytes());
            b.extend_from_slice(&s.to_le_bytes());
        }
        std::fs::write(pfad, &b).expect("WAV schreiben");
    }

    #[cfg(test)]
    async fn hole_ausschnitt(
        s: &Arc<AppState>,
        datei: &Path,
        farbe: &str,
        token: String,
    ) -> Response {
        hole_ausschnitt_mit(s, datei, farbe, "", token).await
    }

    #[cfg(test)]
    async fn hole_ausschnitt_mit(
        s: &Arc<AppState>,
        datei: &Path,
        farbe: &str,
        onsets: &str,
        token: String,
    ) -> Response {
        wellen_ausschnitt(
            State(s.clone()),
            Query(AusschnittAnfrage {
                pfad: datei.to_string_lossy().to_string(),
                von_s: 0.0,
                bis_s: 1.0,
                spalten: 64,
                token,
                farbe: farbe.to_string(),
                onsets: onsets.to_string(),
            }),
        )
        .await
    }

    /// `farbe=1` liefert neun Byte je Spalte und setzt Bit 0 der Flags.
    ///
    /// Mit Kontrolle in beide Richtungen. Ohne den Parameter müssen es
    /// genau sechs Byte je Spalte sein und die Flags null — sonst bewiese der
    /// Test nur, dass irgendetwas herauskommt, und ein Handler, der immer
    /// neun Byte schriebe, bräche jeden alten Leser, ohne aufzufallen.
    #[tokio::test]
    async fn ausschnitt_mit_farbe_traegt_drei_baender_je_spalte() {
        let ordner = crate::testordner::Testordner::neu("farbroute");
        let datei = ordner.join("farbe.wav");
        schreibe_wav(&datei, 44_100, 1000.0);

        let s = AppState::mit_audio("127.0.0.1:7793", None, None, false).unwrap();
        s.erlaube_wurzel(ordner.to_path_buf());

        // --- mit Farbe ---
        let antwort = hole_ausschnitt(&s, &datei, "1", s.token.clone()).await;
        assert_eq!(antwort.status(), StatusCode::OK, "mit Token muss es gehen");
        let b = axum::body::to_bytes(antwort.into_body(), usize::MAX)
            .await
            .expect("Rumpf");
        assert_eq!(&b[0..4], b"HWP1", "Kennung");
        assert_eq!(u16::from_le_bytes([b[4], b[5]]), 1, "Version bleibt 1");
        assert_eq!(u16::from_le_bytes([b[6], b[7]]), 1, "Flag-Bit 0 gesetzt");
        let n = u32::from_le_bytes([b[16], b[17], b[18], b[19]]) as usize;
        assert!(n > 0, "eine Sekunde muss Spalten ergeben");
        assert_eq!(b.len(), 32 + n * 9, "Kopf + {n} Spalten zu neun Byte");

        // Ein 1-kHz-Sinus muss in der Mitte liegen, nicht im Bass oder oben.
        // Ohne diese Zeile bewiese der Test nur die Laenge, nicht den Inhalt.
        let mitte_ist_lauter = (0..n).any(|i| {
            let o = 32 + i * 9;
            b[o + 7] > b[o + 6] && b[o + 7] > b[o + 8]
        });
        assert!(mitte_ist_lauter, "1 kHz gehoert ins mittlere Band");

        let ohne = hole_ausschnitt(&s, &datei, "", s.token.clone()).await;
        assert_eq!(ohne.status(), StatusCode::OK);
        let o = axum::body::to_bytes(ohne.into_body(), usize::MAX)
            .await
            .expect("Rumpf");
        assert_eq!(u16::from_le_bytes([o[6], o[7]]), 0, "ohne Farbe kein Flag");
        assert_eq!(o.len(), 32 + n * 6, "ohne Farbe sechs Byte je Spalte");

        // --- Kontrolle: ohne Token gar nichts ---
        let fremd = hole_ausschnitt(&s, &datei, "1", "falsch".to_string()).await;
        assert_eq!(
            fremd.status(),
            StatusCode::NOT_FOUND,
            "ohne Sitzungstoken liefert die Route nichts"
        );

        let _ = std::fs::remove_file(&datei);
    }

    /// `onsets=1` setzt Bit 1 und haengt ein Byte je Spalte an.
    ///
    /// Vier Kombinationen, vier Schrittweiten - und die Kontrolle steckt darin.
    #[tokio::test]
    async fn ausschnitt_mit_onsets_traegt_ein_byte_je_spalte() {
        let ordner = crate::testordner::Testordner::neu("onsetroute");
        let datei = ordner.join("onsets.wav");
        schreibe_wav(&datei, 44_100, 1000.0);

        let s = AppState::mit_audio("127.0.0.1:7794", None, None, false).unwrap();
        s.erlaube_wurzel(ordner.to_path_buf());

        let mut laengen = Vec::new();
        for (farbe, onsets, flag, schritt) in [
            ("", "", 0u16, 6usize),
            ("1", "", 1, 9),
            ("", "1", 2, 7),
            ("1", "1", 3, 10),
        ] {
            let antwort = hole_ausschnitt_mit(&s, &datei, farbe, onsets, s.token.clone()).await;
            assert_eq!(
                antwort.status(),
                StatusCode::OK,
                "farbe={farbe} onsets={onsets}"
            );
            let b = axum::body::to_bytes(antwort.into_body(), usize::MAX)
                .await
                .expect("Rumpf");
            assert_eq!(&b[0..4], b"HWP1");
            assert_eq!(u16::from_le_bytes([b[4], b[5]]), 1, "Version bleibt 1");
            assert_eq!(
                u16::from_le_bytes([b[6], b[7]]),
                flag,
                "Flags bei farbe={farbe} onsets={onsets}"
            );
            let n = u32::from_le_bytes([b[16], b[17], b[18], b[19]]) as usize;
            assert!(n > 0, "eine Sekunde muss Spalten ergeben");
            assert_eq!(b.len(), 32 + n * schritt, "farbe={farbe} onsets={onsets}");
            laengen.push(b.len());
        }
        // Vier verschiedene Laengen - ohne diese Zeile bestuende der Test
        // auch dann, wenn alle vier Faelle dieselbe Antwort lieferten.
        laengen.sort_unstable();
        laengen.dedup();
        assert_eq!(laengen.len(), 4, "vier Kombinationen, vier Laengen");

        let _ = std::fs::remove_file(&datei);
    }

    #[cfg(test)]
    async fn hole_samples(
        s: &Arc<AppState>,
        datei: &Path,
        von_frame: u64,
        anzahl: u32,
        token: String,
    ) -> Response {
        wellen_samples(
            State(s.clone()),
            Query(SampleAnfrage {
                pfad: datei.to_string_lossy().to_string(),
                von_frame,
                anzahl,
                token,
            }),
        )
        .await
    }

    /// `/wellen-samples` liefert rohe `i16` — und zwar genau die der Datei.
    ///
    /// Der Kern ist der Inhalt, nicht die Länge. Die WAV wird mit `(sin(…) * 0,5 * 32767)
    /// as i16` geschrieben; genau diese Zahlen müssen zurückkommen.
    #[tokio::test]
    async fn samples_liefern_die_werte_der_datei() {
        let ordner = crate::testordner::Testordner::neu("sampleroute");
        let datei = ordner.join("samples.wav");
        let frames = 44_100usize;
        let hz = 1000.0f32;
        schreibe_wav(&datei, frames, hz);

        let s = AppState::mit_audio("127.0.0.1:7795", None, None, false).unwrap();
        s.erlaube_wurzel(ordner.to_path_buf());

        let antwort = hole_samples(&s, &datei, 1000, 16, s.token.clone()).await;
        assert_eq!(antwort.status(), StatusCode::OK, "mit Token muss es gehen");
        let b = axum::body::to_bytes(antwort.into_body(), usize::MAX)
            .await
            .expect("Rumpf");
        assert_eq!(&b[0..4], b"HWS1", "Kennung");
        assert_eq!(u16::from_le_bytes([b[4], b[5]]), 1, "Version");
        assert_eq!(
            u32::from_le_bytes([b[8], b[9], b[10], b[11]]),
            44_100,
            "Abtastrate"
        );
        assert_eq!(
            u32::from_le_bytes([b[12], b[13], b[14], b[15]]),
            2,
            "zwei Kanaele"
        );
        assert_eq!(
            u32::from_le_bytes([b[16], b[17], b[18], b[19]]),
            16,
            "16 Frames angefragt, 16 geliefert"
        );
        assert_eq!(
            u64::from_le_bytes([b[20], b[21], b[22], b[23], b[24], b[25], b[26], b[27]]),
            1000,
            "von_frame steht im Kopf"
        );
        assert_eq!(b.len(), 32 + 16 * 4, "Kopf plus 16 Frames zu vier Byte");

        // Die Werte selbst. Der Decoder liefert `i16/32768` als `f32`, und
        // `zu_i16` rechnet mit 32767 zurueck — ein Schritt Abweichung ist
        // damit erlaubt, mehr nicht.
        for k in 0..16usize {
            let soll = ((std::f32::consts::TAU * hz * (1000 + k) as f32 / 44_100.0).sin()
                * 0.5
                * 32_767.0) as i16;
            let p = 32 + k * 4;
            let ist = i16::from_le_bytes([b[p], b[p + 1]]);
            assert!(
                (i32::from(ist) - i32::from(soll)).abs() <= 1,
                "Frame {k}: {ist} statt {soll}"
            );
            let rechts = i16::from_le_bytes([b[p + 2], b[p + 3]]);
            assert_eq!(rechts, ist, "die WAV traegt links und rechts gleich");
        }

        // Kontrolle 1: Der Sinus schwingt wirklich — kaeme eine Nullreihe,
        // waere jeder Vergleich oben zufaellig erfuellt gewesen.
        let spitze = (0..16usize)
            .map(|k| i16::from_le_bytes([b[32 + k * 4], b[33 + k * 4]]).abs())
            .max()
            .unwrap();
        assert!(spitze > 1000, "nur {spitze} Ausschlag - das ist Stille");

        // Kontrolle 2: an der Dateigrenze wird gekuerzt, nicht aufgefuellt.
        let rand = hole_samples(&s, &datei, frames as u64 - 5, 100, s.token.clone()).await;
        let r = axum::body::to_bytes(rand.into_body(), usize::MAX)
            .await
            .expect("Rumpf");
        assert_eq!(
            u32::from_le_bytes([r[16], r[17], r[18], r[19]]),
            5,
            "hinter dem Ende darf keine Stille erfunden werden"
        );
        assert_eq!(r.len(), 32 + 5 * 4);

        // Kontrolle 3: anzahl = 0 ist ein Fehler, keine leere Antwort.
        let leer = hole_samples(&s, &datei, 0, 0, s.token.clone()).await;
        assert_eq!(leer.status(), StatusCode::UNPROCESSABLE_ENTITY);

        // Kontrolle 4: ohne Sitzungstoken sagt die Route nichts — und zwar
        // mit derselben 404-Meldung wie ein verbotener Pfad.
        let fremd = hole_samples(&s, &datei, 0, 16, "falsch".to_string()).await;
        assert_eq!(fremd.status(), StatusCode::NOT_FOUND);

        let _ = std::fs::remove_file(&datei);
    }

    /// Über `ANZAHL_MAX` hinaus wird geklemmt statt geliefert.
    ///
    /// Ohne diese Grenze bestimmte der Client, wieviel die Engine in einem
    /// Zug in den Speicher legt: `anzahl = 4 Mrd.` wären 16 GiB.
    #[tokio::test]
    async fn samples_klemmen_bei_der_obergrenze() {
        let ordner = crate::testordner::Testordner::neu("samplemax");
        let datei = ordner.join("lang.wav");
        schreibe_wav(&datei, 70_000, 100.0);

        let s = AppState::mit_audio("127.0.0.1:7796", None, None, false).unwrap();
        s.erlaube_wurzel(ordner.to_path_buf());

        let antwort = hole_samples(&s, &datei, 0, u32::MAX, s.token.clone()).await;
        assert_eq!(antwort.status(), StatusCode::OK);
        let b = axum::body::to_bytes(antwort.into_body(), usize::MAX)
            .await
            .expect("Rumpf");
        assert_eq!(
            u32::from_le_bytes([b[16], b[17], b[18], b[19]]),
            65_536,
            "die Anzahl muss auf ANZAHL_MAX geklemmt werden"
        );
        assert_eq!(b.len(), 32 + 65_536 * 4);

        let _ = std::fs::remove_file(&datei);
    }

    /// Liest den Rumpf einer Antwort als Text.
    #[cfg(test)]
    #[cfg_attr(not(windows), allow(dead_code))] // nur die Proben für Windows brauchen sie
    async fn rumpf_text(antwort: Response) -> String {
        let b = axum::body::to_bytes(antwort.into_body(), usize::MAX)
            .await
            .expect("Rumpf");
        String::from_utf8(b.to_vec()).expect("Text")
    }

    /// Eine Datei, die ein anderes Programm gerade schreibt, ist „gesperrt“ — 423, mit dem Satz.
    ///
    /// Ein 422 hieße für die Oberfläche „die Datei ist kaputt“ statt „warte, bis das andere
    /// Programm fertig ist“. 423 sagt, was los ist: nicht der Inhalt, die Sperre.
    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ein_fremder_schreibgriff_antwortet_jede_dateiroute_mit_423_und_dem_satz() {
        let ordner = crate::testordner::Testordner::neu("route-belegt");
        let datei = ordner.join("belegt.wav");
        schreibe_wav(&datei, 44_100, 440.0);
        let s = AppState::mit_audio("127.0.0.1:7911", None, None, false).unwrap();
        s.erlaube_wurzel(ordner.to_path_buf());
        let pfad = datei.to_string_lossy().to_string();
        let token = s.token.clone();

        async fn alle_routen(
            s: &Arc<AppState>,
            datei: &Path,
            pfad: &str,
            token: &str,
        ) -> Vec<(&'static str, Response)> {
            let (welle, ausschnitt, samples, slices, lautheit, noten) = tokio::join!(
                wellenform_datei(
                    State(s.clone()),
                    Query(WellenAnfrage {
                        pfad: pfad.to_string(),
                        token: token.to_string(),
                        kopf: false,
                    }),
                ),
                hole_ausschnitt(s, datei, "", token.to_string()),
                hole_samples(s, datei, 0, 16, token.to_string()),
                schnitt_slices(
                    State(s.clone()),
                    Query(SliceAnfrage {
                        pfad: pfad.to_string(),
                        token: token.to_string(),
                        empfindlichkeit: None,
                        abstand_s: None,
                        tempo: None,
                        schritte: None,
                        von_s: None,
                        bis_s: None,
                    }),
                ),
                schnitt_lautheit(
                    State(s.clone()),
                    Query(LautheitAnfrage {
                        pfad: pfad.to_string(),
                        token: token.to_string(),
                        von_s: None,
                        bis_s: None,
                        ziel_lufs: None,
                        ziel_dbtp: None,
                    }),
                ),
                noten_vorschlag(
                    State(s.clone()),
                    Query(NotenAnfrage {
                        pfad: pfad.to_string(),
                        token: token.to_string(),
                        von_s: None,
                        bis_s: None,
                        tempo: None,
                        schwelle: None,
                        min_hz: None,
                        max_hz: None,
                        auftrag: None,
                    }),
                ),
            );
            vec![
                ("/wellenform-datei", welle),
                ("/wellen-ausschnitt", ausschnitt),
                ("/wellen-samples", samples),
                ("/schnitt-slices", slices),
                ("/schnitt-lautheit", lautheit),
                ("/noten-vorschlag", noten),
            ]
        }

        // Ein fremdes Programm schreibt die Datei: Der Griff bleibt offen.
        let fremd = std::fs::OpenOptions::new()
            .write(true)
            .open(&datei)
            .unwrap();
        let belegt = alle_routen(&s, &datei, &pfad, &token).await;
        let mut abweichungen: Vec<String> = Vec::new();
        for (route, antwort) in belegt {
            let status = antwort.status();
            let text = rumpf_text(antwort).await;
            if status != StatusCode::LOCKED || text != crate::ressourcen::dateifassung::BELEGT_SATZ
            {
                abweichungen.push(format!("{route}: {status} {text:?}"));
            }
        }
        assert!(
            abweichungen.is_empty(),
            "jede Route soll 423 mit dem Satz antworten:\n{}",
            abweichungen.join("\n")
        );

        // Kontrolle: Der Schreiber ist weg, dieselben Routen antworten mit einer Antwort in der
        // Sache (200) — nicht mit 423, 404 oder 422.
        drop(fremd);
        let frei = alle_routen(&s, &datei, &pfad, &token).await;
        for (route, antwort) in frei {
            assert_eq!(
                antwort.status(),
                StatusCode::OK,
                "{route}: ohne fremden Schreiber muss die Datei bedient werden"
            );
        }
    }

    /// Wo `ui/` liegt — unabhängig vom Arbeitsverzeichnis des Testlaufs.
    ///
    /// `ui_verzeichnis()` rechnet relativ zum Arbeitsverzeichnis, und das ist bei
    /// `cargo test` der Crate-Ordner, nicht der Projektstamm. Ein Test, der das
    /// verwechselt, findet die Dateien nicht und bestünde deshalb.
    fn ui_ordner_fuer_test() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("engine/ hat einen Elternordner")
            .join("ui")
    }

    #[test]
    fn die_csp_nennt_jede_richtung_und_erlaubt_kein_unsafe_inline() {
        let csp = Rahmen::Keiner.csp("abc");
        for richtung in [
            "default-src 'none'",
            "script-src 'self' 'nonce-abc'",
            "style-src 'self'",
            "img-src 'self' data:",
            "connect-src 'self' ws://127.0.0.1:* ws://localhost:*",
            "font-src 'self'",
            "frame-src 'none'",
            "frame-ancestors 'none'",
            "base-uri 'none'",
            "form-action 'none'",
        ] {
            assert!(
                csp.contains(richtung),
                "in der CSP fehlt: {richtung}\n{csp}"
            );
        }
        // Der eine Wert, der die ganze Richtlinie wertlos machen würde.
        assert!(!csp.contains("unsafe-inline"), "{csp}");
        assert!(!csp.contains("unsafe-eval"), "{csp}");
        // Kontrolle: Der Melder oben würde auch etwas finden.
        assert!(!csp.contains("gibt-es-nicht"));
        assert!(!csp.contains('{'), "ein Platzhalter blieb stehen: {csp}");
    }

    /// Gelesen wird die fertige Antwort, nicht die Vorlage.
    #[test]
    fn nur_der_schnitt_liegt_in_einem_rahmen_und_nur_in_der_hauptseite() {
        for (datei, zeigt, in_wem, alt) in [
            ("index.html", "'self'", "'none'", "DENY"),
            ("schnitt.html", "'none'", "'self'", "SAMEORIGIN"),
            ("welle3d.html", "'none'", "'none'", "DENY"),
            ("vorschau.html", "'none'", "'none'", "DENY"),
        ] {
            let antwort = seitenantwort(NONCE_PLATZHALTER.to_string(), Rahmen::von(datei), "marke");
            let kopf = |name| antwort.headers().get(name).unwrap().to_str().unwrap();
            assert_eq!(kopf(header::X_FRAME_OPTIONS), alt, "{datei}");
            assert_eq!(kopf(header::CACHE_CONTROL), "no-store", "{datei}");
            let regeln: Vec<_> = kopf(header::CONTENT_SECURITY_POLICY)
                .split(';')
                .map(str::trim)
                .filter(|r| r.starts_with("frame-"))
                .collect();
            // Genau diese zwei Zeilen: kein `*`, keine fremde Herkunft, nichts doppelt.
            assert_eq!(
                regeln,
                [
                    format!("frame-src {zeigt}"),
                    format!("frame-ancestors {in_wem}")
                ],
                "{datei}"
            );
        }
    }

    #[test]
    fn jede_nonce_ist_neu_und_hat_die_erwartete_form() {
        let a = csp_nonce();
        let b = csp_nonce();
        assert_eq!(a.len(), 32, "16 Bytes hexadezimal");
        assert_ne!(a, b, "eine wiederholte Nonce wäre abschreibbar");
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn beide_seiten_tragen_beide_platzhalter_genau_einmal() {
        for datei in ["index.html", "schnitt.html", "welle3d.html"] {
            let inhalt = std::fs::read_to_string(ui_ordner_fuer_test().join(datei))
                .unwrap_or_else(|e| panic!("{datei} nicht lesbar: {e}"));
            assert_eq!(
                inhalt.matches(NONCE_PLATZHALTER).count(),
                1,
                "{datei} braucht genau ein nonce-Attribut"
            );
            assert_eq!(inhalt.matches(TOKEN_PLATZHALTER).count(), 1, "{datei}");
        }
    }

    #[test]
    fn keine_seite_traegt_ein_style_attribut() {
        // `style-src 'self'` blockt Stilattribute.
        for datei in ["index.html", "schnitt.html", "welle3d.html"] {
            let inhalt = std::fs::read_to_string(ui_ordner_fuer_test().join(datei))
                .unwrap_or_else(|e| panic!("{datei} nicht lesbar: {e}"));
            assert_eq!(
                inhalt.matches("style=\"").count(),
                0,
                "{datei} trägt ein style-Attribut — das blockt style-src 'self'"
            );
            // Kontrolle: Der Melder findet das Muster, wenn es da ist.
            let verdorben = format!("{inhalt}<div style=\"left:0\"></div>");
            assert_eq!(verdorben.matches("style=\"").count(), 1, "{datei}");
        }
    }

    #[test]
    fn platzhalter_wird_ersetzt() {
        // Die echten Einstiegseiten pruefen, damit eine geaenderte
        // Tokenablage den Test nicht an einer erfundenen Vorlage vorbeifuehrt.
        //
        // Die 3D-Seite liest der Test von der Platte statt mit `include_str!`.
        let welle3d = std::fs::read_to_string(ui_ordner_fuer_test().join("welle3d.html"))
            .unwrap_or_else(|e| panic!("welle3d.html nicht lesbar: {e}"));
        for vorlage in [
            include_str!("../../../ui/index.html"),
            include_str!("../../../ui/schnitt.html"),
            welle3d.as_str(),
        ] {
            assert!(vorlage.contains(TOKEN_PLATZHALTER));
            let fertig = vorlage.replace(TOKEN_PLATZHALTER, "abc123");
            let token = fertig
                .split_once(r#"<script id="hades-token" type="application/json">"#)
                .expect("Tokenblock der echten Seite")
                .1
                .split_once("</script>")
                .expect("geschlossener Tokenblock")
                .0;
            assert_eq!(serde_json::from_str::<String>(token).unwrap(), "abc123");
            assert!(!fertig.contains(TOKEN_PLATZHALTER));
        }
    }

    fn testpaket(ordner: &Path) -> (PathBuf, PathBuf, PathBuf) {
        let paket = ordner
            .join("releases")
            .join("0123456789abcdef0123456789abcdef01234567-20260102T030405-1a2b3c4d");
        std::fs::create_dir_all(paket.join("ui")).unwrap();
        let exe = paket.join("hades-engine.exe");
        std::fs::write(&exe, b"zwoelf Bytes").unwrap();
        let manifest = paket.join("manifest.json");
        std::fs::write(&manifest, br#"{"manifestVersion":1}"#).unwrap();
        (paket, exe, manifest)
    }

    #[test]
    fn fassungsangaben_nennen_paket_profil_und_lage() {
        let ordner = crate::testordner::Testordner::neu("fassung");
        let (paket, exe, manifest) = testpaket(&ordner);
        let f = fassungsangaben(&exe, &paket.join("ui"), Some(manifest.as_path()));
        assert_eq!(
            f.paket.as_deref(),
            Some("0123456789abcdef0123456789abcdef01234567-20260102T030405-1a2b3c4d")
        );
        assert_eq!(f.exe_bytes, Some(12));
        assert!(
            f.exe_geaendert_ms.is_some_and(|ms| ms > 1_700_000_000_000),
            "{f:?}"
        );
        assert_eq!(f.exe_im_paket, Some(true));
        assert_eq!(f.ui_im_paket, Some(true));
        assert_eq!(
            f.profil,
            if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            }
        );

        // Kontrollen: EXE und Oberflaeche ausserhalb des Pakets heissen so.
        let fremd = ordner.join("fremder-ordner");
        std::fs::create_dir_all(fremd.join("ui")).unwrap();
        let fremde_exe = fremd.join("hades-engine.exe");
        std::fs::write(&fremde_exe, b"x").unwrap();
        let g = fassungsangaben(&fremde_exe, &fremd.join("ui"), Some(manifest.as_path()));
        assert_eq!((g.exe_im_paket, g.ui_im_paket), (Some(false), Some(false)));
        // Der Paketordner selbst ist nicht seine Oberflaeche.
        assert_eq!(
            fassungsangaben(&exe, &paket, Some(manifest.as_path())).ui_im_paket,
            Some(false)
        );

        // Ein Umweg ueber `..` zeigt trotzdem ins Paket.
        let umweg = paket.join("ui").join("..").join("hades-engine.exe");
        assert_eq!(
            fassungsangaben(&umweg, &paket.join("ui"), Some(manifest.as_path())).exe_im_paket,
            Some(true)
        );

        // Ohne Paket: keine Kennung und keine Lage, Groesse und Zeit der EXE
        // trotzdem — ein Bericht aus `cargo run` bestimmt seinen Bau daran.
        let ohne = fassungsangaben(&fremde_exe, &fremd.join("ui"), None);
        assert_eq!(
            (
                ohne.paket,
                ohne.exe_im_paket,
                ohne.ui_im_paket,
                ohne.exe_bytes
            ),
            (None, None, None, Some(1))
        );

        // Eine EXE, die es nicht gibt, hat weder Groesse noch Zeit und liegt nirgends.
        let weg = fassungsangaben(
            &paket.join("gibt-es-nicht.exe"),
            &paket.join("ui"),
            Some(manifest.as_path()),
        );
        assert_eq!(
            (weg.exe_bytes, weg.exe_geaendert_ms, weg.exe_im_paket),
            (None, None, Some(false))
        );
    }

    /// Unter Windows ist die Schreibung eines Pfads kein Unterschied: Der Starter
    /// vergleicht ohne Ruecksicht darauf, und die Lage im Paket faellt dasselbe Urteil.
    #[cfg(windows)]
    #[test]
    fn lage_im_paket_ohne_ruecksicht_auf_schreibung() {
        let ordner = crate::testordner::Testordner::neu("schreibung");
        let (paket, exe, manifest) = testpaket(&ordner);
        let exe_gross = PathBuf::from(exe.to_string_lossy().to_uppercase());
        let ui_gross = PathBuf::from(paket.join("ui").to_string_lossy().to_uppercase());
        assert_ne!(
            exe_gross, exe,
            "die Kontrolle braucht eine andere Schreibung"
        );
        let f = fassungsangaben(&exe_gross, &ui_gross, Some(manifest.as_path()));
        assert_eq!(
            (f.exe_im_paket, f.ui_im_paket),
            (Some(true), Some(true)),
            "{f:?}"
        );
    }

    #[test]
    fn manifest_mit_bom_wird_gelesen() {
        let ordner = crate::testordner::Testordner::neu("bom");
        let mit = ordner.join("mit-bom.json");
        std::fs::write(&mit, b"\xEF\xBB\xBF{\"sourceCommit\":\"abc\"}").unwrap();
        assert_eq!(manifest_lesen(&mit).unwrap()["sourceCommit"], "abc");
        let ohne = ordner.join("ohne-bom.json");
        std::fs::write(&ohne, b"{\"sourceCommit\":\"abc\"}").unwrap();
        assert_eq!(manifest_lesen(&ohne).unwrap()["sourceCommit"], "abc");
        // Kontrollen: kaputtes JSON und eine fehlende Datei bleiben Fehler mit Grund.
        let kaputt = ordner.join("kaputt.json");
        std::fs::write(&kaputt, b"\xEF\xBB\xBF{kaputt").unwrap();
        assert!(
            manifest_lesen(&kaputt)
                .unwrap_err()
                .contains("kein gueltiges JSON")
        );
        assert!(
            manifest_lesen(&ordner.join("fehlt.json"))
                .unwrap_err()
                .contains("nicht lesbar")
        );
        // Und warum es den Schnitt braucht: serde_json allein weist das BOM ab.
        assert!(serde_json::from_slice::<serde_json::Value>(b"\xEF\xBB\xBF{}").is_err());
    }

    #[test]
    fn laufzeit_bericht_traegt_alte_und_neue_felder() {
        let bericht = laufzeit_bericht().expect("Bericht");
        for feld in [
            "pid",
            "engineVersion",
            "protocolVersion",
            "executable",
            "uiDirectory",
            "runtimeManifestPath",
            "runtimeManifest",
            "legacy",
            "runtimeBundle",
            "buildProfile",
            "executableBytes",
            "executableModifiedUnixMs",
            "executableInBundle",
            "uiDirectoryInBundle",
        ] {
            assert!(bericht.get(feld).is_some(), "{feld} fehlt: {bericht}");
        }
        assert_eq!(bericht["protocolVersion"], PROTOCOL_VERSION);
        assert_eq!(
            bericht["buildProfile"],
            if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            }
        );
        assert!(
            bericht["executableBytes"].as_u64().is_some_and(|n| n > 0),
            "{bericht}"
        );
        // Kein Test setzt HADES_RUNTIME_MANIFEST. Ist es von aussen gesetzt,
        // gilt nur das Obige.
        if std::env::var_os("HADES_RUNTIME_MANIFEST").is_none() {
            assert_eq!(bericht["legacy"], true);
            for feld in [
                "runtimeBundle",
                "executableInBundle",
                "uiDirectoryInBundle",
                "runtimeManifest",
            ] {
                assert!(bericht[feld].is_null(), "{feld} ohne Paket: {bericht}");
            }
        }
    }
}
