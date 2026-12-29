//! Bestaetigte Originalframes als neue Float-WAV und ein Projekt-Schritt. Keine
//! Arbeit dieser Datei laeuft im Audio-Callback.
mod render;
#[cfg(test)]
mod tests;
mod types;

use super::*;
use crate::projekt::planung::TempoIndex;
use crate::projekt::{
    ChannelSettings, ClipContent, EffectKind, Fades, MusicalTime, Source, SourceFormat,
    SourceOrigin, SourceTime, Track, TrackContent, Warp,
};
use crate::ressourcen::renderherkunft::{PARAMETER, Renderfassung, Renderherkunft, Renderquelle};
use std::sync::atomic::AtomicU8;
use types::{Optionen, Plan};

pub(super) const TATEN: [&str; 5] = [
    "ableitungPlanen",
    "ableitungRendern",
    "ableitungRegenerieren",
    "ableitungStatus",
    "ableitungAbbrechen",
];
#[derive(Default)]
struct Job {
    phase: AtomicU8,
    frames: AtomicU64,
    gesamt: AtomicU64,
    meldung: Mutex<String>,
    ergebnis: Mutex<Option<serde_json::Value>>,
}
struct JobEnde<'a>(&'a Job);
impl Drop for JobEnde<'_> {
    fn drop(&mut self) {
        if self.0.phase.load(Ordering::Acquire) < 2 {
            self.0.phase.store(4, Ordering::Release);
            *self.0.meldung.lock().unwrap_or_else(|e|e.into_inner()) = "Ableitungsworker unerwartet beendet; Projektstand und eigene Ergebnisbelege pruefen".into();
        }
    }
}
type JobKey = (String, u32, u32);
/// Projekt und Sitzung: wem eine Auftragsfolge gehoert.
type FolgenKey = (String, u32);
/// Hoechstens so viele Status- und Ergebnisdaten.
const JOBS_MAX: usize = 64;
/// Hoechstens so viele gemerkte Auftragsfolgen.
const FOLGEN_MAX: usize = 4096;
static JOBS: OnceLock<Mutex<HashMap<JobKey, Arc<Job>>>> = OnceLock::new();
static FOLGEN: OnceLock<Mutex<HashMap<FolgenKey, u32>>> = OnceLock::new();
fn jobs() -> std::sync::MutexGuard<'static, HashMap<JobKey, Arc<Job>>> {
    JOBS.get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}
fn folgen_tafel() -> std::sync::MutexGuard<'static, HashMap<FolgenKey, u32>> {
    FOLGEN
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}
fn fehler(status: StatusCode, text: impl Into<String>) -> Response {
    (status, text.into()).into_response()
}
fn job_fehler(job: &Job, status: StatusCode, text: impl Into<String>) -> Response {
    let text = text.into();
    *job.meldung.lock().unwrap_or_else(|e| e.into_inner()) = text.clone();
    fehler(status, text)
}
fn bild(job: &Job) -> Response {
    let phase = match job.phase.load(Ordering::Acquire) {
        0 => "rechnet",
        1 => "uebernimmt",
        2 => "fertig",
        3 => "abgebrochen",
        _ => "fehler",
    };
    json(serde_json::json!({"phase":phase,"frames":job.frames.load(Ordering::Relaxed),"framesGesamt":job.gesamt.load(Ordering::Relaxed),
        "meldung":job.meldung.lock().unwrap_or_else(|e|e.into_inner()).clone(),
        "ergebnis":job.ergebnis.lock().unwrap_or_else(|e|e.into_inner()).clone()}).to_string())
}
fn schluessel(name: &str, sitzung: Option<u32>, w: &serde_json::Value) -> Result<JobKey, String> {
    let sitzung = sitzung.ok_or("Ableitungsjobs brauchen eine Sitzung")?;
    let nr = w
        .get("auftrag")
        .and_then(serde_json::Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| *n > 0)
        .ok_or("Ableitungsjobs brauchen auftrag von 1 bis 4294967295")?;
    Ok((name.into(), sitzung, nr))
}

/// Nimmt einen Renderauftrag in die Jobliste auf — oder sagt, warum nicht.
///
/// Erst alle Absagen, dann die Folge gemerkt. Die Monotonie gilt fuer jedes Paar,
/// solange ein Status von ihm lebt, und darueber hinaus, bis die Tafel voll ist.
fn zulassen(
    liste: &mut HashMap<JobKey, Arc<Job>>,
    folgen: &mut HashMap<FolgenKey, u32>,
    key: JobKey,
) -> Result<Arc<Job>, (StatusCode, &'static str)> {
    if liste.contains_key(&key) {
        return Err((
            StatusCode::CONFLICT,
            "Auftragsnummer wurde bereits benutzt; Status pruefen",
        ));
    }
    if liste
        .iter()
        .any(|((n, s, _), j)| n == &key.0 && *s == key.1 && j.phase.load(Ordering::Acquire) < 2)
    {
        return Err((
            StatusCode::CONFLICT,
            "In dieser Sitzung laeuft bereits eine Ableitung",
        ));
    }
    let besitzer = (key.0.clone(), key.1);
    if folgen.get(&besitzer).is_some_and(|n| key.2 <= *n) {
        return Err((
            StatusCode::CONFLICT,
            "Auftragsnummer muss in dieser Sitzung steigen; Status des bisherigen Auftrags pruefen",
        ));
    }
    if liste.len() >= JOBS_MAX {
        liste.retain(|_, j| Arc::strong_count(j) > 1 || j.phase.load(Ordering::Acquire) < 2);
    }
    if liste.len() >= JOBS_MAX {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            "Zu viele Ableitungsjobs; spaeter erneut versuchen",
        ));
    }
    if folgen.len() >= FOLGEN_MAX && !folgen.contains_key(&besitzer) {
        let lebend: std::collections::HashSet<(&str, u32)> =
            liste.keys().map(|(n, s, _)| (n.as_str(), *s)).collect();
        folgen.retain(|(n, s), _| lebend.contains(&(n.as_str(), *s)));
    }
    if folgen.len() >= FOLGEN_MAX && !folgen.contains_key(&besitzer) {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            "Grenze der Ableitungssitzungen erreicht; spaeter erneut versuchen",
        ));
    }
    folgen.insert(besitzer, key.2);
    let job = Arc::new(Job::default());
    liste.insert(key, Arc::clone(&job));
    Ok(job)
}

pub(super) async fn antwort(
    state: &Arc<AppState>,
    ordner: PathBuf,
    name: String,
    w: serde_json::Value,
    erwartet: Option<String>,
    sitzung: Option<u32>,
    trocken: bool,
) -> Response {
    if trocken {
        return fehler(
            StatusCode::BAD_REQUEST,
            "Ableitung hat eine eigene Vorschau: ableitungPlanen",
        );
    }
    // Der Name wird geprueft, bevor er Schluessel einer Tafel wird. Dieselbe Antwort wie
    // jeder andere Schreibweg bei einem verbotenen Namen.
    if !name_erlaubt(&name) {
        return nichts();
    }
    let tat = w["tat"].as_str().unwrap_or_default();
    if matches!(tat, "ableitungStatus" | "ableitungAbbrechen") {
        let key = match schluessel(&name, sitzung, &w) {
            Ok(k) => k,
            Err(e) => return fehler(StatusCode::BAD_REQUEST, e),
        };
        let job = jobs().get(&key).cloned();
        let Some(job) = job else {
            return fehler(
                StatusCode::NOT_FOUND,
                "Dieser eigene Ableitungsjob ist nicht bekannt",
            );
        };
        if tat == "ableitungAbbrechen"
            && job
                .phase
                .compare_exchange(0, 3, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
            && job.phase.load(Ordering::Acquire) != 3
        {
            return fehler(
                StatusCode::CONFLICT,
                "Datei wird bereits uebernommen oder Auftrag ist beendet; Ergebnis pruefen, gegebenenfalls Rueckgaengig",
            );
        }
        return bild(&job);
    }
    let Some(erwartet) = erwartet else {
        return fehler(StatusCode::BAD_REQUEST, OHNE_ERWARTET);
    };
    let planen = tat == "ableitungPlanen";
    let job = if planen {
        Arc::new(Job::default())
    } else {
        let key = match schluessel(&name, sitzung, &w) {
            Ok(k) => k,
            Err(e) => return fehler(StatusCode::BAD_REQUEST, e),
        };
        let mut liste = jobs();
        let mut folgen = folgen_tafel();
        match zulassen(&mut liste, &mut folgen, key) {
            Ok(job) => job,
            Err((status, text)) => return fehler(status, text),
        }
    };
    // Planen haelt nur den Dokumentsockel, Rendern das Budget seines Plans.
    let bytes_spitze = render::bedarf(&w);
    let zustand = Arc::clone(state);
    let job_worker = Arc::clone(&job);
    let result = state
        .ressourcen()
        .ausfuehren(
            Bedarf {
                klasse: Jobklasse::Analyse,
                cpu_einheiten: 1,
                io_einheiten: 1,
                bytes_spitze,
                bytes_ergebnis_max: 0,
                ergebnis: None,
                absicht: None,
            },
            move |schein| {
                let _ende = JobEnde(&job_worker);
                let mut abbruch =
                    || schein.soll_abbrechen() || job_worker.phase.load(Ordering::Acquire) == 3;
                let antwort = arbeite(
                    &zustand,
                    &ordner,
                    &name,
                    &w,
                    &erwartet,
                    sitzung,
                    &job_worker,
                    &mut abbruch,
                );
                if antwort.status().is_success() {
                    job_worker.phase.store(2, Ordering::Release);
                } else if job_worker.phase.load(Ordering::Acquire) != 3 {
                    job_worker.phase.store(
                        if schein.soll_abbrechen() { 3 } else { 4 },
                        Ordering::Release,
                    );
                }
                Ok::<_, String>(antwort)
            },
        )
        .await;
    match result {
        Ok(a) => {
            if a.status().is_success() {
                if !planen {
                    job.phase.store(2, Ordering::Release);
                }
            } else if job.phase.load(Ordering::Acquire) != 3 {
                job.phase.store(4, Ordering::Release);
            }
            a
        }
        Err(e) => {
            job.phase.store(4, Ordering::Release);
            *job.meldung.lock().unwrap_or_else(|e| e.into_inner()) = e.to_string();
            fehler(StatusCode::SERVICE_UNAVAILABLE, e.to_string())
        }
    }
}

fn gespeicherter_plan(p: &Project, clip_id: &ObjectId) -> Result<Plan, String> {
    let c = p
        .clips
        .iter()
        .find(|c| &c.id == clip_id)
        .ok_or("Ableitungsclip fehlt")?;
    let ClipContent::Audio { source_id, .. } = &c.content else {
        return Err("Ableitungsclip ist kein Audio".into());
    };
    let q = p
        .sources
        .iter()
        .find(|q| &q.id == source_id)
        .ok_or("Ableitungsquelle fehlt")?;
    let SourceOrigin::Derived {
        operation,
        parameters,
        ..
    } = &q.origin
    else {
        return Err("Quelle ist keine Ableitung".into());
    };
    if operation != "raumEchoRueckwaerts" {
        return Err("Quelle ist keine Umkehr-Ableitung".into());
    }
    serde_json::from_value(
        parameters
            .get("umkehrPlan")
            .cloned()
            .ok_or("Umkehr-Plan fehlt")?,
    )
    .map_err(|e| e.to_string())
}

fn vorbereiten(
    p: &Project,
    name: &str,
    revision: &str,
    w: &serde_json::Value,
    erlaubnis: &mut dyn FnMut(&Path) -> Result<PathBuf, String>,
    abbruch: &mut dyn FnMut() -> bool,
) -> Result<(Plan, Quellenhaltung, Option<ObjectId>), String> {
    let roh = w
        .get("clip")
        .and_then(serde_json::Value::as_str)
        .ok_or("Ableitung braucht clip")?;
    let clip_id = ObjectId(roh.into());
    let erneuern = w.get("regenerieren").and_then(serde_json::Value::as_bool) == Some(true)
        || w["tat"] == "ableitungRegenerieren";
    let alt = if erneuern {
        Some(gespeicherter_plan(p, &clip_id)?)
    } else {
        None
    };
    let original = alt.as_ref().map_or(&clip_id, |a| &a.original_clip);
    let c = p
        .clips
        .iter()
        .find(|c| &c.id == original)
        .ok_or("Originalclip fehlt; Herkunft kann nicht neu erzeugt werden")?;
    if c.arrangement_id != p.root_arrangement_id
        || c.is_frozen_original()
        || c.muted
        || c.pitch_semitones != 0.0
        || c.offset_ms != 0.0
    {
        return Err("Ableitung braucht einen hoerbaren Root-Audioclip ohne Freeze, offene Tonhoehe oder Zeitversatz".into());
    }
    let ClipContent::Audio {
        source_id,
        source_start,
        source_duration,
        warp,
    } = &c.content
    else {
        return Err("Ableitung braucht einen Audioclip".into());
    };
    if warp.enabled || !warp.markers.is_empty() {
        return Err("Warp zuerst als Datei ausgeben; Umkehr bindet Originalframes".into());
    }
    let spur = p
        .tracks
        .iter()
        .find(|t| t.id == c.track_id)
        .ok_or("Originalspur fehlt")?;
    if spur.deck_id.is_some()
        || !matches!(spur.content, TrackContent::Audio)
        || !spur.enabled
        || p.automation
            .iter()
            .any(|a| a.enabled && (a.target_id == spur.id || a.target_id == c.id))
    {
        return Err("Ableitung braucht eine eigenstaendige Audiospur ohne aktive Automation; zuerst als Datei ausgeben".into());
    }
    let q = p
        .sources
        .iter()
        .find(|q| &q.id == source_id)
        .ok_or("Originalquelle fehlt")?;
    let pfad = erlaubnis(Path::new(&q.location))?;
    let haltung = Quellenhaltung::nehmen(&pfad, abbruch).map_err(|e| e.to_string())?;
    let info = crate::ressourcen::wellenfenster::metadaten(&haltung).map_err(|e| e.to_string())?;
    let von = (source_start.0 * f64::from(info.abtastrate)).round();
    let bis = ((source_start.0 + source_duration.0) * f64::from(info.abtastrate)).round();
    if !von.is_finite() || !bis.is_finite() || von < 0.0 || bis <= von || bis > u64::MAX as f64 {
        return Err("Ungueltige Originalframegrenzen".into());
    }
    let mut optionen = match &alt {
        Some(a) => a.optionen.clone(),
        None => serde_json::from_value(
            w.get("optionen")
                .cloned()
                .unwrap_or_else(|| serde_json::json!(Optionen::default())),
        )
        .map_err(|e| e.to_string())?,
    };
    if !optionen.fahne_s.is_finite()
        || !(0.0..=10.0).contains(&optionen.fahne_s)
        || !matches!(optionen.position.as_str(), "einsatz" | "davor")
        || !matches!(
            optionen.art.as_str(),
            "original" | "hall" | "echo" | "hallEcho"
        )
        || optionen.art == "original"
            && (optionen.nur_nass || optionen.fahne_s != 0.0 || optionen.aufbau.is_some())
    {
        return Err(
            "Art, Position oder Fahne ungueltig; Original hat keinen Nassanteil, Aufbau oder Fahne"
                .into(),
        );
    }
    let mut kanal = if optionen.art == "original" {
        ChannelSettings::default()
    } else {
        spur.channel.clone()
    };
    kanal.mute = false;
    kanal.solo = false;
    kanal.effects.retain(|e| {
        e.enabled
            && !e.bypassed
            && match e.kind {
                EffectKind::Hall => matches!(optionen.art.as_str(), "hall" | "hallEcho"),
                EffectKind::Echo => matches!(optionen.art.as_str(), "echo" | "hallEcho"),
                _ => true,
            }
    });
    if optionen.art != "original" {
        for (art, gefordert) in [
            (
                EffectKind::Hall,
                matches!(optionen.art.as_str(), "hall" | "hallEcho"),
            ),
            (
                EffectKind::Echo,
                matches!(optionen.art.as_str(), "echo" | "hallEcho"),
            ),
        ] {
            if gefordert && !kanal.effects.iter().any(|e| e.kind == art) {
                return Err("Gewaehlter Hall/Echo fehlt in der gesicherten Originalspur; zuerst Effekt anlegen".into());
            }
        }
    }
    if let Some(a) = &mut optionen.aufbau {
        if a.ziele.is_empty() {
            a.ziele = kanal
                .effects
                .iter()
                .filter(|e| matches!(e.kind, EffectKind::Echo | EffectKind::Hall))
                .map(|e| types::AufbauZiel {
                    effekt_id: e.id.clone(),
                    parameter: "mix".into(),
                    von: 0.0,
                    bis: 1.0,
                    kurve: "linear".into(),
                })
                .collect();
        }
        types::aufbau_anwenden(&mut kanal, a)?;
    }
    let uhr = TempoIndex::new(&p.tempo, info.abtastrate).map_err(|e| e.to_string())?;
    let start_s = uhr.seconds_at(c.start).map_err(|e| e.to_string())?;
    let frames = (bis as u64 - von as u64)
        .checked_add((optionen.fahne_s * f64::from(info.abtastrate)).round() as u64)
        .ok_or("Ableitung hat zu viele Frames")?;
    let start_s = if let Some(alt) = &alt {
        let ziel = p
            .clips
            .iter()
            .find(|c| c.id == clip_id)
            .ok_or("Ableitungsclip fehlt")?;
        if let ClipContent::Audio {
            source_start,
            source_duration,
            warp,
            ..
        } = &ziel.content
            && (source_start.0 != 0.0
                || warp.enabled
                || !warp.markers.is_empty()
                || (source_duration.0 - alt.frames as f64 / f64::from(alt.rate)).abs()
                    > 1.0 / f64::from(alt.rate))
        {
            return Err(
                "Ergebnis wurde beschnitten oder gewarpt; neue Ableitung vom Original anlegen"
                    .into(),
            );
        }
        uhr.seconds_at(ziel.start).map_err(|e| e.to_string())?
    } else if optionen.position == "davor" {
        start_s - frames as f64 / f64::from(info.abtastrate)
    } else {
        start_s
    };
    if start_s < 0.0 {
        return Err("Vor dem Einsatz ist nicht genug Platz; Original verschieben oder Position Einsatz waehlen".into());
    }
    let bpm = p
        .tempo
        .0
        .iter()
        .rev()
        .find(|t| t.at <= c.start)
        .ok_or("Quelltempo fehlt")?
        .bpm;
    let plan = Plan {
        v: 1,
        projekt: name.into(),
        revision: revision.into(),
        edit_revision: p.edit_revision,
        original_clip: c.id.clone(),
        original_name: c.name.clone(),
        quellname: q.name.clone(),
        quelle: source_id.clone(),
        fassung: Renderfassung::aus(haltung.fassung()),
        von_frame: von as u64,
        bis_frame: bis as u64,
        rate: info.abtastrate,
        kanaele: info.kanaele,
        kanal,
        clip_gain: crate::schnitt::clip_gain_sauber(crate::projekt::pegel::wirksamer_pegel(
            crate::audio::dsp::db_zu_linear(c.gain_db as f32),
            c.polarity,
        )),
        bpm,
        optionen,
        start_s,
        frames,
    };
    render::budget(&plan)?;
    Ok((plan, haltung, alt.map(|_| clip_id)))
}

#[allow(clippy::too_many_arguments)]
fn arbeite(
    state: &AppState,
    ordner: &Path,
    name: &str,
    w: &serde_json::Value,
    erwartet: &str,
    sitzung: Option<u32>,
    job: &Job,
    abbruch: &mut dyn FnMut() -> bool,
) -> Response {
    let stand = match lies_kanonisch_in(ordner, name) {
        Ok(Some(s)) => s,
        Ok(None) => return nichts(),
        Err(e) => return job_fehler(job, StatusCode::UNPROCESSABLE_ENTITY, e),
    };
    if stand.revision != erwartet {
        return job_fehler(
            job,
            StatusCode::CONFLICT,
            "Projektfassung hat sich geaendert; neu planen",
        );
    }
    let mut w = w.clone();
    if let Some(roh) = w.get("clip").and_then(serde_json::Value::as_str) {
        let mut ids = [ObjectId(roh.into())];
        uebersetze_clipkennungen(&mut ids, &stand.projekt, ordner, name);
        w["clip"] = serde_json::json!(ids[0]);
    }
    let (plan, haltung, erneuern) = match vorbereiten(
        &stand.projekt,
        name,
        &stand.revision,
        &w,
        &mut |p| super::super::ws::pfad_erlaubt(p, state),
        abbruch,
    ) {
        Ok(p) => p,
        Err(e) => return job_fehler(job, StatusCode::UNPROCESSABLE_ENTITY, e),
    };
    if w["tat"] == "ableitungPlanen" {
        let hinweis = format!(
            "Originalframes einschliesslich fuehrender Stille; Quellclip-Blenden und Tempoanpassung sind nicht eingebacken. {} Ein Rueckgaengig-Schritt.",
            if erneuern.is_some() {
                "Bestehender Ergebnisclip bekommt eine neue Datei; seine Lage bleibt erhalten."
            } else {
                "Neue neutrale Spur; Original bleibt erhalten."
            }
        );
        return mit_edit_revision(
            json_mit_revision(
                serde_json::json!({"revision":erwartet,"plan":plan,"hinweis":hinweis}).to_string(),
                erwartet,
            ),
            stand.projekt.edit_revision,
        );
    }
    let bestaetigt = w
        .get("plan")
        .cloned()
        .and_then(|v| serde_json::from_value::<Plan>(v).ok());
    if bestaetigt.as_ref() != Some(&plan) {
        return job_fehler(
            job,
            StatusCode::CONFLICT,
            "Renderplan oder Quellfassung hat sich geaendert; native Vorschau erneut bestaetigen",
        );
    }
    job.gesamt.store(plan.frames, Ordering::Relaxed);
    let pcm = match render::rechnen(&plan, &haltung, abbruch, &mut |n| {
        job.frames.store(n, Ordering::Relaxed)
    }) {
        Ok(p) => p,
        Err(e) => return job_fehler(job, StatusCode::UNPROCESSABLE_ENTITY, e),
    };
    if !haltung
        .anker()
        .fassung_voll(abbruch)
        .is_ok_and(|f| f == *haltung.fassung())
    {
        return job_fehler(
            job,
            StatusCode::CONFLICT,
            "Gehaltene Quellfassung hat sich geaendert; nichts uebernommen",
        );
    }
    if !Quellenhaltung::nehmen(&plan.fassung.pfad, abbruch)
        .is_ok_and(|neu| neu.fassung() == haltung.fassung())
    {
        return job_fehler(
            job,
            StatusCode::CONFLICT,
            "Quellpfad traegt inzwischen eine andere Fassung; neu planen",
        );
    }
    let ergebnis = uebernehmen(
        &crate::ressourcen::spektrogramm::ordner(),
        ordner,
        name,
        &stand.projekt,
        &plan,
        erneuern.as_ref(),
        &pcm,
        erwartet,
        sitzung,
        job,
        abbruch,
    );
    match ergebnis {
        Ok(a) => a,
        Err((status, e)) => {
            *job.meldung.lock().unwrap_or_else(|e| e.into_inner()) = e.clone();
            fehler(status, e)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn uebernehmen(
    basis: &Path,
    ordner: &Path,
    name: &str,
    vorher: &Project,
    plan: &Plan,
    erneuern: Option<&ObjectId>,
    pcm: &[f32],
    erwartet: &str,
    sitzung: Option<u32>,
    job: &Job,
    abbruch: &mut dyn FnMut() -> bool,
) -> Result<Response, (StatusCode, String)> {
    let err = |e: String| (StatusCode::UNPROCESSABLE_ENTITY, e);
    if abbruch() {
        return Err(err("Ableitung abgebrochen".into()));
    }
    std::fs::create_dir_all(basis).map_err(|e| err(e.to_string()))?;
    static NUMMER: AtomicU64 = AtomicU64::new(0);
    let zeit = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| err(e.to_string()))?
        .as_nanos();
    let id = format!(
        "umkehr-{}-{zeit}-{}",
        std::process::id(),
        NUMMER.fetch_add(1, Ordering::Relaxed)
    );
    let zielordner = basis.join(&id);
    std::fs::create_dir(&zielordner).map_err(|e| err(e.to_string()))?; // atomare Exklusivreservierung
    let mut eigen = EigenerOrdner::neu(zielordner);
    let ergebnis = uebernehmen_in(
        &mut eigen, &id, ordner, name, vorher, plan, erneuern, pcm, erwartet, sitzung, job, abbruch,
    );
    match ergebnis {
        // Ein Ok heisst: Ein Projektstand traegt die Datei. Nie loeschen.
        Ok(antwort) => {
            eigen.behalten();
            Ok(antwort)
        }
        Err((status, text)) if eigen.offen => Err(eigen.verwerfen(status, text)),
        Err(e) => Err(e),
    }
}

/// Der eigene Ergebnisordner eines Auftrags.
///
/// Jeder Ausgang davor entfernt genau die eigenen Dateien und danach den leeren Ordner —
/// nie rekursiv, nie Fremdes. Ab dem Schreibaufruf des Projekts, und solange unklar ist,
/// ob ein Projektstand die Datei schon nennt, wird nichts geloescht; das pruefende
/// Aufraeumen ist dann der ausdrueckliche Befehl.
struct EigenerOrdner {
    pfad: PathBuf,
    offen: bool,
}

impl EigenerOrdner {
    const DATEIEN: [&'static str; 3] = ["unvollstaendig.wav", "ergebnis.wav", "auftrag.json"];

    fn neu(pfad: PathBuf) -> Self {
        Self { pfad, offen: true }
    }

    /// Entfernt die eigenen Dateien und den dann leeren Ordner; nennt jeden Rest mit Pfad.
    fn raeumen(&mut self) -> Result<(), String> {
        self.offen = false;
        let mut reste = Vec::new();
        for name in Self::DATEIEN {
            let datei = self.pfad.join(name);
            if let Err(e) = std::fs::remove_file(&datei)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                reste.push(format!("{} ({e})", datei.display()));
            }
        }
        if let Err(e) = std::fs::remove_dir(&self.pfad)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            reste.push(format!("{} ({e})", self.pfad.display()));
        }
        if reste.is_empty() {
            Ok(())
        } else {
            Err(reste.join("; "))
        }
    }

    fn verwerfen(&mut self, status: StatusCode, text: String) -> (StatusCode, String) {
        match self.raeumen() {
            Ok(()) => (status, text),
            Err(reste) => (
                status,
                format!("{text}; eigenes Ergebnis nicht vollstaendig entfernt: {reste}"),
            ),
        }
    }

    /// Ab dem Projektcommit, oder wenn ein Projektstand die Datei nennen koennte.
    fn behalten(&mut self) {
        self.offen = false;
    }
}

impl Drop for EigenerOrdner {
    fn drop(&mut self) {
        if self.offen
            && let Err(reste) = self.raeumen()
        {
            warn!(%reste, "Umkehr-Ergebnisordner nach unerwartetem Ende nicht entfernt");
        }
    }
}

/// Ein Belegfehler nach erfolgreichem Projektcommit ist kein zuruecknehmbarer Teilerfolg.
/// Das Projekt ist die Wahrheit; der alte Beleg markiert die Datei fuer pruefendes Aufraeumen.
fn beleg_uebernommen(beleg: &Path, inhalt: serde_json::Value) {
    if let Err(e) = std::fs::write(beleg, inhalt.to_string()) {
        warn!(%e, "Umkehr-Beleg nach Projektcommit nicht aktualisiert");
    }
}

/// Schreibt Beleg und Datei in den eigenen Ordner und uebernimmt beide ins Projekt.
#[allow(clippy::too_many_arguments)]
fn uebernehmen_in(
    eigen: &mut EigenerOrdner,
    id: &str,
    ordner: &Path,
    name: &str,
    vorher: &Project,
    plan: &Plan,
    erneuern: Option<&ObjectId>,
    pcm: &[f32],
    erwartet: &str,
    sitzung: Option<u32>,
    job: &Job,
    abbruch: &mut dyn FnMut() -> bool,
) -> Result<Response, (StatusCode, String)> {
    let err = |e: String| (StatusCode::UNPROCESSABLE_ENTITY, e);
    let temp = eigen.pfad.join("unvollstaendig.wav");
    let ziel = eigen.pfad.join("ergebnis.wav");
    let beleg = eigen.pfad.join("auftrag.json");
    std::fs::write(
        &beleg,
        serde_json::json!({"status":"verwaist","plan":plan}).to_string(),
    )
    .map_err(|e| err(e.to_string()))?;
    let mut writer =
        crate::aufnahme::WavSchreiber::neu(&temp, plan.rate, 2).map_err(|e| err(e.to_string()))?;
    for block in pcm.chunks(16_384) {
        if abbruch() {
            return Err(err("Ableitung abgebrochen; nichts uebernommen".into()));
        }
        writer.schreibe(block).map_err(|e| err(e.to_string()))?;
    }
    writer.sichere().map_err(|e| err(e.to_string()))?;
    drop(writer);
    if abbruch() {
        return Err(err(
            "Ableitung abgebrochen nach Dateischluss; nichts uebernommen".into(),
        ));
    }
    std::fs::rename(&temp, &ziel).map_err(|e| err(e.to_string()))?;
    let mut projekt = vorher.clone();
    let neue_quelle = ObjectId(format!("{id}:quelle"));
    let mut parameter = crate::projekt::Parameters::new();
    parameter.insert("umkehrPlan".into(), serde_json::json!(plan));
    let mut herkunft = Renderherkunft::default();
    herkunft
        .aufnehmen(Renderquelle {
            source_id: Some(plan.quelle.0.clone()),
            fassung: plan.fassung.clone(),
        })
        .map_err(err)?;
    parameter.insert(PARAMETER.into(), serde_json::json!(herkunft));
    projekt.sources.push(Source {
        id: neue_quelle.clone(),
        name: format!(
            "{}{}",
            plan.optionen.art,
            if plan.optionen.rueckwaerts {
                " rueckwaerts"
            } else {
                ""
            }
        ),
        location: ziel.to_string_lossy().into_owned(),
        previous_locations: Vec::new(),
        format: Some(SourceFormat {
            sample_rate: plan.rate,
            channels: 2,
            frames: Some(plan.frames),
        }),
        fingerprint: None,
        beatgrid: None,
        origin: SourceOrigin::Derived {
            source_ids: vec![plan.quelle.clone()],
            operation: "raumEchoRueckwaerts".into(),
            parameters: parameter,
            provider: None,
        },
    });
    let uhr = TempoIndex::new(&projekt.tempo, plan.rate).map_err(|e| err(e.to_string()))?;
    let start = uhr
        .musical_at_seconds(plan.start_s)
        .map_err(|e| err(e.to_string()))?;
    let ende = uhr
        .musical_at_seconds(plan.start_s + plan.frames as f64 / f64::from(plan.rate))
        .map_err(|e| err(e.to_string()))?;
    let dauer = MusicalTime::from_quarters(ende.quarters() - start.quarters()).map_err(err)?;
    let clip_id = if let Some(id) = erneuern {
        id.clone()
    } else {
        ObjectId(format!("{id}:clip"))
    };
    if let Some(id) = erneuern {
        let c = projekt
            .clips
            .iter_mut()
            .find(|c| &c.id == id)
            .ok_or_else(|| err("Ableitungsclip fehlt".into()))?;
        // Die Neuberechnung erhaelt bewusste Lage/Blenden/Pegel des Ergebnisclips.
        c.duration = dauer;
        c.content = ClipContent::Audio {
            source_id: neue_quelle.clone(),
            source_start: SourceTime(0.0),
            source_duration: SourceTime(plan.frames as f64 / f64::from(plan.rate)),
            warp: Warp::default(),
        };
        let root = projekt
            .arrangements
            .iter_mut()
            .find(|a| a.id == projekt.root_arrangement_id)
            .ok_or_else(|| err("Root fehlt".into()))?;
        if ende > root.length {
            root.length = ende;
        }
    } else {
        let original = projekt
            .clips
            .iter()
            .find(|c| c.id == plan.original_clip)
            .cloned()
            .ok_or_else(|| err("Originalclip fehlt".into()))?;
        let track_id = ObjectId(format!("{id}:spur"));
        let mut clip = original;
        clip.id = clip_id.clone();
        clip.track_id = track_id.clone();
        clip.name = format!(
            "{} – {}{}",
            clip.name,
            plan.optionen.art,
            if plan.optionen.rueckwaerts {
                " rückwärts"
            } else {
                ""
            }
        );
        clip.start = start;
        clip.duration = dauer;
        clip.gain_db = 0.0;
        clip.fades = Fades {
            minimum_ms: 0.0,
            ..Fades::default()
        };
        clip.polarity = false;
        clip.offset_ms = 0.0;
        clip.pitch_semitones = 0.0;
        clip.processing.clear();
        clip.content = ClipContent::Audio {
            source_id: neue_quelle.clone(),
            source_start: SourceTime(0.0),
            source_duration: SourceTime(plan.frames as f64 / f64::from(plan.rate)),
            warp: Warp::default(),
        };
        projekt.tracks.push(Track {
            id: track_id.clone(),
            name: clip.name.clone(),
            enabled: true,
            deck_id: None,
            color: clip.color.unwrap_or(0),
            height: 80.0,
            content: TrackContent::Audio,
            channel: ChannelSettings::default(),
        });
        let root = projekt
            .arrangements
            .iter_mut()
            .find(|a| a.id == projekt.root_arrangement_id)
            .ok_or_else(|| err("Root fehlt".into()))?;
        root.track_ids.push(track_id);
        if ende > root.length {
            root.length = ende;
        }
        projekt.clips.push(clip);
    }
    projekt.edit_revision = projekt
        .edit_revision
        .checked_add(1)
        .ok_or_else(|| err("Bearbeitungsrevision erschoepft".into()))?;
    projekt.validate().map_err(err)?;
    if abbruch()
        || job
            .phase
            .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
    {
        return Err(err("Ableitung abgebrochen; nichts uebernommen".into()));
    }
    // Ab dem Schreibaufruf kann ein Projektstand die Datei nennen: Auch eine Panik im
    // Schreibweg loescht nichts mehr. Geraeumt wird nur noch, wo es feststeht.
    eigen.behalten();
    let revision = match schreibe_kanonisch_geprueft_in(ordner, name, &projekt, Some(erwartet)) {
        Ok(r) => r,
        // Die Revision wird vor jedem Schreiben geprueft: Es steht fest, dass nichts uebernommen ist.
        Err(SchreibFehler::Konflikt { .. }) => {
            return Err(eigen.verwerfen(
                StatusCode::CONFLICT,
                "Projekt inzwischen geaendert; nichts uebernommen".into(),
            ));
        }
        // Favoritenschutz: Die Variante traegt Quelle und Clip. Die Datei ist uebernommen,
        // nur unter dem Namen der Variante; der Beleg sagt es vor der Antwort.
        Err(SchreibFehler::Variante(write)) => {
            beleg_uebernommen(
                &beleg,
                serde_json::json!({"status":"uebernommen","projekt":write.name,
                    "varianteVon":write.source,"revision":write.revision,"clip":clip_id,
                    "quelle":neue_quelle,"plan":plan}),
            );
            return Ok(favoriten::response(*write, sitzung));
        }
        Err(e) => {
            let grund = format!("Ableitung nicht uebernommen: {e:?}");
            // `save_locked` ersetzt bei fehlendem Hauptdokument zuerst den Vorgaenger. Ob ein
            // Projektstand das Ergebnis schon nennt, sagt darum allein der Projektordner.
            return Err(
                match super::super::abgeleitet_aufraeumen::ordner_erwaehnt(ordner, id) {
                    Ok(false) => eigen.verwerfen(StatusCode::INTERNAL_SERVER_ERROR, grund),
                    Ok(true) => (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!(
                            "{grund}; ein Projektstand nennt das Ergebnis, es bleibt: {}",
                            ziel.display()
                        ),
                    ),
                    Err(pruefung) => (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!(
                            "{grund}; ob ein Projektstand das Ergebnis nennt, ist nicht pruefbar ({pruefung}); es bleibt: {}",
                            ziel.display()
                        ),
                    ),
                },
            );
        }
    };
    let marke = if erneuern.is_some() {
        "Raum-/Echo-/Rückwärtsclip neu erzeugt"
    } else {
        "Raum-/Echo-/Rückwärtsclip angelegt"
    };
    let wort = merke_bearbeitung_mit_titel(
        name,
        sitzung,
        Some(vorher),
        Some(&projekt),
        &revision,
        Some(marke),
    );
    melde_geschrieben(name, "kanonisch", &revision, sitzung);
    beleg_uebernommen(
        &beleg,
        serde_json::json!({"status":"uebernommen","projekt":name,"revision":revision,
            "clip":clip_id,"quelle":neue_quelle,"plan":plan}),
    );
    let mut body = bearbeitung_stand(&bearbeitung::stats(name, sitzung));
    body["revision"] = serde_json::json!(revision);
    body["bearbeitung"] = serde_json::json!(wort);
    body["schritt"] = serde_json::json!(marke);
    body["clip"] = serde_json::json!(clip_id);
    body["quelle"] = serde_json::json!(neue_quelle);
    body["datei"] = serde_json::json!(ziel);
    body["plan"] = serde_json::json!(plan);
    *job.ergebnis.lock().unwrap_or_else(|e| e.into_inner()) = Some(body.clone());
    Ok(mit_edit_revision(
        json_bearbeitung(body.to_string(), &revision),
        projekt.edit_revision,
    ))
}
