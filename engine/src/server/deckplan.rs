//! Feste Quell-/Zielzeilen und einmalige Genehmigung.
//!
//! Jede Zeile trägt danach ihre Deckfassung — Rate, Loopgrenzen, Schläge, Tempo
//! und Ursprung, so wie sie auf dem Deck liegen wird. Eine Datei in fremder Rate
//! wird beim Übertragen in Geräterate gewandelt (`wandeln.rs`); erst damit ist der
//! Gruppenstart am Funkkopfhörer mit 44,1 kHz möglich.
//!
//! Sperren: Dateibelege und Projektpläne entstehen vor Steuerfolge, Audio-Lesegriff
//! und Deckbelegung; unter ihnen werden nur Schnappschüsse genommen und verglichen.
//! Sperrfolge immer Steuerfolge → Audio-Lesegriff → Deckbelegung.
mod wandeln;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Extension, Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::seq_transfer::{TransferMode, TransferRequest};
use super::{AppState, Deckinhalt};
use crate::commands::AudioBefehl;
use crate::deck::DeckId;
use crate::ressourcen::{Bedarf, Jobklasse};

/// Höchstens so viele Pläne hält eine Sitzung.
const PLAENE_MAX: usize = 64;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Source {
    pub id: String,
    pub revision: String,
    pub path: String,
    pub origin: String,
    pub bpm: f64,
    pub rate: u32,
    pub from_frame: u64,
    pub to_frame: u64,
    pub beats: u32,
}

/// Eine Projektzeile: ein gespeichertes Projekt mit erwarteter Revision, gerechnet
/// über den Transferkern — keine erfundene Datei.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct ProjectSource {
    /// Der gespeicherte Projektname.
    pub projekt: String,
    /// Die Revision, die `GET /seq-transfer?projekt=` gelesen hat.
    pub revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projekt_id: Option<String>,
    /// Sequenzer eines Decks; fehlt er, der globale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq_deck: Option<DeckId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muster_id: Option<String>,
    /// Gewählte Instrumentspuren; leer heißt alle.
    #[serde(default)]
    pub track_ids: Vec<String>,
    /// Der Bereich in Ticks, auf ganzen Schlägen.
    pub von_tick: i64,
    pub bis_tick: i64,
    pub origin: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modus: Option<TransferMode>,
}

impl ProjectSource {
    /// Der Transferauftrag dieser Zeile; Ersatz nur mit der gelesenen Generation.
    fn auftrag(
        &self,
        deck: DeckId,
        replace: bool,
        erwartet: u64,
    ) -> Result<TransferRequest, String> {
        serde_json::from_value(json!({
            "quelle": {"projekt": self.projekt, "projektId": self.projekt_id, "revision": self.revision,
                "seqDeck": self.seq_deck, "musterId": self.muster_id},
            "auswahl": {"trackIds": self.track_ids},
            "bereich": {"vonTick": self.von_tick, "bisTick": self.bis_tick},
            "modus": self.modus.unwrap_or(TransferMode::Momentaufnahme),
            "abgriff": "nach-spurkanal-vor-master",
            "ziel": {"deck": deck, "erwarteteGeneration": erwartet},
            "konfliktregel": if replace {"ersetzen-wenn-gestoppt"} else {"nur-wenn-leer"},
        }))
        .map_err(|e| format!("Projektzeile ist kein gültiger Transferauftrag: {e}"))
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RowInput {
    key: String,
    deck: DeckId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<Source>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    projekt: Option<ProjectSource>,
}

/// Was auf dem Deck liegen wird: Daran misst der Gruppenstart.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DeckFassung {
    pub rate: u32,
    pub from_frame: u64,
    pub to_frame: u64,
    pub beats: u32,
    pub bpm: f64,
    pub origin: String,
    /// `datei` (unverändert), `gewandelt` (in Geräterate) oder `projekt` (gerechnet).
    pub weg: &'static str,
}

/// Die Deckfassung einer Dateizeile bei der Geräterate `rate`.
fn dateifassung(s: &Source, rate: u32) -> DeckFassung {
    let gleich = s.rate == rate;
    DeckFassung {
        rate,
        from_frame: wandeln::frames_in(s.from_frame, s.rate, rate),
        to_frame: wandeln::frames_in(s.to_frame, s.rate, rate),
        beats: s.beats,
        bpm: s.bpm,
        origin: s.origin.clone(),
        weg: if gleich { "datei" } else { "gewandelt" },
    }
}

/// Dateirevision nach derselben Pfadfreigabe wie beim Laden; keine Projekt-CAS.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SourceSeal {
    pub path: String,
    pub bytes: u64,
    pub modified_ns: String,
}

pub(super) fn source_seal(state: &AppState, path: &str) -> Result<SourceSeal, String> {
    let path = super::ws::pfad_erlaubt(Path::new(path), state)?;
    seal_von(&path)
}

/// Derselbe Beleg gegen eine einmal gesammelte Wurzelliste.
fn source_seal_in(wurzeln: &[PathBuf], path: &str) -> Result<SourceSeal, String> {
    seal_von(&super::ws::pfad_erlaubt_in(Path::new(path), wurzeln)?)
}

fn seal_von(path: &Path) -> Result<SourceSeal, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("Quelle nicht lesbar: {e}"))?;
    if !meta.is_file() {
        return Err("Quelle ist keine Datei".into());
    }
    let modified = meta
        .modified()
        .map_err(|e| e.to_string())?
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?;
    Ok(SourceSeal {
        path: path.to_string_lossy().into_owned(),
        bytes: meta.len(),
        modified_ns: modified.as_nanos().to_string(),
    })
}

/// Keine fremde Revision leihen: vor Vorbereitung und unmittelbar vor Einsetzen prüfen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TargetSnapshot {
    pub generation: u64,
    pub stream: u64,
    pub transport: u64,
    pub path: Option<String>,
    pub occupied: bool,
    pub running: bool,
    pub instrument: bool,
    pub active: bool,
}

/// Der Aufrufer hält Steuerfolge, Audio-Lesegriff und Belegung in dieser Reihenfolge.
pub(super) fn snapshot(
    state: &AppState,
    audio: &crate::audio::AudioHandle,
    deck: DeckId,
) -> TargetSnapshot {
    let tele = &audio.telemetrie().decks[deck.index()];
    let (wish, transport) = state.deck_laeuft_ziel_mit_nummer(deck);
    let instrument = state.deck_inhalt(deck) == Deckinhalt::Sequenzer;
    TargetSnapshot {
        generation: state.deck_generation(deck),
        stream: audio.stream_generation(),
        transport,
        path: state.deck_pfad(deck),
        occupied: instrument
            || state.track_info(deck).is_some()
            || tele.hat_track.load(Ordering::Relaxed),
        running: super::state::laeuft_aus_transport(
            wish,
            transport,
            tele.transport_angewendet.load(Ordering::Acquire),
            tele.laeuft.load(Ordering::Relaxed),
        ),
        instrument,
        active: deck.index() < state.aktive_kanaele(),
    }
}

/// Die Freigabe einer Dateizeile unmittelbar vor dem Einsetzen: Das Ziel muss
/// dasselbe sein wie bei der Planung, aktiv und ohne Sequenzer; belegt oder
/// spielend nur mit ausdrücklichem Ersatz.
pub(super) fn freigabe_pruefen(
    current: &TargetSnapshot,
    expected: &TargetSnapshot,
    replace: bool,
) -> Result<(), &'static str> {
    if current != expected {
        return Err("Deckkonflikt: Ziel seit der Planung verändert; nichts ersetzt");
    }
    if !current.active || current.instrument {
        return Err("Deckkonflikt: Ziel ist nicht aktiv oder führt einen Sequenzer");
    }
    if (current.occupied || current.running) && !replace {
        return Err("Deckkonflikt: Ziel ist belegt; Ersetzen nicht genehmigt");
    }
    Ok(())
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    #[serde(flatten)]
    input: RowInput,
    target: TargetSnapshot,
    source_seal: Option<SourceSeal>,
    deck_fassung: Option<DeckFassung>,
    conflict: Option<String>,
    result: Option<Value>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Plan {
    plan_id: u32,
    phase: &'static str,
    rows: Vec<Row>,
    approvals: Option<Vec<Approval>>,
    /// Die Rate des Geräts bei der Planung; jede Deckfassung steht in ihr.
    geraeterate: u32,
    #[serde(skip)]
    abort: Arc<AtomicBool>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Approval {
    key: String,
    #[serde(default)]
    replace: bool,
}

#[derive(Default)]
struct Book {
    plans: Mutex<BTreeMap<u32, Plan>>,
    next: AtomicU32,
}

/// Token im Rumpf (Oberfläche) oder in der Abfrage (MCP über `PUT`).
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct TokenQuery {
    #[serde(default)]
    token: String,
    plan_id: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlanInput {
    #[serde(default)]
    token: String,
    rows: Vec<RowInput>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ExecuteInput {
    #[serde(default)]
    token: String,
    plan_id: u32,
    approvals: Vec<Approval>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PlanRef {
    #[serde(default)]
    token: String,
    plan_id: u32,
}

fn answer(status: StatusCode, value: Value) -> Response {
    (status, [(header::CACHE_CONTROL, "no-store")], Json(value)).into_response()
}
fn error(status: StatusCode, message: &str) -> Response {
    answer(status, json!({"message": message}))
}
fn token_gilt(state: &AppState, rumpf: &str, abfrage: &TokenQuery) -> bool {
    state.token_stimmt(rumpf) || state.token_stimmt(&abfrage.token)
}

pub(super) fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route(
            "/deckplan",
            post(plan).put(plan).get(read_plan).delete(free_plan),
        )
        .route("/deckplan/ausfuehren", post(execute).put(execute))
        .route("/deckplan/abbrechen", post(cancel_plan).put(cancel_plan))
        .route(
            "/deckplan/verwerfen",
            post(free_plan_body).put(free_plan_body),
        )
        .route(
            "/deckplan/start",
            post(start_group).put(start_group).get(read_group),
        )
        .layer(Extension(Arc::new(Book::default())))
}

fn validate_rows(rows: &[RowInput]) -> Result<(), &'static str> {
    if rows.is_empty() || rows.len() > crate::deck::MAX_KANAELE {
        return Err("Ein Plan braucht 1 bis 16 Zeilen");
    }
    let mut keys = BTreeSet::new();
    let mut decks = BTreeSet::new();
    for row in rows {
        if row.key.is_empty()
            || row.key.len() > 80
            || !keys.insert(&row.key)
            || !decks.insert(row.deck)
        {
            return Err("Zeilenkennung und Zieldeck müssen eindeutig sein");
        }
        match (&row.source, &row.projekt) {
            (Some(s), None) => {
                if s.id.is_empty()
                    || s.revision.is_empty()
                    || s.path.is_empty()
                    || s.origin.is_empty()
                    || s.id.len() > 256
                    || s.revision.len() > 256
                    || s.path.len() > 4096
                    || s.origin.len() > 256
                    || !s.bpm.is_finite()
                    || !(20.0..=400.0).contains(&s.bpm)
                    || s.rate == 0
                    || s.rate > 384_000
                    || s.from_frame >= s.to_frame
                    || s.to_frame > 9_007_199_254_740_991
                    || s.beats == 0
                {
                    return Err(
                        "Quelle braucht Referenz, Revision, Ursprung, Tempo und genaue Frame-/Beatgrenzen",
                    );
                }
            }
            (None, Some(p)) => {
                if p.projekt.is_empty()
                    || p.revision.is_empty()
                    || p.revision.len() > 256
                    || p.origin.is_empty()
                    || p.origin.len() > 256
                    || p.von_tick < 0
                    || p.bis_tick <= p.von_tick
                    || p.modus == Some(TransferMode::LiveVerbinden)
                {
                    return Err(
                        "Projektzeile braucht Projekt, Revision, Ursprung und einen Bereich; Live verbinden gehört nicht in einen Plan",
                    );
                }
            }
            _ => return Err("Eine Zeile nennt genau eine Quelle: source (Datei) oder projekt"),
        }
    }
    Ok(())
}

/// Ein laufender Plan bleibt immer. Gibt die freigegebene Nummer zurück.
fn platz_schaffen(
    plans: &mut BTreeMap<u32, Plan>,
    noch_auf_deck: impl Fn(&Plan) -> bool,
) -> Option<u32> {
    let erledigt = |p: &Plan| matches!(p.phase, "beendet" | "abgebrochen" | "gescheitert");
    let wahl = plans
        .values()
        .find(|p| p.phase == "geplant")
        .or_else(|| plans.values().find(|p| erledigt(p) && !noch_auf_deck(p)))
        .or_else(|| plans.values().find(|p| erledigt(p)))
        .map(|p| p.plan_id)?;
    plans.remove(&wahl);
    Some(wahl)
}

/// Liegt eine übertragene Zeile dieses Plans noch auf ihrem Deck?
fn traegt_noch(state: &AppState, plan: &Plan) -> bool {
    plan.rows.iter().any(|r| {
        let generation = r.result.as_ref().and_then(|v| {
            v["event"]["track"]["generation"]
                .as_u64()
                .or(v["generation"].as_u64())
        });
        generation.is_some() && state.track_info(r.input.deck).map(|t| t.generation) == generation
    })
}

/// Bedarf der Belegprüfung: Metadaten, ein Megabyte reicht.
fn belegbedarf() -> Bedarf {
    Bedarf {
        klasse: Jobklasse::ProjektIo,
        cpu_einheiten: 1,
        io_einheiten: 1,
        bytes_spitze: 1024 * 1024,
        bytes_ergebnis_max: 0,
        ergebnis: None,
        absicht: None,
    }
}

async fn plan(
    State(state): State<Arc<AppState>>,
    Extension(book): Extension<Arc<Book>>,
    Query(abfrage): Query<TokenQuery>,
    Json(input): Json<PlanInput>,
) -> Response {
    if !token_gilt(&state, &input.token, &abfrage) {
        return error(StatusCode::NOT_FOUND, "nicht gefunden");
    }
    if let Err(reason) = validate_rows(&input.rows) {
        return error(StatusCode::BAD_REQUEST, reason);
    }
    let Some(rate) = state.audio().as_ref().map(|a| a.abtastrate) else {
        return error(StatusCode::SERVICE_UNAVAILABLE, "Audio fehlt");
    };
    // Belege und Projektpläne vor den Sperren.
    let pfade: Vec<Option<String>> = input
        .rows
        .iter()
        .map(|r| r.source.as_ref().map(|s| s.path.clone()))
        .collect();
    let s = Arc::clone(&state);
    let belege = match state
        .ressourcen()
        .ausfuehren(belegbedarf(), move |_| {
            let wurzeln = super::ws::erlaubte_wurzeln(&s);
            Ok::<_, String>(
                pfade
                    .iter()
                    .map(|p| p.as_deref().map(|p| source_seal_in(&wurzeln, p)))
                    .collect::<Vec<_>>(),
            )
        })
        .await
    {
        Ok(belege) => belege,
        Err(e) => return error(StatusCode::SERVICE_UNAVAILABLE, &e.to_string()),
    };
    let mut projektplaene = Vec::with_capacity(input.rows.len());
    for row in &input.rows {
        projektplaene.push(match &row.projekt {
            Some(p) => Some(match p.auftrag(row.deck, false, 0) {
                Ok(auftrag) => super::seq_transfer::plane_fuer_deckplan(&state, &auftrag).await,
                Err(e) => Err(e),
            }),
            None => None,
        });
    }
    let rows: Vec<Row> = {
        let _sequence = state.audio_spiegel_sperre();
        let handle = state.audio();
        let Some(audio) = handle.as_ref() else {
            return error(StatusCode::SERVICE_UNAVAILABLE, "Audio fehlt");
        };
        input
            .rows
            .into_iter()
            .zip(belege)
            .zip(projektplaene)
            .map(|((input, beleg), projektplan)| {
                let target = {
                    let _occupation = state.deck_belegung(input.deck);
                    snapshot(&state, audio, input.deck)
                };
                let mut conflict = if !target.active {
                    Some("Deck ist nicht aktiv".to_string())
                } else if target.instrument {
                    Some(
                        "Deck führt einen Sequenzer; zuerst ausdrücklich auf Track umstellen"
                            .into(),
                    )
                } else if target.running {
                    Some("Deck spielt; Ersetzen ausdrücklich genehmigen".into())
                } else if target.occupied {
                    Some("Deck ist belegt; Ersetzen ausdrücklich genehmigen".into())
                } else {
                    None
                };
                let (source_seal, deck_fassung) = match (&input.source, beleg, projektplan) {
                    (Some(s), Some(Ok(seal)), _) => (Some(seal), Some(dateifassung(s, rate))),
                    (Some(_), Some(Err(reason)), _) => {
                        conflict = Some(reason);
                        (None, None)
                    }
                    (None, _, Some(Ok(p))) => {
                        let origin = input
                            .projekt
                            .as_ref()
                            .map_or(String::new(), |q| q.origin.clone());
                        (
                            None,
                            Some(DeckFassung {
                                rate: p.abtastrate,
                                from_frame: 0,
                                to_frame: p.frames,
                                beats: p.schlaege,
                                bpm: p.bpm,
                                origin,
                                weg: "projekt",
                            }),
                        )
                    }
                    (None, _, Some(Err(reason))) => {
                        conflict = Some(reason);
                        (None, None)
                    }
                    _ => (None, None),
                };
                Row {
                    input,
                    target,
                    source_seal,
                    deck_fassung,
                    conflict,
                    result: None,
                }
            })
            .collect()
    };
    let mut plans = book.plans.lock().unwrap_or_else(|p| p.into_inner());
    if plans.len() >= PLAENE_MAX && platz_schaffen(&mut plans, |p| traegt_noch(&state, p)).is_none()
    {
        return error(
            StatusCode::TOO_MANY_REQUESTS,
            "Planbuch voll: 64 Pläne laufen noch. Einen Plan abbrechen oder abwarten",
        );
    }
    let Ok(previous) = book
        .next
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
    else {
        return error(StatusCode::TOO_MANY_REQUESTS, "Plannummer erschöpft");
    };
    let plan = Plan {
        plan_id: previous + 1,
        phase: "geplant",
        rows,
        approvals: None,
        geraeterate: rate,
        abort: Arc::new(AtomicBool::new(false)),
    };
    let result = json!(plan);
    plans.insert(plan.plan_id, plan);
    answer(StatusCode::OK, result)
}

async fn read_plan(
    State(state): State<Arc<AppState>>,
    Extension(book): Extension<Arc<Book>>,
    Query(input): Query<TokenQuery>,
) -> Response {
    if !state.token_stimmt(&input.token) {
        return error(StatusCode::NOT_FOUND, "nicht gefunden");
    }
    let plans = book.plans.lock().unwrap_or_else(|p| p.into_inner());
    match input.plan_id.and_then(|id| plans.get(&id)) {
        Some(plan) => answer(StatusCode::OK, json!(plan)),
        None => error(StatusCode::NOT_FOUND, "Plan unbekannt"),
    }
}

/// Gibt einen Plan frei. Ein laufender Plan wird zuerst abgebrochen.
async fn free_plan(
    State(state): State<Arc<AppState>>,
    Extension(book): Extension<Arc<Book>>,
    Query(input): Query<TokenQuery>,
) -> Response {
    if !state.token_stimmt(&input.token) {
        return error(StatusCode::NOT_FOUND, "nicht gefunden");
    }
    freigeben(&book, input.plan_id)
}

/// Derselbe Freigabeweg für den MCP-Transport mit JSON-Rumpf.
async fn free_plan_body(
    State(state): State<Arc<AppState>>,
    Extension(book): Extension<Arc<Book>>,
    Query(abfrage): Query<TokenQuery>,
    Json(input): Json<PlanRef>,
) -> Response {
    if !token_gilt(&state, &input.token, &abfrage) {
        return error(StatusCode::NOT_FOUND, "nicht gefunden");
    }
    freigeben(&book, Some(input.plan_id))
}

fn freigeben(book: &Book, plan_id: Option<u32>) -> Response {
    let mut plans = book.plans.lock().unwrap_or_else(|p| p.into_inner());
    match plan_id.and_then(|id| plans.get(&id)) {
        None => error(StatusCode::NOT_FOUND, "Plan unbekannt"),
        Some(p) if p.phase == "laeuft" => error(
            StatusCode::CONFLICT,
            "Plan läuft noch; zuerst abbrechen und das Ende abwarten",
        ),
        Some(p) => {
            let id = p.plan_id;
            plans.remove(&id);
            answer(
                StatusCode::OK,
                json!({"planId": id, "phase": "freigegeben"}),
            )
        }
    }
}

/// Bricht einen laufenden Plan ab: Die laufende Zeile bekommt den Abbruch, keine
/// weitere beginnt. Was schon auf einem Deck liegt, bleibt dort.
async fn cancel_plan(
    State(state): State<Arc<AppState>>,
    Extension(book): Extension<Arc<Book>>,
    Query(abfrage): Query<TokenQuery>,
    Json(input): Json<PlanRef>,
) -> Response {
    if !token_gilt(&state, &input.token, &abfrage) {
        return error(StatusCode::NOT_FOUND, "nicht gefunden");
    }
    let plans = book.plans.lock().unwrap_or_else(|p| p.into_inner());
    match plans.get(&input.plan_id) {
        None => error(StatusCode::NOT_FOUND, "Plan unbekannt"),
        Some(p) if p.phase == "laeuft" => {
            p.abort.store(true, Ordering::Release);
            answer(
                StatusCode::OK,
                json!({"planId": p.plan_id, "phase": "abbruchAngefordert"}),
            )
        }
        Some(p) => answer(
            StatusCode::CONFLICT,
            json!({"planId": p.plan_id, "phase": p.phase, "message": "Plan läuft nicht"}),
        ),
    }
}

/// Setzt die Phase eines Plans, auch wenn sein Auftrag abstürzt.
struct Planende {
    book: Arc<Book>,
    plan_id: u32,
    phase: &'static str,
}
impl Drop for Planende {
    fn drop(&mut self) {
        if let Some(stored) = self
            .book
            .plans
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get_mut(&self.plan_id)
        {
            stored.phase = self.phase;
        }
    }
}

/// Bedarf einer Wandlung: Lese-, Ein- und Ausgabepuffer, der Offline-Kern.
fn wandelbedarf() -> Bedarf {
    Bedarf {
        klasse: Jobklasse::Export,
        cpu_einheiten: 1,
        io_einheiten: 1,
        bytes_spitze: 16 * 1024 * 1024,
        bytes_ergebnis_max: 0,
        ergebnis: None,
        absicht: None,
    }
}

/// Wandelt eine Dateizeile in Geräterate und überträgt die Wandlung.
async fn uebertrage_gewandelt(
    state: &Arc<AppState>,
    plan: &Plan,
    row: &Row,
    replace: bool,
) -> Value {
    let (Some(source), Some(seal)) = (&row.input.source, &row.source_seal) else {
        return json!({"phase":"konfliktOderFehler","message":"Quelle war bei Planung nicht lesbar"});
    };
    let ordner = crate::muster::beat_ordner().join("uebergaben");
    let ziel = ordner.join(format!(
        "plan-{}-{}-{}.wav",
        plan.plan_id,
        crate::schnitt::sicherer_name(&row.input.key),
        plan.geraeterate
    ));
    if super::deckplan::source_seal(state, &source.path).as_ref() != Ok(seal) {
        return json!({"phase":"konfliktOderFehler","message":"Quelle seit Planung verändert"});
    }
    let soll = wandeln::frames_in(
        std::fs::metadata(&seal.path).map_or(0, |m| m.len()) / 8,
        source.rate,
        plan.geraeterate,
    );
    // Platz vor dem Wandeln.
    if let Err(e) = std::fs::create_dir_all(&ordner)
        .map_err(|e| e.to_string())
        .and_then(|()| {
            crate::schnitt::pruefe_stream_platz(&ordner, soll * 8 + 64 * 1024 * 1024)
                .map_err(|e| e.to_string())
        })
    {
        return json!({"phase":"konfliktOderFehler","message":e});
    }
    let quelle = PathBuf::from(&seal.path);
    let ausgabe = ziel.clone();
    let abort = Arc::clone(&plan.abort);
    let erwartete_rate = source.rate;
    let geraeterate = plan.geraeterate;
    let gewandelt = state
        .ressourcen()
        .ausfuehren(wandelbedarf(), move |schein| {
            let mut abbruch = || abort.load(Ordering::Acquire) || schein.soll_abbrechen();
            let mut datei = std::fs::File::open(&quelle).map_err(|e| e.to_string())?;
            let kopf = wandeln::lies_kopf(&mut datei)?;
            if kopf.rate != erwartete_rate {
                return Err(format!(
                    "Datei hat {} Hz, die Zeile nennt {erwartete_rate} Hz",
                    kopf.rate
                ));
            }
            drop(datei);
            wandeln::wandle(&quelle, &ausgabe, geraeterate, &mut abbruch)
        })
        .await;
    let gewandelt = match gewandelt {
        Ok(g) => g,
        Err(e) => {
            // Eine halbe Wandlung räumt der Schreibweg selbst weg.
            return json!({"phase":"konfliktOderFehler","message":format!("Wandlung in Geräterate: {e}")});
        }
    };
    let entfernen = |ziel: &Path| {
        if let Err(e) = std::fs::remove_file(ziel) {
            tracing::warn!(pfad = %ziel.display(), fehler = %e, "Gewandelte Übergabe nicht entfernt");
        }
    };
    let ziel_text = ziel.to_string_lossy().into_owned();
    let seal_neu = match source_seal(state, &ziel_text) {
        Ok(s) => s,
        Err(e) => {
            entfernen(&ziel);
            return json!({"phase":"konfliktOderFehler","message":e});
        }
    };
    if plan.abort.load(Ordering::Acquire) {
        entfernen(&ziel);
        return json!({"phase":"abgebrochen","message":"Abgebrochen; Deck unverändert, Wandlung entfernt"});
    }
    let event = super::ws::transfer_single(
        state,
        plan.plan_id,
        row.input.deck,
        ziel_text.clone(),
        &row.target,
        Some(&seal_neu),
        replace,
    )
    .await;
    let uebertragen = matches!(event, super::protocol::Event::TrackLoaded { .. });
    if !uebertragen {
        // Kein Deck hat die Wandlung übernommen: Sie verschwindet.
        entfernen(&ziel);
    }
    json!({"phase": if uebertragen {"uebertragen"} else {"konfliktOderFehler"},"event":event,
        "gewandelt":{"pfad":crate::bibliothek::vereinheitliche(&ziel),"vonRate":gewandelt.rate_ein,
            "nachRate":geraeterate,"framesEin":gewandelt.frames_ein,"framesAus":gewandelt.frames_aus,
            "endpruefung":gewandelt.endpruefung}})
}

async fn execute(
    State(state): State<Arc<AppState>>,
    Extension(book): Extension<Arc<Book>>,
    Query(abfrage): Query<TokenQuery>,
    Json(mut input): Json<ExecuteInput>,
) -> Response {
    if !token_gilt(&state, &input.token, &abfrage) {
        return error(StatusCode::NOT_FOUND, "nicht gefunden");
    }
    input.approvals.sort_by(|a, b| a.key.cmp(&b.key));
    let plan = {
        let mut plans = book.plans.lock().unwrap_or_else(|p| p.into_inner());
        let Some(plan) = plans.get_mut(&input.plan_id) else {
            return error(StatusCode::NOT_FOUND, "Plan unbekannt");
        };
        let keys: BTreeSet<_> = input.approvals.iter().map(|a| &a.key).collect();
        if keys.len() != input.approvals.len()
            || keys
                .iter()
                .any(|key| !plan.rows.iter().any(|r| &r.input.key == *key))
        {
            return error(
                StatusCode::BAD_REQUEST,
                "Genehmigung enthält doppelte oder fremde Zeilen",
            );
        }
        if let Some(approved) = &plan.approvals {
            return if *approved == input.approvals {
                answer(StatusCode::OK, json!(plan))
            } else {
                error(
                    StatusCode::CONFLICT,
                    "Dieser Plan wurde bereits anders genehmigt",
                )
            };
        }
        plan.approvals = Some(input.approvals.clone());
        plan.phase = "laeuft";
        plan.clone()
    };
    // Der Auftrag lebt nach einem Drahtabriss weiter. Erneuter POST liest denselben Auftrag.
    let book_worker = Arc::clone(&book);
    tokio::spawn(async move {
        let mut ende = Planende {
            book: Arc::clone(&book_worker),
            plan_id: plan.plan_id,
            phase: "gescheitert",
        };
        for row in &plan.rows {
            let result = match input.approvals.iter().find(|a| a.key == row.input.key) {
                None => json!({"phase":"ausgelassen"}),
                Some(_) if plan.abort.load(Ordering::Acquire) => {
                    json!({"phase":"abgebrochen","message":"Plan abgebrochen; Deck unverändert"})
                }
                Some(approval) => match (&row.input.projekt, &row.input.source) {
                    (Some(projekt), _) => {
                        // Die eigentliche Prüfung ist der Zielschnappschuss der
                        // Planung (in `uebertrage_fuer_deckplan`); die Generation
                        // des Auftrags ist die des Tracks, den er ersetzen darf.
                        let erwartet = state
                            .track_info(row.input.deck)
                            .map_or(row.target.generation, |t| t.generation);
                        match projekt.auftrag(row.input.deck, approval.replace, erwartet) {
                            Err(e) => json!({"phase":"konfliktOderFehler","message":e}),
                            Ok(auftrag) => match super::seq_transfer::uebertrage_fuer_deckplan(
                                &state,
                                auftrag,
                                row.target.clone(),
                                Arc::clone(&plan.abort),
                            )
                            .await
                            {
                                Ok(v) => {
                                    json!({"phase":"uebertragen","operationId":v["operationId"],
                                    "generation":v["generation"],"pfad":v["pfad"],"frames":v["frames"],
                                    "abtastrate":v["abtastrate"],"event":{"track":v["deckquelle"]}})
                                }
                                Err(v) => {
                                    json!({"phase":"konfliktOderFehler","operationId":v["operationId"],
                                    "message":v["grund"],"transfer":v})
                                }
                            },
                        }
                    }
                    (None, Some(source)) if source.rate != plan.geraeterate => {
                        uebertrage_gewandelt(&state, &plan, row, approval.replace).await
                    }
                    (None, Some(_)) if row.source_seal.is_some() => {
                        let event = super::ws::transfer_single(
                            &state,
                            plan.plan_id,
                            row.input.deck,
                            row.input
                                .source
                                .as_ref()
                                .map(|s| s.path.clone())
                                .unwrap_or_default(),
                            &row.target,
                            row.source_seal.as_ref(),
                            approval.replace,
                        )
                        .await;
                        json!({"phase": if matches!(event, super::protocol::Event::TrackLoaded {..}) { "uebertragen" } else { "konfliktOderFehler" }, "event":event})
                    }
                    _ => {
                        json!({"phase":"konfliktOderFehler", "message":"Quelle war bei Planung nicht lesbar"})
                    }
                },
            };
            let mut plans = book_worker.plans.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(stored) = plans.get_mut(&plan.plan_id)
                && let Some(target) = stored
                    .rows
                    .iter_mut()
                    .find(|r| r.input.key == row.input.key)
            {
                target.result = Some(result);
            }
        }
        ende.phase = if plan.abort.load(Ordering::Acquire) {
            "abgebrochen"
        } else {
            "beendet"
        };
    });
    answer(
        StatusCode::ACCEPTED,
        json!({"planId":input.plan_id,"phase":"laeuft"}),
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StartInput {
    #[serde(default)]
    token: String,
    plan_id: u32,
    keys: Vec<String>,
}

/// Der gemeinsame Loop aller gewählten Zeilen — oder warum es keinen gibt.
///
/// Verglichen wird die Deckfassung, nicht die Quellangabe: Eine gewandelte
/// Stemdatei und ein in Geräterate gerechnetes Projekt beschreiben denselben Loop.
/// Wo Rundung je Quelle einen Frame Unterschied lässt, gilt die kürzeste Grenze für
/// alle — der Callback verlangt gleiche Looplängen.
fn gemeinsamer_loop(
    fassungen: &[&DeckFassung],
    geraeterate: u32,
) -> Result<(u64, u64), &'static str> {
    let first = fassungen.first().ok_or("Keine Zeile gewählt")?;
    if fassungen.iter().any(|f| {
        f.origin != first.origin
            || f.rate != first.rate
            || f.beats != first.beats
            || f.bpm != first.bpm
            || f.from_frame != first.from_frame
            || f.to_frame.abs_diff(first.to_frame) > 1
    }) {
        return Err("Gemeinsamer Start braucht gleichen Ursprung, Tempo und Frame-/Beatbereich");
    }
    if first.rate != geraeterate {
        return Err(
            "Gruppenstart braucht Dateien in Geräterate; nach einem Gerätewechsel neu übertragen",
        );
    }
    let to = fassungen
        .iter()
        .map(|f| f.to_frame)
        .min()
        .unwrap_or(first.to_frame);
    let from = first.from_frame;
    let duration = (to - from) as f64;
    let musical_frames = f64::from(first.rate) * 60.0 / first.bpm * f64::from(first.beats);
    if duration < 512.0 || (duration - musical_frames).abs() > 1.0 {
        return Err(
            "Framebereich passt nicht zur Beatlänge bei diesem Tempo oder ist kürzer als 512 Frames",
        );
    }
    Ok((from, to))
}

async fn start_group(
    State(state): State<Arc<AppState>>,
    Extension(book): Extension<Arc<Book>>,
    Query(abfrage): Query<TokenQuery>,
    Json(input): Json<StartInput>,
) -> Response {
    if !token_gilt(&state, &input.token, &abfrage) {
        return error(StatusCode::NOT_FOUND, "nicht gefunden");
    }
    let plan = book
        .plans
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(&input.plan_id)
        .cloned();
    let Some(plan) = plan else {
        return error(StatusCode::NOT_FOUND, "Plan unbekannt");
    };
    let keys: BTreeSet<_> = input.keys.iter().collect();
    if !matches!(plan.phase, "beendet" | "abgebrochen")
        || keys.len() < 2
        || keys.len() != input.keys.len()
    {
        return error(
            StatusCode::CONFLICT,
            "Zuerst mindestens zwei übertragene Zeilen eindeutig wählen",
        );
    }
    let rows: Vec<_> = plan
        .rows
        .iter()
        .filter(|r| keys.contains(&r.input.key))
        .collect();
    if rows.len() != keys.len()
        || rows
            .iter()
            .any(|r| r.result.as_ref().and_then(|v| v["phase"].as_str()) != Some("uebertragen"))
    {
        return error(
            StatusCode::CONFLICT,
            "Alle gewählten Zeilen brauchen eine Transferquittung",
        );
    }
    let fassungen: Vec<&DeckFassung> = rows
        .iter()
        .filter_map(|r| r.deck_fassung.as_ref())
        .collect();
    if fassungen.len() != rows.len() {
        return error(
            StatusCode::CONFLICT,
            "Eine gewählte Zeile hat keine Deckfassung",
        );
    }
    let _sequence = state.audio_spiegel_sperre();
    let handle = state.audio();
    let Some(audio) = handle.as_ref() else {
        return error(StatusCode::SERVICE_UNAVAILABLE, "Audio fehlt");
    };
    let (from, to) = match gemeinsamer_loop(&fassungen, audio.abtastrate) {
        Ok(grenzen) => grenzen,
        Err(e) => return error(StatusCode::CONFLICT, e),
    };
    let _occupations: Vec<_> = rows
        .iter()
        .map(|r| state.deck_belegung(r.input.deck))
        .collect();
    let mut mask = 0u16;
    let mut commands = Vec::new();
    for row in &rows {
        let d = row.input.deck;
        let Some(info) = state.track_info(d) else {
            return error(StatusCode::CONFLICT, "Track fehlt");
        };
        let expected = row.result.as_ref().and_then(|v| {
            v["event"]["track"]["generation"]
                .as_u64()
                .or(v["generation"].as_u64())
        });
        let current = snapshot(&state, audio, d);
        if state.keylock(d) || state.deck_pitch_ziel(d) != 1.0 {
            return error(
                StatusCode::CONFLICT,
                "Gruppenstart braucht Originaltempo und ausgeschaltetes Key-Lock auf allen Zielen",
            );
        }
        if expected != Some(info.generation)
            || current.generation != info.generation
            || current.running
            || !current.active
            || current.instrument
            || info.abtastrate != audio.abtastrate
            || info.frames < to
        {
            return error(
                StatusCode::CONFLICT,
                "Ziel seit Transfer verändert, spielt oder passt nicht zum Bereich",
            );
        }
        if let Some(stream) = state.deck_stream(d) {
            let needed = (to - from).min(u64::from(audio.abtastrate) / 10).max(1);
            if stream.vorrat(from, Some((from, to))) < needed {
                state.deck_transport(
                    d,
                    super::deck_stream::Transport::Schleife(Some((from, to))),
                    from,
                    false,
                );
                state.deck_transport(d, super::deck_stream::Transport::Ziel(from), from, false);
                return error(
                    StatusCode::CONFLICT,
                    "Loopanfang wird vorgeladen; noch kein Start eingereiht. Erneut starten, sobald der Vorrat bereit ist",
                );
            }
        }
        mask |= 1u16 << d.index();
        commands.push(AudioBefehl::DeckLoop(d, from, to));
    }
    static NEXT_START: AtomicU32 = AtomicU32::new(0);
    let Ok(previous) =
        NEXT_START.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
    else {
        return error(StatusCode::TOO_MANY_REQUESTS, "Startnummer erschöpft");
    };
    let request = previous + 1;
    commands.push(AudioBefehl::DeckGruppenstart(mask, request));
    if !audio.sende_alle(commands) {
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            "Ring voll; kein Start eingereiht",
        );
    }
    for row in &rows {
        let d = row.input.deck;
        state.deck_transport(
            d,
            super::deck_stream::Transport::Schleife(Some((from, to))),
            from,
            false,
        );
        state.deck_transport(d, super::deck_stream::Transport::Ziel(from), from, false);
    }
    answer(
        StatusCode::ACCEPTED,
        json!({"request":request,"mask":mask,"streamGeneration":audio.stream_generation(),
            "phase":"eingereiht","loopVonFrame":from,"loopBisFrame":to,"abtastrate":audio.abtastrate}),
    )
}

async fn read_group(
    State(state): State<Arc<AppState>>,
    Query(input): Query<TokenQuery>,
) -> Response {
    if !state.token_stimmt(&input.token) {
        return error(StatusCode::NOT_FOUND, "nicht gefunden");
    }
    let handle = state.audio();
    match handle.as_ref() {
        Some(audio) => answer(
            StatusCode::OK,
            json!({"streamGeneration":audio.stream_generation(), "receipt":audio.telemetrie().group_start.read()}),
        ),
        None => error(StatusCode::SERVICE_UNAVAILABLE, "Audio fehlt"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(i: usize) -> Source {
        Source {
            id: format!("quelle-{i}"),
            revision: "rev-1".into(),
            path: format!("probe-{i}.wav"),
            origin: "take-1".into(),
            bpm: 120.0,
            rate: 48000,
            from_frame: 0,
            to_frame: 24000,
            beats: 1,
        }
    }

    fn rows() -> Vec<RowInput> {
        ["b", "c", "d", "e"]
            .into_iter()
            .enumerate()
            .map(|(i, deck)| RowInput {
                key: format!("variante-{i}"),
                deck: DeckId::von_kurz(deck).unwrap(),
                source: Some(source(i)),
                projekt: None,
            })
            .collect()
    }

    fn projektzeile() -> ProjectSource {
        serde_json::from_value(json!({"projekt":"Set","revision":"abc","vonTick":0,
            "bisTick":4 * 4 * 960,"origin":"Takt 1"}))
        .unwrap()
    }

    fn leerer_plan(id: u32, phase: &'static str) -> Plan {
        Plan {
            plan_id: id,
            phase,
            rows: Vec::new(),
            approvals: None,
            geraeterate: 44_100,
            abort: Arc::new(AtomicBool::new(false)),
        }
    }

    #[test]
    fn doppelte_ziele_werden_nicht_still_neu_zugeordnet() {
        let mut input = rows();
        assert!(validate_rows(&input).is_ok());
        input[3].deck = input[2].deck;
        assert!(validate_rows(&input).is_err());
        // Ohne Doppelung wieder gültig.
        input[3].deck = DeckId::von_kurz("f").unwrap();
        assert!(validate_rows(&input).is_ok());
    }

    #[test]
    fn ohne_stabile_quelle_und_genaue_grenzen_keine_planung() {
        let mut input = rows();
        input[2].source.as_mut().unwrap().revision.clear();
        assert!(validate_rows(&input).is_err());
        input[2].source.as_mut().unwrap().revision = "rev-1".into();
        input[2].source.as_mut().unwrap().to_frame = 0;
        assert!(validate_rows(&input).is_err());
        input[2].source.as_mut().unwrap().to_frame = 24000;
        input[2].source.as_mut().unwrap().bpm = f64::NAN;
        assert!(validate_rows(&input).is_err());
    }

    /// Eine Zeile nennt genau eine Quelle; die Projektzeile wird ein gültiger
    /// Transferauftrag, der ohne Genehmigung nie ersetzt.
    #[test]
    fn projektzeile_wird_transferauftrag_ohne_stillen_ersatz() {
        let mut input = rows();
        input[1].source = None;
        input[1].projekt = Some(projektzeile());
        assert!(validate_rows(&input).is_ok());
        input[1].source = Some(source(1));
        assert!(
            validate_rows(&input).is_err(),
            "zwei Quellen in einer Zeile"
        );
        input[1].source = None;
        input[1].projekt = None;
        assert!(validate_rows(&input).is_err(), "keine Quelle");
        let mut p = projektzeile();
        p.modus = Some(TransferMode::LiveVerbinden);
        input[1].projekt = Some(p);
        assert!(
            validate_rows(&input).is_err(),
            "live gehört nicht in einen Plan"
        );

        let p = projektzeile();
        let c = DeckId::von_kurz("c").unwrap();
        let ohne = p.auftrag(c, false, 7).unwrap();
        assert_eq!(
            serde_json::to_value(&ohne).unwrap()["konfliktregel"],
            "nur-wenn-leer"
        );
        assert_eq!(
            serde_json::to_value(&ohne).unwrap()["modus"],
            "momentaufnahme"
        );
        let mit = p.auftrag(c, true, 7).unwrap();
        let v = serde_json::to_value(&mit).unwrap();
        assert_eq!(v["konfliktregel"], "ersetzen-wenn-gestoppt");
        assert_eq!(v["ziel"]["erwarteteGeneration"], 7);
        assert_eq!(v["quelle"]["projekt"], "Set");
        assert_eq!(super::super::seq_transfer::schlaege(&mit).unwrap(), 16);
    }

    /// Die Freigabeentscheidung selbst, mit Gutfall.
    #[test]
    fn zielwechsel_und_transportwechsel_entwerten_die_freigabe() {
        let frei = TargetSnapshot {
            generation: 3,
            stream: 7,
            transport: 2,
            path: None,
            occupied: false,
            running: false,
            instrument: false,
            active: true,
        };
        assert_eq!(freigabe_pruefen(&frei, &frei, false), Ok(()), "Gutfall");
        for (feld, changed) in [
            (
                "generation",
                TargetSnapshot {
                    generation: 4,
                    ..frei.clone()
                },
            ),
            (
                "stream",
                TargetSnapshot {
                    stream: 8,
                    ..frei.clone()
                },
            ),
            (
                "transport",
                TargetSnapshot {
                    transport: 3,
                    ..frei.clone()
                },
            ),
            (
                "path",
                TargetSnapshot {
                    path: Some("neu.wav".into()),
                    ..frei.clone()
                },
            ),
            (
                "occupied",
                TargetSnapshot {
                    occupied: true,
                    ..frei.clone()
                },
            ),
            (
                "running",
                TargetSnapshot {
                    running: true,
                    ..frei.clone()
                },
            ),
            (
                "instrument",
                TargetSnapshot {
                    instrument: true,
                    ..frei.clone()
                },
            ),
            (
                "active",
                TargetSnapshot {
                    active: false,
                    ..frei.clone()
                },
            ),
        ] {
            assert!(freigabe_pruefen(&changed, &frei, true).is_err(), "{feld}");
        }
        let belegt = TargetSnapshot {
            occupied: true,
            path: Some("alt.wav".into()),
            ..frei.clone()
        };
        assert!(
            freigabe_pruefen(&belegt, &belegt, false).is_err(),
            "belegt ohne Ersatz"
        );
        assert_eq!(
            freigabe_pruefen(&belegt, &belegt, true),
            Ok(()),
            "belegt mit Ersatz"
        );
        let sequenzer = TargetSnapshot {
            instrument: true,
            ..frei.clone()
        };
        assert!(
            freigabe_pruefen(&sequenzer, &sequenzer, true).is_err(),
            "Sequenzer nie"
        );
        let inaktiv = TargetSnapshot {
            active: false,
            ..frei.clone()
        };
        assert!(
            freigabe_pruefen(&inaktiv, &inaktiv, true).is_err(),
            "inaktiv nie"
        );
    }

    /// Eine Freigabe gegen ein verändertes Ziel sagt ab, ohne einen einzigen Befehl in
    /// den Ring zu legen.
    #[tokio::test]
    async fn veraendertes_ziel_sagt_ab_ohne_ringbefehl() {
        let (state, mut ring) = super::super::ws::tests::zustand_mit_ring(32);
        let ordner = crate::testordner::Testordner::neu("deckplan-freigabe");
        let datei = ordner.join("quelle.wav");
        std::fs::write(&datei, b"RIFF0000WAVE").unwrap();
        state.erlaube_wurzel(ordner.to_path_buf());
        let pfad = datei.to_string_lossy().into_owned();
        let seal = source_seal(&state, &pfad).unwrap();
        let geplant = {
            let griff = state.audio();
            snapshot(&state, griff.as_ref().unwrap(), DeckId::B)
        };
        state.neue_deck_generation(DeckId::B);
        let antwort = super::super::ws::transfer_single(
            &state,
            9,
            DeckId::B,
            pfad,
            &geplant,
            Some(&seal),
            true,
        )
        .await;
        assert!(
            matches!(antwort, super::super::protocol::Event::Error { .. }),
            "{antwort:?}"
        );
        assert!(
            super::super::ws::tests::naechster_audiobefehl(&mut ring).is_none(),
            "kein Befehl im Ring"
        );
    }

    /// Mit `HADES_VERTRAG_SCHREIBEN=1` wird die Datei neu geschrieben.
    #[test]
    fn deckplan_vertrag_ist_die_serialisierte_engineantwort() {
        let ziel = |deck: &str, occupied: bool| TargetSnapshot {
            generation: 1,
            stream: 1,
            transport: 0,
            path: occupied.then(|| format!("{deck}.wav")),
            occupied,
            running: false,
            instrument: false,
            active: true,
        };
        let mut eingabe = rows();
        eingabe[1].source = None;
        eingabe[1].projekt = Some(projektzeile());
        let rows: Vec<Row> = eingabe
            .into_iter()
            .map(|input| {
                let d = input.deck.kurz();
                let conflict = (d == "d")
                    .then(|| "Deck ist belegt; Ersetzen ausdrücklich genehmigen".to_string());
                let deck_fassung = Some(match &input.source {
                    Some(s) => dateifassung(s, 44_100),
                    None => DeckFassung {
                        rate: 44_100,
                        from_frame: 0,
                        to_frame: 352_800,
                        beats: 16,
                        bpm: 120.0,
                        origin: "Takt 1".into(),
                        weg: "projekt",
                    },
                });
                Row {
                    target: ziel(d, d == "d"),
                    source_seal: input.source.as_ref().map(|s| SourceSeal {
                        path: s.path.clone(),
                        bytes: 96_044,
                        modified_ns: "1".into(),
                    }),
                    deck_fassung,
                    conflict,
                    result: None,
                    input,
                }
            })
            .collect();
        let plan = Plan {
            plan_id: 17,
            phase: "geplant",
            rows,
            approvals: None,
            geraeterate: 44_100,
            abort: Arc::new(AtomicBool::new(false)),
        };
        let text = serde_json::to_string_pretty(&plan).unwrap() + "\n";
        let pfad = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../proben/vertraege/deckplan.json");
        if std::env::var("HADES_VERTRAG_SCHREIBEN").as_deref() == Ok("1") {
            std::fs::create_dir_all(pfad.parent().unwrap()).unwrap();
            std::fs::write(&pfad, &text).unwrap();
        }
        let datei = std::fs::read_to_string(&pfad)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        assert_eq!(datei, text, "proben/vertraege/deckplan.json ist veraltet");
    }

    /// Eine 48-kHz-Datei liegt am 44,1-kHz-Gerät gewandelt auf dem Deck; ihr Loop und
    /// der eines in Geräterate gerechneten Projekts sind derselbe, und der Gruppenstart
    /// nimmt beide an.
    #[test]
    fn stem_in_48k_und_projekt_in_geraeterate_starten_gemeinsam() {
        let mut stem = source(0);
        stem.origin = "Takt 1".into();
        stem.to_frame = 96_000; // zwei Sekunden: vier Schläge bei 120 BPM
        stem.beats = 4;
        let gewandelt = dateifassung(&stem, 44_100);
        assert_eq!(gewandelt.weg, "gewandelt");
        assert_eq!((gewandelt.from_frame, gewandelt.to_frame), (0, 88_200));
        let projekt = DeckFassung {
            rate: 44_100,
            from_frame: 0,
            to_frame: 88_200,
            beats: 4,
            bpm: 120.0,
            origin: "Takt 1".into(),
            weg: "projekt",
        };
        assert_eq!(
            gemeinsamer_loop(&[&gewandelt, &projekt], 44_100),
            Ok((0, 88_200))
        );
        // Ein Frame Rundungsunterschied: der kürzere Loop gilt für alle.
        let knapp = DeckFassung {
            to_frame: 88_201,
            ..projekt.clone()
        };
        assert_eq!(
            gemeinsamer_loop(&[&knapp, &gewandelt], 44_100),
            Ok((0, 88_200))
        );
        // Unverändert in 48 kHz am 44,1-kHz-Gerät: abgewiesen, mit Satz.
        let roh = dateifassung(&stem, 48_000);
        assert_eq!(roh.weg, "datei");
        assert!(gemeinsamer_loop(&[&roh, &roh], 44_100).is_err());
        // Fremder Ursprung, falsche Schlagzahl: kein geratener Start.
        let fremd = DeckFassung {
            origin: "anders".into(),
            ..projekt.clone()
        };
        assert!(gemeinsamer_loop(&[&projekt, &fremd], 44_100).is_err());
        let lang = DeckFassung {
            to_frame: 88_210,
            ..projekt.clone()
        };
        assert!(gemeinsamer_loop(&[&projekt, &lang], 44_100).is_err());
    }

    #[test]
    fn planbuch_gibt_alte_plaene_frei_aber_nie_einen_laufenden() {
        let mut plans = BTreeMap::new();
        for id in 1..=PLAENE_MAX as u32 {
            plans.insert(id, leerer_plan(id, "beendet"));
        }
        plans.insert(3, leerer_plan(3, "geplant"));
        plans.insert(1, leerer_plan(1, "laeuft"));
        // Zuerst der nie genehmigte Plan.
        assert_eq!(platz_schaffen(&mut plans, |_| false), Some(3));
        // Dann ein beendeter, dessen Decks nichts mehr von ihm tragen.
        assert_eq!(platz_schaffen(&mut plans, |p| p.plan_id != 5), Some(5));
        // Tragen alle noch etwas: der älteste beendete — nie der laufende.
        assert_eq!(platz_schaffen(&mut plans, |_| true), Some(2));
        assert!(plans.contains_key(&1));
        let mut nur_laufend = BTreeMap::from([(9, leerer_plan(9, "laeuft"))]);
        assert_eq!(platz_schaffen(&mut nur_laufend, |_| false), None);
    }

    /// Quellmarke und Gruppenstart gehören zum Transport eines Decks, nicht zum
    /// gesicherten Pult — ein geladenes Pult darf weder eine Herkunft behaupten noch
    /// Decks starten.
    #[test]
    fn quellmarke_und_gruppenstart_sind_keine_pultbefehle() {
        use super::super::ws::pulte::ist_pultbefehl;
        assert!(!ist_pultbefehl(&AudioBefehl::DeckQuellMarke(DeckId::B, 7)));
        assert!(!ist_pultbefehl(&AudioBefehl::DeckGruppenstart(0b110, 1)));
        // Kontrolle: Ein Mixerwert ist einer.
        assert!(ist_pultbefehl(&AudioBefehl::MasterGainDb(-3.0)));
    }

    /// Stirbt der Auftrag, steht der Plan nicht für immer auf „laeuft“.
    #[test]
    fn planende_setzt_die_phase_auch_bei_einer_panik() {
        let book = Arc::new(Book::default());
        book.plans
            .lock()
            .unwrap()
            .insert(4, leerer_plan(4, "laeuft"));
        let b = Arc::clone(&book);
        let ergebnis = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _ende = Planende {
                book: b,
                plan_id: 4,
                phase: "gescheitert",
            };
            panic!("Auftrag stirbt");
        }));
        assert!(ergebnis.is_err());
        assert_eq!(
            book.plans.lock().unwrap_or_else(|p| p.into_inner())[&4].phase,
            "gescheitert"
        );
    }

    /// Der echte Router muss die von UI und MCP gerufene Route bedienen.
    #[tokio::test]
    async fn plan_verwerfen_ueber_http_funktioniert_mit_ui_und_mcp_transport() {
        let (state, _ring) = super::super::ws::tests::zustand_mit_ring(32);
        let token = state.token.clone();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let adresse = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, routes().with_state(state))
                .await
                .unwrap();
        });
        let ruf = |methode: &str, pfad: String, body: Value| {
            let body = body.to_string();
            let anfrage = format!(
                "{methode} {pfad} HTTP/1.1\r\nHost: {adresse}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            tokio::task::spawn_blocking(move || {
                use std::io::{Read, Write};
                let mut draht = std::net::TcpStream::connect_timeout(
                    &adresse,
                    std::time::Duration::from_secs(3),
                )
                .unwrap();
                draht
                    .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                    .unwrap();
                draht
                    .set_write_timeout(Some(std::time::Duration::from_secs(5)))
                    .unwrap();
                draht.write_all(anfrage.as_bytes()).unwrap();
                let mut antwort = String::new();
                draht.read_to_string(&mut antwort).unwrap();
                let (kopf, body) = antwort.split_once("\r\n\r\n").unwrap();
                let status = kopf
                    .split_whitespace()
                    .nth(1)
                    .unwrap()
                    .parse::<u16>()
                    .unwrap();
                (status, serde_json::from_str::<Value>(body).unwrap())
            })
        };
        for methode in ["POST", "PUT"] {
            let (code, plan) = ruf(
                "POST",
                "/deckplan".into(),
                json!({"token":token,"rows":rows()}),
            )
            .await
            .unwrap();
            assert_eq!(code, 200, "{plan}");
            let id = plan["planId"].as_u64().unwrap();
            let (code, _) = ruf(
                methode,
                "/deckplan/verwerfen".into(),
                json!({"token":"falsch","planId":id}),
            )
            .await
            .unwrap();
            assert_eq!(code, 404, "falsches Token darf den Plan nicht entfernen");
            let (pfad, body) = if methode == "POST" {
                (
                    "/deckplan/verwerfen".to_string(),
                    json!({"token":token,"planId":id}),
                )
            } else {
                (
                    format!("/deckplan/verwerfen?token={token}"),
                    json!({"planId":id}),
                )
            };
            let (code, antwort) = ruf(methode, pfad.clone(), body.clone()).await.unwrap();
            assert_eq!(code, 200, "{antwort}");
            assert_eq!(antwort["phase"], "freigegeben");
            let (code, antwort) = ruf(methode, pfad, body).await.unwrap();
            assert_eq!(code, 404);
            assert_eq!(antwort["message"], "Plan unbekannt");
        }
        server.abort();
    }
}
