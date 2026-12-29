//! Die Schnittprojekte auf der Platte.
//!
//! Analysepfad, nicht Echtzeit. Hier wird eine Datei gelesen und
//! geschrieben. Nichts davon kommt dem Callback nahe.

mod ableitung;
mod favoriten;
#[cfg(test)]
mod gast_tests;
/// Die fünf Gerätetaten `geraet*`.
mod geraet_taten;
mod herkunft;
/// `ketteSetzen`: die Kette mit Namen und Pausen.
mod ketten_tat;
mod lesespeicher;
pub(in crate::server) mod pakete;
/// Löschen verschiebt, Zurückholen legt zurück.
pub(in crate::server) mod papierkorb;
mod schnitt_taten;
/// Frühere Stände lesen.
pub(in crate::server) mod staende;
/// `standHolen`: ein eben gehörter Moment kommt ganz zurück.
mod stand_tat;
mod transaktionen;
/// Zurück und Vor unter einem Schloss, mit der Änderung in der Quittung.
mod verlauf;
/// `musterWahl`: die Musterwahl hinterher sichern.
mod wahl_tat;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use tracing::{error, info, warn};

use crate::bestandsdatei::geduldig;
use crate::projekt::{
    ObjectId, Project, SCHEMA, SequencerState, ablage, bearbeitung, migration, timing,
};
use crate::ressourcen::broker::{Brokerfehler, Laufzeitbroker};
use crate::ressourcen::dateifassung::Fassungsfehler;
use crate::ressourcen::quellanker::Quellenhaltung;
use crate::ressourcen::{Bedarf, Jobklasse};

use super::state::AppState;
use super::ws::spielwahl::Spielwahl;

/// Die Endung, die jedes Projekt trägt.
const ENDUNG: &str = ".projekt.json";

/// 64 Zeichen plus die 13 der Endung bleiben deutlich unter der
/// Pfadkomponenten-Grenze von Windows (255) — auch dann noch, wenn der
/// Datenordner tief liegt.
const NAME_MAX: usize = 64;

/// Die eine Antwort für alles, was nicht herausgegeben wird.
const NICHTS: &str = "Projekt nicht lesbar";
const PROJEKT_IO_SPITZE: u64 = 192 * 1024 * 1024;

fn projekt_io_bedarf() -> Bedarf {
    Bedarf {
        klasse: Jobklasse::ProjektIo,
        cpu_einheiten: 1,
        io_einheiten: 1,
        bytes_spitze: PROJEKT_IO_SPITZE,
        bytes_ergebnis_max: 0,
        ergebnis: None,
        absicht: None,
    }
}

/// Wo die Projekte liegen. Über `HADES_DATEN` umstellbar.
///
/// Nach dem Muster von `schnitt::ordner()`, das die Bounces nach
/// `<daten>/schnitte` legt, und von `aufnahme::marken_ordner`, das die Marken nach
/// `<daten>/aufnahmen-marken` legt.
pub fn ordner() -> PathBuf {
    crate::orte::daten().join("projekte")
}

/// Ob ein Name als Dateiname taugt — die einzige Schranke vor dem Pfad.
///
/// Erlaubt sind Buchstaben und Ziffern aus ASCII, Leerzeichen, `_` und `-`.
/// Alles andere ist verboten: kein Punkt (sonst liesse sich die Endung
/// vortäuschen oder `..` bilden), kein `/`, kein `\`, kein Doppelpunkt, kein
/// Steuerzeichen, kein Umlaut.
pub fn name_erlaubt(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= NAME_MAX
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == ' ' || c == '_' || c == '-')
        // Ein Name aus lauter Leerzeichen wäre erlaubt und unbrauchbar.
        && name.trim() == name
}

/// Der Pfad zu einem Projekt — `None`, wenn der Name nicht taugt.
///
/// Der Name wird geprüft, bevor er einen Pfad berührt. Das ist der Unterschied
/// zu einer Prüfung, die erst hinterher `canonicalize` befragt.
fn datei_in(ordner: &Path, name: &str) -> Option<PathBuf> {
    if !name_erlaubt(name) {
        return None;
    }
    Some(ordner.join(format!("{name}{ENDUNG}")))
}

/// Derselbe Pfad im gewöhnlichen Projektordner — für die Quellwache der Übergaben,
/// die nur Länge, Änderungszeit und Revision liest.
pub(super) fn datei_von(name: &str) -> Option<PathBuf> {
    datei_in(&ordner(), name)
}

/// Ein Eintrag der Liste.
#[derive(Debug, Clone, serde::Serialize, PartialEq)]
pub struct Eintrag {
    /// Der Name ohne Endung — genau das, was `GET /projekt?name=` erwartet.
    pub name: String,
    /// Eine Zahl und kein Datumstext. Die Oberfläche schreibt Datum und
    /// Uhrzeit ohnehin in ihrer eigenen Sprache; ein hier gebauter Text wäre
    /// eine zweite Schreibweise für dieselbe Zeit. `0`, wenn das Dateisystem
    /// keine Zeit liefert.
    pub zeit_ms: u64,
    pub bytes: u64,
}

/// Was von einer Datei in die Liste kommt — oder `None`, wenn sie keine ist.
fn eintrag_von(pfad: &Path) -> Option<Eintrag> {
    let datei = pfad.file_name()?.to_str()?;
    let name = datei.strip_suffix(ENDUNG)?;
    // Eine von Hand hineingelegte Datei mit verbotenem Namen wird nicht
    // aufgeführt: Sie liesse sich über `GET /projekt?name=` ohnehin nicht
    // holen, und ein Eintrag, der beim Anklicken 404 sagt, ist schlimmer als
    // keiner.
    if !name_erlaubt(name) {
        return None;
    }
    let daten = std::fs::metadata(pfad).ok()?;
    if !daten.is_file() {
        return None;
    }
    let zeit_ms = daten
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0);
    Some(Eintrag {
        name: name.to_string(),
        zeit_ms,
        bytes: daten.len(),
    })
}

/// Alle Projekte in diesem Ordner, neueste zuerst.
///
/// Ein fehlender Ordner ist kein Fehler, sondern eine leere Liste: Vor
/// dem ersten Sichern gibt es ihn nicht, und eine Fehlermeldung dafür wäre
/// lauter als der Sachverhalt.
pub fn liste_in(ordner: &Path) -> Vec<Eintrag> {
    let Ok(eintraege) = std::fs::read_dir(ordner) else {
        return Vec::new();
    };
    let mut liste: Vec<Eintrag> = eintraege
        .flatten()
        .filter_map(|e| eintrag_von(&e.path()))
        .collect();
    // Neueste zuerst, bei gleicher Zeit nach Namen.
    liste.sort_by(|a, b| b.zeit_ms.cmp(&a.zeit_ms).then_with(|| a.name.cmp(&b.name)));
    liste
}

/// Liest ein Projekt. `None`, wenn der Name verboten ist oder nichts da liegt.
///
/// Ein BOM am Anfang wird abgeschnitten.
pub fn lies_in(ordner: &Path, name: &str) -> Option<String> {
    let pfad = datei_in(ordner, name)?;
    let roh = geduldig(|| std::fs::read_to_string(&pfad)).ok()?;
    Some(roh.strip_prefix('\u{feff}').unwrap_or(&roh).to_string())
}

/// Die Endung der halbfertigen Datei — mit ihr fällt sie aus der Liste
/// (`eintrag_von` verlangt `.projekt.json`).
const VORLAEUFIG: &str = ".projekt.tmp";

/// Ab wann eine liegengebliebene `.projekt.tmp` weggeräumt wird.
///
/// Zehn Minuten, nicht null. Eine Vorläufige, die gerade beschrieben
/// wird, ist Millisekunden alt; alles, was zehn Minuten dasteht, stammt aus
/// einem abgestürzten Lauf und gehört niemandem mehr.
const ALTLAST: std::time::Duration = std::time::Duration::from_secs(600);

static LAUFNUMMER: AtomicU64 = AtomicU64::new(0);

/// Ein Schloss je Projektdatei — die Serialisierung.
///
/// Warum ein Schloss und nicht nur ein eindeutiger Dateiname. Der eindeutige
/// Name allein macht jedes Ergebnis vollständig, aber nicht vorhersagbar: Zwei
/// Schreiber könnten beide die alte Revision lesen, beide „passt" sagen und
/// nacheinander schreiben — der Revisionsvertrag wäre ein Vertrag über einen
/// Zustand, der zwischen Lesen und Schreiben gewechselt hat.
static SCHLOESSER: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();

fn schloss_fuer(ziel: &Path) -> Arc<Mutex<()>> {
    let tafel = SCHLOESSER.get_or_init(|| Mutex::new(HashMap::new()));
    let mut tafel = tafel.lock().unwrap_or_else(|e| e.into_inner());
    Arc::clone(tafel.entry(ziel.to_path_buf()).or_default())
}

/// Der Name der halbfertigen Datei — eindeutig je Schreibvorgang.
///
/// Prozessnummer und laufende Nummer trennen sie.
fn vorlaeufige_datei(ordner: &Path, name: &str) -> PathBuf {
    let n = LAUFNUMMER.fetch_add(1, Ordering::Relaxed);
    ordner.join(format!("{name}.{}-{n}{VORLAEUFIG}", std::process::id()))
}

fn ist_eigene_vorlaeufige(name: &str, candidate: &str) -> bool {
    let Some(generation) = candidate
        .strip_prefix(&format!("{name}."))
        .and_then(|rest| rest.strip_suffix(VORLAEUFIG))
    else {
        return false;
    };
    let Some((process, sequence)) = generation.split_once('-') else {
        return false;
    };
    !process.is_empty()
        && !sequence.is_empty()
        && process.bytes().all(|byte| byte.is_ascii_digit())
        && sequence.bytes().all(|byte| byte.is_ascii_digit())
}

/// Räumt Vorläufige weg, die ein abgestürzter Lauf hinterlassen hat.
///
/// Wegen der eindeutigen Namen überschreibt der nächste Schreibvorgang den Rest
/// nicht von selbst. Der Ordner hat eine Handvoll Einträge — das Lesen kostet
/// weniger als das Schreiben, das ohnehin folgt.
fn raeume_vorlaeufige(ordner: &Path, name: &str) {
    let Ok(eintraege) = std::fs::read_dir(ordner) else {
        return;
    };
    let jetzt = std::time::SystemTime::now();
    for e in eintraege.flatten() {
        let pfad = e.path();
        let Some(datei) = pfad.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if !ist_eigene_vorlaeufige(name, datei) {
            continue;
        }
        let zu_alt = e
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| jetzt.duration_since(t).ok())
            .is_some_and(|d| d > ALTLAST);
        if zu_alt {
            let _ = std::fs::remove_file(&pfad);
        }
    }
}

/// Schreibt atomar, ohne Schloss und ohne Revisionsprüfung.
fn schreibe_roh(ordner: &Path, ziel: &Path, name: &str, inhalt: &str) -> Result<(), String> {
    std::fs::create_dir_all(ordner).map_err(|e| format!("Ordner nicht anlegbar: {e}"))?;
    raeume_vorlaeufige(ordner, name);
    let vorlaeufig = vorlaeufige_datei(ordner, name);
    std::fs::write(&vorlaeufig, inhalt).map_err(|e| format!("nicht schreibbar: {e}"))?;
    match geduldig(|| std::fs::rename(&vorlaeufig, ziel)) {
        Ok(()) => Ok(()),
        Err(e) => {
            // Die halbe Datei nicht liegen lassen, sonst sammelt sich bei
            // jedem Fehlschlag eine mehr an.
            let _ = std::fs::remove_file(&vorlaeufig);
            Err(ablage::griff_grund(ziel, &e, "nicht umbenennbar"))
        }
    }
}

// ── Die Revision

/// Der Wert, den „diese Datei darf es noch nicht geben" trägt.
///
/// Er kann mit keiner echten Revision zusammenfallen: Die ist immer 16
/// Zeichen aus `0-9a-f`.
pub const REVISION_NEU: &str = "neu";

/// Die Revision eines Inhalts — der Inhalt selbst, verdichtet.
///
/// Warum ein Streuwert und keine Zählnummer. Eine Zählnummer müsste irgendwo
/// liegen: im Dokument (dann deutete die Engine den Inhalt, den sie nicht deutet),
/// in einer Nebendatei (zwei Dateien, die auseinanderlaufen können) oder im
/// Arbeitsspeicher (nach einem Neustart der Engine begänne sie wieder bei eins, und
/// ein alter Client passte plötzlich wieder).
pub fn revision_von(inhalt: &str) -> String {
    ablage::revision_bytes(inhalt.as_bytes())
}

/// Inhalt und Revision in einem Zug — zweimal lesen wären zwei Stände.
pub fn lies_mit_revision_in(ordner: &Path, name: &str) -> Option<(String, String)> {
    let inhalt = lies_in(ordner, name)?;
    let revision = revision_von(&inhalt);
    Some((inhalt, revision))
}

#[derive(Debug)]
pub enum SchreibFehler {
    /// Erfolgreich als Variante gesichert; der Antwortweg bestätigt deren Namen.
    Variante(Box<favoriten::VariantWrite>),
    /// Der Name taugt nicht als Dateiname.
    NameVerboten,
    /// Bei der Engine liegt ein anderer Stand als der erwartete.
    Konflikt {
        /// Die Revision, die wirklich dort liegt — `None`, wenn nichts liegt.
        revision: Option<String>,
        /// Und ihr Inhalt, damit der Client beide Stände zeigen kann.
        inhalt: Option<String>,
    },
    /// Die Platte hat nein gesagt.
    Platte(String),
}

/// Der Status einer Absage, nach der sicher nichts geschrieben ist: 503 für eine Projektdatei, die gerade jemand anders hält,
/// denn nur 503 schickt die Oberfläche von selbst noch einmal; für alles andere `sonst`.
fn platten_status(grund: &str, sonst: StatusCode) -> StatusCode {
    if ablage::ist_gesperrt(grund) {
        StatusCode::SERVICE_UNAVAILABLE
    } else {
        sonst
    }
}

/// Die Revisionsprüfung des rohen Altformat-Schreibers (über den Text ohne BOM). Der kanonische Schreiber prüft selbst
/// über die rohen Bytes, die er für den Vorgänger ohnehin liest ([`schreibe_kanonisch_geprueft_in`]).
fn pruefe_revision(ziel: &Path, erwartet: Option<&str>) -> Result<(), SchreibFehler> {
    let inhalt = match geduldig(|| std::fs::read_to_string(ziel)) {
        Ok(text) => Some(text.strip_prefix('\u{feff}').unwrap_or(&text).to_string()),
        Err(e) => {
            // Eine gehaltene Datei hat eine Revision, nur kennt sie gerade niemand: kein Konflikt.
            let grund = ablage::griff_grund(ziel, &e, "nicht lesbar");
            if ablage::ist_gesperrt(&grund) {
                return Err(SchreibFehler::Platte(grund));
            }
            None
        }
    };
    let ist = inhalt.as_deref().map(revision_von);
    let Some(soll) = erwartet else {
        return Ok(());
    };
    let passt = if soll == REVISION_NEU {
        ist.is_none()
    } else {
        ist.as_deref() == Some(soll)
    };
    if passt {
        Ok(())
    } else {
        Err(SchreibFehler::Konflikt {
            revision: ist,
            inhalt,
        })
    }
}

fn entferne_alten_vorgaenger(ziel: &Path) -> Result<(), SchreibFehler> {
    let vorher = ablage::previous_path(ziel);
    if vorher.exists() {
        std::fs::remove_file(&vorher).map_err(|e| {
            SchreibFehler::Platte(format!(
                "alter Vorgaengerstand nicht entfernbar ({}): {e}",
                vorher.display()
            ))
        })?;
    }
    Ok(())
}

/// Schreibt ein Projekt nur, wenn die Engine noch auf dem erwarteten Stand ist.
///
/// `erwartet`: `None` — keine Erwartung, schreibt ohne Prüfung.
pub fn schreibe_gepruef_in(
    ordner: &Path,
    name: &str,
    inhalt: &str,
    erwartet: Option<&str>,
) -> Result<String, SchreibFehler> {
    let ziel = datei_in(ordner, name).ok_or(SchreibFehler::NameVerboten)?;
    let schloss = schloss_fuer(&ziel);
    let _wache = schloss.lock().unwrap_or_else(|e| e.into_inner());
    let _prozess_schloss = ablage::acquire_project_lock(&ziel).map_err(SchreibFehler::Platte)?;
    pruefe_revision(&ziel, erwartet)?;
    if favoriten::has_protection(&ziel) {
        // Auch der rohe Altformat-Schreiber darf einen kanonischen Favoriten
        // nicht umgehen. Der normale HTTP-Weg hat ihn bereits zusammengeführt.
        let projekt =
            migration::decode(inhalt, &ziel.to_string_lossy()).map_err(SchreibFehler::Platte)?;
        favoriten::preserve_reference(ordner, name, &ziel, &projekt)?;
    }
    if erwartet == Some(REVISION_NEU) {
        entferne_alten_vorgaenger(&ziel)?;
    }
    schreibe_roh(ordner, &ziel, name, inhalt).map_err(SchreibFehler::Platte)?;
    lesespeicher::vergiss(&ziel);
    Ok(revision_von(inhalt))
}

/// `save_locked_nach` heißt bewusst so: Das per Datei geführte Schloss wird hier
/// gehalten und dort kein zweites Mal aufgebaut.
fn schreibe_kanonisch_geprueft_in(
    ordner: &Path,
    name: &str,
    projekt: &Project,
    erwartet: Option<&str>,
) -> Result<String, SchreibFehler> {
    let ziel = datei_in(ordner, name).ok_or(SchreibFehler::NameVerboten)?;
    let schloss = schloss_fuer(&ziel);
    let _wache = schloss.lock().unwrap_or_else(|e| e.into_inner());
    let _prozess_schloss = ablage::acquire_project_lock(&ziel).map_err(SchreibFehler::Platte)?;
    // Der Stand, der ersetzt wird, kommt aus dem Lesespeicher — im Betrieb ohne einen Griff in die Datei. Er trägt die
    // Revision für die Prüfung und das Modell für Favoriten- und Freeze-Prüfung.
    let vorher = if ziel.exists() {
        match lies_gesperrt(&ziel) {
            Ok(stand) => stand,
            Err(grund) if ablage::ist_gesperrt(&grund) => {
                return Err(SchreibFehler::Platte(grund));
            }
            Err(_) => None,
        }
    } else {
        None
    };
    let ist = match &vorher {
        Some(vorher) => Some(vorher.revision.clone()),
        None => std::fs::read(&ziel)
            .ok()
            .as_deref()
            .map(ablage::revision_bytes),
    };
    if let Some(soll) = erwartet {
        let passt = if soll == REVISION_NEU {
            ist.is_none()
        } else {
            ist.as_deref() == Some(soll)
        };
        if !passt {
            // Den Inhalt braucht nur diese Absage; darum wird er erst hier gelesen.
            let inhalt = std::fs::read_to_string(&ziel)
                .ok()
                .map(|text| text.strip_prefix('\u{feff}').unwrap_or(&text).to_string());
            return Err(SchreibFehler::Konflikt {
                revision: ist,
                inhalt,
            });
        }
    }
    // `save_locked_nach` handles a missing primary plus an existing predecessor
    // transactionally: it first replaces the predecessor with the validated new bytes
    // and only then commits the primary. Removing `.previous` here would create a
    // recovery gap if validation or the subsequent disk write failed.
    schreibe_kanonisch_gesperrt(ordner, name, &ziel, projekt, vorher.as_ref())
}

/// Wie [`schreibe_kanonisch_geprueft_in`], für einen Schreiber, der beide Schlösser auf `ziel` schon hält und die
/// Revision unter ihnen geprüft hat: `vorher` ist der Stand, den er dabei gelesen hat. Der neue Stand geht in den
/// Lesespeicher — für jeden Schreiber, denn dass ein Laden genau dieses Modell ergäbe, beweist die Ablage bei jedem
/// Schreiben selbst.
fn schreibe_kanonisch_gesperrt(
    ordner: &Path,
    name: &str,
    ziel: &Path,
    projekt: &Project,
    vorher: Option<&GesperrtGelesen>,
) -> Result<String, SchreibFehler> {
    let vorgaenger = vorher.and_then(GesperrtGelesen::vorgaenger);
    // Auch die Favoritenprüfung nimmt den Stand aus derselben Lesung, statt die Datei noch einmal zu laden.
    let bekannt = vorgaenger.as_ref().map(|v| (v.project, v.revision));
    favoriten::preserve_reference_nach(ordner, name, ziel, projekt, bekannt)?;
    let geschrieben =
        ablage::save_locked_nach(ziel, projekt, vorgaenger).map_err(SchreibFehler::Platte)?;
    Ok(lesespeicher::geschrieben(ziel, geschrieben))
}

/// Löscht ein Projekt.
///
/// `#[cfg(test)]`: Der HTTP-Weg ruft direkt [`loesche_geprueft_in`], weil er
/// den Grund des Scheiterns braucht und ihn nicht auf `false` einebnen darf. Die
/// Tests wollen die kurze Antwort.
#[cfg(test)]
pub fn loesche_in(ordner: &Path, name: &str) -> bool {
    loesche_geprueft_in(ordner, name).is_ok_and(|kennung| kennung.is_some())
}

/// Verschiebt ein Projekt in den Papierkorb und nennt die Kennung, unter der es dort liegt. Ein Hilfsdokument der
/// Oberfläche ist danach ganz weg; seine Kennung ist leer.
fn loesche_geprueft_in(ordner: &Path, name: &str) -> Result<Option<String>, String> {
    let Some(pfad) = datei_in(ordner, name) else {
        return Ok(None);
    };
    let schloss = schloss_fuer(&pfad);
    let _wache = schloss.lock().unwrap_or_else(|e| e.into_inner());
    let _prozess_schloss = ablage::acquire_project_lock(&pfad)?;
    favoriten::may_delete(&pfad)?;
    if !papierkorb::belegt(&pfad) {
        return Ok(None);
    }
    let kennung = if papierkorb::hilfsdokument_weg(name, &pfad)? {
        String::new()
    } else {
        papierkorb::hineinlegen(ordner, name, &pfad)?
    };
    lesespeicher::vergiss(&pfad);
    Ok(Some(kennung))
}

// ── Das Signal „geschrieben"
//
// Warum hier und nicht im `AppState`. Die Meldung entsteht an genau einer
// Stelle — nach einem erfolgreichen `PUT` in dieser Datei — und wird an genau
// einer gelesen: im Statustakt von `ws.rs`.

#[derive(Debug, Clone)]
pub(super) struct Schreibmeldung {
    /// Die laufende Nummer dieser Meldung. Sie ist der Vergleichswert, den
    /// eine Verbindung mitführt.
    pub(super) nummer: u32,
    /// Der Projektname ohne Endung.
    pub(super) name: String,
    /// `legacy`, `kanonisch` oder `raster`.
    pub(super) format: &'static str,
    /// Der neue Stand.
    pub(super) revision: String,
    /// Wer geschrieben hat, wenn er es gesagt hat.
    pub(super) sitzung: Option<u32>,
    /// Die Schreibung änderte nur Gerätewerte, Spurpegel oder die Presetherkunft: Der Folger wendet die
    /// Werte an und plant die Zeitlinie nicht neu.
    pub(super) nur_werte: bool,
    /// Nur bei `nur_werte`: die Revision, auf der die Tat geschrieben hat (ihr geprüftes `erwartet`). Daran rückt der
    /// Folger die Revision einer gebundenen Zeitlinie nach, die genau auf diesem Stand spielt.
    pub(super) vorher: Option<String>,
    /// Setzt `nur_werte` mit.
    pub(super) nur_wahl: bool,
    /// Was davon die Wiedergabe betrifft (Adressplatz und Wahl): Der Folger braucht sie sich nicht länger zu merken.
    pub(super) wahl: Option<(usize, Spielwahl)>,
}

/// 32 und nicht „alle". Eine Verbindung liest den Vorrat zehnmal je Sekunde; um
/// mehr als 32 Sicherungen zu verpassen, müssten in einem einzigen Statustakt 32
/// `PUT` durchgelaufen sein. Eine unbegrenzte Liste dagegen wüchse, solange die
/// Engine läuft, und niemand räumte sie ab.
const MELDUNGEN_MAX: usize = 32;

/// Der Zähler, den `ws.rs` billig abfragt — ohne Schloss, wie
/// `mischung_stand`.
static GESCHRIEBEN_STAND: AtomicU32 = AtomicU32::new(0);

/// Und die Meldungen dazu, nur bei echtem Unterschied gelesen.
static GESCHRIEBEN: OnceLock<Mutex<Vec<Schreibmeldung>>> = OnceLock::new();

fn meldungen() -> &'static Mutex<Vec<Schreibmeldung>> {
    GESCHRIEBEN.get_or_init(|| Mutex::new(Vec::new()))
}

/// Trägt eine erfolgreiche Sicherung ein. Nur nach dem Schreiben.
///
/// Steuerpfad: Ein `Mutex` über einem kurzen `Vec`, gehalten für ein `push`.
static GESCHRIEBEN_SIGNAL: OnceLock<tokio::sync::watch::Sender<u32>> = OnceLock::new();

fn geschrieben_signal() -> &'static tokio::sync::watch::Sender<u32> {
    GESCHRIEBEN_SIGNAL.get_or_init(|| tokio::sync::watch::channel(0).0)
}

/// Ein Empfänger, der bei jeder erfolgreichen Sicherung aufwacht.
pub(super) fn geschrieben_abonnieren() -> tokio::sync::watch::Receiver<u32> {
    geschrieben_signal().subscribe()
}

fn melde_geschrieben(name: &str, format: &'static str, revision: &str, sitzung: Option<u32>) {
    melde_geschrieben_mit(name, format, revision, sitzung, None, None);
}

/// Wie [`melde_geschrieben`], für eine gesicherte Musterwahl: Der Plan läuft schon, die gebundene Zeitlinie
/// rückt nur auf die neue Revision nach.
fn melde_geschrieben_wahl(
    name: &str,
    vorher: &str,
    revision: &str,
    sitzung: Option<u32>,
    wahl: Option<(usize, Spielwahl)>,
) {
    melde_geschrieben_mit(
        name,
        "kanonisch",
        revision,
        sitzung,
        Some(vorher),
        Some(wahl),
    );
}

/// Wie [`melde_geschrieben`], für eine Schreibung, die nur Gerätewerte änderte; `vorher` ist die Revision, auf
/// der sie geschrieben hat.
pub(super) fn melde_geschrieben_werte(
    name: &str,
    vorher: &str,
    revision: &str,
    sitzung: Option<u32>,
) {
    melde_geschrieben_mit(name, "kanonisch", revision, sitzung, Some(vorher), None);
}

fn melde_geschrieben_mit(
    name: &str,
    format: &'static str,
    revision: &str,
    sitzung: Option<u32>,
    werte_vorher: Option<&str>,
    wahl: Option<Option<(usize, Spielwahl)>>,
) {
    let nur_werte = werte_vorher.is_some();
    let mut liste = meldungen().lock().unwrap_or_else(|e| e.into_inner());
    // Der Zähler steigt unter dem Schloss.
    let nummer = GESCHRIEBEN_STAND.fetch_add(1, Ordering::Relaxed) + 1;
    if liste.len() >= MELDUNGEN_MAX {
        liste.remove(0);
    }
    liste.push(Schreibmeldung {
        nummer,
        name: name.to_string(),
        format,
        revision: revision.to_string(),
        sitzung,
        nur_werte,
        vorher: werte_vorher.map(str::to_string),
        nur_wahl: wahl.is_some(),
        wahl: wahl.flatten(),
    });
    geschrieben_signal().send_replace(nummer);
}

/// Was [`lies_gesperrt`] liefert: das Modell (geteilt, ohne Kopie), seine Revision und Herkunft — und was ein Schreiber
/// unter demselben Schloss über die Hauptdatei wissen muss ([`ablage::Vorgaenger`]).
pub(super) struct GesperrtGelesen {
    pub(super) modell: Arc<Project>,
    pub(super) revision: String,
    pub(super) ursprung: &'static str,
    bytes: Option<Vec<u8>>,
    /// Dieser Prozess hat sie geschrieben, und sie steht unverändert da.
    dauerhaft: bool,
}

impl GesperrtGelesen {
    /// Der Vorgänger für `save_locked_nach`: nur aus der Hauptdatei.
    fn vorgaenger(&self) -> Option<ablage::Vorgaenger<'_>> {
        (self.ursprung == "primary").then_some(ablage::Vorgaenger {
            revision: &self.revision,
            project: &self.modell,
            bytes: self.bytes.as_deref(),
            dauerhaft: self.dauerhaft,
        })
    }
}

/// Liest das kanonische Projekt unter einem Schloss, das der Aufrufer hält (`schloss_fuer` und
/// `ablage::acquire_project_lock` auf `pfad`). `None`, wenn weder Hauptdatei noch Vorgänger liegen.
pub(super) fn lies_gesperrt(pfad: &Path) -> Result<Option<GesperrtGelesen>, String> {
    let bekannt = |bekannt: lesespeicher::Bekannt, bytes| {
        Ok(Some(GesperrtGelesen {
            modell: bekannt.modell,
            revision: bekannt.revision,
            ursprung: "primary",
            bytes,
            dauerhaft: bekannt.dauerhaft,
        }))
    };
    if let Some(stand) = lesespeicher::an_der_datei(pfad) {
        return bekannt(stand, None);
    }
    let vorher = ablage::previous_path(pfad);
    if !pfad.exists() && !vorher.exists() {
        return Ok(None);
    }
    let (bytes, stempel) = match ablage::read_primary(pfad) {
        Ok((bytes, stempel)) => (Ok(bytes), stempel),
        Err(grund) => (Err(grund), None),
    };
    let revision_der_bytes = bytes.as_ref().ok().map(|b| ablage::revision_bytes(b));
    if let Some(revision) = revision_der_bytes
        && let Some(stand) = lesespeicher::an_den_bytes(pfad, &revision, stempel)
    {
        return bekannt(stand, bytes.ok());
    }
    let mut geladen = ablage::load_read(pfad, bytes, &pfad.to_string_lossy())?;
    // Die Hinweise des Laders gehen ins Laufprotokoll und nicht ins Nichts. Sie
    // sagen, was beim Einlesen auffiel — ein verworfener Schnittclip, ein geladener
    // Vorgaengerstand.
    for hinweis in &geladen.notices {
        tracing::warn!(projekt = %pfad.display(), "Projekt geladen mit Hinweis: {hinweis}");
    }
    geladen.project.validate()?;
    let revision = geladen
        .primary_revision
        .take()
        .unwrap_or_else(|| REVISION_NEU.to_string());
    let ursprung = match geladen.origin {
        ablage::LoadOrigin::Primary => "primary",
        ablage::LoadOrigin::Previous => "previous",
    };
    let modell = Arc::new(geladen.project);
    if ursprung == "primary" {
        lesespeicher::geladen(pfad, &revision, &modell, stempel);
    }
    Ok(Some(GesperrtGelesen {
        modell,
        revision,
        ursprung,
        bytes: geladen.primary_bytes.take(),
        dauerhaft: false,
    }))
}

/// Das Projekt, wie es jetzt auf der Platte steht. `None`, wenn es nicht lesbar ist.
pub(super) fn geschriebenes_projekt_in(ordner: &Path, name: &str) -> Option<Arc<Project>> {
    let pfad = datei_in(ordner, name)?;
    let schloss = schloss_fuer(&pfad);
    let _wache = schloss.lock().unwrap_or_else(|e| e.into_inner());
    let _prozess_schloss = ablage::acquire_project_lock(&pfad).ok()?;
    lies_gesperrt(&pfad)
        .ok()
        .flatten()
        .map(|stand| stand.modell)
}

/// Der Zählerstand. Steigt bei jeder erfolgreichen Sicherung.
pub(super) fn geschrieben_stand() -> u32 {
    GESCHRIEBEN_STAND.load(Ordering::Relaxed)
}

/// Beides in einem Zug und unter demselben Schloss: Zwei getrennte Aufrufe
/// wären zwei Zeitpunkte, und eine Sicherung dazwischen fiele durch.
pub(super) fn geschrieben_seit(stand: u32) -> (u32, Vec<Schreibmeldung>) {
    let liste = meldungen().lock().unwrap_or_else(|e| e.into_inner());
    let neue: Vec<Schreibmeldung> = liste.iter().filter(|m| m.nummer > stand).cloned().collect();
    let jetzt = liste.last().map(|m| m.nummer).unwrap_or(stand);
    (jetzt.max(stand), neue)
}

// ── Die vier Routen ───────────────────────────────────────────────────────
//
// Alle vier tragen dasselbe Sitzungstoken wie `/wellenform-datei` und
// `/wellen-ausschnitt`, und aus demselben Grund: Der Client sucht sich hier etwas
// aus.

/// Wonach `GET /projekte` gefragt wird.
#[derive(serde::Deserialize)]
pub(super) struct ListeAnfrage {
    #[serde(default)]
    pub(super) token: String,
}

/// Wonach die drei Routen zu einem einzelnen Projekt gefragt werden.
#[derive(serde::Deserialize)]
pub(super) struct NameAnfrage {
    pub(super) name: String,
    #[serde(default)]
    pub(super) token: String,
    /// Ohne Parameter gilt das Altformat der Schnittfläche, Byte für Byte.
    #[serde(default)]
    pub(super) format: Option<String>,
    /// Wessen Historie gemeint ist — nur für `format=bearbeitung`, und dort
    /// freiwillig wie beim `PUT`: Wer keine nennt, liest das sitzungslose Fach.
    #[serde(default)]
    pub(super) sitzung: Option<u32>,
    /// An welcher Taktposition Automationswerte abgelesen werden — nur für
    /// `format=automation`. Ohne Angabe gilt Takt 0.
    #[serde(default)]
    pub(super) takt: Option<f64>,
    /// Reiner Instanzpfad fuer format=ebene, als JSON-Liste.
    #[serde(default)]
    pub(super) pfad: Option<String>,
    /// Nur für `format=bearbeitung`: der Stand, den der Fragende schon hat, als Bearbeitungsnummer (`seit`) und
    /// Revision (`stand`).
    #[serde(default)]
    pub(super) seit: Option<u64>,
    #[serde(default)]
    pub(super) stand: Option<String>,
}

/// Wonach `PUT /projekt` gefragt wird — Name, Token und der Stand, auf dem der
/// Client sitzt.
///
/// `erwartet` ist Pflicht.
#[derive(serde::Deserialize)]
pub(super) struct SichernAnfrage {
    pub(super) name: String,
    #[serde(default)]
    pub(super) token: String,
    #[serde(default)]
    pub(super) erwartet: Option<String>,
    /// Siehe `NameAnfrage::format`.
    #[serde(default)]
    pub(super) format: Option<String>,
    /// Die WebSocket-Sitzung des Schreibers — freiwillig.
    ///
    /// Sie wird nirgends geprüft und schützt nichts; dafür ist das Token da. Sie steht
    /// ausschliesslich in dem Ereignis, das nach dem Schreiben hinausgeht, damit der
    /// Schreiber sein eigenes darin wiedererkennt und nicht nachholt, was er gerade
    /// selbst hingelegt hat.
    #[serde(default)]
    pub(super) sitzung: Option<u32>,
    /// `1` heisst Trockenlauf. Nur für die Dokumentformate `legacy` und
    /// `kanonisch`; ohne den Parameter ändert sich nichts.
    #[serde(default)]
    pub(super) trocken: Option<String>,
    /// `kanonisch` heisst Sichern kanonisch — nur für das Altformat der Fläche (`format` fehlt oder ist
    /// `legacy`): Liegt die Datei noch im Altformat oder gibt es sie noch nicht, wird sie beim ersten
    /// Sichern als kanonisches Dokument abgelegt (Altdatei migriert, Rumpf hineingeführt), damit Formate
    /// der Quellen und der Verlauf ab diesem Sichern gelten. Eine kanonische Datei nimmt den Rumpf auf.
    /// Ohne den Parameter ändert sich nichts.
    #[serde(default)]
    pub(super) ablage: Option<String>,
    /// Konfliktkopie kanonisch — nur zusammen mit `ablage=kanonisch` und nur für eine neue Datei: Das
    /// kanonische Dokument der genannten Projektdatei (Noten, Automation, Quellen, Formate) ist die Grundlage, in
    /// die der Altformat-Rumpf mit `merge_cut_v2` hineingeführt wird — so trägt die Kopie aus „Beide behalten“ mehr
    /// als die Clips der Fläche. Die Vorlage wird nur gelesen. Ohne den Parameter ändert sich nichts.
    #[serde(default)]
    pub(super) vorlage: Option<String>,
    /// Aus dem Live-Stand angelegt — `global` oder ein Deck, nur mit `erwartet=neu`: Der Rumpf ist der Abzug dieser
    /// Adresse (`GET /seq-projekt`). Trug ihr Klang noch keine Herkunft, ist es ab jetzt dieses Projekt; sonst ändert sich
    /// nichts. Ohne den Parameter ändert sich nichts.
    #[serde(default, rename = "ausLive")]
    pub(super) aus_live: Option<String>,
    /// Wessen Strg + Z diesen Schritt zurücknimmt — `offen` oder die Nummer eines Fensters, nur mit `sitzung`. Ist
    /// das Stück dort offen, liegt der Schritt im Verlauf dieses Fensters und heißt „Agent: …“; sonst wie immer in dem
    /// der Sitzung. Gemeldet wird weiter die Sitzung, die geschrieben hat: Das Fenster liest darum nach.
    #[serde(default)]
    pub(super) verlaufsfach: Option<String>,
}

/// Der Kopf, in dem `GET /projekt` und `PUT /projekt` die Revision nennen.
const REVISION_KOPF: &str = "x-hades-revision";
const EDIT_REVISION_KOPF: &str = "x-hades-edit-revision";
const FORMAT_KOPF: &str = "x-hades-project-format";
const URSPRUNG_KOPF: &str = "x-hades-project-origin";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProjektFormat {
    Legacy,
    Kanonisch,
    /// Reine Projektion eines verschachtelten Instanzpfads, nur GET.
    Ebene,
    /// Das 16-Schritt-Raster als Sicht auf die Sequenzer desselben Dokuments. Es
    /// zeigt, was es zeigen kann, zählt den Rest als `freieNoten` und fasst ihn nicht
    /// an.
    Raster,
    /// Der Bearbeitungsdienst: `GET` nennt die Tiefe der Historie, `PUT` nimmt einen
    /// Schritt zurück oder wiederholt ihn. Dasselbe Dokument, derselbe Dateipfad,
    /// derselbe Revisionsvertrag — aus demselben Grund ein vierter Formatwert und
    /// keine fünfte Route wie bei `raster`.
    Bearbeitung,
    /// Musikalisches Timing: `PUT` quantisiert ein Muster. Es gibt dazu kein `GET`
    /// — die Noten stehen schon in `format=kanonisch`, und eine zweite Leseart
    /// derselben Noten wäre eine zweite Wahrheit darüber, wo sie liegen.
    Timing,
    /// Automation: `GET` nennt die Spuren mit ihrer Zuständigkeit und ihrem Wert an
    /// einer Taktposition, `PUT` schreibt eine gefahrene Aufzeichnung nach
    /// Touch/Latch/Write hinein.
    ///
    /// Ein sechster Formatwert und keine siebte Route — aus demselben Grund wie
    /// `raster`: dasselbe Dokument, derselbe Dateipfad, derselbe Revisionsvertrag.
    Automation,
    /// Freeze und Bounce einer Spur: `PUT` friert eine Spur auf eine schon gerenderte
    /// Datei ein oder taut sie wieder auf.
    ///
    /// Es gibt kein `GET` — ob eine Spur eingefroren ist, steht an ihren
    /// Clips und damit schon in `format=kanonisch`.
    Freeze,
    /// Nichtpersistente Herkunftssicht desselben gespeicherten Dokuments, nur GET.
    Herkunft,
}

/// Liest den Formatwunsch aus Kopfzeile oder Abfrage.
///
/// Der Fehler ist geboxt. Eine `Response` trägt Kopfzeilen und einen `Body` und
/// wiegt ein Vielfaches des `ProjektFormat` daneben; ungeboxt kostete jeder
/// Rückgabewert dieser winzigen Funktion die volle Grösse einer HTTP-Antwort
/// (`clippy::result_large_err`).
fn projektformat(format: Option<&str>) -> Result<ProjektFormat, Box<Response>> {
    match format {
        None | Some("") | Some("legacy") => Ok(ProjektFormat::Legacy),
        Some("kanonisch") | Some(SCHEMA) => Ok(ProjektFormat::Kanonisch),
        Some("ebene") => Ok(ProjektFormat::Ebene),
        Some("raster") => Ok(ProjektFormat::Raster),
        Some("bearbeitung") => Ok(ProjektFormat::Bearbeitung),
        Some("timing") => Ok(ProjektFormat::Timing),
        Some("automation") => Ok(ProjektFormat::Automation),
        Some("freeze") => Ok(ProjektFormat::Freeze),
        Some("herkunft") => Ok(ProjektFormat::Herkunft),
        Some(_) => Err(Box::new(
            (
                StatusCode::BAD_REQUEST,
                "format muss legacy, kanonisch, ebene, raster, bearbeitung, timing, automation \
                 oder freeze, herkunft sein",
            )
                .into_response(),
        )),
    }
}

fn json(rumpf: String) -> Response {
    (
        [
            (header::CONTENT_TYPE, "application/json; charset=utf-8"),
            // Ein Projekt ändert sich, sobald jemand daran arbeitet.
            (header::CACHE_CONTROL, "no-store"),
        ],
        rumpf,
    )
        .into_response()
}

/// Dieselbe JSON-Antwort, zusätzlich mit der Revision im Kopf.
///
/// Im Kopf und nicht im Rumpf, weil der Rumpf von `GET /projekt` das Projekt
/// selbst ist — Byte für Byte, wie geschrieben. Ein Feld darin wäre eine Deutung
/// des Inhalts durch die Engine und käme beim nächsten Sichern wieder mit zurück.
fn json_mit_revision(rumpf: String, revision: &str) -> Response {
    let mut antwort = json(rumpf);
    if let Ok(wert) = header::HeaderValue::from_str(revision) {
        antwort
            .headers_mut()
            .insert(axum::http::HeaderName::from_static(REVISION_KOPF), wert);
    }
    antwort
}

fn json_kanonisch(rumpf: String, revision: &str, ursprung: &str) -> Response {
    let mut antwort = json_mit_revision(rumpf, revision);
    antwort.headers_mut().insert(
        axum::http::HeaderName::from_static(FORMAT_KOPF),
        header::HeaderValue::from_static("hades-project;version=3"),
    );
    if let Ok(wert) = header::HeaderValue::from_str(ursprung) {
        antwort
            .headers_mut()
            .insert(axum::http::HeaderName::from_static(URSPRUNG_KOPF), wert);
    }
    antwort
}

/// Nicht jeder Schreibweg liefert einen eigenen Zähler. Eine echte Änderung muss trotzdem einen
/// neuen Klangstand haben; bereits erhöhte Zähler bleiben.
///
/// Metadaten sind keine Änderung des Klangs: Ein Schreiben, das nur [`METADATEN_ERWEITERUNGEN`]
/// ändert — die Familie samt gemerkter Exporte, Bewertungen, Reviews —, lässt den Zähler stehen.
fn erhoehe_geaenderten_klangstand(vorher: &Project, nachher: &mut Project) {
    if nachher != vorher
        && nachher.edit_revision <= vorher.edit_revision
        && !nur_metadaten_geaendert(vorher, nachher)
    {
        nachher.edit_revision = vorher.edit_revision.saturating_add(1);
    }
}

/// Erweiterungen, die beschreiben, was mit einem Projekt geschah, nie wie es klingt.
const METADATEN_ERWEITERUNGEN: [&str; 3] = ["variantFamily", "variantRatings", "reviewRounds"];

/// Ob sich zwei Stände nur in [`METADATEN_ERWEITERUNGEN`] (und im Zähler selbst) unterscheiden.
/// Geklont wird nur, wenn sich überhaupt eine dieser Erweiterungen unterscheidet.
fn nur_metadaten_geaendert(vorher: &Project, nachher: &Project) -> bool {
    if METADATEN_ERWEITERUNGEN
        .iter()
        .all(|k| vorher.extensions.get(*k) == nachher.extensions.get(*k))
    {
        return false;
    }
    let ohne = |p: &Project| {
        let mut p = p.clone();
        p.edit_revision = 0;
        for schluessel in METADATEN_ERWEITERUNGEN {
            p.extensions.remove(schluessel);
        }
        p
    };
    ohne(vorher) == ohne(nachher)
}

fn mit_edit_revision(mut antwort: Response, edit_revision: u64) -> Response {
    if let Ok(wert) = header::HeaderValue::from_str(&edit_revision.to_string()) {
        antwort.headers_mut().insert(
            axum::http::HeaderName::from_static(EDIT_REVISION_KOPF),
            wert,
        );
    }
    antwort
}

fn nichts() -> Response {
    (StatusCode::NOT_FOUND, NICHTS).into_response()
}

/// `GET /projekte` — die Liste, neueste zuerst.
pub(super) async fn liste(
    State(state): State<Arc<AppState>>,
    Query(a): Query<ListeAnfrage>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return nichts();
    }
    let projektordner = ordner();
    match state
        .ressourcen()
        .ausfuehren(projekt_io_bedarf(), move |_| {
            let eintraege = liste_in(&projektordner);
            serde_json::to_string(&serde_json::json!({ "projekte": eintraege }))
                .map_err(|e| e.to_string())
        })
        .await
    {
        Ok(text) => json(text),
        Err(e) => {
            error!(fehler = %e, "Projektliste nicht darstellbar");
            (StatusCode::INTERNAL_SERVER_ERROR, "Liste nicht darstellbar").into_response()
        }
    }
}

/// `GET /projekt?name=…` — der Inhalt, Byte für Byte wie geschrieben.
pub(super) async fn lesen(
    State(state): State<Arc<AppState>>,
    Query(a): Query<NameAnfrage>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return nichts();
    }
    let format = match projektformat(a.format.as_deref()) {
        Ok(format) => format,
        Err(antwort) => return *antwort,
    };
    let ordner = ordner();
    let name = a.name;
    let sitzung = a.sitzung;
    let takt = a.takt;
    let pfad = a.pfad;
    let seit = a.seit.zip(a.stand);
    // Die kanonische Sicht nennt das Format jeder lesbaren Quelle — und öffnet dafür nur, was
    // `loadTrack` auch öffnen dürfte.
    if format == ProjektFormat::Kanonisch {
        let fuer_koepfe = Arc::clone(&state);
        let erlaubnis: Erlaubnis =
            Arc::new(move |orte: &[String]| crate::server::ws::pfade_erlaubt(orte, &fuer_koepfe));
        return kanonisch_lesen_mit_koepfen(state.ressourcen(), &erlaubnis, ordner, name).await;
    }
    let herkunft_state = Arc::clone(&state);
    match state
        .ressourcen()
        .ausfuehren(projekt_io_bedarf(), move |schein| {
            Ok::<_, String>(if format == ProjektFormat::Herkunft {
                herkunft::lesen(&herkunft_state, &ordner, &name, &mut || {
                    schein.soll_abbrechen()
                })
            } else if format == ProjektFormat::Ebene {
                antwort_ebene_lesen(&ordner, &name, pfad.as_deref())
            } else if format == ProjektFormat::Bearbeitung {
                antwort_bearbeitung_lesen(&ordner, &name, sitzung, seit.as_ref())
            } else {
                antwort_lesen_mit_format(&ordner, &name, format, sitzung, takt)
            })
        })
        .await
    {
        Ok(antwort) => antwort,
        Err(fehler) => {
            warn!(%fehler, "Projekt-Leser abgebrochen");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Lesen abgebrochen - bitte noch einmal",
            )
                .into_response()
        }
    }
}

/// Die Antwort auf `GET /projekt` — mit dem Ordner als Argument.
///
/// Getrennt, damit ein Test sie in einem eigenen Ordner prüfen kann. `HADES_DATEN`
/// per `set_var` umzubiegen ist prozessweit und fiele nebenherlaufenden Tests in
/// den Rücken.
#[cfg(test)]
fn antwort_lesen(ordner: &Path, name: &str) -> Response {
    antwort_lesen_mit_format(ordner, name, ProjektFormat::Legacy, None, None)
}

/// Ein gelesener kanonischer Stand. `pub(crate)`, weil `server/ws.rs` ihn fuer `seqZeitlinieAktivieren` liest: Der eine
/// Ladeweg mit Schloss, Wiederherstellung und Validierung soll auch der Weg der Ereigniszeitlinie sein — ein zweiter
/// waere eine zweite Wahrheit darueber, was in der Datei steht.
pub(crate) struct KanonischerStand {
    pub(crate) projekt: Project,
    pub(crate) revision: String,
    ursprung: &'static str,
}

impl KanonischerStand {
    /// Dasselbe Dokument als JSON — erst, wenn es jemand verlangt: Den Text brauchen die Antwort auf `GET
    /// …format=kanonisch` und eine Konfliktabsage.
    pub(crate) fn text(&self) -> Result<String, String> {
        ablage::projekt_text(&self.projekt)
    }
}

/// Echte kanonische Masterquelle und CAS-Fassung aus demselben gehaltenen Ladevorgang.
pub(crate) fn lies_masterprojekt_mit_revision_in(
    ordner: &Path,
    name: &str,
    erwartet: &str,
) -> Result<Project, String> {
    let stand = lies_kanonisch_in(ordner, name)?.ok_or("Projektmaster-Datei nicht lesbar")?;
    if stand.revision != erwartet {
        return Err(
            "Projekt wurde inzwischen geändert; vor dem Masterauftrag erneut laden oder sichern"
                .into(),
        );
    }
    Ok(stand.projekt)
}

/// Das kanonische Projekt unter seinem Schloss, als eigene Kopie: Sie teilt die Notenblätter mit dem Modell im
/// Lesespeicher, kostet also Spuren, Bahnen und Erweiterungen, keine Noten.
pub(crate) fn lies_kanonisch_in(
    ordner: &Path,
    name: &str,
) -> Result<Option<KanonischerStand>, String> {
    let Some(pfad) = datei_in(ordner, name) else {
        return Ok(None);
    };
    let schloss = schloss_fuer(&pfad);
    let _wache = schloss.lock().unwrap_or_else(|e| e.into_inner());
    let _prozess_schloss = ablage::acquire_project_lock(&pfad)?;
    let Some(gelesen) = lies_gesperrt(&pfad)? else {
        return Ok(None);
    };
    // Eine Kopie für den Aufrufer.
    let projekt =
        Arc::try_unwrap(gelesen.modell).unwrap_or_else(|geteilt| Project::clone(&geteilt));
    Ok(Some(KanonischerStand {
        projekt,
        revision: gelesen.revision,
        ursprung: gelesen.ursprung,
    }))
}

// `format=raster` ist keine fünfte Route, sondern ein dritter Wert an
// derselben: Es geht um dasselbe Dokument unter demselben Dateipfad, mit demselben
// Token, demselben Schloss und demselben Revisionsvertrag. Eine eigene Route hätte
// all das ein zweites Mal gebraucht — und dann gäbe es zwei Stellen, an denen
// `erwartet` vergessen werden kann.

/// Der Kopf, an dem ein Client die Rastersicht erkennt.
const RASTER_FORMAT: &str = "hades-raster;version=1";

const RASTER_OHNE_MUSTER: &str =
    "muster fehlt - ein Rasterschreiben nennt die Kennung des Musters, auf das es wirkt";
const RASTER_OHNE_TAT: &str = "der Rumpf braucht genau eines: slot (Zellen zurueckschreiben) oder rasten (die freien Noten auf das Raster)";

fn json_raster(rumpf: String, revision: &str) -> Response {
    let mut antwort = json_mit_revision(rumpf, revision);
    antwort.headers_mut().insert(
        axum::http::HeaderName::from_static(FORMAT_KOPF),
        header::HeaderValue::from_static(RASTER_FORMAT),
    );
    antwort
}

/// Ein Sequenzer in der Rastersicht: seine Adresse, seine Kennung, die
/// Kennungen seiner acht Muster in Slotreihenfolge und das Raster selbst.
///
/// Die Kennungsliste ist der Grund, aus dem ein `PUT` überhaupt adressieren kann.
fn raster_eintrag(
    projekt: &Project,
    adresse: &str,
    kennung: &ObjectId,
    zustand: &SequencerState,
) -> Result<serde_json::Value, String> {
    let raster = migration::export_seq(projekt, kennung)?;
    Ok(serde_json::json!({
        "adresse": adresse,
        "kennung": kennung.0,
        "muster": zustand
            .pattern_ids
            .iter()
            .map(|id| id.0.clone())
            .collect::<Vec<_>>(),
        "raster": raster,
    }))
}

/// Alle Sequenzer des Dokuments als Raster — der globale zuerst, dann die
/// Decks in ihrer Adressreihenfolge.
///
/// Ein Deck ohne Sequenzer steht nicht in der Liste: Es hat kein Raster,
/// und ein leerer Eintrag dafür wäre eine Aussage über etwas, das es nicht
/// gibt.
fn raster_sicht(projekt: &Project) -> Result<serde_json::Value, String> {
    let mut sequenzer = Vec::new();
    if let Some(global) = projekt.global_sequencer.as_ref() {
        sequenzer.push(raster_eintrag(
            projekt,
            "global",
            &global.id,
            &global.state,
        )?);
    }
    for deck in &projekt.decks {
        let Some(zustand) = deck.sequencer.as_ref() else {
            continue;
        };
        // Dieselben Buchstaben wie im Pult: Deck 0 ist `a`. `min(15)` ist der
        // Gurt gegen eine Adresse jenseits der sechzehn Kanäle — ein
        // `b'a' + 200` wäre im Debugbau ein Panic.
        let adresse = char::from(b'a' + deck.address.min(15)).to_string();
        sequenzer.push(raster_eintrag(projekt, &adresse, &deck.id, zustand)?);
    }
    Ok(serde_json::json!({ "sequenzer": sequenzer }))
}

fn antwort_raster_lesen(ordner: &Path, name: &str) -> Response {
    match lies_kanonisch_in(ordner, name) {
        Ok(Some(stand)) => match raster_sicht(&stand.projekt)
            .and_then(|sicht| serde_json::to_string(&sicht).map_err(|e| e.to_string()))
        {
            Ok(rumpf) => mit_edit_revision(
                json_raster(rumpf, &stand.revision),
                stand.projekt.edit_revision,
            ),
            Err(grund) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("Rastersicht nicht darstellbar: {grund}"),
            )
                .into_response(),
        },
        Ok(None) => nichts(),
        Err(grund) => (
            platten_status(&grund, StatusCode::UNPROCESSABLE_ENTITY),
            format!("Projekt nicht kanonisch ladbar: {grund}"),
        )
            .into_response(),
    }
}

/// `PUT /projekt?…&format=raster` — eine Tat an einem Muster.
///
/// `{"muster":"<Kennung>","slot":{…}}` schreibt die Zellen zurück (`merge_seq`,
/// freie Noten bleiben stehen); `{"muster":"<Kennung>","rasten":true}` rastet die
/// freien Noten dieses Musters (`snap_free_notes`).
fn antwort_raster_sichern(
    ordner: &Path,
    name: &str,
    rumpf: &str,
    erwartet: Option<&str>,
    sitzung: Option<u32>,
) -> Response {
    let Some(erwartet) = erwartet else {
        return (StatusCode::BAD_REQUEST, OHNE_ERWARTET).into_response();
    };
    let sauber = rumpf.strip_prefix('\u{feff}').unwrap_or(rumpf);
    let wert = match serde_json::from_str::<serde_json::Value>(sauber) {
        Ok(wert @ serde_json::Value::Object(_)) => wert,
        _ => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                "der Rumpf ist kein JSON-Objekt",
            )
                .into_response();
        }
    };
    let Some(muster) = wert
        .get("muster")
        .and_then(serde_json::Value::as_str)
        .filter(|kennung| !kennung.is_empty())
    else {
        return (StatusCode::BAD_REQUEST, RASTER_OHNE_MUSTER).into_response();
    };
    let slot = wert.get("slot").filter(|wert| wert.is_object());
    let rasten = wert
        .get("rasten")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    if slot.is_some() == rasten {
        return (StatusCode::BAD_REQUEST, RASTER_OHNE_TAT).into_response();
    }
    let stand = match lies_kanonisch_in(ordner, name) {
        Ok(Some(stand)) => stand,
        Ok(None) => return nichts(),
        Err(grund) => {
            return (
                platten_status(&grund, StatusCode::UNPROCESSABLE_ENTITY),
                format!("Projekt nicht kanonisch ladbar: {grund}"),
            )
                .into_response();
        }
    };
    // Die Kopie ist für den Bearbeitungsdienst: Auch ein Rasterschreiben bewegt
    // Noten, und auch es soll sich zurücknehmen lassen. Sie kostet eine Projektkopie
    // im Steuerpfad und steht deshalb hier und nicht in `merge_seq`.
    let vorher = stand.projekt.clone();
    let mut projekt = stand.projekt;
    let kennung = ObjectId(muster.to_string());
    let gerechnet = match slot {
        Some(slot) => migration::merge_seq(&mut projekt, &kennung, slot),
        None => migration::snap_free_notes(&mut projekt, &kennung),
    };
    let frei = match gerechnet {
        Ok(frei) => frei,
        Err(grund) => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("Raster nicht schreibbar: {grund}"),
            )
                .into_response();
        }
    };
    erhoehe_geaenderten_klangstand(&vorher, &mut projekt);
    match schreibe_kanonisch_geprueft_in(ordner, name, &projekt, Some(erwartet)) {
        Ok(revision) => {
            info!(name, muster, frei, %revision, "Rasterslot gesichert");
            melde_geschrieben(name, "raster", &revision, sitzung);
            let bearbeitung =
                merke_bearbeitung(name, sitzung, Some(&vorher), Some(&projekt), &revision);
            let rumpf = serde_json::json!({
                "revision": revision,
                "muster": muster,
                "freieNoten": frei,
                // Die Rastersicht sagt mit demselben Wort wie die kanonische, ob der Schritt
                // rücknehmbar ist.
                "bearbeitung": bearbeitung,
            })
            .to_string();
            mit_edit_revision(json_raster(rumpf, &revision), projekt.edit_revision)
        }
        Err(SchreibFehler::Konflikt { revision, inhalt }) => {
            info!(name, ?revision, "Rasterslot nicht gesichert - Konflikt");
            let rumpf = serde_json::json!({
                "konflikt": true,
                "revision": revision,
                "inhalt": inhalt,
            })
            .to_string();
            (StatusCode::CONFLICT, json(rumpf)).into_response()
        }
        Err(SchreibFehler::Variante(write)) => favoriten::response(*write, sitzung),
        Err(SchreibFehler::NameVerboten) => nichts(),
        Err(SchreibFehler::Platte(grund)) => {
            error!(name, %grund, "Rasterslot nicht gesichert");
            (
                platten_status(&grund, StatusCode::INTERNAL_SERVER_ERROR),
                grund,
            )
                .into_response()
        }
    }
}

// ── Musikalisches Timing

/// Der Kopf, an dem ein Client die Timing-Antwort erkennt.
const TIMING_FORMAT: &str = "hades-timing;version=1";

const TIMING_OHNE_MUSTER: &str = "der Rumpf braucht muster: die Kennung des Musters";

/// Eine Antwort an eine KI ist ein Kontextfenster. Ein Muster mit tausend
/// Noten füllte es, ohne dass die tausendste noch gelesen würde — darum
/// steht hier eine Grenze und daneben `gekuerzt`. Die Zahl `bewegt` bleibt
/// davon unberührt: Sie zählt alles, auch das Ungenannte.
const TIMING_VORSCHAU_MAX: usize = 256;

/// Was sich an den Noten eines Musters geändert hätte.
///
/// Genannt werden nur die bewegten Noten: Eine Liste, in der 900 von 1000
/// Zeilen „unverändert" sagen, ist keine Antwort auf die Frage „was tut das".
/// Die Zahlen sind ganze Ticks (960 je Viertel); eine Note, die nur um
/// Subticks gerückt ist, steht darum mit zwei gleichen Zahlen da — sie *ist*
/// auf den ganzen Tick gezogen worden.
fn timing_vorschau(
    vorher: &Project,
    nachher: &Project,
    muster: &ObjectId,
) -> (Vec<serde_json::Value>, bool) {
    let alt: HashMap<&str, (i64, u32, i64, u32)> = vorher
        .patterns
        .iter()
        .find(|p| &p.id == muster)
        .map(|p| {
            p.notes
                .iter()
                .map(|n| {
                    (
                        n.id.0.as_str(),
                        (
                            n.start.tick,
                            n.start.sub_tick,
                            n.duration.tick,
                            n.duration.sub_tick,
                        ),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let Some(neu) = nachher.patterns.iter().find(|p| &p.id == muster) else {
        return (Vec::new(), false);
    };
    let mut noten = Vec::new();
    let mut gekuerzt = false;
    for note in &neu.notes {
        let Some(&(start, start_sub, dauer, dauer_sub)) = alt.get(note.id.0.as_str()) else {
            continue;
        };
        if start == note.start.tick
            && start_sub == note.start.sub_tick
            && dauer == note.duration.tick
            && dauer_sub == note.duration.sub_tick
        {
            continue;
        }
        if noten.len() == TIMING_VORSCHAU_MAX {
            gekuerzt = true;
            break;
        }
        noten.push(serde_json::json!({
            "note": note.id.0,
            "tonhoehe": note.pitch,
            "startVorher": start,
            "startNachher": note.start.tick,
            "dauerVorher": dauer,
            "dauerNachher": note.duration.tick,
        }));
    }
    (noten, gekuerzt)
}

fn json_timing(rumpf: String, revision: &str) -> Response {
    let mut antwort = json_mit_revision(rumpf, revision);
    antwort.headers_mut().insert(
        axum::http::HeaderName::from_static(FORMAT_KOPF),
        header::HeaderValue::from_static(TIMING_FORMAT),
    );
    antwort
}

/// `PUT /projekt?…&format=timing&erwartet=…` — eine Quantisierung an
/// einem Muster.
///
/// ```json
/// {"muster":"<Kennung>","start":{"nenner":8},"staerke":100,"swing":50,
///  "humanizeTicks":0,"seed":0}
/// ```
///
/// Der Ablauf ist Zeile für Zeile der der Rastersicht: lesen, rechnen, schreiben,
/// danach dem Bearbeitungsdienst melden. Genau deshalb ist der Schritt
/// rücknehmbar.
fn antwort_timing_sichern(
    ordner: &Path,
    name: &str,
    rumpf: &str,
    erwartet: Option<&str>,
    sitzung: Option<u32>,
) -> Response {
    let sauber = rumpf.strip_prefix('\u{feff}').unwrap_or(rumpf);
    let wert = match serde_json::from_str::<serde_json::Value>(sauber) {
        Ok(wert @ serde_json::Value::Object(_)) => wert,
        _ => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                "der Rumpf ist kein JSON-Objekt",
            )
                .into_response();
        }
    };
    let vorschau = wert
        .get("vorschau")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let erwartet = match erwartet {
        Some(erwartet) => Some(erwartet),
        None if vorschau => None,
        None => return (StatusCode::BAD_REQUEST, OHNE_ERWARTET).into_response(),
    };
    let Some(muster) = wert
        .get("muster")
        .and_then(serde_json::Value::as_str)
        .filter(|kennung| !kennung.is_empty())
        .map(str::to_owned)
    else {
        return (StatusCode::BAD_REQUEST, TIMING_OHNE_MUSTER).into_response();
    };
    // Das Muster steht nicht im Wunsch: Es ist die Adresse der Tat, nicht einer
    // ihrer Parameter. `deny_unknown_fields` wiese es sonst ab.
    let mut ohne_muster = wert.clone();
    if let Some(objekt) = ohne_muster.as_object_mut() {
        objekt.remove("muster");
        objekt.remove("vorschau");
    }
    let wunsch: timing::Quantisierungswunsch = match serde_json::from_value(ohne_muster) {
        Ok(wunsch) => wunsch,
        Err(grund) => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("Quantisierung nicht lesbar: {grund}"),
            )
                .into_response();
        }
    };
    let stand = match lies_kanonisch_in(ordner, name) {
        Ok(Some(stand)) => stand,
        Ok(None) => return nichts(),
        Err(grund) => {
            return (
                platten_status(&grund, StatusCode::UNPROCESSABLE_ENTITY),
                format!("Projekt nicht kanonisch ladbar: {grund}"),
            )
                .into_response();
        }
    };
    let revision_gelesen = stand.revision.clone();
    let vorher = stand.projekt.clone();
    let mut projekt = stand.projekt;
    let kennung = ObjectId(muster.clone());
    let bewegt = match timing::quantisiere_muster(&mut projekt, &kennung, &wunsch) {
        Ok(bewegt) => bewegt,
        Err(grund) => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("Quantisierung nicht moeglich: {grund}"),
            )
                .into_response();
        }
    };
    if vorschau {
        let (noten, gekuerzt) = timing_vorschau(&vorher, &projekt, &kennung);
        info!(name, muster, bewegt, "Quantisierung nur vorgerechnet");
        let rumpf = serde_json::json!({
            "vorschau": true,
            "revision": revision_gelesen,
            "muster": muster,
            "bewegt": bewegt,
            "noten": noten,
            "gekuerzt": gekuerzt,
        })
        .to_string();
        return mit_edit_revision(json_timing(rumpf, &revision_gelesen), vorher.edit_revision);
    }
    erhoehe_geaenderten_klangstand(&vorher, &mut projekt);
    match schreibe_kanonisch_geprueft_in(ordner, name, &projekt, erwartet) {
        Ok(revision) => {
            info!(name, muster, bewegt, %revision, "Muster quantisiert");
            // Als `kanonisch` gemeldet — dieselbe Überlegung wie beim Bearbeitungsdienst:
            // Es *ist* ein kanonisches Schreiben, und jede Oberfläche, die auf
            // `projektGeschrieben` hört, soll danach dasselbe tun wie nach jedem anderen. Ein
            // neuer Wert im Ereignis wäre eine Unterscheidung ohne Unterschied.
            melde_geschrieben(name, "kanonisch", &revision, sitzung);
            // Die Marke sagt, wie viele Noten die Tat bewegt hat.
            let titel = if bewegt == 1 {
                "1 Note quantisiert".to_string()
            } else {
                format!("{bewegt} Noten quantisiert")
            };
            let bearbeitung = merke_bearbeitung_mit_titel(
                name,
                sitzung,
                Some(&vorher),
                Some(&projekt),
                &revision,
                Some(&titel),
            );
            let rumpf = serde_json::json!({
                "revision": revision,
                "muster": muster,
                "bewegt": bewegt,
                "bearbeitung": bearbeitung,
            })
            .to_string();
            mit_edit_revision(json_timing(rumpf, &revision), projekt.edit_revision)
        }
        Err(SchreibFehler::Konflikt { revision, inhalt }) => {
            info!(name, ?revision, "Muster nicht quantisiert - Konflikt");
            let rumpf = serde_json::json!({
                "konflikt": true,
                "revision": revision,
                "inhalt": inhalt,
            })
            .to_string();
            (StatusCode::CONFLICT, json(rumpf)).into_response()
        }
        Err(SchreibFehler::Variante(write)) => favoriten::response(*write, sitzung),
        Err(SchreibFehler::NameVerboten) => nichts(),
        Err(SchreibFehler::Platte(grund)) => {
            error!(name, %grund, "Quantisierung nicht geschrieben");
            (
                platten_status(&grund, StatusCode::INTERNAL_SERVER_ERROR),
                grund,
            )
                .into_response()
        }
    }
}

// ── Automation und Freeze

/// Der Kopf, an dem ein Client die Automationssicht erkennt.
const AUTOMATION_FORMAT: &str = "hades-automation;version=1";

fn json_automation(rumpf: String, revision: &str) -> Response {
    let mut antwort = json_mit_revision(rumpf, revision);
    antwort.headers_mut().insert(
        axum::http::HeaderName::from_static(FORMAT_KOPF),
        header::HeaderValue::from_static(AUTOMATION_FORMAT),
    );
    antwort
}

/// Aus einer Taktposition wird musikalische Zeit.
///
/// Vier Viertel je Takt — dieselbe Zahl wie `SCHLAEGE_JE_TAKT` im Schnitt
/// und `SCHLAEGE_JE_TAKT` in `ui/js/schnitt-modell.js`. Sie steht hier
/// nicht noch einmal als Konstante, sondern wird von dort geholt.
fn takt_zu_zeit(takt: f64) -> crate::projekt::MusicalTime {
    crate::projekt::MusicalTime::from_quarters(takt * crate::schnitt::SCHLAEGE_JE_TAKT)
        .unwrap_or(crate::projekt::MusicalTime::ZERO)
}

/// `GET /projekt?…&format=automation&takt=…` — die Spuren mit ihrer
/// sichtbaren Zuständigkeit und ihrem Wert an dieser Stelle.
fn antwort_automation_lesen(ordner: &Path, name: &str, takt: f64) -> Response {
    use crate::projekt::automation;
    let stand = match lies_kanonisch_in(ordner, name) {
        Ok(Some(stand)) => stand,
        Ok(None) => return nichts(),
        Err(grund) => {
            return (
                platten_status(&grund, StatusCode::UNPROCESSABLE_ENTITY),
                format!("Projekt nicht kanonisch ladbar: {grund}"),
            )
                .into_response();
        }
    };
    let at = takt_zu_zeit(takt);
    let spuren: Vec<serde_json::Value> = stand
        .projekt
        .automation
        .iter()
        .map(|lane| {
            serde_json::json!({
                "id": lane.id.0,
                "ziel": lane.target_id.0,
                "parameter": lane.parameter,
                "an": lane.enabled,
                "modus": modus_wort(lane.mode),
                // Gelesen ist immer das Arrangement zuständig. Eine Hand am Regler gibt es nur
                // in einer laufenden Sitzung; eine Datei kennt sie nicht.
                "zustaendigkeit": automation::Zustaendigkeit::Arrangement.wort(),
                "punkte": lane.points.len(),
                "wert": automation::wert_der_lane(lane, at),
            })
        })
        .collect();
    let rumpf = serde_json::json!({
        "revision": stand.revision,
        "takt": takt,
        "spuren": spuren,
    })
    .to_string();
    mit_edit_revision(
        json_automation(rumpf, &stand.revision),
        stand.projekt.edit_revision,
    )
}

fn modus_wort(modus: crate::projekt::AutomationMode) -> &'static str {
    use crate::projekt::AutomationMode as M;
    match modus {
        M::Read => "read",
        M::Touch => "touch",
        M::Latch => "latch",
        M::Write => "write",
    }
}

fn modus_aus_wort(wort: &str) -> Option<crate::projekt::AutomationMode> {
    use crate::projekt::AutomationMode as M;
    match wort {
        "read" => Some(M::Read),
        "touch" => Some(M::Touch),
        "latch" => Some(M::Latch),
        "write" => Some(M::Write),
        _ => None,
    }
}

/// Eine gefahrene Aufzeichnung, so wie sie auf der Leitung steht.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Aufzeichnungswunsch {
    /// Die Kennung der Automationsspur.
    spur: String,
    /// `read`, `touch`, `latch` oder `write`.
    modus: String,
    /// Die gefahrenen Stellen, in Takten und Werten.
    #[serde(default)]
    punkte: Vec<Aufzeichnungspunkt>,
    /// Wo der Finger losgelassen hat. Fehlt er, gilt der Lauf als beendet
    /// (Transportstopp) — Latch und Write kehren dann zurück, Touch hat es
    /// schon beim Loslassen getan.
    #[serde(default)]
    loslassen_takt: Option<f64>,
    /// Bis wohin der Transport gelaufen ist. Nur Write und Latch brauchen
    /// ihn: Ihre Spanne reicht weiter als die letzte Bewegung.
    #[serde(default)]
    bis_takt: Option<f64>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Aufzeichnungspunkt {
    takt: f64,
    wert: f64,
}

/// `PUT /projekt?…&format=automation&erwartet=…` — eine Fahrt an
/// einer Spur.
///
/// Derselbe Ablauf wie bei `format=timing`: lesen, rechnen, schreiben, danach
/// dem Bearbeitungsdienst melden.
fn antwort_automation_sichern(
    ordner: &Path,
    name: &str,
    rumpf: &str,
    erwartet: Option<&str>,
    sitzung: Option<u32>,
) -> Response {
    use crate::projekt::automation::Aufzeichner;
    let Some(erwartet) = erwartet else {
        return (StatusCode::BAD_REQUEST, OHNE_ERWARTET).into_response();
    };
    let sauber = rumpf.strip_prefix('\u{feff}').unwrap_or(rumpf);
    let wunsch: Aufzeichnungswunsch = match serde_json::from_str(sauber) {
        Ok(wunsch) => wunsch,
        Err(grund) => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("Aufzeichnung nicht lesbar: {grund}"),
            )
                .into_response();
        }
    };
    let Some(modus) = modus_aus_wort(&wunsch.modus) else {
        return (
            StatusCode::BAD_REQUEST,
            "modus muss read, touch, latch oder write sein",
        )
            .into_response();
    };
    let stand = match lies_kanonisch_in(ordner, name) {
        Ok(Some(stand)) => stand,
        Ok(None) => return nichts(),
        Err(grund) => {
            return (
                platten_status(&grund, StatusCode::UNPROCESSABLE_ENTITY),
                format!("Projekt nicht kanonisch ladbar: {grund}"),
            )
                .into_response();
        }
    };
    let vorher = stand.projekt.clone();
    let mut projekt = stand.projekt;
    let kennung = ObjectId(wunsch.spur.clone());
    let Some(index) = projekt.automation.iter().position(|l| l.id == kennung) else {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("die Automationsspur {} gibt es nicht", wunsch.spur),
        )
            .into_response();
    };

    let mut aufzeichner = Aufzeichner::neu(modus);
    for (n, punkt) in wunsch.punkte.iter().enumerate() {
        let at = takt_zu_zeit(punkt.takt);
        if n == 0 {
            aufzeichner.beruehre(at, punkt.wert);
        } else {
            aufzeichner.aendere(at, punkt.wert);
        }
    }
    if let Some(takt) = wunsch.loslassen_takt {
        aufzeichner.loslassen(takt_zu_zeit(takt));
    }
    if let Some(takt) = wunsch.bis_takt {
        aufzeichner.zeit(takt_zu_zeit(takt));
    }
    let offen = wunsch.loslassen_takt.is_some() && wunsch.bis_takt.is_none();
    if !offen {
        aufzeichner.transport_stop();
    }

    let neue_punkte = aufzeichner.punkte_fuer(&projekt.automation[index]);
    let geschrieben = aufzeichner.hat_aufnahme();
    projekt.automation[index].points = neue_punkte;
    projekt.automation[index].mode = aufzeichner.modus();
    if let Err(grund) = fx_bahnen_bei_freeze_unveraendert(&vorher, &projekt) {
        return (StatusCode::UNPROCESSABLE_ENTITY, grund).into_response();
    }
    if let Err(grund) = projekt.validate() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("die Aufzeichnung ergibt kein gueltiges Projekt: {grund}"),
        )
            .into_response();
    }

    erhoehe_geaenderten_klangstand(&vorher, &mut projekt);
    match schreibe_kanonisch_geprueft_in(ordner, name, &projekt, Some(erwartet)) {
        Ok(revision) => {
            let punkte = projekt.automation[index].points.len();
            info!(name, spur = %wunsch.spur, punkte, %revision, "Automation aufgezeichnet");
            melde_geschrieben(name, "kanonisch", &revision, sitzung);
            let bearbeitung =
                merke_bearbeitung(name, sitzung, Some(&vorher), Some(&projekt), &revision);
            let rumpf = serde_json::json!({
                "revision": revision,
                "spur": wunsch.spur,
                "modus": modus_wort(aufzeichner.modus()),
                "zustaendigkeit": aufzeichner.zustaendigkeit().wort(),
                "punkte": punkte,
                "geschrieben": geschrieben,
                "bearbeitung": bearbeitung,
            })
            .to_string();
            mit_edit_revision(json_automation(rumpf, &revision), projekt.edit_revision)
        }
        Err(SchreibFehler::Konflikt { revision, inhalt }) => {
            info!(name, ?revision, "Automation nicht geschrieben - Konflikt");
            let rumpf = serde_json::json!({
                "konflikt": true,
                "revision": revision,
                "inhalt": inhalt,
            })
            .to_string();
            (StatusCode::CONFLICT, json(rumpf)).into_response()
        }
        Err(SchreibFehler::Variante(write)) => favoriten::response(*write, sitzung),
        Err(SchreibFehler::NameVerboten) => nichts(),
        Err(SchreibFehler::Platte(grund)) => {
            error!(name, %grund, "Automation nicht geschrieben");
            (
                platten_status(&grund, StatusCode::INTERNAL_SERVER_ERROR),
                grund,
            )
                .into_response()
        }
    }
}

/// Eine Freeze-Spur traegt ihre Automation im Stem. Bestehende FX-Bahnen
/// muessen im Dokument fuer Auftauen/Restore erhalten bleiben; neue oder
/// veraenderte Bahnen auf einem schon eingefrorenen Ziel sind gesperrt.
fn fx_bahnen_bei_freeze_unveraendert(vorher: &Project, nachher: &Project) -> Result<(), String> {
    for alt in vorher
        .automation
        .iter()
        .filter(|lane| lane.effect_id.is_some())
    {
        let neu = nachher.automation.iter().find(|lane| lane.id == alt.id);
        let freeze = crate::schnitt::ist_eingefroren(vorher, &alt.target_id)
            || crate::schnitt::ist_eingefroren(nachher, &alt.target_id);
        if freeze && neu != Some(alt) {
            return Err(format!(
                "FX-Automation auf eingefrorener Spur {} ist gesperrt; erst auftauen",
                alt.target_id.0
            ));
        }
    }
    for neu in nachher
        .automation
        .iter()
        .filter(|lane| lane.effect_id.is_some())
    {
        let alt = vorher.automation.iter().find(|lane| lane.id == neu.id);
        let freeze = crate::schnitt::ist_eingefroren(vorher, &neu.target_id)
            || crate::schnitt::ist_eingefroren(nachher, &neu.target_id);
        if freeze && alt != Some(neu) {
            return Err(format!(
                "FX-Automation auf eingefrorener Spur {} ist gesperrt; erst auftauen",
                neu.target_id.0
            ));
        }
    }
    Ok(())
}

/// Effekte auf einer Freeze-Spur sind im gerenderten Stem enthalten. Der
/// kanonische Schreibweg darf ihre Liste deshalb nur nach dem Auftauen aendern;
/// unveraenderte Listen bleiben fuer Restore, Freeze/Unfreeze und Undo lesbar.
fn fx_effekte_bei_freeze_unveraendert(vorher: &Project, nachher: &Project) -> Result<(), String> {
    for alt in &vorher.tracks {
        let Some(neu) = nachher.tracks.iter().find(|track| track.id == alt.id) else {
            // Eine ganze Spur samt Freeze-Stem darf entfernt werden.
            continue;
        };
        let freeze = crate::schnitt::ist_eingefroren(vorher, &alt.id)
            || crate::schnitt::ist_eingefroren(nachher, &alt.id);
        if freeze && alt.channel.effects != neu.channel.effects {
            return Err(format!(
                "Effekte auf eingefrorener Spur {} sind gesperrt; erst auftauen",
                alt.id.0
            ));
        }
    }
    for neu in &nachher.tracks {
        if vorher.tracks.iter().any(|track| track.id == neu.id) {
            continue;
        }
        if !neu.channel.effects.is_empty() && crate::schnitt::ist_eingefroren(nachher, &neu.id) {
            return Err(format!(
                "Effekte auf neu angelegter eingefrorener Spur {} sind gesperrt; erst auftauen",
                neu.id.0
            ));
        }
    }
    Ok(())
}

/// Einfrieren oder Auftauen einer Spur, so wie es auf der Leitung steht.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Freezewunsch {
    /// Die Kennung der Spur.
    spur: String,
    /// `einfrieren` oder `auftauen`.
    aktion: String,
    /// Die schon gerenderte Datei — nur beim Einfrieren.
    #[serde(default)]
    datei: Option<String>,
    /// Ihre Dauer in Sekunden — nur beim Einfrieren.
    #[serde(default)]
    dauer_s: f64,
    #[serde(default)]
    render_herkunft: Option<crate::ressourcen::renderherkunft::Renderherkunft>,
}

/// `PUT /projekt?…&format=freeze&erwartet=…` — eine Spur einfrieren oder
/// auftauen.
///
/// Gerendert wird hier nichts. Die Datei kommt vom Stem-Export
/// (`schnittRendern` mit `stems`), der schon alles kann; diese Route macht sie nur
/// am Dokument fest.
fn antwort_freeze_sichern(
    ordner: &Path,
    name: &str,
    rumpf: &str,
    erwartet: Option<&str>,
    sitzung: Option<u32>,
) -> Response {
    let Some(erwartet) = erwartet else {
        return (StatusCode::BAD_REQUEST, OHNE_ERWARTET).into_response();
    };
    let sauber = rumpf.strip_prefix('\u{feff}').unwrap_or(rumpf);
    let wunsch: Freezewunsch = match serde_json::from_str(sauber) {
        Ok(wunsch) => wunsch,
        Err(grund) => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("Freeze-Wunsch nicht lesbar: {grund}"),
            )
                .into_response();
        }
    };
    let stand = match lies_kanonisch_in(ordner, name) {
        Ok(Some(stand)) => stand,
        Ok(None) => return nichts(),
        Err(grund) => {
            return (
                platten_status(&grund, StatusCode::UNPROCESSABLE_ENTITY),
                format!("Projekt nicht kanonisch ladbar: {grund}"),
            )
                .into_response();
        }
    };
    let vorher = stand.projekt.clone();
    let mut projekt = stand.projekt;
    let spur = ObjectId(wunsch.spur.clone());
    let ergebnis = match wunsch.aktion.as_str() {
        "einfrieren" => {
            let Some(datei) = wunsch.datei.as_deref().filter(|d| !d.is_empty()) else {
                return (
                    StatusCode::BAD_REQUEST,
                    "einfrieren braucht datei: die schon gerenderte Spurdatei",
                )
                    .into_response();
            };
            if let Some(h) = &wunsch.render_herkunft
                && let Err(e) = herkunft::freeze_beleg(
                    h,
                    &projekt,
                    name,
                    &stand.revision,
                    &spur,
                    Path::new(datei),
                )
            {
                return (StatusCode::UNPROCESSABLE_ENTITY, e).into_response();
            }
            crate::schnitt::einfrieren(&mut projekt, &spur, Path::new(datei), wunsch.dauer_s).map(
                |id| {
                    if let Some(h) = &wunsch.render_herkunft
                        && let Some(q) = projekt.sources.iter_mut().find(|q| q.id == id)
                    {
                        match &mut q.origin {
                            crate::projekt::SourceOrigin::Derived { parameters, .. }
                            | crate::projekt::SourceOrigin::Generated { parameters, .. } => {
                                parameters.insert(
                                    crate::ressourcen::renderherkunft::PARAMETER.into(),
                                    serde_json::json!(h),
                                );
                            }
                            _ => {}
                        }
                    }
                },
            )
        }
        "auftauen" => crate::schnitt::auftauen(&mut projekt, &spur),
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                "aktion muss einfrieren oder auftauen sein",
            )
                .into_response();
        }
    };
    if let Err(grund) = ergebnis {
        return (StatusCode::UNPROCESSABLE_ENTITY, grund.to_string()).into_response();
    }
    if let Err(grund) = projekt.validate() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("das Ergebnis ist kein gueltiges Projekt: {grund}"),
        )
            .into_response();
    }
    let eingefroren = crate::schnitt::ist_eingefroren(&projekt, &spur);

    erhoehe_geaenderten_klangstand(&vorher, &mut projekt);
    match schreibe_kanonisch_geprueft_in(ordner, name, &projekt, Some(erwartet)) {
        Ok(revision) => {
            info!(name, spur = %wunsch.spur, eingefroren, %revision, "Spur eingefroren/aufgetaut");
            melde_geschrieben(name, "kanonisch", &revision, sitzung);
            // Der Schritt ist ein gewöhnlicher Rückgängig-Schritt und hat seinen Satz als
            // Marke; das Auftauen bleibt als eigene Tat daneben bestehen.
            let spurname = projekt
                .tracks
                .iter()
                .find(|t| t.id == spur)
                .map_or("", |t| t.name.as_str());
            let titel = if spurname.is_empty() {
                format!(
                    "Spur {}",
                    if eingefroren {
                        "eingefroren"
                    } else {
                        "aufgetaut"
                    }
                )
            } else {
                format!(
                    "Spur „{spurname}“ {}",
                    if eingefroren {
                        "eingefroren"
                    } else {
                        "aufgetaut"
                    }
                )
            };
            let bearbeitung = merke_bearbeitung_mit_titel(
                name,
                sitzung,
                Some(&vorher),
                Some(&projekt),
                &revision,
                Some(&titel),
            );
            let rumpf = serde_json::json!({
                "revision": revision,
                "spur": wunsch.spur,
                "eingefroren": eingefroren,
                "bearbeitung": bearbeitung,
            })
            .to_string();
            mit_edit_revision(json_automation(rumpf, &revision), projekt.edit_revision)
        }
        Err(SchreibFehler::Konflikt { revision, inhalt }) => {
            let rumpf = serde_json::json!({
                "konflikt": true,
                "revision": revision,
                "inhalt": inhalt,
            })
            .to_string();
            (StatusCode::CONFLICT, json(rumpf)).into_response()
        }
        Err(SchreibFehler::Variante(write)) => favoriten::response(*write, sitzung),
        Err(SchreibFehler::NameVerboten) => nichts(),
        Err(SchreibFehler::Platte(grund)) => {
            error!(name, %grund, "Freeze nicht geschrieben");
            (
                platten_status(&grund, StatusCode::INTERNAL_SERVER_ERROR),
                grund,
            )
                .into_response()
        }
    }
}

// ── Der Bearbeitungsdienst
//
// Der Dienst liegt in `projekt::bearbeitung` und hält kein Projekt. Er hält
// die Historie; die Wahrheit bleibt die Datei.

/// Der Kopf, an dem ein Client die Bearbeitungssicht erkennt.
const BEARBEITUNG_FORMAT: &str = "hades-bearbeitung;version=1";

const BEARBEITUNG_OHNE_TAT: &str = "der Rumpf braucht tat: rueckgaengig oder wiederholen";

fn json_bearbeitung(rumpf: String, revision: &str) -> Response {
    let mut antwort = json_mit_revision(rumpf, revision);
    antwort.headers_mut().insert(
        axum::http::HeaderName::from_static(FORMAT_KOPF),
        header::HeaderValue::from_static(BEARBEITUNG_FORMAT),
    );
    antwort
}

/// Die Tiefe der Historie als JSON-Felder — dieselben Namen in jeder
/// Antwort dieser Sicht, damit die Oberfläche eine Stelle zum Lesen hat.
fn bearbeitung_stand(stand: &bearbeitung::HistoryStats) -> serde_json::Value {
    serde_json::json!({
        "rueckgaengig": stand.undo_groups,
        "wiederholen": stand.redo_groups,
        "bytes": stand.used_bytes,
        "budgetBytes": stand.budget_bytes,
        "marke": stand.undo_label,
        "markeVor": stand.redo_label,
    })
}

/// Dieselbe Tiefe mit der Liste der Schritte: `verlauf` nennt sie chronologisch
/// — erst die gültigen, aelteste zuerst, dann die zurückgenommenen in der
/// Reihenfolge, in der sie wieder vorgefahren würden. Jeder Eintrag trägt seine
/// laufende Nummer (`nr`), die Marke, die Art und den Zustand (`gilt` oder
/// `zurueckgenommen`).
///
/// Die Liste steht nur dort, wo die Oberfläche sie zeichnet — im `GET` und in
/// der Antwort auf ein Zurücknehmen oder Wiederholen —, nicht in jeder
/// Quittung eines Schreibens: Bei einer Bahn, die mit jedem Punkt schreibt,
/// wäre sie hundert Einträge Rauschen je Antwort.
fn bearbeitung_verlauf(stand: &bearbeitung::HistoryStats) -> serde_json::Value {
    let mut rumpf = bearbeitung_stand(stand);
    // Die Nummern zählen ab dem ältesten genannten Schritt; sind ältere
    // gekürzt, beginnt die Zählung bei der Zahl der gekürzten + 1.
    let gekuerzt = stand.undo_groups.saturating_sub(stand.undo_steps.len());
    let mut liste = Vec::new();
    for (i, schritt) in stand.undo_steps.iter().enumerate() {
        liste.push(serde_json::json!({
            "nr": gekuerzt + i + 1,
            "marke": schritt.label,
            "art": schritt.kind,
            "zustand": "gilt",
        }));
    }
    let erste_zurueck = stand.undo_groups + 1;
    for (i, schritt) in stand.redo_steps.iter().enumerate() {
        liste.push(serde_json::json!({
            "nr": erste_zurueck + i,
            "marke": schritt.label,
            "art": schritt.kind,
            "zustand": "zurueckgenommen",
        }));
    }
    rumpf["verlauf"] = serde_json::Value::Array(liste);
    rumpf
}

/// `GET /projekt?…&format=bearbeitung` — wie viel liegt zum Zurücknehmen da.
///
/// Die Revision steht dabei, und zwar dieselbe, die `format=kanonisch`
/// liefert: Der Client braucht sie für das `erwartet` des nächsten Schritts,
/// und ein zweiter Weg an dieselbe Zahl wäre eine zweite Wahrheit.
fn antwort_bearbeitung_lesen(
    ordner: &Path,
    name: &str,
    sitzung: Option<u32>,
    seit: Option<&(u64, String)>,
) -> Response {
    let KanonischerStand {
        projekt, revision, ..
    } = match lies_kanonisch_in(ordner, name) {
        Ok(Some(stand)) => stand,
        Ok(None) => return nichts(),
        Err(grund) => {
            return (
                platten_status(&grund, StatusCode::UNPROCESSABLE_ENTITY),
                format!("Projekt nicht kanonisch ladbar: {grund}"),
            )
                .into_response();
        }
    };
    let mut rumpf = bearbeitung_verlauf(&bearbeitung::stats(name, sitzung));
    rumpf["revision"] = serde_json::Value::String(revision.clone());
    let aenderung = seit.and_then(|(nummer, dort)| {
        let alt = bearbeitung::stand_dort(name, *nummer, &projekt, &revision)?;
        crate::projekt::aenderung::als_json(&alt, &projekt, dort, &revision).ok()
    });
    let rumpf = match aenderung {
        Some(roh) => verlauf::mit_rohfeld(rumpf.to_string(), "aenderung", &roh),
        None => rumpf.to_string(),
    };
    mit_edit_revision(json_bearbeitung(rumpf, &revision), projekt.edit_revision)
}

/// Die Absage des Dienstes als Antwort — mit Code, damit die Oberfläche
/// keinen Text deuten muss.
///
/// 409 für jeden Konflikt — der Stand der Datei (`revisionConflict`) und
/// ein Objekt, das jemand anders verändert hat (`objectChanged`); alles
/// andere ist 422.
fn bearbeitung_absage(fehler: &bearbeitung::EditError) -> Response {
    let rumpf = serde_json::to_string(fehler).unwrap_or_else(|_| "{}".into());
    let lage = if matches!(
        fehler.code,
        bearbeitung::EditErrorCode::RevisionConflict | bearbeitung::EditErrorCode::ObjectChanged
    ) {
        StatusCode::CONFLICT
    } else {
        StatusCode::UNPROCESSABLE_ENTITY
    };
    (lage, json(rumpf)).into_response()
}

/// `PUT /projekt?…&format=bearbeitung`: welche Tat, und wer sie rechnet.
///
/// Jede geht denselben Weg — lesen, rechnen, schreiben, im Verlauf merken — und steht in ihrer eigenen Funktion.
fn antwort_bearbeitung_sichern(
    ordner: &Path,
    name: &str,
    rumpf: &str,
    erwartet: Option<&str>,
    sitzung: Option<u32>,
) -> Response {
    let Some(erwartet) = erwartet else {
        return (StatusCode::BAD_REQUEST, OHNE_ERWARTET).into_response();
    };
    let sauber = rumpf.strip_prefix('\u{feff}').unwrap_or(rumpf);
    let wert = match serde_json::from_str::<serde_json::Value>(sauber) {
        Ok(wert @ serde_json::Value::Object(_)) => wert,
        _ => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                "der Rumpf ist kein JSON-Objekt",
            )
                .into_response();
        }
    };
    use bearbeitung::Direction::{Redo, Undo};
    match wert.get("tat").and_then(serde_json::Value::as_str) {
        Some("projektTransaktion") => {
            transaktionen::respond(ordner, name, &wert, erwartet, sitzung)
        }
        Some("rueckgaengig") => verlauf::fahren(ordner, name, Undo, erwartet, sitzung),
        Some("wiederholen") => verlauf::fahren(ordner, name, Redo, erwartet, sitzung),
        // Die Musterwahl hinterher sichern: kein Schritt, keine Neuplanung.
        Some(wahl_tat::TAT) => wahl_tat::sichern(ordner, name, &wert, erwartet, sitzung),
        // Die Kette mit Namen und Pausen: ein Schritt, und eine folgende Zeitlinie plant neu.
        Some(ketten_tat::TAT) => ketten_tat::sichern(ordner, name, &wert, erwartet, sitzung),
        Some(stand_tat::TAT) => stand_tat::sichern(ordner, name, &wert, erwartet, sitzung),
        // `notenAendern`: einzelne Noten statt der ganzen Liste.
        Some(
            "notenSetzen" | "notenAendern" | "musterSchwung" | "musterWurf" | "musterEntkoppeln",
        ) => antwort_noten_sichern(ordner, name, &wert, erwartet, sitzung),
        Some(tat)
            if STRUKTUR_TATEN.contains(&tat)
                || bearbeitung::Strukturwunsch::ist_schnitt_tat(tat) =>
        {
            antwort_struktur_sichern(ordner, name, &wert, erwartet, sitzung)
        }
        Some(tat) if PEGEL_TATEN.contains(&tat) => {
            antwort_pegel_sichern(ordner, name, &wert, erwartet, sitzung)
        }
        // Die Gerätetaten: Die Rechnung steht in `projekt::geraete`.
        Some(tat) if geraet_taten::ist_geraet_tat(tat) => {
            geraet_taten::sichern(ordner, name, &wert, erwartet, sitzung)
        }
        _ => (StatusCode::BAD_REQUEST, BEARBEITUNG_OHNE_TAT).into_response(),
    }
}

/// Die Strukturtaten — dieselbe Liste wie in `struktur_wunsch`, damit ein
/// unbekanntes Wort die allgemeine Absage bekommt.
const STRUKTUR_TATEN: [&str; 11] = [
    "seqAbschnitt",
    "zeitEntfernen",
    "gruppieren",
    "aufloesen",
    "verknuepfen",
    "kopieren",
    "entkoppeln",
    "trimmen",
    "verschieben",
    "patternAblegen",
    "patternTeilen",
];

/// Die Pegeltaten — dieselbe Liste wie in `pegel_wunsch`, damit ein unbekanntes
/// Wort die allgemeine Absage bekommt.
const PEGEL_TATEN: [&str; 4] = ["pegel", "polaritaet", "zeitlage", "tonhoehe"];

/// Die eine Tat, die die Tonhöhe wirklich rendert.
///
/// Sie steht nicht in [`PEGEL_TATEN`], weil sie einen anderen Weg nimmt:
/// Sie liest eine Audiodatei, schreibt eine zweite und braucht dafür die
/// Wurzelliste aus dem Zustand. Alle anderen Bearbeitungstaten rechnen auf
/// dem Dokument allein.
const TONHOEHE_TAT: &str = "tonhoeheRendern";

/// Wieviel Speicher ein Tonhöhenrender höchstens braucht.
///
/// `Jobklasse::Analyse` und nicht `ProjektIo`: Gerechnet wird ein
/// Analysefenster, und der Haushalt soll das als Analyse verbuchen — sonst
/// stünde ein 90-Sekunden-Render im selben Topf wie ein Dateischreiber von
/// ein paar Kilobyte.
fn tonhoehe_bedarf() -> Bedarf {
    Bedarf {
        klasse: Jobklasse::Analyse,
        cpu_einheiten: 1,
        io_einheiten: 1,
        bytes_spitze: crate::ressourcen::tonhoehe::TONHOEHE_ARBEIT_MAX_BYTES,
        bytes_ergebnis_max: 0,
        ergebnis: None,
        absicht: None,
    }
}

/// Ob dieser Rumpf die Tonhöhentat meint — und wenn ja, ihr Objekt.
fn tonhoehe_wunsch(rumpf: &str) -> Option<serde_json::Value> {
    let sauber = rumpf.strip_prefix('\u{feff}').unwrap_or(rumpf);
    let wert = serde_json::from_str::<serde_json::Value>(sauber).ok()?;
    if !wert.is_object() {
        return None;
    }
    matches!(
        wert.get("tat").and_then(serde_json::Value::as_str),
        Some(TONHOEHE_TAT | "tonhoeheRegenerieren")
    )
    .then_some(wert)
}

/// `PUT /projekt?…&format=bearbeitung` mit `tat: "tonhoeheRendern"`.
///
/// Der Tonhöhenversatz steht am Clip (`tonhoehe`); diese Tat *rechnet ihn aus*: Sie
/// schreibt eine abgeleitete Quelle unter `<daten>/schnitte/abgeleitet/` und legt
/// den Clip darauf.
async fn antwort_tonhoehe_sichern(
    state: &Arc<AppState>,
    ordner: PathBuf,
    name: String,
    wunsch: serde_json::Value,
    erwartet: Option<String>,
    sitzung: Option<u32>,
) -> Response {
    let Some(erwartet) = erwartet else {
        return (StatusCode::BAD_REQUEST, OHNE_ERWARTET).into_response();
    };
    let mut wiederholt = 0;
    loop {
        let zustand = Arc::clone(state);
        let (ordner, name, wunsch, erwartet) = (
            ordner.clone(),
            name.clone(),
            wunsch.clone(),
            erwartet.clone(),
        );
        let antwort = match state
            .ressourcen()
            .ausfuehren(tonhoehe_bedarf(), move |schein| {
                Ok::<_, String>(tonhoehe_rendern(
                    &zustand,
                    &ordner,
                    &name,
                    &wunsch,
                    &erwartet,
                    sitzung,
                    &mut || schein.soll_abbrechen(),
                ))
            })
            .await
        {
            Ok(antwort) => antwort,
            Err(e) => {
                warn!(fehler = %e, "Tonhoehenrender abgebrochen");
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Tonhoehe nicht gerendert",
                )
                    .into_response();
            }
        };
        // 423 kommt in `tonhoehe_rendern` aus genau einer Stelle. Davor ist nichts geschrieben, ein neuer Versuch
        // beginnt also von vorn und ohne Nachwirkung.
        if antwort.status() != StatusCode::LOCKED
            || wiederholt >= crate::ressourcen::broker::HALTEN_WIEDERHOLUNGEN
        {
            return antwort;
        }
        wiederholt += 1;
        tokio::time::sleep(crate::ressourcen::broker::HALTEN_PAUSE).await;
    }
}

/// Der blockierende Teil: lesen, rendern, umhängen, schreiben, merken.
///
/// Wort für Wort der Ablauf von [`antwort_pegel_sichern`], um den Render
/// in der Mitte erweitert.
fn tonhoehe_rendern(
    state: &AppState,
    ordner: &Path,
    name: &str,
    wunsch: &serde_json::Value,
    erwartet: &str,
    sitzung: Option<u32>,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Response {
    use crate::projekt::{ClipContent, Processing, ProcessingKind, Source, SourceOrigin};

    let stand = match lies_kanonisch_in(ordner, name) {
        Ok(Some(stand)) => stand,
        Ok(None) => return nichts(),
        Err(grund) => {
            return (
                platten_status(&grund, StatusCode::UNPROCESSABLE_ENTITY),
                format!("Projekt nicht kanonisch ladbar: {grund}"),
            )
                .into_response();
        }
    };
    let vorher = stand.projekt.clone();
    let mut projekt = stand.projekt;

    // Dieselbe Übersetzung wie bei den Pegeltaten: Eine Fläche im
    // Altformat nennt die Clipkennung der Ansicht.
    let Some(roh) = wunsch.get("clip").and_then(serde_json::Value::as_str) else {
        return (
            StatusCode::BAD_REQUEST,
            "tonhoeheRendern braucht das Feld clip",
        )
            .into_response();
    };
    let mut kennung = [ObjectId(roh.to_string())];
    uebersetze_clipkennungen(&mut kennung, &projekt, ordner, name);
    let clip_id = kennung[0].clone();

    let Some(clip) = projekt.clips.iter().find(|c| c.id == clip_id) else {
        return (
            StatusCode::BAD_REQUEST,
            format!("Den Clip {} gibt es nicht", clip_id.0),
        )
            .into_response();
    };
    let regenerieren =
        wunsch.get("tat").and_then(serde_json::Value::as_str) == Some("tonhoeheRegenerieren");
    let mut halbtoene = crate::projekt::pegel::halbtoene_sauber(clip.pitch_semitones);
    let mut modus = clip.pitch_mode;
    if !regenerieren && halbtoene == 0.0 {
        return (
            StatusCode::BAD_REQUEST,
            "Dieser Clip hat keinen Tonhoehenversatz - erst die Tat tonhoehe, dann tonhoeheRendern",
        )
            .into_response();
    }
    let ClipContent::Audio {
        source_id,
        source_start,
        source_duration,
        warp,
    } = clip.content.clone()
    else {
        return (
            StatusCode::BAD_REQUEST,
            "Nur ein Audioclip hat eine Tonhoehe zu rendern",
        )
            .into_response();
    };
    let bisherige_quelle = source_id.clone();
    let source_id = if regenerieren {
        if clip.pitch_semitones != 0.0 {
            return (
                StatusCode::BAD_REQUEST,
                "Offene Tonhoehenabsicht zuerst bearbeiten",
            )
                .into_response();
        }
        if !clip.processing.iter().any(|p| {
            p.enabled
                && p.kind == ProcessingKind::PitchShift
                && p.result_source_id.as_ref() == Some(&bisherige_quelle)
        }) {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Bestehende Pitch-Resultatbindung fehlt",
            )
                .into_response();
        }
        match herkunft::regenerations_parameter(&projekt, &source_id) {
            Ok((parent, n, m)) => {
                halbtoene = n;
                modus = m;
                parent
            }
            Err(e) => return (StatusCode::UNPROCESSABLE_ENTITY, e).into_response(),
        }
    } else {
        source_id
    };
    let Some(quelle) = projekt.sources.iter().find(|q| q.id == source_id) else {
        return (
            StatusCode::BAD_REQUEST,
            format!("Die Quelle {} steht nicht im Dokument", source_id.0),
        )
            .into_response();
    };
    let quellname = quelle.name.clone();
    // Dieselbe Prüfung, die jeder Bounce und jede Wellenanfrage nimmt, und
    // dieselbe eine Meldung für „gibt es nicht" und „darfst du nicht".
    let pfad = match super::ws::pfad_erlaubt(Path::new(&quelle.location), state) {
        Ok(pfad) => pfad,
        Err(grund) => return (StatusCode::BAD_REQUEST, grund).into_response(),
    };

    // Wer Quellbytes liest, hält die Datei. Der Render liest die Quelle ueber genau den
    // gehaltenen Griff, und ein Lesen ist auch unter einem offenen Schreiber erlaubt — ohne diesen
    // Griff legte er eine abgeleitete Datei ins Projekt, deren Bytes aus zwei Fassungen stammen
    // können.
    let haltung = match Quellenhaltung::nehmen(&pfad, soll_abbrechen) {
        Ok(haltung) => haltung,
        // Der Aufrufer versucht es noch ein paarmal.
        Err(Fassungsfehler::Belegt) => {
            warn!(
                name,
                "Tonhoehe nicht gerendert - die Quelle wird geschrieben"
            );
            return (StatusCode::LOCKED, Fassungsfehler::Belegt.to_string()).into_response();
        }
        Err(anderes) => {
            warn!(name, grund = %anderes, "Tonhoehe nicht gerendert - Quelle nicht zu halten");
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("Tonhoehe nicht gerendert: {anderes}"),
            )
                .into_response();
        }
    };

    let ziel = crate::ressourcen::tonhoehe::zielpfad(&haltung, halbtoene, modus);
    let abgeleitet = match crate::ressourcen::tonhoehe::tonhoehe_schreiben(
        &haltung,
        &ziel,
        halbtoene,
        modus,
        soll_abbrechen,
    ) {
        Ok(abgeleitet) => abgeleitet,
        Err(grund) => {
            warn!(name, %grund, "Tonhoehe nicht gerendert");
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("Tonhoehe nicht gerendert: {grund}"),
            )
                .into_response();
        }
    };

    if !haltung
        .anker()
        .fassung()
        .is_ok_and(|nachher| nachher == *haltung.fassung())
    {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            "Tonhoehenquelle hat ihre gehaltene Fassung gewechselt",
        )
            .into_response();
    }

    // Eine Quelle je Auftrag. Zwei Clips mit demselben Versatz auf
    // derselben Datei bekommen dieselbe abgeleitete Quelle — der
    // Zielname ist ein Abdruck, und das Dokument verbietet eine zweite
    // Ursprungsnennung.
    let neue_id = ObjectId(format!(
        "{}:tonhoehe:{:016x}",
        source_id.0,
        crate::ressourcen::tonhoehe::abdruck(&haltung, halbtoene, modus)
    ));
    let mut render_herkunft = crate::ressourcen::renderherkunft::Renderherkunft::default();
    if let Err(e) = render_herkunft.aufnehmen(crate::ressourcen::renderherkunft::Renderquelle::aus(
        Some(source_id.0.clone()),
        haltung.fassung(),
    )) {
        return (StatusCode::UNPROCESSABLE_ENTITY, e).into_response();
    }
    if !projekt.sources.iter().any(|q| q.id == neue_id) {
        let mut parameter = crate::projekt::Parameters::new();
        parameter.insert(
            crate::ressourcen::renderherkunft::PARAMETER.into(),
            serde_json::json!(render_herkunft),
        );
        parameter.insert("halbtoene".to_string(), serde_json::json!(halbtoene));
        parameter.insert(
            "modus".to_string(),
            serde_json::json!(match modus {
                crate::projekt::PitchMode::Speed => "geschwindigkeit",
                crate::projekt::PitchMode::PreserveDuration => "dauer",
            }),
        );
        projekt.sources.push(Source {
            id: neue_id.clone(),
            name: format!("{quellname} ({halbtoene:+.2} Halbtoene)"),
            location: abgeleitet.pfad.to_string_lossy().into_owned(),
            previous_locations: Vec::new(),
            format: None,
            fingerprint: None,
            beatgrid: None,
            origin: SourceOrigin::Derived {
                source_ids: vec![source_id.clone()],
                operation: "tonhoehe".to_string(),
                parameters: parameter,
                provider: None,
            },
        });
    } else if let Some(q) = projekt.sources.iter_mut().find(|q| q.id == neue_id) {
        let SourceOrigin::Derived {
            source_ids,
            operation,
            parameters,
            ..
        } = &mut q.origin
        else {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Vorhandene Pitchkennung ist keine Ableitung",
            )
                .into_response();
        };
        if source_ids.as_slice() != std::slice::from_ref(&source_id)
            || operation.as_str() != "tonhoehe"
            || Path::new(&q.location) != abgeleitet.pfad.as_path()
            || parameters
                .get("halbtoene")
                .and_then(serde_json::Value::as_f64)
                != Some(halbtoene)
            || parameters.get("modus").and_then(serde_json::Value::as_str)
                != Some(match modus {
                    crate::projekt::PitchMode::Speed => "geschwindigkeit",
                    crate::projekt::PitchMode::PreserveDuration => "dauer",
                })
        {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Vorhandene Pitchkennung passt nicht zum Render",
            )
                .into_response();
        }
        parameters.insert(
            crate::ressourcen::renderherkunft::PARAMETER.into(),
            serde_json::json!(render_herkunft),
        );
    }

    // Der Dauerfaktor gilt für alles, was in Quellsekunden zählt. Im Modus `Speed`
    // ist die abgeleitete Datei um `2^(−n/12)` kürzer.
    let faktor = if regenerieren {
        1.0
    } else {
        crate::projekt::pegel::dauer_faktor(halbtoene, modus)
    };
    let neue_quelllaenge = abgeleitet.frames as f64 / f64::from(abgeleitet.abtastrate);
    if regenerieren
        && (source_start.0 + source_duration.0 > neue_quelllaenge
            || source_start.0 < 0.0
            || source_duration.0 <= 0.0
            || warp.markers.iter().any(|m| m.source.0 > neue_quelllaenge)
            || warp
                .context
                .as_ref()
                .is_some_and(|k| k.punkte.iter().any(|p| p.quelle_s > neue_quelllaenge)))
    {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            "Neue Pitchquelle deckt den erhaltenen Clipbereich nicht ab",
        )
            .into_response();
    }
    let (marke, satz) = {
        let Some(clip) = projekt.clips.iter_mut().find(|c| c.id == clip_id) else {
            return (StatusCode::BAD_REQUEST, "Den Clip gibt es nicht mehr").into_response();
        };
        clip.content = ClipContent::Audio {
            source_id: neue_id.clone(),
            source_start: crate::projekt::SourceTime(source_start.0 * faktor),
            source_duration: crate::projekt::SourceTime(source_duration.0 * faktor),
            warp,
        };
        clip.pitch_semitones = 0.0;
        if regenerieren {
            let Some(processing) = clip.processing.iter_mut().rev().find(|p| {
                p.enabled
                    && p.kind == ProcessingKind::PitchShift
                    && p.result_source_id.as_ref() == Some(&bisherige_quelle)
            }) else {
                return (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "Bestehender Pitch-Verarbeitungsschritt fehlt",
                )
                    .into_response();
            };
            processing.result_source_id = Some(neue_id.clone());
        } else {
            clip.processing.push(Processing {
                id: ObjectId(format!("{}:tonhoehe", clip.id.0)),
                kind: ProcessingKind::PitchShift,
                enabled: true,
                parameters: crate::projekt::Parameters::new(),
                source_range: None,
                frequency_range_hz: None,
                result_source_id: Some(neue_id.clone()),
            });
        }
        if !regenerieren {
            let dauer =
                crate::projekt::MusicalTime::from_quarters(clip.duration.quarters() * faktor)
                    .unwrap_or(clip.duration);
            clip.duration = dauer;
        }
        let halbtoene_text = format!("{halbtoene:+.2}").replace('.', ",");
        let marke = format!(
            "Tonhöhe von „{}“ gerendert: {halbtoene_text} Halbtöne",
            clip.name
        );
        let satz = format!("{marke}, {} Frames", abgeleitet.frames);
        (marke, satz)
    };
    projekt.edit_revision = projekt.edit_revision.saturating_add(1);
    if let Err(grund) = projekt.validate() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("Tonhoehe nicht uebernommen: {grund}"),
        )
            .into_response();
    }

    match schreibe_kanonisch_geprueft_in(ordner, name, &projekt, Some(erwartet)) {
        Ok(revision) => {
            let wort = merke_bearbeitung_mit_titel(
                name,
                sitzung,
                Some(&vorher),
                Some(&projekt),
                &revision,
                Some(&marke),
            );
            info!(name, %satz, %revision, "Tonhoehe gerendert");
            melde_geschrieben(name, "kanonisch", &revision, sitzung);
            let mut rumpf = bearbeitung_stand(&bearbeitung::stats(name, sitzung));
            rumpf["revision"] = serde_json::Value::String(revision.clone());
            rumpf["schritt"] = serde_json::Value::String(satz);
            rumpf["bearbeitung"] = serde_json::Value::String(wort.into());
            rumpf["quelle"] = serde_json::Value::String(neue_id.0);
            rumpf["gekuerzt"] = serde_json::Value::Bool(abgeleitet.gekuerzt);
            mit_edit_revision(
                json_bearbeitung(rumpf.to_string(), &revision),
                projekt.edit_revision,
            )
        }
        Err(SchreibFehler::Konflikt { revision, inhalt }) => {
            let rumpf = serde_json::json!({
                "konflikt": true,
                "revision": revision,
                "inhalt": inhalt,
            })
            .to_string();
            (StatusCode::CONFLICT, json(rumpf)).into_response()
        }
        Err(SchreibFehler::Variante(write)) => favoriten::response(*write, sitzung),
        Err(SchreibFehler::NameVerboten) => nichts(),
        Err(SchreibFehler::Platte(grund)) => {
            error!(name, %grund, "Tonhoehe nicht geschrieben");
            (
                platten_status(&grund, StatusCode::INTERNAL_SERVER_ERROR),
                grund,
            )
                .into_response()
        }
    }
}

/// Aus dem Rumpf den Pegelwunsch — oder den Satz, was fehlt.
///
/// `aenderungDb` statt `gainDb` ist der Weg des Vorschlags. Die Route
/// `/schnitt-lautheit` liefert eine *Änderung*; sie auf den heutigen
/// Clippegel zu addieren ist eine Rechnung, und sie steht hier und nicht im
/// Browser — sonst gäbe es zwei Stellen, an denen aus einem Vorschlag ein
/// Pegel wird.
fn pegel_wunsch(
    wert: &serde_json::Value,
    projekt: &Project,
) -> Result<crate::projekt::pegel::Pegelwunsch, String> {
    use crate::projekt::pegel::Pegelwunsch;
    let tat = wert
        .get("tat")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    let clip_id = wert
        .get("clip")
        .and_then(serde_json::Value::as_str)
        .map(|id| ObjectId(id.to_string()))
        .ok_or_else(|| format!("{tat} braucht das Feld clip"))?;
    let zahl = |feld: &str| wert.get(feld).and_then(serde_json::Value::as_f64);
    match tat {
        "pegel" => {
            let gain_db = match (zahl("gainDb"), zahl("aenderungDb")) {
                (Some(absolut), _) => absolut,
                (None, Some(aenderung)) => {
                    let heute = projekt
                        .clips
                        .iter()
                        .find(|c| c.id == clip_id)
                        .map(|c| c.gain_db)
                        .ok_or_else(|| format!("Den Clip {} gibt es nicht", clip_id.0))?;
                    heute + aenderung
                }
                (None, None) => return Err("pegel braucht gainDb oder aenderungDb".into()),
            };
            Ok(Pegelwunsch::Pegel {
                clip: clip_id,
                gain_db,
            })
        }
        "polaritaet" => Ok(Pegelwunsch::Polaritaet {
            clip: clip_id,
            umgekehrt: wert
                .get("umgekehrt")
                .and_then(serde_json::Value::as_bool)
                .ok_or("polaritaet braucht das Feld umgekehrt")?,
        }),
        "zeitlage" => Ok(Pegelwunsch::Zeitlage {
            clip: clip_id,
            versatz_ms: zahl("versatzMs").ok_or("zeitlage braucht das Feld versatzMs")?,
        }),
        "tonhoehe" => {
            let modus = match wert.get("modus").and_then(serde_json::Value::as_str) {
                None | Some("geschwindigkeit") => crate::projekt::PitchMode::Speed,
                Some("dauer") => crate::projekt::PitchMode::PreserveDuration,
                Some(anderes) => {
                    return Err(format!(
                        "modus muss geschwindigkeit oder dauer sein, nicht {anderes}"
                    ));
                }
            };
            Ok(Pegelwunsch::Tonhoehe {
                clip: clip_id,
                halbtoene: zahl("halbtoene").ok_or("tonhoehe braucht das Feld halbtoene")?,
                modus,
            })
        }
        _ => Err(format!("Die Tat {tat} kennt dieser Weg nicht")),
    }
}

/// `PUT /projekt?…&format=bearbeitung` mit einer Pegeltat.
///
/// Wort für Wort der Ablauf von [`antwort_struktur_sichern`]: lesen,
/// rechnen, schreiben, merken. Was hier anders ist, ist genau eine Zeile —
/// `pegel::pegeln` statt `bearbeitung::strukturieren`.
fn antwort_pegel_sichern(
    ordner: &Path,
    name: &str,
    wert: &serde_json::Value,
    erwartet: &str,
    sitzung: Option<u32>,
) -> Response {
    let stand = match lies_kanonisch_in(ordner, name) {
        Ok(Some(stand)) => stand,
        Ok(None) => return nichts(),
        Err(grund) => {
            return (
                platten_status(&grund, StatusCode::UNPROCESSABLE_ENTITY),
                format!("Projekt nicht kanonisch ladbar: {grund}"),
            )
                .into_response();
        }
    };
    let vorher = stand.projekt.clone();
    let mut projekt = stand.projekt;
    // Dieselbe Übersetzung wie bei den Strukturtaten: Eine Fläche, die noch im
    // Altformat liegt, nennt die Clipkennung der *Ansicht*. Ist das Dokument schon
    // kanonisch, tut diese Zeile nichts.
    let mut kennung = match wert.get("clip").and_then(serde_json::Value::as_str) {
        Some(id) => [ObjectId(id.to_string())],
        None => {
            return (
                StatusCode::BAD_REQUEST,
                "eine Pegeltat braucht das Feld clip",
            )
                .into_response();
        }
    };
    uebersetze_clipkennungen(&mut kennung, &projekt, ordner, name);
    let mut wert = wert.clone();
    wert["clip"] = serde_json::Value::String(kennung[0].0.clone());
    let wunsch = match pegel_wunsch(&wert, &projekt) {
        Ok(wunsch) => wunsch,
        Err(grund) => return (StatusCode::BAD_REQUEST, grund).into_response(),
    };
    let satz = match crate::projekt::pegel::pegeln(&mut projekt, &wunsch) {
        Ok(satz) => satz,
        Err(fehler) => return bearbeitung_absage(&fehler),
    };
    match schreibe_kanonisch_geprueft_in(ordner, name, &projekt, Some(erwartet)) {
        Ok(revision) => {
            let wort = merke_bearbeitung_mit_titel(
                name,
                sitzung,
                Some(&vorher),
                Some(&projekt),
                &revision,
                Some(&satz),
            );
            info!(name, %satz, %revision, "Pegel geaendert");
            melde_geschrieben(name, "kanonisch", &revision, sitzung);
            let mut rumpf = bearbeitung_stand(&bearbeitung::stats(name, sitzung));
            rumpf["revision"] = serde_json::Value::String(revision.clone());
            rumpf["schritt"] = serde_json::Value::String(satz);
            rumpf["bearbeitung"] = serde_json::Value::String(wort.into());
            mit_edit_revision(
                json_bearbeitung(rumpf.to_string(), &revision),
                projekt.edit_revision,
            )
        }
        Err(SchreibFehler::Konflikt { revision, inhalt }) => {
            let rumpf = serde_json::json!({
                "konflikt": true,
                "revision": revision,
                "inhalt": inhalt,
            })
            .to_string();
            (StatusCode::CONFLICT, json(rumpf)).into_response()
        }
        Err(SchreibFehler::Variante(write)) => favoriten::response(*write, sitzung),
        Err(SchreibFehler::NameVerboten) => nichts(),
        Err(SchreibFehler::Platte(grund)) => {
            error!(name, %grund, "Pegel nicht geschrieben");
            (
                platten_status(&grund, StatusCode::INTERNAL_SERVER_ERROR),
                grund,
            )
                .into_response()
        }
    }
}

/// Ein Takt als musikalische Zeit — `null` heisst „steht nicht im Rumpf".
fn takte(wert: &serde_json::Value, feld: &str) -> Option<crate::projekt::MusicalTime> {
    let takte = wert.get(feld).and_then(serde_json::Value::as_f64)?;
    crate::projekt::MusicalTime::from_quarters(takte * 4.0).ok()
}

/// Aus dem Rumpf den Wunsch — oder den Satz, was fehlt.
fn struktur_wunsch(wert: &serde_json::Value) -> Result<bearbeitung::Strukturwunsch, String> {
    use crate::projekt::ObjectId;
    let tat = wert
        .get("tat")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    let clip = || {
        wert.get("clip")
            .and_then(serde_json::Value::as_str)
            .map(|id| ObjectId(id.to_string()))
            .ok_or_else(|| format!("{tat} braucht das Feld clip"))
    };
    let start = || {
        takte(wert, "startTakt")
            .ok_or_else(|| format!("{tat} braucht das Feld startTakt in Takten"))
    };
    let exakt = |field: &str, legacy: &str| {
        if let Some(value) = wert.get(field) {
            serde_json::from_value::<crate::projekt::MusicalTime>(value.clone())
                .map_err(|error| format!("{tat}: {field} ist ungültig: {error}"))
        } else {
            takte(wert, legacy).ok_or_else(|| format!("{tat} braucht {field} oder {legacy}"))
        }
    };
    let pfad = || {
        serde_json::from_value(
            wert.get("pfad")
                .cloned()
                .unwrap_or_else(|| serde_json::json!([])),
        )
        .map_err(|error| format!("Instanzpfad nicht lesbar: {error}"))
    };
    match tat {
        "seqAbschnitt" => {
            let mut body = wert.clone();
            body.as_object_mut()
                .ok_or("Abschnittswunsch muss ein Objekt sein")?
                .remove("tat");
            serde_json::from_value::<bearbeitung::Abschnittswunsch>(body)
                .map(bearbeitung::Strukturwunsch::Abschnitt)
                .map_err(|error| format!("Abschnittswunsch ist ungültig: {error}"))
        }
        "zeitEntfernen" => Ok(bearbeitung::Strukturwunsch::ZeitEntfernen {
            von: takte(wert, "vonTakt").ok_or("zeitEntfernen braucht vonTakt")?,
            bis: takte(wert, "bisTakt").ok_or("zeitEntfernen braucht bisTakt")?,
        }),
        "patternAblegen" => {
            let id_feld = |field: &str| {
                wert.get(field)
                    .and_then(serde_json::Value::as_str)
                    .filter(|id| !id.is_empty())
                    .map(|id| ObjectId(id.to_string()))
                    .ok_or_else(|| format!("patternAblegen braucht {field}"))
            };
            let bool_feld = |field: &str, default: bool| match wert.get(field) {
                None => Ok(default),
                Some(v) => v
                    .as_bool()
                    .ok_or_else(|| format!("{field} muss boolesch sein")),
            };
            Ok(bearbeitung::Strukturwunsch::PatternAblegen {
                pfad: pfad()?,
                spur: id_feld("spur")?,
                muster: id_feld("muster")?,
                start: exakt("start", "startTakt")?,
                duration: exakt("duration", "laengeTakte")?,
                schleife: bool_feld("schleife", true)?,
                unabhaengig: bool_feld("unabhaengig", false)?,
            })
        }
        "patternTeilen" => Ok(bearbeitung::Strukturwunsch::PatternTeilen {
            pfad: pfad()?,
            clip: clip()?,
            at: exakt("at", "atTakt")?,
        }),
        "verschieben" => Ok(bearbeitung::Strukturwunsch::Verschieben {
            pfad: pfad()?,
            clip: clip()?,
            start: exakt("start", "startTakt")?,
        }),
        "trimmen" if wert.get("pfad").is_some() || wert.get("start").is_some() => {
            Ok(bearbeitung::Strukturwunsch::BlattTrimmen {
                pfad: pfad()?,
                clip: clip()?,
                start: exakt("start", "startTakt")?,
                duration: exakt("duration", "laengeTakte")?,
            })
        }
        "gruppieren" => {
            let clips: Vec<ObjectId> = wert
                .get("clips")
                .and_then(serde_json::Value::as_array)
                .map(|liste| {
                    liste
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .map(|id| ObjectId(id.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            if clips.is_empty() {
                return Err(
                    "gruppieren braucht das Feld clips mit mindestens einer Kennung".into(),
                );
            }
            Ok(bearbeitung::Strukturwunsch::Gruppieren {
                clips,
                name: wert
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("Abschnitt")
                    .to_string(),
            })
        }
        "aufloesen" => Ok(bearbeitung::Strukturwunsch::Aufloesen { clip: clip()? }),
        "verknuepfen" => Ok(bearbeitung::Strukturwunsch::Verknuepfen {
            clip: clip()?,
            start: start()?,
        }),
        "kopieren" => Ok(bearbeitung::Strukturwunsch::Kopieren {
            clip: clip()?,
            start: start()?,
        }),
        "entkoppeln" => Ok(bearbeitung::Strukturwunsch::Entkoppeln {
            pfad: serde_json::from_value(
                wert.get("pfad")
                    .cloned()
                    .ok_or("entkoppeln braucht das Feld pfad")?,
            )
            .map_err(|e| format!("Instanzpfad nicht lesbar: {e}"))?,
        }),
        "trimmen" => Ok(bearbeitung::Strukturwunsch::Trimmen {
            clip: clip()?,
            start: start()?,
            duration: takte(wert, "laengeTakte")
                .ok_or("trimmen braucht das Feld laengeTakte in Takten")?,
        }),
        _ if bearbeitung::Strukturwunsch::ist_schnitt_tat(tat) => {
            bearbeitung::Strukturwunsch::schnitt_wunsch(wert)
        }
        _ => Err(format!("Die Tat {tat} kennt dieser Weg nicht")),
    }
}

/// Übersetzt Clipkennungen der Schnittsicht in die des Dokuments.
///
/// Warum das nötig ist. Ein Projekt, das die Schnittseite gesichert hat, liegt
/// roh im Altformat; seine Clipkennungen sind die der Ansicht („eins").
fn uebersetze_ansichtskennungen(
    wunsch: &mut bearbeitung::Strukturwunsch,
    projekt: &Project,
    ordner: &Path,
    name: &str,
) {
    if let bearbeitung::Strukturwunsch::Gruppieren { clips, .. } = wunsch {
        uebersetze_clipkennungen(clips, projekt, ordner, name);
    } else if let Some(clip) = wunsch.schnitt_clip_mut() {
        uebersetze_clipkennungen(std::slice::from_mut(clip), projekt, ordner, name);
    }
}

/// Sie steht hier und nicht zweimal: Wer den Pegel eines Clips auf einer Fläche
/// ändert, die noch im Altformat liegt, nennt die Kennung der Ansicht. Zwei
/// Fassungen dieser Zuordnung wären zwei Meinungen darüber, welcher Clip gemeint
/// ist.
fn uebersetze_clipkennungen(clips: &mut [ObjectId], projekt: &Project, ordner: &Path, name: &str) {
    if clips
        .iter()
        .all(|id| projekt.clips.iter().any(|clip| &clip.id == id))
    {
        return;
    }
    let Some((roh, _)) = lies_mit_revision_in(ordner, name) else {
        return;
    };
    let Ok(alt) = serde_json::from_str::<serde_json::Value>(&roh) else {
        return;
    };
    let leer = Vec::new();
    let alte = alt
        .get("clips")
        .and_then(serde_json::Value::as_array)
        .unwrap_or(&leer);
    for id in clips.iter_mut() {
        if projekt.clips.iter().any(|clip| &clip.id == id) {
            continue;
        }
        let Some((index, roh)) = alte
            .iter()
            .enumerate()
            .find(|(_, clip)| clip.get("id").and_then(serde_json::Value::as_str) == Some(&id.0))
        else {
            continue;
        };
        let kandidat = migration::cut_clip_id(projekt, roh, index);
        if projekt.clips.iter().any(|clip| clip.id == kandidat) {
            *id = kandidat;
        }
    }
}

/// So lang darf der Name einer Änderung sein: Er steht an Zurück und auf der Standzeile des Studios.
const TITEL_MAX: usize = 60;

/// Freie Noten benutzen denselben Revisions- und Historiendienst. Eine
/// Instanzadresse ist eine Plausibilitaetspruefung der Quelle, kein Auftrag,
/// alle verbundenen Quellen heimlich zu loesen.
///
/// `titel` nennt die Änderung beim Namen („Bass dichter“); ohne ihn zählt die Engine die Noten.
fn antwort_noten_sichern(
    ordner: &Path,
    name: &str,
    wert: &serde_json::Value,
    erwartet: &str,
    sitzung: Option<u32>,
) -> Response {
    let ziel: crate::projekt::noten::Notenziel = match wert
        .get("ziel")
        .cloned()
        .and_then(|v| serde_json::from_value(v).ok())
    {
        Some(ziel) => ziel,
        None => {
            return (
                StatusCode::BAD_REQUEST,
                "Notenbearbeitung braucht ziel mit muster und optionaler Clipinstanz",
            )
                .into_response();
        }
    };
    let tat = wert
        .get("tat")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    let quelltat = matches!(
        tat,
        "notenSetzen" | "notenAendern" | "musterSchwung" | "musterWurf"
    );
    let titel = match wert.get("titel").filter(|t| !t.is_null()) {
        None => None,
        Some(titel) => match titel.as_str().map(str::trim) {
            Some(t)
                if (1..=TITEL_MAX).contains(&t.chars().count())
                    && !t.contains(char::is_control) =>
            {
                Some(t)
            }
            _ => {
                return (
                    StatusCode::BAD_REQUEST,
                    format!("titel ist ein Text mit 1 bis {TITEL_MAX} Zeichen"),
                )
                    .into_response();
            }
        },
    };
    if quelltat && wert.get("geltung").and_then(serde_json::Value::as_str) != Some("quelle") {
        return (StatusCode::BAD_REQUEST, format!("{tat} braucht die ausdrueckliche geltung=quelle; fuer unabhaengige Aenderungen zuerst musterEntkoppeln")).into_response();
    }
    let stand = match lies_kanonisch_in(ordner, name) {
        Ok(Some(stand)) => stand,
        Ok(None) => return nichts(),
        Err(grund) => {
            return (
                platten_status(&grund, StatusCode::UNPROCESSABLE_ENTITY),
                format!("Projekt nicht kanonisch ladbar: {grund}"),
            )
                .into_response();
        }
    };
    if stand.revision != erwartet {
        return konflikt_mit_inhalt(&stand);
    }
    let vorher = stand.projekt.clone();
    let mut projekt = stand.projekt;
    let (satz, ziel) = match tat {
        "notenSetzen" => {
            let noten = match wert.get("noten").cloned().and_then(|v| serde_json::from_value::<Vec<crate::projekt::Note>>(v).ok()) {
                Some(noten) => noten,
                None => return (StatusCode::BAD_REQUEST, "notenSetzen braucht noten als Liste kanonischer Note-Objekte").into_response(),
            };
            match crate::projekt::noten::setzen(&mut projekt, &ziel, noten) {
                Ok(satz) => (satz, ziel), Err(e) => return bearbeitung_absage(&e),
            }
        }
        // Der Teilweg: Die Anfrage trägt nur, was sich ändert — so passt ein Griff an
        // einem Muster mit Megabytes von Noten in 2 MiB.
        "notenAendern" => {
            let weg = match wert.get("weg").cloned().map(serde_json::from_value::<Vec<crate::projekt::ObjectId>>) {
                None => Vec::new(),
                Some(Ok(weg)) => weg,
                Some(Err(_)) => return (StatusCode::BAD_REQUEST, "notenAendern braucht weg als Liste von Notenkennungen").into_response(),
            };
            let setzen = match wert.get("setzen").cloned().map(serde_json::from_value::<Vec<crate::projekt::Note>>) {
                None => Vec::new(),
                Some(Ok(setzen)) => setzen,
                Some(Err(_)) => return (StatusCode::BAD_REQUEST, "notenAendern braucht setzen als Liste kanonischer Note-Objekte").into_response(),
            };
            match crate::projekt::noten::aendern(&mut projekt, &ziel, &weg, setzen) {
                Ok(satz) => (satz, ziel), Err(e) => return bearbeitung_absage(&e),
            }
        }
        // `schwung: null` nimmt ihn weg; ein fehlendes Feld ist eine unfertige Anfrage und keine Löschung.
        "musterSchwung" => {
            let schwung = match wert.get("schwung").cloned().map(serde_json::from_value::<Option<crate::projekt::Shuffle>>) {
                Some(Ok(schwung)) => schwung,
                _ => return (StatusCode::BAD_REQUEST, "musterSchwung braucht schwung mit on, amount, grid und optional tracks, oder null").into_response(),
            };
            match crate::projekt::noten::schwingen(&mut projekt, &ziel, schwung) {
                Ok(satz) => (satz, ziel), Err(e) => return bearbeitung_absage(&e),
            }
        }
        // Ein neuer Wurf über die Noten mit Chance. 32 Bit: So viel zählt beim Würfeln, und so viel hält eine Zahl
        // in JavaScript sicher.
        "musterWurf" => {
            let saat = match wert.get("saat").and_then(serde_json::Value::as_u64).map(u32::try_from) {
                Some(Ok(saat)) => saat,
                _ => return (StatusCode::BAD_REQUEST, "musterWurf braucht saat als ganze Zahl von 0 bis 4294967295").into_response(),
            };
            match crate::projekt::noten::wuerfeln(&mut projekt, &ziel, saat) {
                Ok(satz) => (satz, ziel), Err(e) => return bearbeitung_absage(&e),
            }
        }
        "musterEntkoppeln" => match crate::projekt::noten::entkoppeln(&mut projekt, &ziel) {
            Ok(ziel) => ("Muster als unabhaengige Quelle angelegt; Abschnittswiederholungen bleiben zusammen".to_string(), ziel),
            Err(e) => return bearbeitung_absage(&e),
        },
        _ => return (StatusCode::BAD_REQUEST, "Unbekannte Notentat").into_response(),
    };
    let satz = titel.map_or(satz, str::to_string);
    match schreibe_kanonisch_geprueft_in(ordner, name, &projekt, Some(erwartet)) {
        Ok(revision) => {
            let wort = merke_bearbeitung_mit_titel(
                name,
                sitzung,
                Some(&vorher),
                Some(&projekt),
                &revision,
                Some(&satz),
            );
            melde_geschrieben(name, "kanonisch", &revision, sitzung);
            let mut rumpf = bearbeitung_stand(&bearbeitung::stats(name, sitzung));
            rumpf["revision"] = serde_json::json!(revision);
            rumpf["schritt"] = serde_json::json!(satz);
            rumpf["bearbeitung"] = serde_json::json!(wort);
            rumpf["ziel"] = serde_json::json!(ziel);
            rumpf["geltung"] = serde_json::json!(if quelltat {
                "quelle"
            } else if ziel.instanz.is_some() {
                "abschnittMitWiederholungen"
            } else {
                "musterquelle"
            });
            // Den Teilweg rechnet die Oberfläche selbst; alles andere steht in der Quittung.
            let rumpf = if tat == "notenAendern" {
                rumpf.to_string()
            } else {
                verlauf::quittung(&rumpf, &vorher, &projekt, erwartet, &revision)
            };
            mit_edit_revision(json_bearbeitung(rumpf, &revision), projekt.edit_revision)
        }
        Err(SchreibFehler::Konflikt { revision, inhalt }) => (
            StatusCode::CONFLICT,
            json(
                serde_json::json!({ "konflikt":true, "revision":revision, "inhalt":inhalt })
                    .to_string(),
            ),
        )
            .into_response(),
        Err(SchreibFehler::Variante(write)) => favoriten::response(*write, sitzung),
        Err(SchreibFehler::NameVerboten) => nichts(),
        Err(SchreibFehler::Platte(grund)) => (
            platten_status(&grund, StatusCode::INTERNAL_SERVER_ERROR),
            grund,
        )
            .into_response(),
    }
}

/// Die Absage bei einem fremden Stand, mit dem Inhalt, der wirklich dort liegt (`null`, falls er sich nicht darstellen
/// lässt).
fn konflikt_mit_inhalt(stand: &KanonischerStand) -> Response {
    let rumpf = serde_json::json!({
        "konflikt": true, "revision": stand.revision, "inhalt": stand.text().ok(),
    });
    (StatusCode::CONFLICT, json(rumpf.to_string())).into_response()
}

/// `PUT /projekt?…&format=bearbeitung` mit einer Strukturtat.
fn antwort_struktur_sichern(
    ordner: &Path,
    name: &str,
    wert: &serde_json::Value,
    erwartet: &str,
    sitzung: Option<u32>,
) -> Response {
    let mut wunsch = match struktur_wunsch(wert) {
        Ok(wunsch) => wunsch,
        Err(grund) => return (StatusCode::BAD_REQUEST, grund).into_response(),
    };
    let stand = match lies_kanonisch_in(ordner, name) {
        Ok(Some(stand)) => stand,
        Ok(None) => return nichts(),
        Err(grund) => {
            return (
                platten_status(&grund, StatusCode::UNPROCESSABLE_ENTITY),
                format!("Projekt nicht kanonisch ladbar: {grund}"),
            )
                .into_response();
        }
    };
    // Ein veralteter Instanzpfad wird vor dem teuren Kopieren als
    // Revisionskonflikt beantwortet. Der atomare Dateivergleich beim
    // Schreiben bleibt fuer konkurrierende Aenderungen weiterhin noetig.
    if stand.revision != erwartet {
        return konflikt_mit_inhalt(&stand);
    }
    let vorher = stand.projekt.clone();
    let mut projekt = stand.projekt;
    uebersetze_ansichtskennungen(&mut wunsch, &projekt, ordner, name);
    let (satz, neuer_pfad) = match bearbeitung::strukturieren(&mut projekt, &wunsch) {
        Ok(ergebnis) => ergebnis,
        Err(fehler) => return bearbeitung_absage(&fehler),
    };
    let mut betroffene_clips: Vec<crate::projekt::ObjectId> = projekt
        .clips
        .iter()
        .filter(|c| !vorher.clips.iter().any(|old| old.id == c.id))
        .map(|c| c.id.clone())
        .collect();
    if let bearbeitung::Strukturwunsch::PatternTeilen { clip, .. } = &wunsch {
        betroffene_clips.insert(0, clip.clone());
    }
    match schreibe_kanonisch_geprueft_in(ordner, name, &projekt, Some(erwartet)) {
        Ok(revision) => {
            let wort = merke_bearbeitung_mit_titel(
                name,
                sitzung,
                Some(&vorher),
                Some(&projekt),
                &revision,
                Some(&satz),
            );
            info!(name, %satz, %revision, "Struktur geaendert");
            melde_geschrieben(name, "kanonisch", &revision, sitzung);
            let mut rumpf = bearbeitung_stand(&bearbeitung::stats(name, sitzung));
            rumpf["revision"] = serde_json::Value::String(revision.clone());
            rumpf["schritt"] = serde_json::Value::String(satz);
            rumpf["bearbeitung"] = serde_json::Value::String(wort.into());
            // Diese Kennungen kommen aus dem kanonischen Unterschied, nie aus Spur/Start.
            if matches!(
                &wunsch,
                bearbeitung::Strukturwunsch::Schnitt(_)
                    | bearbeitung::Strukturwunsch::ZeitEntfernen { .. }
            ) && let Some(felder) = schnitt_taten::ergebnis(&vorher, &projekt).as_object()
            {
                for (feld, wert) in felder {
                    rumpf[feld] = wert.clone();
                }
            }
            if matches!(
                &wunsch,
                bearbeitung::Strukturwunsch::PatternAblegen { .. }
                    | bearbeitung::Strukturwunsch::PatternTeilen { .. }
            ) {
                rumpf["clips"] = serde_json::json!(betroffene_clips);
            }
            if let Some(pfad) = neuer_pfad {
                rumpf["pfad"] = serde_json::json!(pfad);
                rumpf["geltung"] = serde_json::json!("abschnittMitWiederholungen");
            }
            let rumpf = verlauf::quittung(&rumpf, &vorher, &projekt, erwartet, &revision);
            mit_edit_revision(json_bearbeitung(rumpf, &revision), projekt.edit_revision)
        }
        Err(SchreibFehler::Konflikt { revision, inhalt }) => {
            let rumpf = serde_json::json!({
                "konflikt": true,
                "revision": revision,
                "inhalt": inhalt,
            })
            .to_string();
            (StatusCode::CONFLICT, json(rumpf)).into_response()
        }
        Err(SchreibFehler::Variante(write)) => favoriten::response(*write, sitzung),
        Err(SchreibFehler::NameVerboten) => nichts(),
        Err(SchreibFehler::Platte(grund)) => {
            error!(name, %grund, "Struktur nicht geschrieben");
            (
                platten_status(&grund, StatusCode::INTERNAL_SERVER_ERROR),
                grund,
            )
                .into_response()
        }
    }
}

/// Trägt ein geschriebenes Dokument in die Historie ein.
///
/// Das Wort geht in die Antwort des `PUT`.
fn merke_bearbeitung(
    name: &str,
    sitzung: Option<u32>,
    vorher: Option<&Project>,
    nachher: Option<&Project>,
    revision: &str,
) -> &'static str {
    merke_bearbeitung_mit_titel(name, sitzung, vorher, nachher, revision, None)
}

/// Dasselbe, mit dem Satz der Tat als Marke: Wer eine Tat gerechnet hat —
/// Gruppieren, Pegel, Tonhöhe rendern, Einfrieren, Quantisieren —, kennt ihren Satz
/// und gibt ihn dem Verlauf mit, statt dass `marke.rs` ihn aus dem Unterschied der
/// Stände errät.
fn merke_bearbeitung_mit_titel(
    name: &str,
    sitzung: Option<u32>,
    vorher: Option<&Project>,
    nachher: Option<&Project>,
    revision: &str,
    titel: Option<&str>,
) -> &'static str {
    merke_bearbeitung_mit_grund(name, sitzung, vorher, nachher, revision, titel).0
}

/// Warum ein Projekt im Altformat keinen Verlauf hat — der Grund, den die
/// Quittung und der Trockenlauf gleichlautend nennen.
const ALTFORMAT_SATZ: &str = "Das Projekt liegt noch im Altformat - der Verlauf beginnt mit dem ersten \
                              kanonischen Schreiben (Rolle, Bahn oder Abschnitt)";

/// Warum das erste Sichern eines kanonisch neu angelegten Projekts kein Schritt ist.
const NEU_ANGELEGT_SATZ: &str =
    "Das Projekt ist neu angelegt - der Verlauf beginnt mit dem nächsten Sichern";

/// Warum ein Schritt, der allein über das Budget geht, keiner wird.
const ZUGROSS_SATZ: &str = "Der Schritt passt allein nicht in den Speicher des Verlaufs";

/// Dasselbe, und mit dem Grund, wenn der Dienst den Schritt nicht kennt: Die
/// Oberfläche sagt dann nicht nur „geht nicht zurück", sondern woran es liegt. Ein
/// Schreibweg ohne kanonisches Dokument (der Altformat- Schnittadapter auf einer
/// Altformat-Datei) hat keinen Vorgänger, auf den ein Rückgängig zeigen könnte —
/// das steht dann als Grund da.
fn merke_bearbeitung_mit_grund(
    name: &str,
    sitzung: Option<u32>,
    vorher: Option<&Project>,
    nachher: Option<&Project>,
    revision: &str,
    titel: Option<&str>,
) -> (&'static str, Option<String>) {
    let (Some(vorher), Some(nachher)) = (vorher, nachher) else {
        bearbeitung::vergiss(name);
        return ("unbekannt", Some(ALTFORMAT_SATZ.to_string()));
    };
    match bearbeitung::record_mit_titel(name, sitzung, vorher, nachher, revision, titel) {
        bearbeitung::Recorded::Gemerkt(_) => ("gemerkt", None),
        bearbeitung::Recorded::Nichts(_) => ("nichts", None),
        bearbeitung::Recorded::Unbekannt { grund, .. } => ("unbekannt", Some(grund)),
        bearbeitung::Recorded::ZuGross(_) => ("zuGross", Some(ZUGROSS_SATZ.to_string())),
    }
}

/// Die Antwort des Trockenlaufs.
///
/// Dieselben vier Wörter wie die Quittung des Schreibens (`gemerkt`, `nichts`,
/// `unbekannt`, `zuGross`) und derselbe Grund: Was hier vorhergesagt wird, sagt
/// danach auch die Quittung — dafür steht die Kontrolle im Test. Ohne kanonischen
/// Vorgänger (Altformat, neue Datei) heisst es wie dort `unbekannt` mit dem
/// Satz über das Altformat.
fn antwort_trocken(
    name: &str,
    sitzung: Option<u32>,
    vorher: Option<&Project>,
    nachher: Option<&Project>,
) -> Response {
    use bearbeitung::Vorab;
    let (wort, grund, marke, verloren) = match (vorher, nachher) {
        (Some(vorher), Some(nachher)) => {
            match bearbeitung::vorab(name, sitzung, vorher, nachher, None) {
                Vorab::Gemerkt { marke } => ("gemerkt", None, Some(marke), 0),
                Vorab::Nichts => ("nichts", None, None, 0),
                Vorab::Unbekannt { grund, verloren } => ("unbekannt", Some(grund), None, verloren),
                Vorab::ZuGross { verloren } => {
                    ("zuGross", Some(ZUGROSS_SATZ.to_string()), None, verloren)
                }
            }
        }
        _ => (
            "unbekannt",
            Some(ALTFORMAT_SATZ.to_string()),
            None,
            bearbeitung::schritte_aller(name),
        ),
    };
    let mut rumpf = serde_json::json!({
        "trocken": true,
        "bearbeitung": wort,
        "verloren": verloren,
    });
    if let Some(grund) = grund {
        rumpf["bearbeitungGrund"] = serde_json::Value::String(grund);
    }
    if let Some(marke) = marke {
        rumpf["marke"] = serde_json::Value::String(marke);
    }
    info!(name, wort, verloren, "Trockenlauf - nichts geschrieben");
    json(rumpf.to_string())
}

/// Eine Ebenensicht wird auf demselben kanonisch gelesenen Dateistand
/// berechnet. Der HTTP-Revisionskopf bezeichnet genau diesen Stand.
fn antwort_ebene_lesen(ordner: &Path, name: &str, pfad: Option<&str>) -> Response {
    let pfad: Vec<crate::projekt::navigation::Instanzschritt> = match pfad {
        None | Some("") => Vec::new(),
        Some(text) if text.len() <= 4096 => match serde_json::from_str(text) {
            Ok(pfad) => pfad,
            Err(e) => {
                return (
                    StatusCode::BAD_REQUEST,
                    format!("Instanzpfad nicht lesbar: {e}"),
                )
                    .into_response();
            }
        },
        Some(_) => return (StatusCode::BAD_REQUEST, "Instanzpfad ist zu lang").into_response(),
    };
    let stand = match lies_kanonisch_in(ordner, name) {
        Ok(Some(stand)) => stand,
        Ok(None) => return nichts(),
        Err(grund) => {
            return (
                platten_status(&grund, StatusCode::UNPROCESSABLE_ENTITY),
                format!("Projekt nicht kanonisch ladbar: {grund}"),
            )
                .into_response();
        }
    };
    match crate::projekt::navigation::ebene(&stand.projekt, &pfad) {
        Ok(sicht) => match serde_json::to_string(&sicht) {
            Ok(text) => {
                let mut antwort = json_mit_revision(text, &stand.revision);
                antwort
                    .headers_mut()
                    .insert(FORMAT_KOPF, "ebene".parse().expect("konstanter Formatkopf"));
                antwort
            }
            Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
        },
        Err(grund) => (StatusCode::BAD_REQUEST, grund).into_response(),
    }
}

fn antwort_lesen_mit_format(
    ordner: &Path,
    name: &str,
    format: ProjektFormat,
    sitzung: Option<u32>,
    takt: Option<f64>,
) -> Response {
    if format == ProjektFormat::Ebene {
        return antwort_ebene_lesen(ordner, name, None);
    }
    if format == ProjektFormat::Automation {
        return antwort_automation_lesen(ordner, name, takt.unwrap_or(0.0));
    }
    if format == ProjektFormat::Freeze {
        return (
            StatusCode::BAD_REQUEST,
            "format=freeze gibt es nur beim Sichern - ob eine Spur eingefroren ist, \
             steht in format=kanonisch an ihren Clips",
        )
            .into_response();
    }
    if format == ProjektFormat::Timing {
        // Es gibt hier nichts zu lesen, was `format=kanonisch` nicht besser
        // sagt — und das steht als Satz da, statt eine leere Antwort zu geben,
        // die wie ein leeres Projekt aussähe.
        return (
            StatusCode::BAD_REQUEST,
            "format=timing gibt es nur beim Sichern - gelesen wird mit format=kanonisch",
        )
            .into_response();
    }
    if format == ProjektFormat::Bearbeitung {
        return antwort_bearbeitung_lesen(ordner, name, sitzung, None);
    }
    if format == ProjektFormat::Raster {
        return antwort_raster_lesen(ordner, name);
    }
    if format == ProjektFormat::Kanonisch {
        // Der Betriebsweg des Handlers ist [`kanonisch_lesen_mit_koepfen`].
        return match lies_kanonisch_in(ordner, name) {
            Ok(Some(stand)) => antwort_kanonisch(&stand),
            Ok(None) => nichts(),
            Err(grund) => (
                platten_status(&grund, StatusCode::UNPROCESSABLE_ENTITY),
                format!("Projekt nicht kanonisch ladbar: {grund}"),
            )
                .into_response(),
        };
    }
    match lies_mit_revision_in(ordner, name) {
        Some((inhalt, revision)) => {
            // Editrevision und Sicht gehören demselben einmal gelesenen Stand.
            // Kein zweites Lesen zwischen Header, Fingerprint und Schnittprojektion.
            let project = migration::decode(&inhalt, name).ok();
            let sichtbar = project
                .as_ref()
                .filter(|_| {
                    serde_json::from_str::<serde_json::Value>(&inhalt)
                        .ok()
                        .is_some_and(|v| {
                            v.get("schema").and_then(serde_json::Value::as_str) == Some(SCHEMA)
                        })
                })
                .and_then(|project| migration::export_cut_v2(project).ok())
                .and_then(|value| serde_json::to_string(&value).ok())
                .unwrap_or(inhalt);
            let antwort = json_mit_revision(sichtbar, &revision);
            match project {
                Some(project) => mit_edit_revision(antwort, project.edit_revision),
                None => antwort,
            }
        }
        None => nichts(),
    }
}

/// `PUT /projekt?name=…` — der Rumpf ist der neue Inhalt.
///
/// Im Legacy-Übergangsadapter wird nur geprüft, ob der Rumpf ein JSON-Objekt ist.
///
/// Fachliche Operationen gehen kompakt ueber `projektTransaktion`, ohne das Dokument vom
/// Client zurueckzusenden.
pub(super) const PROJEKT_RUMPF_MAX: usize = 16 * 1024 * 1024;

/// Bis zu dieser Groesse liest die Route einen zu grossen Rumpf zu Ende und verwirft ihn,
/// bevor sie 413 sagt. Darueber antwortet die Route sofort - wer mehr als 64 MiB schickt,
/// bekommt den Abbruch, nicht 64 MiB Lesearbeit. Gelesen wird in Stuecken; behalten werden
/// hoechstens [`PROJEKT_RUMPF_MAX`] Byte.
pub(super) const PROJEKT_RUMPF_VERWERFEN_MAX: usize = 64 * 1024 * 1024;

fn projekt_zu_gross(bytes: usize) -> Response {
    (
        StatusCode::PAYLOAD_TOO_LARGE,
        format!(
            "Das Projekt ist zu gro\u{df} zum Sichern: {bytes} Byte, h\u{f6}chstens \
             {PROJEKT_RUMPF_MAX} Byte ({} MiB) je Anfrage. Nichts wurde geschrieben.",
            PROJEKT_RUMPF_MAX / (1024 * 1024)
        ),
    )
        .into_response()
}

/// Liest den Rumpf einer Sicherung selbst, statt ihn axums `String`-Extraktor zu ueberlassen.
async fn projektrumpf_lesen(mut rumpf: axum::body::Body) -> Result<String, Box<Response>> {
    use axum::body::HttpBody as _;
    // Sagt der Kopf schon, dass es mehr als die Verwerfgrenze wird, wird nicht gelesen.
    if usize::try_from(rumpf.size_hint().lower()).unwrap_or(usize::MAX)
        > PROJEKT_RUMPF_VERWERFEN_MAX
    {
        return Err(Box::new(projekt_zu_gross(
            usize::try_from(rumpf.size_hint().lower()).unwrap_or(usize::MAX),
        )));
    }
    let mut text: Vec<u8> = Vec::new();
    let mut gesamt: usize = 0;
    while let Some(frame) =
        std::future::poll_fn(|cx| std::pin::Pin::new(&mut rumpf).poll_frame(cx)).await
    {
        let Ok(frame) = frame else {
            return Err(Box::new(
                (
                    StatusCode::BAD_REQUEST,
                    "Der Rumpf der Sicherung brach mitten im Senden ab. Nichts wurde geschrieben.",
                )
                    .into_response(),
            ));
        };
        // Trailer tragen keine Daten.
        let Ok(daten) = frame.into_data() else {
            continue;
        };
        gesamt = gesamt.saturating_add(daten.len());
        if gesamt > PROJEKT_RUMPF_VERWERFEN_MAX {
            return Err(Box::new(projekt_zu_gross(gesamt)));
        }
        if gesamt <= PROJEKT_RUMPF_MAX {
            text.extend_from_slice(&daten);
        } else if text.capacity() > 0 {
            // Ab der Grenze wird nur noch gezaehlt und verworfen.
            text = Vec::new();
        }
    }
    if gesamt > PROJEKT_RUMPF_MAX {
        return Err(Box::new(projekt_zu_gross(gesamt)));
    }
    String::from_utf8(text).map_err(|_| {
        Box::new(
            (
                StatusCode::BAD_REQUEST,
                "Der Rumpf der Sicherung ist kein g\u{fc}ltiges UTF-8. Nichts wurde geschrieben.",
            )
                .into_response(),
        )
    })
}

/// `PUT /projekt` - die Route vor [`sichern`]: Token pruefen, den Rumpf selbst lesen (ein zu
/// grosser wird bis [`PROJEKT_RUMPF_VERWERFEN_MAX`] zu Ende gelesen und mit 413 und einem Satz
/// abgewiesen), dann unveraendert weiter an `sichern`.
pub(super) async fn sichern_route(
    State(state): State<Arc<AppState>>,
    Query(a): Query<SichernAnfrage>,
    rumpf: axum::body::Body,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return nichts();
    }
    match projektrumpf_lesen(rumpf).await {
        Ok(text) => sichern(State(state), Query(a), text).await,
        Err(antwort) => *antwort,
    }
}

pub(super) async fn sichern(
    State(state): State<Arc<AppState>>,
    Query(a): Query<SichernAnfrage>,
    rumpf: String,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return nichts();
    }
    // Die Platte gehoert nicht auf einen Tokio-Kernthread.
    //
    // `antwort_sichern` prueft die Revision und schreibt die Datei.
    let ordner = ordner();
    let name = a.name.clone();
    let erwartet = a.erwartet.clone();
    let sitzung = a.sitzung;
    let trocken = a.trocken.as_deref() == Some("1");
    let format = match projektformat(a.format.as_deref()) {
        Ok(format) => format,
        Err(antwort) => return *antwort,
    };
    // Sichern kanonisch: nur auf Wunsch. Ein unbekannter Wert ist ein Fehler des Aufrufers
    // und wird gesagt, statt still wie das Altformat zu wirken.
    let ablage_kanonisch = match a.ablage.as_deref() {
        None | Some("") => false,
        Some("kanonisch") => true,
        Some(_) => {
            return (
                StatusCode::BAD_REQUEST,
                "ablage kennt nur den Wert kanonisch",
            )
                .into_response();
        }
    };
    // Konfliktkopie kanonisch: eine Vorlage nur mit dem Wunsch nach kanonischer Ablage — sonst wäre sie ein
    // Parameter, der still nichts tut.
    let vorlage = a.vorlage.clone().filter(|v| !v.is_empty());
    if vorlage.is_some() && !ablage_kanonisch {
        return (
            StatusCode::BAD_REQUEST,
            "vorlage gibt es nur zusammen mit ablage=kanonisch",
        )
            .into_response();
    }
    let aus_live = match a.aus_live.as_deref() {
        None | Some("") => None,
        Some(wort) => match super::seq_kontext::adresse(wort) {
            Some(platz) if erwartet.as_deref() == Some(REVISION_NEU) && !trocken => {
                Some((platz, name.clone()))
            }
            Some(_) => None,
            None => {
                return (StatusCode::BAD_REQUEST, "ausLive ist global oder a bis p")
                    .into_response();
            }
        },
    };
    match (sitzung, a.verlaufsfach.as_deref()) {
        (Some(sitzung), None) => bearbeitung::teile_fach(&name, sitzung, None),
        (Some(gast), Some(wunsch)) => {
            let nummer = match wunsch {
                "offen" => None,
                nummer => match nummer.parse() {
                    Ok(nummer) => Some(nummer),
                    Err(_) => {
                        let satz = "verlaufsfach ist offen oder die Sitzungsnummer eines Fensters";
                        return (StatusCode::BAD_REQUEST, satz).into_response();
                    }
                },
            };
            // Ist es gerade nirgends offen, bleibt es beim letzten Fenster: Kommt es wieder, liegt dort sein ganzer Verlauf.
            if let Some(fenster) = state.seq_kontext.fenster_mit(&name, nummer, gast) {
                bearbeitung::teile_fach(&name, gast, Some(fenster));
            }
        }
        (None, _) => {}
    }
    if format == ProjektFormat::Bearbeitung
        && let Ok(wunsch) =
            serde_json::from_str::<serde_json::Value>(rumpf.trim_start_matches('\u{feff}'))
        && wunsch
            .get("tat")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|t| ableitung::TATEN.contains(&t))
    {
        return ableitung::antwort(&state, ordner, name, wunsch, erwartet, sitzung, trocken).await;
    }
    // Die Tonhöhentat geht ihren eigenen Weg: Sie liest eine Audiodatei und
    // braucht dafür die Wurzelliste aus dem Zustand, den der gemeinsame Schreibweg
    // darunter bewusst nicht kennt. Jede andere Bearbeitungstat rechnet auf dem
    // Dokument allein.
    if format == ProjektFormat::Bearbeitung
        && !trocken
        && let Some(wunsch) = tonhoehe_wunsch(&rumpf)
    {
        return antwort_tonhoehe_sichern(&state, ordner, name, wunsch, erwartet, sitzung).await;
    }
    // Eine neue Aufnahme für ein Gerät.
    let rumpf = if format == ProjektFormat::Bearbeitung && !trocken {
        match geraet_taten::mit_quellenkopf(&state, rumpf).await {
            Ok(rumpf) => rumpf,
            Err(antwort) => return *antwort,
        }
    } else {
        rumpf
    };
    // Das Format einer Quelle liest die Engine aus dem Kopf ihrer Datei — und öffnet dafür nur,
    // was `loadTrack` auch öffnen dürfte.
    let fuer_koepfe = Arc::clone(&state);
    let erlaubnis: Erlaubnis =
        Arc::new(move |orte: &[String]| crate::server::ws::pfade_erlaubt(orte, &fuer_koepfe));
    let antwort = sichere_in_reihe(
        state.ressourcen(),
        Sicherung {
            ordner,
            name,
            rumpf,
            erwartet,
            format,
            sitzung,
            trocken,
            ablage_kanonisch,
            vorlage,
            erlaubnis,
        },
    )
    .await;
    if let Some((platz, projekt)) = aus_live
        && antwort.status() == StatusCode::OK
    {
        let stand = antwort
            .headers()
            .get(EDIT_REVISION_KOPF)
            .and_then(|wert| wert.to_str().ok()?.parse().ok())
            .unwrap_or(0);
        state
            .geraete_folger
            .binde_abzug(platz.index(), &projekt, stand);
    }
    antwort
}

// ── Das Format einer Quelle aus dem Kopf ihrer Datei
//
// Die Fläche schreibt nur `dauerS`.
//
// Die Engine misst selbst, statt sich die Zahl sagen zu lassen.

/// Wie viele Dateiköpfe ein einzelnes Sichern höchstens liest; was darüber liegt, folgt beim nächsten.
const KOPF_HOECHSTENS: usize = 64;

/// Was die Köpfe sagen: Ort der Datei (Schrägstriche vereinheitlicht) → Format.
pub(super) type Quellkoepfe = HashMap<String, crate::projekt::SourceFormat>;

/// Derselbe Ortsvergleich wie in `migration::source`: `\` und `/` sind derselbe Ort.
fn ortsschluessel(ort: &str) -> String {
    ort.replace('\\', "/")
}

/// Eine Quelle ohne Format, deren Datei es gibt — mit dem, woran sich die Datei wiedererkennen lässt.
#[derive(Debug, Clone, PartialEq)]
struct Kopfwunsch {
    ort: String,
    laenge: u64,
    geaendert: Option<std::time::SystemTime>,
}

/// Fragt der Sicherungslauf nach Köpfen, oder kennt er sie schon?
enum Kopfwissen<'a> {
    Fragen(&'a mut Vec<Kopfwunsch>),
    Bekannt(&'a Quellkoepfe),
}

/// Welche Orte die Engine für ein Projekt öffnen darf: je Ort der aufgelöste Pfad oder `None`.
///
/// Im Betrieb ist das `ws::pfade_erlaubt` — dieselbe Regel wie für `loadTrack`. Als Wert, damit
/// ein Test den echten Weg fahren kann, ohne einen `AppState` zu bauen (wie der Broker daneben).
type Erlaubnis = Arc<dyn Fn(&[String]) -> Vec<Option<PathBuf>> + Send + Sync>;

/// Dateien, deren Kopf sich nicht lesen liess — gemerkt mit Länge und Änderungszeit, damit nicht
/// jede Autosicherung dieselbe kaputte oder verbotene Datei erneut versucht. Ändert sich die Datei,
/// wird sie wieder versucht; nach einem Neustart der Engine ebenso.
static KOPF_VERGEBLICH: OnceLock<Mutex<Vergeblich>> = OnceLock::new();

/// Ort → Länge und Änderungszeit der Datei beim vergeblichen Versuch.
type Vergeblich = HashMap<String, (u64, Option<std::time::SystemTime>)>;

fn kopf_vergeblich() -> std::sync::MutexGuard<'static, Vergeblich> {
    KOPF_VERGEBLICH
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Nur `Imported`. Eine abgeleitete Quelle (gerenderte Tonhöhe, Stem, gedämpftes Spektrum)
/// entsteht in einer Tat der Engine, und ihr Rückgängig-Schritt nennt sie so, wie die Tat sie
/// hinterliess.
fn kopfwuensche(dokument: &Project) -> Vec<Kopfwunsch> {
    let vergeblich = kopf_vergeblich();
    dokument
        .sources
        .iter()
        .filter(|quelle| {
            quelle.format.is_none()
                && matches!(quelle.origin, crate::projekt::SourceOrigin::Imported)
        })
        .filter_map(|quelle| {
            // Nach einem Netzpfad fragt hier niemand die Platte: Schon das meldet Windows bei dem genannten Server an, und eine
            // zugeschickte Projektdatei nennt ihn. Ob er zu einer eigenen Freigabe gehört, sagt gleich danach die Erlaubnis in
            // `koepfe_lesen`.
            if crate::server::ws::ist_netzpfad(Path::new(&quelle.location)) {
                let neu = !vergeblich.contains_key(&ortsschluessel(&quelle.location));
                return neu.then(|| Kopfwunsch {
                    ort: quelle.location.clone(),
                    laenge: 0,
                    geaendert: None,
                });
            }
            let meta = std::fs::metadata(&quelle.location).ok()?;
            let wunsch = Kopfwunsch {
                ort: quelle.location.clone(),
                laenge: meta.len(),
                geaendert: meta.modified().ok(),
            };
            let schon = vergeblich.get(&ortsschluessel(&wunsch.ort))
                == Some(&(wunsch.laenge, wunsch.geaendert));
            (meta.is_file() && !schon).then_some(wunsch)
        })
        .take(KOPF_HOECHSTENS)
        .collect()
}

/// Trägt nach, was die Köpfe sagen, und nennt die Quellen, die dabei ein Format bekamen.
///
/// Ein Clip über dem Dateiende hindert die Länge nicht: Für eine importierte Quelle prüft das
/// Modell den Audioausschnitt nicht gegen die Länge (`validation.rs`) — die Fläche rastet einen
/// abgelegten Titel auf das nächste Sechzehntel und lässt mit „Trotzdem ersetzen“ Clips über eine
/// kürzere Ersatzdatei stehen.
///
/// Was das Modell weiter gegen die Länge prüft, steht woanders: Abspielposition, Cue und Loop eines
/// Decks, der Anker eines Beatgrids, der Kontext einer Dehnung, ein Analyse- oder
/// Bearbeitungsbereich.
fn trage_formate_nach(dokument: &mut Project, koepfe: &Quellkoepfe) -> Vec<ObjectId> {
    let kandidaten: Vec<(usize, crate::projekt::SourceFormat)> = dokument
        .sources
        .iter()
        .enumerate()
        .filter(|(_, quelle)| {
            quelle.format.is_none()
                && matches!(quelle.origin, crate::projekt::SourceOrigin::Imported)
        })
        .filter_map(|(index, quelle)| {
            koepfe
                .get(&ortsschluessel(&quelle.location))
                .map(|kopf| (index, kopf.clone()))
        })
        .collect();
    if kandidaten.is_empty() {
        return Vec::new();
    }
    let vorher_gueltig = dokument.validate().is_ok();
    for (index, kopf) in &kandidaten {
        dokument.sources[*index].format = Some(kopf.clone());
    }
    if vorher_gueltig && dokument.validate().is_err() {
        // Mindestens eine Länge passt nicht zu einem Clip: einzeln prüfen, welche.
        for (index, _) in &kandidaten {
            dokument.sources[*index].format = None;
        }
        for (index, kopf) in &kandidaten {
            dokument.sources[*index].format = Some(kopf.clone());
            if dokument.validate().is_ok() {
                continue;
            }
            dokument.sources[*index].format = Some(crate::projekt::SourceFormat {
                frames: None,
                ..kopf.clone()
            });
            if dokument.validate().is_err() {
                dokument.sources[*index].format = None;
            }
        }
    }
    kandidaten
        .iter()
        .filter(|(index, _)| dokument.sources[*index].format.is_some())
        .map(|(index, _)| dokument.sources[*index].id.clone())
        .collect()
}

/// Was in `vorher` noch ohne Format steht und in `neu` eines hat, steht danach auf beiden Seiten.
///
/// Ein gemessenes Format ist kein Schritt und keine Klangänderung.
fn gleiche_gemessene_formate_an(vorher: &mut Project, neu: &Project) {
    for alt in vorher.sources.iter_mut().filter(|alt| {
        alt.format.is_none() && matches!(alt.origin, crate::projekt::SourceOrigin::Imported)
    }) {
        if let Some(format) = neu
            .sources
            .iter()
            .find(|quelle| quelle.id == alt.id)
            .and_then(|quelle| quelle.format.clone())
        {
            alt.format = Some(format);
        }
    }
}

/// Köpfe, die schon gelesen sind — Ort → Länge und Änderungszeit der Datei, dazu ihr Format.
///
/// Die kanonische Sicht einer Datei im Altformat hält von keiner Quelle ein Format auf der
/// Platte; ohne dieses Gedächtnis öffnete jedes Lesen jede Audiodatei neu. Ändert sich die Datei,
/// wird sie wieder gelesen; nach einem Neustart der Engine ebenso.
static KOPF_BEKANNT: OnceLock<Mutex<Bekannt>> = OnceLock::new();

type Bekannt = HashMap<
    String,
    (
        u64,
        Option<std::time::SystemTime>,
        crate::projekt::SourceFormat,
    ),
>;

/// Mehr Köpfe merkt sich die Engine nicht; darüber fängt das Gedächtnis von vorn an.
const KOPF_BEKANNT_HOECHSTENS: usize = 4096;

fn kopf_bekannt() -> std::sync::MutexGuard<'static, Bekannt> {
    KOPF_BEKANNT
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Liest die gewünschten Köpfe — nacheinander, im Haushalt, unter der Haltung der Datei.
///
/// Was sich nicht lesen lässt (verbotener Ort, gesperrte oder kaputte Datei), bleibt ohne Format
/// und wird gemerkt; das Sichern scheitert daran nie.
async fn koepfe_lesen(
    broker: &Laufzeitbroker,
    erlaubnis: &Erlaubnis,
    wuensche: Vec<Kopfwunsch>,
) -> Quellkoepfe {
    let orte: Vec<String> = wuensche.iter().map(|wunsch| wunsch.ort.clone()).collect();
    let erlaubt = erlaubnis(&orte);
    let mut koepfe = Quellkoepfe::new();
    for (wunsch, pfad) in wuensche.into_iter().zip(erlaubt) {
        let schluessel = ortsschluessel(&wunsch.ort);
        let Some(pfad) = pfad else {
            kopf_vergeblich().insert(schluessel, (wunsch.laenge, wunsch.geaendert));
            continue;
        };
        // Ein erlaubter Netzpfad: Erst jetzt nennt die Platte Länge und Änderungszeit.
        let wunsch = match std::fs::metadata(&pfad) {
            Ok(meta) if wunsch.geaendert.is_none() => Kopfwunsch {
                laenge: meta.len(),
                geaendert: meta.modified().ok(),
                ..wunsch
            },
            _ => wunsch,
        };
        let gemerkt = kopf_bekannt()
            .get(&schluessel)
            .filter(|(laenge, geaendert, _)| {
                *laenge == wunsch.laenge && *geaendert == wunsch.geaendert
            })
            .map(|(_, _, format)| format.clone());
        if let Some(format) = gemerkt {
            koepfe.insert(schluessel, format);
            continue;
        }
        match super::wellen::quellenkopf(broker, pfad).await {
            Ok((kopf, _haltung)) if kopf.abtastrate > 0 && kopf.kanaele > 0 => {
                let format = crate::projekt::SourceFormat {
                    sample_rate: kopf.abtastrate,
                    channels: kopf.kanaele,
                    frames: kopf.frames.filter(|frames| *frames > 0),
                };
                {
                    let mut bekannt = kopf_bekannt();
                    if bekannt.len() >= KOPF_BEKANNT_HOECHSTENS {
                        bekannt.clear();
                    }
                    bekannt.insert(
                        schluessel.clone(),
                        (wunsch.laenge, wunsch.geaendert, format.clone()),
                    );
                }
                koepfe.insert(schluessel, format);
            }
            Err(Brokerfehler::Abgewiesen(_)) => {}
            _ => {
                kopf_vergeblich().insert(schluessel, (wunsch.laenge, wunsch.geaendert));
            }
        }
    }
    koepfe
}

/// Die Antwort auf `GET /projekt?…&format=kanonisch` aus einem gelesenen Stand.
fn antwort_kanonisch(stand: &KanonischerStand) -> Response {
    let version = stand.projekt.schema_version;
    let text = match stand.text() {
        Ok(text) => text,
        Err(grund) => return (StatusCode::INTERNAL_SERVER_ERROR, grund).into_response(),
    };
    let mut antwort = json_kanonisch(text, &stand.revision, stand.ursprung);
    // Der Formatkopf nennt die Version dieses Dokuments, wo sie von der Grundversion
    // abweicht.
    if version != crate::projekt::SCHEMA_VERSION
        && let Ok(wert) = header::HeaderValue::from_str(&format!("hades-project;version={version}"))
    {
        antwort
            .headers_mut()
            .insert(axum::http::HeaderName::from_static(FORMAT_KOPF), wert);
    }
    mit_edit_revision(antwort, stand.projekt.edit_revision)
}

/// Die Dateiköpfe, die einem Projekt noch fehlen — für den Weg, der es schon in der Hand hat: Die Zeitlinie eines
/// Arrangements braucht die Abtastrate jeder Quelle, denn ohne sie kennt der Übersetzer weder den Quellframe eines
/// `ClipStart` noch das Fenster seiner Leihe, und ein Schnitt-v2-Dokument trägt kein Format.
pub(super) struct Kopfbedarf(Vec<Kopfwunsch>);

/// `None`: Jede Quelle nennt ihr Format, oder ihre Datei hat schon einmal keines hergegeben.
pub(super) fn fehlende_koepfe(projekt: &Project) -> Option<Kopfbedarf> {
    let wuensche = kopfwuensche(projekt);
    (!wuensche.is_empty()).then_some(Kopfbedarf(wuensche))
}

/// Liest sie wie beim Sichern: im Haushalt, unter der Haltung der Datei, nur an erlaubten Orten.
pub(super) async fn koepfe_holen(state: &Arc<AppState>, bedarf: Kopfbedarf) -> Quellkoepfe {
    let fuer_koepfe = Arc::clone(state);
    let erlaubnis: Erlaubnis =
        Arc::new(move |orte: &[String]| crate::server::ws::pfade_erlaubt(orte, &fuer_koepfe));
    koepfe_lesen(state.ressourcen(), &erlaubnis, bedarf.0).await
}

/// Trägt sie in dieses Modell ein — dieselbe Sicht wie [`kanonisch_lesen_mit_koepfen`]. Geschrieben wird nichts.
pub(super) fn koepfe_eintragen(projekt: &mut Project, koepfe: &Quellkoepfe) {
    trage_formate_nach(projekt, koepfe);
}

/// `GET /projekt?…&format=kanonisch` — die Sicht nennt das Format jeder lesbaren Quelle.
///
/// Hält das gelesene Dokument importierte Quellen ohne Format, deren Datei da ist, liest die
/// Engine ihre Köpfe — derselbe Weg wie beim Sichern (Haushalt, Haltung, nur erlaubte Orte,
/// [`koepfe_lesen`]) — und trägt sie in die Antwort ein. Die Datei bleibt, wie sie ist, die
/// Revision ist ihre.
async fn kanonisch_lesen_mit_koepfen(
    broker: &Laufzeitbroker,
    erlaubnis: &Erlaubnis,
    ordner: PathBuf,
    name: String,
) -> Response {
    let abgebrochen = |fehler: &Brokerfehler| {
        warn!(%fehler, "Projekt-Leser abgebrochen");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Lesen abgebrochen - bitte noch einmal",
        )
            .into_response()
    };
    // Den Text baut der Auftrag, der liest: Er ist Rechenarbeit und gehört nicht auf einen Kernfaden der Laufzeit.
    let erster = broker
        .ausfuehren(projekt_io_bedarf(), move |_| {
            Ok::<_, String>(match lies_kanonisch_in(&ordner, &name) {
                Ok(Some(stand)) => {
                    let wuensche = kopfwuensche(&stand.projekt);
                    if wuensche.is_empty() {
                        Err(antwort_kanonisch(&stand))
                    } else {
                        Ok((stand, wuensche))
                    }
                }
                Ok(None) => Err(nichts()),
                Err(grund) => Err((
                    platten_status(&grund, StatusCode::UNPROCESSABLE_ENTITY),
                    format!("Projekt nicht kanonisch ladbar: {grund}"),
                )
                    .into_response()),
            })
        })
        .await;
    let (mut stand, wuensche) = match erster {
        Ok(Ok(paar)) => paar,
        Ok(Err(antwort)) => return antwort,
        Err(fehler) => return abgebrochen(&fehler),
    };
    let koepfe = koepfe_lesen(broker, erlaubnis, wuensche).await;
    // Nachtragen heisst prüfen und neu darstellen: Rechenarbeit, also wieder im Haushalt.
    match broker
        .ausfuehren(projekt_io_bedarf(), move |_| {
            trage_formate_nach(&mut stand.projekt, &koepfe);
            Ok::<_, String>(antwort_kanonisch(&stand))
        })
        .await
    {
        Ok(antwort) => antwort,
        Err(fehler) => abgebrochen(&fehler),
    }
}

/// Was ein `PUT /projekt` an Arbeit mitbringt - gebündelt, damit es als Ganzes durch Reihe und Haushalt wandern kann.
struct Sicherung {
    ordner: PathBuf,
    name: String,
    rumpf: String,
    erwartet: Option<String>,
    format: ProjektFormat,
    sitzung: Option<u32>,
    trocken: bool,
    /// Sichern kanonisch: eine Datei im Altformat oder eine neue wird kanonisch abgelegt.
    ablage_kanonisch: bool,
    /// Konfliktkopie kanonisch: die Projektdatei, deren Dokument eine neue Datei als Grundlage nimmt.
    vorlage: Option<String>,
    /// Welche Audiodateien für die Formate der Quellen geöffnet werden dürfen.
    erlaubnis: Erlaubnis,
}

/// Eine Reihe je Projektdatei, vor dem Haushalt.
///
/// Die Reihe stellt an, was ohnehin nacheinander schreiben muss.
static REIHEN: OnceLock<Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>> = OnceLock::new();

fn reihe_fuer(ziel: &Path) -> Arc<tokio::sync::Mutex<()>> {
    let tafel = REIHEN.get_or_init(|| Mutex::new(HashMap::new()));
    let mut tafel = tafel.lock().unwrap_or_else(|e| e.into_inner());
    Arc::clone(tafel.entry(ziel.to_path_buf()).or_default())
}

/// Die Antwort auf einen Auftrag, den der Haushalt nicht ausgeführt hat.
///
/// Eine Abweisung ist keine kaputte Engine. `Abgewiesen` heisst: Der Haushalt hat den Auftrag nicht angenommen, weil gerade
/// zu viele offen sind.
fn antwort_fuer_abbruch(fehler: &Brokerfehler) -> Response {
    match fehler {
        Brokerfehler::Abgewiesen(_) => {
            let mut antwort = (
                StatusCode::SERVICE_UNAVAILABLE,
                "Die Engine hat gerade zu viele Projektauftraege offen - bitte noch einmal",
            )
                .into_response();
            antwort
                .headers_mut()
                .insert(header::RETRY_AFTER, header::HeaderValue::from_static("1"));
            antwort
        }
        // Der Blocking-Thread ist gestorben (Panic).
        _ => (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Schreiben abgebrochen - bitte noch einmal",
        )
            .into_response(),
    }
}

/// Der Weg eines `PUT`: erst die Reihe dieser Datei, dann der Haushalt, dann das Schreiben.
async fn sichere_in_reihe(broker: &Laufzeitbroker, auftrag: Sicherung) -> Response {
    let Sicherung {
        ordner,
        name,
        rumpf,
        erwartet,
        format,
        sitzung,
        trocken,
        ablage_kanonisch,
        vorlage,
        erlaubnis,
    } = auftrag;
    // Ein verbotener Name hat keine Datei und damit keine Reihe: Er geht ungebremst weiter und bekommt seine 404.
    let reihe = datei_in(&ordner, &name).map(|ziel| reihe_fuer(&ziel));
    let _platz = match &reihe {
        Some(reihe) => Some(reihe.lock().await),
        None => None,
    };
    // Der Rumpf wandert höchstens zweimal in den Haushalt — geteilt, nicht kopiert.
    let rumpf: Arc<str> = Arc::from(rumpf);
    // Erster Durchlauf: Er schreibt, wenn keine Quelle ein Format braucht — sonst nennt er sie.
    let erster = {
        let (ordner, name, rumpf, erwartet, vorlage) = (
            ordner.clone(),
            name.clone(),
            Arc::clone(&rumpf),
            erwartet.clone(),
            vorlage.clone(),
        );
        broker
            .ausfuehren(projekt_io_bedarf(), move |_| {
                let mut wuensche = Vec::new();
                let antwort = antwort_sichern_mit_koepfen(
                    &ordner,
                    &name,
                    &rumpf,
                    erwartet.as_deref(),
                    format,
                    sitzung,
                    trocken,
                    ablage_kanonisch,
                    vorlage.as_deref(),
                    Kopfwissen::Fragen(&mut wuensche),
                );
                Ok::<_, String>((antwort, wuensche))
            })
            .await
    };
    let wuensche = match erster {
        Ok((antwort, wuensche)) if wuensche.is_empty() => return antwort,
        Ok((_, wuensche)) => wuensche,
        Err(e) => {
            warn!(fehler = %e, "Projekt-Schreiber abgebrochen");
            return antwort_fuer_abbruch(&e);
        }
    };
    // Die Köpfe liest der asynchrone Teil — unter derselben Reihe, also ohne dass ein anderer
    // Schreiber dieser Datei dazwischenkäme —, der zweite Durchlauf rechnet neu und schreibt.
    let koepfe = koepfe_lesen(broker, &erlaubnis, wuensche).await;
    match broker
        .ausfuehren(projekt_io_bedarf(), move |_| {
            Ok::<_, String>(antwort_sichern_mit_koepfen(
                &ordner,
                &name,
                &rumpf,
                erwartet.as_deref(),
                format,
                sitzung,
                trocken,
                ablage_kanonisch,
                vorlage.as_deref(),
                Kopfwissen::Bekannt(&koepfe),
            ))
        })
        .await
    {
        Ok(antwort) => antwort,
        Err(e) => {
            warn!(fehler = %e, "Projekt-Schreiber abgebrochen");
            antwort_fuer_abbruch(&e)
        }
    }
}

/// Sichern kanonisch: das kanonische Dokument für einen Altformat-Rumpf, wenn die Datei noch im Altformat liegt
/// oder es sie noch nicht gibt. Dazu, ob es neu angelegt wird.
///
/// Eine neue Datei ist der migrierte Rumpf selbst.
fn erste_kanonische_ablage(
    ordner: &Path,
    name: &str,
    wert: &serde_json::Value,
    sauber: &str,
    erwartet: &str,
    vorlage: Option<&str>,
) -> Result<(Project, bool, Option<bool>), String> {
    let pfad = datei_in(ordner, name).ok_or("Projektname verboten")?;
    let identitaet = pfad.to_string_lossy().into_owned();
    let neu = erwartet == REVISION_NEU || !pfad.exists();
    let mut aus_vorlage = None;
    let projekt = if neu {
        match vorlage.map(|v| vorlage_mit_rumpf(ordner, v, wert, &identitaet)) {
            Some(Ok(projekt)) => {
                aus_vorlage = Some(true);
                projekt
            }
            Some(Err(grund)) => {
                warn!(name, %grund, "Vorlage der Kopie nicht lesbar - die Kopie traegt nur die Flaeche");
                aus_vorlage = Some(false);
                migration::decode(sauber, &identitaet)?
            }
            None => migration::decode(sauber, &identitaet)?,
        }
    } else {
        let text =
            std::fs::read_to_string(&pfad).map_err(|e| format!("Altdatei nicht lesbar: {e}"))?;
        let mut projekt = migration::decode(&text, &identitaet)?;
        migration::merge_cut_v2(&mut projekt, wert, &identitaet)?;
        projekt
    };
    projekt.validate()?;
    Ok((projekt, neu, aus_vorlage))
}

/// Das Dokument der Vorlage mit dem Rumpf der Fläche darin — für die Kopie aus „Beide behalten“.
///
/// Die Vorlage darf im Altformat oder kanonisch liegen (`migration::decode` nimmt beides, ein BOM wird abgeschnitten).
/// Ihre Kennungen bleiben, wie sie sind: Muster, Bahnen und Quellen der Kopie heissen wie im Original, darum findet die
/// Rolle ihr Muster dort wieder.
fn vorlage_mit_rumpf(
    ordner: &Path,
    vorlage: &str,
    wert: &serde_json::Value,
    identitaet: &str,
) -> Result<Project, String> {
    let pfad = datei_in(ordner, vorlage).ok_or("Vorlagenname verboten")?;
    let text = std::fs::read_to_string(&pfad).map_err(|e| format!("Vorlage nicht lesbar: {e}"))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let mut projekt = migration::decode(text, &pfad.to_string_lossy())?;
    migration::merge_cut_v2(&mut projekt, wert, identitaet)?;
    projekt.validate()?;
    Ok(projekt)
}

/// Nennt der Rumpf eines `PUT` ein Schema oder eine Schemaversion? `None`, wenn er kein JSON-Objekt ist. Alles andere wird
/// überlesen, ohne einen Baum zu bauen.
fn rumpf_versioniert(rumpf: &str) -> Option<bool> {
    /// Steht das Feld da? Auch `null` zählt, wie bei `Value::get`.
    #[derive(Default)]
    struct Da(bool);
    impl<'de> serde::Deserialize<'de> for Da {
        fn deserialize<D: serde::Deserializer<'de>>(quelle: D) -> Result<Self, D::Error> {
            serde::de::IgnoredAny::deserialize(quelle).map(|_| Da(true))
        }
    }
    #[derive(serde::Deserialize)]
    struct Kopf {
        #[serde(default)]
        schema: Da,
        #[serde(default, rename = "schemaVersion")]
        version: Da,
    }
    // Nur für ein Objekt (eine Reihung lässe der abgeleitete Leser positionsweise zu). Scheitert der schnelle Weg — ein
    // doppeltes Kopffeld, kaputtes JSON —, urteilt der ganze Baum, damit das Urteil dasselbe bleibt.
    if rumpf.trim_start().starts_with('{')
        && let Ok(kopf) = serde_json::from_str::<Kopf>(rumpf)
    {
        return Some(kopf.schema.0 || kopf.version.0);
    }
    match serde_json::from_str::<serde_json::Value>(rumpf) {
        Ok(serde_json::Value::Object(felder)) => {
            Some(felder.contains_key("schema") || felder.contains_key("schemaVersion"))
        }
        _ => None,
    }
}

const OHNE_ERWARTET: &str =
    "erwartet fehlt - jedes PUT nennt den Stand, auf den es schreibt (Revision oder neu)";

/// Die Antwort auf `PUT /projekt` — mit dem Ordner als Argument, aus
/// demselben Grund wie bei `antwort_lesen`.
///
/// Ohne `erwartet` wird nicht geschrieben. Die Prüfung steht vor der
/// Rumpfprüfung: Eine Anfrage, die den Stand nicht nennt, ist unvollständig, egal
/// wie gut ihr Rumpf ist.
#[cfg(test)]
fn antwort_sichern(ordner: &Path, name: &str, rumpf: &str, erwartet: Option<&str>) -> Response {
    antwort_sichern_mit_format(ordner, name, rumpf, erwartet, ProjektFormat::Legacy, None)
}

#[cfg(test)]
pub(in crate::server) fn anlegen_fuer_test(
    ordner: &Path,
    name: &str,
    projekt: &crate::projekt::Project,
) -> String {
    schreibe_kanonisch_geprueft_in(ordner, name, projekt, Some(REVISION_NEU)).expect("anlegen")
}

/// Schreibt ein kanonisches Projekt auf einen erwarteten Stand, an den Taten vorbei.
#[cfg(test)]
pub(in crate::server) fn schreibe_fuer_test(
    ordner: &Path,
    name: &str,
    projekt: &crate::projekt::Project,
    erwartet: &str,
) -> String {
    schreibe_kanonisch_geprueft_in(ordner, name, projekt, Some(erwartet)).expect("schreiben")
}

#[cfg(test)]
pub(in crate::server) fn bearbeiten_fuer_test(
    ordner: &Path,
    name: &str,
    tat: &serde_json::Value,
    erwartet: &str,
    sitzung: Option<u32>,
) -> Response {
    antwort_bearbeitung_sichern(ordner, name, &tat.to_string(), Some(erwartet), sitzung)
}

#[cfg(test)]
fn antwort_sichern_mit_format(
    ordner: &Path,
    name: &str,
    rumpf: &str,
    erwartet: Option<&str>,
    format: ProjektFormat,
    sitzung: Option<u32>,
) -> Response {
    antwort_sichern_ausfuehrlich(ordner, name, rumpf, erwartet, format, sitzung, false)
}

/// Der Weg ohne Wissen aus den Dateiköpfen.
///
/// `#[cfg(test)]`: Der Betriebsweg ist [`sichere_in_reihe`]; er liest die Köpfe der Quellen
/// ohne Format und ruft [`antwort_sichern_mit_koepfen`]. Die Tests, die sich für den
/// Revisionsvertrag, den Trockenlauf oder die Historie interessieren, brauchen keine Audiodatei.
#[cfg(test)]
fn antwort_sichern_ausfuehrlich(
    ordner: &Path,
    name: &str,
    rumpf: &str,
    erwartet: Option<&str>,
    format: ProjektFormat,
    sitzung: Option<u32>,
    trocken: bool,
) -> Response {
    let ohne = Quellkoepfe::new();
    antwort_sichern_mit_koepfen(
        ordner,
        name,
        rumpf,
        erwartet,
        format,
        sitzung,
        trocken,
        false,
        None,
        Kopfwissen::Bekannt(&ohne),
    )
}

/// Dieselbe Antwort — oder, mit `trocken`, nur die Auskunft, was geschähe.
///
/// `koepfe`: Mit [`Kopfwissen::Fragen`] schreibt der Lauf nicht, wenn das fertige Dokument
/// Quellen ohne Format hält, deren Datei da ist — er nennt sie und kehrt zurück (die Antwort ist
/// dann ein Platzhalter, den niemand sendet). Mit [`Kopfwissen::Bekannt`] trägt er nach, was die
/// Köpfe sagen, und schreibt.
#[allow(clippy::too_many_arguments)]
fn antwort_sichern_mit_koepfen(
    ordner: &Path,
    name: &str,
    rumpf: &str,
    erwartet: Option<&str>,
    format: ProjektFormat,
    sitzung: Option<u32>,
    trocken: bool,
    ablage_kanonisch: bool,
    vorlage: Option<&str>,
    koepfe: Kopfwissen<'_>,
) -> Response {
    if matches!(format, ProjektFormat::Ebene | ProjektFormat::Herkunft) {
        return (
            StatusCode::BAD_REQUEST,
            "format=ebene und format=herkunft sind reine Lesesichten",
        )
            .into_response();
    }
    if trocken && !matches!(format, ProjektFormat::Legacy | ProjektFormat::Kanonisch) {
        return (
            StatusCode::BAD_REQUEST,
            "trocken gibt es nur für die Dokumentformate legacy und kanonisch - die Taten \
             der Engine (bearbeitung, timing, automation, freeze, raster) rechnen selbst",
        )
            .into_response();
    }
    if format == ProjektFormat::Automation {
        return antwort_automation_sichern(ordner, name, rumpf, erwartet, sitzung);
    }
    if format == ProjektFormat::Freeze {
        return antwort_freeze_sichern(ordner, name, rumpf, erwartet, sitzung);
    }
    if format == ProjektFormat::Timing {
        return antwort_timing_sichern(ordner, name, rumpf, erwartet, sitzung);
    }
    if format == ProjektFormat::Bearbeitung {
        return antwort_bearbeitung_sichern(ordner, name, rumpf, erwartet, sitzung);
    }
    if format == ProjektFormat::Raster {
        return antwort_raster_sichern(ordner, name, rumpf, erwartet, sitzung);
    }
    let erwartet = match erwartet {
        Some(erwartet) => erwartet,
        // Der Trockenlauf schreibt nicht und braucht darum keinen Stand, auf den er
        // schreiben könnte; das Schreiben danach verlangt ihn wie immer.
        None if trocken => "",
        None => return (StatusCode::BAD_REQUEST, OHNE_ERWARTET).into_response(),
    };
    let sauber = rumpf.strip_prefix('\u{feff}').unwrap_or(rumpf);
    let kein_objekt = || {
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "der Rumpf ist kein JSON-Objekt",
        )
            .into_response()
    };
    // Ein versioniertes Dokument wird stets als solches behandelt. Dadurch
    // kann ein neuer Client den Formatparameter nicht versehentlich vergessen
    // und eine unbekannte Zukunftsversion am Validator vorbeischreiben.
    let Some(versioniert) = rumpf_versioniert(sauber) else {
        return kein_objekt();
    };
    let kanonisch = format == ProjektFormat::Kanonisch || versioniert;
    // Den Baum über den ganzen Rumpf braucht nur, wer eine Fläche im Altformat hineinführt; ein kanonisches Dokument
    // liest gleich das Modell.
    let wert = if kanonisch {
        serde_json::Value::Null
    } else {
        match serde_json::from_str::<serde_json::Value>(sauber) {
            Ok(wert @ serde_json::Value::Object(_)) => wert,
            _ => return kein_objekt(),
        }
    };
    let mut projekt = if kanonisch {
        let identitaet = datei_in(ordner, name)
            .map(|pfad| pfad.to_string_lossy().into_owned())
            .unwrap_or_else(|| name.to_string());
        match migration::decode(sauber, &identitaet) {
            Ok(projekt) => Some(projekt),
            Err(grund) => {
                return (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    format!("Projektmodell ungueltig: {grund}"),
                )
                    .into_response();
            }
        }
    } else {
        None
    };
    let legacy_merge = if !kanonisch {
        datei_in(ordner, name)
            .and_then(|pfad| {
                let text = geduldig(|| std::fs::read_to_string(&pfad)).ok()?;
                Some((pfad, text))
            })
            .filter(|(_, text)| {
                serde_json::from_str::<serde_json::Value>(text)
                    .ok()
                    .and_then(|value| {
                        value
                            .get("schema")
                            .and_then(serde_json::Value::as_str)
                            .map(str::to_owned)
                    })
                    .as_deref()
                    == Some(SCHEMA)
            })
            .map(|(pfad, text)| {
                let identitaet = pfad.to_string_lossy();
                let mut project = migration::decode(&text, &identitaet)?;
                // Eine gemessene Länge verhindert das Sichern der Fläche nicht: Das Modell prüft
                // den Ausschnitt einer importierten Datei nicht gegen sie.
                migration::merge_cut_v2(&mut project, &wert, &identitaet)?;
                Ok::<_, String>(project)
            })
            .transpose()
    } else {
        Ok(None)
    };
    let mut legacy_merge = match legacy_merge {
        Ok(project) => project,
        Err(grund) => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("Schnittaenderung nicht in Projekt uebernehmbar: {grund}"),
            )
                .into_response();
        }
    };
    // Sichern kanonisch: Die Datei liegt noch im Altformat oder es gibt sie noch nicht. Mit
    // dem Wunsch des Aufrufers wird sie jetzt kanonisch.
    let mut neu_angelegt = false;
    let mut aus_vorlage = None;
    if ablage_kanonisch && !kanonisch && legacy_merge.is_none() {
        match erste_kanonische_ablage(ordner, name, &wert, sauber, erwartet, vorlage) {
            Ok((projekt, neu, vorlage_genommen)) => {
                legacy_merge = Some(projekt);
                neu_angelegt = neu;
                aus_vorlage = vorlage_genommen;
            }
            Err(grund) => {
                warn!(name, %grund, "Sichern kanonisch nicht moeglich - die Datei bleibt im Altformat");
            }
        }
    }
    // Der Dateifingerprint bindet das Schreiben an diesen einmal gelesenen
    // Stand. Auch alte Clients dürfen dessen numerischen Klangzähler nicht
    // unverändert lassen oder zurücksetzen, wenn sie den Inhalt ändern.
    let mut vorher = None;
    if projekt.is_some() || legacy_merge.is_some() {
        match lies_kanonisch_in(ordner, name) {
            Ok(stand) => vorher = stand.map(|stand| stand.projekt),
            Err(grund) if ablage::ist_gesperrt(&grund) => {
                return (StatusCode::SERVICE_UNAVAILABLE, grund).into_response();
            }
            Err(_) => {}
        }
    }
    // Ein Client, der das ganze Dokument schickt, hat meist ein einziges Objekt geändert. Die Muster, an denen sich
    // nichts tat, übernehmen das Blatt der Datei samt allem, was dazu schon gerechnet ist: Sie werden weder neu
    // geschrieben noch neu übersetzt.
    if let Some(alt) = vorher.as_ref()
        && let Some(neu) = projekt.as_mut().or(legacy_merge.as_mut())
    {
        crate::projekt::notenblatt::teile_blaetter(alt, neu);
    }
    // Bringt der Rumpf ein Format mit, das die Datei noch nicht hält.
    if let Some(alt) = vorher.as_mut()
        && let Some(neu) = projekt.as_ref().or(legacy_merge.as_ref())
    {
        gleiche_gemessene_formate_an(alt, neu);
    }
    if let (Some(alt), Some(neu)) = (vorher.as_ref(), projekt.as_ref().or(legacy_merge.as_ref()))
        && let Err(grund) = fx_bahnen_bei_freeze_unveraendert(alt, neu)
    {
        return (StatusCode::UNPROCESSABLE_ENTITY, grund).into_response();
    }
    if let (Some(alt), Some(neu)) = (vorher.as_ref(), projekt.as_ref().or(legacy_merge.as_ref()))
        && let Err(grund) = fx_effekte_bei_freeze_unveraendert(alt, neu)
    {
        return (StatusCode::UNPROCESSABLE_ENTITY, grund).into_response();
    }
    // Ein eingefrorenes Sequenzermuster: Was sein Record bewacht — Muster,
    // Audiovertretung, Patch, Tempo —, bleibt, wie es in der Datei steht.
    if let Some(neu) = projekt.as_ref().or(legacy_merge.as_ref())
        && let Err(grund) = vorher.as_ref().map_or_else(
            || crate::projekt::seq_freeze::validate_new_records(neu),
            |alt| crate::projekt::seq_freeze::schreiben_erlaubt(alt, neu),
        )
    {
        return (StatusCode::UNPROCESSABLE_ENTITY, grund).into_response();
    }
    if let Some(vorher) = vorher.as_ref()
        && let Some(neu) = projekt.as_mut().or(legacy_merge.as_mut())
    {
        erhoehe_geaenderten_klangstand(vorher, neu);
    }
    // Das Format einer Quelle kommt aus dem Kopf ihrer Datei — nach dem Klangzähler, denn ein
    // Messwert der Datei ist keine Klangänderung, und nicht im Trockenlauf, der nichts schreibt.
    if !trocken && let Some(neu) = projekt.as_mut().or(legacy_merge.as_mut()) {
        match koepfe {
            Kopfwissen::Fragen(wuensche) => {
                *wuensche = kopfwuensche(neu);
                if !wuensche.is_empty() {
                    return StatusCode::ACCEPTED.into_response();
                }
            }
            Kopfwissen::Bekannt(koepfe) => {
                trage_formate_nach(neu, koepfe);
                // Der Vergleich für die Historie sieht das Format auf beiden Seiten.
                if let Some(vorher) = vorher.as_mut() {
                    gleiche_gemessene_formate_an(vorher, neu);
                }
            }
        }
    }
    let neu = projekt.as_ref().or(legacy_merge.as_ref());
    // Der Trockenlauf endet hier: Das neue Dokument ist gerechnet und geprüft,
    // geschrieben wird nichts.
    if trocken {
        return antwort_trocken(name, sitzung, vorher.as_ref(), neu);
    }
    let ergebnis = if let Some(projekt) = neu {
        schreibe_kanonisch_geprueft_in(ordner, name, projekt, Some(erwartet))
    } else {
        schreibe_gepruef_in(ordner, name, sauber, Some(erwartet))
    };
    match ergebnis {
        Ok(revision) => {
            info!(name, bytes = sauber.len(), %revision, "Projekt gesichert");
            // Nach dem Schreiben, nicht davor: Ein Konflikt und ein Plattenfehler haben
            // nichts geschrieben, und ein Signal darüber schickte jede offene Oberfläche
            // umsonst an die Datei zurück.
            melde_geschrieben(
                name,
                if kanonisch { "kanonisch" } else { "legacy" },
                &revision,
                sitzung,
            );
            let (wort, mut grund) =
                merke_bearbeitung_mit_grund(name, sitzung, vorher.as_ref(), neu, &revision, None);
            // Ein kanonisch neu angelegtes Projekt hat keinen Vorgänger — aber auch kein Altformat,
            // und der Satz darüber wäre falsch.
            if neu_angelegt && vorher.is_none() {
                grund = Some(NEU_ANGELEGT_SATZ.to_string());
            }
            let stand = bearbeitung::stats(name, sitzung);
            let mut rumpf = bearbeitung_stand(&stand);
            rumpf["revision"] = serde_json::Value::String(revision.clone());
            let edit_revision = neu.map_or(0, |projekt| projekt.edit_revision);
            rumpf["editRevision"] = serde_json::json!(edit_revision);
            rumpf["bearbeitung"] = serde_json::Value::String(wort.into());
            // Warum der Dienst einen Schritt nicht kennt, steht dabei — und die
            // Altformat-Quittung trägt die Tiefe ebenfalls, damit Rolle, Bahn und Karte den
            // Schritt der Fläche sehen, ohne nachzufragen.
            if let Some(grund) = grund {
                rumpf["bearbeitungGrund"] = serde_json::Value::String(grund);
            }
            if let Some(genommen) = aus_vorlage {
                rumpf["vorlage"] = serde_json::Value::String(
                    if genommen {
                        "uebernommen"
                    } else {
                        "nichtLesbar"
                    }
                    .into(),
                );
            }
            // Was das Live-Klangladen an diesem Dokument je Spur korrigieren wird — mit Spur,
            // Art und Satz. Geschrieben ist es trotzdem: Eine Absage ließe den Schreibweg
            // hängen.
            if let Some(projekt) = neu {
                let hinweise = crate::projekt::klangvertrag::hinweise_aller(projekt);
                if !hinweise.is_empty() {
                    rumpf["klangHinweise"] = serde_json::json!(hinweise);
                }
            }
            let antwort = if kanonisch {
                // Was sich gegenüber `erwartet` geändert hat: Der Client liest sein eigenes Dokument nicht nach.
                let rumpf = match (vorher.as_ref(), neu) {
                    (Some(alt), Some(neu)) => {
                        verlauf::quittung(&rumpf, alt, neu, erwartet, &revision)
                    }
                    _ => rumpf.to_string(),
                };
                json_kanonisch(rumpf, &revision, "primary")
            } else {
                json_mit_revision(rumpf.to_string(), &revision)
            };
            mit_edit_revision(antwort, edit_revision)
        }
        // 409 und der fremde Stand dazu. Verloren geht dabei nichts.
        Err(SchreibFehler::Konflikt { revision, inhalt }) => {
            info!(name, ?revision, "Projekt nicht gesichert - Konflikt");
            let rumpf = serde_json::json!({
                "konflikt": true,
                "revision": revision,
                "inhalt": inhalt,
            })
            .to_string();
            (StatusCode::CONFLICT, json(rumpf)).into_response()
        }
        // Ein verbotener Name bekommt dieselbe 404 wie ein falsches Token.
        Err(SchreibFehler::Variante(write)) => favoriten::response(*write, sitzung),
        Err(SchreibFehler::NameVerboten) => nichts(),
        Err(SchreibFehler::Platte(grund)) => {
            error!(name, %grund, "Projekt nicht gesichert");
            (
                platten_status(&grund, StatusCode::INTERNAL_SERVER_ERROR),
                grund,
            )
                .into_response()
        }
    }
}

/// `DELETE /projekt?name=…`
pub(super) async fn loeschen(
    State(state): State<Arc<AppState>>,
    Query(a): Query<NameAnfrage>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return nichts();
    }
    let ordner = ordner();
    let name = a.name;
    let name_fuer_arbeit = name.clone();
    let ergebnis = state
        .ressourcen()
        .ausfuehren(projekt_io_bedarf(), move |_| {
            Ok::<_, String>(loesche_geprueft_in(&ordner, &name_fuer_arbeit))
        })
        .await;
    match ergebnis {
        Err(fehler) => {
            warn!(%fehler, "Projekt-Loescher abgebrochen");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Loeschen abgebrochen - bitte noch einmal",
            )
                .into_response()
        }
        Ok(Ok(Some(kennung))) => {
            let kennung = Some(kennung).filter(|k| !k.is_empty());
            if kennung.is_some() {
                info!(%name, "Projekt in den Papierkorb gelegt");
            }
            bearbeitung::vergiss(&name);
            json(serde_json::json!({ "geloescht": kennung }).to_string())
        }
        Ok(Ok(None)) => nichts(),
        Ok(Err(grund)) => {
            error!(%name, %grund, "Projekt nicht geloescht");
            let status = if grund == favoriten::DELETE_PROTECTED {
                StatusCode::CONFLICT
            } else {
                platten_status(&grund, StatusCode::INTERNAL_SERVER_ERROR)
            };
            (status, grund).into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ein eigener Ordner je Test und je Prozess.
    fn tempordner(was: &str) -> crate::testordner::Testordner {
        crate::testordner::Testordner::neu(&format!(
            "projekte-{was}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ))
    }

    const FLAECHE: &str = r#"{"v":2,"tempo":124,"masterDb":-3,"spuren":[],"clips":[]}"#;

    /// Sichern ohne Erwartung — der kurze Weg fuer die Tests, die sich fuer
    /// den Revisionsvertrag nicht interessieren.
    ///
    /// Eine einzige Schreibfunktion. Eine zweite Funktion daneben waere ein zweiter
    /// Weg auf dieselbe Platte - und der eine ohne Schloss.
    fn schreibe(ordner: &Path, name: &str, inhalt: &str) -> Result<(), String> {
        match schreibe_gepruef_in(ordner, name, inhalt, None) {
            Ok(_) => Ok(()),
            Err(SchreibFehler::Variante(_)) => Ok(()),
            Err(SchreibFehler::NameVerboten) => Err("Name nicht erlaubt".to_string()),
            Err(SchreibFehler::Platte(grund)) => Err(grund),
            Err(SchreibFehler::Konflikt { .. }) => {
                unreachable!("ohne Erwartung gibt es keinen Konflikt")
            }
        }
    }

    /// Der ganze Weg: leer → sichern → Liste → laden → gleich → löschen → leer.
    ///
    /// Mit Kontrolle am Anfang und am Ende. Ohne die erste Zeile bewiese
    /// „Liste hat einen Eintrag" nicht, dass das Sichern ihn erzeugt hat; ohne
    /// die letzte bewiese das Löschen nichts.
    #[test]
    fn sichern_listen_laden_loeschen() {
        let o = tempordner("rundlauf");
        assert!(
            liste_in(&o).is_empty(),
            "vor dem ersten Sichern ist es leer"
        );

        schreibe(&o, "Mein Set", FLAECHE).expect("sichern");
        let liste = liste_in(&o);
        assert_eq!(liste.len(), 1, "genau ein Projekt: {liste:?}");
        assert_eq!(liste[0].name, "Mein Set");
        assert_eq!(liste[0].bytes, FLAECHE.len() as u64);
        assert!(liste[0].zeit_ms > 0, "die Datei muss eine Zeit haben");

        assert_eq!(
            lies_in(&o, "Mein Set").as_deref(),
            Some(FLAECHE),
            "geladen muss gleich gesichert sein"
        );

        assert!(loesche_in(&o, "Mein Set"), "loeschen");
        assert!(liste_in(&o).is_empty(), "danach ist es wieder leer");
        assert!(
            lies_in(&o, "Mein Set").is_none(),
            "und nichts mehr zu laden"
        );
        let _ = std::fs::remove_dir_all(&o);
    }

    /// Zweimal derselbe Name überschreibt — und lässt keine `.tmp` liegen.
    #[test]
    fn zweimal_sichern_ueberschreibt_ohne_rest() {
        let o = tempordner("ueberschreiben");
        schreibe(&o, "A", FLAECHE).expect("erst");
        let zweiter = r#"{"v":2,"tempo":90,"masterDb":0,"spuren":[],"clips":[]}"#;
        schreibe(&o, "A", zweiter).expect("zweit");
        assert_eq!(lies_in(&o, "A").as_deref(), Some(zweiter));
        assert_eq!(liste_in(&o).len(), 1, "keine zweite Datei");
        let reste: Vec<String> = std::fs::read_dir(&o)
            .expect("lesbar")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.ends_with(".tmp"))
            .collect();
        assert!(reste.is_empty(), "keine .tmp-Reste: {reste:?}");
        let _ = std::fs::remove_dir_all(&o);
    }

    #[test]
    fn vorlaeufige_bereinigung_erkennt_nur_eigene_generierte_namen() {
        assert!(ist_eigene_vorlaeufige(
            "Mein Set",
            "Mein Set.1234-56.projekt.tmp"
        ));
        for fremd in [
            "Mein Set.notizen.projekt.tmp",
            "Mein Set.1234-56-entwurf.projekt.tmp",
            "Mein Set.1234.projekt.tmp",
            "Anderes Set.1234-56.projekt.tmp",
            "Mein Set.1234-56.tmp",
        ] {
            assert!(
                !ist_eigene_vorlaeufige("Mein Set", fremd),
                "fremde Datei wurde als eigene Vorlaeufige erkannt: {fremd}"
            );
        }
    }

    /// Verbotene Namen — jeder einzeln, mit dem Grund im Text.
    #[test]
    fn namen_mit_pfadtrennern_und_punkten_sind_verboten() {
        for schlecht in [
            "..",
            "../geheim",
            r"..\geheim",
            "a/b",
            r"a\b",
            "C:pfad",
            "mit.punkt",
            "",
            " fuehrend",
            "nachlaufend ",
            "mit\nZeilenumbruch",
            "Umlaut-\u{e4}",
            "\u{feff}bom",
        ] {
            assert!(
                !name_erlaubt(schlecht),
                "{schlecht:?} haette abgelehnt werden muessen"
            );
        }
        // Die Kontrolle: Ohne sie bestünde der Test auch dann, wenn
        // `name_erlaubt` schlicht immer `false` sagte.
        for gut in ["A", "Mein Set", "set-2026_09_05", "0"] {
            assert!(name_erlaubt(gut), "{gut:?} muss erlaubt sein");
        }
        assert!(!name_erlaubt(&"x".repeat(NAME_MAX + 1)), "zu lang");
        assert!(name_erlaubt(&"x".repeat(NAME_MAX)), "genau lang genug");
    }

    /// Eine Datei, die es wirklich gibt und die trotzdem nicht gelesen werden darf.
    ///
    /// Hier liegt darum eine echte Datei eine Ebene über dem Projektordner, und
    /// `../geheim` versucht, sie zu holen.
    ///
    /// Die Kontrolle steckt im selben Test: Genau derselbe Inhalt, unter einem
    /// erlaubten Namen IM Ordner, kommt heraus.
    #[test]
    fn eine_existierende_datei_ausserhalb_wird_nicht_herausgegeben() {
        let basis = tempordner("ausbruch");
        let o = basis.join("projekte");
        std::fs::create_dir_all(&o).expect("Projektordner");

        let geheim = basis.join("geheim.projekt.json");
        std::fs::write(&geheim, FLAECHE).expect("Testdatei");
        assert!(
            geheim.exists(),
            "{geheim:?} muss es geben, sonst misst der Test nichts"
        );

        for versuch in ["../geheim", r"..\geheim", "..%2Fgeheim"] {
            assert!(
                lies_in(&o, versuch).is_none(),
                "{versuch:?} hat eine Datei ausserhalb des Ordners geholt"
            );
            assert!(
                !loesche_in(&o, versuch),
                "{versuch:?} durfte nichts loeschen"
            );
            assert!(
                schreibe(&o, versuch, FLAECHE).is_err(),
                "{versuch:?} durfte nichts schreiben"
            );
        }
        assert!(geheim.exists(), "die fremde Datei muss unangetastet sein");

        // Kontrolle: derselbe Inhalt, erlaubter Name, im Ordner.
        schreibe(&o, "geheim", FLAECHE).expect("erlaubter Name");
        assert_eq!(
            lies_in(&o, "geheim").as_deref(),
            Some(FLAECHE),
            "ein erlaubter Name muss durchkommen - sonst prueft der Test oben nichts"
        );
        let _ = std::fs::remove_dir_all(&basis);
    }

    /// Ein BOM vor dem `{` wird beim Lesen abgeschnitten.
    #[test]
    fn ein_bom_wird_abgeschnitten() {
        let o = tempordner("bom");
        let pfad = o.join(format!("mitbom{ENDUNG}"));
        std::fs::write(&pfad, format!("\u{feff}{FLAECHE}")).expect("schreiben");
        assert_eq!(lies_in(&o, "mitbom").as_deref(), Some(FLAECHE));
        // Kontrolle: eine Datei ohne BOM kommt unverändert heraus.
        schreibe(&o, "ohnebom", FLAECHE).expect("sichern");
        assert_eq!(lies_in(&o, "ohnebom").as_deref(), Some(FLAECHE));
        let _ = std::fs::remove_dir_all(&o);
    }

    /// Eine fremde Datei im Ordner taucht nicht in der Liste auf.
    #[test]
    fn nur_projektdateien_stehen_in_der_liste() {
        let o = tempordner("fremd");
        schreibe(&o, "echt", FLAECHE).expect("sichern");
        std::fs::write(o.join("notizen.txt"), b"kein Projekt").expect("fremd");
        // Genau der Name, den `schreibe_in` erzeugt: `with_extension("tmp")` ersetzt die
        // letzte Endung, aus `halb.projekt.json` wird also `halb.projekt.tmp` und nicht
        // `halb.projekt.json.tmp`.
        std::fs::write(o.join("halb.projekt.tmp"), b"{}").expect("tmp");
        std::fs::write(o.join("mit.punkt.projekt.json"), FLAECHE).expect("verbotener Name");
        let liste = liste_in(&o);
        assert_eq!(liste.len(), 1, "nur das echte Projekt: {liste:?}");
        assert_eq!(liste[0].name, "echt");
        let _ = std::fs::remove_dir_all(&o);
    }

    /// Ein fehlender Ordner ist eine leere Liste, kein Fehler.
    #[test]
    fn ohne_ordner_eine_leere_liste() {
        let o =
            std::env::temp_dir().join(format!("hades-projekte-gibtsnicht-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&o);
        assert!(liste_in(&o).is_empty());
    }

    /// Ohne Sitzungstoken gibt keine der vier Routen etwas heraus — und mit
    /// Token tut sie es. Beide Richtungen im selben Test, sonst bestünde
    /// er auch für Routen, die gar nichts mehr liefern.
    #[tokio::test]
    async fn ohne_token_geben_die_routen_nichts_heraus() {
        let s = AppState::mit_audio("127.0.0.1:7795", None, None, false).unwrap();

        let ohne = liste(
            State(s.clone()),
            Query(ListeAnfrage {
                token: "falsch".to_string(),
            }),
        )
        .await;
        assert_eq!(ohne.status(), StatusCode::NOT_FOUND, "Liste ohne Token");

        let mit = liste(
            State(s.clone()),
            Query(ListeAnfrage {
                token: s.token.clone(),
            }),
        )
        .await;
        assert_eq!(mit.status(), StatusCode::OK, "Liste mit Token");

        for antwort in [
            lesen(
                State(s.clone()),
                Query(NameAnfrage {
                    name: "irgendwas".to_string(),
                    token: "falsch".to_string(),
                    format: None,
                    sitzung: None,
                    takt: None,
                    pfad: None,
                    seit: None,
                    stand: None,
                }),
            )
            .await,
            loeschen(
                State(s.clone()),
                Query(NameAnfrage {
                    name: "irgendwas".to_string(),
                    token: "falsch".to_string(),
                    format: None,
                    sitzung: None,
                    takt: None,
                    pfad: None,
                    seit: None,
                    stand: None,
                }),
            )
            .await,
            sichern(
                State(s.clone()),
                Query(SichernAnfrage {
                    name: "irgendwas".to_string(),
                    token: "falsch".to_string(),
                    erwartet: None,
                    format: None,
                    sitzung: None,
                    trocken: None,
                    ablage: None,
                    vorlage: None,
                    aus_live: None,
                    verlaufsfach: None,
                }),
                FLAECHE.to_string(),
            )
            .await,
        ] {
            assert_eq!(
                antwort.status(),
                StatusCode::NOT_FOUND,
                "ohne Token darf keine Route etwas sagen"
            );
        }
    }

    /// Ein Rumpf, der kein JSON-Objekt ist, wird nicht abgelegt.
    ///
    /// Mit `erwartet`, weil `erwartet` Pflicht ist.
    #[tokio::test]
    async fn ein_kaputter_rumpf_wird_nicht_gesichert() {
        let s = AppState::mit_audio("127.0.0.1:7796", None, None, false).unwrap();
        for schrott in ["<html>Fehler</html>", "[]", "17", "", "{unvollstaendig"] {
            let antwort = sichern(
                State(s.clone()),
                Query(SichernAnfrage {
                    name: "kaputt".to_string(),
                    token: s.token.clone(),
                    // „neu" und nicht `None`: Der Rumpf soll der Grund der
                    // Ablehnung sein, nicht die fehlende Erwartung.
                    erwartet: Some("neu".to_string()),
                    format: None,
                    sitzung: None,
                    trocken: None,
                    ablage: None,
                    vorlage: None,
                    aus_live: None,
                    verlaufsfach: None,
                }),
                schrott.to_string(),
            )
            .await;
            assert_eq!(
                antwort.status(),
                StatusCode::UNPROCESSABLE_ENTITY,
                "{schrott:?} haette abgelehnt werden muessen"
            );
        }
    }

    /// `ablage` kennt nur `kanonisch`: Ein anderer Wert wird gesagt (400), bevor irgendetwas
    /// gelesen oder geschrieben wird — er wirkt nicht still wie das Altformat.
    #[tokio::test]
    async fn ein_unbekannter_ablagewert_wird_abgewiesen() {
        let s = AppState::mit_audio("127.0.0.1:7796", None, None, false).unwrap();
        for (wert, soll) in [
            ("kanonish", StatusCode::BAD_REQUEST),
            ("legacy", StatusCode::BAD_REQUEST),
            // Kontrolle: Derselbe Aufruf mit einem verbotenen Namen und gültigem Wert kommt am
            // Ablagewert vorbei und endet erst an der Datei (404) — der Melder schlägt nicht von selbst an.
            ("kanonisch", StatusCode::NOT_FOUND),
        ] {
            let antwort = sichern(
                State(s.clone()),
                Query(SichernAnfrage {
                    name: "../verboten".to_string(),
                    token: s.token.clone(),
                    erwartet: Some("neu".to_string()),
                    format: None,
                    sitzung: None,
                    trocken: None,
                    ablage: Some(wert.to_string()),
                    vorlage: None,
                    aus_live: None,
                    verlaufsfach: None,
                }),
                FLAECHE.to_string(),
            )
            .await;
            assert_eq!(antwort.status(), soll, "ablage={wert}");
        }
    }

    /// `vorlage` gibt es nur zusammen mit `ablage=kanonisch`: sonst 400, bevor etwas gelesen wird.
    #[tokio::test]
    async fn eine_vorlage_ohne_ablage_wird_abgewiesen() {
        let s = AppState::mit_audio("127.0.0.1:7796", None, None, false).unwrap();
        for (ablage, soll) in [
            (None, StatusCode::BAD_REQUEST),
            // Kontrolle: mit `ablage=kanonisch` kommt derselbe Aufruf vorbei und endet am verbotenen Namen (404).
            (Some("kanonisch"), StatusCode::NOT_FOUND),
        ] {
            let antwort = sichern(
                State(s.clone()),
                Query(SichernAnfrage {
                    name: "../verboten".to_string(),
                    token: s.token.clone(),
                    erwartet: Some("neu".to_string()),
                    format: None,
                    sitzung: None,
                    trocken: None,
                    ablage: ablage.map(str::to_string),
                    vorlage: Some("Original".to_string()),
                    aus_live: None,
                    verlaufsfach: None,
                }),
                FLAECHE.to_string(),
            )
            .await;
            assert_eq!(antwort.status(), soll, "ablage={ablage:?}");
        }
    }

    /// `ausLive` kennt `global` und die Decks; alles andere wird gesagt. Ein Schreiben, das scheitert, bindet nichts,
    /// und eine vorhandene Herkunft bleibt.
    #[tokio::test]
    async fn aus_live_bindet_nur_den_herrenlosen_klang() {
        let s = AppState::mit_audio("127.0.0.1:7796", None, None, false).unwrap();
        for (wort, soll) in [
            ("ueberall", StatusCode::BAD_REQUEST),
            // Kontrolle: Derselbe Aufruf mit gültiger Adresse kommt an ihr vorbei und endet erst am Inhalt (422): Die
            // Fläche ist kein kanonisches Projekt.
            ("global", StatusCode::UNPROCESSABLE_ENTITY),
            ("b", StatusCode::UNPROCESSABLE_ENTITY),
        ] {
            let antwort = sichern(
                State(s.clone()),
                Query(SichernAnfrage {
                    name: "../verboten".to_string(),
                    token: s.token.clone(),
                    erwartet: Some("neu".to_string()),
                    format: Some("kanonisch".to_string()),
                    sitzung: None,
                    trocken: None,
                    ablage: None,
                    vorlage: None,
                    aus_live: Some(wort.to_string()),
                    verlaufsfach: None,
                }),
                FLAECHE.to_string(),
            )
            .await;
            assert_eq!(antwort.status(), soll, "ausLive={wort}");
        }
        assert_eq!(
            s.geraete_folger.herkunft(0),
            None,
            "ein Fehler bindet nichts"
        );
        s.geraete_folger.binde_abzug(0, "Mein Beat", 0);
        assert_eq!(
            s.geraete_folger.herkunft(0),
            Some(("Mein Beat".to_string(), 0))
        );
        s.geraete_folger.binde_abzug(0, "Zweiter", 0);
        assert_eq!(
            s.geraete_folger.herkunft(0),
            Some(("Mein Beat".to_string(), 0)),
            "wer schon Herkunft hat, behält sie"
        );
    }

    // ── Gleichzeitigkeit und Revision

    /// Ein Dokument, das gross genug ist, dass ein zerrissenes auffiele, und
    /// eindeutig genug, dass man den Schreiber daran erkennt.
    fn dokument(runde: usize, schreiber: usize) -> String {
        let fuellung = "ab".repeat(2000);
        format!(r#"{{"v":2,"tempo":124,"runde":{runde},"schreiber":{schreiber},"f":"{fuellung}"}}"#)
    }

    /// Die Kontrolle zu allem, was danach kommt — und zwar ohne Rennen.
    ///
    /// Der Ablauf unten ist nicht simuliert, sondern genau die Reihenfolge, die zwei
    /// Threads mit einem gemeinsamen Dateinamen erzeugen können — und sie zeigt beide
    /// Schäden auf einmal.
    ///
    /// Ohne diesen Test bewiese das „0 Fehler" des Belastungstests nichts:
    /// Er zeigt, dass die Messgrösse einen Schaden auch anzeigt.
    #[test]
    fn eine_gemeinsame_vorlaeufige_zerreisst_das_dokument() {
        let o = tempordner("gemeinsam");
        let ziel = o.join(format!("Gleich{ENDUNG}"));
        // Ein fester Name: `with_extension("tmp")` ersetzt die letzte Endung, aus
        // `Gleich.projekt.json` wird `Gleich.projekt.tmp`.
        let gemeinsam = ziel.with_extension("tmp");

        let a = dokument(0, 1);
        let b = dokument(0, 2);
        assert_ne!(a, b, "sonst misst der Test nichts");

        std::fs::write(&gemeinsam, &a).expect("A schreibt seine Vorlaeufige");
        std::fs::write(&gemeinsam, &b).expect("B schreibt in dieselbe Datei");
        std::fs::rename(&gemeinsam, &ziel).expect("A benennt um");
        let danach = std::fs::read_to_string(&ziel).expect("lesbar");
        assert_eq!(
            danach, b,
            "A hat den Inhalt von B abgelegt - das ist der Schaden"
        );
        let zweiter = std::fs::rename(&gemeinsam, &ziel);
        assert!(
            zweiter.is_err(),
            "B muss seine Vorlaeufige vermissen (OS-Fehler 2)"
        );

        // Und die Gegenrichtung: Der Schreibweg vergibt zwei verschiedene Namen.
        let eins = vorlaeufige_datei(&o, "Gleich");
        let zwei = vorlaeufige_datei(&o, "Gleich");
        assert_ne!(
            eins, zwei,
            "jeder Schreibvorgang braucht seine eigene Datei"
        );
        let _ = std::fs::remove_dir_all(&o);
    }

    /// Acht Schreiber, hundert Runden, dasselbe Projekt.
    #[test]
    fn acht_schreiber_hundert_runden_lassen_immer_ein_ganzes_dokument() {
        let o = Arc::new(tempordner("gleichzeitig"));
        let mut fehler: Vec<String> = Vec::new();
        let mut zerrissen = 0usize;
        let mut sieger = std::collections::BTreeSet::new();

        for runde in 0..100 {
            let dokumente: Vec<String> = (0..8).map(|s| dokument(runde, s)).collect();
            let haende: Vec<_> = dokumente
                .iter()
                .cloned()
                .map(|d| {
                    let ord = Arc::clone(&o);
                    std::thread::spawn(move || schreibe(&ord, "Gleich", &d))
                })
                .collect();
            for h in haende {
                if let Err(grund) = h.join().expect("Schreiber-Thread") {
                    fehler.push(grund);
                }
            }
            let ende = lies_in(&o, "Gleich").expect("nach acht Schreibern muss etwas dastehen");
            match dokumente.iter().position(|d| *d == ende) {
                Some(i) => {
                    sieger.insert(i);
                }
                None => zerrissen += 1,
            }
        }

        assert!(
            fehler.is_empty(),
            "{} Schreibfehler, der erste: {:?}",
            fehler.len(),
            fehler.first()
        );
        assert_eq!(zerrissen, 0, "so viele Enddokumente waren keine ganzen");
        assert!(
            sieger.len() >= 2,
            "immer derselbe Schreiber gewonnen ({sieger:?}) - hier wurde nichts parallel gemessen"
        );
        // Und keine Vorläufige bleibt liegen.
        let reste: Vec<String> = std::fs::read_dir(o.pfad())
            .expect("lesbar")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.ends_with(VORLAEUFIG))
            .collect();
        assert!(reste.is_empty(), "liegengebliebene Vorlaeufige: {reste:?}");
    }

    /// Acht gleichzeitige `PUT` auf dasselbe freie Projekt, durch den echten Weg: Reihe, Haushalt, Schreiben.
    ///
    /// Ohne Wanduhr: Eine Barriere stellt je Runde alle acht an den Start. Erwartet: genau einer schreibt (200), sieben bekommen
    /// den Konflikt (409), kein 5xx — und auf der Platte liegt genau eine ganze Fassung, keine halbe, keine `.tmp`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn acht_gleichzeitige_sicherungen_geben_einen_sieger_und_sieben_konflikte_und_kein_5xx() {
        let o = tempordner("reihe");
        let broker = Laufzeitbroker::speicherschonend();
        for runde in 0..20 {
            let name = format!("Gleich{runde}");
            let barriere = Arc::new(tokio::sync::Barrier::new(8));
            let dokumente: Vec<String> = (0..8).map(|s| dokument(runde, s)).collect();
            let mut haende = Vec::new();
            for rumpf in dokumente.iter().cloned() {
                let broker = broker.clone();
                let barriere = Arc::clone(&barriere);
                let ordner = o.pfad().to_path_buf();
                let name = name.clone();
                haende.push(tokio::spawn(async move {
                    barriere.wait().await;
                    sichere_in_reihe(
                        &broker,
                        Sicherung {
                            ordner,
                            name,
                            rumpf,
                            erwartet: Some(REVISION_NEU.to_string()),
                            format: ProjektFormat::Legacy,
                            sitzung: None,
                            trocken: false,
                            ablage_kanonisch: false,
                            vorlage: None,
                            erlaubnis: nichts_erlaubt(),
                        },
                    )
                    .await
                    .status()
                }));
            }
            let mut codes = Vec::new();
            for h in haende {
                codes.push(h.await.expect("Schreiber-Task"));
            }
            let sieger = codes.iter().filter(|c| **c == StatusCode::OK).count();
            let konflikt = codes.iter().filter(|c| **c == StatusCode::CONFLICT).count();
            assert_eq!(
                (sieger, konflikt),
                (1, 7),
                "Runde {runde}: ein Sieger, sieben Konflikte, sonst nichts - gemessen {codes:?}"
            );
            let ende = lies_in(&o, &name).expect("nach acht Schreibern muss etwas dastehen");
            assert!(
                dokumente.contains(&ende),
                "Runde {runde}: auf der Platte steht keine der acht ganzen Fassungen"
            );
        }
        let reste: Vec<String> = std::fs::read_dir(o.pfad())
            .expect("lesbar")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.ends_with(VORLAEUFIG))
            .collect();
        assert!(reste.is_empty(), "liegengebliebene Vorlaeufige: {reste:?}");
    }

    /// Eine Abweisung des Haushalts ist eine 503 mit Wiederholungswunsch, kein 500 — und was wirklich gestorben ist, bleibt eine 500.
    /// Beide Richtungen im selben Test: Ohne den zweiten Teil bestünde er auch dann, wenn jede Absage zur 503 würde.
    #[test]
    fn eine_abweisung_ist_503_mit_retry_after_und_ein_toter_schreiber_bleibt_500() {
        use crate::ressourcen::Ablehnung;
        let voll = antwort_fuer_abbruch(&Brokerfehler::Abgewiesen(
            Ablehnung::KlassenwarteschlangeVoll,
        ));
        assert_eq!(voll.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            voll.headers()
                .get(header::RETRY_AFTER)
                .map(|w| w.to_str().unwrap_or("")),
            Some("1"),
            "ohne Wiederholungswunsch weiss der Aufrufer nicht, wann es wieder geht"
        );
        let tot = antwort_fuer_abbruch(&Brokerfehler::Abgebrochen);
        assert_eq!(tot.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert!(tot.headers().get(header::RETRY_AFTER).is_none());
    }

    /// Dieselbe Datei bekommt dieselbe Reihe, eine andere Datei eine andere: Wer Projekt A schreibt, wartet nie auf Projekt B.
    #[test]
    fn die_reihe_gehoert_der_datei() {
        let a = reihe_fuer(Path::new("ordner/A.projekt.json"));
        let a2 = reihe_fuer(Path::new("ordner/A.projekt.json"));
        let b = reihe_fuer(Path::new("ordner/B.projekt.json"));
        assert!(Arc::ptr_eq(&a, &a2), "dieselbe Datei, dieselbe Reihe");
        assert!(
            !Arc::ptr_eq(&a, &b),
            "eine andere Datei hat ihre eigene Reihe"
        );
    }

    /// Die Revision ist der Inhalt, verdichtet — gleicher Inhalt, gleiche
    /// Revision; ein Zeichen anders, andere Revision.
    #[test]
    fn die_revision_haengt_am_inhalt() {
        assert_eq!(revision_von(FLAECHE), revision_von(FLAECHE));
        assert_ne!(revision_von(FLAECHE), revision_von(&format!("{FLAECHE} ")));
        assert_eq!(revision_von(FLAECHE).len(), 16, "16 Zeichen aus 0-9a-f");
        assert!(revision_von(FLAECHE).chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(
            revision_von(FLAECHE),
            REVISION_NEU,
            "das Wort fuer neu darf keine echte Revision sein"
        );
    }

    /// Ein veralteter `PUT` wird abgewiesen, ein aktueller nicht.
    ///
    /// Beide Richtungen im selben Test: Ohne den zweiten Teil bestünde er
    /// auch dann, wenn `schreibe_gepruef_in` alles ablehnte.
    #[test]
    fn ein_veralteter_put_wird_abgewiesen() {
        let o = tempordner("revision");
        let erst = schreibe_gepruef_in(&o, "A", FLAECHE, Some(REVISION_NEU)).expect("neu anlegen");

        // Fenster 2 schreibt dazwischen.
        let zweiter = r#"{"v":2,"tempo":90,"masterDb":0,"spuren":[],"clips":[]}"#;
        let neu = schreibe_gepruef_in(&o, "A", zweiter, Some(&erst)).expect("aktueller Stand");

        // Fenster 1 sitzt noch auf `erst` und kommt zu spaet.
        let dritter = r#"{"v":2,"tempo":128,"masterDb":0,"spuren":[],"clips":[]}"#;
        match schreibe_gepruef_in(&o, "A", dritter, Some(&erst)) {
            Err(SchreibFehler::Konflikt { revision, inhalt }) => {
                assert_eq!(revision.as_deref(), Some(neu.as_str()));
                assert_eq!(
                    inhalt.as_deref(),
                    Some(zweiter),
                    "der fremde Stand kommt mit"
                );
            }
            anders => panic!("ein veralteter PUT haette 409 geben muessen: {anders:?}"),
        }
        assert_eq!(
            lies_in(&o, "A").as_deref(),
            Some(zweiter),
            "und geschrieben wurde nichts"
        );

        // Kontrolle: mit der richtigen Revision geht es durch.
        schreibe_gepruef_in(&o, "A", dritter, Some(&neu)).expect("aktuelle Revision");
        assert_eq!(lies_in(&o, "A").as_deref(), Some(dritter));
        // Und ohne Erwartung ebenfalls.
        schreibe_gepruef_in(&o, "A", FLAECHE, None).expect("ohne Erwartung");
        let _ = std::fs::remove_dir_all(&o);
    }

    /// „neu" heisst: Es darf noch nichts dort liegen — das ist die Schranke unter
    /// „Sichern als…"
    #[test]
    fn neu_schreibt_nur_auf_leeren_platz() {
        let o = tempordner("neu");
        schreibe_gepruef_in(&o, "B", FLAECHE, Some(REVISION_NEU)).expect("erstes Mal");
        let zweiter = r#"{"v":2,"tempo":90,"masterDb":0,"spuren":[],"clips":[]}"#;
        match schreibe_gepruef_in(&o, "B", zweiter, Some(REVISION_NEU)) {
            Err(SchreibFehler::Konflikt { revision, .. }) => {
                assert_eq!(revision.as_deref(), Some(revision_von(FLAECHE).as_str()));
            }
            anders => panic!("ein vorhandenes B haette 409 geben muessen: {anders:?}"),
        }
        assert_eq!(
            lies_in(&o, "B").as_deref(),
            Some(FLAECHE),
            "B darf nicht ueberschrieben worden sein"
        );
        let _ = std::fs::remove_dir_all(&o);
    }

    /// `PUT` beantwortet die Revision, `GET` nennt sie im Kopf — sonst
    /// wüsste die Oberfläche nie, worauf sie sitzt.
    ///
    /// Geprüft an `antwort_lesen`/`antwort_sichern` mit eigenem Ordner: `HADES_DATEN`
    /// per `set_var` umzubiegen wäre prozessweit.
    #[test]
    fn put_und_get_nennen_die_revision() {
        let o = tempordner("kopf");

        let antwort = antwort_sichern(&o, "Kopf", FLAECHE, Some(REVISION_NEU));
        assert_eq!(antwort.status(), StatusCode::OK);
        let rev = antwort
            .headers()
            .get(REVISION_KOPF)
            .and_then(|w| w.to_str().ok())
            .map(str::to_string);
        assert_eq!(rev.as_deref(), Some(revision_von(FLAECHE).as_str()));

        let geladen = antwort_lesen(&o, "Kopf");
        assert_eq!(geladen.status(), StatusCode::OK);
        assert_eq!(
            geladen
                .headers()
                .get(REVISION_KOPF)
                .and_then(|w| w.to_str().ok()),
            rev.as_deref(),
            "GET muss dieselbe Revision nennen wie das PUT davor"
        );

        // Und ein veralteter PUT bekommt 409 statt 200.
        let veraltet = antwort_sichern(&o, "Kopf", FLAECHE, Some("0000000000000000"));
        assert_eq!(veraltet.status(), StatusCode::CONFLICT);
        // Kontrolle: mit der richtigen Revision wieder 200.
        let frisch = antwort_sichern(&o, "Kopf", FLAECHE, rev.as_deref());
        assert_eq!(frisch.status(), StatusCode::OK);
        let _ = std::fs::remove_dir_all(&o);
    }

    /// Ohne `erwartet` wird nicht geschrieben.
    #[test]
    fn ohne_erwartet_wird_nicht_geschrieben() {
        let o = tempordner("ohne-erwartet");
        let erst = schreibe_gepruef_in(&o, "P", FLAECHE, Some(REVISION_NEU)).expect("anlegen");

        let zweiter = r#"{"v":2,"tempo":90,"masterDb":0,"spuren":[],"clips":[]}"#;
        let ohne = antwort_sichern(&o, "P", zweiter, None);
        assert_eq!(
            ohne.status(),
            StatusCode::BAD_REQUEST,
            "ein PUT ohne erwartet muss abgewiesen werden"
        );
        assert_eq!(
            lies_in(&o, "P").as_deref(),
            Some(FLAECHE),
            "und es darf nichts geschrieben haben"
        );

        // Kontrolle im selben Test: derselbe Rumpf, dieselbe Datei, nur
        // mit `erwartet` — der muss durchgehen. Ohne sie bestünde der Test
        // auch dann, wenn die Route gar nichts mehr annähme.
        let mit = antwort_sichern(&o, "P", zweiter, Some(&erst));
        assert_eq!(mit.status(), StatusCode::OK);
        assert_eq!(lies_in(&o, "P").as_deref(), Some(zweiter));

        // Und ein kaputter Rumpf ohne erwartet bekommt die 400, nicht die
        // 422: Was den Stand nicht nennt, wird gar nicht erst gelesen.
        let beides = antwort_sichern(&o, "P", "<html>", None);
        assert_eq!(beides.status(), StatusCode::BAD_REQUEST);
        let _ = std::fs::remove_dir_all(&o);
    }

    const ALTPROJEKT: &str = r#"{"v":2,"tempo":138,"masterDb":-2,"spuren":1,"clips":[]}"#;

    async fn antworttext(antwort: Response) -> String {
        let bytes = axum::body::to_bytes(antwort.into_body(), usize::MAX)
            .await
            .expect("Antwortrumpf");
        String::from_utf8(bytes.to_vec()).expect("UTF-8-Antwort")
    }

    /// Ein Schnittclient im Altformat erhält exakt seine Bytes.
    #[tokio::test]
    async fn kanonische_sicht_migriert_additiv_und_legacy_bleibt_kompatibel() {
        let o = tempordner("kanonisch-additiv");
        let alt_revision = schreibe_gepruef_in(&o, "Set", ALTPROJEKT, Some(REVISION_NEU)).unwrap();

        let legacy = antwort_lesen(&o, "Set");
        assert_eq!(legacy.status(), StatusCode::OK);
        assert_eq!(antworttext(legacy).await, ALTPROJEKT);

        let kanonisch = antwort_lesen_mit_format(&o, "Set", ProjektFormat::Kanonisch, None, None);
        assert_eq!(kanonisch.status(), StatusCode::OK);
        assert_eq!(
            kanonisch
                .headers()
                .get(REVISION_KOPF)
                .and_then(|wert| wert.to_str().ok()),
            Some(alt_revision.as_str())
        );
        assert_eq!(
            kanonisch
                .headers()
                .get(FORMAT_KOPF)
                .and_then(|wert| wert.to_str().ok()),
            Some("hades-project;version=3")
        );
        let kanonischer_rumpf = antworttext(kanonisch).await;
        let projekt = migration::decode(&kanonischer_rumpf, "Kontrolle").unwrap();
        assert_eq!(projekt.schema, SCHEMA);
        assert!(
            !projekt.legacy.is_empty(),
            "die Herkunft des Altprojekts bleibt nachvollziehbar"
        );

        let gespeichert = antwort_sichern_mit_format(
            &o,
            "Set",
            &kanonischer_rumpf,
            Some(&alt_revision),
            ProjektFormat::Kanonisch,
            None,
        );
        assert_eq!(gespeichert.status(), StatusCode::OK);
        let pfad = datei_in(&o, "Set").unwrap();
        let auf_platte = std::fs::read_to_string(&pfad).unwrap();
        assert_eq!(
            migration::decode(&auf_platte, "Kontrolle").unwrap(),
            projekt
        );
        assert_eq!(
            std::fs::read_to_string(ablage::previous_path(&pfad)).unwrap(),
            ALTPROJEKT,
            "der letzte vollständige Altstand bleibt als Wiederherstellung erhalten"
        );
    }

    #[tokio::test]
    async fn legacy_put_erhaelt_mixer_sync_deck_und_erweiterte_masterwerte() {
        let o = tempordner("legacy-merge-state");
        let pfad = datei_in(&o, "Live").unwrap();
        let mut projekt = migration::decode(ALTPROJEKT, &pfad.to_string_lossy()).unwrap();
        projekt.mixer.crossfader = 0.35;
        projekt.mixer.cue_mix = 0.2;
        projekt.sync.master_deck_id = Some(projekt.decks[2].id.clone());
        projekt.sync.coupled_tempo_bpm = Some(138.0);
        projekt.decks[2].enabled = true;
        projekt.decks[2].channel.gain_db = -7.5;
        projekt.decks[2].transport.sync_hold = true;
        projekt.master.drive_db = 9.0;
        projekt.master.limiter.level = 3;
        projekt.validate().unwrap();
        let mixer_before = projekt.mixer.clone();
        let sync_before = projekt.sync.clone();
        let deck_before = projekt.decks[2].clone();
        let mode_before = projekt.master.mode;
        let drive_before = projekt.master.drive_db;
        let limiter_before = projekt.master.limiter.clone();
        let gespeichert = ablage::save_locked(&pfad, &projekt).unwrap();
        let revision = ablage::revision_bytes(gespeichert.as_bytes());

        let legacy = antwort_lesen(&o, "Live");
        assert_eq!(legacy.status(), StatusCode::OK);
        let mut schnitt: serde_json::Value =
            serde_json::from_str(&antworttext(legacy).await).unwrap();
        schnitt.as_object_mut().unwrap().remove("tempoKarte"); // Altclient schickt nur seine bekannten Felder
        schnitt["tempo"] = serde_json::json!(150.0);
        schnitt["masterDb"] = serde_json::json!(-5.0);
        schnitt["spuren"][0]["name"] = serde_json::json!("Legacy edit");
        let rumpf = serde_json::to_string(&schnitt).unwrap();
        let antwort = antwort_sichern(&o, "Live", &rumpf, Some(&revision));
        assert_eq!(antwort.status(), StatusCode::OK);

        let danach = ablage::load(&pfad, "Kontrolle").unwrap().project;
        assert_eq!(danach.mixer, mixer_before);
        assert_eq!(danach.sync, sync_before);
        assert_eq!(danach.decks[2], deck_before);
        assert_eq!(danach.master.mode, mode_before);
        assert_eq!(danach.master.drive_db, drive_before);
        assert_eq!(danach.master.limiter, limiter_before);
        assert_eq!(danach.master.channel.gain_db, -5.0);
        assert_eq!(danach.tempo.0[0].bpm, 150.0);
        assert_eq!(
            migration::export_cut_v2(&danach).unwrap()["spuren"][0]["name"],
            "Legacy edit"
        );
    }

    #[tokio::test]
    async fn legacy_put_erhaelt_klangfelder_kennungen_und_den_stem_clip() {
        use crate::projekt::{PitchMode, Processing, ProcessingKind};
        const ZWEI_CLIPS: &str = r#"{"v":2,"tempo":120,"masterDb":0,
            "spuren":[{"name":"Bass"},{"name":"Lead"}],
            "clips":[
              {"id":"bass","pfad":"bass.wav","name":"Bass","spur":0,"startTakt":1,"laengeTakte":4},
              {"id":"lead","pfad":"lead.wav","name":"Lead","spur":1,"startTakt":2,"laengeTakte":2}
            ]}"#;
        let o = tempordner("klang");
        let pfad = datei_in(&o, "ProbeKlang").unwrap();
        let mut projekt = migration::decode(ZWEI_CLIPS, &pfad.to_string_lossy()).unwrap();
        {
            let bass = projekt
                .clips
                .iter_mut()
                .find(|clip| clip.name == "Bass")
                .unwrap();
            bass.polarity = true;
            bass.offset_ms = 7.25;
            bass.fades.minimum_ms = 12.0;
            bass.processing.push(Processing {
                id: ObjectId("probe:bearbeitung".into()),
                kind: ProcessingKind::Gain,
                enabled: true,
                parameters: Default::default(),
                source_range: None,
                frequency_range_hz: None,
                result_source_id: None,
            });
            let lead = projekt
                .clips
                .iter_mut()
                .find(|clip| clip.name == "Lead")
                .unwrap();
            lead.pitch_semitones = 2.0;
            lead.pitch_mode = PitchMode::PreserveDuration;
        }
        let spur = projekt.tracks[0].id.clone();
        crate::schnitt::einfrieren(&mut projekt, &spur, Path::new("stems/bass.wav"), 4.0)
            .expect("einfrieren");
        projekt.validate().unwrap();
        let vorher = projekt.clone();
        let gespeichert = ablage::save_locked(&pfad, &projekt).unwrap();
        let revision = ablage::revision_bytes(gespeichert.as_bytes());

        // So holt die Schnittfläche ihre Sicht — und so schickt sie sie zurück:
        // Den Stem-Clip kann sie nicht darstellen (er liegt voll über dem
        // Original), also fehlt er im Rumpf; geändert wird nur ein Clipname.
        let sicht_antwort = antwort_lesen(&o, "ProbeKlang");
        assert_eq!(sicht_antwort.status(), StatusCode::OK);
        let sicht_revision = sicht_antwort
            .headers()
            .get(REVISION_KOPF)
            .and_then(|wert| wert.to_str().ok())
            .map(str::to_owned);
        assert_eq!(
            sicht_revision.as_deref(),
            Some(revision.as_str()),
            "die Sicht nennt die Revision der Datei, auf der ein PUT schreibt"
        );
        let mut schnitt: serde_json::Value =
            serde_json::from_str(&antworttext(sicht_antwort).await).unwrap();
        let clips = schnitt["clips"].as_array_mut().unwrap();
        let davor = clips.len();
        clips.retain(|clip| !clip["id"].as_str().unwrap().ends_with(":freeze:clip"));
        assert_eq!(
            clips.len() + 1,
            davor,
            "Kontrolle: die Sicht trägt den Stem-Clip"
        );
        clips
            .iter_mut()
            .find(|clip| clip["name"] == "Lead")
            .unwrap()["name"] = serde_json::json!("Lead neu");
        let rumpf = serde_json::to_string(&schnitt).unwrap();
        let antwort = antwort_sichern(&o, "ProbeKlang", &rumpf, Some(&revision));
        assert_eq!(antwort.status(), StatusCode::OK);

        let danach = ablage::load(&pfad, "Kontrolle").unwrap().project;
        let bass_vorher = vorher
            .clips
            .iter()
            .find(|clip| clip.name == "Bass")
            .unwrap();
        let bass_danach = danach
            .clips
            .iter()
            .find(|clip| clip.name == "Bass")
            .unwrap();
        assert_eq!(
            bass_danach, bass_vorher,
            "der unveränderte Clip bleibt Feld für Feld"
        );
        let lead_vorher = vorher
            .clips
            .iter()
            .find(|clip| clip.name == "Lead")
            .unwrap();
        let lead_danach = danach
            .clips
            .iter()
            .find(|clip| clip.name == "Lead neu")
            .expect("der umbenannte Clip");
        assert_eq!(lead_danach.id, lead_vorher.id, "dieselbe Kennung");
        assert_eq!(lead_danach.pitch_semitones, 2.0);
        assert_eq!(lead_danach.pitch_mode, PitchMode::PreserveDuration);
        assert!(
            danach
                .clips
                .iter()
                .any(|clip| clip.id.0.ends_with(":freeze:clip")),
            "der Stem-Clip der eingefrorenen Spur ist noch da"
        );
        assert!(crate::schnitt::ist_eingefroren(&danach, &spur));
        assert_eq!(danach.sources.len(), vorher.sources.len());
        let _ = std::fs::remove_dir_all(&o);
    }

    /// Die kanonische Revision bezieht sich auf die tatsächlich untersuchten
    /// Hauptbytes. Damit kann ein geladener Vorgänger einen beschädigten
    /// Hauptstand per CAS reparieren, ohne eine parallele Reparatur zu
    /// überschreiben.
    #[test]
    fn kanonische_wiederherstellung_repariert_mit_revision_des_hauptstands() {
        let o = tempordner("kanonisch-recovery");
        let pfad = datei_in(&o, "Recovery").unwrap();
        let mut projekt = migration::decode(ALTPROJEKT, &pfad.to_string_lossy()).unwrap();
        ablage::save_locked(&pfad, &projekt).unwrap();
        projekt.edit_revision += 1;
        ablage::save_locked(&pfad, &projekt).unwrap();
        std::fs::write(&pfad, b"{kaputt").unwrap();

        let geladen = lies_kanonisch_in(&o, "Recovery").unwrap().unwrap();
        assert_eq!(geladen.ursprung, "previous");
        assert_eq!(geladen.revision, ablage::revision_bytes(b"{kaputt"));
        let wiederhergestellt = migration::decode(&geladen.text().unwrap(), "Kontrolle").unwrap();
        schreibe_kanonisch_geprueft_in(&o, "Recovery", &wiederhergestellt, Some(&geladen.revision))
            .unwrap();
        assert_eq!(
            ablage::load(&pfad, "Kontrolle").unwrap().origin,
            ablage::LoadOrigin::Primary
        );
    }

    /// Fehlt die Hauptdatei, ist `.previous` der einzige vollständige Stand.
    /// Ein abgelehnter Wiederherstellungsversuch muss ihn unangetastet lassen;
    /// erst `ablage::save_locked` darf ihn nach erfolgreicher Validierung durch
    /// die neuen, ebenfalls vollständigen Bytes ersetzen.
    #[test]
    fn kanonischer_neu_save_bewahrt_vorgaenger_bis_das_modell_gueltig_ist() {
        let o = tempordner("kanonisch-neu-recovery");
        let pfad = datei_in(&o, "Recovery").unwrap();
        let vorher = ablage::previous_path(&pfad);
        std::fs::create_dir_all(&o).unwrap();
        std::fs::write(&vorher, ALTPROJEKT).unwrap();

        let stand = lies_kanonisch_in(&o, "Recovery").unwrap().unwrap();
        assert_eq!(stand.ursprung, "previous");
        assert_eq!(stand.revision, REVISION_NEU);
        let mut ungueltig = migration::decode(&stand.text().unwrap(), "Kontrolle").unwrap();
        // Über der höchsten Version, die diese Engine kennt.
        ungueltig.schema_version = crate::projekt::SCHEMA_VERSION_MAX + 1;
        assert!(matches!(
            schreibe_kanonisch_geprueft_in(&o, "Recovery", &ungueltig, Some(REVISION_NEU)),
            Err(SchreibFehler::Platte(_))
        ));
        assert!(!pfad.exists());
        assert_eq!(
            std::fs::read_to_string(&vorher).unwrap(),
            ALTPROJEKT,
            "ein fehlgeschlagener Save bewahrt den einzigen Wiederherstellungsstand"
        );
    }

    /// Löschen umfasst Haupt- und Vorgängerstand. Auch ein verwaister alter
    /// Vorgänger wird vor einer Neuanlage entfernt und kann das neue Projekt
    /// später nicht als vermeintliche Sicherung ersetzen.
    #[test]
    fn loeschen_und_neuanlage_lassen_keinen_fremden_vorgaenger_zurueck() {
        let o = tempordner("kanonisch-loeschen");
        let pfad = datei_in(&o, "Sauber").unwrap();
        let mut projekt = migration::decode(ALTPROJEKT, &pfad.to_string_lossy()).unwrap();
        ablage::save_locked(&pfad, &projekt).unwrap();
        projekt.edit_revision += 1;
        ablage::save_locked(&pfad, &projekt).unwrap();
        let vorher = ablage::previous_path(&pfad);
        assert!(pfad.exists() && vorher.exists());

        assert!(loesche_geprueft_in(&o, "Sauber").unwrap().is_some());
        assert!(!pfad.exists() && !vorher.exists());

        std::fs::write(&vorher, ALTPROJEKT).unwrap();
        schreibe_gepruef_in(&o, "Sauber", FLAECHE, Some(REVISION_NEU)).unwrap();
        assert!(pfad.exists());
        assert!(!vorher.exists(), "Neuanlage hat keinen alten Vorgänger");
    }

    // ── Die Rastersicht

    /// Ein globaler Sequenzer im Altformat: zwei Stimmen, zwei Plätze. Die
    /// Zellen stehen hier wörtlich, damit der Test sie gegen das Raster
    /// halten kann, ohne `export_seq` zu befragen — ein Vergleich einer
    /// Funktion mit sich selbst bewiese nichts.
    const SEQ_ALT: &str = r#"{"sequenzer":{
        "bpm":124.0,"laeuft":false,"gainDb":-6.0,"stimmen":2,
        "platz":0,"klingt":0,"kettenLaenge":0,"kette":[],
        "klaenge":["kick","snare"],
        "slots":[
            {"name":"Eins","muster":[[true,false,false,false,true],[false,false,true]]},
            {"name":"Zwei","muster":[[true],[false,true]]}
        ]}}"#;

    async fn antwort_json(antwort: Response) -> serde_json::Value {
        serde_json::from_str(&antworttext(antwort).await).expect("JSON-Antwort")
    }

    /// Legt `SEQ_ALT` ab und gibt Ordner und erste Revision zurück.
    fn raster_ordner(was: &str) -> (crate::testordner::Testordner, String) {
        raster_ordner_fuer(was, "Raster")
    }

    /// Dasselbe unter einem eigenen Projektnamen.
    ///
    /// Der Name ist nicht Schmuck. `cargo test` läuft nebenläufig.
    fn raster_ordner_fuer(was: &str, name: &str) -> (crate::testordner::Testordner, String) {
        let o = tempordner(was);
        let revision = schreibe_gepruef_in(&o, name, SEQ_ALT, Some(REVISION_NEU)).expect("anlegen");
        (o, revision)
    }

    /// Ein migriertes Muster ergibt in der Rastersicht dieselben Zellen.
    ///
    /// Verglichen wird gegen die Zellen, die in `SEQ_ALT` stehen — nicht
    /// gegen `export_seq`. Dazu die Kontrolle, dass die Sicht auch `false`
    /// sagen kann: Ohne sie bestünde der Test auch für ein Raster, das
    /// überall `true` zurückgäbe.
    #[tokio::test]
    async fn raster_sicht_zeigt_dieselben_zellen_wie_der_hinweg() {
        let (o, revision) = raster_ordner("raster-lesen");

        let antwort = antwort_lesen_mit_format(&o, "Raster", ProjektFormat::Raster, None, None);
        assert_eq!(antwort.status(), StatusCode::OK);
        assert_eq!(
            antwort
                .headers()
                .get(FORMAT_KOPF)
                .and_then(|wert| wert.to_str().ok()),
            Some(RASTER_FORMAT)
        );
        assert_eq!(
            antwort
                .headers()
                .get(REVISION_KOPF)
                .and_then(|wert| wert.to_str().ok()),
            Some(revision.as_str()),
            "die Rastersicht nennt den Stand, auf den ein PUT schreibt"
        );

        let sicht = antwort_json(antwort).await;
        let sequenzer = sicht["sequenzer"].as_array().expect("Sequenzerliste");
        assert_eq!(sequenzer.len(), 1, "genau der globale Sequenzer: {sicht}");
        assert_eq!(sequenzer[0]["adresse"], "global");
        assert_eq!(
            sequenzer[0]["muster"].as_array().map(Vec::len),
            Some(2),
            "zwei Plätze, zwei Kennungen"
        );

        let slots = &sequenzer[0]["raster"]["slots"];
        for (slot, stimme, schritt) in [(0, 0, 0), (0, 0, 4), (0, 1, 2), (1, 0, 0), (1, 1, 1)] {
            assert_eq!(
                slots[slot]["muster"][stimme][schritt],
                serde_json::json!(true),
                "Slot {slot}, Stimme {stimme}, Schritt {schritt} war im Altformat gesetzt"
            );
        }
        for (slot, stimme, schritt) in [(0, 0, 1), (0, 1, 0), (1, 1, 0)] {
            assert_eq!(
                slots[slot]["muster"][stimme][schritt],
                serde_json::json!(false),
                "Slot {slot}, Stimme {stimme}, Schritt {schritt} war NICHT gesetzt"
            );
        }
        for slot in slots.as_array().expect("Slots") {
            assert!(
                slot.get("freieNoten").is_none(),
                "ein migriertes Muster hat keine freie Note"
            );
        }
        let _ = std::fs::remove_dir_all(&o);
    }

    /// Der Rückweg über die Route lässt freie Noten stehen — und der
    /// Knopf „auf das Raster rasten" holt sie einzeln nach vorn.
    #[tokio::test]
    async fn raster_put_schreibt_einen_slot_und_verliert_keine_freie_note() {
        let (o, _) = raster_ordner("raster-schreiben");
        let pfad = datei_in(&o, "Raster").unwrap();

        // Eine freie Note ins Dokument legen — so, wie die Piano-Roll es tut:
        // zwischen zwei Sechzehnteln.
        let mut projekt = lies_kanonisch_in(&o, "Raster").unwrap().unwrap().projekt;
        let platz = projekt.global_sequencer.as_ref().unwrap().state.pattern_ids[0].clone();
        let index = projekt
            .patterns
            .iter()
            .position(|muster| muster.id == platz)
            .unwrap();
        let vorbild = projekt.patterns[index].notes[0].clone();
        projekt.patterns[index].notes.push(crate::projekt::Note {
            id: ObjectId("note:frei:probe".into()),
            start: crate::projekt::MusicalTime::ticks(360),
            ..vorbild
        });
        projekt.validate().unwrap();
        let mut revision = schreibe_kanonisch_geprueft_in(&o, "Raster", &projekt, None).unwrap();

        let sicht = antwort_json(antwort_lesen_mit_format(
            &o,
            "Raster",
            ProjektFormat::Raster,
            None,
            None,
        ))
        .await;
        assert_eq!(sicht["sequenzer"][0]["raster"]["slots"][0]["freieNoten"], 1);
        let mut slot = sicht["sequenzer"][0]["raster"]["slots"][0].clone();
        assert_eq!(sicht["sequenzer"][0]["muster"][0], platz.0.as_str());

        // Eine Zelle umsetzen und zurückschreiben.
        slot["muster"][0][4] = serde_json::json!(false);
        slot["muster"][0][6] = serde_json::json!(true);
        let rumpf = serde_json::json!({ "muster": platz.0, "slot": slot }).to_string();
        let antwort = antwort_sichern_mit_format(
            &o,
            "Raster",
            &rumpf,
            Some(&revision),
            ProjektFormat::Raster,
            None,
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        let quittung = antwort_json(antwort).await;
        assert_eq!(quittung["freieNoten"], 1, "die freie Note steht noch");
        revision = quittung["revision"].as_str().unwrap().to_string();

        let danach = ablage::load(&pfad, "Kontrolle").unwrap().project;
        let muster = danach.patterns.iter().find(|m| m.id == platz).unwrap();
        assert!(
            muster
                .notes
                .iter()
                .any(|note| note.id.0 == "note:frei:probe"
                    && note.start == crate::projekt::MusicalTime::ticks(360)),
            "die freie Note hat das Zurueckschreiben unveraendert ueberlebt"
        );
        let sicht = antwort_json(antwort_lesen_mit_format(
            &o,
            "Raster",
            ProjektFormat::Raster,
            None,
            None,
        ))
        .await;
        let zellen = &sicht["sequenzer"][0]["raster"]["slots"][0]["muster"][0];
        assert_eq!(zellen[4], serde_json::json!(false), "Schritt 4 ist aus");
        assert_eq!(zellen[6], serde_json::json!(true), "Schritt 6 ist an");

        // Und jetzt der Knopf: rasten.
        let rumpf = serde_json::json!({ "muster": platz.0, "rasten": true }).to_string();
        let antwort = antwort_sichern_mit_format(
            &o,
            "Raster",
            &rumpf,
            Some(&revision),
            ProjektFormat::Raster,
            None,
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        assert_eq!(antwort_json(antwort).await["freieNoten"], 0);

        let danach = ablage::load(&pfad, "Kontrolle").unwrap().project;
        let muster = danach.patterns.iter().find(|m| m.id == platz).unwrap();
        let gerastet = muster
            .notes
            .iter()
            .find(|note| note.id.0 == "note:frei:probe")
            .expect("die gerastete Note ist noch da");
        assert_eq!(
            gerastet.start,
            crate::projekt::MusicalTime::ticks(480),
            "360 Ticks rasten auf 480"
        );
        let sicht = antwort_json(antwort_lesen_mit_format(
            &o,
            "Raster",
            ProjektFormat::Raster,
            None,
            None,
        ))
        .await;
        assert!(
            sicht["sequenzer"][0]["raster"]["slots"][0]
                .get("freieNoten")
                .is_none(),
            "nach dem Rasten steht die Marke nicht mehr da"
        );
        let _ = std::fs::remove_dir_all(&o);
    }

    /// Die Starts eines Musters im gespeicherten Dokument.
    fn muster_starts(ordner: &Path, name: &str, muster: &ObjectId) -> Vec<i64> {
        lies_kanonisch_in(ordner, name)
            .unwrap()
            .unwrap()
            .projekt
            .patterns
            .iter()
            .find(|m| &m.id == muster)
            .map(|m| m.notes.iter().map(|n| n.start.tick).collect())
            .unwrap_or_default()
    }

    fn quittierte_editrevision(ordner: &Path, name: &str, antwort: &Response) -> u64 {
        let stand = lies_kanonisch_in(ordner, name).unwrap().unwrap();
        assert_eq!(
            antwort.headers().get(REVISION_KOPF).unwrap(),
            stand.revision.as_str()
        );
        let quittiert = antwort
            .headers()
            .get(EDIT_REVISION_KOPF)
            .unwrap()
            .to_str()
            .unwrap()
            .parse::<u64>()
            .unwrap();
        assert_eq!(
            quittiert, stand.projekt.edit_revision,
            "Die Quittung nennt den tatsächlich gespeicherten Klangstand"
        );
        quittiert
    }

    /// `format=timing`: quantisieren und wieder zurücknehmen.
    #[tokio::test]
    async fn timing_put_quantisiert_und_laesst_sich_zuruecknehmen() {
        let (o, revision) = raster_ordner_fuer("timing-put", "Timing");
        let muster = lies_kanonisch_in(&o, "Timing")
            .unwrap()
            .unwrap()
            .projekt
            .global_sequencer
            .unwrap()
            .state
            .pattern_ids[0]
            .clone();
        let vorher = muster_starts(&o, "Timing", &muster);
        let noten_vorher = lies_kanonisch_in(&o, "Timing")
            .unwrap()
            .unwrap()
            .projekt
            .patterns
            .clone();
        let edit_vorher = lies_kanonisch_in(&o, "Timing")
            .unwrap()
            .unwrap()
            .projekt
            .edit_revision;
        assert!(
            vorher.iter().any(|tick| tick % 960 != 0),
            "ohne eine Note neben dem Viertel misst dieser Test nichts: {vorher:?}"
        );

        // Kontrolle zuerst: 0 % bewegt keine Note.
        let rumpf =
            serde_json::json!({ "muster": muster.0, "start": { "nenner": 4 }, "staerke": 0 })
                .to_string();
        let antwort = antwort_sichern_mit_format(
            &o,
            "Timing",
            &rumpf,
            Some(&revision),
            ProjektFormat::Timing,
            Some(1),
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        let edit_null = quittierte_editrevision(&o, "Timing", &antwort);
        assert_eq!(
            edit_null, edit_vorher,
            "0 % bestätigt den unveränderten Stand"
        );
        let quittung = antwort_json(antwort).await;
        assert_eq!(quittung["bewegt"], 0, "0 % bewegt nichts");
        assert_eq!(muster_starts(&o, "Timing", &muster), vorher);
        assert_eq!(
            lies_kanonisch_in(&o, "Timing")
                .unwrap()
                .unwrap()
                .projekt
                .patterns,
            noten_vorher,
            "0 % erhält auch Ursprung und Subticks vollständig"
        );
        let revision = quittung["revision"].as_str().unwrap().to_string();

        // Und jetzt ganz.
        let rumpf =
            serde_json::json!({ "muster": muster.0, "start": { "nenner": 4 }, "staerke": 100 })
                .to_string();
        let antwort = antwort_sichern_mit_format(
            &o,
            "Timing",
            &rumpf,
            Some(&revision),
            ProjektFormat::Timing,
            Some(1),
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        let edit_quantisiert = quittierte_editrevision(&o, "Timing", &antwort);
        assert!(
            edit_quantisiert > edit_null,
            "Die reale Notenänderung hat einen neueren Klangstand"
        );
        let quittung = antwort_json(antwort).await;
        assert_eq!(
            quittung["bearbeitung"], "gemerkt",
            "der Schritt ist gemerkt"
        );
        // Die Marke sagt, wie viele Noten die Tat bewegt hat.
        let bewegt = quittung["bewegt"].as_u64().expect("die Zahl der Noten");
        let soll = if bewegt == 1 {
            "1 Note quantisiert".to_string()
        } else {
            format!("{bewegt} Noten quantisiert")
        };
        assert_eq!(
            bearbeitung::stats("Timing", Some(1)).undo_label.as_deref(),
            Some(soll.as_str()),
            "die Marke ist der Satz der Tat"
        );
        let nachher = muster_starts(&o, "Timing", &muster);
        assert!(
            nachher.iter().all(|tick| tick % 960 == 0),
            "alles auf dem Viertel: {nachher:?}"
        );
        assert_ne!(nachher, vorher);
        let revision = quittung["revision"].as_str().unwrap().to_string();

        // Zurücknehmen — über den Bearbeitungsdienst, wie jeder andere Schritt.
        let antwort = antwort_sichern_mit_format(
            &o,
            "Timing",
            r#"{"tat":"rueckgaengig"}"#,
            Some(&revision),
            ProjektFormat::Bearbeitung,
            Some(1),
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        assert!(
            quittierte_editrevision(&o, "Timing", &antwort) > edit_quantisiert,
            "Rückgängig ist ein neuer Klangstand"
        );
        assert_eq!(
            muster_starts(&o, "Timing", &muster),
            vorher,
            "rueckgaengig stellt die Ausgangsnoten wieder her"
        );
        let _ = std::fs::remove_dir_all(&o);
    }

    /// Die Vorschau rechnet und schreibt nicht.
    ///
    /// Dazu die Kontrolle im selben Test: Derselbe Rumpf ohne
    /// `vorschau` schreibt sehr wohl. Ohne sie bestünde dieser Test auch
    /// für eine Quantisierung, die überhaupt nichts bewegt.
    #[tokio::test]
    async fn timing_vorschau_rechnet_ohne_zu_schreiben() {
        let (o, revision) = raster_ordner_fuer("timing-vorschau", "TimingVorschau");
        let muster = lies_kanonisch_in(&o, "TimingVorschau")
            .unwrap()
            .unwrap()
            .projekt
            .global_sequencer
            .unwrap()
            .state
            .pattern_ids[0]
            .clone();
        let vorher = muster_starts(&o, "TimingVorschau", &muster);
        let datei_vorher = lies_in(&o, "TimingVorschau").unwrap();
        assert!(
            vorher.iter().any(|tick| tick % 960 != 0),
            "ohne eine Note neben dem Viertel misst dieser Test nichts: {vorher:?}"
        );

        // Ohne `erwartet` — eine Vorschau bindet sich an keinen Stand.
        let rumpf = serde_json::json!({
            "muster": muster.0,
            "start": { "nenner": 4 },
            "staerke": 100,
            "vorschau": true,
        })
        .to_string();
        let antwort = antwort_sichern_mit_format(
            &o,
            "TimingVorschau",
            &rumpf,
            None,
            ProjektFormat::Timing,
            None,
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        let quittung = antwort_json(antwort).await;
        assert_eq!(quittung["vorschau"], true);
        assert_eq!(
            quittung["revision"].as_str(),
            Some(revision.as_str()),
            "die Vorschau nennt den Stand, auf dem sie gerechnet hat"
        );
        assert!(quittung["bewegt"].as_u64().unwrap() > 0);
        let noten = quittung["noten"].as_array().expect("Notenliste");
        assert!(!noten.is_empty(), "die bewegten Noten stehen einzeln da");
        for note in noten {
            assert_eq!(
                note["startNachher"].as_i64().unwrap() % 960,
                0,
                "die Vorschau zeigt das Viertel"
            );
            assert_ne!(note["startVorher"], note["startNachher"]);
        }
        assert_eq!(quittung["gekuerzt"], false);

        assert_eq!(
            lies_in(&o, "TimingVorschau").as_deref(),
            Some(datei_vorher.as_str()),
            "eine Vorschau schreibt nicht"
        );
        assert_eq!(muster_starts(&o, "TimingVorschau", &muster), vorher);

        // Kontrolle: derselbe Wunsch ohne `vorschau` schreibt.
        let rumpf =
            serde_json::json!({ "muster": muster.0, "start": { "nenner": 4 }, "staerke": 100 })
                .to_string();
        let antwort = antwort_sichern_mit_format(
            &o,
            "TimingVorschau",
            &rumpf,
            Some(&revision),
            ProjektFormat::Timing,
            None,
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        let nachher = muster_starts(&o, "TimingVorschau", &muster);
        assert_ne!(nachher, vorher, "ohne vorschau bewegt sich dasselbe");
        assert!(nachher.iter().all(|tick| tick % 960 == 0));
        let _ = std::fs::remove_dir_all(&o);
    }

    /// Was `format=timing` nicht annimmt: kein Muster, ein unbekanntes,
    /// eine unmögliche Zahl, kein `erwartet` — und ein `GET` gibt es nicht.
    #[tokio::test]
    async fn timing_put_weist_unvollstaendige_anfragen_benannt_ab() {
        let (o, revision) = raster_ordner_fuer("timing-absagen", "TimingAbsage");
        let vorher = lies_in(&o, "TimingAbsage").unwrap();

        for (was, rumpf, lage) in [
            (
                "ohne muster",
                serde_json::json!({ "staerke": 100 }),
                StatusCode::BAD_REQUEST,
            ),
            (
                "unbekanntes Muster",
                serde_json::json!({ "muster": "pattern:gibtsnicht", "start": { "nenner": 8 } }),
                StatusCode::UNPROCESSABLE_ENTITY,
            ),
            (
                "unmoegliche Staerke",
                serde_json::json!({ "muster": "egal", "staerke": 500 }),
                StatusCode::UNPROCESSABLE_ENTITY,
            ),
            (
                "unbekanntes Feld",
                serde_json::json!({ "muster": "egal", "staerkee": 50 }),
                StatusCode::UNPROCESSABLE_ENTITY,
            ),
        ] {
            let antwort = antwort_sichern_mit_format(
                &o,
                "TimingAbsage",
                &rumpf.to_string(),
                Some(&revision),
                ProjektFormat::Timing,
                None,
            );
            assert_eq!(antwort.status(), lage, "{was}");
        }

        let rumpf = serde_json::json!({ "muster": "egal", "staerke": 50 }).to_string();
        let antwort = antwort_sichern_mit_format(
            &o,
            "TimingAbsage",
            &rumpf,
            None,
            ProjektFormat::Timing,
            None,
        );
        assert_eq!(antwort.status(), StatusCode::BAD_REQUEST, "ohne erwartet");

        let antwort =
            antwort_lesen_mit_format(&o, "TimingAbsage", ProjektFormat::Timing, None, None);
        assert_eq!(
            antwort.status(),
            StatusCode::BAD_REQUEST,
            "format=timing gibt es nur beim Sichern"
        );

        assert_eq!(
            lies_in(&o, "TimingAbsage").as_deref(),
            Some(vorher.as_str()),
            "keine der Absagen darf geschrieben haben"
        );
        let _ = std::fs::remove_dir_all(&o);
    }

    /// Ein Rasterschreiben ohne Adresse, ohne Tat oder mit zweien wird abgewiesen.
    #[tokio::test]
    async fn raster_put_verlangt_genau_eine_tat_an_einem_muster() {
        let (o, revision) = raster_ordner("raster-abweisen");
        let vorher = lies_in(&o, "Raster").unwrap();
        let platz = lies_kanonisch_in(&o, "Raster")
            .unwrap()
            .unwrap()
            .projekt
            .global_sequencer
            .unwrap()
            .state
            .pattern_ids[0]
            .clone();

        for (was, rumpf) in [
            ("ohne muster", serde_json::json!({ "rasten": true })),
            ("ohne Tat", serde_json::json!({ "muster": platz.0 })),
            (
                "mit zwei Taten",
                serde_json::json!({ "muster": platz.0, "rasten": true, "slot": {} }),
            ),
        ] {
            let antwort = antwort_sichern_mit_format(
                &o,
                "Raster",
                &rumpf.to_string(),
                Some(&revision),
                ProjektFormat::Raster,
                None,
            );
            assert_eq!(
                antwort.status(),
                StatusCode::BAD_REQUEST,
                "{was} haette abgelehnt werden muessen"
            );
        }
        // Ein unbekanntes Muster ist 422, kein stiller Erfolg.
        let rumpf =
            serde_json::json!({ "muster": "pattern:gibtsnicht", "rasten": true }).to_string();
        let antwort = antwort_sichern_mit_format(
            &o,
            "Raster",
            &rumpf,
            Some(&revision),
            ProjektFormat::Raster,
            None,
        );
        assert_eq!(antwort.status(), StatusCode::UNPROCESSABLE_ENTITY);
        // Und ohne `erwartet` wird auch hier nicht geschrieben.
        let rumpf = serde_json::json!({ "muster": platz.0, "rasten": true }).to_string();
        let antwort =
            antwort_sichern_mit_format(&o, "Raster", &rumpf, None, ProjektFormat::Raster, None);
        assert_eq!(antwort.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            lies_in(&o, "Raster").as_deref(),
            Some(vorher.as_str()),
            "keine der Absagen darf geschrieben haben"
        );

        // Kontrolle im selben Test: dieselbe Datei, richtige Form — 200.
        let antwort = antwort_sichern_mit_format(
            &o,
            "Raster",
            &rumpf,
            Some(&revision),
            ProjektFormat::Raster,
            None,
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        assert_ne!(
            lies_in(&o, "Raster").as_deref(),
            Some(vorher.as_str()),
            "jetzt steht das kanonische Dokument dort"
        );
        let _ = std::fs::remove_dir_all(&o);
    }

    /// Ein unbekanntes `format` bleibt eine 400 — auch mit dem dritten Wert
    /// daneben.
    #[test]
    fn nur_drei_formatwerte_sind_erlaubt() {
        for gut in [
            None,
            Some(""),
            Some("legacy"),
            Some("kanonisch"),
            Some("raster"),
        ] {
            assert!(projektformat(gut).is_ok(), "{gut:?} muss erlaubt sein");
        }
        for schlecht in [Some("rastern"), Some("Raster"), Some("v2")] {
            assert!(
                projektformat(schlecht).is_err(),
                "{schlecht:?} haette abgelehnt werden muessen"
            );
        }
    }

    /// Ein erfolgreiches `PUT` hinterlässt eine Meldung — ein gescheitertes nicht.
    ///
    /// Das ist genau das, was `ws.rs` im Statustakt abholt und als
    /// `projektGeschrieben` hinausschickt. Geprüft wird hier die Quelle:
    /// Ohne sie wäre das Ereignis eine Behauptung über einen Zustand, den
    /// niemand gezählt hat.
    #[test]
    fn nur_ein_geschriebenes_projekt_meldet_sich() {
        let o = tempordner("signal");
        let name = format!(
            "Signal {}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        assert!(name_erlaubt(&name), "der Testname muss ablegbar sein");

        // Die Kontrolle zuerst: Eine Absage darf nichts melden. Ohne
        // sie bewiese der Treffer unten nur, dass irgendetwas zählt.
        let vor_der_absage = geschrieben_stand();
        let absage = antwort_sichern(&o, &name, FLAECHE, Some("0000000000000000"));
        assert_eq!(
            absage.status(),
            StatusCode::CONFLICT,
            "die Datei gibt es noch nicht"
        );
        let (_, nach_absage) = geschrieben_seit(vor_der_absage);
        assert!(
            !nach_absage.iter().any(|m| m.name == name),
            "ein Konflikt hat nichts geschrieben und darf nichts melden"
        );

        let vorher = geschrieben_stand();
        let antwort = antwort_sichern(&o, &name, FLAECHE, Some(REVISION_NEU));
        assert_eq!(antwort.status(), StatusCode::OK);

        let (jetzt, neue) = geschrieben_seit(vorher);
        assert!(jetzt > vorher, "der Zaehler muss gestiegen sein");
        let meine: Vec<&Schreibmeldung> = neue.iter().filter(|m| m.name == name).collect();
        assert_eq!(meine.len(), 1, "genau eine Meldung fuer dieses Projekt");
        assert_eq!(meine[0].format, "legacy");
        assert_eq!(
            meine[0].revision,
            revision_von(FLAECHE),
            "die gemeldete Revision ist die der geschriebenen Datei"
        );
        assert_eq!(meine[0].sitzung, None, "dieses PUT nannte keine Sitzung");

        // Und wer schon auf dem neuen Stand sitzt, bekommt sie nicht noch
        // einmal — sonst holte jede Verbindung bei jedem Takt nach.
        let (_, noch_einmal) = geschrieben_seit(jetzt);
        assert!(
            !noch_einmal.iter().any(|m| m.name == name),
            "dieselbe Meldung darf nicht zweimal kommen"
        );

        // Die Sitzungsnummer geht durch, wenn sie genannt wird.
        let stand = geschrieben_stand();
        let zweiter = r#"{"v":2,"tempo":90,"masterDb":0,"spuren":[],"clips":[]}"#;
        let antwort = antwort_sichern_mit_format(
            &o,
            &name,
            zweiter,
            Some(&revision_von(FLAECHE)),
            ProjektFormat::Legacy,
            Some(4711),
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        let (_, neue) = geschrieben_seit(stand);
        let meine: Vec<&Schreibmeldung> = neue.iter().filter(|m| m.name == name).collect();
        assert_eq!(meine.len(), 1);
        assert_eq!(meine[0].sitzung, Some(4711));
        let _ = std::fs::remove_dir_all(&o);
    }

    // ── Der Bearbeitungsdienst über die Route

    /// Schreibt ein kanonisches Dokument über dieselbe Route wie die
    /// Piano-Roll und gibt die Quittung zurück.
    async fn kanonisch_sichern(
        ordner: &Path,
        name: &str,
        projekt: &Project,
        erwartet: &str,
        sitzung: Option<u32>,
    ) -> serde_json::Value {
        let rumpf = serde_json::to_string(projekt).expect("darstellbar");
        let antwort = antwort_sichern_mit_format(
            ordner,
            name,
            &rumpf,
            Some(erwartet),
            ProjektFormat::Kanonisch,
            sitzung,
        );
        assert_eq!(antwort.status(), StatusCode::OK, "kanonisch gesichert");
        antwort_json(antwort).await
    }

    #[tokio::test]
    async fn kanonischer_put_nimmt_fx_automation_nur_auf_eigene_effekte_an() {
        let mut projekt = migration::migrate(
            &serde_json::json!({
                "v": 2,
                "tempo": 120.0,
                "spuren": 1,
                "clips": [{
                    "id": "fx-put-audio",
                    "pfad": "source.wav",
                    "spur": 0,
                    "startTakt": 0.0,
                    "laengeTakte": 1.0
                }]
            }),
            "fx-put-root-guard",
        )
        .unwrap();
        let mut instrument = projekt.tracks[0].clone();
        instrument.id = ObjectId("track:fx-put-instrument".into());
        instrument.name = "Instrument".into();
        instrument.content = crate::projekt::TrackContent::Instrument {
            instrument: crate::projekt::Instrument {
                name: "Testinstrument".into(),
                sample_source_id: None,
                root_note: 60,
                voice_mode: crate::projekt::VoiceMode::Poly,
                note_mode: crate::projekt::NoteMode::OneShot,
                voice_limit: 8,
                glide_ms: 0.0,
                choke_group: 0,
                parameters: crate::projekt::Parameters::new(),
            },
        };
        let effect_id = ObjectId("fx:instrument-only".into());
        instrument.channel.effects.push(crate::projekt::Effect {
            id: effect_id.clone(),
            kind: crate::projekt::EffectKind::Echo,
            enabled: true,
            bypassed: false,
            mix: 0.5,
            beats: 1.0,
            length: 0.5,
            damping: 0.5,
            parameters: crate::projekt::Parameters::new(),
        });
        let track_id = instrument.id.clone();
        projekt.tracks.push(instrument);
        projekt.arrangements[0].track_ids.push(track_id.clone());
        projekt.automation.push(crate::projekt::AutomationLane {
            id: ObjectId("automation:instrument-fx-put".into()),
            target_id: track_id,
            effect_id: Some(effect_id),
            parameter: "mix".into(),
            enabled: true,
            mode: crate::projekt::AutomationMode::Read,
            points: vec![crate::projekt::AutomationPoint {
                id: ObjectId("automation:instrument-fx-put:p0".into()),
                at: crate::projekt::MusicalTime::ZERO,
                value: 0.75,
                curve: "linear".into(),
            }],
            rhythmus: None,
        });

        let ordner = tempordner("fx-put-instrument-guard");
        let sichern = |name: &str, projekt: &crate::projekt::Project| {
            antwort_sichern_mit_format(
                &ordner,
                name,
                &serde_json::to_string(projekt).unwrap(),
                Some("neu"),
                ProjektFormat::Kanonisch,
                None,
            )
        };
        assert_eq!(sichern("FxPut", &projekt).status(), StatusCode::OK);
        assert!(lies_kanonisch_in(&ordner, "FxPut").unwrap().is_some());
        projekt.automation[0].effect_id = Some(ObjectId("fx:einer-anderen-spur".into()));
        let antwort = sichern("FxFremd", &projekt);
        assert_eq!(antwort.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert!(antworttext(antwort).await.contains("genau einen Effekt"));
        assert!(lies_kanonisch_in(&ordner, "FxFremd").unwrap().is_none());
    }

    #[test]
    fn freeze_erhaelt_unveraenderte_fx_bahn_und_sperrt_aenderung_oder_entfernung() {
        let mut vorher = migration::migrate(
            &serde_json::json!({
                "v": 2,
                "tempo": 120.0,
                "spuren": 1,
                "clips": [{
                    "id": "fx-freeze",
                    "pfad": "source.wav",
                    "spur": 0,
                    "startTakt": 0.0,
                    "laengeTakte": 1.0
                }]
            }),
            "fx-freeze-guard",
        )
        .unwrap();
        let track = vorher.tracks[0].id.clone();
        let effect = ObjectId("fx:freeze-guard".into());
        vorher.tracks[0]
            .channel
            .effects
            .push(crate::projekt::Effect {
                id: effect.clone(),
                kind: crate::projekt::EffectKind::Echo,
                enabled: true,
                bypassed: false,
                mix: 0.5,
                beats: 1.0,
                length: 0.5,
                damping: 0.5,
                parameters: crate::projekt::Parameters::new(),
            });
        vorher.automation.push(crate::projekt::AutomationLane {
            id: ObjectId("automation:freeze-guard".into()),
            target_id: track.clone(),
            effect_id: Some(effect),
            parameter: "mix".into(),
            enabled: true,
            mode: crate::projekt::AutomationMode::Read,
            points: vec![crate::projekt::AutomationPoint {
                id: ObjectId("automation:freeze-guard:p0".into()),
                at: crate::projekt::MusicalTime::ZERO,
                value: 0.5,
                curve: "linear".into(),
            }],
            rhythmus: None,
        });
        let mut gefroren = vorher.clone();
        gefroren.clips[0]
            .processing
            .push(crate::projekt::Processing {
                id: ObjectId("processing:freeze-guard".into()),
                kind: crate::projekt::ProcessingKind::Freeze,
                enabled: true,
                parameters: crate::projekt::Parameters::new(),
                source_range: None,
                frequency_range_hz: None,
                result_source_id: None,
            });

        assert!(fx_bahnen_bei_freeze_unveraendert(&vorher, &gefroren).is_ok());
        let mut geaendert = gefroren.clone();
        geaendert.automation[0].points[0].value = 0.75;
        assert!(
            fx_bahnen_bei_freeze_unveraendert(&gefroren, &geaendert)
                .unwrap_err()
                .contains("erst auftauen")
        );
        let mut entfernt = gefroren.clone();
        entfernt.automation.clear();
        assert!(
            fx_bahnen_bei_freeze_unveraendert(&gefroren, &entfernt)
                .unwrap_err()
                .contains("erst auftauen")
        );
    }

    #[test]
    fn freeze_erhaelt_fx_liste_und_sperrt_aenderung_aber_nicht_spurloeschung() {
        let mut vorher = migration::migrate(
            &serde_json::json!({
                "v": 2,
                "tempo": 120.0,
                "spuren": 1,
                "clips": [{
                    "id": "fx-freeze-list",
                    "pfad": "source.wav",
                    "spur": 0,
                    "startTakt": 0.0,
                    "laengeTakte": 1.0
                }]
            }),
            "fx-freeze-list-guard",
        )
        .unwrap();
        vorher.tracks[0]
            .channel
            .effects
            .push(crate::projekt::Effect {
                id: ObjectId("fx:freeze-list".into()),
                kind: crate::projekt::EffectKind::Echo,
                enabled: true,
                bypassed: false,
                mix: 0.5,
                beats: 1.0,
                length: 0.5,
                damping: 0.5,
                parameters: crate::projekt::Parameters::new(),
            });
        let mut gefroren = vorher.clone();
        gefroren.clips[0]
            .processing
            .push(crate::projekt::Processing {
                id: ObjectId("processing:freeze-list".into()),
                kind: crate::projekt::ProcessingKind::Freeze,
                enabled: true,
                parameters: crate::projekt::Parameters::new(),
                source_range: None,
                frequency_range_hz: None,
                result_source_id: None,
            });

        assert!(fx_effekte_bei_freeze_unveraendert(&vorher, &gefroren).is_ok());
        let mut veraendert = gefroren.clone();
        veraendert.tracks[0].channel.effects[0].mix = 0.75;
        assert!(
            fx_effekte_bei_freeze_unveraendert(&gefroren, &veraendert)
                .unwrap_err()
                .contains("erst auftauen")
        );

        let mut aufgetaut = gefroren.clone();
        aufgetaut.clips[0].processing.clear();
        assert!(fx_effekte_bei_freeze_unveraendert(&gefroren, &aufgetaut).is_ok());
        let mut spur_geloescht = gefroren;
        spur_geloescht.tracks.clear();
        assert!(fx_effekte_bei_freeze_unveraendert(&vorher, &spur_geloescht).is_ok());
    }

    #[tokio::test]
    async fn kanonischer_put_sperrt_fx_aenderung_auf_freeze_ohne_datei_oder_revision_zu_aendern() {
        let mut projekt = migration::migrate(
            &serde_json::json!({
                "v": 2,
                "tempo": 120.0,
                "spuren": 1,
                "clips": [{
                    "id": "fx-freeze-list-put",
                    "pfad": "source.wav",
                    "spur": 0,
                    "startTakt": 0.0,
                    "laengeTakte": 1.0
                }]
            }),
            "fx-freeze-list-put-guard",
        )
        .unwrap();
        projekt.tracks[0]
            .channel
            .effects
            .push(crate::projekt::Effect {
                id: ObjectId("fx:freeze-list-put".into()),
                kind: crate::projekt::EffectKind::Echo,
                enabled: true,
                bypassed: false,
                mix: 0.5,
                beats: 1.0,
                length: 0.5,
                damping: 0.5,
                parameters: crate::projekt::Parameters::new(),
            });
        let ordner = tempordner("fx-freeze-list-put-guard");
        let erste = kanonisch_sichern(&ordner, "FxFreezeList", &projekt, "neu", None).await;
        let revision = erste["revision"]
            .as_str()
            .expect("neue Revision")
            .to_owned();

        projekt.clips[0]
            .processing
            .push(crate::projekt::Processing {
                id: ObjectId("processing:freeze-list-put".into()),
                kind: crate::projekt::ProcessingKind::Freeze,
                enabled: true,
                parameters: crate::projekt::Parameters::new(),
                source_range: None,
                frequency_range_hz: None,
                result_source_id: None,
            });
        let eingefroren =
            kanonisch_sichern(&ordner, "FxFreezeList", &projekt, &revision, None).await;
        let freeze_revision = eingefroren["revision"].as_str().unwrap().to_owned();
        let pfad = datei_in(&ordner, "FxFreezeList").expect("Projektpfad");
        let bytes_vorher = std::fs::read(&pfad).expect("Freeze-Datei");

        projekt.tracks[0].channel.effects[0].mix = 0.75;
        let antwort = antwort_sichern_mit_format(
            &ordner,
            "FxFreezeList",
            &serde_json::to_string(&projekt).unwrap(),
            Some(&freeze_revision),
            ProjektFormat::Kanonisch,
            None,
        );
        assert_eq!(antwort.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert!(antworttext(antwort).await.contains("erst auftauen"));
        let gespeicherter = lies_kanonisch_in(&ordner, "FxFreezeList")
            .unwrap()
            .expect("Freeze-Projekt bleibt erhalten");
        assert_eq!(gespeicherter.revision, freeze_revision);
        assert_eq!(gespeicherter.projekt.tracks[0].channel.effects[0].mix, 0.5);
        assert_eq!(std::fs::read(&pfad).unwrap(), bytes_vorher);

        // Freeze/Unfreeze und Restore mit derselben gebundenen FX-Liste bleiben moeglich.
        projekt.tracks[0].channel.effects[0].mix = 0.5;
        kanonisch_sichern(&ordner, "FxFreezeList", &projekt, &freeze_revision, None).await;
        projekt.clips[0].processing.clear();
        let getaut = kanonisch_sichern(
            &ordner,
            "FxFreezeList",
            &projekt,
            &lies_kanonisch_in(&ordner, "FxFreezeList")
                .unwrap()
                .unwrap()
                .revision,
            None,
        )
        .await;
        assert!(getaut["revision"].as_str().is_some());
        assert_eq!(projekt.tracks[0].channel.effects[0].mix, 0.5);
        let _ = std::fs::remove_dir_all(&ordner);
    }

    #[tokio::test]
    async fn kanonischer_put_sperrt_fx_bahn_aenderung_auf_eingefrorener_spur() {
        let mut projekt = migration::migrate(
            &serde_json::json!({
                "v": 2,
                "tempo": 120.0,
                "spuren": 1,
                "clips": [{
                    "id": "fx-freeze-put",
                    "pfad": "source.wav",
                    "spur": 0,
                    "startTakt": 0.0,
                    "laengeTakte": 1.0
                }]
            }),
            "fx-freeze-put-guard",
        )
        .unwrap();
        let track = projekt.tracks[0].id.clone();
        let effect = ObjectId("fx:freeze-put".into());
        projekt.tracks[0]
            .channel
            .effects
            .push(crate::projekt::Effect {
                id: effect.clone(),
                kind: crate::projekt::EffectKind::Echo,
                enabled: true,
                bypassed: false,
                mix: 0.5,
                beats: 1.0,
                length: 0.5,
                damping: 0.5,
                parameters: crate::projekt::Parameters::new(),
            });
        projekt.automation.push(crate::projekt::AutomationLane {
            id: ObjectId("automation:freeze-put".into()),
            target_id: track,
            effect_id: Some(effect),
            parameter: "mix".into(),
            enabled: true,
            mode: crate::projekt::AutomationMode::Read,
            points: vec![crate::projekt::AutomationPoint {
                id: ObjectId("automation:freeze-put:p0".into()),
                at: crate::projekt::MusicalTime::ZERO,
                value: 0.5,
                curve: "linear".into(),
            }],
            rhythmus: None,
        });
        projekt.clips[0]
            .processing
            .push(crate::projekt::Processing {
                id: ObjectId("processing:freeze-put".into()),
                kind: crate::projekt::ProcessingKind::Freeze,
                enabled: true,
                parameters: crate::projekt::Parameters::new(),
                source_range: None,
                frequency_range_hz: None,
                result_source_id: None,
            });

        let ordner = tempordner("fx-freeze-put-guard");
        let quittung = kanonisch_sichern(&ordner, "FxFreeze", &projekt, "neu", None).await;
        let revision = quittung["revision"].as_str().expect("neue Revision");
        projekt.automation[0].points[0].value = 0.75;
        let antwort = antwort_sichern_mit_format(
            &ordner,
            "FxFreeze",
            &serde_json::to_string(&projekt).unwrap(),
            Some(revision),
            ProjektFormat::Kanonisch,
            None,
        );
        assert_eq!(antwort.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert!(antworttext(antwort).await.contains("erst auftauen"));
        let gespeichert = lies_kanonisch_in(&ordner, "FxFreeze")
            .unwrap()
            .expect("Ursprungsprojekt bleibt erhalten");
        assert_eq!(gespeichert.projekt.automation[0].points[0].value, 0.5);
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Klanguebernahme im Sequenzer ist ein normaler ruecknehmbarer Schritt:
    /// der Kanalzug liegt unter dem bekannten Erweiterungseintrag, waehrend
    /// freie Noten und fremde Erweiterungen unangetastet bleiben.
    #[tokio::test]
    async fn seq_arbeitsplatz_route_klang_undo_erhaelt_noten_und_extensions() {
        let name = "Seq Klang Undo";
        let (o, _) = raster_ordner_fuer("seq-arbeitsplatz-klang-undo", name);
        let mut projekt = lies_kanonisch_in(&o, name).unwrap().unwrap().projekt;
        projekt
            .extensions
            .insert("fremd".into(), serde_json::json!({"behalten": [1, 2, 3]}));
        projekt.extensions.insert(
            "seqArbeitsplatz".into(),
            serde_json::json!({
                "kanalzug": {"seqStimmeGainDb": [-6.0, 0.0], "seqFader": 1.0}
            }),
        );
        let revision = schreibe_kanonisch_geprueft_in(&o, name, &projekt, None).unwrap();
        let vorher = projekt.clone();
        let (_, index) = globales_muster(&projekt, 0);
        projekt.patterns[index].notes[0].pitch = 47;
        projekt.patterns[index].notes[0].start = crate::projekt::MusicalTime {
            tick: 17,
            sub_tick: 123,
        };
        let quittung = kanonisch_sichern(&o, name, &projekt, &revision, Some(576)).await;
        assert_eq!(quittung["bearbeitung"], "gemerkt", "{quittung}");
        let mut stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        let noten = stand.projekt.patterns.clone();
        stand.projekt.extensions.get_mut("seqArbeitsplatz").unwrap()["kanalzug"]["seqStimmeGainDb"]
            [0] = serde_json::json!(-12.0);
        let quittung =
            kanonisch_sichern(&o, name, &stand.projekt, &stand.revision, Some(576)).await;
        assert_eq!(quittung["bearbeitung"], "gemerkt", "{quittung}");
        assert_eq!(
            quittung["rueckgaengig"], 2,
            "Notenverlauf bleibt erhalten: {quittung}"
        );
        let revision = quittung["revision"].as_str().unwrap();

        let antwort = antwort_sichern_mit_format(
            &o,
            name,
            r#"{"tat":"rueckgaengig"}"#,
            Some(revision),
            ProjektFormat::Bearbeitung,
            Some(576),
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        let quittung = antwort_json(antwort).await;
        assert_eq!(quittung["rueckgaengig"], 1);
        assert_eq!(quittung["wiederholen"], 1);
        let danach = lies_kanonisch_in(&o, name).unwrap().unwrap();
        assert_eq!(
            danach.projekt.patterns, noten,
            "auch freie Notenzeiten bleiben genau erhalten"
        );
        assert_eq!(
            danach.projekt.extensions, vorher.extensions,
            "nur Klang wurde zurueckgenommen"
        );

        let antwort = antwort_sichern_mit_format(
            &o,
            name,
            r#"{"tat":"wiederholen"}"#,
            Some(&danach.revision),
            ProjektFormat::Bearbeitung,
            Some(576),
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        let quittung = antwort_json(antwort).await;
        assert_eq!(quittung["rueckgaengig"], 2);
        let danach = lies_kanonisch_in(&o, name).unwrap().unwrap();
        assert_eq!(danach.projekt.patterns, noten);
        assert_eq!(
            danach.projekt.extensions["seqArbeitsplatz"]["kanalzug"]["seqStimmeGainDb"][0],
            -12.0
        );
        assert_eq!(
            danach.projekt.extensions["fremd"],
            vorher.extensions["fremd"]
        );

        // Eine fremde Erweiterung ist ein gewöhnlicher Schritt.
        let mut fremd = danach.projekt;
        fremd.extensions.get_mut("fremd").unwrap()["behalten"] = serde_json::json!([4]);
        let antwort = antwort_sichern_ausfuehrlich(
            &o,
            name,
            &serde_json::to_string(&fremd).unwrap(),
            Some(&danach.revision),
            ProjektFormat::Kanonisch,
            Some(576),
            true,
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        let quittung = antwort_json(antwort).await;
        assert_eq!(quittung["bearbeitung"], "gemerkt", "{quittung}");
        assert_eq!(quittung["verloren"], 0, "{quittung}");
        assert_eq!(
            bearbeitung::stats(name, Some(576)).undo_groups,
            2,
            "Trockenlauf merkt nichts"
        );
        // Wirklich geschrieben: ein dritter Schritt, die zwei davor bleiben.
        let quittung = kanonisch_sichern(&o, name, &fremd, &danach.revision, Some(576)).await;
        assert_eq!(quittung["bearbeitung"], "gemerkt", "{quittung}");
        assert_eq!(quittung["rueckgaengig"], 3, "{quittung}");
        bearbeitung::vergiss(name);
    }

    /// Setzen, löschen, zurücknehmen — und die Note ist wieder da.
    ///
    /// Der ganze Weg über die Route, wie ihn die Piano-Roll geht: ein
    /// `PUT format=kanonisch` mit dem ganzen Dokument, dann
    /// `PUT format=bearbeitung` mit `tat`. Geprüft wird am Dokument auf der
    /// Platte, nicht an der Quittung.
    #[tokio::test]
    async fn bearbeitung_nimmt_eine_geloeschte_note_zurueck_und_wieder_vor() {
        let (o, _) = raster_ordner_fuer("bearbeitung-undo", "UndoEins");
        let stand = lies_kanonisch_in(&o, "UndoEins").unwrap().unwrap();
        let revision = stand.revision.clone();
        let mut projekt = stand.projekt;
        let platz = projekt.global_sequencer.as_ref().unwrap().state.pattern_ids[0].clone();
        let index = projekt
            .patterns
            .iter()
            .position(|muster| muster.id == platz)
            .unwrap();
        let vorher: Vec<ObjectId> = projekt.patterns[index]
            .notes
            .iter()
            .map(|note| note.id.clone())
            .collect();
        assert!(vorher.len() >= 2, "das Muster hat Noten zum Loeschen");
        let weg = projekt.patterns[index].notes.remove(0).id;

        let quittung = kanonisch_sichern(&o, "UndoEins", &projekt, &revision, Some(9)).await;
        assert_eq!(quittung["bearbeitung"], "gemerkt");
        assert_eq!(quittung["rueckgaengig"], 1);
        assert_eq!(quittung["wiederholen"], 0);
        let revision = quittung["revision"].as_str().unwrap().to_string();

        // Die Tiefe steht auch ohne Schreiben zur Verfügung.
        let sicht = antwort_json(antwort_lesen_mit_format(
            &o,
            "UndoEins",
            ProjektFormat::Bearbeitung,
            Some(9),
            None,
        ))
        .await;
        assert_eq!(sicht["rueckgaengig"], 1);
        assert_eq!(sicht["revision"], revision.as_str());
        assert!(sicht["marke"].is_string(), "der Schritt hat eine Marke");

        // Kontrolle: eine andere Sitzung hat nichts gemerkt.
        let fremd = antwort_json(antwort_lesen_mit_format(
            &o,
            "UndoEins",
            ProjektFormat::Bearbeitung,
            None,
            None,
        ))
        .await;
        assert_eq!(fremd["rueckgaengig"], 0);

        // Zurücknehmen.
        let antwort = antwort_sichern_mit_format(
            &o,
            "UndoEins",
            r#"{"tat":"rueckgaengig"}"#,
            Some(&revision),
            ProjektFormat::Bearbeitung,
            Some(9),
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        let quittung = antwort_json(antwort).await;
        assert_eq!(quittung["rueckgaengig"], 0);
        assert_eq!(quittung["wiederholen"], 1);
        let revision = quittung["revision"].as_str().unwrap().to_string();

        let danach = lies_kanonisch_in(&o, "UndoEins").unwrap().unwrap().projekt;
        let muster = danach.patterns.iter().find(|m| m.id == platz).unwrap();
        let ids: Vec<ObjectId> = muster.notes.iter().map(|note| note.id.clone()).collect();
        assert_eq!(ids, vorher, "die geloeschte Note ist wertgleich zurueck");
        assert!(
            danach.edit_revision > projekt.edit_revision,
            "Rueckgaengig ist eine neue, hoehere Revision"
        );

        // Und wieder vor.
        let antwort = antwort_sichern_mit_format(
            &o,
            "UndoEins",
            r#"{"tat":"wiederholen"}"#,
            Some(&revision),
            ProjektFormat::Bearbeitung,
            Some(9),
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        let quittung = antwort_json(antwort).await;
        assert_eq!(quittung["rueckgaengig"], 1);
        assert_eq!(quittung["wiederholen"], 0);
        let revision = quittung["revision"].as_str().unwrap().to_string();
        let danach = lies_kanonisch_in(&o, "UndoEins").unwrap().unwrap().projekt;
        let muster = danach.patterns.iter().find(|m| m.id == platz).unwrap();
        assert!(
            !muster.notes.iter().any(|note| note.id == weg),
            "wiederholen loescht sie wieder"
        );

        // Kontrolle: noch einmal wiederholen geht nicht, und es wird gesagt.
        let antwort = antwort_sichern_mit_format(
            &o,
            "UndoEins",
            r#"{"tat":"wiederholen"}"#,
            Some(&revision),
            ProjektFormat::Bearbeitung,
            Some(9),
        );
        assert_eq!(antwort.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(antwort_json(antwort).await["code"], "historyEmpty");
        bearbeitung::vergiss("UndoEins");
        let _ = std::fs::remove_dir_all(&o);
    }

    /// Eine Änderung, die der Dienst nicht kennt, fällt nicht still
    /// durch — sie sagt es und räumt die Historie ab.
    #[tokio::test]
    async fn bearbeitung_meldet_eine_unbekannte_aenderung() {
        let (o, _) = raster_ordner_fuer("bearbeitung-unbekannt", "UndoZwei");
        let stand = lies_kanonisch_in(&o, "UndoZwei").unwrap().unwrap();
        let revision = stand.revision.clone();
        let mut projekt = stand.projekt;
        let platz = projekt.global_sequencer.as_ref().unwrap().state.pattern_ids[0].clone();
        let index = projekt
            .patterns
            .iter()
            .position(|muster| muster.id == platz)
            .unwrap();
        projekt.patterns[index].notes.remove(0);
        let quittung = kanonisch_sichern(&o, "UndoZwei", &projekt, &revision, Some(3)).await;
        assert_eq!(quittung["bearbeitung"], "gemerkt");
        let revision = quittung["revision"].as_str().unwrap().to_string();

        // Jetzt etwas, das der Dienst nicht ausdrücken kann: der Name des Projekts.
        projekt.name = "Anders".into();
        let quittung = kanonisch_sichern(&o, "UndoZwei", &projekt, &revision, Some(3)).await;
        assert_eq!(quittung["bearbeitung"], "unbekannt");
        assert!(
            quittung["bearbeitungGrund"]
                .as_str()
                .is_some_and(|g| g.contains("name")),
            "der Grund nennt das Feld: {quittung}"
        );
        assert_eq!(quittung["rueckgaengig"], 0, "das Gemerkte ist verworfen");
        let revision = quittung["revision"].as_str().unwrap().to_string();

        let antwort = antwort_sichern_mit_format(
            &o,
            "UndoZwei",
            r#"{"tat":"rueckgaengig"}"#,
            Some(&revision),
            ProjektFormat::Bearbeitung,
            Some(3),
        );
        assert_eq!(antwort.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(antwort_json(antwort).await["code"], "historyEmpty");
        bearbeitung::vergiss("UndoZwei");
        let _ = std::fs::remove_dir_all(&o);
    }

    /// Ein Rumpf ohne `tat` und ein `PUT` ohne `erwartet` werden benannt,
    /// nicht geraten.
    #[tokio::test]
    async fn bearbeitung_verlangt_tat_und_erwartet() {
        let (o, revision) = raster_ordner_fuer("bearbeitung-rumpf", "UndoDrei");
        let ohne_tat = antwort_sichern_mit_format(
            &o,
            "UndoDrei",
            r#"{"tat":"tanzen"}"#,
            Some(&revision),
            ProjektFormat::Bearbeitung,
            None,
        );
        assert_eq!(ohne_tat.status(), StatusCode::BAD_REQUEST);
        assert_eq!(antworttext(ohne_tat).await, BEARBEITUNG_OHNE_TAT);

        let ohne_erwartet = antwort_sichern_mit_format(
            &o,
            "UndoDrei",
            r#"{"tat":"rueckgaengig"}"#,
            None,
            ProjektFormat::Bearbeitung,
            None,
        );
        assert_eq!(ohne_erwartet.status(), StatusCode::BAD_REQUEST);
        assert_eq!(antworttext(ohne_erwartet).await, OHNE_ERWARTET);
        let _ = std::fs::remove_dir_all(&o);
    }

    /// Ein kanonisches Projekt mit zwei Audioclips, zwei Mustern und einem globalen
    /// Sequenzer — der Stand, den jedes Projekt nach seinem ersten kanonischen Schreiben hat
    /// (Rolle, Bahn oder Abschnitt). Die Historie beginnt erst dort: Eine Altformat-Datei hat
    /// keinen kanonischen Vorgänger, auf den ein Rückgängig zeigen könnte.
    fn folge_ordner(was: &str, name: &str) -> (crate::testordner::Testordner, String) {
        let o = tempordner(was);
        let schnitt = serde_json::json!({
            "v": 2, "tempo": 120.0, "masterDb": 0.0,
            "spuren": [{ "name": "A" }, { "name": "B" }],
            "clips": [
                { "id": "eins", "pfad": "a.wav", "name": "Eins", "spur": 0,
                  "startTakt": 1.0, "laengeTakte": 4.0, "quelleStartS": 0.0, "db": -3.0 },
                { "id": "zwei", "pfad": "b.wav", "name": "Zwei", "spur": 1,
                  "startTakt": 2.0, "laengeTakte": 2.0, "quelleStartS": 0.0, "db": 0.0 }
            ]
        });
        let sequenzer: serde_json::Value = serde_json::from_str::<serde_json::Value>(SEQ_ALT)
            .expect("SEQ_ALT")["sequenzer"]
            .clone();
        let alt = serde_json::json!({ "schnitt": schnitt, "sequenzer": sequenzer });
        schreibe_gepruef_in(&o, name, &alt.to_string(), Some(REVISION_NEU)).expect("anlegen");
        // Das erste kanonische Schreiben.
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        let revision =
            schreibe_kanonisch_geprueft_in(&o, name, &stand.projekt, Some(&stand.revision))
                .expect("kanonisch machen");
        (o, revision)
    }

    /// Macht aus einem JSON-Wert, was `JSON.parse` und `JSON.stringify` der Oberflaeche daraus
    /// machen: Eine Zahl ohne Nachkommastelle verliert ihr `.0` (`1.0` wird `1`).
    fn wie_die_oberflaeche(wert: &mut serde_json::Value) {
        use serde_json::Value;
        match wert {
            Value::Number(zahl) => {
                if let Some(f) = zahl.as_f64()
                    && zahl.is_f64()
                    && f.fract() == 0.0
                    && f.abs() < 1e15
                {
                    // Der Wert ist ganz und kleiner als 1e15: die Umwandlung ist verlustfrei.
                    *zahl = serde_json::Number::from(f as i64);
                }
            }
            Value::Array(liste) => liste.iter_mut().for_each(wie_die_oberflaeche),
            Value::Object(karte) => karte.values_mut().for_each(wie_die_oberflaeche),
            _ => {}
        }
    }

    /// Ein Dokument, das durch die Oberflaeche geht, ist dasselbe Dokument.
    #[tokio::test]
    async fn die_rueckgabe_durch_die_oberflaeche_ist_kein_schritt() {
        let o = tempordner("umlauf");
        let name = "ProbeUmlauf";
        let schnitt = serde_json::json!({
            "v": 2, "tempo": 120.0, "masterDb": 0.0,
            "spuren": [{ "name": "A" }, { "name": "B" }],
            "clips": [
                { "id": "eins", "pfad": "a.wav", "name": "Eins", "spur": 0,
                  "startTakt": 1.0, "laengeTakte": 4.0, "quelleStartS": 0.0, "db": -3.0 }
            ]
        });
        let sequenzer: serde_json::Value = serde_json::from_str::<serde_json::Value>(SEQ_ALT)
            .expect("SEQ_ALT")["sequenzer"]
            .clone();
        let alt = serde_json::json!({ "schnitt": schnitt, "sequenzer": sequenzer });
        schreibe_gepruef_in(&o, name, &alt.to_string(), Some(REVISION_NEU)).expect("anlegen");
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        let gelesen: serde_json::Value =
            serde_json::from_str(&stand.text().unwrap()).expect("JSON");
        let mut durch_die_oberflaeche = gelesen.clone();
        wie_die_oberflaeche(&mut durch_die_oberflaeche);
        // Ohne diese Zeile bewiese der Test nichts: Die Darstellung hat sich wirklich geaendert.
        assert_ne!(
            gelesen, durch_die_oberflaeche,
            "das Dokument hat Zahlen mit .0 — sonst beweist dieser Test nichts"
        );
        let antwort = antwort_sichern_mit_format(
            &o,
            name,
            &durch_die_oberflaeche.to_string(),
            Some(&stand.revision),
            ProjektFormat::Kanonisch,
            None,
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        let quittung = antwort_json(antwort).await;
        assert_eq!(
            quittung["bearbeitung"], "nichts",
            "die Rueckgabe des unveraenderten Dokuments ist kein Schritt: {quittung}"
        );
        bearbeitung::vergiss(name);
        let _ = std::fs::remove_dir_all(&o);
    }

    /// Der Inhalt eines Dokuments nach der Gleichheit des Dienstes: ohne die laufende
    /// Nummer und das Herkunftsprotokoll der Sichten, mit nach Kennung sortierten
    /// Objektlisten. Die Nummer zählt jede Bearbeitung mit, auch das Zurücknehmen, und die
    /// Reihenfolge der Listen sagt nichts darüber, was klingt oder was man sieht — ein
    /// Schreiben der Fläche hängt ihre Audiospuren hinten an.
    fn inhaltswert(ordner: &Path, name: &str) -> serde_json::Value {
        let projekt = lies_kanonisch_in(ordner, name).unwrap().unwrap().projekt;
        bearbeitung::inhalt(&projekt)
    }

    fn inhaltshash(ordner: &Path, name: &str) -> String {
        revision_von(&inhaltswert(ordner, name).to_string())
    }

    /// Die erste Stelle, an der zwei Inhalte sich unterscheiden — für die Meldung eines Tests,
    /// damit ein Rot nicht „1426… gegen 6546…“ sagt, sondern wo.
    fn erste_abweichung(
        a: &serde_json::Value,
        b: &serde_json::Value,
        pfad: &str,
    ) -> Option<String> {
        use serde_json::Value;
        match (a, b) {
            (Value::Object(x), Value::Object(y)) => {
                for (schluessel, links) in x {
                    match y.get(schluessel) {
                        Some(rechts) => {
                            if let Some(stelle) =
                                erste_abweichung(links, rechts, &format!("{pfad}/{schluessel}"))
                            {
                                return Some(stelle);
                            }
                        }
                        None => return Some(format!("{pfad}/{schluessel} fehlt rechts")),
                    }
                }
                y.keys()
                    .find(|schluessel| !x.contains_key(*schluessel))
                    .map(|schluessel| format!("{pfad}/{schluessel} fehlt links"))
            }
            (Value::Array(x), Value::Array(y)) => {
                if x.len() != y.len() {
                    return Some(format!("{pfad}: {} gegen {} Einträge", x.len(), y.len()));
                }
                for (i, (links, rechts)) in x.iter().zip(y).enumerate() {
                    if let Some(stelle) = erste_abweichung(links, rechts, &format!("{pfad}[{i}]")) {
                        return Some(stelle);
                    }
                }
                None
            }
            _ => (a != b).then(|| format!("{pfad}: {a} gegen {b}")),
        }
    }

    /// Prüft, dass das Dokument den erwarteten Inhalt hat, und nennt sonst die erste Stelle.
    fn gleicher_inhalt(ordner: &Path, name: &str, soll: &serde_json::Value, was: &str) {
        let ist = inhaltswert(ordner, name);
        assert!(
            ist == *soll,
            "{was}: erste Abweichung {:?}",
            erste_abweichung(&ist, soll, "")
        );
    }

    /// Fährt einen Schritt der Historie und gibt Status und Antwort zurück.
    async fn verlauf_fahren(
        ordner: &Path,
        name: &str,
        tat: &str,
        revision: &str,
        sitzung: Option<u32>,
    ) -> (StatusCode, serde_json::Value) {
        let antwort = antwort_sichern_mit_format(
            ordner,
            name,
            &serde_json::json!({ "tat": tat }).to_string(),
            Some(revision),
            ProjektFormat::Bearbeitung,
            sitzung,
        );
        let status = antwort.status();
        (status, antwort_json(antwort).await)
    }

    /// Das Muster des globalen Sequenzers an Platz `platz` und seine Position im Dokument.
    fn globales_muster(projekt: &Project, platz: usize) -> (ObjectId, usize) {
        let kennung = projekt.global_sequencer.as_ref().unwrap().state.pattern_ids[platz].clone();
        let index = projekt
            .patterns
            .iter()
            .position(|muster| muster.id == kennung)
            .unwrap();
        (kennung, index)
    }

    /// Teilen → Note → Automation → Rückgängig und Wiederholen durch die ganze Folge.
    ///
    /// Das Teilen ist ein Schreiben der Schnittfläche im Altformat (`merge_cut_v2`), die Note
    /// ein kanonisches Schreiben der Rolle, die Automation eines der Bahn mit einer neuen
    /// Spur.
    #[tokio::test]
    async fn gemischte_folge_geht_exakt_rueckwaerts_und_vorwaerts() {
        use crate::projekt::{AutomationLane, AutomationMode, AutomationPoint, MusicalTime};
        let name = "ProbeFolge";
        let (o, r0) = folge_ordner("folge", name);
        let w0 = inhaltswert(&o, name);
        let h0 = inhaltshash(&o, name);

        // 1 — Teilen in der Fläche: das Schreiben der Autosicherung im Altformat.
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        let mut sicht = migration::export_cut_v2(&stand.projekt).expect("Sicht");
        let clips = sicht["clips"].as_array_mut().expect("Clips");
        let halb = clips[0]["laengeTakte"].as_f64().unwrap() / 2.0;
        let mut rechts = clips[0].clone();
        clips[0]["laengeTakte"] = serde_json::json!(halb);
        rechts["id"] = serde_json::json!("rechts");
        rechts["startTakt"] = serde_json::json!(clips[0]["startTakt"].as_f64().unwrap() + halb);
        rechts["laengeTakte"] = serde_json::json!(halb);
        rechts["quelleStartS"] = serde_json::json!(halb * 2.0);
        clips.push(rechts);
        let antwort = antwort_sichern_mit_format(
            &o,
            name,
            &sicht.to_string(),
            Some(&r0),
            ProjektFormat::Legacy,
            None,
        );
        let status = antwort.status();
        let quittung = antwort_json(antwort).await;
        assert_eq!(status, StatusCode::OK, "Teilen gesichert: {quittung}");
        let r1 = quittung["revision"].as_str().unwrap().to_string();
        let w1 = inhaltswert(&o, name);
        let h1 = inhaltshash(&o, name);
        assert_ne!(h1, h0, "das Teilen hat das Dokument geändert");
        assert_eq!(
            stats_der(&o, name).await,
            1,
            "das Teilen liegt als Rückgängig-Schritt bereit"
        );

        // 2 — eine Note weg: das kanonische Schreiben der Rolle.
        let mut projekt = lies_kanonisch_in(&o, name).unwrap().unwrap().projekt;
        let (_, index) = globales_muster(&projekt, 0);
        projekt.patterns[index].notes.remove(0);
        let quittung = kanonisch_sichern(&o, name, &projekt, &r1, None).await;
        assert_eq!(quittung["bearbeitung"], "gemerkt", "die Note: {quittung}");
        let r2 = quittung["revision"].as_str().unwrap().to_string();
        let w2 = inhaltswert(&o, name);
        let h2 = inhaltshash(&o, name);
        assert_ne!(h2, h1);

        // 3 — ein Automationspunkt auf einer neuen Spur: das Schreiben der Bahn.
        let mut projekt = lies_kanonisch_in(&o, name).unwrap().unwrap().projekt;
        let ziel = projekt.decks[0].id.clone();
        projekt.automation.push(AutomationLane {
            id: ObjectId("probe:auto:fader".into()),
            target_id: ziel,
            effect_id: None,
            rhythmus: None,
            parameter: "kanalFader".into(),
            enabled: true,
            mode: AutomationMode::Touch,
            points: vec![AutomationPoint {
                id: ObjectId("probe:auto:p0".into()),
                at: MusicalTime::ticks(960),
                value: 0.5,
                curve: "linear".into(),
            }],
        });
        let quittung = kanonisch_sichern(&o, name, &projekt, &r2, None).await;
        assert_eq!(
            quittung["bearbeitung"], "gemerkt",
            "die Automation: {quittung}"
        );
        let mut revision = quittung["revision"].as_str().unwrap().to_string();
        let w3 = inhaltswert(&o, name);
        let h3 = inhaltshash(&o, name);
        assert_ne!(h3, h2);
        assert_eq!(stats_der(&o, name).await, 3, "drei Schritte liegen bereit");

        // Zurück durch die ganze Folge.
        for (soll, was) in [(&w2, "Automation"), (&w1, "Note"), (&w0, "Teilen")] {
            let (status, antwort) = verlauf_fahren(&o, name, "rueckgaengig", &revision, None).await;
            assert_eq!(status, StatusCode::OK, "{was} zurücknehmen: {antwort}");
            revision = antwort["revision"].as_str().unwrap().to_string();
            gleicher_inhalt(
                &o,
                name,
                soll,
                &format!("nach dem Zurücknehmen von {was} steht der Inhalt von vorher da"),
            );
        }
        // Und wieder vor.
        for (soll, was) in [(&w1, "Teilen"), (&w2, "Note"), (&w3, "Automation")] {
            let (status, antwort) = verlauf_fahren(&o, name, "wiederholen", &revision, None).await;
            assert_eq!(status, StatusCode::OK, "{was} wiederholen: {antwort}");
            revision = antwort["revision"].as_str().unwrap().to_string();
            gleicher_inhalt(
                &o,
                name,
                soll,
                &format!("nach dem Wiederholen von {was} steht der Inhalt von nachher da"),
            );
        }
        // Kontrolle: Die Folge ist zu Ende, und das wird gesagt.
        let (status, antwort) = verlauf_fahren(&o, name, "wiederholen", &revision, None).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(antwort["code"], "historyEmpty");
        bearbeitung::vergiss(name);
        let _ = std::fs::remove_dir_all(&o);
    }

    /// Wie tief der Rückgängig-Stapel dieses Projekts im sitzungslosen Fach ist.
    async fn stats_der(ordner: &Path, name: &str) -> u64 {
        antwort_json(antwort_lesen_mit_format(
            ordner,
            name,
            ProjektFormat::Bearbeitung,
            None,
            None,
        ))
        .await["rueckgaengig"]
            .as_u64()
            .unwrap_or(u64::MAX)
    }

    /// A löscht eine Note, B ändert eine andere Note desselben Musters, A nimmt zurück.
    /// Entweder bleibt Bs Änderung, oder A bekommt einen Konflikt — niemals ein stilles
    /// Überschreiben.
    #[tokio::test]
    async fn fremde_aenderung_im_selben_muster_bleibt_oder_ist_ein_konflikt() {
        let name = "ProbeFremd";
        let (o, r0) = folge_ordner("probe-fremd", name);

        // A (Sitzung 1) löscht die erste Note.
        let mut projekt = lies_kanonisch_in(&o, name).unwrap().unwrap().projekt;
        let (muster, index) = globales_muster(&projekt, 0);
        projekt.patterns[index].notes.remove(0);
        let quittung = kanonisch_sichern(&o, name, &projekt, &r0, Some(1)).await;
        assert_eq!(quittung["bearbeitung"], "gemerkt");
        let r1 = quittung["revision"].as_str().unwrap().to_string();

        // B (Sitzung 2) ändert eine andere Note desselben Musters.
        let mut projekt = lies_kanonisch_in(&o, name).unwrap().unwrap().projekt;
        let (_, index) = globales_muster(&projekt, 0);
        let note_b = projekt.patterns[index].notes[0].id.clone();
        projekt.patterns[index].notes[0].velocity = 77;
        let quittung = kanonisch_sichern(&o, name, &projekt, &r1, Some(2)).await;
        assert_eq!(quittung["bearbeitung"], "gemerkt");
        let r2 = quittung["revision"].as_str().unwrap().to_string();
        let vorher = inhaltshash(&o, name);

        // A nimmt zurück.
        let (status, antwort) = verlauf_fahren(&o, name, "rueckgaengig", &r2, Some(1)).await;
        let danach = lies_kanonisch_in(&o, name).unwrap().unwrap().projekt;
        let velocity_b = danach
            .patterns
            .iter()
            .find(|m| m.id == muster)
            .and_then(|m| m.notes.iter().find(|n| n.id == note_b))
            .map(|n| n.velocity);
        if status == StatusCode::OK {
            assert_eq!(
                velocity_b,
                Some(77),
                "A hat zurückgenommen, und Bs Änderung ist weg: {antwort}"
            );
        } else {
            assert_eq!(status, StatusCode::CONFLICT, "{antwort}");
            assert_eq!(antwort["code"], "objectChanged", "{antwort}");
            assert_eq!(
                inhaltshash(&o, name),
                vorher,
                "ein Konflikt schreibt nichts"
            );
        }
        bearbeitung::vergiss(name);
        let _ = std::fs::remove_dir_all(&o);
    }

    /// Kontrolle: Ändert B ein anderes Muster, ist As Rücknahme unabhängig von Bs
    /// Änderung — sie gelingt, und Bs Änderung bleibt stehen.
    #[tokio::test]
    async fn unabhaengige_aenderung_laesst_das_zuruecknehmen_durch() {
        let name = "ProbeUnabh";
        let (o, r0) = folge_ordner("unabh", name);

        let mut projekt = lies_kanonisch_in(&o, name).unwrap().unwrap().projekt;
        let (muster_a, index_a) = globales_muster(&projekt, 0);
        let noten_vorher = projekt.patterns[index_a].notes.len();
        projekt.patterns[index_a].notes.remove(0);
        let quittung = kanonisch_sichern(&o, name, &projekt, &r0, Some(1)).await;
        let r1 = quittung["revision"].as_str().unwrap().to_string();

        // B arbeitet im zweiten Muster.
        let mut projekt = lies_kanonisch_in(&o, name).unwrap().unwrap().projekt;
        let (muster_b, index_b) = globales_muster(&projekt, 1);
        let note_b = projekt.patterns[index_b].notes[0].id.clone();
        projekt.patterns[index_b].notes[0].velocity = 55;
        let quittung = kanonisch_sichern(&o, name, &projekt, &r1, Some(2)).await;
        let r2 = quittung["revision"].as_str().unwrap().to_string();

        let (status, antwort) = verlauf_fahren(&o, name, "rueckgaengig", &r2, Some(1)).await;
        assert_eq!(status, StatusCode::OK, "{antwort}");
        let danach = lies_kanonisch_in(&o, name).unwrap().unwrap().projekt;
        let a = danach.patterns.iter().find(|m| m.id == muster_a).unwrap();
        assert_eq!(a.notes.len(), noten_vorher, "As Note ist wieder da");
        let b = danach.patterns.iter().find(|m| m.id == muster_b).unwrap();
        assert_eq!(
            b.notes.iter().find(|n| n.id == note_b).map(|n| n.velocity),
            Some(55),
            "Bs Änderung bleibt"
        );
        bearbeitung::vergiss(name);
        let _ = std::fs::remove_dir_all(&o);
    }

    /// Der sichtbare Verlauf: `GET format=bearbeitung` nennt die Schritte chronologisch,
    /// die gültigen zuerst und danach die zurückgenommenen.
    #[tokio::test]
    async fn verlauf_ist_chronologisch_sichtbar() {
        let name = "ProbeSicht";
        let (o, r0) = folge_ordner("sicht", name);
        let mut revision = r0;
        for _ in 0..2 {
            let mut projekt = lies_kanonisch_in(&o, name).unwrap().unwrap().projekt;
            let (_, index) = globales_muster(&projekt, 0);
            projekt.patterns[index].notes.remove(0);
            let quittung = kanonisch_sichern(&o, name, &projekt, &revision, None).await;
            revision = quittung["revision"].as_str().unwrap().to_string();
        }
        let (status, _) = verlauf_fahren(&o, name, "rueckgaengig", &revision, None).await;
        assert_eq!(status, StatusCode::OK);

        let sicht = antwort_json(antwort_lesen_mit_format(
            &o,
            name,
            ProjektFormat::Bearbeitung,
            None,
            None,
        ))
        .await;
        let verlauf = sicht["verlauf"].as_array().expect("die Liste der Schritte");
        assert_eq!(verlauf.len(), 2, "zwei Schritte: {sicht}");
        assert_eq!(verlauf[0]["nr"], 1);
        assert_eq!(verlauf[1]["nr"], 2);
        assert_eq!(verlauf[0]["zustand"], "gilt");
        assert_eq!(verlauf[1]["zustand"], "zurueckgenommen");
        assert_eq!(verlauf[0]["art"], "noten");
        assert!(
            verlauf[0]["marke"].as_str().is_some_and(|m| !m.is_empty()),
            "jeder Schritt hat eine Marke: {sicht}"
        );
        bearbeitung::vergiss(name);
        let _ = std::fs::remove_dir_all(&o);

        // Kontrolle: Ohne Schritte ist die Liste leer und nicht abwesend.
        let (o, _) = folge_ordner("sicht-leer", "ProbeSichtLeer");
        let leer = antwort_json(antwort_lesen_mit_format(
            &o,
            "ProbeSichtLeer",
            ProjektFormat::Bearbeitung,
            None,
            None,
        ))
        .await;
        assert_eq!(leer["verlauf"], serde_json::json!([]), "{leer}");
        let _ = std::fs::remove_dir_all(&o);
    }

    /// Zwei Sekunden Sinus als Stereo-WAV: eine Quelle, die der Tonhöhenrender
    /// wirklich lesen kann. Der Schreiber ist beim Zurückkehren geschlossen.
    fn tonhoehe_quelle(ordner: &Path) -> PathBuf {
        let pfad = ordner.join("quelle-tonhoehe.wav");
        let mut schreiber =
            crate::aufnahme::WavSchreiber::neu(&pfad, 44_100, 2).expect("Quelle anlegen");
        let pcm: Vec<f32> = (0..44_100 * 2)
            .flat_map(|i| {
                let x = (i as f32 / 44_100.0 * 440.0 * std::f32::consts::TAU).sin() * 0.5;
                [x, x]
            })
            .collect();
        schreiber.schreibe(&pcm).expect("Samples");
        schreiber.sichere().expect("sichern");
        pfad
    }

    /// Ein kanonisches Projekt mit einem Audioclip auf `quelle`, um zwei
    /// Halbtöne verstimmt: die Tat `tonhoehe` ist getan, `tonhoeheRendern`
    /// steht aus. Gibt die kanonische Clipkennung und die Revision zurück.
    fn tonhoehe_projekt(ordner: &Path, name: &str, quelle: &Path) -> (String, String) {
        let schnitt = serde_json::json!({
            "v": 2, "tempo": 120.0, "masterDb": 0.0,
            "spuren": [{ "name": "A" }],
            "clips": [
                { "id": "eins", "pfad": quelle.to_string_lossy(), "name": "Eins", "spur": 0,
                  "startTakt": 1.0, "laengeTakte": 1.0, "quelleStartS": 0.0, "db": 0.0 }
            ]
        });
        let sequenzer: serde_json::Value = serde_json::from_str::<serde_json::Value>(SEQ_ALT)
            .expect("SEQ_ALT")["sequenzer"]
            .clone();
        let alt = serde_json::json!({ "schnitt": schnitt, "sequenzer": sequenzer });
        schreibe_gepruef_in(ordner, name, &alt.to_string(), Some(REVISION_NEU)).expect("anlegen");
        let stand = lies_kanonisch_in(ordner, name).unwrap().unwrap();
        let mut projekt = stand.projekt;
        let clip = projekt.clips[0].id.0.clone();
        projekt.clips[0].pitch_semitones = 2.0;
        let revision =
            schreibe_kanonisch_geprueft_in(ordner, name, &projekt, Some(&stand.revision))
                .expect("kanonisch machen");
        (clip, revision)
    }

    /// Wohin der Dienst die gerenderte Fassung dieser Quelle legt — und weg
    /// damit: Der Ordner hängt an `HADES_DATEN`, und ein Test darf dort
    /// nichts liegen lassen.
    fn tonhoehe_ziel_leeren(quelle: &Path) -> PathBuf {
        let ziel = crate::ressourcen::tonhoehe::zielpfad(
            &quelle.canonicalize().expect("kanonisch"),
            2.0,
            crate::projekt::PitchMode::Speed,
        );
        let _ = std::fs::remove_file(&ziel);
        ziel
    }

    /// Ein anderes Programm schreibt in die Quelle: Die Tonhöhe wird nicht
    /// gerendert.
    ///
    /// Der Render liest die Quelle über ihren Pfad, und ein Lesen ist auch unter einem
    /// offenen Schreiber erlaubt. Der Schreiber öffnet hier genau so, wie ein
    /// Tag-Editor es tut: mit Schreibzugriff, und er gestattet daneben nur das Lesen.
    #[cfg(windows)]
    #[tokio::test]
    async fn die_tonhoehe_wird_nicht_in_eine_gerade_geschriebene_quelle_gerendert() {
        use std::os::windows::fs::OpenOptionsExt;
        let name = "TonBelegt";
        let o = tempordner("tonhoehe-belegt");
        let quelle = tonhoehe_quelle(&o);
        let (clip, revision) = tonhoehe_projekt(&o, name, &quelle);
        let ziel = tonhoehe_ziel_leeren(&quelle);
        let s = AppState::mit_audio("127.0.0.1:7797", None, None, false).unwrap();
        s.erlaube_wurzel(o.to_path_buf());
        let wunsch = serde_json::json!({ "tat": "tonhoeheRendern", "clip": clip });

        // FILE_SHARE_READ (1): lesen darf jeder daneben, schreiben nur dieses Programm.
        let schreiber = std::fs::OpenOptions::new()
            .write(true)
            .share_mode(1)
            .open(&quelle)
            .expect("der fremde Schreibgriff");
        let antwort = antwort_tonhoehe_sichern(
            &s,
            o.to_path_buf(),
            name.to_string(),
            wunsch.clone(),
            Some(revision.clone()),
            None,
        )
        .await;
        let status = antwort.status();
        let text = antworttext(antwort).await;
        assert_eq!(
            status,
            StatusCode::LOCKED,
            "ein offener Schreiber lehnt den Render ab: {text}"
        );
        assert_eq!(
            text,
            crate::ressourcen::dateifassung::Fassungsfehler::Belegt.to_string(),
            "und der Satz ist der für den Menschen"
        );
        assert!(!ziel.exists(), "es wurde nichts gerendert");
        assert_eq!(
            lies_kanonisch_in(&o, name).unwrap().unwrap().revision,
            revision,
            "und das Projekt steht, wie es stand"
        );

        // Kontrolle: Der Schreiber ist fertig, dieselbe Anfrage geht durch.
        drop(schreiber);
        let antwort = antwort_tonhoehe_sichern(
            &s,
            o.to_path_buf(),
            name.to_string(),
            wunsch,
            Some(revision),
            None,
        )
        .await;
        let status = antwort.status();
        let text = antworttext(antwort).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "ohne Schreiber wird gerendert: {text}"
        );
        assert!(ziel.exists(), "und die abgeleitete Datei liegt da");

        let _ = std::fs::remove_file(&ziel);
        bearbeitung::vergiss(name);
        let _ = std::fs::remove_dir_all(&o);
    }

    /// Ohne fremden Griff ist das Ergebnis bitgleich zu dem, was dieselbe
    /// Rechnung ohne den Dienst liefert — die Lease ändert kein Byte des Renders
    /// und rührt das Original nicht an.
    #[tokio::test]
    async fn die_lease_aendert_kein_byte_am_gerenderten_ergebnis() {
        let name = "TonBitgleich";
        let o = tempordner("tonhoehe-bitgleich");
        let quelle = tonhoehe_quelle(&o);
        let original = std::fs::read(&quelle).expect("Quelle lesbar");
        let (clip, revision) = tonhoehe_projekt(&o, name, &quelle);
        let ziel = tonhoehe_ziel_leeren(&quelle);
        let s = AppState::mit_audio("127.0.0.1:7798", None, None, false).unwrap();
        s.erlaube_wurzel(o.to_path_buf());

        let antwort = antwort_tonhoehe_sichern(
            &s,
            o.to_path_buf(),
            name.to_string(),
            serde_json::json!({ "tat": "tonhoeheRendern", "clip": clip }),
            Some(revision),
            None,
        )
        .await;
        let status = antwort.status();
        let text = antworttext(antwort).await;
        assert_eq!(status, StatusCode::OK, "{text}");
        let ueber_den_dienst = std::fs::read(&ziel).expect("die abgeleitete Datei");

        let direkt = o.join("direkt.wav");
        crate::ressourcen::tonhoehe::tonhoehe_schreiben(
            &quelle.canonicalize().expect("kanonisch"),
            &direkt,
            2.0,
            crate::projekt::PitchMode::Speed,
            &mut || false,
        )
        .expect("dieselbe Rechnung ohne den Dienst");
        assert_eq!(
            ueber_den_dienst,
            std::fs::read(&direkt).expect("direkte Datei"),
            "der Dienst unter der Lease rendert Byte für Byte dasselbe"
        );
        assert_eq!(
            std::fs::read(&quelle).expect("Quelle lesbar"),
            original,
            "das Original ist unberührt"
        );
        // Die Marke dieses Schritts ist der Satz der Tat, mit Umlauten und Komma.
        let quittung: serde_json::Value = serde_json::from_str(&text).expect("Quittung");
        assert_eq!(quittung["bearbeitung"], "gemerkt", "{quittung}");
        assert_eq!(
            quittung["marke"], "Tonhöhe von „Eins“ gerendert: +2,00 Halbtöne",
            "{quittung}"
        );

        let _ = std::fs::remove_file(&ziel);
        bearbeitung::vergiss(name);
        let _ = std::fs::remove_dir_all(&o);
    }

    #[tokio::test]
    async fn pitch_regeneration_bewahrt_bereiche_und_undo_ohne_doppelte_transposition() {
        use crate::projekt::ClipContent;
        let name = "ProbePitchHerkunft";
        let o = tempordner("pitch-herkunft");
        let quelle = tonhoehe_quelle(&o);
        let (id, revision) = tonhoehe_projekt(&o, name, &quelle);
        let mut basis = lies_kanonisch_in(&o, name).unwrap().unwrap().projekt;
        basis.clips[0].duration = crate::projekt::MusicalTime::ticks(960);
        if let ClipContent::Audio {
            source_duration, ..
        } = &mut basis.clips[0].content
        {
            source_duration.0 = 0.5;
        }
        let revision = schreibe_kanonisch_geprueft_in(&o, name, &basis, Some(&revision)).unwrap();
        let state = AppState::mit_audio("127.0.0.1:7799", None, None, false).unwrap();
        state.erlaube_wurzel(o.to_path_buf());
        let antwort = antwort_tonhoehe_sichern(
            &state,
            o.to_path_buf(),
            name.into(),
            serde_json::json!({"tat":"tonhoeheRendern","clip":id}),
            Some(revision),
            Some(19),
        )
        .await;
        assert_eq!(
            antwort.status(),
            StatusCode::OK,
            "{}",
            antworttext(antwort).await
        );
        let a = lies_kanonisch_in(&o, name).unwrap().unwrap();
        let clip_a = a
            .projekt
            .clips
            .iter()
            .find(|c| c.id.0 == id)
            .unwrap()
            .clone();
        let ClipContent::Audio {
            source_id: id_a, ..
        } = &clip_a.content
        else {
            panic!("Audioclip");
        };
        let path_a = PathBuf::from(
            &a.projekt
                .sources
                .iter()
                .find(|q| &q.id == id_a)
                .unwrap()
                .location,
        );
        let bytes_a = std::fs::read(&path_a).unwrap();
        let a_source = a
            .projekt
            .sources
            .iter()
            .find(|q| &q.id == id_a)
            .unwrap()
            .clone();
        let status = herkunft::lesen(&state, &o, name, &mut || false);
        assert_eq!(
            status.headers()[REVISION_KOPF].to_str().unwrap(),
            a.revision
        );
        assert_eq!(
            antwort_json(status).await["quellen"][0]["status"],
            "gueltig"
        );

        let mut writer = crate::aufnahme::WavSchreiber::neu(&quelle, 44_100, 2).unwrap();
        writer.schreibe(&vec![0.125; 44_100 * 2 * 2]).unwrap();
        writer.sichere().unwrap();
        drop(writer);
        assert_eq!(
            antwort_json(herkunft::lesen(&state, &o, name, &mut || false)).await["quellen"][0]["status"],
            "veraltet"
        );
        let antwort = antwort_tonhoehe_sichern(
            &state,
            o.to_path_buf(),
            name.into(),
            serde_json::json!({"tat":"tonhoeheRegenerieren","clip":id}),
            Some(a.revision.clone()),
            Some(19),
        )
        .await;
        assert_eq!(
            antwort.status(),
            StatusCode::OK,
            "{}",
            antworttext(antwort).await
        );
        let b = lies_kanonisch_in(&o, name).unwrap().unwrap();
        let clip_b = b.projekt.clips.iter().find(|c| c.id.0 == id).unwrap();
        assert_eq!(clip_b.duration, clip_a.duration);
        let (
            ClipContent::Audio {
                source_start: sa,
                source_duration: da,
                warp: wa,
                ..
            },
            ClipContent::Audio {
                source_id: id_b,
                source_start: sb,
                source_duration: db,
                warp: wb,
            },
        ) = (&clip_a.content, &clip_b.content)
        else {
            panic!("Audioclips");
        };
        assert_eq!((sa, da, wa), (sb, db, wb));
        assert_ne!(id_a, id_b);
        assert_eq!(clip_b.processing.len(), clip_a.processing.len());
        assert_eq!(
            clip_b.processing.last().unwrap().result_source_id.as_ref(),
            Some(id_b)
        );
        assert_eq!(
            b.projekt.sources.iter().find(|q| &q.id == id_a).unwrap(),
            &a_source
        );
        assert_eq!(std::fs::read(&path_a).unwrap(), bytes_a);
        let path_b = PathBuf::from(
            &b.projekt
                .sources
                .iter()
                .find(|q| &q.id == id_b)
                .unwrap()
                .location,
        );
        let direct = o.join("nur-einmal.wav");
        crate::ressourcen::tonhoehe::tonhoehe_schreiben(
            &quelle,
            &direct,
            2.0,
            crate::projekt::PitchMode::Speed,
            &mut || false,
        )
        .unwrap();
        assert_eq!(
            std::fs::read(&path_b).unwrap(),
            std::fs::read(&direct).unwrap()
        );
        assert_eq!(
            antwort_json(herkunft::lesen(&state, &o, name, &mut || false)).await["quellen"][0]["status"],
            "gueltig"
        );
        let konflikt = antwort_tonhoehe_sichern(
            &state,
            o.to_path_buf(),
            name.into(),
            serde_json::json!({"tat":"tonhoeheRegenerieren","clip":id}),
            Some(a.revision.clone()),
            Some(19),
        )
        .await;
        assert_eq!(konflikt.status(), StatusCode::CONFLICT);
        assert_eq!(
            lies_kanonisch_in(&o, name).unwrap().unwrap().revision,
            b.revision
        );

        let mut writer = crate::aufnahme::WavSchreiber::neu(&quelle, 44_100, 2).unwrap();
        writer.schreibe(&vec![0.25; 441 * 2]).unwrap();
        writer.sichere().unwrap();
        drop(writer);
        let held = Quellenhaltung::nehmen(&quelle, &mut || false).unwrap();
        let path_c =
            crate::ressourcen::tonhoehe::zielpfad(&held, 2.0, crate::projekt::PitchMode::Speed);
        drop(held);
        let zu_kurz = antwort_tonhoehe_sichern(
            &state,
            o.to_path_buf(),
            name.into(),
            serde_json::json!({"tat":"tonhoeheRegenerieren","clip":id}),
            Some(b.revision.clone()),
            Some(19),
        )
        .await;
        assert_eq!(zu_kurz.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            lies_kanonisch_in(&o, name).unwrap().unwrap().revision,
            b.revision
        );
        let undo = antwort_sichern_mit_format(
            &o,
            name,
            r#"{"tat":"rueckgaengig"}"#,
            Some(&b.revision),
            ProjektFormat::Bearbeitung,
            Some(19),
        );
        assert_eq!(undo.status(), StatusCode::OK, "{}", antworttext(undo).await);
        let zurueck = lies_kanonisch_in(&o, name).unwrap().unwrap();
        assert_eq!(
            zurueck.projekt.clips.iter().find(|c| c.id.0 == id).unwrap(),
            &clip_a
        );
        assert_eq!(std::fs::read(&path_a).unwrap(), bytes_a);
        for path in [path_a, path_b, path_c] {
            let _ = std::fs::remove_file(path);
        }
        bearbeitung::vergiss(name);
        let _ = std::fs::remove_dir_all(&o);
    }

    #[tokio::test]
    async fn freeze_speichert_die_renderfassung_und_misst_beim_commit_nicht_neu() {
        use crate::ressourcen::renderherkunft::{
            PARAMETER, Renderherkunft, Renderkontext, Renderquelle,
        };
        let name = "ProbeFreezeHerkunft";
        let o = tempordner("freeze-herkunft");
        let quelle = tonhoehe_quelle(&o);
        let (_, revision) = tonhoehe_projekt(&o, name, &quelle);
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        let spur = stand.projekt.clips[0].track_id.clone();
        let source = stand.projekt.sources[0].id.clone();
        let stem = o.join("stem.wav");
        let mut writer = crate::aufnahme::WavSchreiber::neu(&stem, 44100, 2).unwrap();
        writer.schreibe(&vec![0.1; 44100 * 2 * 4]).unwrap();
        writer.sichere().unwrap();
        drop(writer);
        let held = Quellenhaltung::nehmen(&quelle, &mut || false).unwrap();
        let mut h = Renderherkunft::default();
        h.aufnehmen(Renderquelle::aus(Some(source.0.clone()), held.fassung()))
            .unwrap();
        drop(held);
        h.kontext = Some(Renderkontext {
            projekt: name.into(),
            revision: revision.clone(),
            edit_revision: stand.projekt.edit_revision,
            spur_id: Some(spur.0.clone()),
            datei: Some(stem.clone()),
        });
        for feld in ["revision", "spur", "datei"] {
            let mut fremd = h.clone();
            let k = fremd.kontext.as_mut().unwrap();
            match feld {
                "revision" => k.revision = "fremd".into(),
                "spur" => k.spur_id = Some("fremd".into()),
                _ => k.datei = Some(o.join("fremd.wav")),
            };
            let antwort=antwort_freeze_sichern(&o,name,&serde_json::json!({"spur":spur.0,"aktion":"einfrieren","datei":stem,"dauerS":4.0,"renderHerkunft":fremd}).to_string(),Some(&revision),Some(20));
            assert_eq!(antwort.status(), StatusCode::UNPROCESSABLE_ENTITY);
            assert_eq!(
                lies_kanonisch_in(&o, name).unwrap().unwrap().revision,
                revision
            );
        }
        let mut writer = crate::aufnahme::WavSchreiber::neu(&quelle, 44100, 2).unwrap();
        writer.schreibe(&vec![0.25; 44100 * 2 * 2]).unwrap();
        writer.sichere().unwrap();
        drop(writer);
        let antwort=antwort_freeze_sichern(&o,name,&serde_json::json!({"spur":spur.0,"aktion":"einfrieren","datei":stem,"dauerS":4.0,"renderHerkunft":h}).to_string(),Some(&revision),Some(20));
        assert_eq!(
            antwort.status(),
            StatusCode::OK,
            "{}",
            antworttext(antwort).await
        );
        let frozen = lies_kanonisch_in(&o, name).unwrap().unwrap();
        let q = frozen
            .projekt
            .sources
            .iter()
            .find(|q| q.location == stem.to_string_lossy())
            .unwrap();
        let parameters = match &q.origin {
            crate::projekt::SourceOrigin::Derived { parameters, .. }
            | crate::projekt::SourceOrigin::Generated { parameters, .. } => parameters,
            _ => panic!("Freezeursprung"),
        };
        assert_eq!(parameters[PARAMETER], serde_json::json!(h));
        let state = AppState::mit_audio("127.0.0.1:7801", None, None, false).unwrap();
        state.erlaube_wurzel(o.to_path_buf());
        let antwort = herkunft::lesen(&state, &o, name, &mut || false);
        assert_eq!(
            antwort.headers()[REVISION_KOPF].to_str().unwrap(),
            frozen.revision
        );
        let body = antwort_json(antwort).await;
        assert_eq!(body["revision"], frozen.revision);
        assert_eq!(body["quellen"][0]["status"], "veraltet");
        assert_eq!(body["quellen"][0]["sourceId"], q.id.0);
        assert_eq!(
            lies_kanonisch_in(&o, name).unwrap().unwrap().revision,
            frozen.revision
        );
        bearbeitung::vergiss(name);
        let _ = std::fs::remove_dir_all(o);
    }

    /// Eine Tat der Engine als Sitzung 21 schicken — die Quittung kommt zurück.
    async fn tat_fahren(
        ordner: &Path,
        name: &str,
        wunsch: serde_json::Value,
        erwartet: &str,
    ) -> serde_json::Value {
        let antwort = antwort_sichern_mit_format(
            ordner,
            name,
            &wunsch.to_string(),
            Some(erwartet),
            ProjektFormat::Bearbeitung,
            Some(21),
        );
        let status = antwort.status();
        let rumpf = antwort_json(antwort).await;
        assert_eq!(status, StatusCode::OK, "{wunsch}: {rumpf}");
        rumpf
    }

    /// Die Marke einer Tat ist ihr Satz.
    #[tokio::test]
    async fn die_marke_einer_tat_ist_ihr_satz() {
        let name = "ProbeTatMarke";
        let (o, revision) = folge_ordner("tatmarke", name);
        let ids: Vec<String> = lies_kanonisch_in(&o, name)
            .unwrap()
            .unwrap()
            .projekt
            .clips
            .iter()
            .map(|c| c.id.0.clone())
            .collect();
        assert_eq!(ids.len(), 2, "zwei Audioclips");
        let eins = ids[0].clone();

        // Gruppieren legt ein Arrangement, Spuren und einen Gruppenclip an: Aus dem
        // Unterschied allein wäre das eine Aufzählung.
        let q = tat_fahren(
            &o,
            name,
            serde_json::json!({ "tat": "gruppieren", "clips": ids, "name": "Strophe" }),
            &revision,
        )
        .await;
        assert_eq!(q["schritt"], "2 Clips gruppiert", "{q}");
        assert_eq!(
            q["marke"], "2 Clips gruppiert",
            "die Marke ist der Satz der Tat, keine Aufzählung der Teile: {q}"
        );
        assert_eq!(q["bearbeitung"], "gemerkt");
        let revision = q["revision"].as_str().unwrap().to_string();

        // Der Pegel: die Marke nennt den Clip bei seinem Namen und beide Werte.
        let q = tat_fahren(
            &o,
            name,
            serde_json::json!({ "tat": "pegel", "clip": eins, "gainDb": -6.0 }),
            &revision,
        )
        .await;
        assert_eq!(q["marke"], "Pegel von „Eins“: −3,00 dB → −6,00 dB", "{q}");
        let revision = q["revision"].as_str().unwrap().to_string();

        // Die Tonhöhe (gesetzt, nicht gerendert): der Dauerfaktor steht dabei.
        let q = tat_fahren(
            &o,
            name,
            serde_json::json!({ "tat": "tonhoehe", "clip": eins, "halbtoene": 2.0 }),
            &revision,
        )
        .await;
        assert_eq!(
            q["marke"], "Tonhöhe von „Eins“: +2,00 Halbtöne, Geschwindigkeit (Dauer ×0,891)",
            "{q}"
        );

        // Der Verlauf nennt jede Tat unter ihrem Satz, in der Reihenfolge.
        let sicht = antwort_json(antwort_lesen_mit_format(
            &o,
            name,
            ProjektFormat::Bearbeitung,
            Some(21),
            None,
        ))
        .await;
        let marken: Vec<&str> = sicht["verlauf"]
            .as_array()
            .expect("die Liste der Schritte")
            .iter()
            .filter_map(|schritt| schritt["marke"].as_str())
            .collect();
        assert_eq!(
            marken,
            vec![
                "2 Clips gruppiert",
                "Pegel von „Eins“: −3,00 dB → −6,00 dB",
                "Tonhöhe von „Eins“: +2,00 Halbtöne, Geschwindigkeit (Dauer ×0,891)",
            ]
        );
        bearbeitung::vergiss(name);
        let _ = std::fs::remove_dir_all(&o);

        // Kontrolle: Ein Schritt ohne Tat — eine gelöschte Note — behält die Marke aus
        // der Operation. Ohne sie bewiese der Test auch einen Dienst, der jede Marke
        // durch einen festen Satz ersetzte.
        let name = "ProbeOhneTat";
        let (o, revision) = folge_ordner("ohnetat", name);
        let mut projekt = lies_kanonisch_in(&o, name).unwrap().unwrap().projekt;
        let (_, index) = globales_muster(&projekt, 0);
        projekt.patterns[index].notes.remove(0);
        let quittung = kanonisch_sichern(&o, name, &projekt, &revision, Some(21)).await;
        assert_eq!(quittung["marke"], "Note gelöscht", "{quittung}");
        bearbeitung::vergiss(name);
        let _ = std::fs::remove_dir_all(&o);

        // Einfrieren und Auftauen: die Marke nennt die Spur bei ihrem Namen.
        let name = "ProbeTatFreeze";
        let (o, revision) = folge_ordner("tatfreeze", name);
        let spur = lies_kanonisch_in(&o, name).unwrap().unwrap().projekt.clips[0]
            .track_id
            .0
            .clone();
        let einfrieren = serde_json::json!({
            "spur": spur, "aktion": "einfrieren", "datei": "C:/x/frozen.wav", "dauerS": 4.0
        });
        let antwort = antwort_sichern_mit_format(
            &o,
            name,
            &einfrieren.to_string(),
            Some(&revision),
            ProjektFormat::Freeze,
            Some(21),
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        let q = antwort_json(antwort).await;
        assert_eq!(q["bearbeitung"], "gemerkt", "{q}");
        let marke_nach = |ordner: &Path| {
            antwort_lesen_mit_format(ordner, name, ProjektFormat::Bearbeitung, Some(21), None)
        };
        assert_eq!(
            antwort_json(marke_nach(&o)).await["marke"],
            "Spur „A“ eingefroren"
        );
        let revision = q["revision"].as_str().unwrap().to_string();
        let antwort = antwort_sichern_mit_format(
            &o,
            name,
            &serde_json::json!({ "spur": spur, "aktion": "auftauen" }).to_string(),
            Some(&revision),
            ProjektFormat::Freeze,
            Some(21),
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        assert_eq!(
            antwort_json(marke_nach(&o)).await["marke"],
            "Spur „A“ aufgetaut"
        );
        bearbeitung::vergiss(name);
        let _ = std::fs::remove_dir_all(&o);
    }

    /// Die Quittung eines Schreibens nennt `unbekannt` mit Grund erst hinterher; der
    /// Trockenlauf sagt es vorher.
    #[tokio::test]
    async fn der_trockenlauf_sagt_vorher_und_schreibt_nichts() {
        let name = "ProbeTrocken";
        let (o, revision) = folge_ordner("probe-trocken", name);
        // Ein gemerkter Schritt liegt bereit: Das ist, was ein ungeeigneter Schritt kosten würde.
        let mut projekt = lies_kanonisch_in(&o, name).unwrap().unwrap().projekt;
        let (_, index) = globales_muster(&projekt, 0);
        projekt.patterns[index].notes.remove(0);
        let quittung = kanonisch_sichern(&o, name, &projekt, &revision, Some(31)).await;
        assert_eq!(quittung["bearbeitung"], "gemerkt");
        let revision = quittung["revision"].as_str().unwrap().to_string();
        assert_eq!(bearbeitung::stats(name, Some(31)).undo_groups, 1);

        let trocken = |dokument: &Project, erwartet: Option<&str>| {
            antwort_sichern_ausfuehrlich(
                &o,
                name,
                &serde_json::to_string(dokument).expect("darstellbar"),
                erwartet,
                ProjektFormat::Kanonisch,
                Some(31),
                true,
            )
        };

        // 1. Ein Schritt, den der Dienst kennt: gemerkt, mit seiner Marke, nichts verloren.
        let mut weniger = projekt.clone();
        weniger.patterns[index].notes.remove(0);
        let antwort = trocken(&weniger, Some(&revision));
        assert_eq!(antwort.status(), StatusCode::OK);
        let a = antwort_json(antwort).await;
        assert_eq!(a["trocken"], true, "{a}");
        assert_eq!(a["bearbeitung"], "gemerkt", "{a}");
        assert_eq!(a["marke"], "Note gelöscht", "{a}");
        assert_eq!(a["verloren"], 0, "{a}");

        // 2. Ein Schritt, den er nicht kennt (der Name des Projekts).
        let mut fremd = projekt.clone();
        fremd.name = "Anders".into();
        let antwort = trocken(&fremd, Some(&revision));
        assert_eq!(antwort.status(), StatusCode::OK);
        let a = antwort_json(antwort).await;
        assert_eq!(a["bearbeitung"], "unbekannt", "{a}");
        assert_eq!(a["verloren"], 1, "{a}");
        let grund = a["bearbeitungGrund"]
            .as_str()
            .expect("ein Grund")
            .to_string();
        assert!(grund.contains("name"), "der Grund nennt das Feld: {grund}");

        // 3. Derselbe Stand: nichts zu merken.
        let a = antwort_json(trocken(&projekt, Some(&revision))).await;
        assert_eq!(a["bearbeitung"], "nichts", "{a}");

        // Der Trockenlauf hat nichts angefasst: dieselbe Revision, derselbe Verlauf.
        assert_eq!(
            lies_kanonisch_in(&o, name).unwrap().unwrap().revision,
            revision,
            "nichts geschrieben"
        );
        assert_eq!(
            bearbeitung::stats(name, Some(31)).undo_groups,
            1,
            "und nichts verworfen"
        );

        // Er verlangt keinen Stand, auf den er schreiben könnte (er schreibt ja nicht) ...
        assert_eq!(trocken(&weniger, None).status(), StatusCode::OK);
        // ... und er gilt nur für die Dokumentformate.
        let antwort = antwort_sichern_ausfuehrlich(
            &o,
            name,
            r#"{"tat":"rueckgaengig"}"#,
            Some(&revision),
            ProjektFormat::Bearbeitung,
            Some(31),
            true,
        );
        assert_eq!(antwort.status(), StatusCode::BAD_REQUEST);

        // Kontrolle: Derselbe Schritt wirklich geschrieben sagt dasselbe — und jetzt ist der
        // Verlauf leer. Ohne sie bewiese die Ansage nur, dass der Trockenlauf etwas antwortet.
        let quittung = kanonisch_sichern(&o, name, &fremd, &revision, Some(31)).await;
        assert_eq!(quittung["bearbeitung"], "unbekannt", "{quittung}");
        assert_eq!(quittung["bearbeitungGrund"], grund.as_str(), "{quittung}");
        assert_eq!(quittung["rueckgaengig"], 0, "{quittung}");
        bearbeitung::vergiss(name);
        let _ = std::fs::remove_dir_all(&o);
    }
    #[tokio::test]
    async fn ebenenlesen_bewahrt_dateirevision_und_schreiben_ist_abgewiesen() {
        let o = tempordner("probe-ebene");
        let name = "Ebene";
        let p = crate::projekt::navigation::tests::testprojekt();
        let revision = schreibe_kanonisch_geprueft_in(&o, name, &p, None).unwrap();
        let vorher = lies_in(&o, name).unwrap();
        let pfad = r#"[{"clip":"aussen","wiederholung":1},{"clip":"gruppe"}]"#;
        let antwort = antwort_ebene_lesen(&o, name, Some(pfad));
        assert_eq!(antwort.status(), StatusCode::OK);
        assert_eq!(
            antwort
                .headers()
                .get(REVISION_KOPF)
                .unwrap()
                .to_str()
                .unwrap(),
            revision
        );
        let sicht = antwort_json(antwort).await;
        assert_eq!(sicht["globalVersatz"]["tick"], 6700);
        assert_eq!(sicht["brotkrumen"].as_array().unwrap().len(), 3);
        let schreiben = antwort_sichern_ausfuehrlich(
            &o,
            name,
            "{}",
            Some(&revision),
            ProjektFormat::Ebene,
            None,
            false,
        );
        assert_eq!(schreiben.status(), StatusCode::BAD_REQUEST);
        assert_eq!(lies_in(&o, name).unwrap(), vorher);
        assert_eq!(lies_mit_revision_in(&o, name).unwrap().1, revision);
        assert_eq!(
            antwort_ebene_lesen(&o, name, Some("kein JSON")).status(),
            StatusCode::BAD_REQUEST
        );
    }

    #[tokio::test]
    async fn entkoppeln_quittiert_gueltigen_pfad_und_haelt_datei_cas_ein() {
        let o = tempordner("probe-entkoppeln");
        let name = "Entkoppeln";
        let p = crate::projekt::navigation::tests::testprojekt();
        let revision = schreibe_kanonisch_geprueft_in(&o, name, &p, None).unwrap();
        let wert = serde_json::json!({"tat":"entkoppeln", "pfad":[{"clip":"aussen","wiederholung":1},{"clip":"gruppe","wiederholung":0}]});
        let antwort = antwort_struktur_sichern(&o, name, &wert, &revision, Some(71));
        assert_eq!(antwort.status(), StatusCode::OK);
        let quittung = antwort_json(antwort).await;
        assert_eq!(quittung["geltung"], "abschnittMitWiederholungen");
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        let pfad = serde_json::from_value::<Vec<crate::projekt::navigation::Instanzschritt>>(
            quittung["pfad"].clone(),
        )
        .unwrap();
        crate::projekt::navigation::ebene(&stand.projekt, &pfad).unwrap();
        assert_eq!(bearbeitung::stats(name, Some(71)).undo_groups, 1);
        let vorher = lies_in(&o, name).unwrap();
        assert_eq!(
            antwort_struktur_sichern(&o, name, &wert, &revision, Some(71)).status(),
            StatusCode::CONFLICT
        );
        assert_eq!(lies_in(&o, name).unwrap(), vorher);
        bearbeitung::vergiss(name);
    }

    /// Die Tat gelingt, die Quittung sagt es — und im Verlauf steht kein Schritt, den
    /// Rückgängig zurücknehmen müsste, ohne dass sich etwas änderte.
    #[tokio::test]
    async fn entkoppeln_ohne_mitbenutzer_ist_kein_rueckgaengig_schritt() {
        let pfad = serde_json::json!([{"clip":"aussen","wiederholung":1},{"clip":"gruppe","wiederholung":0}]);
        let wert = serde_json::json!({"tat":"entkoppeln", "pfad": pfad});

        let o = tempordner("entkoppeln-allein");
        let name = "Entkoppeln allein";
        bearbeitung::vergiss(name);
        let mut p = crate::projekt::navigation::tests::testprojekt();
        p.clips.retain(|c| c.id.0 != "geschwister");
        p.validate().expect("ohne Geschwister gueltig");
        let revision = schreibe_kanonisch_geprueft_in(&o, name, &p, None).unwrap();
        let zaehler_vorher = lies_kanonisch_in(&o, name)
            .unwrap()
            .unwrap()
            .projekt
            .edit_revision;
        let antwort = antwort_struktur_sichern(&o, name, &wert, &revision, Some(74));
        assert_eq!(antwort.status(), StatusCode::OK);
        let quittung = antwort_json(antwort).await;
        assert_eq!(quittung["bearbeitung"], "nichts", "{quittung}");
        assert!(
            quittung["schritt"]
                .as_str()
                .is_some_and(|satz| satz.contains("schon eigenst")),
            "{quittung}"
        );
        assert_eq!(quittung["pfad"], pfad, "keine Kennung ändert sich");
        assert_eq!(
            bearbeitung::stats(name, Some(74)).undo_groups,
            0,
            "kein leerer Schritt im Verlauf"
        );
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        assert_eq!(stand.projekt.arrangements, p.arrangements);
        assert_eq!(stand.projekt.clips, p.clips);
        assert_eq!(
            Some(stand.revision.as_str()),
            quittung["revision"].as_str(),
            "die Quittung nennt den Stand der Datei"
        );
        assert_ne!(
            stand.revision, revision,
            "geschrieben wurde trotzdem: der Bearbeitungszähler des Dokuments ist gestiegen"
        );
        assert_eq!(stand.projekt.edit_revision, zaehler_vorher + 1);
        bearbeitung::vergiss(name);

        // Kontrolle: Teilt ein zweiter Clip die innere Quelle („geschwister“), ist dieselbe Tat
        // auf demselben Pfad ein Schritt — der Zähler oben kann also anschlagen.
        let o = tempordner("entkoppeln-geteilt");
        let name = "Entkoppeln geteilt";
        bearbeitung::vergiss(name);
        let p = crate::projekt::navigation::tests::testprojekt();
        let revision = schreibe_kanonisch_geprueft_in(&o, name, &p, None).unwrap();
        let quittung = antwort_json(antwort_struktur_sichern(
            &o,
            name,
            &wert,
            &revision,
            Some(74),
        ))
        .await;
        assert_eq!(quittung["bearbeitung"], "gemerkt", "{quittung}");
        assert_eq!(bearbeitung::stats(name, Some(74)).undo_groups, 1);
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        assert_eq!(
            stand.projekt.arrangements.len(),
            p.arrangements.len() + 1,
            "eine eigene Quelle für gruppe, sonst nichts"
        );
        assert_eq!(
            crate::projekt::navigation::erreichbare_arrangements(&stand.projekt).len(),
            stand.projekt.arrangements.len(),
            "kein Abschnitt bleibt ohne Weg von der Wurzel"
        );
        bearbeitung::vergiss(name);
    }

    #[tokio::test]
    async fn notenquelle_braucht_geltung_und_bleibt_cas_undo_faehig() {
        let o = tempordner("probe-noten");
        let name = "Noten";
        let mut p = crate::projekt::navigation::tests::testprojekt();
        let revision = schreibe_kanonisch_geprueft_in(&o, name, &p, None).unwrap();
        let ziel = serde_json::json!({ "muster":"muster", "instanz": { "pfad":[{"clip":"aussen"},{"clip":"gruppe"}], "clip":"patternclip" } });
        p.patterns[0].notes[0].velocity = 33;
        let mut wert =
            serde_json::json!({ "tat":"notenSetzen", "ziel":ziel, "noten":p.patterns[0].notes });
        assert_eq!(
            antwort_noten_sichern(&o, name, &wert, &revision, Some(72)).status(),
            StatusCode::BAD_REQUEST
        );
        wert["geltung"] = serde_json::json!("quelle");
        let antwort = antwort_noten_sichern(&o, name, &wert, &revision, Some(72));
        assert_eq!(antwort.status(), StatusCode::OK);
        let edit_note = quittierte_editrevision(&o, name, &antwort);
        assert_eq!(edit_note, p.edit_revision + 1);
        assert_eq!(bearbeitung::stats(name, Some(72)).undo_groups, 1);
        assert_eq!(
            lies_kanonisch_in(&o, name)
                .unwrap()
                .unwrap()
                .projekt
                .patterns[0]
                .notes[0]
                .velocity,
            33
        );
        let jetzige_revision = lies_mit_revision_in(&o, name).unwrap().1;
        assert_eq!(
            antwort_noten_sichern(&o, name, &wert, &revision, Some(72)).status(),
            StatusCode::CONFLICT
        );
        let undo = antwort_bearbeitung_sichern(
            &o,
            name,
            r#"{"tat":"rueckgaengig"}"#,
            Some(&jetzige_revision),
            Some(72),
        );
        assert_eq!(undo.status(), StatusCode::OK);
        assert_eq!(quittierte_editrevision(&o, name, &undo), edit_note + 1);
        assert_eq!(
            lies_kanonisch_in(&o, name)
                .unwrap()
                .unwrap()
                .projekt
                .patterns[0]
                .notes[0]
                .velocity,
            100
        );
        bearbeitung::vergiss(name);
    }

    #[tokio::test]
    async fn a_vier_mb_projekt_notengriff_rueckgaengig_sichern() {
        let o = tempordner("a-vier-mb");
        let name = "A Vier MB";
        bearbeitung::vergiss(name);
        let mut p = crate::projekt::navigation::tests::testprojekt();
        let vorlage = p.patterns[0].notes[0].clone();
        let kennung = |i: usize| {
            crate::projekt::ObjectId(format!("note:gross:{i:06}:kennung-wie-im-echten-projekt"))
        };
        p.patterns[0].notes = (0..20_000)
            .map(|i| {
                let mut n = vorlage.clone();
                n.id = kennung(i);
                n.start = crate::projekt::MusicalTime::ticks((i as i64 % 16) * 120);
                n.pitch = 24 + (i % 72) as u8;
                n
            })
            .collect();
        let revision = schreibe_kanonisch_geprueft_in(&o, name, &p, None).unwrap();
        let groesse = lies_mit_revision_in(&o, name).unwrap().0.len();
        assert!(groesse >= 4_000_000, "das Projekt wiegt {groesse} Byte");
        let ziel = serde_json::json!({ "muster":"muster", "instanz": { "pfad":[{"clip":"aussen"},{"clip":"gruppe"}], "clip":"patternclip" } });
        let ganz = serde_json::json!({ "tat":"notenSetzen", "ziel":ziel, "geltung":"quelle", "noten":p.patterns[0].notes });
        assert!(
            ganz.to_string().len() > 2 * 1024 * 1024,
            "Kontrolle: die ganze Notenliste passte nicht in eine Anfrage"
        );

        let mut verschoben = p.patterns[0].notes[9_999].clone();
        verschoben.pitch = 100;
        let griff = serde_json::json!({ "tat":"notenAendern", "ziel":ziel, "geltung":"quelle",
            "weg":[kennung(3)], "setzen":[verschoben] });
        assert!(
            griff.to_string().len() < 2_048,
            "{} Byte",
            griff.to_string().len()
        );
        let ohne_geltung =
            serde_json::json!({ "tat":"notenAendern", "ziel":ziel, "weg":[kennung(3)] });
        assert_eq!(
            antwort_noten_sichern(&o, name, &ohne_geltung, &revision, Some(81)).status(),
            StatusCode::BAD_REQUEST
        );
        let quittung =
            antwort_json(antwort_noten_sichern(&o, name, &griff, &revision, Some(81))).await;
        assert_eq!(quittung["bearbeitung"], "gemerkt", "{quittung}");
        assert_eq!(quittung["geltung"], "quelle");
        let verlauf = bearbeitung::stats(name, Some(81));
        assert_eq!(verlauf.undo_groups, 1);
        assert!(
            verlauf.used_bytes < 4_096,
            "ein Griff an zwei Noten wiegt {} Byte",
            verlauf.used_bytes
        );
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        assert_eq!(stand.projekt.patterns[0].notes.len(), 19_999);
        assert_eq!(stand.projekt.edit_revision, p.edit_revision + 1);
        assert_eq!(
            stand.projekt.patterns[0].notes[9_998].pitch, 100,
            "die Note bleibt an ihrem Platz"
        );

        let undo = antwort_bearbeitung_sichern(
            &o,
            name,
            r#"{"tat":"rueckgaengig"}"#,
            Some(&stand.revision),
            Some(81),
        );
        assert_eq!(undo.status(), StatusCode::OK);
        let zurueck = lies_kanonisch_in(&o, name).unwrap().unwrap();
        assert_eq!(
            zurueck.projekt.patterns[0].notes, p.patterns[0].notes,
            "zurück, Reihenfolge eingeschlossen"
        );

        let mut neu = vorlage.clone();
        neu.id = kennung(20_000);
        neu.velocity = 5;
        let zweiter = serde_json::json!({ "tat":"notenAendern", "ziel":ziel, "geltung":"quelle", "setzen":[neu] });
        let quittung = antwort_json(antwort_noten_sichern(
            &o,
            name,
            &zweiter,
            &zurueck.revision,
            Some(81),
        ))
        .await;
        assert_eq!(quittung["bearbeitung"], "gemerkt", "{quittung}");
        let danach = lies_kanonisch_in(&o, name).unwrap().unwrap();
        assert_eq!(danach.projekt.patterns[0].notes.len(), 20_001);
        assert_eq!(danach.projekt.patterns[0].notes[20_000].id, kennung(20_000));

        // Eine Kennung, die es nicht gibt, ist eine Absage — nichts geschrieben.
        let falsch = serde_json::json!({ "tat":"notenAendern", "ziel":ziel, "geltung":"quelle", "weg":["note:gibt:es:nicht"] });
        assert_eq!(
            antwort_noten_sichern(&o, name, &falsch, &danach.revision, Some(81)).status(),
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            lies_kanonisch_in(&o, name).unwrap().unwrap().revision,
            danach.revision
        );
        bearbeitung::vergiss(name);
    }

    #[test]
    fn masterquelle_ist_kanonischer_dateistand_mit_cas() {
        let o = tempordner("master-cas");
        let name = "KLANG Master";
        let mut p = Project::with_id(crate::projekt::ObjectId("cas".into()), "Master".into());
        p.master.channel.gain_db = -6.0;
        let revision = schreibe_kanonisch_geprueft_in(&o, name, &p, None).unwrap();
        let echt = lies_masterprojekt_mit_revision_in(&o, name, &revision).unwrap();
        assert_eq!(echt.master.channel.gain_db, -6.0);
        assert!(lies_masterprojekt_mit_revision_in(&o, name, "erfunden").is_err());
        p.master.channel.gain_db = -12.0;
        let neu = schreibe_kanonisch_geprueft_in(&o, name, &p, Some(&revision)).unwrap();
        assert!(
            lies_masterprojekt_mit_revision_in(&o, name, &revision).is_err(),
            "veralteter Client erhält keinen anderen Klang unter derselben Revision"
        );
        assert_eq!(
            lies_masterprojekt_mit_revision_in(&o, name, &neu)
                .unwrap()
                .master
                .channel
                .gain_db,
            -12.0
        );
    }
    #[tokio::test]
    async fn numerische_editrevision_cut_und_fingerprint_kommen_vom_selben_stand() {
        let o = crate::testordner::Testordner::neu("projekt-editrevision-kopf");
        let mut p = migration::decode(
            &serde_json::json!({"v":2,"tempo":120.0,"spuren":[{"name":"Audio"}],"clips":[]})
                .to_string(),
            "editrevision",
        )
        .unwrap();
        p.edit_revision = 42;
        p.tempo.0.push(crate::projekt::zeit::TempoPoint {
            at: crate::projekt::MusicalTime::ticks(7680),
            bpm: 174.0,
        });
        let raw = serde_json::to_string(&p).unwrap();
        let saved = antwort_sichern_mit_format(
            &o,
            "Revision",
            &raw,
            Some(REVISION_NEU),
            ProjektFormat::Kanonisch,
            None,
        );
        assert_eq!(saved.status(), StatusCode::OK);
        assert_eq!(saved.headers().get(EDIT_REVISION_KOPF).unwrap(), "42");
        let rev = saved.headers().get(REVISION_KOPF).unwrap().clone();
        let payload = axum::body::to_bytes(saved.into_body(), 1024 * 1024)
            .await
            .unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&payload).unwrap()["editRevision"],
            42
        );
        let cut = antwort_lesen(&o, "Revision");
        assert_eq!(cut.headers().get(REVISION_KOPF).unwrap(), &rev);
        assert_eq!(cut.headers().get(EDIT_REVISION_KOPF).unwrap(), "42");
        let payload = axum::body::to_bytes(cut.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let view: serde_json::Value = serde_json::from_slice(&payload).unwrap();
        assert_eq!(view["tempoKarte"], serde_json::to_value(&p.tempo).unwrap());
        let canonical =
            antwort_lesen_mit_format(&o, "Revision", ProjektFormat::Kanonisch, None, None);
        assert_eq!(canonical.headers().get(REVISION_KOPF).unwrap(), &rev);
        assert_eq!(canonical.headers().get(EDIT_REVISION_KOPF).unwrap(), "42");
        let payload = axum::body::to_bytes(canonical.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let loaded: Project = serde_json::from_slice(&payload).unwrap();
        assert_eq!(loaded, p);
        let stale = antwort_sichern_mit_format(
            &o,
            "Revision",
            &raw,
            Some("veraltet"),
            ProjektFormat::Kanonisch,
            None,
        );
        assert_eq!(stale.status(), StatusCode::CONFLICT);
        assert!(
            stale.headers().get(EDIT_REVISION_KOPF).is_none(),
            "Eine Ablehnung bestätigt keinen neuen Stand"
        );
    }
    #[tokio::test]
    async fn patternclip_http_dispatch_cas_phase_und_zweimal_undo() {
        let o = tempordner("patternclip-http");
        let name = "Patternclip HTTP";
        let original = crate::projekt::navigation::tests::testprojekt();
        let revision = schreibe_kanonisch_geprueft_in(&o, name, &original, None).unwrap();
        let pfad = serde_json::json!([
            {"clip":"aussen","wiederholung":1},
            {"clip":"gruppe","wiederholung":0}
        ]);
        let ablegen = serde_json::json!({
            "tat":"patternAblegen", "pfad":pfad, "spur":"instrument", "muster":"muster",
            "start":{"tick":600,"subTick":0}, "duration":{"tick":1200,"subTick":0},
            "schleife":true, "unabhaengig":false
        });
        // Der produktive Dispatcher muss erreicht werden, nicht nur sein Strukturhelfer.
        let antwort = antwort_sichern_mit_format(
            &o,
            name,
            &ablegen.to_string(),
            Some(&revision),
            ProjektFormat::Bearbeitung,
            Some(517),
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        assert_eq!(
            quittierte_editrevision(&o, name, &antwort),
            original.edit_revision + 1
        );
        let quittung = antwort_json(antwort).await;
        let clip_id = crate::projekt::ObjectId(quittung["clips"][0].as_str().unwrap().into());
        assert_eq!(quittung["pfad"], pfad);
        assert_eq!(quittung["geltung"], "abschnittMitWiederholungen");
        let abgelegt = lies_kanonisch_in(&o, name).unwrap().unwrap().projekt;
        assert_eq!(abgelegt.patterns, original.patterns);
        assert_eq!(abgelegt.clips.len(), original.clips.len() + 1);
        let clip = abgelegt.clips.iter().find(|c| c.id == clip_id).unwrap();
        assert_eq!(clip.arrangement_id.0, "innen");
        assert_eq!(clip.track_id.0, "instrument");
        assert_eq!(clip.start, crate::projekt::MusicalTime::ticks(600));
        assert_eq!(clip.duration, crate::projekt::MusicalTime::ticks(1200));
        assert!(
            matches!(&clip.content, crate::projekt::ClipContent::Pattern { pattern_id, .. } if pattern_id.0 == "muster")
        );
        assert_eq!(bearbeitung::stats(name, Some(517)).undo_groups, 1);
        let teilen = serde_json::json!({
            "tat":"patternTeilen", "pfad":pfad, "clip":clip_id,
            "at":{"tick":1100,"subTick":0}
        });
        let vor_konflikt = lies_in(&o, name).unwrap();
        let stale = antwort_sichern_mit_format(
            &o,
            name,
            &teilen.to_string(),
            Some(&revision),
            ProjektFormat::Bearbeitung,
            Some(517),
        );
        assert_eq!(stale.status(), StatusCode::CONFLICT);
        assert_eq!(lies_in(&o, name).unwrap(), vor_konflikt);
        assert_eq!(bearbeitung::stats(name, Some(517)).undo_groups, 1);
        let rev_ablegen = lies_mit_revision_in(&o, name).unwrap().1;
        let antwort = antwort_sichern_mit_format(
            &o,
            name,
            &teilen.to_string(),
            Some(&rev_ablegen),
            ProjektFormat::Bearbeitung,
            Some(517),
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        assert_eq!(
            quittierte_editrevision(&o, name, &antwort),
            original.edit_revision + 2
        );
        let quittung = antwort_json(antwort).await;
        assert_eq!(quittung["clips"][0], clip_id.0);
        assert_eq!(quittung["clips"].as_array().unwrap().len(), 2);
        let rechte_id = quittung["clips"][1].as_str().unwrap();
        let geteilt = lies_kanonisch_in(&o, name).unwrap().unwrap().projekt;
        assert_eq!(geteilt.patterns, original.patterns);
        assert_eq!(geteilt.clips.len(), original.clips.len() + 2);
        let links = geteilt.clips.iter().find(|c| c.id == clip_id).unwrap();
        let rechts = geteilt.clips.iter().find(|c| c.id.0 == rechte_id).unwrap();
        assert_eq!(links.duration, crate::projekt::MusicalTime::ticks(500));
        assert_eq!(rechts.start, crate::projekt::MusicalTime::ticks(1100));
        assert_eq!(rechts.duration, crate::projekt::MusicalTime::ticks(700));
        match &rechts.content {
            crate::projekt::ClipContent::Pattern {
                pattern_id,
                offset,
                loop_length,
                phase,
            } => {
                assert_eq!(pattern_id.0, "muster");
                assert_eq!(*offset, crate::projekt::MusicalTime::ZERO);
                assert_eq!(*loop_length, Some(crate::projekt::MusicalTime::ticks(2400)));
                assert_eq!(*phase, crate::projekt::MusicalTime::ticks(500));
            }
            _ => panic!("Der rechte Ausschnitt muss dieselbe Musterquelle halten"),
        }
        assert_eq!(bearbeitung::stats(name, Some(517)).undo_groups, 2);
        let rev_teilen = lies_mit_revision_in(&o, name).unwrap().1;
        let unknown = antwort_sichern_mit_format(
            &o,
            name,
            r#"{"tat":"keinBekannterSchritt"}"#,
            Some(&rev_teilen),
            ProjektFormat::Bearbeitung,
            Some(517),
        );
        assert_eq!(unknown.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            lies_kanonisch_in(&o, name).unwrap().unwrap().projekt,
            geteilt
        );
        assert_eq!(bearbeitung::stats(name, Some(517)).undo_groups, 2);
        for (erwarteter_stand, edit_revision) in [(&abgelegt, 3), (&original, 4)] {
            let revision = lies_mit_revision_in(&o, name).unwrap().1;
            let undo = antwort_sichern_mit_format(
                &o,
                name,
                r#"{"tat":"rueckgaengig"}"#,
                Some(&revision),
                ProjektFormat::Bearbeitung,
                Some(517),
            );
            assert_eq!(undo.status(), StatusCode::OK);
            assert_eq!(
                quittierte_editrevision(&o, name, &undo),
                original.edit_revision + edit_revision
            );
            let mut wiederhergestellt = lies_kanonisch_in(&o, name).unwrap().unwrap().projekt;
            wiederhergestellt.edit_revision = erwarteter_stand.edit_revision;
            assert_eq!(&wiederhergestellt, erwarteter_stand);
        }
        assert_eq!(bearbeitung::stats(name, Some(517)).undo_groups, 0);
        bearbeitung::vergiss(name);
    }

    /// Niemand darf eine Datei öffnen.
    fn nichts_erlaubt() -> Erlaubnis {
        Arc::new(|orte: &[String]| vec![None; orte.len()])
    }

    /// Jede Datei, die es gibt, darf gelesen werden (im Betrieb entscheidet `ws::pfade_erlaubt`).
    fn alles_erlaubt() -> Erlaubnis {
        Arc::new(|orte: &[String]| {
            orte.iter()
                .map(|ort| Path::new(ort).canonicalize().ok())
                .collect()
        })
    }

    /// Eine stille WAV (16 Bit PCM) mit genau diesem Kopf.
    fn schreibe_stille(pfad: &Path, abtastrate: u32, kanaele: u16, frames: u32) {
        let daten = frames * u32::from(kanaele) * 2;
        let mut bytes = Vec::with_capacity(44 + daten as usize);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + daten).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&kanaele.to_le_bytes());
        bytes.extend_from_slice(&abtastrate.to_le_bytes());
        bytes.extend_from_slice(&(abtastrate * u32::from(kanaele) * 2).to_le_bytes());
        bytes.extend_from_slice(&(kanaele * 2).to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&daten.to_le_bytes());
        bytes.resize(44 + daten as usize, 0);
        std::fs::write(pfad, bytes).expect("Testton schreibbar");
    }

    /// Gibt die Revision der Datei zurück.
    fn projekt_von_frueher(o: &Path, name: &str, clips: serde_json::Value) -> String {
        let projekt = migration::migrate(
            &serde_json::json!({ "v": 1, "tempo": 120, "spuren": [{}], "clips": clips }),
            name,
        )
        .expect("Altformat migrierbar");
        assert!(
            !projekt.sources.is_empty() && projekt.sources.iter().all(|q| q.format.is_none()),
            "die Ausgangslage: Quellen ohne Format"
        );
        schreibe_kanonisch_geprueft_in(o, name, &projekt, None).expect("Projekt geschrieben")
    }

    /// Der Betriebsweg eines `PUT` der Fläche: Reihe, Haushalt, Schreiben — mit dieser Erlaubnis.
    async fn flaeche_sichert(
        broker: &Laufzeitbroker,
        o: &Path,
        name: &str,
        sicht: &serde_json::Value,
        erwartet: &str,
        erlaubnis: Erlaubnis,
    ) -> Response {
        flaeche_sichert_mit_ablage(broker, o, name, sicht, erwartet, erlaubnis, false).await
    }

    /// Dasselbe, mit oder ohne Sichern kanonisch.
    async fn flaeche_sichert_mit_ablage(
        broker: &Laufzeitbroker,
        o: &Path,
        name: &str,
        sicht: &serde_json::Value,
        erwartet: &str,
        erlaubnis: Erlaubnis,
        ablage_kanonisch: bool,
    ) -> Response {
        flaeche_sichert_als_kopie(
            broker,
            o,
            name,
            sicht,
            erwartet,
            erlaubnis,
            ablage_kanonisch,
            None,
        )
        .await
    }

    /// Dasselbe mit einer Vorlage — die Kopie aus „Beide behalten“.
    #[allow(clippy::too_many_arguments)]
    async fn flaeche_sichert_als_kopie(
        broker: &Laufzeitbroker,
        o: &Path,
        name: &str,
        sicht: &serde_json::Value,
        erwartet: &str,
        erlaubnis: Erlaubnis,
        ablage_kanonisch: bool,
        vorlage: Option<&str>,
    ) -> Response {
        sichere_in_reihe(
            broker,
            Sicherung {
                ordner: o.to_path_buf(),
                name: name.to_string(),
                rumpf: sicht.to_string(),
                erwartet: Some(erwartet.to_string()),
                format: ProjektFormat::Legacy,
                sitzung: Some(81),
                trocken: false,
                ablage_kanonisch,
                vorlage: vorlage.map(str::to_string),
                erlaubnis,
            },
        )
        .await
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn sichern_haelt_das_format_der_quelle_aus_dem_dateikopf_fest() {
        let o = tempordner("probe-format");
        let name = "Format";
        bearbeitung::vergiss(name);
        let broker = Laufzeitbroker::speicherschonend();
        let wav = o.pfad().join("alt.wav");
        schreibe_stille(&wav, 48_000, 1, 144_000);
        let revision = projekt_von_frueher(
            &o,
            name,
            serde_json::json!([{ "pfad": wav.to_string_lossy(), "startTakt": 0,
                "laengeTakte": 1, "spur": 0, "dauerS": 3 }]),
        );

        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        let mut sicht = migration::export_cut_v2(&stand.projekt).unwrap();
        assert_eq!(
            sicht["clips"][0]["dauerS"], 0.0,
            "die Ausgangslage: dauerS ist 0"
        );
        sicht["clips"][0]["startTakt"] = serde_json::json!(1.0);
        let wie_bisher = antwort_sichern_ausfuehrlich(
            &o,
            name,
            &sicht.to_string(),
            Some(&revision),
            ProjektFormat::Legacy,
            Some(81),
            false,
        );
        assert_eq!(wie_bisher.status(), StatusCode::OK);
        let wort_bisher = antwort_json(wie_bisher).await["bearbeitung"].clone();
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        assert!(
            stand.projekt.sources[0].format.is_none(),
            "Kontrolle: ohne Kopfwissen hält das Dokument kein Format"
        );

        // Der Betriebsweg: derselbe Zug zurück, gesichert über Reihe und Haushalt.
        let mut sicht = migration::export_cut_v2(&stand.projekt).unwrap();
        sicht["clips"][0]["startTakt"] = serde_json::json!(0.0);
        let antwort =
            flaeche_sichert(&broker, &o, name, &sicht, &stand.revision, alles_erlaubt()).await;
        assert_eq!(antwort.status(), StatusCode::OK);
        let quittung = antwort_json(antwort).await;
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        assert_eq!(
            stand.projekt.sources[0].format,
            Some(crate::projekt::SourceFormat {
                sample_rate: 48_000,
                channels: 1,
                frames: Some(144_000),
            }),
            "Abtastrate, Kanäle und Frames stammen aus dem Kopf der Datei"
        );
        assert_eq!(
            quittung["revision"],
            serde_json::json!(stand.revision),
            "die quittierte Revision ist die der geschriebenen Datei - der zweite Durchlauf schreibt, kein dritter Stand"
        );
        let zurueck = migration::export_cut_v2(&stand.projekt).unwrap();
        assert_eq!(
            zurueck["clips"][0]["dauerS"], 3.0,
            "der Rückweg nennt die Dauer wieder: 144 000 Frames bei 48 kHz"
        );
        assert_eq!(zurueck["clips"][0]["startTakt"], 0.0);

        // Das Format ist ein Messwert, kein Schritt.
        assert_eq!(
            quittung["bearbeitung"], wort_bisher,
            "der Nachtrag ändert nicht, wie die Historie den Zug einordnet"
        );
        assert_eq!(quittung["bearbeitung"], "gemerkt");
        let undo = antwort_bearbeitung_sichern(
            &o,
            name,
            r#"{"tat":"rueckgaengig"}"#,
            Some(&stand.revision),
            Some(81),
        );
        assert_eq!(undo.status(), StatusCode::OK);
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        assert!(
            stand.projekt.sources[0].format.is_some(),
            "Rückgängig lässt das Format stehen"
        );
        assert_eq!(
            migration::export_cut_v2(&stand.projekt).unwrap()["clips"][0]["startTakt"],
            1.0,
            "und nimmt den Zug zurück"
        );
        bearbeitung::vergiss(name);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ein_clip_hinter_dem_dateiende_verhindert_das_sichern_nicht() {
        // Die Fläche legt Clips über das Dateiende: Sie rastet einen abgelegten Titel auf das
        // nächste Sechzehntel, und „Trotzdem ersetzen“ lässt einen Clip über einer kürzeren
        // Ersatzquelle stehen.
        let o = tempordner("ueberlang");
        let name = "Ueberlang";
        let broker = Laufzeitbroker::speicherschonend();
        let wav = o.pfad().join("kurz.wav");
        schreibe_stille(&wav, 44_100, 2, 44_100);
        // Ein Takt bei 120 BPM sind 2 s — die Datei hat 1 s.
        let revision = projekt_von_frueher(
            &o,
            name,
            serde_json::json!([{ "pfad": wav.to_string_lossy(), "startTakt": 0,
                "laengeTakte": 1, "spur": 0 }]),
        );
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        let sicht = migration::export_cut_v2(&stand.projekt).unwrap();
        let antwort = flaeche_sichert(&broker, &o, name, &sicht, &revision, alles_erlaubt()).await;
        assert_eq!(antwort.status(), StatusCode::OK, "das Sichern gelingt");
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        assert_eq!(
            stand.projekt.sources[0].format,
            Some(crate::projekt::SourceFormat {
                sample_rate: 44_100,
                channels: 2,
                frames: Some(44_100),
            }),
            "die Länge steht im Dokument, obwohl der Clip über das Dateiende reicht"
        );
        assert_eq!(
            migration::export_cut_v2(&stand.projekt).unwrap()["clips"][0]["dauerS"],
            1.0,
            "und der Rückweg ins Altformat nennt die Dauer der Datei (44 100 Frames bei 44,1 kHz)"
        );
        // Kontrolle: Für eine Quelle, deren Länge ein Vertrag ist (die Engine hat sie erzeugt),
        // weist das Modell genau diesen Clip weiter ab.
        let mut erzeugt = stand.projekt.clone();
        erzeugt.sources[0].origin = crate::projekt::SourceOrigin::Generated {
            operation: "freeze".into(),
            parameters: Default::default(),
        };
        let grund = erzeugt
            .validate()
            .expect_err("eine erzeugte Quelle begrenzt ihren Clip");
        assert!(grund.contains("hinter Quelle"), "{grund}");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn rueckgaengig_stellt_einen_clip_ueber_dem_dateiende_wieder_her() {
        // Die Fläche kürzt ihn und sichert — dabei trägt die Engine die Länge nach.
        let o = tempordner("undo-ueberlang");
        let name = "Undo Ueberlang";
        bearbeitung::vergiss(name);
        let broker = Laufzeitbroker::speicherschonend();
        let wav = o.pfad().join("titel.wav");
        schreibe_stille(&wav, 48_000, 1, 148_800);
        let revision = projekt_von_frueher(
            &o,
            name,
            serde_json::json!([{ "pfad": wav.to_string_lossy(), "startTakt": 0,
                "laengeTakte": 1.5625, "spur": 0 }]),
        );
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        let mut sicht = migration::export_cut_v2(&stand.projekt).unwrap();
        sicht["clips"][0]["laengeTakte"] = serde_json::json!(1.0);
        let antwort = flaeche_sichert(&broker, &o, name, &sicht, &revision, alles_erlaubt()).await;
        assert_eq!(antwort.status(), StatusCode::OK);
        assert_eq!(antwort_json(antwort).await["bearbeitung"], "gemerkt");
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        let gemessen = crate::projekt::SourceFormat {
            sample_rate: 48_000,
            channels: 1,
            frames: Some(148_800),
        };
        assert_eq!(
            stand.projekt.sources[0].format,
            Some(gemessen.clone()),
            "die Ausgangslage: die Länge ist nachgetragen"
        );
        let laenge = || {
            let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
            migration::export_cut_v2(&stand.projekt).unwrap()["clips"][0]["laengeTakte"].clone()
        };
        let schritt = |tat: &str| {
            let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
            antwort_bearbeitung_sichern(
                &o,
                name,
                &serde_json::json!({ "tat": tat }).to_string(),
                Some(&stand.revision),
                Some(81),
            )
        };

        let undo = schritt("rueckgaengig");
        assert_eq!(undo.status(), StatusCode::OK, "Rückgängig gelingt");
        assert_eq!(laenge(), 1.5625, "der lange Clip steht wieder da");
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        assert_eq!(
            stand.projekt.sources[0].format,
            Some(gemessen),
            "die gemessene Länge bleibt stehen"
        );
        assert_eq!(
            migration::export_cut_v2(&stand.projekt).unwrap()["clips"][0]["dauerS"],
            3.1,
            "und der Rückweg nennt sie: 148 800 Frames bei 48 kHz"
        );
        let mut erzeugt = stand.projekt.clone();
        erzeugt.sources[0].origin = crate::projekt::SourceOrigin::Generated {
            operation: "freeze".into(),
            parameters: Default::default(),
        };
        let grund = erzeugt
            .validate()
            .expect_err("Kontrolle: der Ausschnitt einer erzeugten Quelle endet hinter der Quelle");
        assert!(grund.contains("hinter Quelle"), "{grund}");

        // Der Schritt hängt nicht: vor und wieder zurück, beide Male 200.
        assert_eq!(schritt("wiederholen").status(), StatusCode::OK);
        assert_eq!(laenge(), 1.0);
        assert_eq!(schritt("rueckgaengig").status(), StatusCode::OK);
        assert_eq!(laenge(), 1.5625);
        bearbeitung::vergiss(name);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn die_kanonische_sicht_einer_altformat_datei_nennt_das_format_ihrer_quellen() {
        let o = tempordner("probe-sicht");
        let name = "Sicht";
        let broker = Laufzeitbroker::speicherschonend();
        let lesbar = o.pfad().join("lesbar.wav");
        let verboten = o.pfad().join("verboten.wav");
        schreibe_stille(&lesbar, 48_000, 1, 144_000);
        schreibe_stille(&verboten, 44_100, 2, 44_100);
        let rumpf = serde_json::json!({ "v": 1, "tempo": 120, "spuren": [{}], "clips": [
            { "pfad": lesbar.to_string_lossy(), "startTakt": 0, "laengeTakte": 1, "spur": 0, "dauerS": 3 },
            { "pfad": verboten.to_string_lossy(), "startTakt": 4, "laengeTakte": 0.5, "spur": 0, "dauerS": 1 },
        ] })
        .to_string();
        let angelegt = antwort_sichern(&o, name, &rumpf, Some(REVISION_NEU));
        assert_eq!(angelegt.status(), StatusCode::OK);
        let auf_der_platte = lies_in(&o, name).expect("die Datei liegt da");
        let format_in = |sicht: &serde_json::Value, datei: &str| {
            sicht["sources"]
                .as_array()
                .expect("die Sicht hat Quellen")
                .iter()
                .find(|q| q["location"].as_str().is_some_and(|p| p.ends_with(datei)))
                .unwrap_or_else(|| panic!("Quelle {datei} fehlt"))["format"]
                .clone()
        };

        let ohne = antwort_json(antwort_lesen_mit_format(
            &o,
            name,
            ProjektFormat::Kanonisch,
            None,
            None,
        ))
        .await;
        assert!(
            format_in(&ohne, "lesbar.wav").is_null(),
            "der Mangel: {ohne}"
        );

        // Der Betriebsweg des Handlers - öffnen darf er hier nur die eine Datei.
        let nur_lesbar: Erlaubnis = Arc::new(|orte: &[String]| {
            orte.iter()
                .map(|ort| {
                    ort.ends_with("lesbar.wav")
                        .then(|| Path::new(ort).canonicalize().ok())
                        .flatten()
                })
                .collect()
        });
        let antwort =
            kanonisch_lesen_mit_koepfen(&broker, &nur_lesbar, o.to_path_buf(), name.to_string())
                .await;
        assert_eq!(antwort.status(), StatusCode::OK);
        let sicht = antwort_json(antwort).await;
        assert_eq!(
            format_in(&sicht, "lesbar.wav"),
            serde_json::json!({ "sampleRate": 48_000, "channels": 1, "frames": 144_000 }),
            "Abtastrate, Kanäle und Frames stammen aus dem Kopf der Datei"
        );
        // Kontrolle des Erlaubniswegs: Was die Engine nicht öffnen darf, bleibt ohne Format.
        assert!(
            format_in(&sicht, "verboten.wav").is_null(),
            "eine verbotene Datei wird nicht geöffnet: {sicht}"
        );
        // Gemessen wird beim Lesen, geschrieben wird nichts: Die Datei ist Byte für Byte die alte.
        assert_eq!(
            lies_in(&o, name).as_deref(),
            Some(auf_der_platte.as_str()),
            "das Lesen ändert die Datei nicht"
        );

        // Schreibt ein Client die Sicht kanonisch zurück, ist das mitgebrachte Format weder ein
        // Schritt noch eine Klangänderung.
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        let zurueck = antwort_sichern_ausfuehrlich(
            &o,
            name,
            &sicht.to_string(),
            Some(&stand.revision),
            ProjektFormat::Kanonisch,
            Some(81),
            false,
        );
        assert_eq!(zurueck.status(), StatusCode::OK);
        let quittung = antwort_json(zurueck).await;
        // Kontrolle: dasselbe Projekt unter einem zweiten Namen, zurückgeschrieben mit der Sicht
        // ohne Format - die Quittung ordnet beide Schreiben gleich ein, und der Klangzähler steht
        // gleich. Zählte das Format als Änderung, unterschieden sie sich hier.
        let vergleich = "Sicht Vergleich";
        assert_eq!(
            antwort_sichern(&o, vergleich, &rumpf, Some(REVISION_NEU)).status(),
            StatusCode::OK
        );
        let sicht_ohne = antwort_json(antwort_lesen_mit_format(
            &o,
            vergleich,
            ProjektFormat::Kanonisch,
            None,
            None,
        ))
        .await;
        let stand_ohne = lies_kanonisch_in(&o, vergleich).unwrap().unwrap();
        let ohne_format = antwort_sichern_ausfuehrlich(
            &o,
            vergleich,
            &sicht_ohne.to_string(),
            Some(&stand_ohne.revision),
            ProjektFormat::Kanonisch,
            Some(81),
            false,
        );
        assert_eq!(ohne_format.status(), StatusCode::OK);
        let quittung_ohne = antwort_json(ohne_format).await;
        assert_eq!(
            quittung["bearbeitung"], quittung_ohne["bearbeitung"],
            "das mitgebrachte Format ändert nicht, wie die Historie das Schreiben einordnet"
        );
        assert_eq!(
            quittung["editRevision"], quittung_ohne["editRevision"],
            "und es zählt nicht als Klangänderung"
        );
        bearbeitung::vergiss(vergleich);
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        assert_eq!(
            stand
                .projekt
                .sources
                .iter()
                .find(|q| q.location.ends_with("lesbar.wav"))
                .and_then(|q| q.format.clone()),
            Some(crate::projekt::SourceFormat {
                sample_rate: 48_000,
                channels: 1,
                frames: Some(144_000),
            }),
            "danach hält das Dokument das Format selbst"
        );
        bearbeitung::vergiss(name);
    }

    /// Eine zugeschickte Projektdatei nennt einen fremden Server: Weder das Lesen noch das Sichern fragt dort nach.
    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn eine_quelle_auf_einem_fremden_server_wird_nie_nachgesehen() {
        let o = tempordner("fremder-server");
        let name = "Fremder Server";
        let broker = Laufzeitbroker::speicherschonend();
        projekt_von_frueher(
            &o,
            name,
            serde_json::json!([
                { "pfad": r"\\boese.example\x\y.wav", "startTakt": 0, "laengeTakte": 1, "spur": 0 },
            ]),
        );
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        let beginn = std::time::Instant::now();
        let wuensche = kopfwuensche(&stand.projekt);
        assert_eq!(wuensche.len(), 1, "{wuensche:?}");
        assert_eq!((wuensche[0].laenge, wuensche[0].geaendert), (0, None));
        // Die Erlaubnis lehnt ab, und danach fragt niemand noch einmal.
        assert!(
            koepfe_lesen(&broker, &nichts_erlaubt(), wuensche)
                .await
                .is_empty()
        );
        assert!(kopfwuensche(&stand.projekt).is_empty());
        assert!(
            beginn.elapsed() < std::time::Duration::from_secs(1),
            "das Netz hat niemand gefragt: {:?}",
            beginn.elapsed()
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn eine_unlesbare_quelle_bleibt_ohne_format_und_wird_nicht_dauernd_versucht() {
        let o = tempordner("unlesbar");
        let name = "Unlesbar";
        let broker = Laufzeitbroker::speicherschonend();
        let da = o.pfad().join("da.wav");
        schreibe_stille(&da, 48_000, 2, 96_000);
        let kaputt = o.pfad().join("kaputt.wav");
        std::fs::write(&kaputt, b"das ist kein Ton").unwrap();
        let fehlt = o.pfad().join("fehlt.wav");
        let revision = projekt_von_frueher(
            &o,
            name,
            serde_json::json!([
                { "pfad": da.to_string_lossy(), "startTakt": 0, "laengeTakte": 1, "spur": 0 },
                { "pfad": kaputt.to_string_lossy(), "startTakt": 1, "laengeTakte": 1, "spur": 0 },
                { "pfad": fehlt.to_string_lossy(), "startTakt": 2, "laengeTakte": 1, "spur": 0 },
            ]),
        );
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        // Gefragt wird nur nach Dateien, die es gibt.
        let wuensche = kopfwuensche(&stand.projekt);
        assert_eq!(wuensche.len(), 2, "da.wav und kaputt.wav: {wuensche:?}");

        // Ohne Erlaubnis öffnet die Engine nichts — und sichert trotzdem.
        let sicht = migration::export_cut_v2(&stand.projekt).unwrap();
        let antwort = flaeche_sichert(&broker, &o, name, &sicht, &revision, nichts_erlaubt()).await;
        assert_eq!(antwort.status(), StatusCode::OK);
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        assert!(stand.projekt.sources.iter().all(|q| q.format.is_none()));
        assert!(
            kopfwuensche(&stand.projekt).is_empty(),
            "was vergeblich war, wird nicht bei jedem Sichern erneut versucht"
        );

        // Ändert sich die Datei, wird sie wieder versucht — hier: Sie wird lesbar.
        schreibe_stille(&da, 48_000, 2, 48_000);
        schreibe_stille(&kaputt, 22_050, 1, 44_100);
        let sicht = migration::export_cut_v2(&stand.projekt).unwrap();
        let antwort =
            flaeche_sichert(&broker, &o, name, &sicht, &stand.revision, alles_erlaubt()).await;
        assert_eq!(antwort.status(), StatusCode::OK);
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        let format_von = |datei: &str| {
            stand
                .projekt
                .sources
                .iter()
                .find(|q| q.location.ends_with(datei))
                .unwrap_or_else(|| panic!("Quelle {datei} fehlt"))
                .format
                .clone()
        };
        assert_eq!(format_von("da.wav").map(|f| f.sample_rate), Some(48_000));
        assert_eq!(format_von("kaputt.wav").map(|f| f.channels), Some(1));
        assert_eq!(
            format_von("fehlt.wav"),
            None,
            "eine fehlende Datei hat keinen Kopf"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn eine_gemessene_laenge_verhindert_ein_spaeteres_sichern_nicht() {
        let o = tempordner("spaeter");
        let name = "Spaeter";
        bearbeitung::vergiss(name);
        let broker = Laufzeitbroker::speicherschonend();
        // Zwei Dateien von je 2 s; je ein Clip von einem halben Takt (1 s bei 120 BPM).
        let gezogen = o.pfad().join("gezogen.wav");
        let ruhig = o.pfad().join("ruhig.wav");
        schreibe_stille(&gezogen, 48_000, 1, 96_000);
        schreibe_stille(&ruhig, 48_000, 1, 96_000);
        let revision = projekt_von_frueher(
            &o,
            name,
            serde_json::json!([
                { "pfad": gezogen.to_string_lossy(), "startTakt": 0, "laengeTakte": 0.5, "spur": 0 },
                { "pfad": ruhig.to_string_lossy(), "startTakt": 4, "laengeTakte": 0.5, "spur": 0 },
            ]),
        );
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        let sicht = migration::export_cut_v2(&stand.projekt).unwrap();
        let antwort = flaeche_sichert(&broker, &o, name, &sicht, &revision, alles_erlaubt()).await;
        assert_eq!(antwort.status(), StatusCode::OK);
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        let gemessen = crate::projekt::SourceFormat {
            sample_rate: 48_000,
            channels: 1,
            frames: Some(96_000),
        };
        let format_von = |projekt: &Project, datei: &str| {
            projekt
                .sources
                .iter()
                .find(|q| q.location.ends_with(datei))
                .unwrap_or_else(|| panic!("Quelle {datei} fehlt"))
                .format
                .clone()
        };
        let clip_von = |sicht: &serde_json::Value, datei: &str| {
            sicht["clips"]
                .as_array()
                .expect("die Sicht hat Clips")
                .iter()
                .position(|c| c["pfad"].as_str().is_some_and(|p| p.ends_with(datei)))
                .unwrap_or_else(|| panic!("Clip auf {datei} fehlt"))
        };
        assert_eq!(
            format_von(&stand.projekt, "gezogen.wav"),
            Some(gemessen.clone()),
            "die Ausgangslage: das Dokument hält die gemessene Länge"
        );
        assert_eq!(
            format_von(&stand.projekt, "ruhig.wav"),
            Some(gemessen.clone())
        );

        // Die Fläche zieht die Kante auf zwei Takte (4 s) - hinter das Ende der Datei.
        let mut sicht = migration::export_cut_v2(&stand.projekt).unwrap();
        let index = clip_von(&sicht, "gezogen.wav");
        sicht["clips"][index]["laengeTakte"] = serde_json::json!(2.0);

        // Die Zusammenführung allein gelingt.
        let mut allein = stand.projekt.clone();
        migration::merge_cut_v2(&mut allein, &sicht, name)
            .expect("der Clip über dem Ende einer importierten Datei ist kein Modellfehler");
        // Kontrolle: Für eine Quelle, deren Länge ein Vertrag ist, bleibt er einer.
        let mut erzeugt = allein.clone();
        for quelle in &mut erzeugt.sources {
            quelle.origin = crate::projekt::SourceOrigin::Generated {
                operation: "freeze".into(),
                parameters: Default::default(),
            };
        }
        let grund = erzeugt
            .validate()
            .expect_err("eine erzeugte Quelle begrenzt ihren Clip");
        assert!(grund.contains("hinter Quelle"), "{grund}");

        let antwort =
            flaeche_sichert(&broker, &o, name, &sicht, &stand.revision, nichts_erlaubt()).await;
        assert_eq!(antwort.status(), StatusCode::OK, "das Sichern gelingt");
        let quittung = antwort_json(antwort).await;
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        assert_eq!(
            format_von(&stand.projekt, "gezogen.wav"),
            Some(gemessen.clone()),
            "die gemessene Länge bleibt stehen, obwohl der Clip jetzt über das Ende reicht"
        );
        assert_eq!(
            format_von(&stand.projekt, "ruhig.wav"),
            Some(gemessen.clone())
        );
        let sicht = migration::export_cut_v2(&stand.projekt).unwrap();
        assert_eq!(
            sicht["clips"][clip_von(&sicht, "gezogen.wav")]["laengeTakte"],
            2.0,
            "der Zug der Fläche steht im Dokument"
        );
        assert!(
            kopfwuensche(&stand.projekt).is_empty(),
            "wer sein Format hält, wird nicht bei jedem Sichern neu gemessen"
        );
        // Der Dienst merkt den Zug, und Rückgängig nimmt den Zug zurück - das Format bleibt.
        assert_eq!(quittung["bearbeitung"], "gemerkt", "{quittung}");
        let undo = antwort_bearbeitung_sichern(
            &o,
            name,
            r#"{"tat":"rueckgaengig"}"#,
            Some(&stand.revision),
            Some(81),
        );
        assert_eq!(undo.status(), StatusCode::OK);
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        let sicht = migration::export_cut_v2(&stand.projekt).unwrap();
        assert_eq!(
            sicht["clips"][clip_von(&sicht, "gezogen.wav")]["laengeTakte"],
            0.5
        );
        assert_eq!(
            format_von(&stand.projekt, "gezogen.wav"),
            Some(gemessen),
            "Rückgängig lässt das Format stehen"
        );
        bearbeitung::vergiss(name);
    }

    #[test]
    fn metadaten_allein_erhoehen_den_bearbeitungsstand_nicht() {
        let mut vorher = Project::with_id(crate::projekt::ObjectId("p".into()), "Set".into());
        vorher.edit_revision = 7;
        let meta = |p: &Project, schluessel: &str| {
            let mut p = p.clone();
            p.extensions.insert(
                schluessel.into(),
                serde_json::json!({"exports":[{"path":"a.wav"}]}),
            );
            p
        };
        for schluessel in METADATEN_ERWEITERUNGEN {
            let mut nachher = meta(&vorher, schluessel);
            erhoehe_geaenderten_klangstand(&vorher, &mut nachher);
            assert_eq!(nachher.edit_revision, 7, "{schluessel}");
        }
        let mut klang = vorher.clone();
        klang.name = "Anders".into();
        erhoehe_geaenderten_klangstand(&vorher, &mut klang);
        assert_eq!(
            klang.edit_revision, 8,
            "Kontrolle: eine echte Änderung zählt"
        );
        let mut beides = meta(&vorher, "variantFamily");
        beides.name = "Anders".into();
        erhoehe_geaenderten_klangstand(&vorher, &mut beides);
        assert_eq!(
            beides.edit_revision, 8,
            "Metadaten verdecken keine echte Änderung"
        );
        let mut fremd = meta(&vorher, "fremdeErweiterung");
        erhoehe_geaenderten_klangstand(&vorher, &mut fremd);
        assert_eq!(
            fremd.edit_revision, 8,
            "nur die drei benannten Erweiterungen"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mcptrans_413_ein_zu_grosses_projekt_bekommt_413_und_den_satz() {
        use std::io::{Read as _, Write as _};

        let s = AppState::mit_audio("127.0.0.1:7796", None, None, false).unwrap();
        let token = s.token.clone();
        async fn alt(_rumpf: String) -> StatusCode {
            StatusCode::OK
        }
        let app = axum::Router::new()
            .route("/projekt", axum::routing::put(sichern_route))
            .route("/alt", axum::routing::put(alt))
            .with_state(s);
        let horcher = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let adresse = horcher.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(horcher, app).await;
        });

        let groesse = 20_000_000usize;
        let senden = move |pfad: String| {
            let mut tcp = std::net::TcpStream::connect(adresse).expect("verbinden");
            tcp.set_read_timeout(Some(std::time::Duration::from_secs(20)))
                .unwrap();
            let kopf = format!(
                "PUT {pfad} HTTP/1.1\r\nHost: {adresse}\r\nContent-Type: application/json\r\n\
                 Content-Length: {groesse}\r\nConnection: close\r\n\r\n"
            );
            let mut gesendet = 0usize;
            let mut fehler = None;
            if let Err(e) = tcp.write_all(kopf.as_bytes()) {
                fehler = Some(e.to_string());
            }
            let stueck = vec![b' '; 64 * 1024];
            while fehler.is_none() && gesendet < groesse {
                let n = stueck.len().min(groesse - gesendet);
                match tcp.write_all(&stueck[..n]) {
                    Ok(()) => gesendet += n,
                    Err(e) => fehler = Some(e.to_string()),
                }
            }
            let mut antwort = Vec::new();
            let gelesen = tcp.read_to_end(&mut antwort);
            (
                gesendet,
                fehler,
                gelesen.err().map(|e| e.to_string()),
                String::from_utf8_lossy(&antwort).to_string(),
            )
        };

        let pfad = format!("/projekt?name=mcptrans-413&token={token}");
        let s1 = senden;
        let (gesendet, schreibfehler, lesefehler, antwort) =
            tokio::task::spawn_blocking(move || s1(pfad)).await.unwrap();
        assert_eq!(schreibfehler, None, "der Rumpf ging nicht ganz hinaus");
        assert_eq!(gesendet, groesse);
        assert_eq!(lesefehler, None, "die Antwort kam nicht an");
        assert!(
            antwort.starts_with("HTTP/1.1 413"),
            "kein 413: {}",
            antwort.lines().next().unwrap_or("")
        );
        assert!(
            antwort.contains("zum Sichern: 20000000 Byte"),
            "der Satz fehlt: {antwort}"
        );

        let (gesendet, schreibfehler, lesefehler, antwort) =
            tokio::task::spawn_blocking(move || senden("/alt".to_string()))
                .await
                .unwrap();
        let wie_heute = schreibfehler.is_none()
            && gesendet == groesse
            && lesefehler.is_none()
            && antwort.starts_with("HTTP/1.1 413")
            && antwort.contains("zum Sichern:");
        assert!(
            !wie_heute,
            "die Kontrolle sieht keinen Unterschied zum Vergleichsweg"
        );
    }

    /// Ob die Datei auf der Platte ein kanonisches Dokument ist.
    fn datei_ist_kanonisch(o: &Path, name: &str) -> bool {
        let text = lies_in(o, name).expect("Projektdatei lesbar");
        serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|v| v.get("schema").and_then(|s| s.as_str()).map(str::to_owned))
            .as_deref()
            == Some(SCHEMA)
    }

    /// Eine Fläche, wie die Oberfläche sie schreibt: zwei Clips derselben Quelle.
    fn flaeche_zwei_clips(pfad: &Path, start_zweiter: f64) -> serde_json::Value {
        let ort = pfad.to_string_lossy();
        serde_json::json!({ "v": 2, "tempo": 120, "spuren": [{}], "clips": [
            { "id": "c1", "pfad": ort, "startTakt": 0, "laengeTakte": 1, "spur": 0, "dauerS": 3 },
            { "id": "c2", "pfad": ort, "startTakt": start_zweiter, "laengeTakte": 1, "spur": 0, "dauerS": 3 },
        ]})
    }

    /// Die Orte der Clips in der Altformat-Sicht der Datei.
    fn clip_orte(o: &Path, name: &str) -> Vec<String> {
        let stand = lies_kanonisch_in(o, name).unwrap().unwrap();
        migration::export_cut_v2(&stand.projekt).unwrap()["clips"]
            .as_array()
            .expect("Clips")
            .iter()
            .map(|c| c["pfad"].as_str().unwrap_or("").replace('\\', "/"))
            .collect()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn sichern_kanonisch_legt_ein_neues_projekt_der_flaeche_kanonisch_ab() {
        let o = tempordner("probe-neu");
        let name = "Kanonisch Neu";
        let gegen = "Kanonisch Gegen";
        bearbeitung::vergiss(name);
        bearbeitung::vergiss(gegen);
        let broker = Laufzeitbroker::speicherschonend();
        let alt = o.pfad().join("alt.wav");
        let neu = o.pfad().join("neu.wav");
        schreibe_stille(&alt, 48_000, 1, 144_000);
        schreibe_stille(&neu, 44_100, 2, 132_300);

        let ohne = flaeche_sichert(
            &broker,
            &o,
            gegen,
            &flaeche_zwei_clips(&alt, 2.0),
            REVISION_NEU,
            alles_erlaubt(),
        )
        .await;
        assert_eq!(ohne.status(), StatusCode::OK);
        let ohne = antwort_json(ohne).await;
        assert!(!datei_ist_kanonisch(&o, gegen), "Kontrolle: Altformat");
        assert_eq!(ohne["bearbeitungGrund"], ALTFORMAT_SATZ, "{ohne}");

        // Sichern kanonisch: die erste Sicherung legt ein kanonisches Dokument an.
        let antwort = flaeche_sichert_mit_ablage(
            &broker,
            &o,
            name,
            &flaeche_zwei_clips(&alt, 2.0),
            REVISION_NEU,
            alles_erlaubt(),
            true,
        )
        .await;
        assert_eq!(antwort.status(), StatusCode::OK);
        let quittung = antwort_json(antwort).await;
        assert!(datei_ist_kanonisch(&o, name), "die Datei ist kanonisch");
        assert_eq!(
            quittung["bearbeitungGrund"], NEU_ANGELEGT_SATZ,
            "ein neues Projekt nennt keinen Altformat-Grund: {quittung}"
        );
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        assert_eq!(quittung["revision"], serde_json::json!(stand.revision));
        assert_eq!(
            stand.projekt.sources[0].format,
            Some(crate::projekt::SourceFormat {
                sample_rate: 48_000,
                channels: 1,
                frames: Some(144_000),
            }),
            "das Format der Quelle steht ab dem ersten Sichern im Dokument"
        );

        // Die Quelle verschwindet: Das Dokument hält ihr Format weiter — die alte Seite des
        // Vergleichs in „Quelle zuordnen“ ist bekannt.
        std::fs::remove_file(&alt).expect("alte Quelle entfernbar");
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        assert_eq!(
            stand
                .projekt
                .sources
                .iter()
                .find(|q| q.location.replace('\\', "/").ends_with("alt.wav"))
                .and_then(|q| q.format.as_ref())
                .map(|f| (f.sample_rate, f.channels)),
            Some((48_000, 1)),
            "Rate und Kanäle der fehlenden Quelle"
        );

        // Der Quellentausch für beide Clips wird gesichert — ein Schritt der Engine.
        let mut getauscht = flaeche_zwei_clips(&neu, 2.0);
        getauscht["clips"][0]["dauerS"] = serde_json::json!(3);
        let antwort = flaeche_sichert_mit_ablage(
            &broker,
            &o,
            name,
            &getauscht,
            &stand.revision,
            alles_erlaubt(),
            true,
        )
        .await;
        assert_eq!(antwort.status(), StatusCode::OK);
        let quittung = antwort_json(antwort).await;
        assert_eq!(quittung["bearbeitung"], "gemerkt", "{quittung}");
        assert!(
            clip_orte(&o, name).iter().all(|o| o.ends_with("neu.wav")),
            "beide Clips zeigen auf die neue Quelle"
        );

        // Rückgängig nach dem Sichern: der Verlauf der Engine stellt den alten Bezug her.
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        let undo = antwort_bearbeitung_sichern(
            &o,
            name,
            r#"{"tat":"rueckgaengig"}"#,
            Some(&stand.revision),
            Some(81),
        );
        assert_eq!(undo.status(), StatusCode::OK);
        assert!(
            clip_orte(&o, name).iter().all(|o| o.ends_with("alt.wav")),
            "Rückgängig nach dem Sichern zeigt beide Clips wieder auf die alte Quelle"
        );
        assert!(datei_ist_kanonisch(&o, name));
        bearbeitung::vergiss(name);
        bearbeitung::vergiss(gegen);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn sichern_kanonisch_wandelt_eine_altdatei_und_der_erste_zug_ist_ein_schritt() {
        let o = tempordner("alt");
        let name = "Kanonisch Alt";
        bearbeitung::vergiss(name);
        let broker = Laufzeitbroker::speicherschonend();
        let alt = o.pfad().join("alt.wav");
        let neu = o.pfad().join("neu.wav");
        schreibe_stille(&alt, 48_000, 1, 144_000);
        schreibe_stille(&neu, 48_000, 1, 144_000);
        let anlage = antwort_sichern(
            &o,
            name,
            &flaeche_zwei_clips(&alt, 2.0).to_string(),
            Some(REVISION_NEU),
        );
        assert_eq!(anlage.status(), StatusCode::OK);
        assert!(!datei_ist_kanonisch(&o, name));

        // Kontrolle: ein Zug ohne den Wunsch bleibt Altformat und hat keinen Verlauf.
        let revision = lies_mit_revision_in(&o, name).unwrap().1;
        let ohne = flaeche_sichert(
            &broker,
            &o,
            name,
            &flaeche_zwei_clips(&alt, 3.0),
            &revision,
            alles_erlaubt(),
        )
        .await;
        assert_eq!(ohne.status(), StatusCode::OK);
        let ohne = antwort_json(ohne).await;
        assert_eq!(ohne["bearbeitung"], "unbekannt", "{ohne}");
        assert!(!datei_ist_kanonisch(&o, name), "Kontrolle: Altformat");

        // Mit dem Wunsch: derselbe Revisionsvertrag (die Revision der Altdatei), und die Datei wird
        // kanonisch — der Tausch ist schon der erste Schritt im Verlauf.
        let revision = lies_mit_revision_in(&o, name).unwrap().1;
        let antwort = flaeche_sichert_mit_ablage(
            &broker,
            &o,
            name,
            &flaeche_zwei_clips(&neu, 3.0),
            &revision,
            alles_erlaubt(),
            true,
        )
        .await;
        assert_eq!(antwort.status(), StatusCode::OK);
        let quittung = antwort_json(antwort).await;
        assert!(datei_ist_kanonisch(&o, name), "die Altdatei ist gewandelt");
        assert_eq!(quittung["bearbeitung"], "gemerkt", "{quittung}");
        assert!(clip_orte(&o, name).iter().all(|o| o.ends_with("neu.wav")));

        // Eine veraltete Revision bleibt ein Konflikt, auch auf diesem Weg.
        let veraltet = flaeche_sichert_mit_ablage(
            &broker,
            &o,
            name,
            &flaeche_zwei_clips(&alt, 3.0),
            &revision,
            alles_erlaubt(),
            true,
        )
        .await;
        assert_eq!(veraltet.status(), StatusCode::CONFLICT);

        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        let undo = antwort_bearbeitung_sichern(
            &o,
            name,
            r#"{"tat":"rueckgaengig"}"#,
            Some(&stand.revision),
            Some(81),
        );
        assert_eq!(undo.status(), StatusCode::OK);
        let orte = clip_orte(&o, name);
        assert_eq!(orte.len(), 2);
        assert!(
            orte.iter().all(|o| o.ends_with("alt.wav")),
            "Rückgängig nimmt den ersten gesicherten Zug zurück: {orte:?}"
        );
        bearbeitung::vergiss(name);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn eine_nicht_wandelbare_altdatei_wird_wie_bisher_gesichert() {
        // Das Sichern scheitert nie an der Wandlung.
        let o = tempordner("probe-kaputt");
        let name = "Kanonisch Kaputt";
        bearbeitung::vergiss(name);
        let broker = Laufzeitbroker::speicherschonend();
        schreibe(&o, name, "kein JSON").expect("Altdatei geschrieben");
        let revision = lies_mit_revision_in(&o, name).unwrap().1;
        let alt = o.pfad().join("alt.wav");
        schreibe_stille(&alt, 48_000, 1, 48_000);
        let rumpf = flaeche_zwei_clips(&alt, 2.0);
        let antwort =
            flaeche_sichert_mit_ablage(&broker, &o, name, &rumpf, &revision, alles_erlaubt(), true)
                .await;
        assert_eq!(antwort.status(), StatusCode::OK);
        assert!(!datei_ist_kanonisch(&o, name));
        let gelesen: serde_json::Value = serde_json::from_str(&lies_in(&o, name).unwrap()).unwrap();
        assert_eq!(
            gelesen, rumpf,
            "der Rumpf steht Byte für Byte im Altformat da"
        );
        bearbeitung::vergiss(name);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn die_kopie_traegt_das_dokument_der_vorlage_mit_der_flaeche_darin() {
        let original = "Original";
        let kopie = "Original Kopie";
        let gegen = "Original Gegen";
        let ohne_vorlage = "Ohne Vorlage";
        for n in [original, kopie, gegen, ohne_vorlage] {
            bearbeitung::vergiss(n);
        }
        let (o, _) = raster_ordner_fuer("kopie", original);
        let broker = Laufzeitbroker::speicherschonend();
        // Das Original liegt kanonisch, mit Noten (dem migrierten Sequenzer) — wie nach einem Sichern der Rolle.
        let stand = lies_kanonisch_in(&o, original).unwrap().unwrap();
        assert!(
            stand.projekt.patterns.iter().any(|m| !m.notes.is_empty()),
            "Vorbedingung: das Original hat Noten"
        );
        schreibe_kanonisch_geprueft_in(&o, original, &stand.projekt, Some(&stand.revision))
            .unwrap();
        let original_vorher = lies_in(&o, original).unwrap();
        let noten_original = lies_kanonisch_in(&o, original)
            .unwrap()
            .unwrap()
            .projekt
            .patterns;
        let alt = o.pfad().join("alt.wav");
        schreibe_stille(&alt, 48_000, 1, 96_000);
        let flaeche = flaeche_zwei_clips(&alt, 2.0);

        // Kontrolle: die Kopie ohne Vorlage trägt nur die Fläche — keine Noten.
        let ohne = flaeche_sichert_als_kopie(
            &broker,
            &o,
            gegen,
            &flaeche,
            REVISION_NEU,
            alles_erlaubt(),
            true,
            None,
        )
        .await;
        assert_eq!(ohne.status(), StatusCode::OK);
        let ohne = antwort_json(ohne).await;
        assert!(
            ohne.get("vorlage").is_none(),
            "ohne Wunsch kein Feld: {ohne}"
        );
        let gegen_stand = lies_kanonisch_in(&o, gegen).unwrap().unwrap();
        assert!(
            gegen_stand
                .projekt
                .patterns
                .iter()
                .all(|m| m.notes.is_empty()),
            "Kontrolle: die Kopie ohne Vorlage hat keine Noten"
        );

        // Die Kopie mit Vorlage: kanonisch, Noten wie im Original, die Clips der Fläche darin.
        let antwort = flaeche_sichert_als_kopie(
            &broker,
            &o,
            kopie,
            &flaeche,
            REVISION_NEU,
            alles_erlaubt(),
            true,
            Some(original),
        )
        .await;
        assert_eq!(antwort.status(), StatusCode::OK);
        let quittung = antwort_json(antwort).await;
        assert_eq!(quittung["vorlage"], "uebernommen", "{quittung}");
        assert_eq!(
            quittung["bearbeitungGrund"], NEU_ANGELEGT_SATZ,
            "{quittung}"
        );
        assert!(datei_ist_kanonisch(&o, kopie), "die Kopie ist kanonisch");
        let kopie_stand = lies_kanonisch_in(&o, kopie).unwrap().unwrap();
        assert_eq!(
            kopie_stand.projekt.patterns, noten_original,
            "die Noten des Originals"
        );
        let orte = clip_orte(&o, kopie);
        assert_eq!(
            orte.len(),
            2,
            "die zwei Clips der Fläche stehen in der Kopie: {orte:?}"
        );
        assert!(orte.iter().all(|p| p.ends_with("alt.wav")), "{orte:?}");
        // Das Original ist nur gelesen worden.
        assert_eq!(
            lies_in(&o, original).unwrap(),
            original_vorher,
            "das Original ist unverändert"
        );

        // Ein zweites Schreiben unter dem Namen der Kopie mit „neu“ überschreibt nie (409).
        let nochmal = flaeche_sichert_als_kopie(
            &broker,
            &o,
            kopie,
            &flaeche,
            REVISION_NEU,
            alles_erlaubt(),
            true,
            Some(original),
        )
        .await;
        assert_eq!(nochmal.status(), StatusCode::CONFLICT);

        // Eine Vorlage, die es nicht gibt: Die Kopie entsteht trotzdem (aus der Fläche) und sagt es.
        let antwort = flaeche_sichert_als_kopie(
            &broker,
            &o,
            ohne_vorlage,
            &flaeche,
            REVISION_NEU,
            alles_erlaubt(),
            true,
            Some("Gibt Es Nicht"),
        )
        .await;
        assert_eq!(antwort.status(), StatusCode::OK);
        assert_eq!(antwort_json(antwort).await["vorlage"], "nichtLesbar");
        assert!(datei_ist_kanonisch(&o, ohne_vorlage));
        for n in [original, kopie, gegen, ohne_vorlage] {
            bearbeitung::vergiss(n);
        }
    }

    #[tokio::test]
    async fn klangvertrag_put_meldet_klanghinweise_und_schreibt() {
        let o = tempordner("klangvertrag-put");
        let mut p = migration::migrate(
            &serde_json::json!({"bpm":120.0,"laeuft":false,"stimmen":4,"muster":[[true],[],[],[true]]}),
            "klangvertrag-put",
        )
        .unwrap();
        let ohne = antwort_sichern_mit_format(
            &o,
            "KvSauber",
            &serde_json::to_string(&p).unwrap(),
            Some(REVISION_NEU),
            ProjektFormat::Kanonisch,
            None,
        );
        assert_eq!(ohne.status(), StatusCode::OK);
        let j = antwort_json(ohne).await;
        assert!(j.get("klangHinweise").is_none(), "{j}");
        p.tracks[1].channel.mute = true;
        p.tracks[1].channel.trim_db = 2.0;
        let mit = antwort_sichern_mit_format(
            &o,
            "KvTrim",
            &serde_json::to_string(&p).unwrap(),
            Some(REVISION_NEU),
            ProjektFormat::Kanonisch,
            None,
        );
        assert_eq!(mit.status(), StatusCode::OK, "geschrieben trotz Befund");
        let j = antwort_json(mit).await;
        assert_eq!(j["klangHinweise"].as_array().map(Vec::len), Some(1), "{j}");
        assert_eq!(j["klangHinweise"][0]["art"], "ignoriert", "{j}");
        assert_eq!(j["klangHinweise"][0]["spur"], 2, "{j}");
        assert!(datei_in(&o, "KvTrim").is_some_and(|pfad| pfad.exists()));
        for n in ["KvSauber", "KvTrim"] {
            bearbeitung::vergiss(n);
        }
    }
}
