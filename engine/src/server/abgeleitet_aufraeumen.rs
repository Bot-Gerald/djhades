//! Ausdrückliches Aufräumen nie übernommener abgeleiteter Dateien.
//!
//! Fünf Wege legen Audiodateien an, die erst ein späterer Schritt übernimmt. Bleibt die Übernahme aus, bleibt
//! die Datei liegen: ohne Obergrenze und ohne Weg, sie wieder loszuwerden.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};

use super::state::AppState;
use crate::commands::Seqadresse;
use crate::deck::DeckId;
use crate::ressourcen::{Bedarf, Jobklasse};

const SCHEMA: &str = "hades-abgeleitet-aufraeumen-v1";
/// Vorgabe des Mindestalters: Eine jüngere Datei kann gerade entstehen oder auf ihre
/// Übernahme warten (der PUT nach einem Freeze, das Deck nach einer Übergabe).
const MINDESTALTER_VORGABE_S: u64 = 3600;
/// Kleinere Werte lehnt die Route ab. Zwischen Veröffentlichen und Übernahme liegen bei Freeze
/// und Übergabe Sekunden; eine Minute ist die Reserve.
const MINDESTALTER_MIN_S: u64 = 60;
/// Höchstens so viele Kandidaten je Lauf; der Rest wird gezählt und beim nächsten Lauf bewertet.
const KANDIDATEN_MAX: usize = 4096;
/// Grenzen des Referenzbaums. Wird eine überschritten, ist die Prüfung unvollständig, und es
/// wird nichts gelöscht.
const TIEFE_MAX: usize = 8;
const EINTRAEGE_MAX: usize = 200_000;
const LESEPUFFER: usize = 1024 * 1024;
/// Längstes Wort, das am Stück zerlegt wird; längere werden mit Überlappung zerlegt.
const WORT_MAX: usize = 4096;
/// Kein Schlüssel ist länger: `umkehr-` mit drei Zahlen höchstens 75 Zeichen, `vorschau-` 73.
const UEBERLAPPUNG: usize = 128;
const FUNDSTELLEN_MAX: usize = 3;
const BELEG_MAX_BYTES: u64 = 1024 * 1024;
/// Richtgrenze je Art, nur gemeldet: 64 Einträge oder 1 GiB. Erzwingen hiesse, über die
/// Grenze hinaus nach Alter statt nach Bezug zu löschen.
const RICHTGRENZE_EINTRAEGE: usize = 64;
const RICHTGRENZE_BYTES: u64 = 1024 * 1024 * 1024;
/// Zusammen unter 16 MiB; 32 MiB mit Reserve.
const ARBEIT_BYTES: u64 = 32 * 1024 * 1024;
/// Dieselben Dateien wie `EigenerOrdner::DATEIEN` in `projekte/ableitung.rs`, dazu der Zettel, der in einem alten Ordner
/// liegen kann ([`zettel_entfernen`]).
const UMKEHR_DATEIEN: [&str; 4] = [
    "unvollstaendig.wav",
    "ergebnis.wav",
    "ergebnis.wav.quellen.txt",
    "auftrag.json",
];
/// Dieselben drei Dateien wie `Stage` in `seq_vorschau.rs`.
const VORSCHAU_DATEIEN: [&str; 3] = ["a.wav", "b.wav", "manifest.json"];
const ABGEBROCHEN: &str = "Aufräumen abgebrochen";
/// Was dieser Befehl nicht prüfen kann; steht in jedem Bericht.
const GRENZEN: [&str; 5] = [
    "Ungesicherte Zustände im Browser und Projekte außerhalb des Datenordners (exportierte Dateien, entpackte Pakete) sieht die Engine nicht.",
    "Der Rückgängig-Verlauf nennt seine Dateien nicht: Solange einer offen ist, bleiben Ergebnisse aller fünf Arten stehen; auch ein anderes Projekt kann eine Quelle in seinem Verlauf halten. Unvollständige Umkehr-Dateien ohne Ergebnis können bereinigt werden. Auch Verläufe ohne verbliebene Projektdatei werden gefragt.",
    if cfg!(windows) {
        "Geöffnete Dateien bleiben liegen, gleich welches Programm sie hält."
    } else {
        "Dateien, die DJ HADES selbst gerade liest, bleiben liegen; ob ein anderes Programm eine offen hat, ist hier nicht zu sehen."
    },
    "Zwischen Referenzprüfung und Löschen kann ein Schreiber eine alte Datei neu nennen; das Mindestalter schließt dieses Fenster nur für frisch erzeugte Dateien.",
    "Verknüpfungen (Symlinks, Junctions) im Datenordner werden nicht verfolgt.",
];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Anfrage {
    token: String,
    ausfuehren: Option<bool>,
    mindestalter_s: Option<u64>,
}

/// `GET /abgeleitet-aufraeumen?token=…[&mindestalterS=…]` — der Trockenlauf: listet und löscht nichts.
pub(super) async fn trockenlauf(
    State(state): State<Arc<AppState>>,
    Query(a): Query<Anfrage>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return (StatusCode::NOT_FOUND, "nicht gefunden").into_response();
    }
    if a.ausfuehren == Some(true) {
        return (
            StatusCode::BAD_REQUEST,
            "Löschen nur ausdrücklich: POST mit ausfuehren=true",
        )
            .into_response();
    }
    lauf(&state, false, a.mindestalter_s).await
}

/// `POST /abgeleitet-aufraeumen?token=…&ausfuehren=true[&mindestalterS=…]` — löscht. Ohne
/// `ausfuehren=true` ist auch der POST nur ein Trockenlauf.
pub(super) async fn loeschlauf(
    State(state): State<Arc<AppState>>,
    Query(a): Query<Anfrage>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return (StatusCode::NOT_FOUND, "nicht gefunden").into_response();
    }
    lauf(&state, a.ausfuehren == Some(true), a.mindestalter_s).await
}

async fn lauf(state: &Arc<AppState>, ausfuehren: bool, mindestalter_s: Option<u64>) -> Response {
    let mindestalter_s = mindestalter_s.unwrap_or(MINDESTALTER_VORGABE_S);
    if mindestalter_s < MINDESTALTER_MIN_S {
        return (
            StatusCode::BAD_REQUEST,
            format!(
                "mindestalterS braucht mindestens {MINDESTALTER_MIN_S} s: Jüngere Dateien können gerade entstehen oder übernommen werden"
            ),
        )
            .into_response();
    }
    let geladen = geladene_pfade(state);
    let orte = Orte::aus_umgebung();
    let ergebnis = state
        .ressourcen()
        .ausfuehren(bedarf(), move |schein| {
            let mut abbruch = || schein.soll_abbrechen();
            let lauf = Lauf {
                orte: &orte,
                ausfuehren,
                mindestalter: Duration::from_secs(mindestalter_s),
                geladen: &geladen,
                verlauf: &crate::projekt::bearbeitung::schritte_aller,
                verlauf_namen: &crate::projekt::bearbeitung::projekte_mit_verlauf,
            };
            aufraeumen(&lauf, &mut abbruch)
        })
        .await;
    match ergebnis {
        Ok(bericht) => axum::Json(bericht).into_response(),
        Err(e) => (StatusCode::SERVICE_UNAVAILABLE, e.to_string()).into_response(),
    }
}

fn bedarf() -> Bedarf {
    Bedarf {
        klasse: Jobklasse::ProjektIo,
        cpu_einheiten: 1,
        io_einheiten: 1,
        bytes_spitze: ARBEIT_BYTES,
        bytes_ergebnis_max: 0,
        ergebnis: None,
        absicht: None,
    }
}

/// Steuerpfad: zwei kurze Mutex-Lesungen je Adresse, kein Callback.
fn geladene_pfade(state: &AppState) -> Vec<(String, PathBuf)> {
    let mut geladen = Vec::new();
    for deck in DeckId::alle() {
        if let Some(pfad) = state.deck_pfad(deck) {
            geladen.push((format!("Deck {}", deck.kurz()), PathBuf::from(pfad)));
        }
    }
    let adressen = std::iter::once((Seqadresse::Global, "global".to_string())).chain(
        DeckId::alle()
            .into_iter()
            .map(|deck| (Seqadresse::Deck(deck), format!("Deck {}", deck.kurz()))),
    );
    for (adresse, wo) in adressen {
        for (stimme, pfad) in state.seq(adresse).seq_clip_pfade().into_iter().enumerate() {
            if let Some(pfad) = pfad {
                geladen.push((format!("Live-Sequenzer {wo}, Stimme {}", stimme + 1), pfad));
            }
        }
    }
    geladen
}

/// Die Ordner der fünf Namensräume und die Wurzel der Referenzprüfung.
#[derive(Clone, Debug)]
struct Orte {
    abgeleitet: PathBuf,
    /// `muster::beat_ordner()`: Freeze und Vorschau; die Übergaben in `uebergaben/` darunter.
    beats: PathBuf,
    /// Wurzel der Referenzprüfung: der Datenordner, Elternordner der Projekte.
    daten: PathBuf,
    /// `projekte::ordner()`: wessen Rückgängig-Verlauf gefragt wird.
    projekte: PathBuf,
}

impl Orte {
    fn aus_umgebung() -> Self {
        let projekte = absolut(super::projekte::ordner());
        let daten = projekte
            .parent()
            .map_or_else(|| projekte.clone(), Path::to_path_buf);
        Self {
            abgeleitet: absolut(crate::ressourcen::spektrogramm::ordner()),
            beats: absolut(crate::muster::beat_ordner()),
            daten,
            projekte,
        }
    }

    fn uebergaben(&self) -> PathBuf {
        self.beats.join("uebergaben")
    }
}

/// Ein Pfad, wie ihn auch ein Projekt nennt — damit „liegt im eigenen Ordner“ vergleichbar ist.
fn absolut(pfad: PathBuf) -> PathBuf {
    std::path::absolute(&pfad).unwrap_or(pfad)
}

struct Lauf<'a> {
    orte: &'a Orte,
    ausfuehren: bool,
    mindestalter: Duration,
    /// Wo, und welcher Pfad: Decks und Live-Sequenzer.
    geladen: &'a [(String, PathBuf)],
    /// Wie viele Rückgängig-Schritte ein Projekt in allen Sitzungen hat (`bearbeitung::schritte_aller`).
    verlauf: &'a dyn Fn(&str) -> usize,
    verlauf_namen: &'a dyn Fn() -> Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Art {
    Umkehr,
    Freeze,
    Uebergabe,
    Vorschau,
    Instrumente,
}

impl Art {
    const ALLE: [Art; 5] = [
        Art::Umkehr,
        Art::Freeze,
        Art::Uebergabe,
        Art::Vorschau,
        Art::Instrumente,
    ];

    fn index(self) -> usize {
        self as usize
    }

    fn name(self) -> &'static str {
        match self {
            Art::Umkehr => "umkehr",
            Art::Freeze => "freeze",
            Art::Uebergabe => "uebergabe",
            Art::Vorschau => "vorschau",
            Art::Instrumente => "instrumente",
        }
    }

    fn muster(self) -> &'static str {
        match self {
            Art::Umkehr => {
                "umkehr-<pid>-<zeit>-<folge>/ mit unvollstaendig.wav, ergebnis.wav, auftrag.json"
            }
            Art::Freeze => "Freeze-<32 hex>.wav",
            Art::Uebergabe => "uebergaben/transfer-<32 hex>.wav",
            Art::Vorschau => "vorschau-<kennung>/ mit a.wav, b.wav, manifest.json",
            Art::Instrumente => "<stamm>-<vocals|drums|bass|other>-<16 hex>.wav",
        }
    }

    fn erzeuger(self) -> &'static str {
        match self {
            Art::Umkehr => "server/projekte/ableitung.rs (uebernehmen)",
            Art::Freeze => "server/seq_freeze.rs (work)",
            Art::Uebergabe => "server/seq_transfer.rs (execute)",
            Art::Vorschau => "server/seq_vorschau.rs (publish)",
            Art::Instrumente => "server/wellen_instrumente.rs (job)",
        }
    }

    /// Größter PCM-Inhalt eines Eintrags laut Erzeuger — der Maßstab der Richtgrenze.
    fn eintrag_pcm_max_bytes(self) -> u64 {
        match self {
            // Analysefenster plus zehn Sekunden Fahne bei 192 kHz, Stereo-Float (render.rs).
            Art::Umkehr => {
                (crate::ressourcen::wellenfenster::ANALYSE_FENSTER_FRAMES_MAX + 10 * 192_000) * 8
            }
            // Ein Sampleplatz des Sequenzers (seq_freeze.rs prüft genau diese Grenze).
            Art::Freeze => crate::decode::SEQUENZER_CLIP_PCM_BYTES_MAX as u64,
            // Die WAV-Grenze der Übergabe (seq_transfer.rs, `execute`).
            Art::Uebergabe => 3_800 * 1024 * 1024,
            // Zwei Seiten zu 30 s plus 2 s Ausklang bei 48 kHz (seq_vorschau.rs).
            Art::Vorschau => 2 * (30 + 2) * 48_000 * 8,
            // Ein Ziel der Trennung: höchstens `umx::MAX_FRAMES` Stereo-Float-Frames.
            Art::Instrumente => crate::analyze::umx::MAX_FRAMES * 8,
        }
    }

    fn ort(self, orte: &Orte) -> PathBuf {
        match self {
            Art::Umkehr | Art::Instrumente => orte.abgeleitet.clone(),
            Art::Freeze | Art::Vorschau => orte.beats.clone(),
            Art::Uebergabe => orte.uebergaben(),
        }
    }
}

#[derive(Debug)]
struct Kandidat {
    art: Art,
    pfad: PathBuf,
    /// Woran eine Erwähnung erkannt wird (klein geschrieben).
    schluessel: String,
    bytes: u64,
    juengste: Option<SystemTime>,
    hindernisse: Vec<String>,
    /// Das Zielprojekt aus dem Beleg.
    zielprojekt: Option<String>,
    /// Ob es `ergebnis.wav` gibt.
    mit_ergebnis: bool,
}

#[derive(Default)]
struct Sammlung {
    kandidaten: Vec<Kandidat>,
    weitere: usize,
    hinweise: Vec<String>,
}

/// Erfasst die Kandidaten der fünf Namensräume — jeden nur an seinem eigenen Ort.
fn sammle(orte: &Orte, abbruch: &mut dyn FnMut() -> bool) -> Result<Sammlung, String> {
    let mut sammlung = Sammlung::default();
    let uebergaben = orte.uebergaben();
    let im_abgeleiteten = [Art::Umkehr, Art::Instrumente];
    let in_den_beats = [Art::Freeze, Art::Vorschau];
    let in_den_uebergaben = [Art::Uebergabe];
    let plaetze = [
        (orte.abgeleitet.as_path(), im_abgeleiteten.as_slice()),
        (orte.beats.as_path(), in_den_beats.as_slice()),
        (uebergaben.as_path(), in_den_uebergaben.as_slice()),
    ];
    for (ordner, arten) in plaetze {
        let liste = match std::fs::read_dir(ordner) {
            Ok(liste) => liste,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                sammlung
                    .hinweise
                    .push(format!("{} nicht lesbar: {e}", ordner.display()));
                continue;
            }
        };
        for eintrag in liste {
            if abbruch() {
                return Err(ABGEBROCHEN.into());
            }
            let eintrag = match eintrag {
                Ok(eintrag) => eintrag,
                Err(e) => {
                    sammlung.hinweise.push(format!("{}: {e}", ordner.display()));
                    continue;
                }
            };
            let Some(name) = eintrag.file_name().to_str().map(str::to_string) else {
                continue;
            };
            let pfad = eintrag.path();
            let Ok(meta) = pfad.symlink_metadata() else {
                continue;
            };
            let Some((art, schluessel)) = arten
                .iter()
                .find_map(|&art| schluessel_aus_name(art, &name, &meta).map(|s| (art, s)))
            else {
                continue;
            };
            if sammlung.kandidaten.len() >= KANDIDATEN_MAX {
                sammlung.weitere += 1;
                continue;
            }
            match kandidat(art, pfad, schluessel, &meta) {
                Ok(k) => sammlung.kandidaten.push(k),
                Err(e) => sammlung.hinweise.push(e),
            }
        }
    }
    sammlung
        .kandidaten
        .sort_by(|a, b| a.art.cmp(&b.art).then_with(|| a.pfad.cmp(&b.pfad)));
    Ok(sammlung)
}

/// Der Erwähnungsschlüssel eines Eintrags — nur, wenn Name und Typ genau zum Erzeuger passen.
fn schluessel_aus_name(art: Art, name: &str, meta: &std::fs::Metadata) -> Option<String> {
    match art {
        Art::Umkehr if meta.is_dir() => umkehr_schluessel(name),
        Art::Vorschau if meta.is_dir() => vorschau_schluessel(name),
        Art::Freeze if meta.is_file() => hex_schluessel(name, "Freeze-", 32),
        Art::Uebergabe if meta.is_file() => hex_schluessel(name, "transfer-", 32),
        Art::Instrumente if meta.is_file() => instrument_schluessel(name),
        _ => None,
    }
}

/// `<praefix><n hex>.wav`, wie der Erzeuger schreibt: Hex in Kleinbuchstaben, Endung klein.
fn hex_schluessel(name: &str, praefix: &str, n: usize) -> Option<String> {
    let hex = name.strip_prefix(praefix)?.strip_suffix(".wav")?;
    ist_hex(hex, n).then(|| format!("{}{hex}", praefix.to_ascii_lowercase()))
}

fn ist_hex(text: &str, n: usize) -> bool {
    text.len() == n
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// `umkehr-<pid>-<zeit>-<folge>`: genau drei Zahlen.
fn umkehr_schluessel(name: &str) -> Option<String> {
    let mut teile = name.strip_prefix("umkehr-")?.split('-');
    let gueltig = (0..3).all(|_| {
        teile
            .next()
            .is_some_and(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()))
    });
    (gueltig && teile.next().is_none()).then(|| name.to_string())
}

/// `vorschau-<kennung>` mit der Kennung aus `seq_vorschau::valid_id`: 1 bis 64 Zeichen.
fn vorschau_schluessel(name: &str) -> Option<String> {
    let kennung = name.strip_prefix("vorschau-")?;
    let gueltig = (1..=64).contains(&kennung.len())
        && kennung
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    gueltig.then(|| name.to_ascii_lowercase())
}

/// `<stamm>-<ziel>-<16 hex>.wav` mit dem Stamm aus `schnitt::sicherer_name` (1 bis 64 Zeichen
/// aus Buchstaben, Ziffern, `-` und `_`, ohne `_` am Rand). Tonhöhe, Spektrum und die
/// harmonisch/perkussive Trennung schreiben andere Wörter an diese Stelle und fallen heraus.
fn instrument_schluessel(name: &str) -> Option<String> {
    let stamm = name.strip_suffix(".wav")?;
    let (vorne, hex) = stamm.rsplit_once('-')?;
    let (quelle, ziel) = vorne.rsplit_once('-')?;
    let quelle_gueltig = (1..=64).contains(&quelle.len())
        && !quelle.starts_with('_')
        && !quelle.ends_with('_')
        && quelle
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    (ist_hex(hex, 16) && quelle_gueltig && crate::analyze::umx::model::TARGETS.contains(&ziel))
        .then(|| format!("{ziel}-{hex}"))
}

fn kandidat(
    art: Art,
    pfad: PathBuf,
    schluessel: String,
    meta: &std::fs::Metadata,
) -> Result<Kandidat, String> {
    let mut k = Kandidat {
        art,
        pfad,
        schluessel,
        bytes: 0,
        juengste: meta.modified().ok(),
        hindernisse: Vec::new(),
        zielprojekt: None,
        mit_ergebnis: false,
    };
    match art {
        Art::Umkehr | Art::Vorschau => {
            let bekannt: &[&str] = if art == Art::Umkehr {
                &UMKEHR_DATEIEN
            } else {
                &VORSCHAU_DATEIEN
            };
            let inhalt = ordnerinhalt(&k.pfad, bekannt)?;
            k.bytes = inhalt.bytes;
            k.juengste = spaeter(k.juengste, inhalt.juengste);
            k.mit_ergebnis = inhalt
                .dateien
                .iter()
                .any(|d| d.file_name().is_some_and(|n| n == "ergebnis.wav"));
            for fremd in inhalt.fremd {
                k.hindernisse.push(format!(
                    "fremder Eintrag im Ordner ({fremd}); aus diesem Ordner wird nichts gelöscht"
                ));
            }
            if art == Art::Umkehr {
                match lies_beleg(&k.pfad.join("auftrag.json")) {
                    Beleg::Fehlt => {}
                    Beleg::Verwaist { projekt } => k.zielprojekt = projekt,
                    Beleg::Uebernommen { projekt } => k.hindernisse.push(format!(
                        "laut Beleg übernommen (Projekt {})",
                        projekt.as_deref().unwrap_or("unbekannt")
                    )),
                    Beleg::Unlesbar(grund) => k.hindernisse.push(format!(
                        "Beleg unlesbar ({grund}); es könnte eine Übernahme sein"
                    )),
                }
            }
        }
        Art::Freeze | Art::Uebergabe | Art::Instrumente => k.bytes = meta.len(),
    }
    Ok(k)
}

struct Inhalt {
    dateien: Vec<PathBuf>,
    fremd: Vec<String>,
    bytes: u64,
    juengste: Option<SystemTime>,
}

/// Die bekannten Dateien eines Ordners — und alles andere als „fremd“, das nie gelöscht wird.
fn ordnerinhalt(ordner: &Path, bekannt: &[&str]) -> Result<Inhalt, String> {
    let mut inhalt = Inhalt {
        dateien: Vec::new(),
        fremd: Vec::new(),
        bytes: 0,
        juengste: None,
    };
    let liste = std::fs::read_dir(ordner).map_err(|e| format!("{}: {e}", ordner.display()))?;
    for eintrag in liste {
        let eintrag = eintrag.map_err(|e| format!("{}: {e}", ordner.display()))?;
        let name = eintrag.file_name().to_string_lossy().into_owned();
        let pfad = eintrag.path();
        match pfad.symlink_metadata() {
            Ok(meta) if meta.is_file() && bekannt.contains(&name.as_str()) => {
                inhalt.bytes += meta.len();
                inhalt.juengste = spaeter(inhalt.juengste, meta.modified().ok());
                inhalt.dateien.push(pfad);
            }
            Ok(_) => inhalt.fremd.push(name),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", pfad.display())),
        }
    }
    inhalt.dateien.sort();
    Ok(inhalt)
}

fn spaeter(a: Option<SystemTime>, b: Option<SystemTime>) -> Option<SystemTime> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    }
}

enum Beleg {
    Fehlt,
    Verwaist { projekt: Option<String> },
    Uebernommen { projekt: Option<String> },
    Unlesbar(String),
}

fn lies_beleg(pfad: &Path) -> Beleg {
    let meta = match pfad.symlink_metadata() {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Beleg::Fehlt,
        Err(e) => return Beleg::Unlesbar(e.to_string()),
    };
    if !meta.is_file() || meta.len() > BELEG_MAX_BYTES {
        return Beleg::Unlesbar("keine kleine reguläre Datei".into());
    }
    let wert = std::fs::read(pfad)
        .map_err(|e| e.to_string())
        .and_then(|bytes| {
            let ohne_bom = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
            serde_json::from_slice::<Value>(ohne_bom).map_err(|e| e.to_string())
        });
    match wert {
        Ok(wert) => {
            let projekt = wert["projekt"]
                .as_str()
                .or_else(|| wert["plan"]["projekt"].as_str())
                .map(str::to_string);
            match wert["status"].as_str() {
                Some("uebernommen") => Beleg::Uebernommen { projekt },
                Some("verwaist") => Beleg::Verwaist { projekt },
                _ => Beleg::Unlesbar("unbekannter Status".into()),
            }
        }
        Err(e) => Beleg::Unlesbar(e),
    }
}

enum Quelle<'a> {
    Datei(&'a Path),
    Geladen(&'a str),
}

struct Erwaehnungen {
    gesucht: HashSet<String>,
    /// Schlüssel eines Ordnerkandidaten → sein Ordner. Was darin steht (Beleg, Manifest),
    /// nennt sich selbst und ist keine Übernahme.
    eigene: HashMap<String, PathBuf>,
    stellen: HashMap<String, Vec<String>>,
}

impl Erwaehnungen {
    fn neu(gesucht: HashSet<String>, eigene: HashMap<String, PathBuf>) -> Self {
        Self {
            gesucht,
            eigene,
            stellen: HashMap::new(),
        }
    }

    fn melde(&mut self, schluessel: String, quelle: &Quelle<'_>) {
        if !self.gesucht.contains(&schluessel) {
            return;
        }
        if let Quelle::Datei(datei) = quelle
            && self
                .eigene
                .get(&schluessel)
                .is_some_and(|eigen| datei.starts_with(eigen))
        {
            return;
        }
        let wo = match quelle {
            Quelle::Datei(datei) => format!("genannt in {}", datei.display()),
            Quelle::Geladen(wo) => format!("geladen in {wo}"),
        };
        let stellen = self.stellen.entry(schluessel).or_default();
        if stellen.len() < FUNDSTELLEN_MAX && !stellen.contains(&wo) {
            stellen.push(wo);
        }
    }
}

/// Zerlegt Text in Wörter aus `[A-Za-z0-9_-]` und meldet jeden Schlüssel der fünf Namensräume,
/// der darin steht — gleich, ob der Pfad absolut, relativ oder in JSON mit doppeltem
/// Backslash geschrieben ist. Eine Erwähnung zählt, auch wo sie nur Teil einer Kennung ist:
/// Lieber eine Datei behalten als eine genutzte löschen.
#[derive(Default)]
struct Zerleger {
    wort: Vec<u8>,
}

impl Zerleger {
    fn fuettere(&mut self, bytes: &[u8], melde: &mut dyn FnMut(String)) {
        for &b in bytes {
            if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' {
                self.wort.push(b.to_ascii_lowercase());
                if self.wort.len() >= WORT_MAX {
                    schluessel_im_wort(&self.wort, &mut *melde);
                    let weg = self.wort.len() - UEBERLAPPUNG;
                    self.wort.copy_within(weg.., 0);
                    self.wort.truncate(UEBERLAPPUNG);
                }
            } else {
                self.abschliessen(&mut *melde);
            }
        }
    }

    fn abschliessen(&mut self, melde: &mut dyn FnMut(String)) {
        if !self.wort.is_empty() {
            schluessel_im_wort(&self.wort, melde);
            self.wort.clear();
        }
    }
}

fn schluessel_im_wort(wort: &[u8], melde: &mut dyn FnMut(String)) {
    // Jeder Schlüssel trägt einen Bindestrich; kürzere Wörter tragen keinen.
    if wort.len() < 5 || !wort.contains(&b'-') {
        return;
    }
    for (praefix, laenge) in [(&b"freeze-"[..], 32), (&b"transfer-"[..], 32)] {
        for pos in stellen(wort, praefix) {
            let start = pos + praefix.len();
            if wort.len() >= start + laenge
                && wort[start..start + laenge]
                    .iter()
                    .all(u8::is_ascii_hexdigit)
            {
                melde(text(&wort[pos..start + laenge]));
            }
        }
    }
    let vorsatz = b"umkehr-";
    for pos in stellen(wort, vorsatz) {
        let ab = pos + vorsatz.len();
        if let Some(laenge) = drei_zahlen(&wort[ab..]) {
            melde(text(&wort[pos..ab + laenge]));
        }
    }
    for pos in stellen(wort, b"vorschau-") {
        if wort.len() > pos + 9 {
            melde(text(&wort[pos..]));
        }
    }
    for ziel in crate::analyze::umx::model::TARGETS {
        let z = ziel.as_bytes();
        for pos in stellen(wort, z) {
            let start = pos + z.len() + 1;
            if wort.get(pos + z.len()) == Some(&b'-')
                && wort.len() >= start + 16
                && wort[start..start + 16].iter().all(u8::is_ascii_hexdigit)
            {
                melde(text(&wort[pos..start + 16]));
            }
        }
    }
}

fn stellen<'a>(wort: &'a [u8], muster: &'a [u8]) -> impl Iterator<Item = usize> + 'a {
    (0..wort.len()).filter(move |&i| wort[i..].starts_with(muster))
}

/// Länge von `<zahl>-<zahl>-<zahl>` am Anfang; was danach kommt, gehört nicht dazu.
fn drei_zahlen(rest: &[u8]) -> Option<usize> {
    let mut i = 0;
    for gruppe in 0..3 {
        if gruppe > 0 {
            if rest.get(i) != Some(&b'-') {
                return None;
            }
            i += 1;
        }
        let start = i;
        while rest.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        if i == start {
            return None;
        }
    }
    Some(i)
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Dateien, die Pfade tragen: alles mit `.json` im Namen. Sperrdateien (`.lock`) sind leer und
/// während eines Schreibens exklusiv gehalten; sie zu öffnen, hiesse den Schreiber zu stören.
fn ist_referenzdatei(name: &str) -> bool {
    let klein = name.to_ascii_lowercase();
    klein.contains(".json") && !klein.ends_with(".lock")
}

fn scanne_datei(
    pfad: &Path,
    erwaehnungen: &mut Erwaehnungen,
    puffer: &mut [u8],
    abbruch: &mut dyn FnMut() -> bool,
) -> Result<(), String> {
    let mut datei = match std::fs::File::open(pfad) {
        Ok(datei) => datei,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("{}: {e}", pfad.display())),
    };
    let quelle = Quelle::Datei(pfad);
    let mut zerleger = Zerleger::default();
    loop {
        if abbruch() {
            return Err(ABGEBROCHEN.into());
        }
        let n = match datei.read(puffer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("{}: {e}", pfad.display())),
        };
        zerleger.fuettere(&puffer[..n], &mut |s| erwaehnungen.melde(s, &quelle));
    }
    zerleger.abschliessen(&mut |s| erwaehnungen.melde(s, &quelle));
    Ok(())
}

#[derive(Default)]
struct Scanstand {
    dateien: usize,
    eintraege: usize,
}

/// Liest jede Referenzdatei unter `wurzel`, ohne Verknüpfungen zu folgen.
fn scanne_baum(
    wurzel: &Path,
    erwaehnungen: &mut Erwaehnungen,
    puffer: &mut [u8],
    stand: &mut Scanstand,
    abbruch: &mut dyn FnMut() -> bool,
) -> Result<(), String> {
    let mut stapel = vec![(wurzel.to_path_buf(), 0usize)];
    while let Some((ordner, tiefe)) = stapel.pop() {
        let liste = match std::fs::read_dir(&ordner) {
            Ok(liste) => liste,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("{}: {e}", ordner.display())),
        };
        for eintrag in liste {
            if abbruch() {
                return Err(ABGEBROCHEN.into());
            }
            let eintrag = eintrag.map_err(|e| format!("{}: {e}", ordner.display()))?;
            stand.eintraege += 1;
            if stand.eintraege > EINTRAEGE_MAX {
                return Err(format!(
                    "mehr als {EINTRAEGE_MAX} Einträge unter {}",
                    wurzel.display()
                ));
            }
            let pfad = eintrag.path();
            let typ = eintrag
                .file_type()
                .map_err(|e| format!("{}: {e}", pfad.display()))?;
            if typ.is_dir() {
                if tiefe >= TIEFE_MAX {
                    return Err(format!(
                        "{} liegt tiefer als {TIEFE_MAX} Ebenen",
                        pfad.display()
                    ));
                }
                stapel.push((pfad, tiefe + 1));
            } else if typ.is_file() && ist_referenzdatei(&eintrag.file_name().to_string_lossy()) {
                scanne_datei(&pfad, erwaehnungen, puffer, &mut *abbruch)?;
                stand.dateien += 1;
            }
        }
    }
    Ok(())
}

/// Ob irgendeine Datei mit `.json` im Namen direkt in `ordner` den Schlüssel nennt.
///
/// Nennt keine Projektdatei das Ergebnis, darf der Auftrag es entfernen.
pub(in crate::server) fn ordner_erwaehnt(ordner: &Path, schluessel: &str) -> Result<bool, String> {
    let schluessel = schluessel.to_ascii_lowercase();
    let mut erwaehnungen = Erwaehnungen::neu(HashSet::from([schluessel.clone()]), HashMap::new());
    let liste = match std::fs::read_dir(ordner) {
        Ok(liste) => liste,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(format!("{}: {e}", ordner.display())),
    };
    let mut puffer = vec![0u8; LESEPUFFER];
    for eintrag in liste {
        let eintrag = eintrag.map_err(|e| format!("{}: {e}", ordner.display()))?;
        let pfad = eintrag.path();
        let typ = eintrag
            .file_type()
            .map_err(|e| format!("{}: {e}", pfad.display()))?;
        if typ.is_file() && ist_referenzdatei(&eintrag.file_name().to_string_lossy()) {
            scanne_datei(&pfad, &mut erwaehnungen, &mut puffer, &mut || false)?;
        }
    }
    Ok(erwaehnungen.stellen.contains_key(&schluessel))
}

/// Projekte im Projektordner, die einen Rückgängig-Verlauf haben.
fn offene_verlaeufe(
    projekte: &Path,
    verlauf: &dyn Fn(&str) -> usize,
    verlauf_namen: &dyn Fn() -> Vec<String>,
) -> Result<Vec<String>, String> {
    let mut namen = verlauf_namen();
    let liste = match std::fs::read_dir(projekte) {
        Ok(liste) => liste,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(namen),
        Err(e) => return Err(format!("{}: {e}", projekte.display())),
    };
    for eintrag in liste {
        let eintrag = eintrag.map_err(|e| format!("{}: {e}", projekte.display()))?;
        let datei = eintrag.file_name().to_string_lossy().into_owned();
        let Some(name) = datei
            .strip_suffix(".projekt.json.previous")
            .or_else(|| datei.strip_suffix(".projekt.json"))
        else {
            continue;
        };
        if !namen.iter().any(|n| n == name) && verlauf(name) > 0 {
            namen.push(name.to_string());
        }
    }
    namen.sort();
    Ok(namen)
}

/// Ob ein Rückgängig-Verlauf die Datei halten kann. Er nennt seine Dateien nicht — darum grob:
/// jeder offene Verlauf hält Ergebnisse aller fünf Arten.
fn verlaufsgrund(
    k: &Kandidat,
    offene: &Result<Vec<String>, String>,
    verlauf: &dyn Fn(&str) -> usize,
) -> Option<String> {
    if k.art == Art::Umkehr && !k.mit_ergebnis {
        return None;
    }
    let offene = match offene {
        Ok(offene) => offene,
        Err(e) => return Some(format!("Rückgängig-Verlauf nicht prüfbar: {e}")),
    };
    if k.art == Art::Umkehr
        && let Some(ziel) = &k.zielprojekt
    {
        // Variantennamen beginnen mit höchstens 38 Zeichen des Ursprungs (`favoriten.rs`).
        let stamm = ziel.get(..ziel.len().min(38)).unwrap_or(ziel).trim_end();
        let mut betroffen: Vec<&str> = Vec::new();
        if verlauf(ziel.as_str()) > 0 {
            betroffen.push(ziel.as_str());
        }
        betroffen.extend(
            offene.iter().map(String::as_str).filter(|n| {
                *n != ziel.as_str() && n.starts_with(stamm) && n.contains(" Variante ")
            }),
        );
        if !betroffen.is_empty() {
            return Some(format!(
                "Rückgängig-Verlauf von {} kann die Datei halten; nach einem Neustart der Engine erneut prüfen",
                betroffen.join(", ")
            ));
        }
    }
    (!offene.is_empty()).then(|| {
        format!(
            "Rückgängig-Verlauf offen in {}; er nennt seine Dateien nicht. Nach einem Neustart der Engine erneut prüfen",
            offene.join(", ")
        )
    })
}

#[derive(Default, Clone, Copy)]
struct Summe {
    eintraege: usize,
    bytes: u64,
    nie: usize,
    nie_bytes: u64,
    geloescht: usize,
    geloescht_bytes: u64,
}

/// Der eigentliche Lauf: erfassen, Bezüge prüfen, bewerten, auf Wunsch löschen, berichten.
fn aufraeumen(lauf: &Lauf<'_>, abbruch: &mut dyn FnMut() -> bool) -> Result<Value, String> {
    let sammlung = sammle(lauf.orte, &mut *abbruch)?;
    let gesucht: HashSet<String> = sammlung
        .kandidaten
        .iter()
        .map(|k| k.schluessel.clone())
        .collect();
    let eigene: HashMap<String, PathBuf> = sammlung
        .kandidaten
        .iter()
        .filter(|k| matches!(k.art, Art::Umkehr | Art::Vorschau))
        .map(|k| (k.schluessel.clone(), k.pfad.clone()))
        .collect();
    let mut erwaehnungen = Erwaehnungen::neu(gesucht, eigene);
    let mut puffer = vec![0u8; LESEPUFFER];
    let mut stand = Scanstand::default();
    let unvollstaendig = scanne_baum(
        &lauf.orte.daten,
        &mut erwaehnungen,
        &mut puffer,
        &mut stand,
        &mut *abbruch,
    )
    .err();
    for (wo, pfad) in lauf.geladen {
        let quelle = Quelle::Geladen(wo);
        let pfadtext = pfad.to_string_lossy();
        let mut zerleger = Zerleger::default();
        zerleger.fuettere(pfadtext.as_bytes(), &mut |s| erwaehnungen.melde(s, &quelle));
        zerleger.abschliessen(&mut |s| erwaehnungen.melde(s, &quelle));
    }
    let offene = offene_verlaeufe(&lauf.orte.projekte, lauf.verlauf, lauf.verlauf_namen);
    let jetzt = SystemTime::now();
    let mut abgebrochen = unvollstaendig.as_deref() == Some(ABGEBROCHEN);
    let mut summen = [Summe::default(); 5];
    let mut eintraege = Vec::with_capacity(sammlung.kandidaten.len());
    for k in &sammlung.kandidaten {
        let mut gruende = k.hindernisse.clone();
        let alter = k
            .juengste
            .map(|t| jetzt.duration_since(t).unwrap_or(Duration::ZERO));
        if alter.is_none_or(|a| a < lauf.mindestalter) {
            gruende.push(format!(
                "jünger als {} s; kann gerade entstehen oder übernommen werden",
                lauf.mindestalter.as_secs()
            ));
        }
        if let Some(stellen) = erwaehnungen.stellen.get(&k.schluessel) {
            gruende.extend(stellen.iter().cloned());
        }
        if let Some(grund) = verlaufsgrund(k, &offene, lauf.verlauf) {
            gruende.push(grund);
        }
        if let Some(grund) = &unvollstaendig {
            gruende.push(format!("Referenzprüfung unvollständig: {grund}"));
        }
        let summe = &mut summen[k.art.index()];
        summe.eintraege += 1;
        summe.bytes += k.bytes;
        let urteil = if !gruende.is_empty() {
            "bleibt"
        } else {
            summe.nie += 1;
            summe.nie_bytes += k.bytes;
            if !lauf.ausfuehren {
                "nieUebernommen"
            } else if abgebrochen || abbruch() {
                abgebrochen = true;
                gruende.push(ABGEBROCHEN.into());
                "bleibt"
            } else {
                match loeschen(k) {
                    Ok(()) => {
                        summe.geloescht += 1;
                        summe.geloescht_bytes += k.bytes;
                        "geloescht"
                    }
                    Err(e) => {
                        gruende.push(e);
                        "nichtGeloescht"
                    }
                }
            }
        };
        eintraege.push(json!({
            "art": k.art.name(),
            "pfad": k.pfad.display().to_string(),
            "bytes": k.bytes,
            "alterS": alter.map(|a| a.as_secs()),
            "urteil": urteil,
            "gruende": gruende,
        }));
    }
    let mut arten = serde_json::Map::new();
    for art in Art::ALLE {
        let s = summen[art.index()];
        let ueber = s.eintraege > RICHTGRENZE_EINTRAEGE || s.bytes > RICHTGRENZE_BYTES;
        let hinweis = ueber.then(|| {
            format!(
                "Bestand {} Einträge, {} MiB: über der Richtgrenze von {RICHTGRENZE_EINTRAEGE} Einträgen oder {} MiB. Davon nie übernommen: {} ({} MiB). Die Grenze wird nur gemeldet; gelöscht wird ausschließlich nie Übernommenes und nur mit ausfuehren=true.",
                s.eintraege,
                s.bytes.div_ceil(1024 * 1024),
                RICHTGRENZE_BYTES / (1024 * 1024),
                s.nie,
                s.nie_bytes.div_ceil(1024 * 1024)
            )
        });
        arten.insert(
            art.name().into(),
            json!({
                "ort": art.ort(lauf.orte).display().to_string(),
                "muster": art.muster(),
                "erzeuger": art.erzeuger(),
                "eintraege": s.eintraege,
                "bytes": s.bytes,
                "nieUebernommen": s.nie,
                "nieUebernommenBytes": s.nie_bytes,
                "geloescht": s.geloescht,
                "geloeschtBytes": s.geloescht_bytes,
                "richtgrenze": {
                    "eintraege": RICHTGRENZE_EINTRAEGE,
                    "bytes": RICHTGRENZE_BYTES,
                    "eintragPcmMaxBytes": art.eintrag_pcm_max_bytes(),
                    "wirkung": "nurGemeldet",
                },
                "ueberRichtgrenze": ueber,
                "hinweis": hinweis,
            }),
        );
    }
    let geloescht: usize = summen.iter().map(|s| s.geloescht).sum();
    let geloescht_bytes: u64 = summen.iter().map(|s| s.geloescht_bytes).sum();
    let offene_verlaeufe = match &offene {
        Ok(namen) => json!(namen),
        Err(e) => json!(e),
    };
    Ok(json!({
        "schema": SCHEMA,
        "ausfuehren": lauf.ausfuehren,
        "mindestalterS": lauf.mindestalter.as_secs(),
        "abgebrochen": abgebrochen,
        "arten": arten,
        "eintraege": eintraege,
        "geloescht": geloescht,
        "geloeschtBytes": geloescht_bytes,
        "weitereKandidaten": sammlung.weitere,
        "referenzpruefung": {
            "wurzel": lauf.orte.daten.display().to_string(),
            "dateien": stand.dateien,
            "eintraege": stand.eintraege,
            "unvollstaendig": unvollstaendig,
        },
        "geladen": lauf.geladen.len(),
        "offeneVerlaeufe": offene_verlaeufe,
        "hinweise": sammlung.hinweise,
        "grenzen": GRENZEN,
    }))
}

/// Löscht einen Kandidaten, nachdem er unmittelbar davor noch einmal geprüft ist.
fn loeschen(k: &Kandidat) -> Result<(), String> {
    let meta = k
        .pfad
        .symlink_metadata()
        .map_err(|e| format!("{}: {e}", k.pfad.display()))?;
    match k.art {
        Art::Umkehr | Art::Vorschau => {
            if !meta.is_dir() {
                return Err(format!("{}: kein Ordner mehr", k.pfad.display()));
            }
            let bekannt: &[&str] = if k.art == Art::Umkehr {
                &UMKEHR_DATEIEN
            } else {
                &VORSCHAU_DATEIEN
            };
            let inhalt = ordnerinhalt(&k.pfad, bekannt)?;
            if let Some(fremd) = inhalt.fremd.first() {
                return Err(format!("inzwischen fremder Eintrag im Ordner ({fremd})"));
            }
            if k.art == Art::Umkehr
                && matches!(
                    lies_beleg(&k.pfad.join("auftrag.json")),
                    Beleg::Uebernommen { .. } | Beleg::Unlesbar(_)
                )
            {
                return Err("Beleg sagt inzwischen übernommen oder ist unlesbar".into());
            }
            dateien_loeschen(&inhalt.dateien)?;
            match std::fs::remove_dir(&k.pfad) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(format!("{}: {e}", k.pfad.display())),
            }
        }
        Art::Freeze | Art::Uebergabe | Art::Instrumente => {
            if !meta.is_file() {
                return Err(format!("{}: keine reguläre Datei mehr", k.pfad.display()));
            }
            dateien_loeschen(std::slice::from_ref(&k.pfad))?;
            zettel_entfernen(&k.pfad);
            Ok(())
        }
    }
}

/// Jeder beginnt gleich; ein fremder Text gleichen Namens bleibt liegen.
pub(super) fn zettel_entfernen(datei: &Path) {
    const ANFANG: &[u8] = "Quellenangabe zu „".as_bytes();
    let mut name = datei.as_os_str().to_owned();
    name.push(".quellen.txt");
    let zettel = PathBuf::from(name);
    let mut kopf = [0u8; ANFANG.len()];
    let eigener = std::fs::File::open(&zettel)
        .and_then(|mut f| f.read_exact(&mut kopf))
        .is_ok()
        && kopf == *ANFANG;
    if eigener {
        let _ = std::fs::remove_file(&zettel);
    }
}

/// Erst halten alle Prüfgriffe einer Gruppe zugleich: Ist eine Datei geöffnet, bleibt die
/// ganze Gruppe. Dann wird jede einzeln über einen exklusiven Griff entfernt.
fn dateien_loeschen(dateien: &[PathBuf]) -> Result<(), String> {
    let mut griffe = Vec::with_capacity(dateien.len());
    for datei in dateien {
        match pruefgriff(datei) {
            Ok(griff) => griffe.push(griff),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(griff_fehler(datei, &e)),
        }
    }
    drop(griffe);
    let mut reste = Vec::new();
    for datei in dateien {
        match entferne(datei) {
            Ok(()) => {
                if datei.symlink_metadata().is_ok() {
                    reste.push(format!("{}: Löschen nicht bestätigt", datei.display()));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => reste.push(griff_fehler(datei, &e)),
        }
    }
    if reste.is_empty() {
        Ok(())
    } else {
        Err(reste.join("; "))
    }
}

fn griff_fehler(datei: &Path, e: &std::io::Error) -> String {
    if ist_geoeffnet(e) {
        format!(
            "{}: geöffnet (Deck, Job oder anderes Programm); bleibt",
            datei.display()
        )
    } else {
        format!("{}: {e}", datei.display())
    }
}

/// Ein exklusiver Lesegriff (`dwShareMode = 0`): Er scheitert mit `ERROR_SHARING_VIOLATION`,
/// solange irgendein anderer Griff die Datei liest — auch die Lease eines Decks
/// (`FILE_SHARE_READ | FILE_SHARE_DELETE`, `quellanker.rs`). Einer Verknüpfung folgt er nicht.
#[cfg(windows)]
fn pruefgriff(datei: &Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(datei)
}

/// Auf Mac und Linux sperrt ein offener Griff niemanden aus: Die Datei verschwände, während ein Deck sie spielt. Darum geht die
/// Engine ihre eigenen Griffe durch (`/dev/fd` nennt sie auf beiden Systemen). Liest sie die Datei noch, bleibt sie.
#[cfg(unix)]
#[allow(clippy::unnecessary_cast)] // `st_dev` ist auf dem Mac 32 Bit breit, unter Linux 64.
fn pruefgriff(datei: &Path) -> std::io::Result<std::fs::File> {
    use std::os::fd::AsRawFd as _;
    use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};

    let griff = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(datei)?;
    let gesucht = griff.metadata()?;
    for eintrag in std::fs::read_dir("/dev/fd")? {
        let name = eintrag?.file_name();
        let Some(nummer) = name.to_str().and_then(|n| n.parse::<i32>().ok()) else {
            continue;
        };
        if nummer == griff.as_raw_fd() {
            continue;
        }
        let mut angaben = std::mem::MaybeUninit::<libc::stat>::uninit();
        // SAFETY: Der Zeiger zeigt auf Platz für genau diese Struktur.
        let angaben = unsafe {
            if libc::fstat(nummer, angaben.as_mut_ptr()) != 0 {
                continue;
            }
            angaben.assume_init()
        };
        if angaben.st_dev as u64 == gesucht.dev() && angaben.st_ino as u64 == gesucht.ino() {
            return Err(std::io::ErrorKind::ResourceBusy.into());
        }
    }
    Ok(griff)
}

/// Löschen über den eigenen exklusiven Griff (`FILE_FLAG_DELETE_ON_CLOSE`). Prüfen und
/// Löschen derselben Datei sind damit ein Schritt.
#[cfg(windows)]
fn entferne(datei: &Path) -> std::io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Storage::FileSystem::{
        DELETE, FILE_FLAG_DELETE_ON_CLOSE, FILE_FLAG_OPEN_REPARSE_POINT,
    };
    let griff = std::fs::OpenOptions::new()
        .access_mode(DELETE.0)
        .share_mode(0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE.0 | FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(datei)?;
    drop(griff);
    Ok(())
}

#[cfg(unix)]
fn entferne(datei: &Path) -> std::io::Result<()> {
    drop(pruefgriff(datei)?);
    std::fs::remove_file(datei)
}

#[cfg(windows)]
fn ist_geoeffnet(e: &std::io::Error) -> bool {
    e.raw_os_error() == Some(windows::Win32::Foundation::ERROR_SHARING_VIOLATION.0 as i32)
}

#[cfg(unix)]
fn ist_geoeffnet(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::ResourceBusy
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testordner::Testordner;

    const A: &str = "0123456789abcdef0123456789abcdef";
    const B: &str = "fedcba9876543210fedcba9876543210";
    const C: &str = "00112233445566778899aabbccddeeff";
    const H16: &str = "0123456789abcdef";
    const ZETTEL: &str = "Quellenangabe zu „ergebnis.wav“";

    fn zettel_zu(datei: &Path) -> PathBuf {
        PathBuf::from(format!("{}.quellen.txt", datei.display()))
    }

    fn orte(wurzel: &Path) -> Orte {
        let daten = wurzel.join("daten");
        Orte {
            abgeleitet: daten.join("schnitte").join("abgeleitet"),
            beats: daten.join("beats"),
            projekte: daten.join("projekte"),
            daten,
        }
    }

    fn lege(pfad: &Path, inhalt: &str) {
        std::fs::create_dir_all(pfad.parent().unwrap()).unwrap();
        std::fs::write(pfad, inhalt).unwrap();
    }

    fn ohne_verlauf(_: &str) -> usize {
        0
    }

    fn lauf<'a>(
        orte: &'a Orte,
        ausfuehren: bool,
        geladen: &'a [(String, PathBuf)],
        verlauf: &'a dyn Fn(&str) -> usize,
    ) -> Lauf<'a> {
        Lauf {
            orte,
            ausfuehren,
            mindestalter: Duration::ZERO,
            geladen,
            verlauf,
            verlauf_namen: &Vec::new,
        }
    }

    fn bericht(lauf: &Lauf<'_>) -> Value {
        aufraeumen(lauf, &mut || false).unwrap()
    }

    fn eintrag<'a>(bericht: &'a Value, pfad: &Path) -> Option<&'a Value> {
        let gesucht = pfad.display().to_string();
        bericht["eintraege"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["pfad"] == gesucht.as_str())
    }

    fn urteil(bericht: &Value, pfad: &Path) -> String {
        eintrag(bericht, pfad).map_or_else(
            || "fehlt".into(),
            |e| e["urteil"].as_str().unwrap().to_string(),
        )
    }

    fn gruende(bericht: &Value, pfad: &Path) -> String {
        eintrag(bericht, pfad).map_or_else(String::new, |e| e["gruende"].to_string())
    }

    /// Je Art ein nie übernommener Eintrag, genau so benannt wie vom Erzeuger. Zwei sind so alt, dass noch ihr Zettel daneben
    /// liegt; er hält das Löschen nicht auf und geht mit.
    fn fuenf_arten(o: &Orte) -> [PathBuf; 5] {
        let umkehr = o.abgeleitet.join("umkehr-11-22-0");
        lege(&umkehr.join("ergebnis.wav"), "RIFF");
        lege(&umkehr.join("ergebnis.wav.quellen.txt"), ZETTEL);
        lege(
            &umkehr.join("auftrag.json"),
            r#"{"status":"verwaist","plan":{"projekt":"Set"}}"#,
        );
        let freeze = o.beats.join(format!("Freeze-{A}.wav"));
        lege(&freeze, "RIFF");
        let uebergabe = o.uebergaben().join(format!("transfer-{B}.wav"));
        lege(&uebergabe, "RIFF");
        let vorschau = o.beats.join("vorschau-abtest");
        lege(&vorschau.join("a.wav"), "RIFF");
        lege(&vorschau.join("b.wav"), "RIFF");
        // Das Manifest nennt seine eigenen Dateien. Das ist keine Übernahme.
        let manifest = json!({"a": {"pfad": vorschau.join("a.wav").display().to_string()}});
        lege(&vorschau.join("manifest.json"), &manifest.to_string());
        let instrument = o.abgeleitet.join(format!("song-vocals-{H16}.wav"));
        lege(&instrument, "RIFF");
        lege(&zettel_zu(&instrument), ZETTEL);
        [umkehr, freeze, uebergabe, vorschau, instrument]
    }

    #[test]
    fn der_trockenlauf_loescht_nichts_der_loeschlauf_dieselben_fuenf() {
        let t = Testordner::neu("aufraeumen-trocken");
        let o = orte(&t);
        let pfade = fuenf_arten(&o);
        let trocken = bericht(&lauf(&o, false, &[], &ohne_verlauf));
        for p in &pfade {
            assert_eq!(
                urteil(&trocken, p),
                "nieUebernommen",
                "{}: {}",
                p.display(),
                gruende(&trocken, p)
            );
            assert!(
                p.exists(),
                "Trockenlauf darf nichts löschen: {}",
                p.display()
            );
        }
        assert_eq!(trocken["geloescht"], 0);
        assert_eq!(trocken["arten"]["vorschau"]["nieUebernommen"], 1);
        // Kontrolle: Derselbe Bestand mit ausfuehren — der Lauf kann löschen, der Trockenlauf tat es nicht.
        let echt = bericht(&lauf(&o, true, &[], &ohne_verlauf));
        for p in &pfade {
            assert_eq!(
                urteil(&echt, p),
                "geloescht",
                "{}: {}",
                p.display(),
                gruende(&echt, p)
            );
            assert!(!p.exists(), "{} muss weg sein", p.display());
            assert!(
                !zettel_zu(p).exists(),
                "{}: der Zettel bleibt liegen",
                p.display()
            );
        }
        assert_eq!(echt["geloescht"], 5);
    }

    /// Der eigene Zettel geht mit seiner Datei; ein fremder oder leerer Text gleichen Namens bleibt liegen.
    #[test]
    fn nur_der_eigene_zettel_geht_mit() {
        let t = Testordner::neu("aufraeumen-zettel");
        let ton = t.join("ton.wav");
        for (text, bleibt) in [(ZETTEL, false), ("Meine Notizen", true), ("", true)] {
            lege(&zettel_zu(&ton), text);
            zettel_entfernen(&ton);
            assert_eq!(zettel_zu(&ton).exists(), bleibt, "{text:?}");
        }
    }

    #[test]
    fn genutzte_bleiben_mit_grund_ungenutzte_derselben_art_gehen() {
        let t = Testordner::neu("aufraeumen-bezug");
        let o = orte(&t);
        let freeze_projekt = o.beats.join(format!("Freeze-{A}.wav"));
        let freeze_frei = o.beats.join(format!("Freeze-{B}.wav"));
        let freeze_deck = o.beats.join(format!("Freeze-{C}.wav"));
        let transfer_bibliothek = o.uebergaben().join(format!("transfer-{A}.wav"));
        let transfer_frei = o.uebergaben().join(format!("transfer-{B}.wav"));
        let instrument_muster = o.abgeleitet.join(format!("song-drums-{H16}.wav"));
        let instrument_frei = o.abgeleitet.join("song-bass-fedcba9876543210.wav");
        for p in [
            &freeze_projekt,
            &freeze_frei,
            &freeze_deck,
            &transfer_bibliothek,
            &transfer_frei,
            &instrument_muster,
            &instrument_frei,
        ] {
            lege(p, "RIFF");
        }
        let vorschau_review = o.beats.join("vorschau-mitReview");
        let vorschau_frei = o.beats.join("vorschau-ohne");
        for v in [&vorschau_review, &vorschau_frei] {
            lege(&v.join("a.wav"), "RIFF");
            lege(&v.join("b.wav"), "RIFF");
        }
        let umkehr_uebernommen = o.abgeleitet.join("umkehr-1-1-1");
        lege(&umkehr_uebernommen.join("ergebnis.wav"), "RIFF");
        lege(
            &umkehr_uebernommen.join("auftrag.json"),
            r#"{"status":"uebernommen","projekt":"Set"}"#,
        );
        let umkehr_kaputt = o.abgeleitet.join("umkehr-1-1-3");
        lege(&umkehr_kaputt.join("ergebnis.wav"), "RIFF");
        lege(&umkehr_kaputt.join("auftrag.json"), "{\"status\":\"uebern");
        let umkehr_frei = o.abgeleitet.join("umkehr-1-1-2");
        lege(&umkehr_frei.join("ergebnis.wav"), "RIFF");
        lege(
            &umkehr_frei.join("auftrag.json"),
            r#"{"status":"verwaist","plan":{"projekt":"Set"}}"#,
        );
        // Wo Bezüge wirklich stehen.
        let projekt = json!({"sources": [{"location": freeze_projekt.display().to_string()}]});
        lege(&o.projekte.join("Set.projekt.json"), &projekt.to_string());
        let vorgaenger = json!({"extensions": {"reviewRounds": [{"vorschau": {"a": {
            "pfad": vorschau_review.join("a.wav").display().to_string()}}}]}});
        lege(
            &o.projekte.join("Set.projekt.json.previous"),
            &vorgaenger.to_string(),
        );
        let bibliothek = json!({"tracks": [{"pfad": transfer_bibliothek.display().to_string()}]});
        lege(&o.daten.join("bibliothek.json"), &bibliothek.to_string());
        let muster = json!({"clipPfade": [instrument_muster.display().to_string()]});
        lege(&o.daten.join("muster.json"), &muster.to_string());
        let geladen = vec![("Deck b".to_string(), freeze_deck.clone())];
        let b = bericht(&lauf(&o, true, &geladen, &ohne_verlauf));
        for (p, wort) in [
            (&freeze_projekt, "Set.projekt.json"),
            (&freeze_deck, "geladen in Deck b"),
            (&transfer_bibliothek, "bibliothek.json"),
            (&vorschau_review, ".previous"),
            (&instrument_muster, "muster.json"),
            (&umkehr_uebernommen, "laut Beleg übernommen"),
            (&umkehr_kaputt, "Beleg unlesbar"),
        ] {
            assert_eq!(urteil(&b, p), "bleibt", "{}", p.display());
            assert!(
                gruende(&b, p).contains(wort),
                "{}: {}",
                p.display(),
                gruende(&b, p)
            );
            assert!(p.exists(), "{}", p.display());
        }
        // Kontrolle im selben Lauf: Dieselben Arten ohne Bezug gehen.
        for p in [
            &freeze_frei,
            &transfer_frei,
            &vorschau_frei,
            &instrument_frei,
            &umkehr_frei,
        ] {
            assert_eq!(
                urteil(&b, p),
                "geloescht",
                "{}: {}",
                p.display(),
                gruende(&b, p)
            );
            assert!(!p.exists(), "{}", p.display());
        }
    }

    #[test]
    fn nichts_ausserhalb_der_fuenf_namensraeume_wird_angefasst() {
        let t = Testordner::neu("aufraeumen-fremd");
        let o = orte(&t);
        let fremd = [
            o.beats.join(format!("Freeze-{}.wav", &A[..31])),
            o.beats
                .join(format!("Freeze-{}.wav", B.to_ascii_uppercase())),
            o.beats.join(format!("Freeze-{C}.wav.bak")),
            o.beats.join(format!(".Freeze-{C}.wav.4711.1.schreibt")),
            o.beats.join("meinbeat.wav"),
            o.beats.join(format!("transfer-{A}.wav")),
            o.uebergaben().join(format!("Freeze-{B}.wav")),
            o.uebergaben()
                .join(format!(".transfer-{A}.wav.4711.2.schreibt")),
            o.abgeleitet.join(format!("song-tonhoehe-{H16}.wav")),
            o.abgeleitet.join(format!("song-harmonisch-{H16}.wav")),
            o.abgeleitet.join(format!("_x-vocals-{H16}.wav")),
            o.abgeleitet.join("umkehr-abc").join("ergebnis.wav"),
            o.abgeleitet.join("umkehr-1-2").join("ergebnis.wav"),
            o.beats.join(".vorschau-x-1-2").join("a.wav"),
            o.projekte.join(format!("Freeze-{A}.wav")),
        ];
        for p in &fremd {
            lege(p, "fremd");
        }
        // Ein Ordner im Namensraum mit fremdem Inhalt bleibt ganz.
        let umkehr = o.abgeleitet.join("umkehr-1-2-3");
        lege(&umkehr.join("ergebnis.wav"), "RIFF");
        lege(&umkehr.join("notiz.txt"), "meins");
        let vorschau = o.beats.join("vorschau-x");
        lege(&vorschau.join("a.wav"), "RIFF");
        lege(&vorschau.join("c.wav"), "meins");
        // Kontrolle im selben Lauf: Ein echter Kandidat wird gelöscht.
        let echt = o.beats.join(format!("Freeze-{C}.wav"));
        lege(&echt, "RIFF");
        let b = bericht(&lauf(&o, true, &[], &ohne_verlauf));
        assert_eq!(urteil(&b, &echt), "geloescht", "{}", gruende(&b, &echt));
        assert!(!echt.exists());
        for p in &fremd {
            assert_eq!(
                std::fs::read_to_string(p).unwrap(),
                "fremd",
                "{}",
                p.display()
            );
            assert_eq!(urteil(&b, p), "fehlt", "{} ist kein Kandidat", p.display());
        }
        for (ordner, eigen, fremd) in [
            (&umkehr, "ergebnis.wav", "notiz.txt"),
            (&vorschau, "a.wav", "c.wav"),
        ] {
            assert_eq!(urteil(&b, ordner), "bleibt", "{}", ordner.display());
            assert!(gruende(&b, ordner).contains("fremder Eintrag"));
            assert_eq!(
                std::fs::read_to_string(ordner.join(fremd)).unwrap(),
                "meins"
            );
            assert!(ordner.join(eigen).exists(), "{}", ordner.display());
        }
    }

    #[test]
    fn junge_dateien_bleiben_bis_zum_mindestalter() {
        let t = Testordner::neu("aufraeumen-jung");
        let o = orte(&t);
        let freeze = o.beats.join(format!("Freeze-{A}.wav"));
        lege(&freeze, "RIFF");
        let mut l = lauf(&o, true, &[], &ohne_verlauf);
        l.mindestalter = Duration::from_secs(MINDESTALTER_VORGABE_S);
        let b = bericht(&l);
        assert_eq!(urteil(&b, &freeze), "bleibt");
        assert!(gruende(&b, &freeze).contains("jünger als 3600 s"));
        assert!(freeze.exists());
        // Kontrolle: Ohne Mindestalter geht dieselbe Datei.
        l.mindestalter = Duration::ZERO;
        assert_eq!(urteil(&bericht(&l), &freeze), "geloescht");
        assert!(!freeze.exists());
    }

    #[test]
    fn eine_von_deck_oder_job_gehaltene_datei_bleibt_bis_zum_loslassen() {
        let t = Testordner::neu("aufraeumen-gehalten");
        let o = orte(&t);
        let freeze = o.beats.join(format!("Freeze-{A}.wav"));
        lege(&freeze, "RIFF-Inhalt");
        // Dieselbe Lease, die ein Deck oder ein Job hält (FILE_SHARE_READ | FILE_SHARE_DELETE).
        let haltung =
            crate::ressourcen::quellanker::Quellenhaltung::nehmen(&freeze, &mut || false).unwrap();
        let l = lauf(&o, true, &[], &ohne_verlauf);
        let b = bericht(&l);
        assert_eq!(
            urteil(&b, &freeze),
            "nichtGeloescht",
            "{}",
            gruende(&b, &freeze)
        );
        assert!(gruende(&b, &freeze).contains("geöffnet"));
        assert!(freeze.exists());
        drop(haltung);
        // Kontrolle: losgelassen, wird dieselbe Datei gelöscht.
        assert_eq!(urteil(&bericht(&l), &freeze), "geloescht");
        assert!(!freeze.exists());
    }

    #[test]
    fn ein_offener_verlauf_haelt_auch_dateien_anderer_projekte() {
        let t = Testordner::neu("aufraeumen-verlauf");
        let o = orte(&t);
        lege(&o.projekte.join("Offen.projekt.json"), "{}");
        lege(&o.projekte.join("Ruhig.projekt.json"), "{}");
        let freeze = o.beats.join(format!("Freeze-{A}.wav"));
        lege(&freeze, "RIFF");
        let umkehr_offen = o.abgeleitet.join("umkehr-2-2-1");
        lege(&umkehr_offen.join("ergebnis.wav"), "RIFF");
        lege(
            &umkehr_offen.join("auftrag.json"),
            r#"{"status":"verwaist","plan":{"projekt":"Offen"}}"#,
        );
        let umkehr_ruhig = o.abgeleitet.join("umkehr-2-2-2");
        lege(&umkehr_ruhig.join("ergebnis.wav"), "RIFF");
        lege(
            &umkehr_ruhig.join("auftrag.json"),
            r#"{"status":"verwaist","plan":{"projekt":"Ruhig"}}"#,
        );
        let umkehr_ohne_ergebnis = o.abgeleitet.join("umkehr-2-2-3");
        lege(&umkehr_ohne_ergebnis.join("unvollstaendig.wav"), "RIFF");
        lege(
            &umkehr_ohne_ergebnis.join("auftrag.json"),
            r#"{"status":"verwaist","plan":{"projekt":"Offen"}}"#,
        );
        let verlauf = |name: &str| usize::from(name == "Offen") * 2;
        let b = bericht(&lauf(&o, true, &[], &verlauf));
        assert_eq!(b["offeneVerlaeufe"], json!(["Offen"]));
        assert_eq!(urteil(&b, &freeze), "bleibt");
        assert!(gruende(&b, &freeze).contains("Offen"));
        assert_eq!(urteil(&b, &umkehr_offen), "bleibt");
        assert!(gruende(&b, &umkehr_offen).contains("Offen"));
        assert_eq!(
            urteil(&b, &umkehr_ruhig),
            "bleibt",
            "{}",
            gruende(&b, &umkehr_ruhig)
        );
        assert_eq!(
            urteil(&b, &umkehr_ohne_ergebnis),
            "geloescht",
            "{}",
            gruende(&b, &umkehr_ohne_ergebnis)
        );
        let b = bericht(&lauf(&o, true, &[], &ohne_verlauf));
        assert_eq!(urteil(&b, &freeze), "geloescht");
        assert_eq!(urteil(&b, &umkehr_offen), "geloescht");
        assert_eq!(urteil(&b, &umkehr_ruhig), "geloescht");
    }

    #[test]
    fn verlauf_ohne_projektdatei_haelt_das_ergebnis() {
        let t = Testordner::neu("aufraeumen-verlauf-ohne-datei");
        let o = orte(&t);
        let freeze = o.beats.join(format!("Freeze-{A}.wav"));
        lege(&freeze, "RIFF");
        let namen = || vec!["NichtMehrAufPlatte".to_string()];
        let mut l = lauf(&o, true, &[], &ohne_verlauf);
        l.verlauf_namen = &namen;
        let b = bericht(&l);
        assert_eq!(urteil(&b, &freeze), "bleibt");
        assert!(freeze.exists());
        assert_eq!(b["offeneVerlaeufe"], json!(["NichtMehrAufPlatte"]));
        l.verlauf_namen = &Vec::new;
        assert_eq!(urteil(&bericht(&l), &freeze), "geloescht");
        assert!(!freeze.exists());
    }

    #[test]
    fn die_richtgrenze_wird_gemeldet_und_nie_erzwungen() {
        let t = Testordner::neu("aufraeumen-grenze");
        let o = orte(&t);
        let dateien: Vec<PathBuf> = (0..=RICHTGRENZE_EINTRAEGE)
            .map(|n| o.beats.join(format!("Freeze-{n:032x}.wav")))
            .collect();
        for p in &dateien {
            lege(p, "RIFF");
        }
        // Alle sind genannt: Über der Grenze wird trotzdem nichts gelöscht.
        let liste: Vec<String> = dateien.iter().map(|p| p.display().to_string()).collect();
        lege(
            &o.projekte.join("Viel.projekt.json"),
            &json!({ "pfade": liste }).to_string(),
        );
        let b = bericht(&lauf(&o, true, &[], &ohne_verlauf));
        let freeze = &b["arten"]["freeze"];
        assert_eq!(freeze["eintraege"], RICHTGRENZE_EINTRAEGE + 1);
        assert_eq!(freeze["ueberRichtgrenze"], json!(true));
        assert!(freeze["hinweis"].is_string());
        assert_eq!(freeze["richtgrenze"]["wirkung"], "nurGemeldet");
        assert_eq!(b["geloescht"], 0);
        assert!(dateien.iter().all(|p| p.exists()));
        // Kontrolle: eine weniger, und die Meldung verschwindet.
        std::fs::remove_file(&dateien[0]).unwrap();
        let b = bericht(&lauf(&o, false, &[], &ohne_verlauf));
        let freeze = &b["arten"]["freeze"];
        assert_eq!(freeze["eintraege"], RICHTGRENZE_EINTRAEGE);
        assert_eq!(freeze["ueberRichtgrenze"], json!(false));
        assert!(freeze["hinweis"].is_null());
    }

    fn schluessel_in(text: &[u8], stueck: usize) -> Vec<String> {
        let mut gefunden = Vec::new();
        let mut zerleger = Zerleger::default();
        for teil in text.chunks(stueck) {
            zerleger.fuettere(teil, &mut |s| gefunden.push(s));
        }
        zerleger.abschliessen(&mut |s| gefunden.push(s));
        gefunden
    }

    #[test]
    fn der_zerleger_findet_schluessel_ueber_stueck_und_wortgrenzen() {
        let json_pfad = format!(r#""location":"C:\\daten\\beats\\Freeze-{A}.wav""#);
        assert_eq!(
            schluessel_in(json_pfad.as_bytes(), 1),
            vec![format!("freeze-{A}")]
        );
        // Ein überlanges Wort wird mit Überlappung zerlegt; der Schlüssel an seinem Ende bleibt.
        let lang = format!("{}transfer-{B}", "x".repeat(WORT_MAX + 77));
        assert!(schluessel_in(lang.as_bytes(), 1000).contains(&format!("transfer-{B}")));
        let alle =
            format!("umkehr-12-345-6/ergebnis.wav vorschau-AbC_1/a.wav song-other-{H16}.wav");
        assert_eq!(
            schluessel_in(alle.as_bytes(), 7),
            vec![
                "umkehr-12-345-6".to_string(),
                "vorschau-abc_1".to_string(),
                format!("other-{H16}")
            ]
        );
        // Kontrolle: knapp daneben ist kein Schlüssel.
        let daneben = format!(
            "Freeze-{} umkehr-1-2 vorschau- song-other-{}.wav",
            &A[..31],
            &H16[..15]
        );
        let gefunden = schluessel_in(daneben.as_bytes(), 3);
        assert!(gefunden.is_empty(), "{gefunden:?}");
    }

    #[test]
    fn ordner_erwaehnt_liest_projekte_und_vorgaenger_nicht_sperrdateien() {
        let t = Testordner::neu("aufraeumen-erwaehnt");
        let ordner = t.join("projekte");
        lege(
            &ordner.join("A.projekt.json"),
            r#"{"location":"x\\umkehr-5-6-7\\ergebnis.wav"}"#,
        );
        lege(&ordner.join("B.projekt.json.lock"), "umkehr-8-9-10");
        assert_eq!(ordner_erwaehnt(&ordner, "umkehr-5-6-7"), Ok(true));
        assert_eq!(
            ordner_erwaehnt(&ordner, "umkehr-8-9-10"),
            Ok(false),
            "Sperrdateien tragen keine Bezüge"
        );
        // Kontrolle: Derselbe Text in einem Vorgänger zählt.
        lege(&ordner.join("B.projekt.json.previous"), "umkehr-8-9-10");
        assert_eq!(ordner_erwaehnt(&ordner, "umkehr-8-9-10"), Ok(true));
        assert_eq!(ordner_erwaehnt(&t.join("fehlt"), "umkehr-5-6-7"), Ok(false));
    }

    #[test]
    fn decks_melden_ihre_pfade_als_geladen() {
        let (state, _lesegriff) = super::super::ws::tests::zustand_mit_ring(32);
        let pfad = format!("C:\\daten\\beats\\uebergaben\\transfer-{A}.wav");
        let vorher = geladene_pfade(&state);
        assert!(
            !vorher.iter().any(|(_, p)| p == Path::new(&pfad)),
            "Kontrolle: vor dem Laden nicht da"
        );
        state.setze_deck_pfad(DeckId::B, Some(pfad.clone()));
        let geladen = geladene_pfade(&state);
        assert!(
            geladen
                .iter()
                .any(|(wo, p)| wo.starts_with("Deck ") && p == Path::new(&pfad)),
            "{geladen:?}"
        );
    }

    #[tokio::test]
    async fn die_route_loescht_nie_ohne_ausdrueckliches_post() {
        let (state, _lesegriff) = super::super::ws::tests::zustand_mit_ring(32);
        let anfrage = |token: &str, ausfuehren: Option<bool>, mindestalter_s: Option<u64>| {
            Query(Anfrage {
                token: token.into(),
                ausfuehren,
                mindestalter_s,
            })
        };
        let token = state.token.clone();
        let falsch = trockenlauf(State(Arc::clone(&state)), anfrage("falsch", None, None)).await;
        assert_eq!(falsch.status(), StatusCode::NOT_FOUND);
        let falsch = loeschlauf(
            State(Arc::clone(&state)),
            anfrage("falsch", Some(true), None),
        )
        .await;
        assert_eq!(falsch.status(), StatusCode::NOT_FOUND);
        let get_loescht =
            trockenlauf(State(Arc::clone(&state)), anfrage(&token, Some(true), None)).await;
        assert_eq!(get_loescht.status(), StatusCode::BAD_REQUEST);
        let zu_jung = loeschlauf(
            State(Arc::clone(&state)),
            anfrage(&token, Some(true), Some(MINDESTALTER_MIN_S - 1)),
        )
        .await;
        assert_eq!(zu_jung.status(), StatusCode::BAD_REQUEST);
    }
}
