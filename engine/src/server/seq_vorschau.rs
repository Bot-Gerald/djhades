//! Reproduzierbare, isolierte A/B-Dateien; ausschließlich im Analyse-/Exportpfad.
//!
//! Die Route nimmt einen Besitzschein der Analyseaufträge (`analyse_auftraege.rs`) an, damit ein
//! MCP-Job sie abbrechen kann; ein Abbruch verwirft die Handlerzukunft, und eine Drop-Wache gibt
//! ihn an die Sampleauflösung weiter. Fehler tragen ihren Status (400/404/409/422/503/507), ein
//! zweiter gleicher Auftrag bekommt das veröffentlichte Manifest, und die Zahl der Paare ist
//! begrenzt. Die Paare liegen in einem eigenen Ordner `daten/vorschau` ([`vorschau_ordner`]) und
//! nicht unter `beats/`: Jeder Beat-Render liest seinen Ordner samt Unterordnern in die Bibliothek
//! ein, und jede A/B-Seite erschiene dort als Titel.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::get};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::super::{arrangement_audio::ArrangementAbsicht, state::AppState};
use crate::decode::GeteilterTrack;
use crate::projekt::planung::{MusicalRange, PatternPreviewPlan, compile_pattern_preview};
use crate::projekt::{MusicalTime, ObjectId, Project, TrackContent, noten::Notenziel};
use crate::ressourcen::{Bedarf, Jobklasse};

const RATE: u32 = 48_000;
const MAX_SECONDS: u64 = 30;
/// So viele veröffentlichte Paare (`vorschau-<kennung>`) darf `daten/vorschau` höchstens
/// halten. Ein Paar ist bis 30 s Stereo-Float je Seite, rund 23 MB.
pub(super) const MAX_PAIRS: usize = 128;
/// Eine Stage eines fremden Prozesses, die älter ist, stammt aus einem Absturz.
const STALE_STAGE: std::time::Duration = std::time::Duration::from_secs(3600);
static NEXT_STAGE: AtomicU64 = AtomicU64::new(0);
static NEXT_INTENT: AtomicU64 = AtomicU64::new(1);
// Ausschliesslich der kurze Veroeffentlichungsschritt im Export-Worker; kein Audio-/Pultschloss.
static PUBLICATION: std::sync::Mutex<()> = std::sync::Mutex::new(());
type PreviewGates =
    std::sync::Mutex<std::collections::HashMap<PathBuf, std::sync::Weak<tokio::sync::Mutex<()>>>>;
static ACTIVE: std::sync::OnceLock<PreviewGates> = std::sync::OnceLock::new();

fn preview_gate(dir: &Path) -> Arc<tokio::sync::Mutex<()>> {
    let mut gates = ACTIVE
        .get_or_init(PreviewGates::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    gates.retain(|_, gate| gate.strong_count() > 0);
    if let Some(gate) = gates.get(dir).and_then(std::sync::Weak::upgrade) {
        return gate;
    }
    let gate = Arc::new(tokio::sync::Mutex::new(()));
    gates.insert(dir.to_path_buf(), Arc::downgrade(&gate));
    gate
}

/// Ein Fehler der Vorschauroute samt Status: Validierung und Inhalt 422, eine Kennung an einen
/// anderen Auftrag gebunden 409, fehlendes Paar 404, Haushalt 503, Quote 507.
#[derive(Debug)]
struct Refusal(StatusCode, String);

impl From<String> for Refusal {
    fn from(text: String) -> Self {
        Self(StatusCode::UNPROCESSABLE_ENTITY, text)
    }
}

impl From<&str> for Refusal {
    fn from(text: &str) -> Self {
        Self(StatusCode::UNPROCESSABLE_ENTITY, text.into())
    }
}

/// Setzt beim Verwerfen der Handlerzukunft den Abbruch der Sampleauflösung: Der Besitzschein
/// verwirft die Zukunft; Dekodierarbeit im Haushalt sieht danach `abbruch()`.
struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Source {
    projekt: String,
    revision: String,
    muster: ObjectId,
    #[serde(default)]
    spuren: Vec<ObjectId>,
    #[serde(default)]
    noten: Vec<ObjectId>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Preview {
    kennung: String,
    a: Source,
    b: Source,
    start: MusicalTime,
    end: MusicalTime,
    #[serde(default = "yes")]
    pegelabgleich: bool,
    #[serde(default)]
    ausklang_ms: u32,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize)]
struct Access {
    #[serde(default)]
    token: String,
    #[serde(default)]
    kennung: String,
}

pub(super) fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/exporte/vorschau", get(read).put(create))
        .route("/vorschau.html", get(page))
}

async fn page(State(state): State<Arc<AppState>>) -> Response {
    let mut response = super::super::liefere_html("vorschau.html", &state).await;
    if let Some(policy) = response
        .headers()
        .get(header::CONTENT_SECURITY_POLICY)
        .and_then(|v| v.to_str().ok())
    {
        let policy = format!("{policy}; media-src 'self'");
        if let Ok(value) = policy.parse() {
            response
                .headers_mut()
                .insert(header::CONTENT_SECURITY_POLICY, value);
        }
    }
    response
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Wo die A/B-Paare liegen: `daten/vorschau`, ein Geschwister des Beat-Ordners.
///
/// Der eigene Ordner ist keine Bibliothekswurzel; `/exporte/datei` führt ihn als vierte
/// Exportwurzel, damit die Seite die Dateien abspielt.
pub(super) fn vorschau_ordner() -> PathBuf {
    crate::orte::daten().join("vorschau")
}

fn directory(id: &str) -> Result<PathBuf, String> {
    if !valid_id(id) {
        return Err("Kennung braucht 1 bis 64 ASCII-Buchstaben, Ziffern, - oder _".into());
    }
    let root = vorschau_ordner();
    let root = if root.is_absolute() {
        root
    } else {
        std::env::current_dir()
            .map_err(|e| e.to_string())?
            .join(root)
    };
    Ok(root.join(format!("vorschau-{id}")))
}

fn count_pairs(parent: &Path) -> usize {
    std::fs::read_dir(parent).map_or(0, |entries| {
        entries
            .flatten()
            .filter(|e| {
                e.file_type().is_ok_and(|t| t.is_dir())
                    && e.file_name().to_string_lossy().starts_with("vorschau-")
            })
            .count()
    })
}

/// Räumt Stages eines fremden, abgestürzten Prozesses ab: nur `.vorschau-*`-Ordner, die
/// mindestens `max_age` alt sind (in Betrieb [`STALE_STAGE`]) und nicht die eigene Prozessnummer
/// tragen, und darin nur die drei bekannten Dateien — dieselbe Zurückhaltung wie [`Stage`]s Drop.
fn sweep_stale_stages(parent: &Path, max_age: std::time::Duration) {
    let own = format!("-{}-", std::process::id());
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let stale = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age >= max_age);
        if name.starts_with(".vorschau-")
            && !name.contains(&own)
            && stale
            && entry.file_type().is_ok_and(|t| t.is_dir())
        {
            drop(Stage(entry.path()));
        }
    }
}

fn response(result: Result<Value, Refusal>) -> Response {
    match result {
        Ok(v) => ([(header::CACHE_CONTROL, "no-store")], Json(v)).into_response(),
        Err(Refusal(status, text)) => {
            (status, [(header::CACHE_CONTROL, "no-store")], text).into_response()
        }
    }
}

/// Eine ungültige Kennung ist ein Fehler der Anfrage, kein Konflikt.
fn checked_directory(id: &str) -> Result<PathBuf, Refusal> {
    directory(id).map_err(|e| Refusal(StatusCode::BAD_REQUEST, e))
}

/// Was der Haushalt zurückgibt: Ein Fehler der Arbeit selbst ist einer des Auftrags (422);
/// Abweisung, Abbruch oder Überholung sind keiner (503).
fn household(error: crate::ressourcen::broker::Brokerfehler) -> Refusal {
    match error {
        crate::ressourcen::broker::Brokerfehler::Arbeit(text) => {
            Refusal(StatusCode::UNPROCESSABLE_ENTITY, text.to_string())
        }
        other => Refusal(StatusCode::SERVICE_UNAVAILABLE, other.to_string()),
    }
}

async fn read(State(state): State<Arc<AppState>>, Query(a): Query<Access>) -> Response {
    if !state.token_stimmt(&a.token) {
        return (StatusCode::NOT_FOUND, "nicht gefunden").into_response();
    }
    let result = match checked_directory(&a.kennung) {
        Err(e) => Err(e),
        Ok(dir) => state
            .ressourcen()
            .ausfuehren(io_need(), move |_| {
                if !dir.join("manifest.json").is_file() {
                    return Ok(Err(Refusal(
                        StatusCode::NOT_FOUND,
                        "Diese Vorschau gibt es nicht (oder nicht mehr)".into(),
                    )));
                }
                Ok::<_, String>(read_manifest(&dir).map_err(|e| Refusal(StatusCode::CONFLICT, e)))
            })
            .await
            .map_err(household)
            .and_then(|r| r),
    };
    response(result)
}

fn io_need() -> Bedarf {
    Bedarf {
        klasse: Jobklasse::ProjektIo,
        cpu_einheiten: 1,
        io_einheiten: 1,
        bytes_spitze: 192 * 1024 * 1024,
        bytes_ergebnis_max: 0,
        ergebnis: None,
        absicht: None,
    }
}

fn read_manifest(dir: &Path) -> Result<Value, String> {
    if std::fs::metadata(dir.join("manifest.json"))
        .map_err(|e| e.to_string())?
        .len()
        > 2 * 1024 * 1024
    {
        return Err("Vorschaumanifest ist zu groß".into());
    }
    let bytes = std::fs::read(dir.join("manifest.json"))
        .map_err(|e| format!("Vorschau nicht lesbar: {e}"))?;
    if bytes.len() > 2 * 1024 * 1024 {
        return Err("Vorschaumanifest ist zu groß".into());
    }
    let value: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    // Nach einem Neustart werden Dateiverlust und Beschädigung sichtbar, kein falsches fertig.
    for side in ["a", "b"] {
        let path = dir.join(format!("{side}.wav"));
        if std::fs::metadata(&path).map_err(|e| e.to_string())?.len()
            > (MAX_SECONDS + 2) * u64::from(RATE) * 8 + 44
        {
            return Err("Vorschaudatei überschreitet die festgelegte Länge".into());
        }
        let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
        if value[side]["dateiRevision"].as_str()
            != Some(&crate::projekt::ablage::revision_bytes(&bytes))
        {
            return Err(format!("Vorschaudatei {side} hat sich geändert"));
        }
    }
    Ok(value)
}

struct Prepared {
    project: Project,
    plan: PatternPreviewPlan,
}

struct SamplePack {
    pcm: Vec<(ObjectId, GeteilterTrack)>,
    sources: Vec<crate::ressourcen::renderherkunft::Renderquelle>,
}

fn prepare(source: &Source, start: MusicalTime, end: MusicalTime) -> Result<Prepared, String> {
    if !super::super::projekte::name_erlaubt(&source.projekt) || source.revision.is_empty() {
        return Err("Vorschau braucht Projektname und Dateirevision für beide Seiten".into());
    }
    let project = super::super::projekte::lies_masterprojekt_mit_revision_in(
        &super::super::projekte::ordner(),
        &source.projekt,
        &source.revision,
    )?;
    select(project, source, start, end)
}

fn select(
    mut project: Project,
    source: &Source,
    start: MusicalTime,
    end: MusicalTime,
) -> Result<Prepared, String> {
    if source.spuren.len() > crate::audio::MAX_STIMMEN || source.noten.len() > 4096 {
        return Err("Vorschauauswahl überschreitet Stimmenzahl oder 4096 einzelne Noten".into());
    }
    let pattern = project
        .patterns
        .iter_mut()
        .find(|p| p.id == source.muster)
        .ok_or("Muster fehlt")?;
    for id in &source.spuren {
        if !pattern.notes.iter().any(|n| &n.track_id == id) {
            return Err(format!("Spur {} hat in diesem Muster keine Note", id.0));
        }
    }
    for id in &source.noten {
        if !pattern.notes.iter().any(|n| {
            &n.id == id && (source.spuren.is_empty() || source.spuren.contains(&n.track_id))
        }) {
            return Err(format!(
                "Note {} gehört nicht zur gewählten Notengruppe",
                id.0
            ));
        }
    }
    pattern.notes.retain(|n| {
        (source.spuren.is_empty() || source.spuren.contains(&n.track_id))
            && (source.noten.is_empty() || source.noten.contains(&n.id))
    });
    if pattern.notes.is_empty() {
        return Err("Die gewählte Notengruppe ist leer".into());
    }
    let range = MusicalRange::new(start, end).map_err(|e| e.to_string())?;
    let plan = compile_pattern_preview(
        &project,
        &Notenziel {
            muster: source.muster.clone(),
            instanz: None,
        },
        Some(range),
        RATE,
    )
    .map_err(|e| e.to_string())?;
    if plan.frames > MAX_SECONDS * u64::from(RATE) {
        return Err("Eine Vorschau umfasst höchstens 30 Sekunden".into());
    }
    // Der vorhandene Renderer begrenzt Bereich und Vorgeschichte auf 64 MiB.
    if plan
        .frames
        .saturating_add(plan.vorlauf_frames)
        .saturating_mul(8)
        > crate::audio::DATEIVORSCHAU_MAX_BYTES as u64
    {
        return Err(
            "Vorschau samt Vorgeschichte überschreitet 64 MiB; früheren Bereich wählen".into(),
        );
    }
    Ok(Prepared { project, plan })
}

async fn samples(
    state: &Arc<AppState>,
    prepared: &Prepared,
    intent_id: u64,
    side: &str,
    cancelled: &Arc<AtomicBool>,
) -> Result<SamplePack, String> {
    let flag = Arc::clone(cancelled);
    let intent = ArrangementAbsicht {
        klasse: Jobklasse::Export,
        bereich: format!("ab-vorschau-{intent_id}-{side}"),
        generation: intent_id,
        rate: RATE,
        quell_bereich: None,
        abbruch: Arc::new(move || flag.load(Ordering::Acquire)),
    };
    let mut result = Vec::new();
    let mut sources = Vec::new();
    for (index, track) in prepared.plan.tracks.iter().enumerate() {
        if matches!(&track.content, TrackContent::Instrument { instrument } if instrument.sample_source_id.is_some())
        {
            let (pcm, source) = super::super::mustervorhoeren::sample_mit_herkunft(
                state,
                &prepared.project,
                track,
                &intent,
                index,
            )
            .await?;
            result.push((track.id.clone(), pcm));
            sources.push(source);
        }
    }
    Ok(SamplePack {
        pcm: result,
        sources,
    })
}

async fn create(
    State(state): State<Arc<AppState>>,
    Query(access): Query<Access>,
    Json(request): Json<Preview>,
) -> Response {
    if !state.token_stimmt(&access.token) {
        return (StatusCode::NOT_FOUND, "nicht gefunden").into_response();
    }
    response(create_inner(&state, request).await)
}

/// Was die Vorbereitung gefunden hat: ein schon veröffentlichtes Paar desselben Auftrags oder
/// zwei vorbereitete Seiten.
enum Ready {
    Published(Value),
    Sides(Box<(Prepared, Prepared)>),
}

async fn create_inner(state: &Arc<AppState>, request: Preview) -> Result<Value, Refusal> {
    let dir = checked_directory(&request.kennung)?;
    if request.ausklang_ms > 2000 {
        return Err("Ausklang braucht 0 bis 2000 ms".into());
    }
    // Gleiche Kennung wartet asynchron auf den ersten Auftrag und liest danach dessen Paar.
    // So rechnen Wiederholungen nicht doppelt; andere Kennungen bleiben unabhaengig.
    let _owner = preview_gate(&dir).lock_owned().await;
    let check_dir = dir.clone();
    let load = request.clone();
    let prepared = state
        .ressourcen()
        .ausfuehren(io_need(), move |_| -> Result<_, String> {
            Ok((|| -> Result<Ready, Refusal> {
                if check_dir.exists() {
                    let manifest = read_manifest(&check_dir)
                        .map_err(|e| Refusal(StatusCode::CONFLICT, e))?;
                    if manifest["auftrag"]
                        != serde_json::to_value(&load).map_err(|e| e.to_string())?
                    {
                        return Err(Refusal(
                            StatusCode::CONFLICT,
                            "Kennung ist bereits an einen anderen Vorschauauftrag gebunden".into(),
                        ));
                    }
                    return Ok(Ready::Published(manifest));
                }
                if let Some(parent) = check_dir.parent() {
                    sweep_stale_stages(parent, STALE_STAGE);
                    if count_pairs(parent) >= MAX_PAIRS {
                        return Err(Refusal(
                            StatusCode::INSUFFICIENT_STORAGE,
                            format!(
                                "Höchstens {MAX_PAIRS} Vorschaupaare im Ordner daten/vorschau; ältere Ordner vorschau-<kennung> von Hand entfernen, die Engine löscht sie nicht"
                            ),
                        ));
                    }
                }
                let a = prepare(&load.a, load.start, load.end)?;
                let b = prepare(&load.b, load.start, load.end)?;
                if a.plan.frames != b.plan.frames
                    || (a.plan.tempo_bpm - b.plan.tempo_bpm).abs() > 1e-9
                {
                    return Err(
                        "A/B braucht denselben Bereich und dasselbe Tempo; keine automatische Dehnung"
                            .into(),
                    );
                }
                Ok(Ready::Sides(Box::new((a, b))))
            })())
        })
        .await
        .map_err(household)??;
    let (a, b) = match prepared {
        Ready::Sides(sides) => *sides,
        Ready::Published(manifest) => return Ok(manifest),
    };
    let cancelled = Arc::new(AtomicBool::new(false));
    let _cancel_on_drop = CancelOnDrop(Arc::clone(&cancelled));
    let intent_id = NEXT_INTENT.fetch_add(1, Ordering::Relaxed);
    let SamplePack {
        pcm: a_samples,
        sources: a_sources,
    } = samples(state, &a, intent_id, "a", &cancelled).await?;
    let SamplePack {
        pcm: b_samples,
        sources: b_sources,
    } = samples(state, &b, intent_id, "b", &cancelled).await?;
    let frames = a.plan.frames + u64::from(request.ausklang_ms) * u64::from(RATE) / 1000;
    // A bleibt während B erhalten. Beide PCM-Ausgaben und die Messreserven gehören zur Anmeldung.
    let work = crate::audio::mustervorhoeren::arbeitsbytes(&a.plan)?
        .max(crate::audio::mustervorhoeren::arbeitsbytes(&b.plan)?)
        .checked_add(crate::audio::DATEIVORSCHAU_MAX_BYTES as u64 + frames * 16 + 2 * 1024 * 1024)
        .ok_or("Vorschauarbeit ist zu groß")?;
    let all_samples: Vec<_> = a_samples.iter().chain(&b_samples).cloned().collect();
    let work = super::super::sampler_worker::arbeitsbytes(&all_samples, RATE, work)?;
    let a_plan = a.plan;
    let b_plan = b.plan;
    drop(a.project);
    drop(b.project);
    state
        .ressourcen()
        .ausfuehren(
            Bedarf {
                klasse: Jobklasse::Export,
                cpu_einheiten: 1,
                io_einheiten: 1,
                bytes_spitze: work,
                bytes_ergebnis_max: 0,
                ergebnis: None,
                absicht: None,
            },
            move |permit| -> Result<Result<Value, Refusal>, String> {
                let mut cancel = || permit.soll_abbrechen();
                let mut pcm_a = render(a_plan, &a_samples, frames as usize, &mut cancel)?;
                let mut pcm_b = render(b_plan, &b_samples, frames as usize, &mut cancel)?;
                let raw_a = measure(&pcm_a, &mut cancel)?;
                let raw_b = measure(&pcm_b, &mut cancel)?;
                let gains = match_levels(&mut pcm_a, &mut pcm_b, request.pegelabgleich)?;
                let measured_a = measure(&pcm_a, &mut cancel)?;
                let measured_b = measure(&pcm_b, &mut cancel)?;
                Ok(publish(
                    &dir,
                    &request,
                    [&pcm_a, &pcm_b],
                    Comparison {
                        raw: [raw_a, raw_b],
                        measured: [measured_a, measured_b],
                        gains,
                        sources: [a_sources, b_sources],
                    },
                    &mut cancel,
                ))
            },
        )
        .await
        .map_err(household)?
}

fn render(
    plan: PatternPreviewPlan,
    samples: &[(ObjectId, GeteilterTrack)],
    frames: usize,
    cancel: &mut impl FnMut() -> bool,
) -> Result<Vec<f32>, String> {
    let stereo = super::super::sampler_worker::vorbereiten(samples, RATE, cancel)?;
    let mut pcm = crate::audio::mustervorhoeren::rendere_roh(plan, &stereo, cancel)?;
    pcm.resize(frames * 2, 0.0);
    if pcm.iter().any(|x| !x.is_finite()) {
        return Err("Vorschau enthält nicht endliche Samples".into());
    }
    Ok(pcm)
}

fn rms(pcm: &[f32]) -> f64 {
    (pcm.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / pcm.len().max(1) as f64).sqrt()
}
fn peak(pcm: &[f32]) -> f64 {
    pcm.iter().map(|x| f64::from(x.abs())).fold(0.0, f64::max)
}
fn db(x: f64) -> Option<f64> {
    (x > 0.0).then(|| 20.0 * x.log10())
}

/// Gemeinsamer RMS-Zielwert, nur Absenken; mindestens 1 dB Sample-Headroom.
/// Stille wird ausdrücklich nicht als erfolgreicher Pegelabgleich ausgegeben.
fn match_levels(a: &mut [f32], b: &mut [f32], enabled: bool) -> Result<[f64; 2], String> {
    if !enabled {
        return Ok([1.0, 1.0]);
    }
    let values = [rms(a), rms(b)];
    if values.iter().any(|x| *x < 1e-12) {
        return Err("Pegelabgleich bei Stille nicht messbar; pegelabgleich=false erlaubt den dokumentierten Rohvergleich".into());
    }
    let target = values[0].min(values[1]);
    let mut gains = [target / values[0], target / values[1]];
    let resulting_peak = (peak(a) * gains[0]).max(peak(b) * gains[1]);
    let ceiling = 10.0_f64.powf(-1.0 / 20.0);
    let protection = (ceiling / resulting_peak.max(1e-12)).min(1.0);
    for gain in &mut gains {
        *gain *= protection;
    }
    for (pcm, gain) in [(a, gains[0]), (b, gains[1])] {
        for x in pcm {
            *x = (f64::from(*x) * gain) as f32;
        }
    }
    Ok(gains)
}

/// 20-ms-Hüllkurve, Einsatz als erster Frame über -60 dBFS, Spektrum je Zeitfenster.
/// Spektrumsbytes nutzen die vorhandene STFT (Mitte L/R, -96..0 dB); keine neue FFT.
fn measure(pcm: &[f32], cancel: &mut impl FnMut() -> bool) -> Result<Value, String> {
    let envelope: Vec<_> = pcm.chunks((RATE as usize / 50) * 2).enumerate().map(|(i, chunk)| {
        json!({"vonFrame":i * RATE as usize / 50,"rmsDbfs":db(rms(chunk)),"spitzeDbfs":db(peak(chunk))})
    }).collect();
    let onset = pcm
        .as_chunks::<2>()
        .0
        .iter()
        .position(|f| f.iter().any(|x| x.abs() >= 0.001));
    let spectrum = crate::analyze::spektrum::spektrogramm_mit_abbruch(
        pcm,
        2,
        RATE,
        crate::analyze::spektrum::Bildwunsch {
            von_frame: 0,
            bis_frame: pcm.len() / 2,
            spalten: 64,
            zeilen: 32,
            hz_min: 20,
            hz_max: RATE / 2,
        },
        cancel,
    )
    .map_err(|e| format!("Spektrum: {e:?}"))?;
    Ok(
        json!({"rmsDbfs":db(rms(pcm)),"spitzeDbfs":db(peak(pcm)),"einsatzFrame":onset,
        "einsatzSchwelleDbfs":-60,"huellkurve":envelope,
        "spektrum":{"spalten":64,"zeilen":32,"hzMin":20,"hzMax":RATE/2,"dbMin":-96,"dbMax":0,"mitteLR":true,"bytes":spectrum}}),
    )
}

struct Stage(PathBuf);
impl Drop for Stage {
    fn drop(&mut self) {
        // Ausschließlich das selbst exklusiv angelegte Verzeichnis und seine drei bekannten Dateien.
        for name in ["a.wav", "b.wav", "manifest.json"] {
            let path = self.0.join(name);
            if path.is_file()
                && let Err(e) = std::fs::remove_file(&path)
            {
                tracing::warn!(pfad=%path.display(), grund=%e, "Vorschautempdatei nicht bereinigt");
            }
        }
        if self.0.exists()
            && let Err(e) = std::fs::remove_dir(&self.0)
        {
            tracing::warn!(pfad=%self.0.display(), grund=%e, "Vorschautempordner nicht bereinigt");
        }
    }
}

struct Comparison {
    raw: [Value; 2],
    measured: [Value; 2],
    gains: [f64; 2],
    sources: [Vec<crate::ressourcen::renderherkunft::Renderquelle>; 2],
}

fn publish(
    dir: &Path,
    request: &Preview,
    pcm: [&[f32]; 2],
    comparison: Comparison,
    cancel: &mut impl FnMut() -> bool,
) -> Result<Value, Refusal> {
    let Comparison {
        raw,
        measured,
        gains,
        sources,
    } = comparison;
    let parent = dir.parent().ok_or("Vorschauordner fehlt")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let stage_path = parent.join(format!(
        ".vorschau-{}-{}-{}",
        request.kennung,
        std::process::id(),
        NEXT_STAGE.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&stage_path).map_err(|e| e.to_string())?;
    let stage = Stage(stage_path);
    let mut manifest = json!({"fassung":1,"kennung":request.kennung,"auftrag":request,
        "ansicht":format!("/vorschau.html?kennung={}",request.kennung),
        "abtastrate":RATE,"frames":pcm[0].len()/2,"start":request.start,"end":request.end,
        "pegelabgleich":{"verfahren":if request.pegelabgleich {"rms-nur-absenken"} else {"aus"},"lufs":false},
        "signalweg":"gespeicherte Instrumente und Kanaleffekte, vor Pult-Master",
        "grenze":"Expliziter Ausklang 0..2000 ms, kein vollständiger Stemexport; Spektrum zeigt die Mitte L/R.",
        "nutzerurteil":null});
    for (i, side) in ["a", "b"].into_iter().enumerate() {
        let path = stage.0.join(format!("{side}.wav"));
        {
            let mut writer =
                crate::aufnahme::WavSchreiber::neu(&path, RATE, 2).map_err(|e| e.to_string())?;
            for chunk in pcm[i].chunks(32 * 1024) {
                if cancel() {
                    return Err("Vorschau abgebrochen".into());
                }
                writer.schreibe(chunk).map_err(|e| e.to_string())?;
            }
            writer.sichere().map_err(|e| e.to_string())?;
        }
        let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
        manifest[side] = json!({"pfad":crate::bibliothek::vereinheitliche(&dir.join(format!("{side}.wav"))),
            "dateiRevision":crate::projekt::ablage::revision_bytes(&bytes),"revisionsverfahren":"fnv1a64",
            "roh":raw[i],"abgeglichen":measured[i],"gainDb":db(gains[i]),"sampleQuellen":sources[i]});
    }
    let bytes = serde_json::to_vec(&manifest).map_err(|e| e.to_string())?;
    let path = stage.0.join("manifest.json");
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .and_then(|f| f.sync_all())
        .map_err(|e| e.to_string())?;
    if cancel() {
        return Err("Vorschau abgebrochen".into());
    }
    // Kein vorhandenes Paket ersetzen; Windows rename lehnt ein vorhandenes Zielverzeichnis ab.
    let _publication = PUBLICATION.lock().unwrap_or_else(|e| e.into_inner());
    if dir.exists() {
        return published_twin(dir, request);
    }
    if count_pairs(parent) >= MAX_PAIRS {
        return Err(Refusal(
            StatusCode::INSUFFICIENT_STORAGE,
            format!("Hoechstens {MAX_PAIRS} Vorschaupaare; kein weiterer Auftrag veroeffentlicht"),
        ));
    }
    if let Err(e) = std::fs::rename(&stage.0, dir) {
        if dir.exists() {
            return published_twin(dir, request);
        }
        return Err(e.to_string().into());
    }
    Ok(manifest)
}

/// Das schon veröffentlichte Paar derselben Kennung: dasselbe, wenn der Auftrag gleich ist.
fn published_twin(dir: &Path, request: &Preview) -> Result<Value, Refusal> {
    let manifest = read_manifest(dir).map_err(|e| Refusal(StatusCode::CONFLICT, e))?;
    if manifest["auftrag"] == serde_json::to_value(request).map_err(|e| e.to_string())? {
        Ok(manifest)
    } else {
        Err(Refusal(
            StatusCode::CONFLICT,
            "Kennung ist bereits an einen anderen Vorschauauftrag gebunden".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_keeps_source_order_and_native_preroll_without_writing_project() {
        let project = crate::projekt::migration::migrate(&json!({"decks":[{"deck":"a","inhalt":"sequenzer",
            "sequenzer":{"bpm":120.0,"laeuft":true,"stimmen":4,"muster":[[true,false,true],[true],[],[]]}}]}), "ab-auswahl").unwrap();
        let pattern = project
            .patterns
            .iter()
            .find(|p| !p.notes.is_empty())
            .unwrap();
        let note = pattern.notes[0].clone();
        let source = Source {
            projekt: "Test".into(),
            revision: "r1".into(),
            muster: pattern.id.clone(),
            spuren: vec![note.track_id.clone()],
            noten: vec![note.id.clone()],
        };
        let prepared = select(
            project.clone(),
            &source,
            MusicalTime::ticks(240),
            MusicalTime::ticks(960),
        )
        .unwrap();
        assert!(prepared.plan.vorlauf_frames > 0);
        assert_eq!(prepared.plan.frames, 18_000);
        assert_eq!(prepared.plan.tracks.len(), 1);
        let mut wrong = source;
        wrong.noten = vec![ObjectId("fremd".into())];
        assert!(select(project, &wrong, MusicalTime::ZERO, MusicalTime::ticks(960)).is_err());
    }

    fn export_request() -> Preview {
        serde_json::from_value(json!({"kennung":"halt-test","a":{"projekt":"Ref","revision":"r1","muster":"m1"},
            "b":{"projekt":"Kandidat","revision":"r2","muster":"m1"},"start":{"tick":0},"end":{"tick":960}})).unwrap()
    }

    fn comparison() -> Comparison {
        Comparison {
            raw: [Value::Null, Value::Null],
            measured: [Value::Null, Value::Null],
            gains: [1.0, 1.0],
            sources: [vec![], vec![]],
        }
    }

    #[test]
    fn published_pair_is_immutable_and_reopened_with_checked_file_revisions() {
        let root = crate::testordner::Testordner::neu("ab-paar");
        let dir = root.join("paar");
        let pcm = [0.0f32, 0.0, 0.25, -0.25];
        let manifest = publish(
            &dir,
            &export_request(),
            [&pcm, &pcm],
            comparison(),
            &mut || false,
        )
        .unwrap();
        assert_eq!(read_manifest(&dir).unwrap(), manifest);
        let bytes = std::fs::read(dir.join("a.wav")).unwrap();
        // Ein zweiter gleicher Auftrag bekommt das veröffentlichte Paar, ein anderer
        // Auftrag unter derselben Kennung den Konflikt — beide ersetzen nichts.
        let louder = [0.0f32, 0.0, 0.5, -0.5];
        let twin = publish(
            &dir,
            &export_request(),
            [&louder, &louder],
            comparison(),
            &mut || false,
        )
        .unwrap();
        assert_eq!(twin, manifest);
        let mut other = export_request();
        other.ausklang_ms = 7;
        let refusal = publish(&dir, &other, [&pcm, &pcm], comparison(), &mut || false)
            .expect_err("anderer Auftrag");
        assert_eq!(refusal.0, StatusCode::CONFLICT);
        assert_eq!(std::fs::read(dir.join("a.wav")).unwrap(), bytes);
        std::fs::write(dir.join("b.wav"), b"beschaedigt").unwrap();
        assert!(read_manifest(&dir).is_err());
        assert_eq!(
            std::fs::read_dir(&root).unwrap().count(),
            1,
            "keine Tempordner nach Fehler"
        );
    }

    #[test]
    fn cancelled_pair_publishes_nothing_and_removes_only_own_stage() {
        let root = crate::testordner::Testordner::neu("ab-abbruch");
        let dir = root.join("paar");
        let pcm = vec![0.25f32; 96_000];
        let foreign = root.join("fremd.wav");
        std::fs::write(&foreign, b"fremde-datei").unwrap();
        let mut calls = 0;
        let mut saw_progress = false;
        let result = publish(
            &dir,
            &export_request(),
            [&pcm, &pcm],
            comparison(),
            &mut || {
                calls += 1;
                if calls == 2 {
                    let stage = std::fs::read_dir(&root)
                        .unwrap()
                        .flatten()
                        .find(|e| e.file_name().to_string_lossy().starts_with(".vorschau-"))
                        .unwrap();
                    saw_progress =
                        std::fs::metadata(stage.path().join("a.wav")).unwrap().len() > 44;
                    true
                } else {
                    false
                }
            },
        );
        assert!(result.unwrap_err().1.contains("abgebrochen"));
        assert!(saw_progress, "erst nach geschriebenen PCM-Bytes abbrechen");
        assert!(!dir.exists());
        assert_eq!(std::fs::read(&foreign).unwrap(), b"fremde-datei");
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
    }

    #[test]
    fn quota_is_checked_again_at_publication_and_keeps_existing_pairs() {
        let root = crate::testordner::Testordner::neu("ab-quote-publish");
        for i in 0..MAX_PAIRS {
            std::fs::create_dir(root.join(format!("vorschau-{i}"))).unwrap();
        }
        let dir = root.join("vorschau-neu");
        let pcm = [0.25f32, -0.25];
        let refusal = publish(
            &dir,
            &export_request(),
            [&pcm, &pcm],
            comparison(),
            &mut || false,
        )
        .unwrap_err();
        assert_eq!(refusal.0, StatusCode::INSUFFICIENT_STORAGE);
        assert!(!dir.exists());
        assert_eq!(
            std::fs::read_dir(&root).unwrap().count(),
            MAX_PAIRS,
            "keine Stage bleibt"
        );
    }

    #[test]
    fn levels_match_without_clipping_or_changing_timing() {
        let mut a = vec![0.0, 0.0, 0.8, -0.8];
        let mut b = vec![0.0, 0.0, 0.2, -0.2];
        let gains = match_levels(&mut a, &mut b, true).unwrap();
        assert_eq!(gains, [0.25, 1.0]);
        assert_eq!(a, b);
        assert_eq!(a[0], 0.0);
        assert!(match_levels(&mut a, &mut [0.0; 4], true).is_err());
        assert_eq!(match_levels(&mut a, &mut b, false).unwrap(), [1.0, 1.0]);
    }

    #[test]
    fn analysis_distinguishes_onset_level_and_spectral_change() {
        let mut a = vec![0.0; RATE as usize * 2];
        let mut b = a.clone();
        for frame in 4800..RATE as usize {
            let phase = 2.0 * std::f64::consts::PI * frame as f64 / f64::from(RATE);
            a[frame * 2] = (0.2 * (phase * 440.0).sin()) as f32;
            a[frame * 2 + 1] = a[frame * 2];
            b[frame * 2] = (0.4 * (phase * 880.0).sin()) as f32;
            b[frame * 2 + 1] = b[frame * 2];
        }
        let x = measure(&a, &mut || false).unwrap();
        let y = measure(&b, &mut || false).unwrap();
        assert!(x["einsatzFrame"].as_u64().unwrap() >= 4800);
        assert!(y["rmsDbfs"].as_f64().unwrap() > x["rmsDbfs"].as_f64().unwrap() + 5.9);
        assert_ne!(x["spektrum"]["bytes"], y["spektrum"]["bytes"]);
        assert!(measure(&a, &mut || true).is_err());
    }

    #[test]
    fn ids_cannot_escape_export_directory() {
        for id in ["", "../x", "a/b", "a.b", "ümlaut"] {
            assert!(!valid_id(id));
        }
        assert!(valid_id("halt-01_AB"));
        // Eine ungültige Kennung ist ein Fehler der Anfrage (400), kein Konflikt.
        assert_eq!(
            checked_directory("../x").unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
    }

    /// Die Paare liegen nicht im Beat-Ordner, den jeder Beat-Render samt Unterordnern
    /// in die Bibliothek einliest.
    #[test]
    fn pairs_live_outside_the_beat_folder() {
        let pairs = vorschau_ordner();
        let beats = crate::muster::beat_ordner();
        assert!(!pairs.starts_with(&beats), "{pairs:?} in {beats:?}");
        assert_eq!(pairs.parent(), beats.parent());
    }

    /// Validierung 422, Haushalt 503; jede Absage trägt ihren Satz.
    #[test]
    fn refusals_carry_their_status_and_sentence() {
        let r = response(Err(Refusal::from("Muster fehlt")));
        assert_eq!(r.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            household(crate::ressourcen::broker::Brokerfehler::Arbeit(
                "kaputt".into()
            ))
            .0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            household(crate::ressourcen::broker::Brokerfehler::Abgebrochen).0,
            StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(response(Ok(json!({"fassung":1}))).status(), StatusCode::OK);
    }

    /// Gezählt werden nur veröffentlichte Paare; eine alte fremde Stage verschwindet samt
    /// ihrer drei Dateien, eine eigene oder junge bleibt, fremde Dateien darin ebenso.
    #[test]
    fn stale_foreign_stages_are_swept_and_pairs_are_counted() {
        let root = crate::testordner::Testordner::neu("ab-quote");
        std::fs::create_dir(root.join("vorschau-eins")).unwrap();
        std::fs::create_dir(root.join("vorschau-zwei")).unwrap();
        std::fs::write(root.join("vorschau-datei"), b"keine Mappe").unwrap();
        assert_eq!(count_pairs(&root), 2);
        let alt = root.join(".vorschau-x-1-0");
        std::fs::create_dir(&alt).unwrap();
        std::fs::write(alt.join("a.wav"), b"rest").unwrap();
        let eigen = root.join(format!(".vorschau-x-{}-0", std::process::id()));
        std::fs::create_dir(&eigen).unwrap();
        let fremdinhalt = root.join(".vorschau-y-1-0");
        std::fs::create_dir(&fremdinhalt).unwrap();
        std::fs::write(fremdinhalt.join("notiz.txt"), b"bleibt").unwrap();
        // Kontrolle zuerst: Mit der Betriebsfrist ist alles hier jung und bleibt.
        sweep_stale_stages(&root, STALE_STAGE);
        assert!(alt.join("a.wav").exists(), "junge Stage bleibt");
        // Mit Frist null gilt jede Stage als alt.
        sweep_stale_stages(&root, std::time::Duration::ZERO);
        assert!(!alt.exists(), "alte fremde Stage abgeräumt");
        assert!(eigen.exists(), "eigene Stage bleibt");
        assert!(
            fremdinhalt.join("notiz.txt").exists(),
            "fremde Datei bleibt"
        );
        assert_eq!(count_pairs(&root), 2);
    }
}
