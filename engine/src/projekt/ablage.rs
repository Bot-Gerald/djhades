//! Durable project files. The existing project service keeps its per-file lock
//! and revision comparison around these functions; the audio callback never
//! enters this module. Temp files and destination always share a directory.

use super::projekttext::Projekttext;
use super::{Project, SCHEMA, SCHEMA_VERSION_MAX, migration, seq_freeze, staende};
use crate::bestandsdatei::{geduldig, gesperrt};
use std::borrow::Cow;
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const MAX_PROJECT_BYTES: u64 = 64 * 1024 * 1024;
const MAX_DAMAGED_SNAPSHOTS: usize = 2;
const STALE_TEMP_AGE: Duration = Duration::from_secs(24 * 60 * 60);
static NEXT_FILE: AtomicU64 = AtomicU64::new(0);

/// Der Satz für eine Projektdatei, die ein anderes Programm auch nach dem Warten noch hält ([`geduldig`]). Geschrieben ist
/// dann nichts; der HTTP-Weg erkennt ihn ([`ist_gesperrt`]) und bittet um Wiederholung.
const GESPERRT: &str = "Die Projektdatei ist gerade gesperrt (ein anderes Programm hält sie, oder sie ist \
                        schreibgeschützt), bitte noch einmal";

pub fn ist_gesperrt(grund: &str) -> bool {
    grund.contains(GESPERRT)
}

pub fn griff_grund(ziel: &Path, e: &std::io::Error, sonst: &str) -> String {
    if gesperrt(e) && !ziel.is_dir() {
        tracing::warn!(datei = %ziel.display(), fehler = %e, "Projektdatei gesperrt");
        GESPERRT.into()
    } else {
        format!("{sonst}: {e}")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadOrigin {
    Primary,
    Previous,
}

#[derive(Debug)]
pub struct LoadedProject {
    pub project: Project,
    pub origin: LoadOrigin,
    pub notices: Vec<String>,
    /// Revision of the primary bytes that were inspected, including a damaged
    /// primary. A recovered predecessor can therefore be saved with a correct
    /// compare-and-swap expectation instead of overwriting a concurrent repair.
    pub primary_revision: Option<String>,
    /// Die Bytes der Hauptdatei, aus denen `project` stammt — nur bei `origin == Primary`: Wer unter demselben
    /// Schloss gleich wieder schreibt, braucht sie für `.previous` und muss die Datei dafür nicht noch einmal lesen.
    pub primary_bytes: Option<Vec<u8>>,
}

/// Was ein Schreiber über die Datei weiß, die er ersetzt, weil er sie unter demselben, noch gehaltenen Schloss
/// angesehen hat: ihre Revision und das Modell, das genau aus ihren Bytes stammt (Ursprung Hauptdatei, nie `.previous`).
/// Dann entfallen das erneute Lesen, die Prüfung auf eine neuere Version und das zweite Dekodieren der alten Datei für die
/// Freeze-Prüfung.
pub struct Vorgaenger<'a> {
    pub revision: &'a str,
    pub project: &'a Project,
    /// Ihre Bytes, wenn der Schreiber sie gelesen hat; sonst holt sie sich, wer sie für `.previous` braucht.
    pub bytes: Option<&'a [u8]>,
    pub dauerhaft: bool,
}

/// Woran eine Projektdatei wiederzuerkennen ist, ohne sie zu lesen: Länge, Schreibzeit und die ChangeTime des
/// Dateisystems, die sich bei jeder Änderung bewegt, auch wenn ein Werkzeug die Schreibzeit zurückstellt.
///
/// Gefragt wird nur nach Attributen, nie nach Daten. Einen Stempel gibt es nur auf Datenträgern, die eine ChangeTime führen;
/// überall sonst bleibt es beim Lesen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dateistempel {
    laenge: u64,
    geschrieben: std::time::SystemTime,
    geaendert: i64,
}

pub fn stempel(path: &Path) -> Option<Dateistempel> {
    let mut attribute = OpenOptions::new();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        /// `FILE_READ_ATTRIBUTES`: kein Datenzugriff, also kein Virenscan und kein Streit um Freigaben.
        const NUR_ATTRIBUTE: u32 = 0x80;
        attribute.access_mode(NUR_ATTRIBUTE);
    }
    #[cfg(not(windows))]
    attribute.read(true);
    let datei = attribute.open(path).ok()?;
    let angaben = datei.metadata().ok()?;
    // Der kanonische Pfad entscheidet, ob es ein lokales Laufwerk ist (eine Freigabe kann eine alte ChangeTime melden).
    let geaendert =
        crate::ressourcen::dateisystem::aenderungszeit(&datei, &path.canonicalize().ok()?)?;
    Some(Dateistempel {
        laenge: angaben.len(),
        geschrieben: angaben.modified().ok()?,
        geaendert,
    })
}

/// The existing /projekt content-revision algorithm, also for damaged UTF-8.
/// Integration can delegate its current revision_von to this shared function.
pub fn revision_bytes(bytes: &[u8]) -> String {
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    format!("{hash:016x}")
}

pub fn previous_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".previous");
    PathBuf::from(name)
}

fn lock_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".lock");
    PathBuf::from(name)
}

/// Process-external guard for a complete read/CAS/write or delete transaction.
pub struct ProjectFileLock {
    _file: File,
}

/// On Windows, denying every share mode makes the open file handle the
/// kernel-owned lock, including across separate app sessions.
/// Anderswo hält das Öffnen niemanden fern; dort sperrt `try_lock` (`flock`, je Griff, also auch gegen einen zweiten Ruf im
/// selben Programm). Beides endet mit dem Griff.
pub fn acquire_project_lock(path: &Path) -> Result<ProjectFileLock, String> {
    let lock = lock_path(path);
    if let Some(parent) = lock.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| format!("Projektordner nicht anlegbar: {e}"))?;
    }
    let started = Instant::now();
    let file = loop {
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(0);
        }
        let versuch = options.open(&lock);
        #[cfg(not(windows))]
        let versuch = versuch.and_then(|file| {
            file.try_lock().map_err(std::io::Error::from)?;
            Ok(file)
        });
        match versuch {
            Ok(file) => break file,
            Err(error) if started.elapsed() < Duration::from_secs(5) => {
                std::thread::sleep(Duration::from_millis(10));
                let _ = error;
            }
            Err(error) => {
                return Err(format!(
                    "Projekt ist durch einen anderen Prozess belegt ({}): {error}",
                    path.display()
                ));
            }
        }
    };
    Ok(ProjectFileLock { _file: file })
}

fn read_bytes(path: &Path) -> Result<Vec<u8>, String> {
    let file = geduldig(|| File::open(path))
        .map_err(|e| griff_grund(path, &e, &format!("{} nicht lesbar", path.display())))?;
    // Auf einmal Platz für die ganze Datei statt wachsender Kopien; die Grenze darunter gilt trotzdem.
    let laenge = file
        .metadata()
        .map_or(0, |m| m.len().min(MAX_PROJECT_BYTES));
    let mut bytes = Vec::with_capacity(laenge as usize + 1);
    #[cfg(test)]
    plattenarbeit::zaehle(|s| s.gelesen += 1);
    file.take(MAX_PROJECT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Lesen abgebrochen: {e}"))?;
    if bytes.len() as u64 > MAX_PROJECT_BYTES {
        return Err("Projekt ist groesser als das aktuelle Ladebudget von 64 MiB".into());
    }
    Ok(bytes)
}

fn read_text(path: &Path) -> Result<String, String> {
    String::from_utf8(read_bytes(path)?).map_err(|e| format!("Projekt ist kein UTF-8: {e}"))
}

/// So lange muss eine Datei unverändert daliegen, bevor ihr Stempel für sie steht: weit über dem Takt der Dateizeiten.
const STEMPEL_RUHE: Duration = Duration::from_secs(1);

/// Hat diese Datei beim Blick auf die Uhr schon länger geruht, als der Takt ihrer Zeiten grob ist?
fn geruht(stempel: &Dateistempel) -> bool {
    /// Sekunden von 1601 (FILETIME) bis 1970.
    const BIS_1970: u64 = 11_644_473_600;
    let geaendert = u64::try_from(stempel.geaendert).unwrap_or(0);
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|jetzt| {
            let jetzt = jetzt + Duration::from_secs(BIS_1970);
            jetzt.checked_sub(Duration::from_nanos(geaendert.saturating_mul(100)))
        })
        .is_some_and(|alter| alter >= STEMPEL_RUHE)
}

/// Die Bytes der Hauptdatei mit derselben Grenze wie beim Laden — für Leser, die vor dem Laden die Revision brauchen
/// (der Lesespeicher, `server/projekte/lesespeicher.rs`) und danach [`load_read`] rufen. Dazu der Stempel, an dem dieser
/// Stand künftig ohne Lesen zu erkennen ist.
pub fn read_primary(path: &Path) -> Result<(Vec<u8>, Option<Dateistempel>), String> {
    let vorher = stempel(path).filter(geruht);
    let bytes = read_bytes(path)?;
    let stempel = vorher.filter(|s| stempel(path) == Some(*s));
    Ok((bytes, stempel))
}

#[derive(serde::Deserialize)]
struct Kopf {
    #[serde(default)]
    schema: Option<serde_json::Value>,
    #[serde(default, rename = "schemaVersion")]
    schema_version: Option<serde_json::Value>,
}

/// Ob die Datei eine Version trägt, die diese Engine nicht kennt.
fn future_schema(text: &str) -> bool {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let neuer = |schema: Option<&serde_json::Value>, version: Option<&serde_json::Value>| {
        schema.and_then(serde_json::Value::as_str) == Some(SCHEMA)
            && version
                .and_then(serde_json::Value::as_u64)
                .is_some_and(|version| version > u64::from(SCHEMA_VERSION_MAX))
    };
    // Der schnelle Weg nur für ein Objekt (eine Reihung lässe der abgeleitete Leser positionsweise zu).
    if text.trim_start().starts_with('{')
        && let Ok(kopf) = serde_json::from_str::<Kopf>(text)
    {
        return neuer(kopf.schema.as_ref(), kopf.schema_version.as_ref());
    }
    serde_json::from_str::<serde_json::Value>(text)
        .ok()
        .is_some_and(|v| neuer(v.get("schema"), v.get("schemaVersion")))
}

/// Recovery is read-only. The primary and the previous complete version stay
/// available for inspection; a later explicit save performs the replacement.
///
/// Der Vorgänger springt nur für eine beschädigte oder fehlende Hauptdatei ein.
pub fn load(path: &Path, identity: &str) -> Result<LoadedProject, String> {
    load_read(path, read_bytes(path), identity)
}

/// Wie [`load`], mit den schon gelesenen Bytes der Hauptdatei (oder dem Fehler beim Lesen).
pub fn load_read(
    path: &Path,
    bytes: Result<Vec<u8>, String>,
    identity: &str,
) -> Result<LoadedProject, String> {
    let primary_revision = bytes.as_ref().ok().map(|bytes| revision_bytes(bytes));
    let primary = bytes.and_then(|bytes| {
        String::from_utf8(bytes).map_err(|e| format!("Projekt ist kein UTF-8: {e}"))
    });
    // Erst das Lesen, dann — nur nach einer Absage — die Frage, ob die Datei neuer ist als diese Engine.
    let primary = match primary {
        Ok(text) => match migration::decode_with_notices(&text, identity) {
            Ok(outcome) => Ok((outcome, text)),
            Err(_) if future_schema(&text) => {
                return Err(
                    "Projekt stammt aus einer neueren Version; die neuere Datei bleibt massgeblich"
                        .into(),
                );
            }
            Err(grund) => Err(grund),
        },
        Err(grund) => Err(grund),
    };
    match primary {
        Ok((outcome, text)) => Ok(LoadedProject {
            project: outcome.project,
            origin: LoadOrigin::Primary,
            notices: outcome.notices,
            primary_revision,
            primary_bytes: Some(text.into_bytes()),
        }),
        Err(primary_error) if ist_gesperrt(&primary_error) => Err(primary_error),
        Err(primary_error) => {
            let previous = previous_path(path);
            let outcome = read_text(&previous).and_then(|text| migration::decode_with_notices(&text, identity))
                .map_err(|backup_error| format!("Projekt braucht Wiederherstellung. Hauptstand: {primary_error}. Vorgaengerstand: {backup_error}"))?;
            let mut notices = outcome.notices;
            notices.insert(0, format!(
                "Vollstaendiger Vorgaengerstand geladen; Hauptdatei bleibt erhalten: {primary_error}"
            ));
            Ok(LoadedProject {
                project: outcome.project,
                origin: LoadOrigin::Previous,
                notices,
                primary_revision,
                primary_bytes: None,
            })
        }
    }
}

struct StagedFile {
    path: PathBuf,
}
impl Drop for StagedFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn vorlaeufiger_name(path: &Path) -> Result<PathBuf, String> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| format!("Projektordner nicht anlegbar: {e}"))?;
    let name = path
        .file_name()
        .ok_or("Projektpfad braucht einen Dateinamen")?;
    let mut unique = name.to_os_string();
    unique.push(format!(
        ".{}-{}-{}.tmp",
        std::process::id(),
        NEXT_FILE.fetch_add(1, Ordering::Relaxed),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    Ok(parent.join(unique))
}

fn stage(path: &Path, bytes: &[u8]) -> Result<StagedFile, String> {
    stage_mit_schreibzeit(path, bytes, None)
}

/// Wie [`stage`], mit einer eigenen Schreibzeit ([`Dateistempel`]). Lässt sie sich nicht setzen, bleibt es bei der des
/// Dateisystems, und die Datei bekommt keinen Stempel.
fn stage_mit_schreibzeit(
    path: &Path,
    bytes: &[u8],
    schreibzeit: Option<std::time::SystemTime>,
) -> Result<StagedFile, String> {
    let staged_path = vorlaeufiger_name(path)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&staged_path)
        .map_err(|e| format!("Vorlaeufige Projektdatei nicht anlegbar: {e}"))?;
    let staged = StagedFile { path: staged_path };
    #[cfg(test)]
    plattenarbeit::zaehle(|s| s.geschrieben += 1);
    file.write_all(bytes)
        .and_then(|_| {
            if let Some(zeit) = schreibzeit {
                let _ = file.set_modified(zeit);
            }
            file.sync_all()
        })
        .map_err(|e| format!("Projektdatei nicht vollstaendig sicherbar: {e}"))?;
    Ok(staged)
}

/// Ab dieser Größe rechnet ein zweiter Faden den Streuwert, während der erste schreibt: Bei 5,6 MB sind das 5 ms (unter
/// Last 14), die sonst vor dem Warten auf die Platte lägen. Darunter kostet der Faden mehr, als er spart.
const STREUWERT_NEBENHER_AB: usize = 512 * 1024;

/// Legt die Bytes vorläufig und dauerhaft ab und nennt ihre Revision.
fn stage_mit_revision(
    path: &Path,
    bytes: &[u8],
    schreibzeit: std::time::SystemTime,
) -> Result<(StagedFile, String), String> {
    if bytes.len() < STREUWERT_NEBENHER_AB {
        let staged = stage_mit_schreibzeit(path, bytes, Some(schreibzeit))?;
        return Ok((staged, revision_bytes(bytes)));
    }
    std::thread::scope(|faeden| {
        let streuwert = faeden.spawn(|| revision_bytes(bytes));
        let staged = stage_mit_schreibzeit(path, bytes, Some(schreibzeit))?;
        let revision = streuwert.join().unwrap_or_else(|_| revision_bytes(bytes));
        Ok((staged, revision))
    })
}

/// Macht die Hauptdatei selbst zum Vorgänger, statt ihren Inhalt noch einmal zu schreiben: ein zweiter Name für dieselbe
/// Datei, dann der atomare Tausch auf `.previous`. Danach tauscht der Aufrufer die Hauptdatei aus, und ihr alter Inhalt
/// lebt unter `.previous` weiter — zu jedem Zeitpunkt steht unter beiden Namen ein vollständiger Stand, wie bei der Kopie.
/// `false`: Der Datenträger kennt keine Verweise (exFAT, manche Freigabe) oder verweigert ihn; dann kopiert der Aufrufer.
fn verweise_vorgaenger(path: &Path, previous: &Path) -> bool {
    let Ok(name) = vorlaeufiger_name(previous) else {
        return false;
    };
    #[cfg(test)]
    if plattenarbeit::OHNE_VERWEISE.get() {
        return false;
    }
    if fs::hard_link(path, &name).is_err() {
        return false;
    }
    let verweis = StagedFile { path: name };
    let gelungen = commit(&verweis, previous).is_ok();
    #[cfg(test)]
    plattenarbeit::zaehle(|s| s.verweise += usize::from(gelungen));
    gelungen
}

fn commit(staged: &StagedFile, target: &Path) -> Result<(), String> {
    geduldig(|| fs::rename(&staged.path, target))
        .map_err(|e| griff_grund(target, &e, "Projektdatei nicht atomar austauschbar"))?;
    #[cfg(unix)]
    if let Some(parent) = target.parent().filter(|p| !p.as_os_str().is_empty()) {
        File::open(parent)
            .and_then(|directory| directory.sync_all())
            .map_err(|e| format!("Projektverzeichnis nicht synchronisierbar: {e}"))?;
    }
    Ok(())
}

/// Das Aufräumen liest den ganzen Projektordner — bei 1 441 Dateien 4 bis 8 ms nach jeder Tat — und findet fast nie
/// etwas.
fn cleanup_wenn_faellig(path: &Path, erzwungen: bool) {
    const ABSTAND: Duration = Duration::from_secs(600);
    static ZULETZT: OnceLock<Mutex<HashMap<PathBuf, Instant>>> = OnceLock::new();
    let faellig = {
        let mut zuletzt = ZULETZT
            .get_or_init(Mutex::default)
            .lock()
            .unwrap_or_else(|gift| gift.into_inner());
        let faellig = erzwungen || zuletzt.get(path).is_none_or(|t| t.elapsed() >= ABSTAND);
        if faellig {
            zuletzt.insert(path.to_path_buf(), Instant::now());
        }
        faellig
    };
    if faellig {
        cleanup_artifacts(path);
    }
}

/// Bounds only artifacts created by this module for exactly one project file.
/// The primary, its `.previous` recovery image and every unrelated file stay
/// untouched. Cleanup runs after a successful commit and is deliberately best
/// effort: a complete project must not be reported as failed because an old
/// diagnostic copy is currently held by a virus scanner.
fn cleanup_artifacts(path: &Path) {
    let Some(file_name) = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
    else {
        return;
    };
    let directory = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut damaged = Vec::new();
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if owned_damaged_name(&file_name, &name) {
            let modified = entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            damaged.push((modified, name, entry.path()));
        } else if owned_temp_name(&file_name, &name) {
            let stale = entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .ok()
                .and_then(|modified| modified.elapsed().ok())
                .is_some_and(|age| age >= STALE_TEMP_AGE);
            if stale {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    damaged.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    for (_, _, artifact) in damaged.into_iter().skip(MAX_DAMAGED_SNAPSHOTS) {
        let _ = fs::remove_file(artifact);
    }
}

fn numeric_triplet(value: &str) -> bool {
    let mut parts = value.split('-');
    let numeric = |part: Option<&str>| {
        part.is_some_and(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
    };
    numeric(parts.next())
        && numeric(parts.next())
        && numeric(parts.next())
        && parts.next().is_none()
}

fn owned_damaged_name(project_name: &str, candidate: &str) -> bool {
    candidate
        .strip_prefix(&format!("{project_name}.damaged-"))
        .is_some_and(numeric_triplet)
}

fn owned_temp_name(project_name: &str, candidate: &str) -> bool {
    let Some(rest) = candidate
        .strip_prefix(&format!("{project_name}."))
        .and_then(|rest| rest.strip_suffix(".tmp"))
    else {
        return false;
    };
    if numeric_triplet(rest) {
        return true;
    }
    if rest.strip_prefix("previous.").is_some_and(numeric_triplet) {
        return true;
    }
    let Some(rest) = rest.strip_prefix("damaged-") else {
        return false;
    };
    let Some((archive, stage)) = rest.split_once('.') else {
        return false;
    };
    numeric_triplet(archive) && numeric_triplet(stage)
}

#[derive(Debug)]
pub struct Geschrieben {
    /// Der Streuwert der geschriebenen Bytes.
    pub revision: String,
    /// Das Modell, das ein Laden genau dieser Datei ergibt. Nur mit diesem Beweis darf es an die Stelle des Ladens
    /// treten.
    pub modell: Option<Project>,
    /// Woran die neue Datei wiederzuerkennen ist; `None`, wo der Datenträger keine ChangeTime führt.
    pub stempel: Option<Dateistempel>,
    #[cfg(test)]
    pub text: String,
}

/// Wo ein Test das Schreiben abreißt; im Betrieb nirgends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Abriss {
    Nie,
    /// Ein Fehler vor dem Austausch: Das Vorläufige wird weggeräumt.
    #[cfg(test)]
    Fehler,
    /// Der Prozess stirbt, bevor der Vorgänger ersetzt ist: Nichts wird weggeräumt.
    #[cfg(test)]
    AbsturzVorDemVorgaenger,
    /// Der Prozess stirbt zwischen Vorgänger und Austausch: Nichts wird weggeräumt.
    #[cfg(test)]
    AbsturzVorDemAustausch,
}

/// Called while the server's existing project lock is held and after its
/// expected-revision check. Returns the exact text used for its new revision.
///
/// `#[cfg(test)]` Der Betriebsweg ruft [`save_locked_nach`], auch ohne Vorgänger; diese Kurzform hat nur
/// Tests als Aufrufer.
#[cfg(test)]
pub fn save_locked(path: &Path, project: &Project) -> Result<String, String> {
    save_impl(path, project, None, Abriss::Nie).map(|g| g.text)
}

/// Schreibt das Projekt unter dem gehaltenen Schloss: atomar, mit `.previous`, und nie etwas, das sich nicht wieder laden
/// ließe. `vorgaenger` ist, was der Schreiber unter demselben Schloss schon über die alte Datei weiß ([`Vorgaenger`]).
pub fn save_locked_nach(
    path: &Path,
    project: &Project,
    vorgaenger: Option<Vorgaenger<'_>>,
) -> Result<Geschrieben, String> {
    save_impl(path, project, vorgaenger, Abriss::Nie)
}

/// Der Text einer Projektdatei: kompakt. Gelesen wird beides: JSON kennt keinen Unterschied, und `serde_json` liest
/// auch eingerückte Dateien.
pub fn projekt_text(project: &Project) -> Result<String, String> {
    Projekttext::neu(project).map(|fertig| fertig.text)
}

fn save_impl(
    path: &Path,
    project: &Project,
    vorgaenger: Option<Vorgaenger<'_>>,
    abriss: Abriss,
) -> Result<Geschrieben, String> {
    #[cfg(not(test))]
    let Abriss::Nie = abriss;
    project.validate()?;
    if !path.exists() {
        seq_freeze::validate_new_records(project)?;
    }
    // Die Version folgt aus dem Inhalt: 4, wo ein Leser von Version 3 den Inhalt
    // nicht verstünde, sonst 3 — auch auf dem Rückweg, wenn die 33. Spur und die
    // letzte Freeze-Quelle wieder weg sind. Die Kopie teilt die Notenblätter und wird
    // das Modell der neuen Datei.
    let mut modell = project.clone();
    modell.schema_version = project.noetige_schema_version();
    let project = &modell;
    let fertig = Projekttext::neu(project)?;
    if fertig.text.len() as u64 > MAX_PROJECT_BYTES {
        return Err("Projekt ueberschreitet das aktuelle Speicherbudget von 64 MiB".into());
    }
    // Eine gute Datei wird nie durch eine unlesbare ersetzt.
    let traegt = fertig.gegenlesen(project)?;
    let schreibzeit = std::time::SystemTime::now();
    let (staged, revision) = stage_mit_revision(path, fertig.text.as_bytes(), schreibzeit)?;
    let primary_missing = !path.exists();
    let mut beschaedigt = false;
    #[cfg(test)]
    if abriss == Abriss::AbsturzVorDemVorgaenger {
        std::mem::forget(staged);
        return Err("Test: Absturz vor dem Vorgaenger".into());
    }
    // Der Schreiber kennt genau diese Hauptdatei und ihr Modell unter demselben Schloss: Sie ist dann weder neuer noch
    // beschädigt. Gelesene Bytes werden trotzdem gegen ihre Revision gehalten; weicht sie ab, gilt der Weg darunter.
    let vorbild = match vorgaenger.filter(|_| !primary_missing) {
        None => None,
        Some(v) if v.dauerhaft => Some((v.project, None)),
        Some(v) => {
            let bytes = match v.bytes {
                Some(bytes) => Cow::Borrowed(bytes),
                None => Cow::Owned(read_bytes(path)?),
            };
            (revision_bytes(&bytes) == v.revision).then_some((v.project, Some(bytes)))
        }
    };
    if let Some((alt, bytes)) = vorbild {
        seq_freeze::schreiben_erlaubt(alt, project)?;
        let previous = previous_path(path);
        // Die eigene, schon gesicherte Hauptdatei wird selbst der Vorgänger; sonst entsteht er als Kopie.
        if bytes.is_some() || !verweise_vorgaenger(path, &previous) {
            let bytes = match bytes {
                Some(bytes) => bytes,
                None => Cow::Owned(read_bytes(path)?),
            };
            let backup = stage(&previous, &bytes)?;
            commit(&backup, &previous)?;
        }
    } else {
        match read_bytes(path) {
            Ok(old) => {
                let old_text = std::str::from_utf8(&old).ok();
                if old_text.is_some_and(future_schema) {
                    return Err(
                        "Eine neuere Projektversion wird nicht durch einen aelteren Stand ersetzt"
                            .into(),
                    );
                }
                let alt =
                    old_text.and_then(|old| migration::decode(old, &path.to_string_lossy()).ok());
                if let Some(alt) = &alt {
                    // Das Netz unter jedem kanonischen Schreiben.
                    seq_freeze::schreiben_erlaubt(alt, project)?;
                    let previous = previous_path(path);
                    let backup = stage(&previous, &old)?;
                    commit(&backup, &previous)?;
                } else {
                    // Keep the damaged primary as evidence; the valid recovery
                    // checkpoint is retained until the repaired file is committed.
                    seq_freeze::validate_new_records(project)?;
                    let mut archive = path.as_os_str().to_os_string();
                    archive.push(format!(
                        ".damaged-{}-{}-{}",
                        std::process::id(),
                        NEXT_FILE.fetch_add(1, Ordering::Relaxed),
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_nanos()
                    ));
                    let archive = PathBuf::from(archive);
                    let preserved = stage(&archive, &old)?;
                    commit(&preserved, &archive)?;
                    beschaedigt = true;
                }
            }
            Err(error) if path.exists() => return Err(error),
            Err(_) => {}
        }
        if primary_missing {
            let previous = previous_path(path);
            if previous.exists() {
                // A reused filename must never inherit the deleted project's recovery image.
                // Replace it with the already validated new bytes before the primary commit.
                let recovery = stage(&previous, fertig.text.as_bytes())?;
                commit(&recovery, &previous)?;
            }
        }
    }
    #[cfg(test)]
    match abriss {
        Abriss::Fehler => return Err("Test: Unterbrechung vor dem atomaren Austausch".into()),
        Abriss::AbsturzVorDemAustausch => {
            std::mem::forget(staged);
            return Err("Test: Absturz vor dem atomaren Austausch".into());
        }
        _ => {}
    }
    // Der letzte Augenblick, in dem die Datei noch den Stand vor diesem Lauf trägt. Eine beschädigte ist keiner: Sie liegt
    // schon als `.damaged-…` daneben.
    if !beschaedigt {
        staende::merken(path, primary_missing);
    }
    commit(&staged, path)?;
    // Der Stempel gilt nur, wenn die Datei noch unsere Schreibzeit und Länge trägt.
    let stempel = stempel(path)
        .filter(|s| s.geschrieben == schreibzeit && s.laenge == fertig.text.len() as u64);
    cleanup_wenn_faellig(path, beschaedigt);
    Ok(Geschrieben {
        revision,
        stempel,
        #[cfg(test)]
        text: fertig.text,
        modell: traegt.then_some(modell),
    })
}

/// Zählt im Testbau, was ein Weg an der Platte tut: Die Regel „nicht zweimal lesen, nicht zweimal schreiben“ wird daran
/// geprüft und nicht an der Uhr. Je Faden, damit parallele Tests einander nicht mitzählen.
#[cfg(test)]
pub(crate) mod plattenarbeit {
    use std::cell::Cell;

    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    pub(crate) struct Stand {
        pub(crate) gelesen: usize,
        pub(crate) geschrieben: usize,
        pub(crate) verweise: usize,
    }

    thread_local! {
        static STAND: Cell<Stand> = const { Cell::new(Stand { gelesen: 0, geschrieben: 0, verweise: 0 }) };
        /// Stellt einen Datenträger ohne Verweise nach (exFAT, manche Freigabe).
        pub(crate) static OHNE_VERWEISE: Cell<bool> = const { Cell::new(false) };
    }

    pub(crate) fn zaehle(tat: impl FnOnce(&mut Stand)) {
        let mut s = STAND.get();
        tat(&mut s);
        STAND.set(s);
    }

    pub(crate) fn stand() -> Stand {
        STAND.get()
    }

    impl Stand {
        pub(crate) fn seit(self, vorher: Self) -> Self {
            Self {
                gelesen: self.gelesen - vorher.gelesen,
                geschrieben: self.geschrieben - vorher.geschrieben,
                verweise: self.verweise - vorher.verweise,
            }
        }
    }
}

#[cfg(test)]
mod absturz_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::{MasterMode, ObjectId};
    use serde_json::json;

    fn fixture() -> Project {
        migration::migrate(&json!({ "v": 2, "tempo": 137.0, "spuren": 2, "clips": [
            { "id": "clip-a", "pfad": "missing.wav", "spur": 0, "startTakt": 0.25, "laengeTakte": 2.0, "quelleStartS": 0.123456789, "db": -3.0 }
        ] }), "saved-project").unwrap()
    }

    #[test]
    fn project_storage_roundtrip_keeps_ids_and_exact_source_times() {
        let directory = crate::testordner::Testordner::neu("project-roundtrip");
        let path = directory.join("one.projekt.json");
        let project = fixture();
        save_locked(&path, &project).unwrap();
        let loaded = load(&path, "different-visible-name").unwrap();
        assert_eq!(loaded.origin, LoadOrigin::Primary);
        assert_eq!(loaded.project, project);
        assert_eq!(loaded.project.master.mode, MasterMode::Legacy);
        let mut reordered = loaded.project;
        reordered.decks.reverse();
        reordered.tracks.reverse();
        reordered.edit_revision += 1;
        save_locked(&path, &reordered).unwrap();
        assert_eq!(load(&path, "again").unwrap().project, reordered);
    }

    #[test]
    fn project_storage_interrupted_save_keeps_complete_previous_content() {
        let directory = crate::testordner::Testordner::neu("project-interrupt");
        let path = directory.join("one.projekt.json");
        let mut project = fixture();
        let before = save_locked(&path, &project).unwrap();
        project.name = "Changed".into();
        project.edit_revision += 1;
        assert!(save_impl(&path, &project, None, Abriss::Fehler).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        assert_eq!(fs::read_to_string(previous_path(&path)).unwrap(), before);
        assert!(
            fs::read_dir(directory.pfad()).unwrap().all(|e| !e
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".tmp"))
        );
    }

    /// Zwei Schreiber zugleich gibt es nie, auch nicht im selben Programm: Der zweite wartet, bis der erste loslässt.
    #[test]
    fn das_projektschloss_haelt_den_zweiten_fern() {
        let directory = crate::testordner::Testordner::neu("project-schloss");
        let path = directory.join("one.projekt.json");
        let erster = acquire_project_lock(&path).unwrap();
        let beginn = Instant::now();
        let faden = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            drop(erster);
        });
        let zweiter = acquire_project_lock(&path).unwrap();
        assert!(beginn.elapsed() >= Duration::from_millis(150));
        faden.join().unwrap();
        // Kontrolle: Losgelassen, wartet niemand mehr.
        drop(zweiter);
        let frei = Instant::now();
        drop(acquire_project_lock(&path).unwrap());
        assert!(frei.elapsed() < Duration::from_millis(150));
    }

    #[cfg(windows)]
    #[test]
    fn eine_gehaltene_projektdatei_wird_abgewartet_und_nie_durch_den_vorgaenger_ersetzt() {
        use std::os::windows::fs::OpenOptionsExt;
        let directory = crate::testordner::Testordner::neu("project-gesperrt");
        let path = directory.join("one.projekt.json");
        let mut project = fixture();
        save_locked(&path, &project).unwrap();
        project.edit_revision += 1;
        save_locked(&path, &project).unwrap();
        // 0: niemand darf daneben; 1 (FILE_SHARE_READ): lesen ja, ersetzen nein.
        let halte = |teilen: u32| {
            OpenOptions::new()
                .read(true)
                .share_mode(teilen)
                .open(&path)
                .unwrap()
        };
        let kurz = |teilen: u32| {
            let halter = halte(teilen);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                drop(halter);
            })
        };
        let faden = kurz(0);
        let geladen = load(&path, "same").unwrap();
        faden.join().unwrap();
        assert_eq!(geladen.origin, LoadOrigin::Primary);
        assert_eq!(geladen.project, project);
        for teilen in [0, 1] {
            project.edit_revision += 1;
            let faden = kurz(teilen);
            save_locked(&path, &project).unwrap();
            faden.join().unwrap();
            assert_eq!(load(&path, "same").unwrap().project, project);
        }

        let vorher = fs::read_to_string(&path).unwrap();
        project.edit_revision += 1;
        for teilen in [0, 1] {
            let halter = halte(teilen);
            let grund = save_locked(&path, &project).unwrap_err();
            assert!(ist_gesperrt(&grund), "{teilen}: {grund}");
            if teilen == 0 {
                let grund = load(&path, "same").unwrap_err();
                assert!(ist_gesperrt(&grund), "{grund}");
            }
            drop(halter);
            assert_eq!(fs::read_to_string(&path).unwrap(), vorher);
        }
        save_locked(&path, &project).unwrap();
    }

    #[test]
    fn project_storage_corrupt_primary_recovers_without_overwriting_evidence() {
        let directory = crate::testordner::Testordner::neu("project-recovery");
        let path = directory.join("one.projekt.json");
        let project = fixture();
        save_locked(&path, &project).unwrap();
        let mut newer = project.clone();
        newer.edit_revision += 1;
        save_locked(&path, &newer).unwrap();
        fs::write(&path, "{broken").unwrap();
        let recovered = load(&path, "same").unwrap();
        assert_eq!(recovered.origin, LoadOrigin::Previous);
        assert_eq!(recovered.primary_revision, Some(revision_bytes(b"{broken")));
        assert_eq!(recovered.project, project);
        assert_eq!(fs::read_to_string(&path).unwrap(), "{broken");
        assert!(!recovered.notices.is_empty());
        save_locked(&path, &recovered.project).unwrap();
        assert_eq!(load(&path, "same").unwrap().origin, LoadOrigin::Primary);
        assert!(fs::read_dir(directory.pfad()).unwrap().any(|e| {
            e.unwrap()
                .file_name()
                .to_string_lossy()
                .contains(".damaged-")
        }));
    }

    #[test]
    fn project_storage_bounds_its_own_damaged_copies_and_keeps_foreign_files() {
        let directory = crate::testordner::Testordner::neu("project-damaged-bound");
        let path = directory.join("one.projekt.json");
        let mut project = fixture();
        save_locked(&path, &project).unwrap();
        let foreign = directory.join("one.projekt.json.damaged-my-notes");
        fs::write(&foreign, b"keep").unwrap();

        for revision in 1..=5 {
            fs::write(&path, format!("{{broken-{revision}")).unwrap();
            project.edit_revision = revision;
            save_locked(&path, &project).unwrap();
        }

        let damaged: Vec<_> = fs::read_dir(directory.pfad())
            .unwrap()
            .flatten()
            .filter(|entry| {
                owned_damaged_name(
                    path.file_name().unwrap().to_string_lossy().as_ref(),
                    entry.file_name().to_string_lossy().as_ref(),
                )
            })
            .collect();
        assert_eq!(damaged.len(), MAX_DAMAGED_SNAPSHOTS);
        assert_eq!(fs::read(&foreign).unwrap(), b"keep");
    }

    #[test]
    fn project_storage_newer_schema_is_retained_as_authoritative() {
        let directory = crate::testordner::Testordner::neu("project-newer");
        let path = directory.join("one.projekt.json");
        let project = fixture();
        save_locked(&path, &project).unwrap();
        save_locked(&path, &project).unwrap();
        // Neuer als alles, was diese Engine liest.
        let future = json!({ "schema": SCHEMA, "schemaVersion": SCHEMA_VERSION_MAX + 1,
            "newMusic": [1, 2, 3] })
        .to_string();
        fs::write(&path, &future).unwrap();
        assert!(load(&path, "same").unwrap_err().contains("neueren"));
        assert!(save_locked(&path, &project).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), future);
    }

    #[test]
    fn project_storage_missing_or_non_utf8_primary_can_be_recovered_and_saved() {
        let directory = crate::testordner::Testordner::neu("project-missing-primary");
        let path = directory.join("one.projekt.json");
        let project = fixture();
        save_locked(&path, &project).unwrap();
        save_locked(&path, &project).unwrap();
        fs::rename(&path, directory.join("moved.projekt.json")).unwrap();
        assert_eq!(load(&path, "same").unwrap().origin, LoadOrigin::Previous);
        let broken = [0xff, 0xfe, 0xab];
        fs::write(&path, broken).unwrap();
        let restored = load(&path, "same").unwrap();
        assert_eq!(restored.project, project);
        save_locked(&path, &restored.project).unwrap();
        let archive = fs::read_dir(directory.pfad())
            .unwrap()
            .filter_map(Result::ok)
            .find(|e| e.file_name().to_string_lossy().contains(".damaged-"))
            .unwrap();
        assert_eq!(fs::read(archive.path()).unwrap(), broken);
        assert_eq!(load(&path, "same").unwrap().origin, LoadOrigin::Primary);
    }

    #[test]
    fn project_storage_recreated_name_cannot_resurrect_deleted_previous_project() {
        let directory = crate::testordner::Testordner::neu("project-recreate");
        let path = directory.join("same.projekt.json");
        let old = fixture();
        save_locked(&path, &old).unwrap();
        save_locked(&path, &old).unwrap();
        assert!(previous_path(&path).exists());
        fs::remove_file(&path).unwrap();

        let fresh = Project::with_id(ObjectId("project:fresh".into()), "Fresh".into());
        save_locked(&path, &fresh).unwrap();
        assert_eq!(load(&previous_path(&path), "same").unwrap().project, fresh);
        fs::write(&path, "{broken").unwrap();
        let recovered = load(&path, "same").unwrap();
        assert_eq!(recovered.origin, LoadOrigin::Previous);
        assert_eq!(recovered.project, fresh);
    }

    #[test]
    fn kompakt_geschrieben_und_eingerueckt_gelesen() {
        let directory = crate::testordner::Testordner::neu("project-kompakt");
        let path = directory.join("one.projekt.json");
        let project = fixture();
        let eingerueckt = serde_json::to_string_pretty(&project).unwrap();
        assert!(eingerueckt.contains("\n  "), "Kontrolle: eingerückt");
        fs::write(&path, &eingerueckt).unwrap();
        assert_eq!(load(&path, "x").unwrap().project, project);
        let text = save_locked(&path, &project).unwrap();
        assert!(!text.contains('\n'), "kompakt");
        assert!(text.len() < eingerueckt.len());
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        assert_eq!(load(&path, "x").unwrap().project, project);
        assert_eq!(
            fs::read_to_string(previous_path(&path)).unwrap(),
            eingerueckt
        );
    }

    /// Die Kopfprüfung ohne Baum urteilt wie die mit Baum: neuere und eigene Version, doppelte Kopffelder (der
    /// Baum nimmt das letzte), eine Reihung, kaputtes JSON, BOM, Version als Text. Kontrolle: Eine neuere Datei
    /// wird erkannt.
    #[test]
    fn kopfpruefung_urteilt_wie_der_ganze_baum() {
        let baum = |text: &str| {
            serde_json::from_str::<serde_json::Value>(text.strip_prefix('\u{feff}').unwrap_or(text))
                .ok()
                .is_some_and(|v| {
                    v.get("schema").and_then(serde_json::Value::as_str) == Some(SCHEMA)
                        && v.get("schemaVersion")
                            .and_then(serde_json::Value::as_u64)
                            .is_some_and(|version| version > u64::from(SCHEMA_VERSION_MAX))
                })
        };
        let neuer = SCHEMA_VERSION_MAX + 1;
        let eigene = SCHEMA_VERSION_MAX;
        let faelle = [
            format!(r#"{{"schema":"{SCHEMA}","schemaVersion":{neuer},"x":[1,2,{{"y":null}}]}}"#),
            format!(r#"{{"schema":"{SCHEMA}","schemaVersion":{eigene}}}"#),
            format!(r#"{{"schemaVersion":{neuer},"schema":"{SCHEMA}","schema":"anders"}}"#),
            format!(r#"{{"schemaVersion":1,"schema":"{SCHEMA}","schemaVersion":{neuer}}}"#),
            format!(r#"["{SCHEMA}",{neuer}]"#),
            "{kaputt".to_string(),
            format!("\u{feff}{{\"schema\":\"{SCHEMA}\",\"schemaVersion\":{neuer}}}"),
            format!(r#"  {{"schema":"{SCHEMA}","schemaVersion":"{neuer}"}}"#),
        ];
        for text in &faelle {
            assert_eq!(future_schema(text), baum(text), "{text}");
        }
        assert!(future_schema(&faelle[0]), "Kontrolle: neuer erkannt");
        assert!(future_schema(&faelle[3]), "doppelt: das letzte gilt");
        assert!(!future_schema(&faelle[4]), "eine Reihung ist kein Kopf");
    }

    #[test]
    fn vorgaenger_aus_derselben_lesung() {
        let directory = crate::testordner::Testordner::neu("project-vorgaenger");
        let path = directory.join("one.projekt.json");
        let mut project = fixture();
        save_locked(&path, &project).unwrap();
        let bytes = fs::read(&path).unwrap();
        let revision = revision_bytes(&bytes);
        let geladen = load(&path, &path.to_string_lossy()).unwrap();
        assert_eq!(geladen.primary_bytes.as_deref(), Some(bytes.as_slice()));
        project.edit_revision += 1;
        let vorgaenger = Vorgaenger {
            revision: &revision,
            bytes: Some(&bytes),
            project: &geladen.project,
            dauerhaft: false,
        };
        let text = save_locked_nach(&path, &project, Some(vorgaenger))
            .unwrap()
            .text;
        assert_eq!(fs::read(previous_path(&path)).unwrap(), bytes);
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        assert_eq!(load(&path, "x").unwrap().project, project);

        fs::write(&path, b"{kaputt").unwrap();
        project.edit_revision += 1;
        let falsch = Vorgaenger {
            revision: "0000000000000000",
            bytes: Some(b"{kaputt"),
            project: &geladen.project,
            dauerhaft: false,
        };
        save_locked_nach(&path, &project, Some(falsch)).unwrap();
        assert_eq!(
            fs::read(previous_path(&path)).unwrap(),
            bytes,
            "der Vorgänger bleibt der gültige Stand"
        );
        assert!(
            fs::read_dir(directory.pfad())
                .unwrap()
                .flatten()
                .any(|e| e.file_name().to_string_lossy().contains(".damaged-")),
            "die kaputte Hauptdatei ist aufgehoben"
        );
    }

    #[test]
    fn project_storage_forwards_migration_notices_to_the_caller() {
        let directory = crate::testordner::Testordner::neu("project-notices");
        let path = directory.join("legacy.projekt.json");
        fs::write(
            &path,
            serde_json::json!({
                "v": 2,
                "tempo": 120,
                "spuren": 1,
                "clips": [{ "id": "broken", "pfad": "", "spur": 0,
                    "startTakt": 0, "laengeTakte": 1 }]
            })
            .to_string(),
        )
        .unwrap();
        let loaded = load(&path, "legacy").unwrap();
        assert_eq!(loaded.origin, LoadOrigin::Primary);
        assert!(
            loaded
                .notices
                .iter()
                .any(|notice| notice.contains("Schnittclip"))
        );
    }
}
