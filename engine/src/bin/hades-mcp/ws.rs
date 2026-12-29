//! Der Live-Draht: eine dauerhafte WebSocket-Verbindung zur Engine.
//!
//! Bis hierher sprach der Adapter nur HTTP, und HTTP kennt weder Decks noch Mixer
//! noch Bibliothek: Der Live-Zustand (`status`, zehnmal je Sekunde) und jeder
//! Befehl, der Ton macht, laufen über den WebSocket der Oberfläche (`GET /ws`).
//!
//! Die drei Schranken der Engine (`pruefe_herkunft` in server/ws.rs), alle
//! drei von jedem lokalen Prozess zu erfüllen:
//!
//! 1. `Origin: http://<Adresse>` — genau die Anschrift der Engine; ein
//!    fehlender Origin gilt als Verstoss.
//! 2. `Host: <Adresse>` — setzt `tungstenite` aus der Anschrift selbst.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};
use tungstenite::http::Uri;
use tungstenite::{ClientRequestBuilder, Error as WsFehler, HandshakeError, Message, WebSocket};

use crate::http::{MotorFehler, Zugang, url_kodieren, verbinde};
use crate::momente::Gedaechtnis;
use crate::schloss;
use crate::verlauf::{Journal, Sparte};

/// Die Protokollversion, die dieser Adapter spricht (`PROTOCOL_VERSION` in
/// server/protocol.rs). Eine Engine mit anderer Zahl wird benannt, nicht
/// bedient.
pub const PROTOKOLL: u32 = 5;

/// So viele Kanäle führt die Engine höchstens (`MAX_KANAELE`).
pub const MAX_KANAELE: usize = 16;

const LESE_TAKT: Duration = Duration::from_millis(5);

/// Wie viele Rahmen der Faden höchstens lesen darf, bevor er wieder nach
/// Befehlen sieht.
const LESE_SCHUB: usize = 64;

/// Das Zeitlimit für den Handschlag (Schreiben und Lesen); danach läuft der
/// Socket nicht blockierend.
const SCHREIB_FRIST: Duration = Duration::from_secs(5);
const HANDSCHLAG_FRIST: Duration = Duration::from_secs(5);
const VERBINDEN_FRIST: Duration = Duration::from_secs(3);
const WARTE_ANFANG: Duration = Duration::from_millis(100);
const WARTE_HOECHSTENS: Duration = Duration::from_secs(5);

/// Kommt so lange gar nichts von der Engine (sie schickt alle 100 ms einen
/// Statusbericht), gilt die Verbindung als tot und wird erneuert.
const STATUS_STILLE: Duration = Duration::from_secs(5);

/// Wie lange ein Schritt eines Werkzeugrufs (ein `bild`, ein `befehl`, ein `warte`)
/// auf eine noch nicht stehende Verbindung wartet, bevor er sagt, dass keine da ist.
/// Ein Ruf besteht oft aus mehreren Schritten: Fehlt die Engine von Anfang an, endet
/// er nach der ersten Frist; reisst die Verbindung mitten im Ruf, kann jeder weitere
/// Schritt von neuem bis zu so lange warten.
const BEREIT_FRIST: Duration = Duration::from_millis(1500);

// ── Was der Draht liefert ─────────────────────────────────────────────────

/// Das `hello`, mit dem die Engine jede Verbindung beginnt.
#[derive(Debug, Clone)]
pub struct Hello {
    pub protokoll: u32,
    pub engine_version: String,
    /// Die Nummer dieser Verbindung bei der Engine (nicht die des Adapters
    /// gegenüber dem Host).
    pub sitzung: u32,
    pub max_kanaele: u32,
    /// Ob die Engine ihre Ausgabe nullt (`HADES_STUMM=1`): Dann hört niemand
    /// etwas, und Pegel und Positionen sind das einzige Zeichen von Leben.
    pub stumm: bool,
    pub audio_fehler: Option<String>,
}

/// Was der Statusstrom zuletzt gemeldet hat — eine Kopie, die ein Werkzeug in
/// Ruhe lesen kann.
#[derive(Debug, Clone)]
pub struct Bild {
    pub hello: Hello,
    /// Der letzte `status`-Bericht, wie die Engine ihn schickte.
    pub status: Value,
    /// Der wievielte Bericht das ist (wächst über Verbindungen hinweg).
    pub status_nr: u64,
    /// Mehr als zwei Sekunden heisst: Die Engine hängt, oder die Verbindung stirbt
    /// gerade.
    pub alter: Duration,
    /// Der Spiegel der Regler (`einstellungen.mischung`), sobald er da ist.
    pub mischung: Option<Value>,
    /// Der wievielte Stand das ist.
    pub mischung_nr: u64,
    /// Je Deck die zuletzt gemeldeten Trackangaben (`trackLoaded.track`).
    pub tracks: Vec<Option<Value>>,
    /// Die wievielte Verbindung zur Engine das ist: wächst mit jedem `hello`, also nach
    /// jedem Abriss und nach jedem Neustart der Engine. Wer sich etwas über die
    /// laufende Engine merkt („diese Aufnahme habe ich gestartet“), merkt sich diese
    /// Nummer dazu. Die Sitzungsnummer der Engine (`hello.sitzung`) taugt dafür nicht:
    /// Eine frisch gestartete Engine zählt wieder ab 1.
    pub verbindung: u64,
    /// Die letzte Antwort `einstellungen` ohne den Spiegel und ohne die Gerätelisten:
    /// Ausgabegerät, Cue-, Booth- und Mikrofonweg, Latenzen. Die Engine schickt sie nur
    /// dem, der `getSettings` fragt.
    pub einstellungen: Option<Value>,
    /// Je Adresse der letzte bestätigte Stand einer kanonischen Zeitlinie
    /// (`seqZeitlinie`, die grösste `transportRevision` gewinnt).
    pub zeitlinien: Vec<Value>,
}

/// Bestaetigter eigener Export. Nummern gelten nur innerhalb dieser
/// Verbindungsepoche; nach einem Engine-Neustart koennen sie wiederkehren.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportBezug {
    pub export_id: u64,
    pub art: String,
    pub sitzung: u32,
    pub auftrag: u32,
    pub verbindung: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeitungsFehler {
    /// Der Text ist ein ganzer Satz, der die Adresse nennt.
    Getrennt(String),
    Frist,
    Abgerissen,
    /// Die Engine spricht ein anderes Protokoll.
    Protokoll(u32),
}

impl LeitungsFehler {
    /// Der ganze Satz für das Modell.
    pub fn satz(&self) -> String {
        match self {
            Self::Getrennt(grund) => format!(
                "{grund} Läuft DJ HADES? Starte das Programm; der Adapter \
                 verbindet sich danach von selbst wieder."
            ),
            Self::Frist => "Die Engine hat nicht rechtzeitig geantwortet.".to_string(),
            Self::Abgerissen => "Die Verbindung zur Engine riss ab, bevor sie antwortete. Ob \
                                 der Befehl ankam, ist offen; zustand zeigt, was gilt."
                .to_string(),
            Self::Protokoll(version) => format!(
                "Die Engine spricht Protokoll {version}, dieser Adapter Protokoll {PROTOKOLL}. \
                 Engine und Adapter müssen aus demselben Stand kommen."
            ),
        }
    }

    /// Das Statuswort für den Kopf der Antwort.
    pub fn status(&self) -> &'static str {
        match self {
            Self::Getrennt(_) => "engine_weg",
            Self::Frist => "keine_antwort",
            Self::Abgerissen => "verbindung_abgerissen",
            Self::Protokoll(_) => "protokoll_fremd",
        }
    }
}

/// Der Live-Draht, wie ihn die Werkzeuge sehen. Als Merkmal, damit ihre
/// Proben ohne Engine und ohne Netz laufen (`Puppenleitung` in testhilfe.rs)
/// — und damit es genau eine Stelle gibt, an der der WebSocket vorkommt.
pub trait Leitung: Send + Sync {
    /// Empfangene Ereignisse und ausdrücklich aus Callbackmessungen abgeleitete
    /// Endwarnungen; kein nachgerechneter Dateizeitvergleich.
    fn beobachtungs_marke(&self) -> u64 {
        0
    }
    fn beobachtungen(&self) -> Value {
        serde_json::json!({ "verfuegbar": false, "grund": "Dieser Draht bietet kein Ereignisarchiv." })
    }
    /// Nicht jeder Draht sieht zu.
    fn gedaechtnis(&self) -> Option<Arc<Gedaechtnis>> {
        None
    }
    /// Der letzte Stand der Engine. Wartet bis zu anderthalb Sekunden auf eine
    /// Verbindung, die gerade im Aufbau ist.
    fn bild(&self) -> Result<Bild, LeitungsFehler>;

    /// Schickt einen Befehl (`{"type": typ, …felder}`, die `id` vergibt der
    /// Draht) und wartet auf das erste Ereignis mit derselben `id`, dessen
    /// `type` in `antworten` steht. Eine Absage der Engine (`error`) ist eine
    /// ganz gewöhnliche Antwort, kein Fehler dieses Aufrufs.
    fn befehl(
        &self,
        typ: &str,
        felder: Value,
        antworten: &[&str],
        frist: Duration,
    ) -> Result<Value, LeitungsFehler>;

    /// Wie befehl, zusaetzlich die korrelierte ExportGestartet-Quittung.
    /// Ein Testdraht ohne diese Faehigkeit erfindet keine Exportnummer.
    fn exportiere(
        &self,
        typ: &str,
        felder: Value,
        antworten: &[&str],
        frist: Duration,
        _gestartet: &dyn Fn(ExportBezug),
    ) -> Result<Value, LeitungsFehler> {
        self.befehl(typ, felder, antworten, frist)
    }

    /// Atomare Pruefung von Sitzung/Epoche und Bestellung des Abbruchs.
    fn export_abbrechen(
        &self,
        _bezug: &ExportBezug,
        _frist: Duration,
    ) -> Result<Value, LeitungsFehler> {
        Err(LeitungsFehler::Getrennt(
            "Dieser Draht bestaetigt keinen eigenen Exportabbruch.".into(),
        ))
    }

    /// Wartet, bis `bis` für den Stand der Engine wahr ist, und gibt ihn
    /// zurück. Die Frist läuft ab, wenn es nicht wahr wird.
    fn warte(&self, bis: &dyn Fn(&Bild) -> bool, frist: Duration) -> Result<Bild, LeitungsFehler>;

    /// Was seit `marke` geschehen ist (`verlauf.rs`): die Antwort des Journals.
    /// Geht auch ohne Verbindung - das Journal lebt im Adapter, und dass die
    /// Engine weg ist, steht dann darin.
    fn verlauf(&self, marke: Option<&str>, sparte: Option<Sparte>, max: usize) -> Value;
}

/// `"a"` bis `"p"` als Index 0 bis 15 — die Reihenfolge der Kanäle.
pub fn deck_index(kuerzel: &str) -> Option<usize> {
    let mut zeichen = kuerzel.chars();
    match (zeichen.next(), zeichen.next()) {
        (Some(c @ 'a'..='p'), None) => Some(c as usize - 'a' as usize),
        _ => None,
    }
}

// ── Der gemeinsame Zustand ────────────────────────────────────────────────

/// Wer auf die Antwort zu einem Befehl wartet.
struct Wartender {
    /// Welche Ereignisarten ihn zufriedenstellen.
    erwartet: Vec<String>,
    sender: Sender<Value>,
    export: Option<ExportErwartung>,
}

struct ExportErwartung {
    art: &'static str,
    sitzung: u32,
    verbindung: u64,
    bestaetigt: bool,
}

/// Die Epoche wird am selben Schloss wie die Bestellung festgelegt. Der
/// E/A-Faden verwirft eine alte Sendung, bevor sie einen neuen Socket trifft.
struct Sendung {
    text: String,
    verbindung: u64,
}

fn sendung_passt(z: &Zustand, sendung: &Sendung) -> bool {
    z.verbunden && z.verbindung == sendung.verbindung
}

#[derive(Default)]
struct Zustand {
    /// Ob das `hello` dieser Verbindung gelesen ist.
    verbunden: bool,
    /// Warum nicht verbunden: der letzte Grund, als ganzer Satz.
    grund: String,
    hello: Option<Hello>,
    /// Die Protokollversion der Engine, wenn sie nicht die unsere ist.
    protokoll_fremd: Option<u32>,
    status: Option<Value>,
    status_nr: u64,
    status_zeit: Option<Instant>,
    mischung: Option<Value>,
    mischung_nr: u64,
    tracks: Vec<Option<Value>>,
    /// Zählt die `hello` dieses Drahtes (siehe [`Bild::verbindung`]). Bleibt über
    /// einen Abriss hinweg stehen.
    verbindung: u64,
    wartende: HashMap<u32, Wartender>,
    einstellungen: Option<Value>,
    zeitlinien: Vec<Value>,
    journal: Journal,
    beobachtung: crate::beobachter::Archiv,
    /// Die Nummer des `kontextLesen` dieser Verbindung: Kennt eine ältere Engine den Befehl
    /// nicht, ist ihre Absage kein Ereignis für das Journal.
    kontext_id: Option<u32>,
}

struct Gemeinsam {
    adresse: String,
    zustand: Mutex<Zustand>,
    /// Weckt alle, die auf eine Änderung des Zustands warten.
    geaendert: Condvar,
    naechste_id: AtomicU32,
    /// Gesetzt, wenn der Draht endet: Der Faden räumt auf und geht.
    ende: AtomicBool,
    /// Wie lange nichts kommen darf, bevor die Verbindung erneuert wird.
    stille: Duration,
    /// Der Nullpunkt der Uhr des Journals.
    start: Instant,
    /// Die Ausgabe der Engine ist neu aufgebaut: Der Faden fragt `getSettings` neu. Die
    /// Engine schickt `einstellungen` nur dem, der fragt.
    einstellungen_fragen: AtomicBool,
    gedaechtnis: Arc<Gedaechtnis>,
}

fn uhr(g: &Gemeinsam) -> u64 {
    u64::try_from(g.start.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// Von `einstellungen` bleibt, was nicht schon woanders steht: Der Spiegel der
/// Regler hat sein eigenes Feld, und die Gerätelisten braucht kein Bild.
fn einstellungen_ohne_listen(ereignis: &Value) -> Value {
    let mut kurz = ereignis.clone();
    if let Some(objekt) = kurz.as_object_mut() {
        for feld in ["mischung", "geraete", "micGeraete"] {
            objekt.remove(feld);
        }
    }
    kurz
}

/// Nimmt eine Quittung `seqZeitlinie` in die Liste: je Adresse eine, und eine
/// ältere setzt eine neuere nicht zurück.
fn zeitlinie_merken(liste: &mut Vec<Value>, ereignis: &Value) {
    let Some(adresse) = ereignis.get("adresse").and_then(Value::as_u64) else {
        return;
    };
    let revision = |e: &Value| {
        e.get("transportRevision")
            .and_then(Value::as_u64)
            .unwrap_or(0)
    };
    match liste
        .iter_mut()
        .find(|e| e.get("adresse").and_then(Value::as_u64) == Some(adresse))
    {
        Some(alt) if revision(alt) > revision(ereignis) => {}
        Some(alt) => *alt = ereignis.clone(),
        None => liste.push(ereignis.clone()),
    }
}

/// Der Stand als Kopie — oder der Grund, warum es keinen gibt.
fn bild_aus(z: &Zustand) -> Result<Bild, LeitungsFehler> {
    if let Some(version) = z.protokoll_fremd {
        return Err(LeitungsFehler::Protokoll(version));
    }
    match (z.verbunden, &z.hello, &z.status, z.status_zeit) {
        (true, Some(hello), Some(status), Some(zeit)) => Ok(Bild {
            hello: hello.clone(),
            status: status.clone(),
            status_nr: z.status_nr,
            alter: zeit.elapsed(),
            mischung: z.mischung.clone(),
            mischung_nr: z.mischung_nr,
            tracks: z.tracks.clone(),
            verbindung: z.verbindung,
            einstellungen: z.einstellungen.clone(),
            zeitlinien: z.zeitlinien.clone(),
        }),
        _ => Err(LeitungsFehler::Getrennt(z.grund.clone())),
    }
}

/// Liest ein `hello`.
fn hello_aus(ereignis: &Value) -> Hello {
    let zahl = |name: &str, vorgabe: u64| {
        u32::try_from(
            ereignis
                .get(name)
                .and_then(Value::as_u64)
                .unwrap_or(vorgabe),
        )
        .unwrap_or(u32::MAX)
    };
    Hello {
        protokoll: zahl("protocolVersion", 0),
        engine_version: ereignis
            .get("engineVersion")
            .and_then(Value::as_str)
            .unwrap_or("?")
            .to_string(),
        sitzung: zahl("sessionId", 0),
        max_kanaele: zahl("maxKanaele", 2),
        stumm: ereignis
            .get("stumm")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        audio_fehler: ereignis
            .get("audioFehler")
            .and_then(Value::as_str)
            .map(str::to_string),
    }
}

fn exportstart_zuordnen(z: &mut Zustand, e: &Value) {
    let Some(auftrag) = e
        .get("auftrag")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
    else {
        return;
    };
    let Some(sitzung) = z.hello.as_ref().map(|h| h.sitzung) else {
        return;
    };
    let verbindung = z.verbindung;
    let Some(wartender) = z.wartende.get_mut(&auftrag) else {
        return;
    };
    let Some(erwartet) = wartender.export.as_mut() else {
        return;
    };
    if erwartet.bestaetigt
        || erwartet.sitzung != sitzung
        || erwartet.verbindung != verbindung
        || e.get("sitzung").and_then(Value::as_u64) != Some(u64::from(sitzung))
        || e.get("art").and_then(Value::as_str) != Some(erwartet.art)
        || !e
            .get("exportId")
            .and_then(Value::as_u64)
            .is_some_and(|n| n > 0)
    {
        return;
    }
    erwartet.bestaetigt = true;
    // Der Wartende bleibt fuer die abschliessende Antwort bestehen.
    let _ = wartender.sender.send(e.clone());
}

/// Nimmt ein Ereignis der Engine auf: Cache pflegen, Wartende bedienen.
fn verteile(g: &Gemeinsam, text: &str) -> bool {
    let Ok(ereignis) = serde_json::from_str::<Value>(text) else {
        return false;
    };
    let Some(art) = ereignis
        .get("type")
        .and_then(Value::as_str)
        .map(str::to_owned)
    else {
        return false;
    };
    let id = ereignis
        .get("id")
        .and_then(Value::as_u64)
        .and_then(|i| u32::try_from(i).ok());
    let jetzt = uhr(g);
    let mut z = schloss(&g.zustand);
    let mut war_hello = false;
    match art.as_str() {
        "hello" => {
            let hello = hello_aus(&ereignis);
            z.protokoll_fremd = (hello.protokoll != PROTOKOLL).then_some(hello.protokoll);
            z.journal.hello(hello.sitzung, jetzt);
            z.zeitlinien.clear();
            z.hello = Some(hello);
            z.verbunden = true;
            z.verbindung += 1;
            g.gedaechtnis.verbunden();
            war_hello = true;
        }
        "status" => {
            if z.verbunden && z.protokoll_fremd.is_none() {
                let verbindung = z.verbindung;
                z.beobachtung.status(&ereignis, jetzt, verbindung);
            }
            // Das Journal vergleicht ihn mit dem davor (`verlauf.rs`) - gelesen, nicht
            // kopiert.
            {
                let Zustand {
                    journal, tracks, ..
                } = &mut *z;
                if journal.status(&ereignis, tracks, jetzt) {
                    g.einstellungen_fragen.store(true, Ordering::SeqCst);
                }
            }
            // Der grösste und häufigste Rahmen: wandert in den Zustand, ohne
            // dass er kopiert wird. Einen `id` trägt er nie.
            z.status = Some(ereignis);
            z.status_nr += 1;
            z.status_zeit = Some(Instant::now());
            drop(z);
            g.geaendert.notify_all();
            return false;
        }
        "einstellungen" | "mischungGeaendert" => {
            if let Some(mischung) = ereignis.get("mischung") {
                // --- REST-WER --- wer gestellt hat, steht im Ereignis `mischungGeaendert` neben
                // der Mischung; `einstellungen` nennt niemanden.
                z.journal.mischung_gestellt_von(
                    (art == "mischungGeaendert")
                        .then(|| ereignis.get("gestelltVon"))
                        .flatten(),
                );
                // --- REST-WER Ende ---
                z.journal.mischung(mischung, jetzt);
                z.mischung = Some(mischung.clone());
                z.mischung_nr += 1;
            }
            if art == "einstellungen" {
                z.einstellungen = Some(einstellungen_ohne_listen(&ereignis));
            }
        }
        "seqZeitlinie" => {
            z.journal.ereignis(&art, &ereignis, jetzt);
            g.gedaechtnis.ereignis(&art, &ereignis);
            zeitlinie_merken(&mut z.zeitlinien, &ereignis);
        }
        "error" if id.is_some() && id == z.kontext_id => {
            z.kontext_id = None;
        }
        "projektGeschrieben" | "exportGestartet" | "exportFertig" | "exportFehler"
        | "exportAbgebrochen" | "error" => {
            z.journal.ereignis(&art, &ereignis, jetzt);
            g.gedaechtnis.ereignis(&art, &ereignis);
        }
        "kontext" => {
            // Die Antwort auf `kontextLesen`: Nach einem Abriss kennt der Adapter Tracks und
            // Zeitlinien wieder, ohne dass jemand neu lädt. Nachgeliefert, nicht neu geschehen —
            // darum nichts davon ins Journal; den Status bringt der Takt.
            z.kontext_id = None;
            for e in ereignis["ereignisse"].as_array().into_iter().flatten() {
                match e["type"].as_str() {
                    Some("trackLoaded") => {
                        if let (Some(i), Some(track)) =
                            (e["deck"].as_str().and_then(deck_index), e.get("track"))
                        {
                            if z.tracks.len() < MAX_KANAELE {
                                z.tracks.resize(MAX_KANAELE, None);
                            }
                            z.tracks[i] = Some(track.clone());
                        }
                    }
                    Some("seqZeitlinie") => {
                        g.gedaechtnis.ereignis("seqZeitlinie", e);
                        zeitlinie_merken(&mut z.zeitlinien, e);
                    }
                    _ => {}
                }
            }
        }
        "trackLoaded" => {
            let deck = ereignis
                .get("deck")
                .and_then(Value::as_str)
                .and_then(deck_index);
            if let (Some(i), Some(track)) = (deck, ereignis.get("track")) {
                if z.tracks.len() < MAX_KANAELE {
                    z.tracks.resize(MAX_KANAELE, None);
                }
                z.tracks[i] = Some(track.clone());
            }
        }
        _ => {}
    }
    let verbindung = z.verbindung;
    z.beobachtung.engine(&ereignis, jetzt, verbindung);
    if art == "exportGestartet" {
        exportstart_zuordnen(&mut z, &ereignis);
    }
    if let Some(id) = id
        && z.wartende
            .get(&id)
            .is_some_and(|w| w.erwartet.contains(&art))
        && let Some(wartender) = z.wartende.remove(&id)
    {
        let _ = wartender.sender.send(ereignis);
    }
    drop(z);
    g.geaendert.notify_all();
    war_hello
}

/// Die Verbindung ist zu Ende.
fn getrennt_setzen(g: &Gemeinsam, grund: &str) {
    let mut z = schloss(&g.zustand);
    if z.verbunden {
        let verbindung = z.verbindung;
        z.beobachtung.getrennt(grund, uhr(g), verbindung);
        g.gedaechtnis.getrennt();
    }
    z.verbunden = false;
    z.grund = grund.to_string();
    z.hello = None;
    z.protokoll_fremd = None;
    z.status = None;
    z.status_zeit = None;
    z.mischung = None;
    z.tracks = vec![None; MAX_KANAELE];
    z.wartende.clear();
    z.einstellungen = None;
    z.zeitlinien.clear();
    let jetzt = uhr(g);
    z.journal.getrennt(jetzt);
    drop(z);
    g.geaendert.notify_all();
}

// ── Der E/A-Faden ─────────────────────────────────────────────────────────

/// Ein Satz zu einem Fehler beim Holen der Marke.
fn grund_von(fehler: &MotorFehler) -> String {
    match fehler {
        MotorFehler::Weg(satz) | MotorFehler::Marke(satz) => satz.clone(),
    }
}

/// Eine Verbindung vom Aufbau bis zu ihrem Ende. Gibt den Grund des Endes
/// zurück, als ganzen Satz. `verbunden_gewesen` wird wahr, sobald die Engine
/// ihr `hello` geschickt hat — dann beginnt die Wartezeit wieder bei vorn.
fn eine_verbindung(
    g: &Gemeinsam,
    zugang: &Zugang,
    ausgang: &Receiver<Sendung>,
    verbunden_gewesen: &mut bool,
) -> String {
    while ausgang.try_recv().is_ok() {}
    let adresse = g.adresse.as_str();
    // Jedes Mal eine frische Marke: Nach einem Neustart der Engine ist die
    // alte wertlos, und eine abgelehnte Verbindung sähe sonst aus wie ein
    // Fehler der Engine.
    let marke = match zugang.frische_marke() {
        Ok(marke) => marke,
        Err(fehler) => return grund_von(&fehler),
    };
    let strom = match verbinde(adresse, VERBINDEN_FRIST) {
        Ok(strom) => strom,
        Err(satz) => return satz,
    };
    if let Err(fehler) = strom
        .set_nodelay(true)
        .and(strom.set_read_timeout(Some(HANDSCHLAG_FRIST)))
        .and(strom.set_write_timeout(Some(SCHREIB_FRIST)))
    {
        return format!(
            "Die Verbindung zur Engine unter {adresse} liess sich nicht einrichten ({fehler})."
        );
    }
    let uri = match format!("ws://{adresse}/ws?token={}", url_kodieren(&marke)).parse::<Uri>() {
        Ok(uri) => uri,
        Err(fehler) => {
            return format!("Die Adresse {adresse:?} ergibt keine WebSocket-Anschrift ({fehler}).");
        }
    };
    // `User-Agent`: Die Engine nennt die Gegenstelle im Protokoll.
    let anfrage = ClientRequestBuilder::new(uri)
        .with_header("Origin", format!("http://{adresse}"))
        .with_header("User-Agent", "hades-mcp");
    let mut ws = match tungstenite::client(anfrage, strom) {
        Ok((ws, _antwort)) => ws,
        Err(HandshakeError::Failure(WsFehler::Http(antwort))) => {
            return format!(
                "Die Engine unter {adresse} weist den WebSocket ab (Status {}). Marke, Origin \
                 und Host müssen zur Engine passen.",
                antwort.status()
            );
        }
        Err(fehler) => {
            return format!(
                "Der WebSocket-Handschlag mit der Engine unter {adresse} scheiterte ({fehler})."
            );
        }
    };
    // Ab hier ohne Zeitlimit am Socket, dafür nicht blockierend. Winsock
    // nennt den Zustand eines Sockets nach einem abgelaufenen `SO_RCVTIMEO`
    // „unbestimmt“; ein nicht blockierender Socket, der `WouldBlock` meldet,
    // ist dagegen der Weg, den `tungstenite` ausdrücklich vorsieht (ein
    // angefangener Rahmen bleibt im Puffer und wird beim nächsten `read` zu
    // Ende gelesen).
    if let Err(fehler) = ws.get_mut().set_nonblocking(true) {
        return format!(
            "Die Verbindung zur Engine unter {adresse} liess sich nicht einrichten ({fehler})."
        );
    }
    // Den Spiegel der Regler gleich anfordern: Die Antwort (`einstellungen`)
    // füllt ihn, danach hält `mischungGeaendert` ihn aktuell.
    let id = match g
        .naechste_id
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
    {
        Ok(id) => id,
        Err(_) => return "Keine weitere eindeutige Befehlsnummer verfuegbar.".into(),
    };
    let einstellungen = json!({ "type": "getSettings", "id": id }).to_string();
    if let Err(fehler) = schreibe(&mut ws, einstellungen) {
        return format!("Die Engine unter {adresse} nahm den ersten Befehl nicht an ({fehler}).");
    }
    // Tracks und Zeitlinien nachholen: Nach einem Abriss schickt die Engine kein neues
    // `trackLoaded`, bis jemand lädt — ohne diese Frage wäre jedes Deck für den Agenten leer.
    let Ok(kontext) = g
        .naechste_id
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
    else {
        return "Keine weitere eindeutige Befehlsnummer verfuegbar.".into();
    };
    schloss(&g.zustand).kontext_id = Some(kontext);
    let frage = json!({ "type": "kontextLesen", "id": kontext }).to_string();
    if let Err(fehler) = schreibe(&mut ws, frage) {
        return format!("Die Engine unter {adresse} nahm einen Befehl nicht an ({fehler}).");
    }
    // Eben gefragt: Ein Wunsch aus der vorigen Verbindung ist damit erfüllt.
    g.einstellungen_fragen.store(false, Ordering::SeqCst);
    let mut letzte_nachricht = Instant::now();
    let mut ping_offen = false;
    loop {
        if g.ende.load(Ordering::SeqCst) {
            let _ = ws.close(None);
            return "Der Adapter beendet sich.".to_string();
        }
        // Die Ausgabe ist neu aufgebaut (das Journal hat es am Statusbericht
        // gesehen): Gerät und Wege neu fragen. `getSettings` zählt in der Engine
        // die Geräte auf - darum nur auf diesen Anlass hin, nie im Takt.
        if g.einstellungen_fragen.swap(false, Ordering::SeqCst) {
            let id = match g
                .naechste_id
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            {
                Ok(id) => id,
                Err(_) => return "Keine weitere eindeutige Befehlsnummer verfuegbar.".into(),
            };
            let frage = json!({ "type": "getSettings", "id": id }).to_string();
            if let Err(fehler) = schreibe(&mut ws, frage) {
                return format!(
                    "Die Engine unter {adresse} nahm einen Befehl nicht an ({fehler})."
                );
            }
        }
        // Erst hinaus …
        while let Ok(sendung) = ausgang.try_recv() {
            let z = schloss(&g.zustand);
            let passt = sendung_passt(&z, &sendung);
            drop(z);
            if !passt {
                continue;
            }
            if let Err(fehler) = schreibe(&mut ws, sendung.text) {
                return format!(
                    "Die Engine unter {adresse} nahm einen Befehl nicht an ({fehler})."
                );
            }
        }
        if let Err(fehler) = leere(&mut ws) {
            return format!("Die Engine unter {adresse} nahm einen Befehl nicht an ({fehler}).");
        }
        // … dann herein, was da ist (höchstens eine Handvoll auf einmal, damit
        // ein Schwall von Berichten die Befehle nicht aushungert).
        for _ in 0..LESE_SCHUB {
            match ws.read() {
                Ok(Message::Text(text)) => {
                    letzte_nachricht = Instant::now();
                    ping_offen = false;
                    if verteile(g, text.as_str()) {
                        *verbunden_gewesen = true;
                    }
                }
                Ok(Message::Close(_)) => {
                    return format!("Die Engine unter {adresse} hat die Verbindung beendet.");
                }
                // Ping, Pong, Binär: Lebenszeichen, weiter nichts.
                Ok(_) => {
                    letzte_nachricht = Instant::now();
                    ping_offen = false;
                }
                Err(WsFehler::Io(fehler)) if fehler.kind() == ErrorKind::WouldBlock => break,
                Err(WsFehler::ConnectionClosed | WsFehler::AlreadyClosed) => {
                    return format!("Die Engine unter {adresse} hat die Verbindung beendet.");
                }
                Err(fehler) => {
                    return format!(
                        "Die Verbindung zur Engine unter {adresse} ist gestört ({fehler})."
                    );
                }
            }
        }
        let still = letzte_nachricht.elapsed();
        if still > g.stille {
            return format!(
                "Von der Engine unter {adresse} kam seit {} ms nichts mehr.",
                g.stille.as_millis()
            );
        }
        // Erst fragen, dann aufgeben: Ohne laufende Audioausgabe schickt die Engine keinen Statusbericht. Nach
        // der halben Stille geht ein Ping hinaus; die Engine beantwortet ihn, solange ihre Verbindung lebt, und das
        // Pong zählt wie jede Nachricht.
        if !ping_offen && still > g.stille / 2 {
            match ws.write(Message::Ping(Default::default())) {
                Ok(()) => {}
                Err(WsFehler::Io(fehler)) if fehler.kind() == ErrorKind::WouldBlock => {}
                Err(fehler) => {
                    return format!(
                        "Die Verbindung zur Engine unter {adresse} ist gestört ({fehler})."
                    );
                }
            }
            ping_offen = true;
        }
        std::thread::sleep(LESE_TAKT);
    }
}

/// Schiebt einen Text in den Ausgang. `WouldBlock` heisst: Der Rahmen liegt im
/// Puffer von `tungstenite` und geht mit dem nächsten `flush` hinaus.
fn schreibe(ws: &mut WebSocket<TcpStream>, text: String) -> Result<(), WsFehler> {
    match ws.write(Message::text(text)) {
        Err(WsFehler::Io(fehler)) if fehler.kind() == ErrorKind::WouldBlock => Ok(()),
        anderes => anderes,
    }
}

/// Schickt hinaus, was im Puffer liegt (auch die Antworten auf Pings).
fn leere(ws: &mut WebSocket<TcpStream>) -> Result<(), WsFehler> {
    match ws.flush() {
        Err(WsFehler::Io(fehler)) if fehler.kind() == ErrorKind::WouldBlock => Ok(()),
        anderes => anderes,
    }
}

/// Der Abstand zum übernächsten Versuch: das Doppelte, höchstens
/// [`WARTE_HOECHSTENS`]. Rein, damit die Folge (100, 200, … 3 200, 5 000, 5 000 ms)
/// geprüft werden kann, ohne dass je eine Sekunde vergeht.
fn naechste_wartezeit(warte: Duration) -> Duration {
    (warte * 2).min(WARTE_HOECHSTENS)
}

/// Die Schleife des Fadens: verbinden, fahren, bei Abriss warten und von vorn.
fn draht_schleife(g: Arc<Gemeinsam>, zugang: Arc<Zugang>, ausgang: Receiver<Sendung>) {
    let mut warte = WARTE_ANFANG;
    while !g.ende.load(Ordering::SeqCst) {
        let mut verbunden_gewesen = false;
        let grund = eine_verbindung(&g, &zugang, &ausgang, &mut verbunden_gewesen);
        getrennt_setzen(&g, &grund);
        if verbunden_gewesen {
            warte = WARTE_ANFANG;
        }
        // In Scheiben warten, damit das Ende des Adapters nicht auf die
        // Wartezeit warten muss.
        let bis = Instant::now() + warte;
        while Instant::now() < bis && !g.ende.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(25));
        }
        warte = naechste_wartezeit(warte);
    }
}

// ── Die echte Leitung ─────────────────────────────────────────────────────

/// Der Live-Draht zur Engine: ein Faden, ein Cache, Wartende nach `id`.
pub struct WsLeitung {
    gemeinsam: Arc<Gemeinsam>,
    ausgang: Sender<Sendung>,
}

impl WsLeitung {
    /// Startet den Faden. Er verbindet sich von selbst, jetzt und nach jedem
    /// Abriss; dass die Engine noch nicht läuft, ist kein Fehler.
    ///
    /// `put_sitzung` ist die Nummer, die der Adapter an jedes `PUT /projekt`
    /// hängt: An ihr erkennt das Journal das eigene `projektGeschrieben`.
    pub fn starten(zugang: Arc<Zugang>, put_sitzung: u32) -> Result<Self, String> {
        Self::starten_mit(zugang, STATUS_STILLE, put_sitzung)
    }

    fn starten_mit(
        zugang: Arc<Zugang>,
        stille: Duration,
        put_sitzung: u32,
    ) -> Result<Self, String> {
        // Die Kennung der Marken: die Startzeit dieses Drahtes. Eine Marke aus
        // einem früheren Lauf des Adapters trägt eine andere.
        let kennung = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| (d.as_millis() & 0xffff_ffff) as u32);
        let (sender, empfaenger) = mpsc::channel::<Sendung>();
        let gedaechtnis = Gedaechtnis::starten(Arc::clone(&zugang), put_sitzung)?;
        let gemeinsam = Arc::new(Gemeinsam {
            adresse: zugang.adresse.clone(),
            zustand: Mutex::new(Zustand {
                grund: format!(
                    "Der Adapter verbindet sich gerade mit der Engine unter {}.",
                    zugang.adresse
                ),
                tracks: vec![None; MAX_KANAELE],
                journal: Journal::neu(kennung, put_sitzung),
                ..Zustand::default()
            }),
            geaendert: Condvar::new(),
            naechste_id: AtomicU32::new(1),
            ende: AtomicBool::new(false),
            stille,
            start: Instant::now(),
            einstellungen_fragen: AtomicBool::new(false),
            gedaechtnis,
        });
        let faden = Arc::clone(&gemeinsam);
        std::thread::Builder::new()
            .name("hades-ws".to_string())
            .spawn(move || draht_schleife(faden, zugang, empfaenger))
            .map_err(|fehler| format!("Der Live-Draht konnte keinen Faden starten: {fehler}."))?;
        Ok(Self {
            gemeinsam,
            ausgang: sender,
        })
    }

    fn befehl_mit(
        &self,
        typ: &str,
        felder: Value,
        antworten: &[&str],
        frist: Duration,
        export: Option<(&'static str, &dyn Fn(ExportBezug))>,
        abbruch: Option<&ExportBezug>,
    ) -> Result<Value, LeitungsFehler> {
        let mut z = self.bereit()?;
        let verbindung = z.verbindung;
        let sitzung = z.hello.as_ref().ok_or(LeitungsFehler::Abgerissen)?.sitzung;
        if abbruch.is_some_and(|b| b.verbindung != verbindung || b.sitzung != sitzung) {
            return Err(LeitungsFehler::Abgerissen);
        }
        let id = self
            .gemeinsam
            .naechste_id
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .map_err(|_| {
                LeitungsFehler::Getrennt(
                    "Keine weitere eindeutige Befehlsnummer verfuegbar.".into(),
                )
            })?;
        let (sender, empfaenger) = mpsc::channel::<Value>();
        z.wartende.insert(
            id,
            Wartender {
                erwartet: antworten.iter().map(|a| (*a).to_string()).collect(),
                sender,
                export: export.map(|(art, _)| ExportErwartung {
                    art,
                    sitzung,
                    verbindung,
                    bestaetigt: false,
                }),
            },
        );
        z.journal.eigener_befehl(typ, &felder, uhr(&self.gemeinsam));
        drop(z);
        let mut objekt = match felder {
            Value::Object(o) => o,
            _ => Map::new(),
        };
        objekt.insert("type".into(), json!(typ));
        objekt.insert("id".into(), json!(id));
        if self
            .ausgang
            .send(Sendung {
                text: Value::Object(objekt).to_string(),
                verbindung,
            })
            .is_err()
        {
            schloss(&self.gemeinsam.zustand).wartende.remove(&id);
            return Err(LeitungsFehler::Abgerissen);
        }
        let ende = Instant::now() + frist;
        loop {
            let rest = ende.saturating_duration_since(Instant::now());
            match empfaenger.recv_timeout(rest) {
                Ok(e) if e.get("type").and_then(Value::as_str) == Some("exportGestartet") => {
                    if let Some((art, callback)) = export
                        && let Some(export_id) =
                            e.get("exportId").and_then(Value::as_u64).filter(|n| *n > 0)
                    {
                        callback(ExportBezug {
                            export_id,
                            art: art.into(),
                            sitzung,
                            auftrag: id,
                            verbindung,
                        });
                    }
                }
                Ok(e) => return Ok(e),
                Err(RecvTimeoutError::Timeout) => {
                    schloss(&self.gemeinsam.zustand).wartende.remove(&id);
                    return Err(LeitungsFehler::Frist);
                }
                Err(RecvTimeoutError::Disconnected) => return Err(LeitungsFehler::Abgerissen),
            }
        }
    }

    /// Wartet auf einen Zustand mit Verbindung und Statusbericht — höchstens
    /// [`BEREIT_FRIST`] — und gibt ihn gesperrt zurück.
    fn bereit(&self) -> Result<MutexGuard<'_, Zustand>, LeitungsFehler> {
        let ende = Instant::now() + BEREIT_FRIST;
        let mut z = schloss(&self.gemeinsam.zustand);
        loop {
            if let Some(version) = z.protokoll_fremd {
                return Err(LeitungsFehler::Protokoll(version));
            }
            if z.verbunden && z.status.is_some() {
                return Ok(z);
            }
            let rest = ende.saturating_duration_since(Instant::now());
            if rest.is_zero() {
                return Err(LeitungsFehler::Getrennt(z.grund.clone()));
            }
            z = match self.gemeinsam.geaendert.wait_timeout(z, rest) {
                Ok((z, _)) => z,
                Err(vergiftet) => vergiftet.into_inner().0,
            };
        }
    }
}

impl Drop for WsLeitung {
    fn drop(&mut self) {
        self.gemeinsam.ende.store(true, Ordering::SeqCst);
        self.gemeinsam.geaendert.notify_all();
    }
}

impl Leitung for WsLeitung {
    fn beobachtungs_marke(&self) -> u64 {
        schloss(&self.gemeinsam.zustand).beobachtung.marke()
    }
    fn beobachtungen(&self) -> Value {
        schloss(&self.gemeinsam.zustand).beobachtung.auszug()
    }
    fn gedaechtnis(&self) -> Option<Arc<Gedaechtnis>> {
        Some(Arc::clone(&self.gemeinsam.gedaechtnis))
    }
    fn bild(&self) -> Result<Bild, LeitungsFehler> {
        let zustand = self.bereit()?;
        bild_aus(&zustand)
    }

    fn befehl(
        &self,
        typ: &str,
        felder: Value,
        antworten: &[&str],
        frist: Duration,
    ) -> Result<Value, LeitungsFehler> {
        self.befehl_mit(typ, felder, antworten, frist, None, None)
    }

    fn exportiere(
        &self,
        typ: &str,
        felder: Value,
        antworten: &[&str],
        frist: Duration,
        gestartet: &dyn Fn(ExportBezug),
    ) -> Result<Value, LeitungsFehler> {
        let art = match typ {
            "schnittRendern" => "schnitt",
            "seqRendern" => "muster",
            _ => {
                return Err(LeitungsFehler::Getrennt(
                    "Kein bekannter Exportbefehl.".into(),
                ));
            }
        };
        self.befehl_mit(typ, felder, antworten, frist, Some((art, gestartet)), None)
    }

    fn export_abbrechen(
        &self,
        bezug: &ExportBezug,
        frist: Duration,
    ) -> Result<Value, LeitungsFehler> {
        self.befehl_mit(
            "exportAbbrechen",
            json!({ "exportId": bezug.export_id }),
            &["exportAbbruch", "error"],
            frist,
            None,
            Some(bezug),
        )
    }

    fn warte(&self, bis: &dyn Fn(&Bild) -> bool, frist: Duration) -> Result<Bild, LeitungsFehler> {
        let ende = Instant::now() + frist;
        let mut z = self.bereit()?;
        loop {
            let bild = bild_aus(&z)?;
            if bis(&bild) {
                return Ok(bild);
            }
            let rest = ende.saturating_duration_since(Instant::now());
            if rest.is_zero() {
                return Err(LeitungsFehler::Frist);
            }
            z = match self.gemeinsam.geaendert.wait_timeout(z, rest) {
                Ok((z, _)) => z,
                Err(vergiftet) => vergiftet.into_inner().0,
            };
        }
    }

    fn verlauf(&self, marke: Option<&str>, sparte: Option<Sparte>, max: usize) -> Value {
        let jetzt = uhr(&self.gemeinsam);
        schloss(&self.gemeinsam.zustand)
            .journal
            .auszug(marke, sparte, max, jetzt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, TcpStream};
    use tungstenite::handshake::server::{ErrorResponse, Request, Response};
    use tungstenite::http::StatusCode;

    /// Produktionsverteiler und Sendewarteschlange ohne Socket/Engine.
    fn modellleitung() -> (Arc<WsLeitung>, Receiver<Sendung>) {
        let z = Zustand {
            verbunden: true,
            hello: Some(Hello {
                protokoll: PROTOKOLL,
                engine_version: "modell".into(),
                sitzung: 7,
                max_kanaele: 16,
                stumm: true,
                audio_fehler: None,
            }),
            status: Some(json!({ "type": "status" })),
            status_zeit: Some(Instant::now()),
            verbindung: 1,
            ..Zustand::default()
        };
        let g = Arc::new(Gemeinsam {
            adresse: "kein Netz".into(),
            zustand: Mutex::new(z),
            geaendert: Condvar::new(),
            naechste_id: AtomicU32::new(1),
            ende: AtomicBool::new(false),
            stille: STATUS_STILLE,
            start: Instant::now(),
            einstellungen_fragen: AtomicBool::new(false),
            gedaechtnis: Gedaechtnis::taub(),
        });
        let (tx, rx) = mpsc::channel();
        (
            Arc::new(WsLeitung {
                gemeinsam: g,
                ausgang: tx,
            }),
            rx,
        )
    }

    #[test]
    fn mcp_beobachter_erhaelt_direkte_drahtquelle_und_einmaligen_abbruch() {
        let (leitung, _ausgang) = modellleitung();
        verteile(
            &leitung.gemeinsam,
            r#"{"type":"trackLoaded","deck":"b","track":{"titel":"Daten"}}"#,
        );
        verteile(&leitung.gemeinsam, r#"{"type":"unbekannt","id":99}"#);
        let v = leitung.beobachtungen();
        assert_eq!(v["bisFolge"], 1);
        assert_eq!(v["ereignisse"][0]["art"], "trackLoaded");
        assert_eq!(v["ereignisse"][0]["daten"]["deck"], "b");
        getrennt_setzen(&leitung.gemeinsam, "Modellabbruch");
        getrennt_setzen(&leitung.gemeinsam, "Noch ein Verbindungsversuch");
        assert_eq!(leitung.beobachtungs_marke(), 2);
        assert_eq!(
            leitung.beobachtungen()["ereignisse"][1]["quelle"],
            "adapter"
        );
    }

    #[test]
    fn mcp_kontext_nach_abriss_bringt_tracks_und_zeitlinien_ohne_journaleintrag() {
        let (leitung, _ausgang) = modellleitung();
        let vorher = leitung.verlauf(None, None, 100);
        verteile(
            &leitung.gemeinsam,
            &json!({"type":"kontext","id":5,"ereignisse":[
                {"type":"seqZeitlinie","id":0,"adresse":255,"projekt":"Set","transportRevision":3},
                {"type":"trackLoaded","id":0,"deck":"b","track":{"name":"Bass.wav","generation":4}},
                {"type":"status"}]})
            .to_string(),
        );
        let z = schloss(&leitung.gemeinsam.zustand);
        assert_eq!(z.tracks[1].as_ref().unwrap()["name"], "Bass.wav");
        assert_eq!(z.zeitlinien[0]["projekt"], "Set");
        assert!(
            z.status.as_ref().unwrap().get("decks").is_none(),
            "Status kommt im Takt"
        );
        drop(z);
        assert_eq!(
            leitung.verlauf(None, None, 100)["eintraege"],
            vorher["eintraege"],
            "nachgeliefert, nicht neu geschehen"
        );
        schloss(&leitung.gemeinsam.zustand).kontext_id = Some(6);
        verteile(
            &leitung.gemeinsam,
            r#"{"type":"error","id":6,"code":"unbekannt","message":"kontextLesen?"}"#,
        );
        assert_eq!(
            leitung.verlauf(None, None, 100)["eintraege"],
            vorher["eintraege"],
            "die Absage einer alten Engine ist kein Fehler im Verlauf"
        );
        assert!(schloss(&leitung.gemeinsam.zustand).kontext_id.is_none());
    }

    #[test]
    fn mcp_endwarnung_statusverteiler_verarbeitet_den_latch_vor_der_fruehen_rueckgabe() {
        let (leitung, ausgang) = modellleitung();
        let mut punkt = json!({ "streamGeneration": 3, "quellenEpoche": 1,
            "blockFolge": 9, "gemessenNs": 100, "ausgabeRate": 48000,
            "restAusgabeFrames": 1440001, "ungueltigGrund": null,
            "warnFolge": 0, "letzteWarnung": null, "alterMs": 0 });
        let status = |m: &Value| {
            json!({ "type": "status", "decks": [{ "deck": "a", "restMessung": m }] }).to_string()
        };
        verteile(&leitung.gemeinsam, &status(&punkt));
        assert_eq!(leitung.beobachtungs_marke(), 0);
        punkt["gemessenNs"] = json!(101);
        punkt["restAusgabeFrames"] = json!(1440000);
        let mut warnung = punkt.clone();
        for feld in ["warnFolge", "letzteWarnung", "alterMs"] {
            warnung.as_object_mut().unwrap().remove(feld);
        }
        punkt["warnFolge"] = json!(1);
        punkt["letzteWarnung"] = warnung;
        verteile(&leitung.gemeinsam, &status(&punkt));
        let v = leitung.beobachtungen();
        assert_eq!(v["bisFolge"], 1);
        assert_eq!(v["ereignisse"][0]["quelle"], "adapter");
        assert_eq!(v["ereignisse"][0]["art"], "deckEndwarnung");
        assert_eq!(v["ereignisse"][0]["daten"]["messpunkt"]["blockFolge"], 9);
        assert_eq!(
            leitung.bild().unwrap().status["decks"][0]["restMessung"]["warnFolge"],
            1
        );
        assert!(
            ausgang.try_recv().is_err(),
            "Der Anschluss bestellt keine Enginebedienung."
        );
        verteile(&leitung.gemeinsam, &status(&punkt));
        assert_eq!(leitung.beobachtungs_marke(), 1);
    }

    #[test]
    fn mcp_endwarnung_keine_ableitung_vor_hello_oder_bei_fremdem_engineprotokoll() {
        let (leitung, _ausgang) = modellleitung();
        let status =
            json!({ "type": "status", "decks": [{ "deck": "a", "restMessung": {} }] }).to_string();
        schloss(&leitung.gemeinsam.zustand).verbunden = false;
        verteile(&leitung.gemeinsam, &status);
        assert_eq!(leitung.beobachtungs_marke(), 0);
        {
            let mut z = schloss(&leitung.gemeinsam.zustand);
            z.verbunden = true;
            z.protokoll_fremd = Some(PROTOKOLL + 1);
        }
        verteile(&leitung.gemeinsam, &status);
        assert_eq!(leitung.beobachtungs_marke(), 0);
    }

    #[test]
    fn mcp_exportgestartet_gehoert_zu_sitzung_auftrag_art_und_epoche() {
        let (leitung, ausgang) = modellleitung();
        let bezug = Arc::new(Mutex::new(None));
        let arbeit = {
            let leitung = leitung.clone();
            let bezug = bezug.clone();
            std::thread::spawn(move || {
                leitung.exportiere(
                    "schnittRendern",
                    json!({}),
                    &["schnittFertig", "error"],
                    Duration::from_secs(3),
                    &|b| *schloss(&bezug) = Some(b),
                )
            })
        };
        let sendung = ausgang.recv_timeout(Duration::from_secs(2)).unwrap();
        let gesendet: Value = serde_json::from_str(&sendung.text).unwrap();
        let id = gesendet["id"].as_u64().unwrap();
        let richtig = json!({ "type": "exportGestartet", "exportId": 88, "art": "schnitt", "sitzung": 7, "auftrag": id });
        for (feld, falsch) in [
            ("sitzung", json!(8)),
            ("auftrag", json!(id + 1)),
            ("art", json!("muster")),
            ("exportId", json!(0)),
        ] {
            let mut e = richtig.clone();
            e[feld] = falsch;
            verteile(&leitung.gemeinsam, &e.to_string());
            assert!(schloss(&bezug).is_none(), "fremde Startquittung: {e}");
        }
        // Auch eine passende Zahl aus einer anderen Epoche begruendet keinen Besitz.
        schloss(&leitung.gemeinsam.zustand).verbindung = 2;
        verteile(&leitung.gemeinsam, &richtig.to_string());
        assert!(schloss(&bezug).is_none());
        schloss(&leitung.gemeinsam.zustand).verbindung = 1;
        verteile(&leitung.gemeinsam, &richtig.to_string());
        let mut doppelt = richtig.clone();
        doppelt["exportId"] = json!(99);
        verteile(&leitung.gemeinsam, &doppelt.to_string());
        assert_eq!(
            schloss(&leitung.gemeinsam.zustand).wartende.len(),
            1,
            "Start beendet den Wartenden nicht"
        );
        verteile(
            &leitung.gemeinsam,
            &json!({ "type": "schnittFertig", "id": id, "pfad": "eigen.wav" }).to_string(),
        );
        assert_eq!(arbeit.join().unwrap().unwrap()["pfad"], "eigen.wav");
        assert_eq!(
            schloss(&bezug).as_ref().unwrap().export_id,
            88,
            "keine zweite oder geratene Nummer"
        );
        assert!(schloss(&leitung.gemeinsam.zustand).wartende.is_empty());
    }

    #[test]
    fn mcp_cancel_prueft_epoche_unter_dem_bestellschloss_und_vor_socketversand() {
        let (leitung, ausgang) = modellleitung();
        let bezug = ExportBezug {
            export_id: 88,
            art: "schnitt".into(),
            sitzung: 7,
            auftrag: 1,
            verbindung: 1,
        };
        schloss(&leitung.gemeinsam.zustand).verbindung = 2;
        assert_eq!(
            leitung.export_abbrechen(&bezug, Duration::from_secs(1)),
            Err(LeitungsFehler::Abgerissen)
        );
        assert!(
            ausgang.try_recv().is_err(),
            "alte Nummer geht nicht an neue Engine"
        );
        let aktuell = ExportBezug {
            verbindung: 2,
            ..bezug
        };
        let arbeit = {
            let leitung = leitung.clone();
            std::thread::spawn(move || leitung.export_abbrechen(&aktuell, Duration::from_secs(3)))
        };
        let sendung = ausgang.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(sendung_passt(
            &schloss(&leitung.gemeinsam.zustand),
            &sendung
        ));
        let wert: Value = serde_json::from_str(&sendung.text).unwrap();
        assert_eq!(wert["exportId"], 88);
        {
            let mut z = schloss(&leitung.gemeinsam.zustand);
            z.verbindung = 3;
            assert!(
                !sendung_passt(&z, &sendung),
                "Reconnect nach Bestellung verwirft alte Sendung"
            );
            z.wartende.clear();
        }
        assert_eq!(arbeit.join().unwrap(), Err(LeitungsFehler::Abgerissen));
        leitung
            .gemeinsam
            .naechste_id
            .store(u32::MAX, Ordering::Relaxed);
        assert!(
            leitung
                .befehl("play", json!({}), &["ok"], Duration::from_secs(1))
                .is_err()
        );
        assert!(
            ausgang.try_recv().is_err(),
            "Befehlsnummer darf nicht wiederkehren"
        );
    }

    #[derive(Debug, Clone)]
    struct Begruessung {
        pfad: String,
        origin: String,
        host: String,
        /// Der Kopf `User-Agent`.
        gegenstelle: String,
    }

    /// Alles in `Arc`, damit die Verbindungsfäden und der Test dieselben Schalter
    /// sehen.
    #[derive(Clone)]
    struct Kontext {
        marke: Arc<Mutex<String>>,
        protokoll: Arc<AtomicU32>,
        begruessungen: Arc<Mutex<Vec<Begruessung>>>,
        befehle: Arc<Mutex<Vec<Value>>>,
        abreissen: Arc<AtomicBool>,
        schweigen: Arc<AtomicBool>,
        /// Liest nichts mehr und beantwortet darum auch keinen Ping: eine Engine, deren Verbindung haengt.
        taub: Arc<AtomicBool>,
        pings: Arc<AtomicU32>,
        ende: Arc<AtomicBool>,
        /// Die Nummer des Streamaufbaus im Statusbericht (`ereignisse.streamEpoche`).
        /// Ab 2 trägt die Antwort `einstellungen` eine Absage des Kopfhörerwegs.
        epoche: Arc<AtomicU32>,
    }

    /// Eine kleine Engine für den Kern: Sie spricht auf einem Loopback-Port
    /// HTTP (die Seite mit der Marke) und den WebSocket (`/ws`), prüft die
    /// Marke wie die echte, schickt `hello`, Statusberichte und beantwortet
    /// ein paar Befehle.
    struct Testserver {
        adresse: String,
        k: Kontext,
    }

    impl Testserver {
        fn starten(marke: &str) -> Self {
            Self::auf("127.0.0.1:0", marke)
        }

        fn auf(adresse: &str, marke: &str) -> Self {
            let lauscher = TcpListener::bind(adresse).expect("Port");
            lauscher.set_nonblocking(true).expect("nicht blockierend");
            let adresse = lauscher.local_addr().expect("Adresse").to_string();
            let k = Kontext {
                marke: Arc::new(Mutex::new(marke.to_string())),
                protokoll: Arc::new(AtomicU32::new(PROTOKOLL)),
                begruessungen: Arc::new(Mutex::new(Vec::new())),
                befehle: Arc::new(Mutex::new(Vec::new())),
                abreissen: Arc::new(AtomicBool::new(false)),
                schweigen: Arc::new(AtomicBool::new(false)),
                taub: Arc::new(AtomicBool::new(false)),
                pings: Arc::new(AtomicU32::new(0)),
                ende: Arc::new(AtomicBool::new(false)),
                epoche: Arc::new(AtomicU32::new(1)),
            };
            let fuer_faden = k.clone();
            std::thread::spawn(move || {
                while !fuer_faden.ende.load(Ordering::SeqCst) {
                    match lauscher.accept() {
                        Ok((strom, _)) => {
                            let k = fuer_faden.clone();
                            std::thread::spawn(move || bediene(strom, &k));
                        }
                        Err(_) => std::thread::sleep(Duration::from_millis(2)),
                    }
                }
            });
            Self { adresse, k }
        }

        fn neue_marke(&self, marke: &str) {
            *self.k.marke.lock().expect("Marke") = marke.to_string();
        }

        fn begruessungen(&self) -> Vec<Begruessung> {
            self.k.begruessungen.lock().expect("Begrüssungen").clone()
        }

        fn befehle(&self) -> Vec<Value> {
            self.k.befehle.lock().expect("Befehle").clone()
        }
    }

    impl Drop for Testserver {
        fn drop(&mut self) {
            self.k.ende.store(true, Ordering::SeqCst);
        }
    }

    /// Entscheidet an der ersten Zeile: WebSocket oder die Seite mit der Marke.
    fn bediene(strom: TcpStream, k: &Kontext) {
        strom.set_nonblocking(false).ok();
        strom.set_read_timeout(Some(Duration::from_secs(3))).ok();
        let mut puffer = [0u8; 256];
        let mut n = 0;
        for _ in 0..400 {
            match strom.peek(&mut puffer) {
                Ok(m) if m >= 8 => {
                    n = m;
                    break;
                }
                Ok(_) => std::thread::sleep(Duration::from_millis(5)),
                Err(_) => return,
            }
        }
        if puffer[..n].starts_with(b"GET /ws") {
            websocket(strom, k);
        } else {
            seite(strom, k);
        }
    }

    /// `GET /` — die Seite mit der Marke, wie die Engine sie ausliefert.
    fn seite(mut strom: TcpStream, k: &Kontext) {
        use std::io::{Read, Write};
        let mut kopf = Vec::new();
        let mut stueck = [0u8; 1024];
        while !kopf.windows(4).any(|f| f == b"\r\n\r\n") {
            match strom.read(&mut stueck) {
                Ok(0) | Err(_) => break,
                Ok(n) => kopf.extend_from_slice(&stueck[..n]),
            }
        }
        let marke = k.marke.lock().expect("Marke").clone();
        let rumpf =
            format!("<script id=\"hades-token\" type=\"application/json\">\"{marke}\"</script>");
        let antwort = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{rumpf}",
            rumpf.len()
        );
        strom.write_all(antwort.as_bytes()).ok();
    }

    // Den Rückgabetyp des Rückrufs schreibt `tungstenite::handshake::server::Callback`
    // vor (`Result<Response, ErrorResponse>`); ihn zu boxen steht nicht in unserer Hand.
    #[allow(clippy::result_large_err)]
    fn websocket(strom: TcpStream, k: &Kontext) {
        let gueltig = k.marke.lock().expect("Marke").clone();
        let aufzeichnung = Arc::clone(&k.begruessungen);
        let rueckruf =
            move |anfrage: &Request, antwort: Response| -> Result<Response, ErrorResponse> {
                let kopf = |name: &str| {
                    anfrage
                        .headers()
                        .get(name)
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("")
                        .to_string()
                };
                let pfad = anfrage.uri().to_string();
                aufzeichnung
                    .lock()
                    .expect("Begrüssungen")
                    .push(Begruessung {
                        pfad: pfad.clone(),
                        origin: kopf("origin"),
                        host: kopf("host"),
                        gegenstelle: kopf("user-agent"),
                    });
                if pfad.contains(&format!("token={gueltig}")) {
                    Ok(antwort)
                } else {
                    let mut nein = ErrorResponse::new(Some("Token ungültig".to_string()));
                    *nein.status_mut() = StatusCode::FORBIDDEN;
                    Err(nein)
                }
            };
        let Ok(mut ws) = tungstenite::accept_hdr(strom, rueckruf) else {
            return;
        };
        let hello = json!({
            "type": "hello",
            "protocolVersion": k.protokoll.load(Ordering::SeqCst),
            "engineVersion": "test",
            "sessionId": 7,
            "maxKanaele": 16,
            "stumm": true
        });
        if !sende(&mut ws, hello.to_string()) {
            return;
        }
        let geladen = json!({
            "type": "trackLoaded", "id": 0, "deck": "b",
            "track": { "name": "b.wav", "dauerS": 8.0 }
        });
        if !sende(&mut ws, geladen.to_string()) {
            return;
        }
        ws.get_mut().set_nonblocking(true).ok();
        let mut zaehler = 0u64;
        let mut naechster = Instant::now();
        loop {
            if k.ende.load(Ordering::SeqCst) || k.abreissen.swap(false, Ordering::SeqCst) {
                // Ohne Abschiedsgruss weg: so reisst eine Verbindung ab.
                return;
            }
            if k.taub.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(2));
                continue;
            }
            if !k.schweigen.load(Ordering::SeqCst) && Instant::now() >= naechster {
                zaehler += 1;
                let status = json!({
                    "type": "status",
                    "herzschlag": zaehler,
                    "decks": [{ "deck": "a", "hatTrack": false, "laeuft": false }],
                    "ereignisse": { "streamEpoche": k.epoche.load(Ordering::SeqCst) }
                });
                if !sende(&mut ws, status.to_string()) {
                    return;
                }
                naechster = Instant::now() + Duration::from_millis(40);
            }
            match ws.read() {
                Ok(Message::Text(text)) => {
                    let Ok(befehl) = serde_json::from_str::<Value>(text.as_str()) else {
                        continue;
                    };
                    k.befehle.lock().expect("Befehle").push(befehl.clone());
                    let id = befehl["id"].clone();
                    let antwort = match befehl["type"].as_str() {
                        Some("getSettings") if k.epoche.load(Ordering::SeqCst) >= 2 => json!({
                            "type": "einstellungen", "id": id,
                            "mischung": { "crossfader": 0.0, "deckGainDb": [-3.0, -3.0] },
                            "aktiv": "Lautsprecher", "cueWeg": "aus",
                            "cueFehler": "Der Kopfhörer-Ausgang ist nicht mehr da."
                        }),
                        Some("getSettings") => json!({
                            "type": "einstellungen", "id": id,
                            "mischung": { "crossfader": 0.0, "deckGainDb": [-3.0, -3.0] }
                        }),
                        Some("play") if befehl["deck"] == "z" => json!({
                            "type": "error", "id": id,
                            "code": "badRequest", "message": "Kein Deck z"
                        }),
                        _ => json!({ "type": "ok", "id": id, "echo": befehl["n"].clone() }),
                    };
                    if !sende(&mut ws, antwort.to_string()) {
                        return;
                    }
                }
                // Das Pong legt tungstenite selbst in den Ausgang (wie bei der echten Engine).
                Ok(Message::Ping(_)) => {
                    k.pings.fetch_add(1, Ordering::SeqCst);
                }
                Ok(_) => {}
                Err(WsFehler::Io(fehler)) if fehler.kind() == ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(_) => return,
            }
        }
    }

    /// `WouldBlock` heisst: im Puffer, geht mit dem nächsten Schreiben hinaus.
    fn sende(ws: &mut WebSocket<TcpStream>, text: String) -> bool {
        match ws.send(Message::text(text)) {
            Ok(()) => true,
            Err(WsFehler::Io(fehler)) => fehler.kind() == ErrorKind::WouldBlock,
            Err(_) => false,
        }
    }

    /// Wartet, bis die Bedingung gilt — höchstens `sekunden`.
    fn warte_auf(sekunden: u64, bedingung: impl Fn() -> bool) -> bool {
        let ende = Instant::now() + Duration::from_secs(sekunden);
        while Instant::now() < ende {
            if bedingung() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        bedingung()
    }

    fn leitung_zu(server: &Testserver) -> WsLeitung {
        WsLeitung::starten(Arc::new(Zugang::neu(&server.adresse, None)), 4711).expect("Faden")
    }

    #[test]
    fn mcp_ws_handschlag_traegt_origin_host_und_marke_und_liest_hello() {
        let server = Testserver::starten("m1");
        let leitung = leitung_zu(&server);
        let bild = leitung.bild().expect("verbunden");
        let gruesse = server.begruessungen();
        assert_eq!(gruesse.len(), 1, "genau eine Verbindung: {gruesse:?}");
        assert!(gruesse[0].pfad.contains("/ws?token=m1"), "{:?}", gruesse[0]);
        assert_eq!(gruesse[0].origin, format!("http://{}", server.adresse));
        assert_eq!(gruesse[0].host, server.adresse);
        assert_eq!(bild.hello.protokoll, PROTOKOLL);
        assert_eq!(bild.hello.sitzung, 7);
        assert!(bild.hello.stumm, "die stumme Engine sagt es im hello");
        assert_eq!(bild.hello.max_kanaele, 16);
        assert_eq!(bild.status["type"], "status");
        assert!(warte_auf(3, || leitung
            .bild()
            .is_ok_and(|b| b.mischung.is_some())));
        // Die Trackangaben des Decks b stehen im Cache; das Deck a hat keine.
        let bild = leitung.bild().expect("Bild");
        assert_eq!(bild.tracks[1].as_ref().expect("b")["name"], "b.wav");
        assert!(bild.tracks[0].is_none());
    }

    #[test]
    fn mcp_ws_status_zaehler_waechst_mit_dem_strom() {
        let server = Testserver::starten("m1");
        let leitung = leitung_zu(&server);
        let erster = leitung.bild().expect("Bild").status_nr;
        let spaeter = leitung
            .warte(&|b| b.status_nr >= erster + 3, Duration::from_secs(3))
            .expect("der Strom läuft");
        assert!(spaeter.status_nr >= erster + 3);
        assert!(spaeter.alter < Duration::from_secs(1));
        // Kontrolle: Eine Bedingung, die nie wahr wird, endet mit der Frist.
        let fehler = leitung
            .warte(&|_| false, Duration::from_millis(150))
            .expect_err("nie wahr");
        assert_eq!(fehler, LeitungsFehler::Frist);
    }

    #[test]
    fn mcp_ws_fragt_die_einstellungen_neu_wenn_die_ausgabe_umgebaut_ist() {
        // Gerät, Wege und ihre Absagen schickt die Engine nur dem, der fragt.
        let server = Testserver::starten("m1");
        let leitung = leitung_zu(&server);
        assert!(warte_auf(3, || leitung
            .bild()
            .is_ok_and(|b| b.einstellungen.is_some())));
        let fragen = || {
            server
                .befehle()
                .iter()
                .filter(|b| b["type"] == "getSettings")
                .count()
        };
        let ruhe = |berichte: u64| {
            let nr = leitung.bild().expect("Bild").status_nr;
            leitung
                .warte(&|b| b.status_nr >= nr + berichte, Duration::from_secs(5))
                .expect("der Strom läuft");
        };
        assert_eq!(fragen(), 1, "beim Verbinden einmal");
        assert!(
            leitung.bild().expect("Bild").einstellungen.expect("da")["cueFehler"].is_null(),
            "am Anfang ist der Kopfhörerweg heil"
        );
        // Kontrolle zuerst: Im ruhigen Strom fragt der Draht nicht noch einmal -
        // `getSettings` zählt in der Engine die Geräte auf.
        ruhe(20);
        assert_eq!(fragen(), 1);
        // Die Ausgabe wird neu aufgebaut: Die Streamepoche wechselt.
        server.k.epoche.store(2, Ordering::SeqCst);
        assert!(
            warte_auf(3, || fragen() == 2),
            "nach dem Umbau eine neue Frage: {}",
            fragen()
        );
        // Die Antwort steht im Bild - die Übersicht kann die Absage nennen.
        assert!(warte_auf(3, || {
            leitung.bild().is_ok_and(|b| {
                b.einstellungen
                    .is_some_and(|e| e["cueFehler"] == "Der Kopfhörer-Ausgang ist nicht mehr da.")
            })
        }));
        ruhe(20);
        assert_eq!(fragen(), 2);
        let verlauf = leitung.verlauf(None, None, 40);
        let zeilen = verlauf["eintraege"].as_array().expect("Liste");
        assert_eq!(zeilen.len(), 1, "{verlauf}");
        assert_eq!(zeilen[0]["was"], "ausgabeNeuAufgebaut");
        assert_eq!(zeilen[0]["wer"], "unbekannt");
    }

    #[test]
    fn mcp_ws_befehl_wird_seiner_antwort_zugeordnet() {
        let server = Testserver::starten("m1");
        let leitung = leitung_zu(&server);
        leitung.bild().expect("verbunden");
        let ok = leitung
            .befehl(
                "play",
                json!({ "deck": "a", "n": 5 }),
                &["ok", "error"],
                Duration::from_secs(3),
            )
            .expect("Antwort");
        assert_eq!(ok["type"], "ok");
        assert_eq!(ok["echo"], 5);
        let gesendet = server.befehle();
        let play = gesendet.iter().find(|b| b["type"] == "play").expect("play");
        assert_eq!(play["deck"], "a");
        assert!(play["id"].is_u64(), "die id vergibt der Draht: {play}");

        // Die Absage der Engine ist eine Antwort, kein Fehler des Drahtes.
        let nein = leitung
            .befehl(
                "play",
                json!({ "deck": "z" }),
                &["ok", "error"],
                Duration::from_secs(3),
            )
            .expect("Antwort");
        assert_eq!(nein["type"], "error");
        assert_eq!(nein["message"], "Kein Deck z");

        // Acht Fäden zugleich: Jeder bekommt genau seine Antwort zurück.
        std::thread::scope(|s| {
            for n in 0..8 {
                let leitung = &leitung;
                s.spawn(move || {
                    let antwort = leitung
                        .befehl(
                            "pause",
                            json!({ "deck": "a", "n": n }),
                            &["ok"],
                            Duration::from_secs(5),
                        )
                        .expect("Antwort");
                    assert_eq!(antwort["echo"], n, "die Antwort gehört einem anderen");
                });
            }
        });
    }

    #[test]
    fn mcp_ws_antwort_der_falschen_art_laesst_den_wartenden_warten() {
        let server = Testserver::starten("m1");
        let leitung = leitung_zu(&server);
        leitung.bild().expect("verbunden");
        // Der Server antwortet auf play mit `ok`; wer nur auf `pong` wartet,
        // bekommt die Frist — nicht das falsche Ereignis.
        let fehler = leitung
            .befehl(
                "play",
                json!({ "deck": "a" }),
                &["pong"],
                Duration::from_millis(300),
            )
            .expect_err("falsche Art");
        assert_eq!(fehler, LeitungsFehler::Frist);
    }

    #[test]
    fn mcp_ws_nach_abriss_kommt_die_verbindung_mit_frischer_marke_wieder() {
        let server = Testserver::starten("m1");
        let leitung = leitung_zu(&server);
        leitung.bild().expect("verbunden");
        // Die Engine „startet neu“: andere Marke, alte Verbindung weg.
        server.neue_marke("m2");
        server.k.abreissen.store(true, Ordering::SeqCst);
        assert!(
            warte_auf(8, || server.begruessungen().len() >= 2),
            "es gab keinen zweiten Verbindungsaufbau: {:?}",
            server.begruessungen()
        );
        let gruesse = server.begruessungen();
        assert!(gruesse[0].pfad.contains("token=m1"));
        assert!(
            gruesse[1].pfad.contains("token=m2"),
            "der zweite Aufbau trägt die frische Marke: {:?}",
            gruesse[1]
        );
        assert!(warte_auf(5, || leitung.bild().is_ok()), "wieder verbunden");
    }

    #[test]
    fn mcp_ws_wartender_bekommt_den_abriss_gemeldet() {
        let server = Testserver::starten("m1");
        let leitung = leitung_zu(&server);
        leitung.bild().expect("verbunden");
        // Der Server beantwortet `warten` nie und reisst stattdessen ab.
        let k = server.k.clone();
        let reisser = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            k.abreissen.store(true, Ordering::SeqCst);
        });
        let fehler = leitung
            .befehl(
                "play",
                json!({ "deck": "a" }),
                &["gibtes"],
                Duration::from_secs(5),
            )
            .expect_err("die Verbindung riss");
        reisser.join().expect("Faden");
        assert_eq!(fehler, LeitungsFehler::Abgerissen);
    }

    #[test]
    fn mcp_ws_ohne_engine_startet_der_draht_und_findet_sie_spaeter() {
        // Ein freier Port, an dem noch niemand lauscht.
        let adresse = {
            let l = TcpListener::bind("127.0.0.1:0").expect("Port");
            l.local_addr().expect("Adresse").to_string()
        };
        let leitung =
            WsLeitung::starten(Arc::new(Zugang::neu(&adresse, None)), 4711).expect("Faden startet");
        let fehler = leitung.bild().expect_err("keine Engine");
        let LeitungsFehler::Getrennt(grund) = &fehler else {
            panic!("erwartet wurde Getrennt: {fehler:?}");
        };
        assert!(grund.contains(&adresse), "{grund}");
        assert!(
            fehler.satz().contains("Läuft DJ HADES"),
            "{}",
            fehler.satz()
        );
        let befehl = leitung.befehl("play", json!({}), &["ok"], Duration::from_secs(1));
        assert!(matches!(befehl, Err(LeitungsFehler::Getrennt(_))));

        // Jetzt kommt die Engine: Der Draht findet sie selbst.
        let _server = Testserver::auf(&adresse, "m1");
        assert!(
            warte_auf(10, || leitung.bild().is_ok()),
            "der Draht hat die später gestartete Engine nicht gefunden"
        );
    }

    #[test]
    fn mcp_ws_fremdes_protokoll_wird_benannt_und_nicht_bedient() {
        let server = Testserver::starten("m1");
        server.k.protokoll.store(4, Ordering::SeqCst);
        let leitung = leitung_zu(&server);
        let fehler = leitung.bild().expect_err("fremdes Protokoll");
        assert_eq!(fehler, LeitungsFehler::Protokoll(4));
        assert!(fehler.satz().contains("Protokoll 4"), "{}", fehler.satz());
        let befehl = leitung.befehl("play", json!({}), &["ok"], Duration::from_secs(1));
        assert_eq!(befehl, Err(LeitungsFehler::Protokoll(4)));
        assert!(
            server.befehle().iter().all(|b| b["type"] != "play"),
            "an eine fremde Engine geht kein Befehl"
        );
    }

    #[test]
    fn mcp_ws_stille_verbindung_wird_erneuert() {
        let server = Testserver::starten("m1");
        let leitung = WsLeitung::starten_mit(
            Arc::new(Zugang::neu(&server.adresse, None)),
            Duration::from_millis(400),
            4711,
        )
        .expect("Faden");
        leitung.bild().expect("verbunden");
        server.k.taub.store(true, Ordering::SeqCst);
        server.k.schweigen.store(true, Ordering::SeqCst);
        assert!(
            warte_auf(8, || server.begruessungen().len() >= 2),
            "die tote Verbindung wurde nicht erneuert"
        );
        server.k.schweigen.store(false, Ordering::SeqCst);
        server.k.taub.store(false, Ordering::SeqCst);
        assert!(warte_auf(5, || leitung.bild().is_ok()));
    }

    /// Der Adapter fragt per Ping und haelt die Verbindung, statt sie alle `stille` neu aufzubauen. Kontrolle ist
    /// der Test darueber: Derselbe Server, der auch den Ping nicht beantwortet, wird erneuert.
    #[test]
    fn mcp_ws_engine_ohne_status_aber_mit_pong_bleibt_verbunden() {
        let server = Testserver::starten("m1");
        let leitung = WsLeitung::starten_mit(
            Arc::new(Zugang::neu(&server.adresse, None)),
            Duration::from_millis(400),
            4711,
        )
        .expect("Faden");
        leitung.bild().expect("verbunden");
        assert_eq!(
            server.begruessungen()[0].gegenstelle,
            "hades-mcp",
            "der Adapter nennt sich"
        );
        server.k.schweigen.store(true, Ordering::SeqCst);
        // Fuenfmal die Stille: Ohne Ping waere die Verbindung bis hier mehrfach erneuert.
        std::thread::sleep(Duration::from_millis(2000));
        assert_eq!(
            server.begruessungen().len(),
            1,
            "eine lebende Engine ohne Statusbericht wurde neu verbunden"
        );
        assert!(
            server.k.pings.load(Ordering::SeqCst) >= 2,
            "der Adapter hat nicht per Ping gefragt"
        );
        server.k.schweigen.store(false, Ordering::SeqCst);
        assert!(warte_auf(5, || leitung.bild().is_ok()));
    }

    #[test]
    fn mcp_ws_der_abstand_der_versuche_waechst_bis_fuenf_sekunden_und_nicht_darueber() {
        // Die Folge der Wartezeiten bei einem Ausfall, der nicht endet.
        let mut warte = WARTE_ANFANG;
        let mut folge = vec![warte.as_millis()];
        for _ in 0..9 {
            warte = naechste_wartezeit(warte);
            folge.push(warte.as_millis());
        }
        assert_eq!(
            folge,
            [100, 200, 400, 800, 1600, 3200, 5000, 5000, 5000, 5000],
            "verdoppelt, ab 5 s nicht mehr"
        );
        assert_eq!(WARTE_HOECHSTENS, Duration::from_secs(5));
        // Auch von weit darueber kommt nie mehr als die Obergrenze heraus.
        assert_eq!(
            naechste_wartezeit(Duration::from_secs(3600)),
            WARTE_HOECHSTENS
        );
    }

    #[test]
    fn mcp_ws_deck_index_kennt_a_bis_p() {
        assert_eq!(deck_index("a"), Some(0));
        assert_eq!(deck_index("p"), Some(15));
        assert_eq!(deck_index("q"), None, "einer über dem letzten");
        assert_eq!(deck_index("A"), None, "Grossbuchstabe ist nicht dasselbe");
        assert_eq!(deck_index(""), None);
        assert_eq!(deck_index("ab"), None);
    }
}
