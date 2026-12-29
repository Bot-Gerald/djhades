//! Der Verlauf: das Gedächtnis des Adapters.
//!
//! Warum es das gibt. `zustand` zeigt, was *jetzt* gilt. Der Adapter hält die
//! WebSocket-Verbindung ohnehin und bekommt jeden Statusbericht; dieses Modul
//! schreibt daraus ein Journal, auch wenn gerade niemand fragt.
//!
//! Woraus es entsteht.

use std::collections::{HashMap, VecDeque};

use serde_json::{Map, Value, json};

use crate::Dienst;
use crate::ws::{MAX_KANAELE, deck_index};
use crate::zustand::{TITEL_MAX, bereinige, kuerzel, runde};

pub const RING_MAX: usize = 512;
/// Wie viele Zeilen eine Antwort ohne Wunsch nennt, und wie viele höchstens.
pub const ANTWORT_VORGABE: usize = 40;
pub const ANTWORT_MAX: usize = 100;
/// Wie lange ein Regler stillstehen muss, bevor seine Fahrt als beendet gilt:
/// sieben Statustakte. Kürzer zerlegte eine langsame Handbewegung in Stücke,
/// länger hielte einen Eintrag unnötig zurück.
pub const FAHRT_RUHE_MS: u64 = 700;
/// Wie lange ein eigener Befehl eine Änderung erklären darf. Der Spiegel der Regler
/// kommt höchstens einmal je Statustakt (100 ms), der Statusbericht läuft dem
/// Callback um bis zu einen weiteren nach.
pub const WER_FENSTER_MS: u64 = 1_500;
/// Wie lange ein eigenes `loadTrack` das Laden erklärt: Dekodieren und Analysieren
/// dauern Sekunden, und `deck_laden` wartet bis zu so lange auf den Track
/// (`LADE_FRIST` in live.rs). Der Befehl ist verbraucht, sobald der Track da ist.
/// Er erklärt nur das Laden selbst (`geladen`, `entladen`) — nie eine
/// Transporthandlung.
pub const LADE_FENSTER_MS: u64 = 60_000;
/// Ab welcher Abweichung von der erwarteten Position ein Sprung gilt (Sekunden).
/// Ein Statustakt mit Jitter erklärt höchstens rund 0,15 s; ein Beat-Jump um
/// einen Schlag ist bis 240 BPM grösser. Kleinere Sprünge sieht das Journal nicht.
pub const SPRUNG_S: f64 = 0.25;
/// Wie viele Schläge eine Korrektur des Sync-Wächters höchstens dauert
/// (`KORREKTUR_BEATS_MAX` in server/sync.rs). Danach stellt er das Tempo zurück.
pub const SYNC_BEATS: f64 = 8.0;
/// Die Ruhezeit einer Sync-Fahrt, wenn das Deck kein klingendes Tempo meldet.
pub const SYNC_RUHE_OHNE_TEMPO_MS: u64 = 10_000;
/// Länger als das hält der Wächter keine Korrektur (`KORREKTUR_DAUER_MAX_S`, 60 s).
pub const SYNC_RUHE_MAX_MS: u64 = 61_000;
/// Wie lange nach dem Anhalten-Zähler (`streamAbbrueche`) ein Anhalten noch
/// der Engine gehört: Zähler und Lauf sind zwei Zahlen des Callbacks, die der
/// Bericht bis zu einen Takt auseinander sieht.
pub const ABBRUCH_FENSTER_MS: u64 = 300;
pub const AUTOSTART_FENSTER_MS: u64 = 400;
/// Wie lange nach einem `geladen` die Folgen des Ladens auf demselben Deck
/// (Anhalten, Sprung an den Anfang, Tempo, Schleife, Hotcues) kein eigenes
/// Geschehen sind: Die Engine meldet die neue Ladegeneration aus dem Zustand
/// des Servers (`stream_bericht`: `griff.generation`), den Transport aus dem
/// Callback — bis zu einen Block später, also höchstens zwei Statustakte.
pub const LADE_NACHLAUF_MS: u64 = 300;
/// Wie lange nach dem letzten Bericht eines Umbaus der Ausgabe die Decks noch
/// als wiederhergestellt gelten: Die Engine schickt Laden, Tempo, Stelle,
/// Schleife und Play als eine Liste in den Ring (`geraetewechsel.rs`,
/// `deckbefehle`), und der Callback wendet sie im nächsten Block an.
pub const UMBAU_NACHLAUF_MS: u64 = 500;
/// Wie lange nach dem Einschalten von „Halten“ (`syncDauer`) eine Änderung am
/// Tempo des Decks die Folge dieses Schalters ist: `setSyncDauer` reiht den
/// driftfreien Tempofaktor selbst ein, auch im Stand (`server/ws.rs`). Der
/// Schalter steht sofort im Bericht (Zustand des Servers), das Tempo kommt aus
/// dem Callback — bis zu einen Block später, also höchstens zwei Statustakte.
pub const HALTEN_NACHLAUF_MS: u64 = 300;
pub const ENDE_NACHLAUF_MS: u64 = 300;
/// Wie lange nach einer Stellung, die das Journal schon einer Zeile zugeordnet hat,
/// eine weitere sichtbare Änderung derselben Art noch ihr gehört. Die Engine nennt
/// eine Stellung mit dem Befehl, der Callback wendet ihn bis zu eine Periode später
/// an: Zieht jemand einen Regler, steht die letzte Stellung schon in dem Bericht,
/// der noch die vorletzte Wirkung zeigt — die letzte folgt einen Bericht später,
/// ohne neue Nummer.
pub const STELL_NACHLAUF_MS: u64 = 300;
/// Wie lange nach einem `geladen` die Trackangaben (`trackLoaded`) den Titel
/// der Zeile noch nachtragen dürfen: Sie kommen als eigenes Ereignis und
/// können einen Bericht nach der neuen Ladegeneration eintreffen.
pub const TITEL_NACHLAUF_MS: u64 = 1_500;

/// Wie lange das Tempo eines Decks stillstehen muss, bevor eine Fahrt des
/// Sync-Wächters als beendet gilt: seine längste Korrektur (acht Schläge am
/// klingenden Tempo) und eine Sekunde dazu. So sind der Zug und das
/// Zurückstellen eine Fahrt.
pub fn sync_ruhe_ms(klingt_bpm: Option<f64>) -> u64 {
    match klingt_bpm.filter(|bpm| bpm.is_finite() && *bpm > 0.0) {
        Some(bpm) => {
            let ms = (SYNC_BEATS * 60_000.0 / bpm).ceil() as u64 + 1_000;
            ms.clamp(FAHRT_RUHE_MS, SYNC_RUHE_MAX_MS)
        }
        None => SYNC_RUHE_OHNE_TEMPO_MS,
    }
}

/// Die Bereiche, nach denen `verlauf` filtert.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sparte {
    Deck,
    Mixer,
    Sequenzer,
    Projekt,
    Aufnahme,
    Schnitt,
    Gesundheit,
    Engine,
}

impl Sparte {
    pub const WOERTER: [&'static str; 8] = [
        "deck",
        "mixer",
        "sequenzer",
        "projekt",
        "aufnahme",
        "schnitt",
        "gesundheit",
        "engine",
    ];

    pub fn wort(self) -> &'static str {
        match self {
            Self::Deck => "deck",
            Self::Mixer => "mixer",
            Self::Sequenzer => "sequenzer",
            Self::Projekt => "projekt",
            Self::Aufnahme => "aufnahme",
            Self::Schnitt => "schnitt",
            Self::Gesundheit => "gesundheit",
            Self::Engine => "engine",
        }
    }

    pub fn aus_wort(wort: &str) -> Option<Self> {
        [
            Self::Deck,
            Self::Mixer,
            Self::Sequenzer,
            Self::Projekt,
            Self::Aufnahme,
            Self::Schnitt,
            Self::Gesundheit,
            Self::Engine,
        ]
        .into_iter()
        .find(|s| s.wort() == wort)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wer {
    /// Diese Sitzung des Adapters, also der Agent: Ein eigener Befehl erklärt es.
    Du,
    /// Steht nur dort, wo die Engine die Änderung nicht von selbst macht.
    Mensch,
    /// Von selbst: ein Track ist zu Ende, der Sync-Wächter regelt, ein Deck
    /// gibt das Warten auf, ein Zähler ist gestiegen.
    Engine,
    /// Nicht zu entscheiden.
    Unbekannt,
}

impl Wer {
    pub(crate) fn wort(self) -> &'static str {
        match self {
            Self::Du => "du",
            Self::Mensch => "mensch",
            Self::Engine => "engine",
            Self::Unbekannt => "unbekannt",
        }
    }
}

/// Eine Zeile des Journals.
#[derive(Debug, Clone)]
pub struct Eintrag {
    /// Die laufende Nummer, in der Reihenfolge des Eintragens.
    pub nr: u64,
    pub zeit_ms: u64,
    pub sparte: Sparte,
    /// Woran: `a` bis `p`, `mixer`, `master`, `global`, ein Projektname …
    pub gegenstand: String,
    /// Was: die Tat oder der Regler, mit den Wörtern von `zustand` und der Werkzeuge.
    pub was: String,
    pub von: Value,
    pub nach: Value,
    pub wer: Wer,
    pub dauer_ms: Option<u64>,
    /// Zusätzliche Felder der Zeile (`beiS`, `projekt`, `ueber`, `durch` …).
    pub mehr: Vec<(&'static str, Value)>,
}

impl Eintrag {
    fn neu(zeit_ms: u64, sparte: Sparte, gegenstand: &str, was: &str) -> Self {
        Self {
            nr: 0,
            zeit_ms,
            sparte,
            gegenstand: gegenstand.to_string(),
            was: was.to_string(),
            von: Value::Null,
            nach: Value::Null,
            wer: Wer::Unbekannt,
            dauer_ms: None,
            mehr: Vec::new(),
        }
    }

    /// Die Zeile, wie das Modell sie liest. Leere Felder stehen nicht da.
    fn zeile(&self, jetzt_ms: u64) -> Value {
        let mut z = Map::new();
        let vor = jetzt_ms.saturating_sub(self.zeit_ms) as f64 / 1000.0;
        z.insert("vorS".to_string(), json!(runde(vor, 1)));
        z.insert("bereich".to_string(), json!(self.sparte.wort()));
        z.insert("gegenstand".to_string(), json!(self.gegenstand));
        z.insert("was".to_string(), json!(self.was));
        if !self.von.is_null() {
            z.insert("von".to_string(), self.von.clone());
        }
        if !self.nach.is_null() {
            z.insert("nach".to_string(), self.nach.clone());
        }
        for (name, wert) in &self.mehr {
            z.insert((*name).to_string(), wert.clone());
        }
        if let Some(ms) = self.dauer_ms.filter(|ms| *ms >= 100) {
            z.insert("dauerS".to_string(), json!(runde(ms as f64 / 1000.0, 1)));
        }
        z.insert("wer".to_string(), json!(self.wer.wort()));
        Value::Object(z)
    }
}

/// Ein Regler in Bewegung.
#[derive(Debug, Clone)]
struct Fahrt {
    sparte: Sparte,
    gegenstand: String,
    was: String,
    von: f64,
    nach: f64,
    extrem: f64,
    beginn_ms: u64,
    zuletzt_ms: u64,
    wer: Wer,
    stellen: i32,
    /// Wie lange der Wert stillstehen muss, bevor die Fahrt endet:
    /// [`FAHRT_RUHE_MS`], bei einer Sync-Fahrt [`sync_ruhe_ms`].
    ruhe_ms: u64,
    /// Eine Fahrt des Sync-Wächters (oder eines eigenen `syncPhase`).
    sync: bool,
    /// Der Wert vor dem jüngsten Schritt. Eine Phasenkorrektur ist ein
    /// Schritt weg und einer zurück auf genau diesen Wert
    /// (`Wachschritt::Beenden` stellt auf den Grundpitch, den die Engine beim
    /// Beginnen gemerkt hat).
    davor: f64,
}

impl Fahrt {
    /// Ob Anfang und Ende in der Genauigkeit der Anzeige derselbe Wert sind.
    fn steht_wieder(&self) -> bool {
        (self.von - self.nach).abs() < 0.5 * 10f64.powi(-self.stellen)
    }

    fn eintrag(&self) -> Eintrag {
        let mut e = Eintrag::neu(self.zuletzt_ms, self.sparte, &self.gegenstand, &self.was);
        // Ein Zähler (null Stellen) ist eine ganze Zahl, kein 5.0.
        let wert = |x: f64| {
            if self.stellen <= 0 {
                json!(x.round() as i64)
            } else {
                json!(runde(x, self.stellen))
            }
        };
        e.von = wert(self.von);
        e.nach = wert(self.nach);
        e.wer = self.wer;
        e.dauer_ms = Some(self.zuletzt_ms.saturating_sub(self.beginn_ms));
        // Lag der Regler unterwegs ausserhalb von Anfang und Ende (hin und zurück),
        // sagt die Zeile, wie weit.
        let (tief, hoch) = (self.von.min(self.nach), self.von.max(self.nach));
        let schwelle = 10f64.powi(-self.stellen);
        if self.extrem < tief - schwelle || self.extrem > hoch + schwelle {
            e.mehr
                .push(("ueber", json!(runde(self.extrem, self.stellen))));
        }
        if self.sync && self.wer != Wer::Unbekannt {
            // Wodurch: der Sync (der Wächter oder ein Phasen-Sync), nicht der
            // Tempo-Fader. Ist der Urheber nicht zu entscheiden, steht auch das
            // nicht fest: `unbekannt` trägt keine Behauptung daneben.
            e.mehr.push(("durch", json!("sync")));
        }
        e
    }
}

#[derive(Debug, Clone, PartialEq)]
struct DeckSpur {
    hat_track: bool,
    generation: Option<u64>,
    name: Option<String>,
    laeuft: bool,
    am_ende: bool,
    position_s: f64,
    pitch: f64,
    loop_an: bool,
    loop_von: f64,
    loop_bis: f64,
    hotcues: Vec<Option<f64>>,
    keylock: bool,
    sync_master: bool,
    sync_dauer: bool,
    folgt: bool,
    inhalt_sequenzer: bool,
    insert_an: bool,
    seq_laeuft: bool,
    abbrueche: u64,
    /// `gestellt` aus dem Deckobjekt: je Stellart, wer zuletzt gestellt hat. `None`:
    /// Die Engine nennt es nicht (sie ist älter) — dann gilt der Schluss aus den
    /// eigenen Befehlen.
    gestellt: Option<[Stellung; 5]>,
    /// Das klingende Tempo (`effektiveBpm`); `None` ohne Analyse.
    klingt_bpm: Option<f64>,
}

fn wahr(wert: &Value, pfad: &str) -> bool {
    wert.pointer(pfad).and_then(Value::as_bool).unwrap_or(false)
}

fn zahl(wert: &Value, pfad: &str) -> f64 {
    wert.pointer(pfad)
        .and_then(Value::as_f64)
        .filter(|x| x.is_finite())
        .unwrap_or(0.0)
}

fn ganz(wert: &Value, pfad: &str) -> u64 {
    wert.pointer(pfad).and_then(Value::as_u64).unwrap_or(0)
}

/// Das klingende Tempo eines Decks im Bericht (`effektiveBpm`). Die Engine
/// meldet es genau dann, wenn das Deck ein Beatgrid hat (`server/state.rs`:
/// `beatgrid(d).map(…)`) — und nur mit Beatgrid hat es eine Beatlage, an der
/// der Sync-Wächter regeln kann ([`Waechter`]).
fn klingt_bpm(d: &Value) -> Option<f64> {
    d.pointer("/effektiveBpm")
        .and_then(Value::as_f64)
        .filter(|bpm| bpm.is_finite() && *bpm > 0.0)
}

fn deck_spur(d: &Value, track: Option<&Value>) -> DeckSpur {
    let hat_track = wahr(d, "/hatTrack");
    DeckSpur {
        hat_track,
        generation: d.pointer("/ladeGeneration").and_then(Value::as_u64),
        name: track
            .filter(|_| hat_track)
            .and_then(|t| t.get("name"))
            .and_then(Value::as_str)
            .map(|n| bereinige(n, TITEL_MAX)),
        laeuft: wahr(d, "/laeuft"),
        am_ende: wahr(d, "/amEnde"),
        position_s: zahl(d, "/positionS"),
        pitch: zahl(d, "/pitchProzent"),
        loop_an: wahr(d, "/loopAn"),
        loop_von: zahl(d, "/loopVonS"),
        loop_bis: zahl(d, "/loopBisS"),
        hotcues: d
            .get("hotcues")
            .and_then(Value::as_array)
            .map(|h| h.iter().map(Value::as_f64).collect())
            .unwrap_or_default(),
        keylock: wahr(d, "/keylock"),
        sync_master: wahr(d, "/syncMaster"),
        sync_dauer: wahr(d, "/syncDauer"),
        folgt: wahr(d, "/folgtTempo"),
        inhalt_sequenzer: d.get("inhalt").and_then(Value::as_str) == Some("sequenzer"),
        insert_an: d
            .pointer("/kanalEffekt/umgangen")
            .and_then(Value::as_bool)
            .is_some_and(|umgangen| !umgangen),
        seq_laeuft: wahr(d, "/sequenzer/laeuft"),
        abbrueche: ganz(d, "/streamAbbrueche"),
        klingt_bpm: klingt_bpm(d),
        gestellt: stellungen(d),
    }
}

/// Die fünf Arten, für die die Engine einen Urheber nennt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stellart {
    Lauf = 0,
    Sprung = 1,
    Schleife = 2,
    Hotcue = 3,
    Tempo = 4,
}

const STELLARTEN: [&str; 5] = ["lauf", "sprung", "schleife", "hotcue", "tempo"];

/// Wen die Engine als Urheber nennt: eine Verbindung (`hello.sessionId`), sich
/// selbst oder niemanden, den sie kennt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Quelle {
    Sitzung(u64),
    Engine,
    Unbekannt,
}

fn quelle(wert: &Value) -> Quelle {
    match wert {
        Value::Number(n) => n.as_u64().map_or(Quelle::Unbekannt, Quelle::Sitzung),
        Value::String(s) if s == "engine" => Quelle::Engine,
        _ => Quelle::Unbekannt,
    }
}

/// Eine Art aus `gestellt`: die laufende Nummer der Stellung, ihr Urheber und
/// die letzte Verbindung davor (mit der Nummer ihrer Stellung).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stellung {
    nr: u64,
    von: Quelle,
    sitzung: Option<(u64, u64)>,
}

fn stellungen(d: &Value) -> Option<[Stellung; 5]> {
    let g = d.get("gestellt")?.as_object()?;
    Some(std::array::from_fn(|i| {
        let Some(z) = g.get(STELLARTEN[i]) else {
            return Stellung {
                nr: 0,
                von: Quelle::Unbekannt,
                sitzung: None,
            };
        };
        let nr = ganz(z, "/nr");
        let von = z.get("von").map_or(Quelle::Unbekannt, quelle);
        let sitzung = match von {
            Quelle::Sitzung(s) => Some((s, nr)),
            _ => z
                .get("sitzung")
                .and_then(Value::as_u64)
                .zip(z.get("sitzungNr").and_then(Value::as_u64)),
        };
        Stellung { nr, von, sitzung }
    }))
}

/// Was das Journal je Deck und Stellart nachhält: die zuletzt gesehene Nummer,
/// seit wann sie steht, und bis zu welcher Nummer schon eine Zeile erklärt ist.
#[derive(Debug, Clone, Copy, Default)]
struct Stellmerker {
    nr: u64,
    seit_ms: u64,
    verbraucht: u64,
    /// Wem die zuletzt erklärte Stellung gehörte ([`STELL_NACHLAUF_MS`]).
    wer: Option<Wer>,
    /// Die Nummer der letzten Stellung einer Verbindung, und seit wann sie steht.
    sitzung_nr: u64,
    sitzung_seit_ms: u64,
}

/// Was die Engine zum Urheber einer sichtbaren Änderung sagt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Feld {
    /// Sie nennt keine Urheber (ältere Engine): Es gilt der bisherige Schluss.
    Keins,
    /// Sie nennt Urheber, und niemand hat gestellt.
    Niemand,
    Wer(Wer),
}

/// Die Zähler des Statusberichts, deren Anstieg eine Störung ist: Zeiger,
/// Gegenstand, Wort.
const ZAEHLER: [(&str, &str, &str); 13] = [
    ("/audio/takt/luecken2", "audio", "aussetzer"),
    (
        "/audio/takt/deadlineUeberschreitungen",
        "audio",
        "deadlineUeberschreitungen",
    ),
    ("/audio/verworfeneBefehle", "audio", "verworfeneBefehle"),
    ("/audio/fehlerZaehler", "audio", "geraetefehler"),
    ("/audio/aufnahmeVerworfen", "aufnahme", "verworfeneSamples"),
    ("/cue/unterlauf", "cue", "unterlauf"),
    ("/cue/ueberlauf", "cue", "ueberlauf"),
    ("/booth/unterlauf", "booth", "unterlauf"),
    ("/booth/ueberlauf", "booth", "ueberlauf"),
    ("/mic/verworfen", "mikrofon", "verworfeneSamples"),
    ("/schnitt/unterlauf", "schnitt", "unterlauf"),
    ("/ereignisse/planUnterlaeufe", "studio", "planUnterlaeufe"),
    ("/ereignisse/planungsfehler", "studio", "planungsfehler"),
];

#[derive(Debug, Clone, PartialEq, Default)]
struct Rest {
    seq_laeuft: bool,
    seq_bpm: f64,
    seq_platz: Option<u64>,
    aufnahme: bool,
    aufnahme_fehler: bool,
    /// `None`: keine Fläche geladen.
    schnitt: Option<bool>,
    /// Der Abspielkopf des Schnitts steht am Ende der Fläche.
    schnitt_am_ende: bool,
    effekt: Option<String>,
    neuaufbau: bool,
    /// Die laufende Nummer des Streamaufbaus (`ereignisse.streamEpoche`): Sie
    /// wechselt bei jedem Neuaufbau der Ausgabe. `None` ohne Ausgabe.
    epoche: Option<u64>,
    /// Die Adressen der kanonischen Zeitlinien, die gerade laufen (0–15, 255 global).
    kopf: Vec<u8>,
    zaehler: Vec<u64>,
}

fn rest_von(status: &Value) -> Rest {
    Rest {
        seq_laeuft: wahr(status, "/sequenzer/laeuft"),
        seq_bpm: zahl(status, "/sequenzer/bpm"),
        seq_platz: status.pointer("/sequenzer/platz").and_then(Value::as_u64),
        aufnahme: wahr(status, "/audio/aufnahmeLaeuft"),
        aufnahme_fehler: status
            .pointer("/audio/aufnahmeFehler")
            .is_some_and(Value::is_string),
        schnitt: status
            .get("schnitt")
            .filter(|s| s.is_object())
            .map(|s| wahr(s, "/laeuft")),
        schnitt_am_ende: {
            let (frame, frames) = (
                ganz(status, "/schnitt/frame"),
                ganz(status, "/schnitt/frames"),
            );
            frames > 0 && frame >= frames
        },
        epoche: status
            .pointer("/ereignisse/streamEpoche")
            .and_then(Value::as_u64),
        effekt: (zahl(status, "/effekt/send") > 0.0).then(|| {
            status
                .pointer("/effekt/typ")
                .and_then(Value::as_str)
                .unwrap_or("effekt")
                .to_string()
        }),
        neuaufbau: wahr(status, "/audio/neuaufbau/laeuft"),
        kopf: status
            .get("seqPositionen")
            .and_then(Value::as_array)
            .map(|liste| {
                let mut adressen: Vec<u8> = liste
                    .iter()
                    .filter_map(|p| p.get("adresse").and_then(Value::as_u64))
                    .filter_map(|a| u8::try_from(a).ok())
                    .collect();
                adressen.sort_unstable();
                adressen.dedup();
                adressen
            })
            .unwrap_or_default(),
        zaehler: ZAEHLER
            .iter()
            .map(|(pfad, _, _)| ganz(status, pfad))
            .collect(),
    }
}

/// Der letzte bestätigte Stand einer kanonischen Zeitlinie (`seqZeitlinie`).
#[derive(Debug, Clone, PartialEq)]
struct Zeitlinie {
    aktiv: bool,
    projekt: Option<String>,
    transport: u64,
    sitzung: Option<u64>,
    zeit_ms: u64,
}

/// Ein Befehl, den diese Sitzung selbst gesendet hat.
#[derive(Debug, Clone)]
struct Eigener {
    zeit_ms: u64,
    typ: String,
    deck: Option<usize>,
    frist_ms: u64,
}

/// `0..15` → `a` bis `p`, `255` → `global`.
pub fn adresse_wort(adresse: u64) -> String {
    match usize::try_from(adresse) {
        Ok(i) if i < MAX_KANAELE => kuerzel(i),
        _ => "global".to_string(),
    }
}

/// Die Befehle, die den Lauf oder die Stelle eines Decks ändern — nach ihrer
/// Wirkung getrennt: Ein eigenes `play` erklärt kein Anhalten, ein eigenes
/// `pause` keinen Sprung. `loadTrack` steht in keiner (es erklärt nur das Laden,
/// [`LADEN`]) und `syncPhase` auch nicht: Es verzieht das Tempo, nicht den Kopf
/// ([`PITCH`]).
const ANLAUF: [&str; 1] = ["play"];
const HALT: [&str; 2] = ["pause", "stop"];
/// `stop` hält an und geht an den Anfang.
const SPRUNG: [&str; 4] = ["seek", "beatJump", "jumpHotcue", "stop"];
const LOOP: [&str; 3] = ["setBeatloop", "setLoop", "clearLoop"];
const HOTCUE: [&str; 2] = ["setHotcue", "clearHotcue"];
const LADEN: [&str; 2] = ["loadTrack", "unloadTrack"];
/// Was das Tempo eines Decks ändert: der Regler, die drei Sync-Griffe, der
/// neue Master (sein Tempo geht auf den Grundwert zurück) und das Gesamttempo
/// mit seinem Schalter.
const PITCH: [&str; 7] = [
    "setPitch",
    "syncTempo",
    "syncPhase",
    "setSyncDauer",
    "setSyncMaster",
    "setTempo",
    "setDeckFolgtTempo",
];
const SEQ_LAUF: [&str; 5] = [
    "seqStart",
    "seqStop",
    "seqZeitlinieAktivieren",
    "seqZeitlinieStopp",
    "seqAngleichen",
];
/// Ein Schalter eines Decks im Vergleich zweier Berichte: sein Wort, der alte
/// und der neue Stand, die Befehle, die ihn stellen, wessen Befehl zählt
/// (`None`: gleich für welches Deck) und ob auch ein Laden ihn umlegt.
type Schalterzeile = (
    &'static str,
    bool,
    bool,
    &'static [&'static str],
    Option<usize>,
    bool,
);
/// Ein stufenloser Regler des ganzen Pults im Spiegel: Wort, Gegenstand,
/// Zeiger, Stellen und die Befehle, die ihn stellen.
type Pultregler = (
    &'static str,
    &'static str,
    &'static str,
    i32,
    &'static [&'static str],
);

/// Was das Tempo des globalen Sequenzers ändert: sein Regler, der Angleich an
/// ein Deck, das Gesamttempo (dem er immer folgt) und ein geladener Projektklang.
const SEQ_BPM: [&str; 4] = [
    "seqBpm",
    "seqAngleichen",
    "setTempo",
    "seqZeitlinieAktivieren",
];

/// Das Journal.
pub struct Journal {
    /// Trennt die Marken verschiedener Adapterläufe: Eine Marke aus einem
    /// früheren Lauf zeigt auf Nummern, die es hier nicht gibt.
    kennung: u32,
    /// Die Sitzungsnummer, die der Adapter an jedes `PUT /projekt` hängt
    /// (`projektGeschrieben.sessionId`).
    put_sitzung: u32,
    /// Die Nummer dieser WebSocket-Verbindung (`hello.sessionId`).
    ws_sitzung: Option<u32>,
    eintraege: VecDeque<Eintrag>,
    naechste_nr: u64,
    fahrten: Vec<Fahrt>,
    decks: Vec<Option<DeckSpur>>,
    rest: Option<Rest>,
    mischung: Option<Value>,
    zeitlinien: HashMap<u64, Zeitlinie>,
    eigene: VecDeque<Eigener>,
    /// Empfangszeit des letzten Berichts und sein Zähler der Audio-Callbacks
    /// (`audio.herzschlag`) — der Zähler selbst, nicht mit der Periode
    /// malgenommen (siehe [`Journal::status`]).
    status_ms: Option<u64>,
    schlaege: Option<f64>,
    verbunden: bool,
    war_verbunden: bool,
    /// Nach `hello`, vor dem ersten Statusbericht: Was jetzt kommt, ist der
    /// Anfangsstand (nachgereichte Tracks und Zeitlinien), kein Geschehen.
    anlauf: bool,
    /// Solange dieser Bericht verglichen wird: Die Ausgabe wird gerade neu
    /// aufgebaut — was sich dabei ausserhalb der Decks ändert, hat keinen
    /// benennbaren Urheber.
    umbau: bool,
    umbau_ms: Option<u64>,
    /// Je Deck: wann sein Anhalten-Zähler (`streamAbbrueche`) zuletzt stieg.
    abbruch_ms: Vec<Option<u64>>,
    geladen: Vec<Option<u64>>,
    /// Je Deck: Das Tempo ist ohne eigenen Befehl in einem Zug gesprungen —
    /// der Wert davor und bis wann ein Zurückspringen auf ihn das Ende einer
    /// Phasenkorrektur sein kann.
    tempo_zug: Vec<Option<(f64, u64)>>,
    gehalten_ms: Vec<Option<u64>>,
    ende_ms: Vec<Option<u64>>,
    /// Wann zuletzt ein Deck angelaufen ist (für den Auto-Start der Aufnahme).
    deckstart_ms: Option<u64>,
    /// Je Deck und Stellart: was von `gestellt` schon gesehen und erklärt ist.
    stellspur: Vec<[Stellmerker; 5]>,
    /// `gestelltVon` des Ereignisses `mischungGeaendert`, das gerade verglichen wird.
    mischung_von: Option<Vec<Quelle>>,
}

impl Default for Journal {
    fn default() -> Self {
        Self::neu(0, 0)
    }
}

#[derive(Debug, Clone, Copy)]
struct Fahrtart {
    stellen: i32,
    /// `Some`: eine Sync-Fahrt mit dieser Ruhezeit.
    sync_ruhe_ms: Option<u64>,
}

impl Fahrtart {
    fn hand(stellen: i32) -> Self {
        Self {
            stellen,
            sync_ruhe_ms: None,
        }
    }
}

/// Halten, Master und Lauf stehen als Schalter im Statusbericht (`syncDauer`,
/// `syncMaster`, `laeuft`). Die Beatlage rechnet der Wächter aus dem Beatgrid des
/// Decks, und genau mit Beatgrid meldet der Bericht ein klingendes Tempo
/// ([`klingt_bpm`]).
///
/// `setSyncMaster` nimmt die Engine aber auch für ein Deck ohne Raster an, und
/// „Halten“ bleibt beim Wechsel des Masters stehen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Waechter {
    /// Nach dem neuen Bericht regelt er.
    Regelt,
    /// Nur nach dem alten: In diesem Takt hat das Deck oder sein Master angehalten, der
    /// Master ist weg — oder das Halten ist ausgegangen.
    Eben,
    /// Nach keinem von beiden: Er beginnt nichts.
    Ruht,
}

impl Waechter {
    /// `master_*`: das Deck, das nach dem alten und nach dem neuen Bericht
    /// Master ist, läuft und ein Raster hat.
    fn fuer(
        i: usize,
        alt: &DeckSpur,
        neu: &DeckSpur,
        master_alt: Option<usize>,
        master_neu: Option<usize>,
    ) -> Self {
        let regelt = |d: &DeckSpur, master: Option<usize>| {
            d.sync_dauer && d.laeuft && d.klingt_bpm.is_some() && master.is_some_and(|m| m != i)
        };
        if regelt(neu, master_neu) {
            Self::Regelt
        } else if regelt(alt, master_alt) {
            Self::Eben
        } else {
            Self::Ruht
        }
    }
}

impl Journal {
    pub fn neu(kennung: u32, put_sitzung: u32) -> Self {
        Self {
            kennung,
            put_sitzung,
            ws_sitzung: None,
            eintraege: VecDeque::new(),
            naechste_nr: 1,
            fahrten: Vec::new(),
            decks: Vec::new(),
            rest: None,
            mischung: None,
            zeitlinien: HashMap::new(),
            eigene: VecDeque::new(),
            status_ms: None,
            schlaege: None,
            verbunden: false,
            war_verbunden: false,
            anlauf: true,
            umbau: false,
            umbau_ms: None,
            abbruch_ms: vec![None; MAX_KANAELE],
            geladen: vec![None; MAX_KANAELE],
            tempo_zug: vec![None; MAX_KANAELE],
            gehalten_ms: vec![None; MAX_KANAELE],
            ende_ms: vec![None; MAX_KANAELE],
            deckstart_ms: None,
            stellspur: vec![[Stellmerker::default(); 5]; MAX_KANAELE],
            mischung_von: None,
        }
    }

    /// Hält nach, welche Stellungen die Engine nennt.
    fn stellungen_sehen(&mut self, i: usize, neu: &DeckSpur, basis: bool, jetzt: u64) {
        let Some(g) = &neu.gestellt else {
            return;
        };
        for (art, s) in g.iter().enumerate() {
            let m = &mut self.stellspur[i][art];
            if basis {
                *m = Stellmerker {
                    nr: s.nr,
                    seit_ms: jetzt,
                    verbraucht: s.nr,
                    wer: None,
                    sitzung_nr: s.sitzung.map_or(0, |(_, nr)| nr),
                    sitzung_seit_ms: jetzt,
                };
            } else if s.nr != m.nr {
                // Eine kleinere Nummer: Die Engine ist neu gestartet.
                if s.nr < m.verbraucht {
                    m.verbraucht = 0;
                }
                m.nr = s.nr;
                m.seit_ms = jetzt;
                let sitzung_nr = s.sitzung.map_or(0, |(_, nr)| nr);
                if sitzung_nr != m.sitzung_nr {
                    m.sitzung_nr = sitzung_nr;
                    m.sitzung_seit_ms = jetzt;
                }
            }
        }
    }

    /// Wer nach der Engine die Änderung gestellt hat, die dieser Bericht zeigt. Die
    /// Stellung ist damit erklärt und erklärt keine zweite Zeile.
    ///
    /// Eine Stellung, die länger als [`WER_FENSTER_MS`] ohne sichtbare Wirkung dasteht
    /// (ein Sprung auf dieselbe Stelle), erklärt nichts mehr.
    fn gestellt(&mut self, i: usize, neu: &DeckSpur, art: Stellart, jetzt: u64) -> Feld {
        let Some(g) = &neu.gestellt else {
            return Feld::Keins;
        };
        let s = g[art as usize];
        let ich = self.ws_sitzung.map(u64::from);
        let m = &mut self.stellspur[i][art as usize];
        let verbraucht = m.verbraucht;
        let alter = jetzt.saturating_sub(m.seit_ms);
        if s.nr <= verbraucht {
            // Schon erklärt. Nannte der Bericht die Stellung eben erst, gehört
            // ihr auch diese Änderung noch ([`STELL_NACHLAUF_MS`]).
            return match m.wer {
                Some(wer) if alter <= STELL_NACHLAUF_MS => Feld::Wer(wer),
                _ => Feld::Niemand,
            };
        }
        m.verbraucht = s.nr;
        if alter > WER_FENSTER_MS {
            m.wer = None;
            return Feld::Niemand;
        }
        // Eine Verbindung geht vor der Engine - aber nur mit einer Stellung, die selbst
        // frisch ist.
        let sitzung_frisch = jetzt.saturating_sub(m.sitzung_seit_ms) <= WER_FENSTER_MS;
        let wer = match (s.sitzung, s.von) {
            (Some((sitzung, nr)), _) if nr > verbraucht && sitzung_frisch => {
                if Some(sitzung) == ich {
                    Wer::Du
                } else {
                    Wer::Mensch
                }
            }
            (_, Quelle::Engine) => Wer::Engine,
            _ => Wer::Unbekannt,
        };
        m.wer = Some(wer);
        Feld::Wer(wer)
    }

    /// Der Urheber einer Änderung, die nur ein Befehl auslöst: aus dem Feld der
    /// Engine — und nur für eine Engine, die keines nennt, aus den eigenen
    /// Befehlen ([`Journal::befehl_von`]). Nennt sie Urheber und hat niemand
    /// gestellt, steht `unbekannt` da.
    fn wer_oder(
        &mut self,
        i: usize,
        neu: &DeckSpur,
        art: Stellart,
        typen: &[&str],
        jetzt: u64,
    ) -> Wer {
        match self.gestellt(i, neu, art, jetzt) {
            Feld::Wer(wer) => wer,
            Feld::Niemand => Wer::Unbekannt,
            Feld::Keins => self.befehl_von(typen, Some(i), jetzt),
        }
    }

    /// `gestelltVon` des Ereignisses `mischungGeaendert`, unmittelbar vor
    /// [`Journal::mischung`] zu rufen. Fehlt das Feld, nennt die Engine niemanden.
    pub fn mischung_gestellt_von(&mut self, gestellt_von: Option<&Value>) {
        self.mischung_von = gestellt_von
            .and_then(Value::as_array)
            .map(|liste| liste.iter().map(quelle).collect());
    }

    /// Der Urheber einer Änderung am Spiegel der Regler.
    ///
    /// Nennt das Ereignis einen, ist er es. Nennt es mehrere (zwei Verbindungen
    /// haben im selben Statustakt gestellt), trennt sie der eigene Befehl.
    fn mischung_wer(&self, typen: &[&str], deck: Option<usize>, jetzt: u64) -> Wer {
        let Some(von) = &self.mischung_von else {
            return self.befehl_von(typen, deck, jetzt);
        };
        let ich = self.ws_sitzung.map(u64::from);
        let wer = |q: &Quelle| match q {
            Quelle::Sitzung(s) if Some(*s) == ich => Wer::Du,
            Quelle::Sitzung(_) => Wer::Mensch,
            Quelle::Engine => Wer::Engine,
            Quelle::Unbekannt => Wer::Unbekannt,
        };
        match von.as_slice() {
            [] => Wer::Unbekannt,
            [einer] => wer(einer),
            mehrere => {
                let dabei = mehrere.iter().any(|q| wer(q) == Wer::Du);
                if dabei && self.eigener(typen, deck, jetzt).is_some() {
                    return Wer::Du;
                }
                let mut andere = mehrere.iter().map(wer).filter(|w| *w != Wer::Du);
                match (andere.next(), andere.next()) {
                    (Some(einer), None) => einer,
                    _ => Wer::Unbekannt,
                }
            }
        }
    }

    /// Legt einen Eintrag in den Ring und vergibt seine Nummer.
    fn lege(&mut self, mut eintrag: Eintrag) {
        eintrag.nr = self.naechste_nr;
        self.naechste_nr += 1;
        self.eintraege.push_back(eintrag);
        while self.eintraege.len() > RING_MAX {
            self.eintraege.pop_front();
        }
    }

    /// Der jüngste eigene Befehl, der eine Änderung erklärt: einer der letzten
    /// [`WER_FENSTER_MS`] (ein `loadTrack`: [`LADE_FENSTER_MS`]), dessen Art in
    /// `typen` steht und der dieses Deck meint (oder keines nennt).
    fn eigener(&self, typen: &[&str], deck: Option<usize>, jetzt: u64) -> Option<&str> {
        self.eigene
            .iter()
            .rev()
            .find(|b| {
                jetzt.saturating_sub(b.zeit_ms) <= b.frist_ms
                    && typen.contains(&b.typ.as_str())
                    && (deck.is_none() || b.deck.is_none() || b.deck == deck)
            })
            .map(|b| b.typ.as_str())
    }

    /// Der Urheber einer Änderung, die nur ein Befehl auslöst (die Engine macht sie
    /// nie von selbst): diese Sitzung, wenn ein eigener Befehl sie erklärt, sonst ein
    /// anderer Client. Solange die Ausgabe neu aufgebaut wird, stellt die Engine selbst
    /// wieder her; dann ist es nicht zu entscheiden.
    fn befehl_von(&self, typen: &[&str], deck: Option<usize>, jetzt: u64) -> Wer {
        if self.eigener(typen, deck, jetzt).is_some() {
            Wer::Du
        } else if self.umbau {
            Wer::Unbekannt
        } else {
            Wer::Mensch
        }
    }

    /// Ein Schalter oder eine Tat: sofort ein Eintrag.
    fn schalter(&mut self, e: Eintrag) {
        self.lege(e);
    }

    /// Ein stufenloser Regler: öffnet eine Fahrt oder verlängert sie.
    #[allow(clippy::too_many_arguments)]
    fn regler(
        &mut self,
        sparte: Sparte,
        gegenstand: &str,
        was: &str,
        alt: f64,
        neu: f64,
        art: Fahrtart,
        wer: Wer,
        jetzt: u64,
    ) {
        // Unter der Genauigkeit der Anzeige ist es keine Bewegung.
        if (alt - neu).abs() < 0.5 * 10f64.powi(-art.stellen) {
            return;
        }
        if let Some(f) = self
            .fahrten
            .iter_mut()
            .find(|f| f.sparte == sparte && f.gegenstand == gegenstand && f.was == was)
        {
            f.davor = f.nach;
            f.nach = neu;
            f.zuletzt_ms = jetzt;
            if (neu - f.von).abs() > (f.extrem - f.von).abs() {
                f.extrem = neu;
            }
            // Zwei Urheber an einem Regler: Dann ist es nicht zu entscheiden.
            if f.wer != wer {
                f.wer = Wer::Unbekannt;
            }
            // Ein Schritt von Hand macht aus einer Sync-Fahrt eine gewöhnliche.
            match art.sync_ruhe_ms {
                Some(ruhe) if f.sync => f.ruhe_ms = f.ruhe_ms.max(ruhe),
                _ => {
                    f.sync = false;
                    f.ruhe_ms = FAHRT_RUHE_MS;
                }
            }
        } else {
            self.fahrten.push(Fahrt {
                sparte,
                gegenstand: gegenstand.to_string(),
                was: was.to_string(),
                von: alt,
                nach: neu,
                extrem: neu,
                beginn_ms: jetzt,
                zuletzt_ms: jetzt,
                wer,
                stellen: art.stellen,
                ruhe_ms: art.sync_ruhe_ms.unwrap_or(FAHRT_RUHE_MS),
                sync: art.sync_ruhe_ms.is_some(),
                davor: alt,
            });
        }
    }

    /// Trägt die Fahrten ein, die lange genug stillstehen (`alle`: jede).
    fn fahrten_schliessen(&mut self, jetzt: u64, alle: bool) {
        let (fertig, offen): (Vec<Fahrt>, Vec<Fahrt>) = std::mem::take(&mut self.fahrten)
            .into_iter()
            .partition(|f| alle || jetzt.saturating_sub(f.zuletzt_ms) >= f.ruhe_ms);
        self.fahrten = offen;
        for fahrt in fertig {
            if fahrt.sync && fahrt.steht_wieder() {
                continue;
            }
            self.lege(fahrt.eintrag());
        }
    }

    /// Vergisst, womit verglichen wird: Der nächste Bericht ist die Basis.
    fn basis_loeschen(&mut self) {
        self.decks.clear();
        self.rest = None;
        self.mischung = None;
        self.zeitlinien.clear();
        self.status_ms = None;
        self.schlaege = None;
        self.anlauf = true;
        self.umbau = false;
        self.umbau_ms = None;
        self.abbruch_ms = vec![None; MAX_KANAELE];
        self.geladen = vec![None; MAX_KANAELE];
        self.tempo_zug = vec![None; MAX_KANAELE];
        self.gehalten_ms = vec![None; MAX_KANAELE];
        self.ende_ms = vec![None; MAX_KANAELE];
        self.deckstart_ms = None;
        self.stellspur = vec![[Stellmerker::default(); 5]; MAX_KANAELE];
        self.mischung_von = None;
    }

    // ── Was der Draht hineingibt ──────────────────────────────────────────

    /// Die Engine hat diese Verbindung begrüsst.
    pub fn hello(&mut self, ws_sitzung: u32, jetzt: u64) {
        self.basis_loeschen();
        self.ws_sitzung = Some(ws_sitzung);
        if self.war_verbunden && !self.verbunden {
            let mut e = Eintrag::neu(jetzt, Sparte::Engine, "engine", "verbindung");
            e.von = json!("getrennt");
            e.nach = json!("verbunden");
            e.wer = Wer::Engine;
            self.lege(e);
        }
        self.verbunden = true;
        self.war_verbunden = true;
    }

    pub fn getrennt(&mut self, jetzt: u64) {
        if self.verbunden {
            self.fahrten_schliessen(jetzt, true);
            let mut e = Eintrag::neu(jetzt, Sparte::Engine, "engine", "verbindung");
            e.von = json!("verbunden");
            e.nach = json!("getrennt");
            e.wer = Wer::Engine;
            self.lege(e);
        }
        self.verbunden = false;
        self.basis_loeschen();
    }

    /// Diese Sitzung hat einen Befehl gesendet.
    pub fn eigener_befehl(&mut self, typ: &str, felder: &Value, jetzt: u64) {
        self.eigene
            .retain(|b| jetzt.saturating_sub(b.zeit_ms) <= b.frist_ms);
        self.eigene.push_back(Eigener {
            zeit_ms: jetzt,
            typ: typ.to_string(),
            frist_ms: if typ == "loadTrack" {
                LADE_FENSTER_MS
            } else {
                WER_FENSTER_MS
            },
            deck: felder
                .get("deck")
                .and_then(Value::as_str)
                .and_then(deck_index),
        });
    }

    /// Ein Statusbericht. `tracks` sind die zuletzt gemeldeten Trackangaben je Deck.
    pub fn status(&mut self, status: &Value, tracks: &[Option<Value>], jetzt: u64) -> bool {
        self.fahrten_schliessen(jetzt, false);
        // Zwei Uhren für die erwartete Position.
        //
        // Verglichen wird der Zähler der Callbacks, nie das Produkt aus Zähler und
        // Periode: `periodeMs` ist die Grösse des letzten Blocks (`server/state.rs`:
        // `puffer_frames`), der Zähler zählt alle.
        let dt_empfang = self
            .status_ms
            .map(|t| jetzt.saturating_sub(t) as f64 / 1000.0);
        let schlaege = status.pointer("/audio/herzschlag").and_then(Value::as_f64);
        let periode_s = status
            .pointer("/audio/periodeMs")
            .and_then(Value::as_f64)
            .filter(|ms| ms.is_finite() && *ms > 0.0)
            .map(|ms| ms / 1000.0);
        let uhr_zurueck = self
            .schlaege
            .zip(schlaege)
            .is_some_and(|(alt, neu)| neu < alt);
        let dt_herz = self
            .schlaege
            .zip(schlaege)
            .zip(periode_s)
            .map(|((alt, neu), periode)| (neu - alt) * periode)
            .filter(|dt| *dt >= 0.0);
        self.status_ms = Some(jetzt);
        self.schlaege = schlaege;

        let neu_rest = rest_von(status);
        // Die Ausgabe wird neu aufgebaut (Gerätewechsel oder Selbstheilung): Die Engine
        // lädt dabei jedes Deck neu, stellt Tempo, Stelle und Schleife wieder her und
        // spielt es wieder an. Das ist kein Geschehen am Pult.
        let (epoche_neu, neuaufbau, neuaufbau_zu_ende) = match &self.rest {
            Some(alt) => (
                alt.epoche != neu_rest.epoche,
                alt.neuaufbau || neu_rest.neuaufbau,
                alt.neuaufbau && !neu_rest.neuaufbau,
            ),
            None => (false, false, false),
        };
        let im_umbau = self.rest.is_some() && (epoche_neu || uhr_zurueck || neuaufbau);
        if im_umbau {
            self.umbau_ms = Some(jetzt);
        }
        // Die Befehle der Wiederherstellung gehen als Liste in den Ring und wirken einen
        // Block später.
        let umbau = self
            .umbau_ms
            .is_some_and(|wann| jetzt.saturating_sub(wann) <= UMBAU_NACHLAUF_MS);
        let umbau_fertig = self.rest.is_some() && (epoche_neu || uhr_zurueck || neuaufbau_zu_ende);
        self.umbau = umbau;

        let leer: Vec<Value> = Vec::new();
        let decks = status
            .get("decks")
            .and_then(Value::as_array)
            .unwrap_or(&leer);
        // Der Master, der läuft und ein Raster hat - nach dem alten und nach dem neuen
        // Bericht: Nur neben ihm regelt der Sync-Wächter ([`Waechter`]).
        let master_alt = self.decks.iter().position(|d| {
            d.as_ref()
                .is_some_and(|d| d.sync_master && d.laeuft && d.klingt_bpm.is_some())
        });
        let master_neu = decks
            .iter()
            .take(MAX_KANAELE)
            .position(|d| wahr(d, "/syncMaster") && wahr(d, "/laeuft") && klingt_bpm(d).is_some());
        for (i, d) in decks.iter().enumerate().take(MAX_KANAELE) {
            let neu = deck_spur(d, tracks.get(i).and_then(|t| t.as_ref()));
            if self.decks.len() <= i {
                self.decks.resize(i + 1, None);
            }
            let alt = self.decks[i].take();
            self.stellungen_sehen(i, &neu, alt.is_none() || umbau, jetzt);
            if let Some(alt) = alt
                && !umbau
            {
                let waechter = Waechter::fuer(i, &alt, &neu, master_alt, master_neu);
                self.deck_vergleich(i, &alt, &neu, [dt_empfang, dt_herz], waechter, jetzt);
            }
            self.decks[i] = Some(neu);
        }
        self.decks.truncate(decks.len().min(MAX_KANAELE));

        if let Some(alt) = self.rest.take() {
            // Der Neuaufbau der Engine hat seine eigene Zeile (`neuaufbau`, unten).
            if (epoche_neu || uhr_zurueck) && !neuaufbau && neu_rest.epoche.is_some() {
                let mut e = Eintrag::neu(jetzt, Sparte::Gesundheit, "audio", "ausgabeNeuAufgebaut");
                e.wer = Wer::Unbekannt;
                self.schalter(e);
            }
            self.rest_vergleich(&alt, &neu_rest, status, jetzt);
        }
        self.rest = Some(neu_rest);
        self.anlauf = false;
        self.umbau = false;
        umbau_fertig
    }

    /// Ob die Position zwischen zwei Berichten gesprungen ist.
    ///
    /// Was eine Schleife mit dem Kopf tut, ist kein Sprung. Die Schleife, die ihn
    /// in diesem Takt bewegt haben kann, ist die laufende.
    fn gesprungen(alt: &DeckSpur, neu: &DeckSpur, dt: [Option<f64>; 2], vom_ende: bool) -> bool {
        if neu.am_ende {
            return false;
        }
        let weg = neu.position_s - alt.position_s;
        // Das Deck steht (Pause, oder es wartet auf Material) …
        let mut erwartet = vec![0.0];
        // … oder es läuft, mit dem alten oder dem neuen Tempo, nach einer der Uhren.
        if alt.laeuft || neu.laeuft {
            for dt in dt.into_iter().flatten() {
                for pitch in [alt.pitch, neu.pitch] {
                    erwartet.push(dt * (1.0 + pitch / 100.0));
                }
            }
        }
        let schleife = if neu.loop_an {
            Some((neu.loop_von, neu.loop_bis))
        } else if alt.loop_an {
            Some((alt.loop_von, alt.loop_bis))
        } else {
            None
        }
        .filter(|(von, bis)| bis > von);
        let in_schleife =
            |s: f64, (von, bis): (f64, f64)| ((von - SPRUNG_S)..=(bis + SPRUNG_S)).contains(&s);
        let umlauf = schleife
            .filter(|s| in_schleife(alt.position_s, *s) && in_schleife(neu.position_s, *s))
            .map(|(von, bis)| bis - von);
        let verlegt = neu.loop_an
            && (!alt.loop_an
                || (neu.loop_von - alt.loop_von).abs() > 0.005
                || (neu.loop_bis - alt.loop_bis).abs() > 0.005);
        let weitester = erwartet.iter().copied().fold(0.0, f64::max);
        // Vom Ende angespielt: Die Engine hat zurückgespult.
        if vom_ende && neu.laeuft && neu.position_s <= weitester + SPRUNG_S {
            return false;
        }
        let einsprung = verlegt
            && schleife.is_some_and(|(von, bis)| {
                !(von..bis).contains(&alt.position_s)
                    && ((von - SPRUNG_S)..=(von + weitester + SPRUNG_S)).contains(&neu.position_s)
            });
        if einsprung {
            return false;
        }
        erwartet.into_iter().all(|k| {
            let mut abweichung = weg - k;
            if let Some(laenge) = umlauf {
                abweichung = abweichung.rem_euclid(laenge);
                if abweichung > laenge / 2.0 {
                    abweichung -= laenge;
                }
            }
            abweichung.abs() > SPRUNG_S
        })
    }

    fn deck_vergleich(
        &mut self,
        i: usize,
        alt: &DeckSpur,
        neu: &DeckSpur,
        dt: [Option<f64>; 2],
        waechter: Waechter,
        jetzt: u64,
    ) {
        let g = kuerzel(i);
        let deck = Some(i);
        // Geladen, gewechselt, entladen: danach ist der neue Stand die Basis.
        let gewechselt = neu.hat_track
            && (!alt.hat_track
                || (alt.generation.is_some()
                    && neu.generation.is_some()
                    && alt.generation != neu.generation));
        if gewechselt {
            let mut e = Eintrag::neu(jetzt, Sparte::Deck, &g, "geladen");
            e.von = alt.name.as_ref().map_or(Value::Null, |n| json!(n));
            e.nach = json!(neu.name.clone().unwrap_or_else(|| "?".to_string()));
            e.wer = self.befehl_von(&LADEN, deck, jetzt);
            self.geladen[i] = Some(jetzt);
            self.tempo_zug[i] = None;
            self.ende_ms[i] = None;
            self.schalter(e);
            // Das eigene Laden ist damit erklärt.
            self.eigene
                .retain(|b| !(b.typ == "loadTrack" && b.deck == deck));
            // Im selben Bericht geladen und angelaufen (Laden und Play in einem Statustakt:
            // ein Agent, ein Skript, sechzehn Decks in einem Zug). Das Laden hält ein Deck an,
            // von selbst spielt es nie an - jemand hat Play gesendet.
            if neu.laeuft && !alt.laeuft {
                self.deckstart_ms = Some(jetzt);
                let mut e = Eintrag::neu(jetzt, Sparte::Deck, &g, "play");
                e.mehr.push(("beiS", json!(runde(neu.position_s, 1))));
                e.wer = self.wer_oder(i, neu, Stellart::Lauf, &ANLAUF, jetzt);
                self.schalter(e);
            }
            return;
        }
        // Die Trackangaben (`trackLoaded`) sind ein eigenes Ereignis und können einen
        // Bericht nach der neuen Ladegeneration kommen: Dann nannte die Zeile `geladen`
        // keinen Titel („?“) oder noch den des alten Tracks. Sie wird nachgetragen, sobald
        // der Titel da ist.
        let selber_track = neu.generation.is_some();
        if let Some(name) = &neu.name
            && alt.name.as_ref() != Some(name)
            && let Some(wann) = self.geladen[i]
            && jetzt.saturating_sub(wann) <= TITEL_NACHLAUF_MS
            && let Some(e) = self.eintraege.iter_mut().rev().find(|e| {
                e.zeit_ms == wann
                    && e.sparte == Sparte::Deck
                    && e.gegenstand == g
                    && e.was == "geladen"
                    && (selber_track || e.nach == "?")
            })
        {
            e.nach = json!(name);
        }
        if alt.hat_track && !neu.hat_track {
            let mut e = Eintrag::neu(jetzt, Sparte::Deck, &g, "entladen");
            e.von = alt.name.as_ref().map_or(Value::Null, |n| json!(n));
            e.wer = self.befehl_von(&LADEN, deck, jetzt);
            self.tempo_zug[i] = None;
            self.schalter(e);
            return;
        }
        if neu.inhalt_sequenzer != alt.inhalt_sequenzer {
            let wort = |s: bool| if s { "sequenzer" } else { "track" };
            let mut e = Eintrag::neu(jetzt, Sparte::Deck, &g, "inhalt");
            e.von = json!(wort(alt.inhalt_sequenzer));
            e.nach = json!(wort(neu.inhalt_sequenzer));
            e.wer = self.befehl_von(&["deckInhalt"], deck, jetzt);
            self.schalter(e);
        }
        if neu.seq_laeuft != alt.seq_laeuft {
            let mut e = Eintrag::neu(jetzt, Sparte::Sequenzer, &g, "laeuft");
            e.von = json!(alt.seq_laeuft);
            e.nach = json!(neu.seq_laeuft);
            e.wer = self.befehl_von(&SEQ_LAUF, None, jetzt);
            self.schalter(e);
        }
        if neu.abbrueche > alt.abbrueche {
            self.abbruch_ms[i] = Some(jetzt);
            let mut e = Eintrag::neu(jetzt, Sparte::Gesundheit, &g, "streamAbbrueche");
            e.von = json!(alt.abbrueche);
            e.nach = json!(neu.abbrueche);
            e.wer = Wer::Engine;
            self.schalter(e);
        }
        if neu.insert_an != alt.insert_an {
            let mut e = Eintrag::neu(jetzt, Sparte::Mixer, &g, "insert");
            e.von = json!(alt.insert_an);
            e.nach = json!(neu.insert_an);
            e.wer = self.befehl_von(&["setKanalEffekt"], deck, jetzt);
            self.schalter(e);
        }
        if !neu.hat_track {
            return;
        }
        // Die Folgen eines Ladens (das Deck hält an, der Kopf geht an den Anfang, das
        // Tempo auf seinen Wert, Schleife und Hotcues des alten Tracks gehen) kommen bis
        // zu einen Block nach der neuen Ladegeneration. Sie sind kein eigenes Geschehen:
        // Der neue Stand ist die Basis.
        let nachlauf =
            self.geladen[i].is_some_and(|wann| jetzt.saturating_sub(wann) <= LADE_NACHLAUF_MS);

        // Transport.
        let aufgegeben =
            self.abbruch_ms[i].is_some_and(|wann| jetzt.saturating_sub(wann) <= ABBRUCH_FENSTER_MS);
        let wer_halt = self.befehl_von(&HALT, deck, jetzt);
        let stop = alt.laeuft && !neu.laeuft && neu.position_s < 0.05 && alt.position_s > 0.3;
        if alt.laeuft != neu.laeuft {
            let mut durch = None;
            // Wer den Lauf gestellt hat, sagt die Engine; was darunter steht, ist der Schluss
            // für eine Engine, die es nicht sagt.
            let feld = self.gestellt(i, neu, Stellart::Lauf, jetzt);
            let (was, wer) = if neu.laeuft {
                self.deckstart_ms = Some(jetzt);
                (
                    "play",
                    match feld {
                        Feld::Wer(wer) => wer,
                        Feld::Niemand => Wer::Unbekannt,
                        Feld::Keins => self.befehl_von(&ANLAUF, deck, jetzt),
                    },
                )
            } else if neu.am_ende {
                ("zuEnde", Wer::Engine)
            } else if let Feld::Wer(wer) = feld {
                // Die Engine selbst hält nur an, wenn ein Track endet (oben)
                // oder sie das Warten auf Material aufgibt; ein Stop ist es dann
                // nicht.
                if wer == Wer::Engine {
                    if aufgegeben {
                        durch = Some("wartenAufgegeben");
                    }
                    ("pause", wer)
                } else {
                    (if stop { "stop" } else { "pause" }, wer)
                }
            } else if feld == Feld::Niemand {
                (if stop { "stop" } else { "pause" }, Wer::Unbekannt)
            } else if aufgegeben && wer_halt != Wer::Du {
                // Die Engine hat das Warten auf Material aufgegeben (3 s ohne
                // lesbares PCM): Der Zähler daneben sagt es.
                durch = Some("wartenAufgegeben");
                ("pause", Wer::Engine)
            } else if stop {
                ("stop", wer_halt)
            } else {
                ("pause", wer_halt)
            };
            if neu.laeuft || !nachlauf {
                let mut e = Eintrag::neu(jetzt, Sparte::Deck, &g, was);
                let bei = if stop { alt.position_s } else { neu.position_s };
                e.mehr.push(("beiS", json!(runde(bei, 1))));
                if let Some(durch) = durch {
                    e.mehr.push(("durch", json!(durch)));
                }
                e.wer = wer;
                self.schalter(e);
            }
        }
        if alt.am_ende {
            self.ende_ms[i] = Some(jetzt);
        }
        let vom_ende =
            self.ende_ms[i].is_some_and(|wann| jetzt.saturating_sub(wann) <= ENDE_NACHLAUF_MS);
        if stop {
            // Das Zurückspulen des Stop steht in seiner Zeile: Die Stellung ist erklärt.
            let _ = self.gestellt(i, neu, Stellart::Sprung, jetzt);
        }
        if !stop && !nachlauf && Self::gesprungen(alt, neu, dt, vom_ende) {
            // Nennt die Engine Urheber und hat niemand einen Sprung gestellt, hat sie den
            // Kopf selbst bewegt (das Zurückspulen beim Play am Trackende, eine Schleife):
            // kein Sprung am Pult, keine Zeile. Damit ist auch die Zwischenlage geschlossen,
            // in der ein Bericht den Kopf schon am Anfang und das Deck noch stehend zeigt.
            let feld = self.gestellt(i, neu, Stellart::Sprung, jetzt);
            if feld != Feld::Niemand {
                let mut e = Eintrag::neu(jetzt, Sparte::Deck, &g, "seek");
                e.von = json!(runde(alt.position_s, 1));
                e.nach = json!(runde(neu.position_s, 1));
                e.wer = match feld {
                    Feld::Wer(wer) => wer,
                    _ => self.befehl_von(&SPRUNG, deck, jetzt),
                };
                self.schalter(e);
            }
        }

        // Schleife: an, aus oder verlegt.
        let verlegt = neu.loop_an
            && alt.loop_an
            && ((neu.loop_von - alt.loop_von).abs() > 0.005
                || (neu.loop_bis - alt.loop_bis).abs() > 0.005);
        if (alt.loop_an != neu.loop_an || verlegt) && !nachlauf {
            let grenzen = |s: &DeckSpur| {
                if s.loop_an {
                    json!([runde(s.loop_von, 2), runde(s.loop_bis, 2)])
                } else {
                    json!("aus")
                }
            };
            let mut e = Eintrag::neu(jetzt, Sparte::Deck, &g, "loop");
            e.von = grenzen(alt);
            e.nach = grenzen(neu);
            e.wer = self.wer_oder(i, neu, Stellart::Schleife, &LOOP, jetzt);
            self.schalter(e);
        }

        // Hotcues, gezählt wie am Pult (1 bis 8).
        if alt.hotcues.len() == neu.hotcues.len() && !nachlauf {
            let mut hotcue_wer: Option<Wer> = None;
            for (platz, (a, n)) in alt.hotcues.iter().zip(&neu.hotcues).enumerate() {
                let gleich = match (a, n) {
                    (None, None) => true,
                    (Some(a), Some(n)) => (a - n).abs() < 0.005,
                    _ => false,
                };
                if gleich {
                    continue;
                }
                let mut e = Eintrag::neu(jetzt, Sparte::Deck, &g, &format!("hotcue {}", platz + 1));
                e.von = a.map_or(Value::Null, |s| json!(runde(s, 2)));
                e.nach = n.map_or(json!("frei"), |s| json!(runde(s, 2)));
                e.wer = match hotcue_wer {
                    Some(wer) => wer,
                    None => {
                        let wer = self.wer_oder(i, neu, Stellart::Hotcue, &HOTCUE, jetzt);
                        hotcue_wer = Some(wer);
                        wer
                    }
                };
                self.schalter(e);
            }
        }

        if neu.sync_dauer && !alt.sync_dauer {
            self.gehalten_ms[i] = Some(jetzt);
        }
        // Die Schalter: je ein Eintrag. Wird ein Deck zum Master, schaltet die Engine sein
        // Halten aus und nimmt dem bisherigen Master das Amt - beides folgt aus
        // `setSyncMaster`, gleich für welches Deck.
        let schalter: [Schalterzeile; 4] = [
            (
                "keylock",
                alt.keylock,
                neu.keylock,
                &["setKeylock"],
                deck,
                false,
            ),
            (
                "syncMaster",
                alt.sync_master,
                neu.sync_master,
                &["setSyncMaster"],
                None,
                true,
            ),
            (
                "syncDauer",
                alt.sync_dauer,
                neu.sync_dauer,
                &["setSyncDauer", "setSyncMaster"],
                deck,
                true,
            ),
            (
                "folgtGesamttempo",
                alt.folgt,
                neu.folgt,
                &["setDeckFolgtTempo"],
                deck,
                false,
            ),
        ];
        for (was, a, n, typen, wessen, folge) in schalter {
            if a != n && !(folge && nachlauf) {
                let mut e = Eintrag::neu(jetzt, Sparte::Deck, &g, was);
                e.von = json!(a);
                e.nach = json!(n);
                e.wer = self.befehl_von(typen, wessen, jetzt);
                self.schalter(e);
            }
        }
        // Tempo: eine Fahrt. Nach den Schaltern: Stellt „Halten“ das Tempo im
        // selben Bericht, steht der Schalter vor seiner Folge.
        if !nachlauf {
            self.tempo_vergleich(i, alt, neu, waechter, jetzt);
        }
    }

    /// Das Tempo eines Decks hat sich geändert: wer, und was für eine Fahrt.
    ///
    /// Sechs Fälle, in dieser Reihenfolge:
    ///
    /// 1. Ein eigener Befehl erklärt es: `du`.
    fn tempo_vergleich(
        &mut self,
        i: usize,
        alt: &DeckSpur,
        neu: &DeckSpur,
        waechter: Waechter,
        jetzt: u64,
    ) {
        const STELLEN: i32 = 2;
        let gleich = |a: f64, b: f64| (a - b).abs() < 0.5 * 10f64.powi(-STELLEN);
        if gleich(alt.pitch, neu.pitch) {
            return;
        }
        let g = kuerzel(i);
        let ruhe = sync_ruhe_ms(neu.klingt_bpm.or(alt.klingt_bpm));
        let offen = self
            .fahrten
            .iter()
            .find(|f| f.sparte == Sparte::Deck && f.gegenstand == g && f.was == "pitchProzent")
            .map(|f| (f.sync, f.wer, f.davor));
        let zurueck = self.tempo_zug[i]
            .take()
            .is_some_and(|(davor, bis)| jetzt <= bis && gleich(neu.pitch, davor));
        // Ob ein eigener Befehl es erklärt.
        let eigener = self
            .eigener(&PITCH, Some(i), jetzt)
            .map(|typ| typ == "syncPhase");
        // „Halten“ ist eben eingeschaltet worden: Der Schalter stellt das
        // Tempo selbst, auch im Stand.
        let eben_gehalten = neu.sync_dauer
            && self.gehalten_ms[i]
                .is_some_and(|wann| jetzt.saturating_sub(wann) <= HALTEN_NACHLAUF_MS);
        // Wer das Tempo gestellt hat, sagt die Engine: Jeder Tempofaktor, der in ihren
        // Ring geht, trägt seinen Urheber — der Wächter den der Engine. Die sechs Fälle
        // unten sind der Schluss für eine Engine, die es nicht sagt.
        let feld = self.gestellt(i, neu, Stellart::Tempo, jetzt);
        let (wer, sync) = match (feld, eigener, offen) {
            // Die Engine stellt: der Wächter. Fährt schon eine Sync-Fahrt (ein
            // Phasen-Sync, den jemand ausgelöst hat), ist das ihr Zurückstellen
            // und sie behält ihren Urheber.
            (Feld::Wer(Wer::Engine), _, Some((true, wer, _))) => (wer, true),
            (Feld::Wer(Wer::Engine), _, _) => (Wer::Engine, true),
            // Eine Verbindung stellt. Nach einem eigenen Phasen-Sync folgt das
            // Zurückstellen des Wächters: eine Sync-Fahrt.
            (Feld::Wer(wer), _, _) => (wer, eigener == Some(true) && wer == Wer::Du),
            (Feld::Niemand, _, _) => (Wer::Unbekannt, false),
            // Regelt der Wächter, zieht er gleich weiter: eine Fahrt.
            (Feld::Keins, Some(phase), _) => (Wer::Du, waechter == Waechter::Regelt || phase),
            (Feld::Keins, None, Some((true, wer, davor))) => {
                if waechter == Waechter::Regelt || eben_gehalten || gleich(neu.pitch, davor) {
                    (wer, true)
                } else {
                    // Kein Zurückstellen auf den Wert vor dem Zug: ein Handgriff (`setPitch` beendet
                    // die laufende Korrektur gleich mit, `server/ws.rs`: `SyncKorrekturBeenden`) oder
                    // ein Zurückstellen auf einen Grundwert, den der Bericht nicht nennt.
                    (Wer::Unbekannt, waechter == Waechter::Eben)
                }
            }
            (Feld::Keins, None, _) if waechter == Waechter::Regelt || eben_gehalten => {
                // Halten beweist keinen Urheber. Nur `gestellt` darf Engine zuschreiben.
                (Wer::Unbekannt, true)
            }
            (Feld::Keins, None, _) if waechter == Waechter::Eben => (Wer::Unbekannt, true),
            (Feld::Keins, None, _) if zurueck => (Wer::Unbekannt, false),
            (Feld::Keins, None, _) => {
                // Ein einzelner Zug von aussen.
                if offen.is_none() {
                    self.tempo_zug[i] = Some((alt.pitch, jetzt + ruhe));
                }
                (Wer::Mensch, false)
            }
        };
        let art = Fahrtart {
            stellen: STELLEN,
            sync_ruhe_ms: sync.then_some(ruhe),
        };
        // Nennt die Engine einen anderen Urheber als den der offenen Fahrt,
        // sind es zwei Fahrten: Die offene endet hier mit ihrem Urheber, statt
        // mit der neuen zu einer Zeile `unbekannt` zu verschmelzen. (Der Handgriff
        // am gehaltenen Deck steht so als `mensch` da, das Nachregeln des Wächters
        // danach als seine eigene Fahrt.)
        if feld != Feld::Keins
            && offen.is_some_and(|(_, offen_wer, _)| offen_wer != wer)
            && let Some(stelle) = self.fahrten.iter().position(|f| {
                f.sparte == Sparte::Deck && f.gegenstand == g && f.was == "pitchProzent"
            })
        {
            let fahrt = self.fahrten.remove(stelle);
            if !(fahrt.sync && fahrt.steht_wieder()) {
                self.lege(fahrt.eintrag());
            }
        }
        self.regler(
            Sparte::Deck,
            &g,
            "pitchProzent",
            alt.pitch,
            neu.pitch,
            art,
            wer,
            jetzt,
        );
        // Nur der Schalter „Halten“, kein Wächter daneben (Fall 3): Ein Zug,
        // nach dem nichts folgt - die Zeile steht sofort da. Fuhr der Regler
        // schon, bleibt es bei der Fahrt (zwei Urheber: `unbekannt`).
        let nur_schalter = feld == Feld::Keins
            && eigener.is_none()
            && offen.is_none()
            && eben_gehalten
            && waechter == Waechter::Ruht;
        if nur_schalter
            && let Some(stelle) = self.fahrten.iter().position(|f| {
                f.sparte == Sparte::Deck && f.gegenstand == g && f.was == "pitchProzent"
            })
        {
            let fahrt = self.fahrten.remove(stelle);
            self.lege(fahrt.eintrag());
        }
    }

    fn rest_vergleich(&mut self, alt: &Rest, neu: &Rest, status: &Value, jetzt: u64) {
        if alt.seq_laeuft != neu.seq_laeuft {
            let mut e = Eintrag::neu(jetzt, Sparte::Sequenzer, "global", "laeuft");
            e.von = json!(alt.seq_laeuft);
            e.nach = json!(neu.seq_laeuft);
            e.wer = self.befehl_von(&SEQ_LAUF, None, jetzt);
            self.schalter(e);
        }
        let wer_bpm = self.befehl_von(&SEQ_BPM, None, jetzt);
        self.regler(
            Sparte::Sequenzer,
            "global",
            "bpm",
            alt.seq_bpm,
            neu.seq_bpm,
            Fahrtart::hand(1),
            wer_bpm,
            jetzt,
        );
        if alt.seq_platz != neu.seq_platz {
            // Der Muster-Platz, wie das Pult ihn nennt: 1 bis 8. Es ist der
            // bearbeitete Platz (`SequenzerStatus.platz`); welcher in einer
            // Kette gerade klingt, steht in `klingt` und wechselt von selbst.
            let nummer = |p: Option<u64>| p.map_or(Value::Null, |p| json!(p + 1));
            let mut e = Eintrag::neu(jetzt, Sparte::Sequenzer, "global", "platz");
            e.von = nummer(alt.seq_platz);
            e.nach = nummer(neu.seq_platz);
            e.wer = self.befehl_von(&["seqSlot"], None, jetzt);
            self.schalter(e);
        }
        // Die kanonischen Zeitlinien des Studios: Der Kopf einer Adresse steht nur
        // im Bericht, solange sie wirklich läuft.
        let mut adressen: Vec<u8> = alt.kopf.iter().chain(&neu.kopf).copied().collect();
        adressen.sort_unstable();
        adressen.dedup();
        for adresse in adressen {
            let (war, ist) = (alt.kopf.contains(&adresse), neu.kopf.contains(&adresse));
            if war == ist {
                continue;
            }
            let stand = self.zeitlinien.get(&u64::from(adresse)).cloned();
            let mut e = Eintrag::neu(
                jetzt,
                Sparte::Sequenzer,
                &adresse_wort(u64::from(adresse)),
                "studio",
            );
            e.von = json!(if war { "spielt" } else { "steht" });
            e.nach = json!(if ist { "spielt" } else { "steht" });
            if let Some(projekt) = stand.as_ref().and_then(|s| s.projekt.clone()) {
                e.mehr.push(("projekt", json!(projekt)));
            }
            // Die Quittung der Zeitlinie nennt ihre Sitzung; ist sie frisch, gilt
            // sie. Ohne frische Quittung erklärt es nur ein eigener Befehl - sonst
            // ist es nicht zu entscheiden: Ein Kopf verschwindet auch, wenn die
            // Engine einen Plan verwirft oder die Ausgabe neu aufbaut.
            let frisch = stand
                .as_ref()
                .filter(|s| jetzt.saturating_sub(s.zeit_ms) <= 2 * WER_FENSTER_MS);
            e.wer = match frisch.and_then(|s| s.sitzung) {
                Some(sitzung) if Some(sitzung) == self.ws_sitzung.map(u64::from) => Wer::Du,
                Some(_) => Wer::Mensch,
                None if self.eigener(&SEQ_LAUF, None, jetzt).is_some() => Wer::Du,
                None => Wer::Unbekannt,
            };
            self.schalter(e);
        }
        if alt.aufnahme != neu.aufnahme {
            let mut e = Eintrag::neu(jetzt, Sparte::Aufnahme, "aufnahme", "laeuft");
            e.von = json!(alt.aufnahme);
            e.nach = json!(neu.aufnahme);
            if let Some(quelle) = status
                .pointer("/audio/aufnahmeQuelle")
                .and_then(Value::as_str)
            {
                e.mehr.push(("quelle", json!(quelle)));
            }
            e.wer = self.befehl_von(&["recStart", "recStop"], None, jetzt);
            // Am Bericht ist das nicht zu sehen.
            let mit_deckstart = self
                .deckstart_ms
                .is_some_and(|wann| jetzt.saturating_sub(wann) <= AUTOSTART_FENSTER_MS);
            if neu.aufnahme && mit_deckstart && e.wer == Wer::Mensch {
                e.wer = Wer::Unbekannt;
                e.mehr.push(("anlass", json!("deckstart")));
            }
            self.schalter(e);
        }
        if neu.aufnahme_fehler && !alt.aufnahme_fehler {
            let mut e = Eintrag::neu(jetzt, Sparte::Aufnahme, "aufnahme", "fehler");
            e.nach = json!(bereinige(
                status
                    .pointer("/audio/aufnahmeFehler")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
                160
            ));
            e.wer = Wer::Engine;
            self.schalter(e);
        }
        if alt.schnitt != neu.schnitt {
            let wort = |s: Option<bool>| match s {
                None => "keine Fläche",
                Some(true) => "spielt",
                Some(false) => "steht",
            };
            let mut e = Eintrag::neu(jetzt, Sparte::Schnitt, "schnitt", "abspielkopf");
            e.von = json!(wort(alt.schnitt));
            e.nach = json!(wort(neu.schnitt));
            if neu.schnitt.is_some() {
                e.mehr
                    .push(("takt", json!(runde(zahl(status, "/schnitt/takt"), 2))));
            }
            // Der Kopf steht am Ende der Fläche oder dahinter, als sie anhält. Die Engine hält
            // dort nicht selbst an (`audio/schnitt.rs`: Hinter dem Ende läuft der Kopf ins
            // Leere weiter): Die Schnittseite der Oberfläche sendet die Pause, sobald ihr
            // Bericht das Ende zeigt (`ui/js/schnitt.js`).
            let am_ende = alt.schnitt == Some(true)
                && neu.schnitt == Some(false)
                && (alt.schnitt_am_ende || neu.schnitt_am_ende);
            e.wer = if am_ende {
                e.mehr.push(("anlass", json!("ende")));
                Wer::Unbekannt
            } else {
                self.befehl_von(&[], None, jetzt)
            };
            self.schalter(e);
        }
        if alt.effekt != neu.effekt {
            let wort = |e: &Option<String>| e.clone().unwrap_or_else(|| "aus".to_string());
            let mut e = Eintrag::neu(jetzt, Sparte::Mixer, "master", "effekt");
            e.von = json!(wort(&alt.effekt));
            e.nach = json!(wort(&neu.effekt));
            e.wer = self.befehl_von(&["setEffekt"], None, jetzt);
            self.schalter(e);
        }
        if alt.neuaufbau != neu.neuaufbau {
            let mut e = Eintrag::neu(jetzt, Sparte::Gesundheit, "audio", "neuaufbau");
            e.von = json!(alt.neuaufbau);
            e.nach = json!(neu.neuaufbau);
            if let Some(grund) = status
                .pointer("/audio/neuaufbau/letzterGrund")
                .and_then(Value::as_str)
            {
                e.mehr.push(("grund", json!(bereinige(grund, 160))));
            }
            e.wer = Wer::Engine;
            self.schalter(e);
        }
        // Die Störungszähler: ein Anstieg ist eine Fahrt (zwanzig Aussetzer in
        // Folge sind ein Eintrag), ein Rückgang ein Zurücksetzen.
        for (k, (_, gegenstand, was)) in ZAEHLER.iter().enumerate() {
            let (a, n) = (
                alt.zaehler.get(k).copied().unwrap_or(0),
                neu.zaehler.get(k).copied().unwrap_or(0),
            );
            if n > a {
                self.regler(
                    Sparte::Gesundheit,
                    gegenstand,
                    was,
                    a as f64,
                    n as f64,
                    Fahrtart::hand(0),
                    Wer::Engine,
                    jetzt,
                );
            }
        }
    }

    /// Der Spiegel der Regler (`einstellungen.mischung`, `mischungGeaendert`).
    ///
    /// Der Spiegel ändert sich nur durch einen Befehl (`AppState::spiegle` steht in
    /// der Engine allein in den Befehlswegen; der Sync-Wächter und die Pegelfahrten des
    /// Schnitts schreiben am Spiegel vorbei).
    pub fn mischung(&mut self, m: &Value, jetzt: u64) {
        let Some(alt) = self.mischung.replace(m.clone()) else {
            self.mischung_von = None;
            return;
        };
        let lies = |quelle: &Value, pfad: &str| quelle.pointer(pfad).and_then(Value::as_f64);
        // Stufenlos, für das ganze Pult: Wort, Zeiger, Stellen, die Befehle dazu.
        // Kopfhörer und Booth stellt dieser Adapter nie; den Pegel des Sequenzers
        // ändert er nur, wenn er einen gespeicherten Projektklang lädt.
        let pult: [Pultregler; 7] = [
            ("crossfader", "mixer", "/crossfader", 2, &["setCrossfader"]),
            ("masterDb", "mixer", "/masterGainDb", 1, &["setMasterGain"]),
            ("gesamttempoBpm", "mixer", "/tempoBpm", 1, &["setTempo"]),
            ("cueMix", "kopfhoerer", "/cueMix", 2, &[]),
            ("cuePegelDb", "kopfhoerer", "/cuePegelDb", 1, &[]),
            ("pegelDb", "booth", "/boothPegelDb", 1, &[]),
            (
                "pegelDb",
                "sequenzer",
                "/seqGainDb",
                1,
                &["seqZeitlinieAktivieren"],
            ),
        ];
        for (was, gegenstand, pfad, stellen, typen) in pult {
            if let (Some(a), Some(n)) = (lies(&alt, pfad), lies(m, pfad)) {
                let wer = self.mischung_wer(typen, None, jetzt);
                let art = Fahrtart::hand(stellen);
                self.regler(Sparte::Mixer, gegenstand, was, a, n, art, wer, jetzt);
            }
        }
        let kanaele = m
            .get("aktiveKanaele")
            .and_then(Value::as_u64)
            .and_then(|k| usize::try_from(k).ok())
            .unwrap_or(2)
            .min(MAX_KANAELE);
        for i in 0..kanaele {
            let g = kuerzel(i);
            let deck = Some(i);
            for (was, feld, stellen, typ) in [
                ("faderDb", "deckGainDb", 1, "setDeckGain"),
                ("trimDb", "deckTrimDb", 1, "setDeckTrim"),
                ("filter", "filter", 2, "setFilter"),
                ("send", "deckSend", 2, "setDeckSend"),
            ] {
                let pfad = format!("/{feld}/{i}");
                if let (Some(a), Some(n)) = (lies(&alt, &pfad), lies(m, &pfad)) {
                    let wer = self.mischung_wer(&[typ], deck, jetzt);
                    let art = Fahrtart::hand(stellen);
                    self.regler(Sparte::Mixer, &g, was, a, n, art, wer, jetzt);
                }
            }
            for (band, was) in ["eqTief", "eqMitte", "eqHoch"].into_iter().enumerate() {
                let pfad = format!("/eq/{i}/{band}");
                if let (Some(a), Some(n)) = (lies(&alt, &pfad), lies(m, &pfad)) {
                    let wer = self.mischung_wer(&["setEq"], deck, jetzt);
                    let art = Fahrtart::hand(2);
                    self.regler(Sparte::Mixer, &g, was, a, n, art, wer, jetzt);
                }
            }
            for (was, feld, typ) in [
                ("pfl", "pfl", "setPfl"),
                ("seite", "xfadeSeite", "setXfadeSeite"),
                ("isolator", "isolator", "setEq"),
            ] {
                let pfad = format!("/{feld}/{i}");
                let (a, n) = (alt.pointer(&pfad), m.pointer(&pfad));
                if let (Some(a), Some(n)) = (a, n)
                    && a != n
                {
                    let mut e = Eintrag::neu(jetzt, Sparte::Mixer, &g, was);
                    e.von = a.clone();
                    e.nach = n.clone();
                    e.wer = self.mischung_wer(&[typ], deck, jetzt);
                    self.schalter(e);
                }
            }
        }
        // Schalter des ganzen Pults.
        for (was, pfad, typ) in [
            ("kurve", "/kurve", "setCrossfader"),
            ("hamster", "/hamster", "setCrossfader"),
            ("kanaele", "/aktiveKanaele", "setKanaele"),
            ("limiter", "/limiter", "setLimiter"),
            ("masterModus", "/masterModus", "setMasterAusgang"),
        ] {
            if let (Some(a), Some(n)) = (alt.pointer(pfad), m.pointer(pfad))
                && a != n
            {
                let mut e = Eintrag::neu(jetzt, Sparte::Mixer, "mixer", was);
                e.von = a.clone();
                e.nach = n.clone();
                e.wer = self.mischung_wer(&[typ], None, jetzt);
                self.schalter(e);
            }
        }
        // Wohin der Beat des Sequenzers geht: in die Summe oder auf einen Kanal.
        let ziel = |quelle: &Value| {
            quelle
                .get("seqZiel")
                .and_then(Value::as_u64)
                .map_or_else(|| "summe".to_string(), adresse_wort)
        };
        if alt.get("seqZiel") != m.get("seqZiel") {
            let mut e = Eintrag::neu(jetzt, Sparte::Sequenzer, "global", "ziel");
            e.von = json!(ziel(&alt));
            e.nach = json!(ziel(m));
            e.wer = self.mischung_wer(&["seqZiel"], None, jetzt);
            self.schalter(e);
        }
        self.mischung_von = None;
    }

    /// Ein Ereignis der Engine, das weder Status noch Spiegel ist.
    pub fn ereignis(&mut self, art: &str, e: &Value, jetzt: u64) {
        match art {
            "projektGeschrieben" => {
                let name = e.get("projekt").and_then(Value::as_str).unwrap_or("?");
                let mut z = Eintrag::neu(jetzt, Sparte::Projekt, &bereinige(name, 64), "gesichert");
                z.nach = e
                    .get("revision")
                    .and_then(Value::as_str)
                    .map_or(Value::Null, |r| json!(bereinige(r, 24)));
                if let Some(format) = e.get("format").and_then(Value::as_str) {
                    z.mehr.push(("format", json!(bereinige(format, 16))));
                }
                // Der Schreiber nennt seine Sitzung freiwillig; ohne sie weiss es niemand.
                z.wer = match e.get("sessionId").and_then(Value::as_u64) {
                    Some(s) if s == u64::from(self.put_sitzung) => Wer::Du,
                    Some(_) => Wer::Mensch,
                    None => Wer::Unbekannt,
                };
                self.lege(z);
            }
            "seqZeitlinie" => {
                let Some(adresse) = e.get("adresse").and_then(Value::as_u64) else {
                    return;
                };
                let transport = e
                    .get("transportRevision")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let alt = self.zeitlinien.get(&adresse).cloned();
                // Eine ältere Quittung setzt eine neuere nicht zurück.
                if alt.as_ref().is_some_and(|a| a.transport > transport) {
                    return;
                }
                let neu = Zeitlinie {
                    aktiv: wahr(e, "/aktiv"),
                    projekt: e
                        .get("projekt")
                        .and_then(Value::as_str)
                        .map(|p| bereinige(p, 64)),
                    transport,
                    sitzung: e.get("sessionId").and_then(Value::as_u64),
                    zeit_ms: jetzt,
                };
                let geladen = |z: &Zeitlinie| {
                    if z.aktiv {
                        json!(z.projekt.clone().unwrap_or_else(|| "?".to_string()))
                    } else {
                        json!("aus")
                    }
                };
                let geaendert = match &alt {
                    Some(a) => geladen(a) != geladen(&neu),
                    None => neu.aktiv,
                };
                // Im Anlauf ist es der Stand, den die Engine nachreicht - kein Geschehen.
                if geaendert && !self.anlauf {
                    let mut z = Eintrag::neu(
                        jetzt,
                        Sparte::Sequenzer,
                        &adresse_wort(adresse),
                        "zeitlinie",
                    );
                    z.von = alt.as_ref().map_or(json!("aus"), geladen);
                    z.nach = geladen(&neu);
                    z.wer = match neu.sitzung {
                        Some(s) if Some(s) == self.ws_sitzung.map(u64::from) => Wer::Du,
                        Some(_) => Wer::Mensch,
                        None => Wer::Unbekannt,
                    };
                    self.lege(z);
                }
                self.zeitlinien.insert(adresse, neu);
            }
            "exportGestartet" | "exportFertig" | "exportFehler" | "exportAbgebrochen" => {
                let sparte = if e.get("art").and_then(Value::as_str) == Some("muster") {
                    Sparte::Sequenzer
                } else {
                    Sparte::Schnitt
                };
                let nummer = e.get("exportId").and_then(Value::as_u64).unwrap_or(0);
                let was = match art {
                    "exportGestartet" => "gestartet",
                    "exportFertig" => "fertig",
                    "exportFehler" => "fehler",
                    _ => "abgebrochen",
                };
                let mut z = Eintrag::neu(jetzt, sparte, &format!("export {nummer}"), was);
                if let Some(satz) = e.get("message").and_then(Value::as_str) {
                    z.nach = json!(bereinige(satz, 160));
                }
                // Die Sitzung des Bestellers steht im Ereignis: Der Export ist seiner,
                // auch wenn er von selbst fertig wird.
                z.wer = match e.get("sitzung").and_then(Value::as_u64) {
                    Some(s) if Some(s) == self.ws_sitzung.map(u64::from) => Wer::Du,
                    Some(_) => Wer::Mensch,
                    None => Wer::Unbekannt,
                };
                self.lege(z);
            }
            // Ein Fehler ohne `id` beantwortet keinen Befehl: Die Engine meldet ihn von sich aus.
            "error" if e.get("id").is_none_or(Value::is_null) => {
                let mut z = Eintrag::neu(jetzt, Sparte::Engine, "engine", "fehler");
                z.nach = json!(bereinige(
                    e.get("message").and_then(Value::as_str).unwrap_or("?"),
                    160
                ));
                z.wer = Wer::Engine;
                self.lege(z);
            }
            _ => {}
        }
    }

    // ── Was das Werkzeug liest ────────────────────────────────────────────

    /// Die Marke, die auf den letzten vergebenen Eintrag zeigt.
    fn marke(&self) -> String {
        format!("k{:x}-{}", self.kennung, self.naechste_nr - 1)
    }

    /// Liest eine Marke dieses Laufs; `None`, wenn sie fremd oder kaputt ist.
    fn marke_lesen(&self, marke: &str) -> Option<u64> {
        let (kennung, nr) = marke.strip_prefix('k')?.split_once('-')?;
        (u32::from_str_radix(kennung, 16).ok()? == self.kennung).then_some(())?;
        nr.parse::<u64>().ok().filter(|nr| *nr < self.naechste_nr)
    }

    /// Was seit `marke` geschehen ist — ohne Marke die letzten Zeilen.
    pub fn auszug(
        &mut self,
        marke: Option<&str>,
        sparte: Option<Sparte>,
        max: usize,
        jetzt: u64,
    ) -> Value {
        self.fahrten_schliessen(jetzt, false);
        let max = max.clamp(1, ANTWORT_MAX);
        let seit = marke.and_then(|m| self.marke_lesen(m));
        let unbekannt = marke.is_some() && seit.is_none();
        let ab = seit.unwrap_or(0);
        let passt = |e: &&Eintrag| sparte.is_none_or(|s| e.sparte == s);
        let neue: Vec<&Eintrag> = self.eintraege.iter().filter(|e| e.nr > ab).collect();
        let uebrige = neue.iter().filter(|e| !passt(e)).count();
        let mut gezeigt: Vec<&Eintrag> = neue.into_iter().filter(passt).collect();
        let ausgelassen = gezeigt.len().saturating_sub(max);
        gezeigt.drain(..ausgelassen);
        // Nach der Zeit des Geschehens: Eine Fahrt wird eingetragen, wenn sie
        // zur Ruhe gekommen ist, geschah aber davor.
        gezeigt.sort_by_key(|e| e.zeit_ms);
        let mut antwort = Map::new();
        antwort.insert("marke".to_string(), json!(self.marke()));
        antwort.insert(
            "eintraege".to_string(),
            Value::Array(gezeigt.iter().map(|e| e.zeile(jetzt)).collect()),
        );
        let laufend: Vec<Value> = self
            .fahrten
            .iter()
            .filter(|f| sparte.is_none_or(|s| f.sparte == s))
            .map(|f| {
                let mut zeile = f.eintrag().zeile(jetzt);
                if let Some(objekt) = zeile.as_object_mut() {
                    objekt.remove("vorS");
                }
                zeile
            })
            .collect();
        if !laufend.is_empty() {
            antwort.insert("laufend".to_string(), Value::Array(laufend));
        }
        if ausgelassen > 0 {
            antwort.insert("ausgelassen".to_string(), json!(ausgelassen));
        }
        if uebrige > 0 {
            antwort.insert("andereBereiche".to_string(), json!(uebrige));
        }
        // Zwischen der Marke und dem ältesten Eintrag im Ring fehlt etwas.
        let aeltester = self.eintraege.front().map_or(self.naechste_nr, |e| e.nr);
        if let Some(seit) = seit
            && aeltester > seit + 1
        {
            antwort.insert("verloren".to_string(), json!(aeltester - seit - 1));
        }
        if unbekannt {
            antwort.insert("markeUnbekannt".to_string(), json!(true));
        }
        if !self.verbunden {
            antwort.insert("getrennt".to_string(), json!(true));
        }
        Value::Object(antwort)
    }
}

// ── Das Werkzeug ──────────────────────────────────────────────────────────

pub fn schema_verlauf() -> Value {
    json!({
        "type": "object",
        "properties": {
            "marke": {
                "type": "string",
                "description": "Die marke aus deiner letzten Antwort von verlauf: Dann kommt nur, \
                                was danach geschah. Ohne sie die letzten Zeilen."
            },
            "bereich": {
                "type": "string",
                "enum": Sparte::WOERTER,
                "description": "Nur ein Bereich: deck (Transport, Loop, Hotcue, Tempo, Laden), \
                                mixer, sequenzer (auch das Studio), projekt, aufnahme, schnitt, \
                                gesundheit oder engine. Die marke rückt trotzdem über alles vor."
            },
            "max": {
                "type": "integer",
                "minimum": 1,
                "maximum": ANTWORT_MAX,
                "description": "Wie viele Zeilen höchstens (Vorgabe 40): die neuesten; \
                                ausgelassen zählt die älteren."
            },
            "diagnose": {
                "type": "string",
                "description": "Eine diagnoseId aus einer Antwort (M-...) oder einer Grafikmeldung (G-...): \
                                Dann kommt, welche Engine-Wege unter ihr liefen - Route, Status, Dauer."
            }
        }
    })
}

impl Dienst {
    /// Liest nur das Journal des Drahtes - auch ohne Verbindung zur Engine (dann steht
    /// `getrennt` dabei).
    pub(crate) fn verlauf(&self, args: &Value) -> Value {
        // diagnose_ablauf: eine Kennung über Adapter, Engine und Grafik.
        if let Some(id) = args.get("diagnose").filter(|v| !v.is_null()) {
            let Some(id) = id.as_str().filter(|s| {
                !s.is_empty()
                    && s.len() <= 64
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            }) else {
                return self.live_fehler(
                    "diagnose ist eine diagnoseId aus einer Antwort (M-...) oder Grafikmeldung (G-...).",
                    "ungueltig",
                );
            };
            return match self
                .motor
                .hole(&format!("/diagnose?id={}", crate::url_kodieren(id)))
            {
                Ok(a) if a.status == 200 => {
                    self.werkzeug_ok("", None, "ok", json!({"diagnose": a.wert()}))
                }
                Ok(a) => self.live_fehler(
                    &format!(
                        "Die Engine nennt keine Diagnose ({}): {}",
                        a.status,
                        a.rumpf.trim()
                    ),
                    "abgelehnt",
                ),
                Err(e) => self.motor_fehler("", &e),
            };
        }
        let sparte = match args.get("bereich") {
            None | Some(Value::Null) => None,
            Some(wort) => match wort.as_str().and_then(Sparte::aus_wort) {
                Some(sparte) => Some(sparte),
                None => {
                    return self.live_fehler(
                        &format!("bereich ist eines von: {}.", Sparte::WOERTER.join(", ")),
                        "ungueltig",
                    );
                }
            },
        };
        let max = match args.get("max") {
            None | Some(Value::Null) => ANTWORT_VORGABE,
            Some(wert) => match wert
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .filter(|n| (1..=ANTWORT_MAX).contains(n))
            {
                Some(n) => n,
                None => {
                    return self.live_fehler(
                        &format!("max ist eine ganze Zahl von 1 bis {ANTWORT_MAX}."),
                        "ungueltig",
                    );
                }
            },
        };
        let marke = match args.get("marke") {
            None | Some(Value::Null) => None,
            Some(Value::String(marke)) => Some(marke.as_str()),
            Some(_) => {
                return self.live_fehler(
                    "marke ist der Text aus der letzten Antwort von verlauf.",
                    "ungueltig",
                );
            }
        };
        self.werkzeug_ok("", None, "ok", self.leitung.verlauf(marke, sparte, max))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testhilfe::{bild_mit, lade_deck, mischung_neutral};

    /// Ein Journal mit stehender Verbindung, dessen Basis ein Pult mit zwei
    /// Decks ist; Deck a trägt einen Track und steht.
    fn journal() -> (Journal, Value, Vec<Option<Value>>, Value) {
        let mut bild = bild_mit(2);
        lade_deck(&mut bild, 0, "ton.wav", false);
        bild.status["decks"][0]["positionS"] = json!(0.0);
        bild.status["audio"]["herzschlag"] = json!(0);
        bild.status["audio"]["periodeMs"] = json!(10.0);
        let mischung = mischung_neutral();
        let mut j = Journal::neu(0xabc, 4711);
        j.hello(7, 0);
        j.mischung(&mischung, 0);
        j.status(&bild.status, &bild.tracks, 0);
        (j, bild.status, bild.tracks, mischung)
    }

    /// Der nächste Bericht, 100 ms später: Die Audio-Uhr läuft mit, und jedes
    /// laufende Deck kommt so weit, wie sein Tempo es trägt.
    fn takt(j: &mut Journal, status: &mut Value, tracks: &[Option<Value>], jetzt: &mut u64) {
        schub(j, status, tracks, jetzt, 100);
    }

    /// Wie [`takt`], mit freiem Abstand (ein Bericht, der ausblieb).
    fn schub(
        j: &mut Journal,
        status: &mut Value,
        tracks: &[Option<Value>],
        jetzt: &mut u64,
        ms: u64,
    ) -> bool {
        *jetzt += ms;
        let schlaege = status["audio"]["herzschlag"].as_u64().unwrap_or(0) + ms / 10;
        status["audio"]["herzschlag"] = json!(schlaege);
        let sekunden = ms as f64 / 1000.0;
        for d in status["decks"].as_array_mut().expect("Decks") {
            if d["laeuft"] == true && d["wartetAufQuelle"] != true {
                let pos = d["positionS"].as_f64().unwrap_or(0.0);
                let pitch = d["pitchProzent"].as_f64().unwrap_or(0.0);
                d["positionS"] = json!(pos + sekunden * (1.0 + pitch / 100.0));
            }
        }
        j.status(status, tracks, *jetzt)
    }

    /// Zwei Decks, beide geladen und spielend, mit laufender Audio-Uhr: die
    /// Basis für alles, was die Engine von selbst tut.
    fn zwei_laufen() -> (Journal, Value, Vec<Option<Value>>) {
        let mut bild = bild_mit(2);
        lade_deck(&mut bild, 0, "master.wav", true);
        lade_deck(&mut bild, 1, "folgt.wav", true);
        for i in 0..2 {
            bild.status["decks"][i]["effektiveBpm"] = json!(128.0);
            bild.status["decks"][i]["ladeGeneration"] = json!(1);
        }
        bild.status["audio"]["herzschlag"] = json!(0);
        bild.status["audio"]["periodeMs"] = json!(10.0);
        let mut j = Journal::neu(0xabc, 4711);
        j.hello(7, 0);
        j.mischung(&mischung_neutral(), 0);
        j.status(&bild.status, &bild.tracks, 0);
        (j, bild.status, bild.tracks)
    }

    /// `(was, wer)` je Zeile.
    fn taten(z: &[Value]) -> Vec<(String, String)> {
        z.iter()
            .map(|e| {
                (
                    e["was"].as_str().expect("was").to_string(),
                    e["wer"].as_str().expect("wer").to_string(),
                )
            })
            .collect()
    }

    fn paar(was: &str, wer: &str) -> (String, String) {
        (was.to_string(), wer.to_string())
    }

    fn zeilen(j: &mut Journal, jetzt: u64) -> Vec<Value> {
        j.auszug(None, None, ANTWORT_MAX, jetzt)["eintraege"]
            .as_array()
            .expect("Liste")
            .clone()
    }

    #[test]
    fn mcp_verlauf_ohne_handlung_bleibt_leer_auch_wenn_ein_deck_laeuft() {
        let (mut j, mut status, tracks, mischung) = journal();
        let mut jetzt = 0;
        // Zwanzig Berichte Stillstand, dann spielt das Deck von Anfang an - aus
        // der Basis heraus, nicht als Flanke.
        for _ in 0..20 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
            j.mischung(&mischung, jetzt);
        }
        let a = j.auszug(None, None, 40, jetzt);
        assert_eq!(a["eintraege"], json!([]), "{a}");
        assert!(a.get("laufend").is_none(), "{a}");
        // Ein laufendes Deck, das nur weiterläuft, ist kein Geschehen: Die
        // Position wächst, wie die Uhr es erwartet.
        let mut bild = bild_mit(2);
        lade_deck(&mut bild, 0, "ton.wav", true);
        bild.status["audio"]["herzschlag"] = json!(0);
        bild.status["audio"]["periodeMs"] = json!(10.0);
        let mut j = Journal::neu(1, 1);
        j.hello(7, 0);
        j.status(&bild.status, &bild.tracks, 0);
        let mut jetzt = 0;
        for _ in 0..50 {
            takt(&mut j, &mut bild.status, &bild.tracks, &mut jetzt);
        }
        assert_eq!(zeilen(&mut j, jetzt), Vec::<Value>::new());
        // Kontrolle des Melders: Derselbe Lauf mit einem Sprung meldet ihn.
        bild.status["decks"][0]["positionS"] = json!(100.0);
        takt(&mut j, &mut bild.status, &bild.tracks, &mut jetzt);
        let z = zeilen(&mut j, jetzt);
        assert_eq!(z.len(), 1, "{z:?}");
        assert_eq!(z[0]["was"], "seek");
    }

    #[test]
    fn mcp_verlauf_nennt_play_seek_loop_hotcue_und_pause_in_der_reihenfolge_des_geschehens() {
        let (mut j, mut status, tracks, _) = journal();
        let mut jetzt = 0;
        // Play.
        status["decks"][0]["laeuft"] = json!(true);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        for _ in 0..5 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        // Sprung auf 60 s.
        status["decks"][0]["positionS"] = json!(60.0);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        // Schleife an.
        status["decks"][0]["loopAn"] = json!(true);
        status["decks"][0]["loopVonS"] = json!(60.0);
        status["decks"][0]["loopBisS"] = json!(62.0);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        // Die Schleife läuft dreissig Berichte lang um (60 → 62 → 60 …): kein Sprung.
        for _ in 0..30 {
            let pos = status["decks"][0]["positionS"].as_f64().unwrap();
            if pos + 0.1 >= 62.0 {
                status["decks"][0]["positionS"] = json!(pos - 2.0);
            }
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        // Hotcue 3 gesetzt.
        status["decks"][0]["hotcues"][2] = json!(61.5);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        // Pause.
        status["decks"][0]["laeuft"] = json!(false);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        let z = zeilen(&mut j, jetzt);
        let taten: Vec<&str> = z.iter().map(|e| e["was"].as_str().unwrap()).collect();
        assert_eq!(
            taten,
            ["play", "seek", "loop", "hotcue 3", "pause"],
            "{z:?}"
        );
        assert!(
            z.iter()
                .all(|e| e["bereich"] == "deck" && e["gegenstand"] == "a")
        );
        assert_eq!(z[1]["nach"], 60.1, "die Position nach dem Sprung: {}", z[1]);
        assert_eq!(z[2]["von"], "aus");
        assert_eq!(z[2]["nach"], json!([60.0, 62.0]));
        assert_eq!(z[3]["nach"], 61.5);
        // Niemand aus dieser Sitzung hat etwas gesendet.
        assert!(z.iter().all(|e| e["wer"] == "mensch"), "{z:?}");
        // Die Zeit steht dabei, die jüngste Zeile zuletzt.
        assert_eq!(z[4]["vorS"], 0.0);
        assert!(z[0]["vorS"].as_f64().unwrap() > 3.0, "{}", z[0]);
    }

    #[test]
    fn mcp_verlauf_stop_und_trackende_sind_keine_pause_und_kein_sprung() {
        let (mut j, mut status, tracks, _) = journal();
        let mut jetzt = 0;
        status["decks"][0]["laeuft"] = json!(true);
        for _ in 0..10 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        // Stop: zurück an den Anfang.
        status["decks"][0]["laeuft"] = json!(false);
        status["decks"][0]["positionS"] = json!(0.0);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        // Wieder los und bis ans Ende.
        status["decks"][0]["laeuft"] = json!(true);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        status["decks"][0]["laeuft"] = json!(false);
        status["decks"][0]["amEnde"] = json!(true);
        status["decks"][0]["positionS"] = json!(240.0);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        let z = zeilen(&mut j, jetzt);
        let taten: Vec<&str> = z.iter().map(|e| e["was"].as_str().unwrap()).collect();
        assert_eq!(taten, ["play", "stop", "play", "zuEnde"], "{z:?}");
        assert_eq!(z[3]["wer"], "engine", "ein Track endet von selbst");
    }

    /// Ein Journal, dessen Deck a ausgelaufen ist: Es steht seit drei Sekunden
    /// am Ende (240 s). Im Ring: das Play davor und das Trackende.
    fn am_trackende() -> (Journal, Value, Vec<Option<Value>>, u64) {
        let (mut j, mut status, tracks, _) = journal();
        let mut jetzt = 0;
        status["decks"][0]["laeuft"] = json!(true);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        status["decks"][0]["laeuft"] = json!(false);
        status["decks"][0]["amEnde"] = json!(true);
        status["decks"][0]["positionS"] = json!(240.0);
        for _ in 0..30 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        let z = zeilen(&mut j, jetzt);
        assert_eq!(
            taten(&z),
            [paar("play", "mensch"), paar("zuEnde", "engine")],
            "{z:?}"
        );
        (j, status, tracks, jetzt)
    }

    #[test]
    fn mcp_verlauf_play_am_trackende_ist_eine_zeile_und_kein_sprung_den_jemand_gemacht_haette() {
        // Steht ein Deck am Ende, spult die Engine beim Play selbst zurück (`Deck::play`:
        // bei `am_ende` zuerst `suche(0)`). Der Weg von 240 s auf 0 ist kein Sprung, den
        // jemand gemacht hätte.
        let (mut j, mut status, tracks, mut jetzt) = am_trackende();
        j.eigener_befehl("play", &json!({ "deck": "a" }), jetzt);
        status["decks"][0]["laeuft"] = json!(true);
        status["decks"][0]["amEnde"] = json!(false);
        status["decks"][0]["positionS"] = json!(0.0);
        for _ in 0..10 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        let z = zeilen(&mut j, jetzt);
        assert_eq!(taten(&z)[2..], [paar("play", "du")], "{z:?}");
        assert_eq!(z[2]["beiS"], 0.1, "von vorn: {}", z[2]);

        let (mut j, mut status, tracks, mut jetzt) = am_trackende();
        status["decks"][0]["laeuft"] = json!(true);
        status["decks"][0]["amEnde"] = json!(false);
        status["decks"][0]["positionS"] = json!(0.0);
        for _ in 0..10 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        let z = zeilen(&mut j, jetzt);
        assert_eq!(taten(&z)[2..], [paar("play", "mensch")], "{z:?}");

        // Lauf, Ende und Position sind drei Zahlen des Callbacks: Zeigt ein
        // Bericht schon den Lauf, aber noch das Ende, und erst der nächste den
        // Kopf am Anfang, bleibt es eine Zeile. Ebenso, wenn das Deck nach dem
        // Play auf sein Material wartet (der Kopf steht am Anfang, `laeuft` ist wahr).
        let (mut j, mut status, tracks, mut jetzt) = am_trackende();
        j.eigener_befehl("play", &json!({ "deck": "a" }), jetzt);
        status["decks"][0]["laeuft"] = json!(true);
        status["decks"][0]["wartetAufQuelle"] = json!(true);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        status["decks"][0]["amEnde"] = json!(false);
        status["decks"][0]["positionS"] = json!(0.0);
        for _ in 0..5 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        status["decks"][0]["wartetAufQuelle"] = json!(false);
        for _ in 0..10 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        let z = zeilen(&mut j, jetzt);
        assert_eq!(taten(&z)[2..], [paar("play", "du")], "{z:?}");

        // Kontrolle 1: Vom Ende weg ohne Anlaufen bringt den Kopf nur ein Befehl. Das ist
        // ein Sprung.
        let (mut j, mut status, tracks, mut jetzt) = am_trackende();
        status["decks"][0]["amEnde"] = json!(false);
        status["decks"][0]["positionS"] = json!(50.0);
        for _ in 0..10 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        let z = zeilen(&mut j, jetzt);
        assert_eq!(taten(&z)[2..], [paar("seek", "mensch")], "{z:?}");
        assert_eq!(z[2]["von"], 240.0);
        assert_eq!(z[2]["nach"], 50.0);

        // Kontrolle 2: Läuft das Deck vom Ende an und der Kopf steht nicht am
        // Anfang, ist ausser dem Play jemand gesprungen - auch nach einem
        // eigenen Play ist das nicht der Agent.
        let (mut j, mut status, tracks, mut jetzt) = am_trackende();
        j.eigener_befehl("play", &json!({ "deck": "a" }), jetzt);
        status["decks"][0]["laeuft"] = json!(true);
        status["decks"][0]["amEnde"] = json!(false);
        status["decks"][0]["positionS"] = json!(100.0);
        for _ in 0..10 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        let z = zeilen(&mut j, jetzt);
        assert_eq!(
            taten(&z)[2..],
            [paar("play", "du"), paar("seek", "mensch")],
            "{z:?}"
        );
        assert_eq!(z[3]["nach"], 100.1);

        let (j, status, _, _) = am_trackende();
        let alt = j.decks[0].clone().expect("Deck a");
        let mut neu = alt.clone();
        neu.laeuft = true;
        neu.am_ende = false;
        neu.position_s = 0.1;
        let dt = [Some(0.1), Some(0.1)];
        assert!(
            !Journal::gesprungen(&alt, &neu, dt, alt.am_ende),
            "vom Ende angespielt"
        );
        let mut ohne_ende = alt.clone();
        ohne_ende.am_ende = false;
        assert!(
            Journal::gesprungen(&ohne_ende, &neu, dt, ohne_ende.am_ende),
            "derselbe Weg, ohne dass das Deck am Ende stand: ein Sprung"
        );
        assert_eq!(status["decks"][0]["amEnde"], true);
    }

    #[test]
    fn mcp_verlauf_eine_reglerfahrt_ist_ein_eintrag_mit_anfang_ende_und_dauer() {
        let (mut j, mut status, tracks, mut mischung) = journal();
        let mut jetzt = 0;
        // Der Kanalfader von Deck a fährt in zwölf Schritten von 0 auf -24 dB.
        for schritt in 1..=12 {
            mischung["deckGainDb"][0] = json!(-2.0 * f64::from(schritt));
            takt(&mut j, &mut status, &tracks, &mut jetzt);
            j.mischung(&mischung, jetzt);
        }
        // Noch in Bewegung: kein Eintrag, aber unter `laufend` zu sehen.
        let a = j.auszug(None, None, 40, jetzt);
        assert_eq!(a["eintraege"], json!([]), "{a}");
        assert_eq!(a["laufend"][0]["was"], "faderDb");
        assert_eq!(a["laufend"][0]["nach"], -24.0);
        assert!(a["laufend"][0].get("vorS").is_none(), "{a}");
        // Sieben Takte Ruhe: genau ein Eintrag.
        for _ in 0..8 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
            j.mischung(&mischung, jetzt);
        }
        let z = zeilen(&mut j, jetzt);
        assert_eq!(z.len(), 1, "{z:?}");
        assert_eq!(z[0]["bereich"], "mixer");
        assert_eq!(z[0]["gegenstand"], "a");
        assert_eq!(z[0]["was"], "faderDb");
        assert_eq!(z[0]["von"], 0.0);
        assert_eq!(z[0]["nach"], -24.0);
        assert_eq!(z[0]["dauerS"], 1.1);
        assert_eq!(z[0]["wer"], "mensch");
        assert!(j.auszug(None, None, 40, jetzt).get("laufend").is_none());
        // Kontrolle: Zwei Fahrten mit einer Pause dazwischen sind zwei Einträge.
        mischung["deckGainDb"][0] = json!(-30.0);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        j.mischung(&mischung, jetzt);
        for _ in 0..8 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        assert_eq!(zeilen(&mut j, jetzt).len(), 2);
    }

    #[test]
    fn mcp_verlauf_hin_und_zurueck_nennt_wie_weit_der_regler_war() {
        let (mut j, mut status, tracks, mut mischung) = journal();
        let mut jetzt = 0;
        for wert in [-0.5, -1.0, -0.5, 0.0] {
            mischung["crossfader"] = json!(wert);
            takt(&mut j, &mut status, &tracks, &mut jetzt);
            j.mischung(&mischung, jetzt);
        }
        for _ in 0..8 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        let z = zeilen(&mut j, jetzt);
        assert_eq!(z.len(), 1, "{z:?}");
        assert_eq!(z[0]["gegenstand"], "mixer");
        assert_eq!(z[0]["was"], "crossfader");
        assert_eq!(z[0]["von"], 0.0);
        assert_eq!(z[0]["nach"], 0.0);
        assert_eq!(z[0]["ueber"], -1.0);
    }

    #[test]
    fn mcp_verlauf_unterscheidet_dich_vom_menschen_am_eigenen_befehl() {
        let (mut j, mut status, tracks, mut mischung) = journal();
        let mut jetzt = 0;
        // Diese Sitzung sendet play auf Deck a und stellt den Crossfader.
        j.eigener_befehl("play", &json!({ "deck": "a" }), jetzt);
        j.eigener_befehl("setCrossfader", &json!({ "position": -1.0 }), jetzt);
        status["decks"][0]["laeuft"] = json!(true);
        mischung["crossfader"] = json!(-1.0);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        j.mischung(&mischung, jetzt);
        mischung["deckGainDb"][1] = json!(-9.0);
        j.mischung(&mischung, jetzt);
        for _ in 0..30 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        status["decks"][0]["laeuft"] = json!(false);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        let z = zeilen(&mut j, jetzt);
        let wer = |was: &str| {
            z.iter()
                .find(|e| e["was"] == was)
                .unwrap_or_else(|| panic!("{was} fehlt: {z:?}"))["wer"]
                .clone()
        };
        assert_eq!(wer("play"), "du");
        assert_eq!(wer("crossfader"), "du");
        assert_eq!(wer("faderDb"), "mensch");
        assert_eq!(wer("pause"), "mensch");
        // Ein Befehl an Deck b erklärt nichts auf Deck a.
        let (mut j, mut status, tracks, _) = journal();
        let mut jetzt = 0;
        j.eigener_befehl("play", &json!({ "deck": "b" }), jetzt);
        status["decks"][0]["laeuft"] = json!(true);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        assert_eq!(zeilen(&mut j, jetzt)[0]["wer"], "mensch");

        // Ein eigener Befehl erklärt nur seine Wirkung.
        let (mut j, mut status, tracks, _) = journal();
        let mut jetzt = 0;
        j.eigener_befehl("play", &json!({ "deck": "a" }), jetzt);
        status["decks"][0]["laeuft"] = json!(true);
        for _ in 0..5 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        status["decks"][0]["laeuft"] = json!(false);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        status["decks"][0]["positionS"] = json!(50.0);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        let z = zeilen(&mut j, jetzt);
        assert_eq!(
            taten(&z),
            [
                paar("play", "du"),
                paar("pause", "mensch"),
                paar("seek", "mensch")
            ],
            "{z:?}"
        );
        // Kontrolle: Ein eigenes pause erklärt das Anhalten, ein eigenes seek den Sprung,
        // und ein eigenes stop beides in einem.
        for _ in 0..20 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        status["decks"][0]["laeuft"] = json!(true);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        j.eigener_befehl("pause", &json!({ "deck": "a" }), jetzt);
        status["decks"][0]["laeuft"] = json!(false);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        for _ in 0..20 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        j.eigener_befehl("seek", &json!({ "deck": "a", "positionS": 80.0 }), jetzt);
        status["decks"][0]["positionS"] = json!(80.0);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        for _ in 0..20 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        status["decks"][0]["laeuft"] = json!(true);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        for _ in 0..20 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        j.eigener_befehl("stop", &json!({ "deck": "a" }), jetzt);
        status["decks"][0]["laeuft"] = json!(false);
        status["decks"][0]["positionS"] = json!(0.0);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        let z = zeilen(&mut j, jetzt);
        assert_eq!(
            taten(&z)[3..],
            [
                paar("play", "mensch"),
                paar("pause", "du"),
                paar("seek", "du"),
                paar("play", "mensch"),
                paar("stop", "du")
            ],
            "{z:?}"
        );
    }

    #[test]
    fn mcp_verlauf_ein_eigenes_laden_bleibt_deines_auch_wenn_die_analyse_dauert() {
        let mut bild = bild_mit(2);
        let mut j = Journal::neu(1, 1);
        j.hello(7, 0);
        j.status(&bild.status, &bild.tracks, 0);
        // Diese Sitzung lädt auf Deck a; der Track ist erst nach fünf Sekunden da.
        j.eigener_befehl(
            "loadTrack",
            &json!({ "deck": "a", "path": "gross.flac" }),
            0,
        );
        lade_deck(&mut bild, 0, "gross.flac", false);
        bild.status["decks"][0]["ladeGeneration"] = json!(1);
        j.status(&bild.status, &bild.tracks, 5_000);
        bild.tracks[0] = Some(json!({ "name": "anderes.wav" }));
        bild.status["decks"][0]["ladeGeneration"] = json!(2);
        j.status(&bild.status, &bild.tracks, 8_000);
        let z = zeilen(&mut j, 8_000);
        assert_eq!(z.len(), 2, "{z:?}");
        assert_eq!(z[0]["nach"], "gross.flac");
        assert_eq!(z[0]["wer"], "du", "fünf Sekunden nach dem eigenen Befehl");
        assert_eq!(z[1]["nach"], "anderes.wav");
        assert_eq!(z[1]["wer"], "mensch");
        // Kontrolle: Ein anderer Befehl erklärt nach fünf Sekunden nichts mehr.
        let mut bild = bild_mit(2);
        lade_deck(&mut bild, 0, "ton.wav", false);
        let mut j = Journal::neu(1, 1);
        j.hello(7, 0);
        j.status(&bild.status, &bild.tracks, 0);
        j.eigener_befehl("play", &json!({ "deck": "a" }), 0);
        bild.status["decks"][0]["laeuft"] = json!(true);
        j.status(&bild.status, &bild.tracks, 5_000);
        assert_eq!(zeilen(&mut j, 5_000)[0]["wer"], "mensch");
    }

    #[test]
    fn mcp_verlauf_laden_wechseln_und_entladen_nennen_den_titel() {
        let mut bild = bild_mit(2);
        let mut j = Journal::neu(1, 1);
        j.hello(7, 0);
        j.status(&bild.status, &bild.tracks, 0);
        // Geladen: Die Flanke von hatTrack, der Name aus den Trackangaben.
        lade_deck(&mut bild, 1, "Erster\nTitel.wav", false);
        bild.status["decks"][1]["ladeGeneration"] = json!(1);
        // Der Track bringt zwei Hotcues aus der Bibliothek mit: kein Geschehen.
        bild.status["decks"][1]["hotcues"] = json!([1.0, null, 3.0, null, null, null, null, null]);
        j.status(&bild.status, &bild.tracks, 100);
        bild.tracks[1] = Some(json!({ "name": "Zweiter.wav" }));
        bild.status["decks"][1]["ladeGeneration"] = json!(2);
        bild.status["decks"][1]["positionS"] = json!(0.0);
        j.status(&bild.status, &bild.tracks, 200);
        // Entladen.
        bild.status["decks"][1]["hatTrack"] = json!(false);
        j.status(&bild.status, &bild.tracks, 300);
        let z = zeilen(&mut j, 300);
        let taten: Vec<&str> = z.iter().map(|e| e["was"].as_str().unwrap()).collect();
        assert_eq!(taten, ["geladen", "geladen", "entladen"], "{z:?}");
        assert_eq!(z[0]["gegenstand"], "b");
        assert_eq!(z[0]["nach"], "Erster Titel.wav", "ohne Steuerzeichen");
        assert_eq!(z[1]["von"], "Erster Titel.wav");
        assert_eq!(z[1]["nach"], "Zweiter.wav");
        assert_eq!(z[2]["von"], "Zweiter.wav");
    }

    #[test]
    fn mcp_verlauf_marke_liefert_nur_neues_und_zaehlt_was_verloren_ging() {
        let (mut j, mut status, tracks, _) = journal();
        let mut jetzt = 0;
        status["decks"][0]["laeuft"] = json!(true);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        let erste = j.auszug(None, None, 40, jetzt);
        assert_eq!(erste["eintraege"].as_array().unwrap().len(), 1);
        let marke = erste["marke"].as_str().unwrap().to_string();
        assert_eq!(marke, "kabc-1");
        // Nichts Neues: leer, dieselbe Marke.
        let nichts = j.auszug(Some(&marke), None, 40, jetzt);
        assert_eq!(nichts["eintraege"], json!([]));
        assert_eq!(nichts["marke"], marke);
        // Etwas Neues: nur das.
        status["decks"][0]["laeuft"] = json!(false);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        let neu = j.auszug(Some(&marke), None, 40, jetzt);
        assert_eq!(neu["eintraege"].as_array().unwrap().len(), 1);
        assert_eq!(neu["eintraege"][0]["was"], "pause");
        assert_eq!(neu["marke"], "kabc-2");
        // Mehr als der Ring fasst: Die Antwort sagt, wie viel fehlt und wie viel
        // sie auslässt.
        for n in 0..(RING_MAX + 10) {
            status["decks"][0]["laeuft"] = json!(n % 2 == 0);
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        let voll = j.auszug(Some("kabc-2"), None, 40, jetzt);
        assert_eq!(voll["eintraege"].as_array().unwrap().len(), 40);
        assert_eq!(voll["verloren"], 10);
        assert_eq!(voll["ausgelassen"], RING_MAX - 40);
        // Eine Marke aus einem anderen Lauf des Adapters gilt nicht - und wird benannt.
        let fremd = j.auszug(Some("kdead-3"), None, 5, jetzt);
        assert_eq!(fremd["markeUnbekannt"], true);
        assert_eq!(fremd["eintraege"].as_array().unwrap().len(), 5);
        for kaputt in ["", "abc", "kabc-", "kabc-99999999"] {
            assert_eq!(
                j.auszug(Some(kaputt), None, 5, jetzt)["markeUnbekannt"],
                true,
                "{kaputt:?}"
            );
        }
    }

    #[test]
    fn mcp_verlauf_filtert_nach_bereich_und_zaehlt_den_rest() {
        let (mut j, mut status, tracks, mut mischung) = journal();
        let mut jetzt = 0;
        status["decks"][0]["laeuft"] = json!(true);
        mischung["pfl"][0] = json!(true);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        j.mischung(&mischung, jetzt);
        let nur = j.auszug(None, Some(Sparte::Mixer), 40, jetzt);
        assert_eq!(nur["eintraege"].as_array().unwrap().len(), 1, "{nur}");
        assert_eq!(nur["eintraege"][0]["was"], "pfl");
        assert_eq!(nur["andereBereiche"], 1);
        for wort in Sparte::WOERTER {
            assert_eq!(Sparte::aus_wort(wort).map(Sparte::wort), Some(wort));
        }
        assert_eq!(Sparte::aus_wort("alles"), None);
    }

    #[test]
    fn mcp_verlauf_projekt_und_zeitlinie_kennen_ihre_sitzung() {
        let (mut j, mut status, tracks, _) = journal();
        let mut jetzt = 0;
        for (name, sitzung) in [
            ("Set A", json!(9)),
            ("Set B", json!(4711)),
            ("Set C", Value::Null),
        ] {
            j.ereignis(
                "projektGeschrieben",
                &json!({ "projekt": name, "format": "kanonisch", "revision": "3f2a", "sessionId": sitzung }),
                jetzt,
            );
        }
        j.ereignis(
            "seqZeitlinie",
            &json!({ "adresse": 255, "aktiv": true, "spielend": true, "projekt": "Beat 1",
                     "transportRevision": 1, "sessionId": 3 }),
            jetzt,
        );
        status["seqPositionen"] =
            json!([{ "adresse": 255, "position": { "tick": 0, "subTick": 0 } }]);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        // Eine ältere Quittung setzt den Stand nicht zurück.
        j.ereignis(
            "seqZeitlinie",
            &json!({ "adresse": 255, "aktiv": false, "transportRevision": 0, "sessionId": 3 }),
            jetzt,
        );
        // Er hält an: Der Kopf verschwindet aus dem Bericht.
        status["seqPositionen"] = json!([]);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        let z = zeilen(&mut j, jetzt);
        let taten: Vec<(&str, &str)> = z
            .iter()
            .map(|e| {
                (
                    e["gegenstand"].as_str().unwrap(),
                    e["was"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            taten,
            [
                ("Set A", "gesichert"),
                ("Set B", "gesichert"),
                ("Set C", "gesichert"),
                ("global", "zeitlinie"),
                ("global", "studio"),
                ("global", "studio"),
            ],
            "{z:?}"
        );
        assert_eq!(z[0]["wer"], "mensch");
        assert_eq!(z[1]["wer"], "du");
        assert_eq!(
            z[2]["wer"], "unbekannt",
            "ohne Angabe weiss es niemand - und das steht da: {}",
            z[2]
        );
        assert_eq!(z[3]["nach"], "Beat 1");
        assert_eq!(z[3]["wer"], "mensch");
        assert_eq!(z[4]["nach"], "spielt");
        assert_eq!(z[4]["projekt"], "Beat 1");
        assert_eq!(z[4]["wer"], "mensch");
        assert_eq!(z[5]["nach"], "steht");
        // Dieselbe Quittung aus dieser Verbindung (Sitzung 7) heisst du.
        j.ereignis(
            "seqZeitlinie",
            &json!({ "adresse": 1, "aktiv": true, "projekt": "Beat 2", "transportRevision": 1,
                     "sessionId": 7 }),
            jetzt,
        );
        let z = zeilen(&mut j, jetzt);
        assert_eq!(z.last().unwrap()["gegenstand"], "b");
        assert_eq!(z.last().unwrap()["wer"], "du");
    }

    #[test]
    fn mcp_verlauf_stoerungen_sind_ein_eintrag_und_ein_reset_ist_keiner() {
        let (mut j, mut status, tracks, _) = journal();
        let mut jetzt = 0;
        status["audio"]["takt"] = json!({ "luecken2": 0, "deadlineUeberschreitungen": 0 });
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        // Fünf Aussetzer in fünf Berichten: eine Fahrt.
        for n in 1..=5 {
            status["audio"]["takt"]["luecken2"] = json!(n);
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        for _ in 0..8 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        let z = zeilen(&mut j, jetzt);
        assert_eq!(z.len(), 1, "{z:?}");
        assert_eq!(z[0]["bereich"], "gesundheit");
        assert_eq!(z[0]["gegenstand"], "audio");
        assert_eq!(z[0]["was"], "aussetzer");
        assert_eq!(z[0]["von"], 0);
        assert_eq!(z[0]["nach"], 5);
        assert_eq!(z[0]["wer"], "engine");
        // taktReset stellt den Zähler zurück: kein Eintrag, und danach zählt es neu.
        status["audio"]["takt"]["luecken2"] = json!(0);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        for _ in 0..8 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        assert_eq!(zeilen(&mut j, jetzt).len(), 1);
        // Ein Fehler, den die Engine von sich aus meldet, steht da; die Antwort
        // auf einen eigenen Befehl (mit id) nicht.
        j.ereignis(
            "error",
            &json!({ "code": "intern", "message": "Gerät weg" }),
            jetzt,
        );
        j.ereignis(
            "error",
            &json!({ "id": 12, "code": "badRequest", "message": "nein" }),
            jetzt,
        );
        let z = zeilen(&mut j, jetzt);
        assert_eq!(z.len(), 2, "{z:?}");
        assert_eq!(z[1]["nach"], "Gerät weg");
    }

    #[test]
    fn mcp_verlauf_abriss_und_neue_verbindung_stehen_da_und_erfinden_nichts() {
        let (mut j, mut status, tracks, mischung) = journal();
        let mut jetzt = 0;
        status["decks"][0]["laeuft"] = json!(true);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        // Die Verbindung reisst ab; der Draht meldet es bei jedem gescheiterten
        // Versuch erneut - eingetragen wird es einmal.
        j.getrennt(jetzt);
        j.getrennt(jetzt + 100);
        j.getrennt(jetzt + 300);
        assert_eq!(j.auszug(None, None, 40, jetzt)["getrennt"], true);
        // Die Engine ist neu gestartet: leere Decks, anderer Spiegel. Der erste
        // Bericht der neuen Verbindung ist die Basis, kein Geschehen.
        jetzt += 5_000;
        j.hello(1, jetzt);
        let frisch = bild_mit(2);
        let mut anders = mischung.clone();
        anders["crossfader"] = json!(0.7);
        j.mischung(&anders, jetzt);
        j.status(&frisch.status, &frisch.tracks, jetzt);
        let z = zeilen(&mut j, jetzt);
        let taten: Vec<&str> = z.iter().map(|e| e["was"].as_str().unwrap()).collect();
        assert_eq!(taten, ["play", "verbindung", "verbindung"], "{z:?}");
        assert_eq!(z[1]["nach"], "getrennt");
        assert_eq!(z[2]["nach"], "verbunden");
        assert!(j.auszug(None, None, 40, jetzt).get("getrennt").is_none());
        let mut nie = Journal::neu(1, 1);
        nie.getrennt(0);
        nie.getrennt(100);
        assert_eq!(zeilen(&mut nie, 100), Vec::<Value>::new());
    }

    #[test]
    fn mcp_verlauf_das_werkzeug_liest_mit_marke_filter_und_dem_recht_lesen() {
        use crate::Rechte;
        use crate::testhilfe::{Puppenleitung, dienst_mit_leitung, rufe};
        use std::sync::Arc;
        let mut bild = bild_mit(2);
        lade_deck(&mut bild, 0, "ton.wav", false);
        let leitung = Arc::new(Puppenleitung::neu(bild.clone()));
        // Der Draht füttert das Journal: Basis, dann spielt Deck a, dann geht PFL an.
        leitung.journal(|j, uhr| {
            j.hello(7, 0);
            j.mischung(&mischung_neutral(), 0);
            j.status(&bild.status, &bild.tracks, 0);
            let mut status = bild.status.clone();
            status["decks"][0]["laeuft"] = json!(true);
            j.status(&status, &bild.tracks, 100);
            let mut mischung = mischung_neutral();
            mischung["pfl"][1] = json!(true);
            j.mischung(&mischung, 200);
            *uhr = 2_200;
        });
        // Das Recht lesen genügt - es ist die Vorgabe.
        let dienst = dienst_mit_leitung(Arc::clone(&leitung), Rechte::vorgabe());
        let (a, fehler) = rufe(&dienst, "verlauf", json!({}));
        assert!(!fehler, "{a}");
        assert_eq!(a["status"], "ok");
        let zeilen = a["eintraege"].as_array().expect("Liste");
        assert_eq!(zeilen.len(), 2, "{a}");
        assert_eq!(zeilen[0]["was"], "play");
        assert_eq!(zeilen[0]["vorS"], 2.1);
        assert_eq!(zeilen[1]["was"], "pfl");
        assert_eq!(zeilen[1]["gegenstand"], "b");
        // Mit der Marke kommt nichts Altes wieder.
        let marke = a["marke"].as_str().expect("Marke").to_string();
        let (b, _) = rufe(&dienst, "verlauf", json!({ "marke": marke }));
        assert_eq!(b["eintraege"], json!([]), "{b}");
        // Der Filter zeigt einen Bereich und zählt den Rest.
        let (c, _) = rufe(&dienst, "verlauf", json!({ "bereich": "mixer", "max": 5 }));
        assert_eq!(c["eintraege"].as_array().expect("Liste").len(), 1, "{c}");
        assert_eq!(c["andereBereiche"], 1);
        // Unsinn wird benannt, nicht übergangen.
        for args in [
            json!({ "bereich": "alles" }),
            json!({ "max": 0 }),
            json!({ "max": 101 }),
            json!({ "max": "viel" }),
            json!({ "marke": 12 }),
        ] {
            let (r, fehler) = rufe(&dienst, "verlauf", args.clone());
            assert!(fehler, "{args}: {r}");
            assert_eq!(r["status"], "ungueltig", "{args}");
        }
        // Ohne das Recht lesen geht auch das nicht.
        let ohne = dienst_mit_leitung(leitung, Rechte::default());
        let (r, fehler) = rufe(&ohne, "verlauf", json!({}));
        assert!(fehler);
        assert_eq!(r["status"], "recht_fehlt");
    }

    // ── Was die Engine selbst tut

    #[test]
    fn mcp_verlauf_der_sync_waechter_fuellt_den_ring_nicht_und_heisst_nicht_mensch() {
        // Deck b steht im Dauer-Sync. Der Wächter verzieht sein Tempo für vier
        // Schläge um 1,8 % und stellt es zurück - sechshundertmal, einmal mit
        // kurzer und einmal mit langer Ruhe dazwischen.
        for ruhe_takte in [30u32, 80] {
            let (mut j, mut status, tracks) = zwei_laufen();
            status["decks"][0]["syncMaster"] = json!(true);
            status["decks"][1]["syncDauer"] = json!(true);
            let mut jetzt = 0;
            takt(&mut j, &mut status, &tracks, &mut jetzt);
            // Den Schalter selbst hat jemand gedrückt: ein Eintrag, und der gilt.
            let basis = zeilen(&mut j, jetzt);
            assert_eq!(
                taten(&basis),
                [paar("syncMaster", "mensch"), paar("syncDauer", "mensch")],
                "{basis:?}"
            );
            let mut mitten = Value::Null;
            for runde in 0..600 {
                status["decks"][1]["pitchProzent"] = json!(1.8);
                stelle(
                    &mut status,
                    1,
                    "tempo",
                    json!({ "von": "engine", "nr": runde * 2 + 1 }),
                );
                for _ in 0..19 {
                    takt(&mut j, &mut status, &tracks, &mut jetzt);
                }
                if runde == 300 {
                    mitten = j.auszug(None, None, 40, jetzt);
                }
                status["decks"][1]["pitchProzent"] = json!(0.0);
                stelle(
                    &mut status,
                    1,
                    "tempo",
                    json!({ "von": "engine", "nr": runde * 2 + 2 }),
                );
                for _ in 0..ruhe_takte {
                    takt(&mut j, &mut status, &tracks, &mut jetzt);
                }
            }
            for _ in 0..80 {
                takt(&mut j, &mut status, &tracks, &mut jetzt);
            }
            let z = zeilen(&mut j, jetzt);
            assert_eq!(
                z.len(),
                2,
                "nach 600 Korrekturen (Ruhe {ruhe_takte} Takte) steht nur der Anfang: {:?}",
                taten(&z)
            );
            // Der ausgewiesene Wächter bleibt Engine; der laufende Rhythmus allein würde ohne
            // Stellfeld keinen Urheber beweisen.
            assert_eq!(mitten["laufend"][0]["was"], "pitchProzent", "{mitten}");
            assert_eq!(mitten["laufend"][0]["gegenstand"], "b");
            assert_eq!(mitten["laufend"][0]["wer"], "engine");
            assert_eq!(mitten["laufend"][0]["durch"], "sync");
            assert!(j.auszug(None, None, 40, jetzt).get("laufend").is_none());
        }
        // Kontrolle: Dieselben Tempozüge ohne Dauer-Sync stehen im Journal - und keiner
        // heisst engine.
        let (mut j, mut status, tracks) = zwei_laufen();
        let mut jetzt = 0;
        for _ in 0..5 {
            status["decks"][1]["pitchProzent"] = json!(1.8);
            for _ in 0..19 {
                takt(&mut j, &mut status, &tracks, &mut jetzt);
            }
            status["decks"][1]["pitchProzent"] = json!(0.0);
            for _ in 0..80 {
                takt(&mut j, &mut status, &tracks, &mut jetzt);
            }
        }
        let z = zeilen(&mut j, jetzt);
        assert_eq!(z.len(), 10, "{:?}", taten(&z));
        for (n, e) in z.iter().enumerate() {
            assert_eq!(e["was"], "pitchProzent");
            assert_eq!(
                e["wer"],
                if n % 2 == 0 { "mensch" } else { "unbekannt" },
                "{e}"
            );
            assert!(e.get("durch").is_none(), "{e}");
        }
    }

    #[test]
    fn mcp_verlauf_ein_gehaltenes_deck_ohne_urheberfeld_bleibt_unbekannt() {
        let (mut j, mut status, tracks) = zwei_laufen();
        status["decks"][0]["syncMaster"] = json!(true);
        status["decks"][1]["syncDauer"] = json!(true);
        let mut jetzt = 0;
        // Ohne Schalterzeilen: Die Basis trägt den Sync schon.
        let mut j2 = Journal::neu(1, 1);
        j2.hello(7, 0);
        j2.status(&status, &tracks, 0);
        std::mem::swap(&mut j, &mut j2);
        for schritt in 1..=5 {
            status["decks"][0]["pitchProzent"] = json!(0.46 * f64::from(schritt));
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        // Der Wächter zieht Deck b nach: erst ein Zug über das Ziel (2,6), nach
        // einer Sekunde der neue Grundwert (2,3).
        status["decks"][1]["pitchProzent"] = json!(2.6);
        for _ in 0..10 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        status["decks"][1]["pitchProzent"] = json!(2.3);
        // Noch in der Ruhezeit der Sync-Fahrt (acht Schläge bei 128 BPM und eine
        // Sekunde: 4,75 s) steht sie unter laufend, nicht im Ring.
        for _ in 0..30 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        let z = zeilen(&mut j, jetzt);
        assert_eq!(taten(&z), [paar("pitchProzent", "mensch")], "{z:?}");
        assert_eq!(z[0]["gegenstand"], "a");
        for _ in 0..30 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        let z = zeilen(&mut j, jetzt);
        assert_eq!(
            taten(&z),
            [
                paar("pitchProzent", "mensch"),
                paar("pitchProzent", "unbekannt")
            ],
            "{z:?}"
        );
        assert_eq!(z[1]["gegenstand"], "b");
        assert_eq!(z[1]["von"], 0.0);
        assert_eq!(z[1]["nach"], 2.3);
        assert_eq!(z[1]["ueber"], 2.6);
        assert!(z[1].get("durch").is_none(), "{}", z[1]);
        // Die Ruhezeit folgt dem klingenden Tempo, mit Grenzen an beiden Enden.
        assert_eq!(sync_ruhe_ms(Some(128.0)), 4_750);
        assert_eq!(sync_ruhe_ms(Some(60.0)), 9_000);
        assert_eq!(sync_ruhe_ms(Some(2_000.0)), 1_240);
        assert_eq!(sync_ruhe_ms(Some(1.0)), SYNC_RUHE_MAX_MS);
        assert_eq!(sync_ruhe_ms(None), SYNC_RUHE_OHNE_TEMPO_MS);
        assert_eq!(sync_ruhe_ms(Some(f64::NAN)), SYNC_RUHE_OHNE_TEMPO_MS);
    }

    #[test]
    fn mcp_verlauf_ein_eigenes_sync_phase_ist_deines_und_kein_tempo_des_menschen() {
        let (mut j, mut status, tracks) = zwei_laufen();
        let mut jetzt = 0;
        // Diese Sitzung sendet syncPhase auf Deck b: Die Engine verzieht das Tempo
        // und stellt es nach zwei Sekunden zurück - lange nach den 1,5 s, in denen
        // ein eigener Befehl sonst etwas erklärt.
        j.eigener_befehl("syncPhase", &json!({ "deck": "b" }), jetzt);
        status["decks"][1]["pitchProzent"] = json!(3.2);
        for _ in 0..20 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        let mitten = j.auszug(None, None, 40, jetzt);
        assert_eq!(mitten["eintraege"], json!([]), "{mitten}");
        assert_eq!(mitten["laufend"][0]["wer"], "du", "{mitten}");
        status["decks"][1]["pitchProzent"] = json!(0.0);
        for _ in 0..80 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        assert_eq!(zeilen(&mut j, jetzt), Vec::<Value>::new());

        // Drückt der MENSCH den Phasen-Sync, sieht der Adapter keinen Befehl.
        status["decks"][1]["pitchProzent"] = json!(3.2);
        for _ in 0..20 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        status["decks"][1]["pitchProzent"] = json!(0.0);
        for _ in 0..10 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        let z = zeilen(&mut j, jetzt);
        assert_eq!(
            taten(&z),
            [
                paar("pitchProzent", "mensch"),
                paar("pitchProzent", "unbekannt")
            ],
            "{z:?}"
        );
        status["decks"][1]["pitchProzent"] = json!(3.2);
        for _ in 0..20 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        status["decks"][1]["pitchProzent"] = json!(1.0);
        for _ in 0..10 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        let z = zeilen(&mut j, jetzt);
        assert_eq!(z.len(), 4, "{z:?}");
        assert_eq!(z[3]["wer"], "mensch", "{}", z[3]);
        for wert in [2.0, 3.0, 2.0, 1.0] {
            status["decks"][1]["pitchProzent"] = json!(wert);
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        for _ in 0..10 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        let z = zeilen(&mut j, jetzt);
        assert_eq!(z.len(), 5, "{z:?}");
        assert_eq!(z[4]["wer"], "mensch", "{}", z[4]);
        assert_eq!(z[4]["ueber"], 3.0);
        // Kontrolle 3: Ein eigenes setPitch ist deines, und es ist keine Sync-Fahrt.
        j.eigener_befehl("setPitch", &json!({ "deck": "a", "prozent": 4.0 }), jetzt);
        status["decks"][0]["pitchProzent"] = json!(4.0);
        for _ in 0..10 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        let z = zeilen(&mut j, jetzt);
        assert_eq!(z[5]["wer"], "du", "{}", z[5]);
        assert!(z[5].get("durch").is_none(), "{}", z[5]);
    }

    #[test]
    fn mcp_verlauf_aufgegebenes_warten_ist_die_engine_und_keine_pause_von_hand() {
        let (mut j, mut status, tracks) = zwei_laufen();
        let mut jetzt = 0;
        // Deck a wartet drei Sekunden auf Material (der Kopf steht, laeuft bleibt
        // wahr), dann gibt die Engine auf: Der Zähler steigt, das Deck hält an.
        status["decks"][0]["wartetAufQuelle"] = json!(true);
        for _ in 0..30 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        assert_eq!(
            zeilen(&mut j, jetzt),
            Vec::<Value>::new(),
            "Warten ist kein Sprung"
        );
        status["decks"][0]["wartetAufQuelle"] = json!(false);
        status["decks"][0]["streamAbbrueche"] = json!(1);
        status["decks"][0]["laeuft"] = json!(false);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        let z = zeilen(&mut j, jetzt);
        assert_eq!(
            taten(&z),
            [paar("streamAbbrueche", "engine"), paar("pause", "engine")],
            "{z:?}"
        );
        assert_eq!(z[1]["durch"], "wartenAufgegeben");
        // Der Zähler darf einen Takt vor dem Anhalten kommen (zwei Zahlen des Callbacks).
        status["decks"][1]["streamAbbrueche"] = json!(1);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        status["decks"][1]["laeuft"] = json!(false);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        let z = zeilen(&mut j, jetzt);
        assert_eq!(z.len(), 4, "{z:?}");
        assert_eq!(z[3]["gegenstand"], "b");
        assert_eq!(taten(&z)[3], paar("pause", "engine"));
        // Kontrolle 1: Eine Pause ohne den Zähler hat jemand gedrückt.
        let (mut j, mut status, tracks) = zwei_laufen();
        let mut jetzt = 0;
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        status["decks"][0]["laeuft"] = json!(false);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        let z = zeilen(&mut j, jetzt);
        assert_eq!(taten(&z), [paar("pause", "mensch")], "{z:?}");
        assert!(z[0].get("durch").is_none());
        // Kontrolle 2: Ein Abbruch von vor einer Sekunde erklärt keine Pause mehr.
        status["decks"][1]["streamAbbrueche"] = json!(1);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        for _ in 0..10 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        status["decks"][1]["laeuft"] = json!(false);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        assert_eq!(
            taten(&zeilen(&mut j, jetzt))[2],
            paar("pause", "mensch"),
            "der Zähler ist zu lange her"
        );
        // Kontrolle 3: Ein eigenes pause im selben Augenblick bleibt deines.
        let (mut j, mut status, tracks) = zwei_laufen();
        let mut jetzt = 0;
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        j.eigener_befehl("pause", &json!({ "deck": "a" }), jetzt);
        status["decks"][0]["streamAbbrueche"] = json!(1);
        status["decks"][0]["laeuft"] = json!(false);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        assert_eq!(taten(&zeilen(&mut j, jetzt))[1], paar("pause", "du"));
    }

    /// Deck a spielt bei `pos` mit oder ohne Schleife 12 bis 14 s; danach der
    /// Bericht `neu_pos` mit `neu_schleife`. Gibt die Zeilen zurück.
    fn schleifenfall(
        pos: f64,
        schleife: bool,
        neu_pos: f64,
        neu_schleife: bool,
        eigener: Option<&str>,
    ) -> Vec<Value> {
        let (mut j, mut status, tracks) = zwei_laufen();
        let mut jetzt = 0;
        let setze = |status: &mut Value, an: bool| {
            status["decks"][0]["loopAn"] = json!(an);
            status["decks"][0]["loopVonS"] = json!(if an { 12.0 } else { 0.0 });
            status["decks"][0]["loopBisS"] = json!(if an { 14.0 } else { 0.0 });
        };
        status["decks"][0]["positionS"] = json!(pos);
        setze(&mut status, schleife);
        // Eine frische Basis mit diesem Stand.
        let mut j2 = Journal::neu(1, 1);
        j2.hello(7, 0);
        j2.status(&status, &tracks, 0);
        std::mem::swap(&mut j, &mut j2);
        if let Some(typ) = eigener {
            j.eigener_befehl(typ, &json!({ "deck": "a" }), 50);
        }
        // Der nächste Bericht, 100 ms später: Die Position setzt der Fall selbst.
        jetzt += 100;
        status["audio"]["herzschlag"] = json!(10);
        status["decks"][0]["positionS"] = json!(neu_pos);
        status["decks"][1]["positionS"] = json!(10.1);
        setze(&mut status, neu_schleife);
        j.status(&status, &tracks, jetzt);
        zeilen(&mut j, jetzt)
    }

    #[test]
    fn mcp_verlauf_der_ruecksprung_einer_schleife_ist_kein_sprung_auch_wenn_sie_dabei_geloest_wird()
    {
        // Die Schleife 12 bis 14 s springt bei 14,0 zurück, 30 ms
        // später kommt clearLoop. Alter Bericht 13,95 s mit Schleife, neuer 12,05 s ohne.
        let z = schleifenfall(13.95, true, 12.05, false, None);
        assert_eq!(taten(&z), [paar("loop", "mensch")], "{z:?}");
        assert_eq!(z[0]["von"], json!([12.0, 14.0]));
        assert_eq!(z[0]["nach"], "aus");
        // Hat diese Sitzung die Schleife gelöst, ist es ihre - und weiter kein Sprung.
        let z = schleifenfall(13.95, true, 12.05, false, Some("clearLoop"));
        assert_eq!(taten(&z), [paar("loop", "du")], "{z:?}");
        // Gelöst kurz vor der Kante: Der Kopf läuft einfach hinaus.
        let z = schleifenfall(13.95, true, 14.05, false, None);
        assert_eq!(taten(&z), [paar("loop", "mensch")], "{z:?}");
        // Loop-OUT von Hand am Ende: Die Schleife entsteht, und der Kopf ist
        // schon zurückgesprungen (`setze_loop` holt ihn).
        let z = schleifenfall(13.98, false, 12.03, true, None);
        assert_eq!(taten(&z), [paar("loop", "mensch")], "{z:?}");
        // Die Schleife wird gesetzt, während der Kopf weit dahinter steht: Die
        // Engine holt ihn an ihren Anfang. Das gehört zur Zeile loop.
        let z = schleifenfall(50.0, false, 12.05, true, None);
        assert_eq!(taten(&z), [paar("loop", "mensch")], "{z:?}");
        // Und der gewöhnliche Umlauf einer laufenden Schleife ist gar nichts.
        let z = schleifenfall(13.95, true, 12.05, true, None);
        assert_eq!(z, Vec::<Value>::new());

        // Kontrolle 1: Ein echter Sprung aus der Schleife heraus bleibt ein Sprung …
        let z = schleifenfall(13.0, true, 60.0, true, None);
        assert_eq!(taten(&z), [paar("seek", "mensch")], "{z:?}");
        assert_eq!(z[0]["von"], 13.0);
        assert_eq!(z[0]["nach"], 60.0);
        // … auch wenn die Schleife im selben Takt gelöst wird …
        let z = schleifenfall(13.0, true, 60.0, false, None);
        assert_eq!(
            taten(&z),
            [paar("seek", "mensch"), paar("loop", "mensch")],
            "{z:?}"
        );
        // … und wenn diese Sitzung gesprungen ist, ist es ihrer.
        let z = schleifenfall(13.0, true, 60.0, true, Some("seek"));
        assert_eq!(taten(&z), [paar("seek", "du")], "{z:?}");
        // Kontrolle 2: Ein Sprung von aussen IN die laufende Schleife ist einer.
        // (Bis hierher verschluckte ihn die Modulo-Rechnung: 8 s sind vier Längen.)
        let z = schleifenfall(5.0, true, 13.0, true, None);
        assert_eq!(taten(&z), [paar("seek", "mensch")], "{z:?}");
        // Kontrolle 3: Wird die Schleife gesetzt und der Kopf landet nicht an
        // ihrem Anfang, ist jemand zusätzlich gesprungen.
        let z = schleifenfall(50.0, false, 13.5, true, None);
        assert_eq!(
            taten(&z),
            [paar("seek", "mensch"), paar("loop", "mensch")],
            "{z:?}"
        );
        // Kontrolle 4: Ohne jede Schleife ist derselbe Weg zurück ein Sprung.
        let z = schleifenfall(13.95, false, 12.05, false, None);
        assert_eq!(taten(&z), [paar("seek", "mensch")], "{z:?}");
    }

    #[test]
    fn mcp_verlauf_ein_eigenes_laden_erklaert_keine_transporthandlung() {
        // Diese Sitzung ruft deck_laden auf Deck a - die Datei lädt nicht.
        let (mut j, mut status, tracks, _) = journal();
        let mut jetzt = 0;
        // Der Track, der schon auf dem Deck liegt, hat seine Ladegeneration.
        status["decks"][0]["ladeGeneration"] = json!(1);
        j.eigener_befehl(
            "loadTrack",
            &json!({ "deck": "a", "path": "kaputt.flac" }),
            jetzt,
        );
        for _ in 0..200 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        status["decks"][0]["laeuft"] = json!(true);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        status["decks"][0]["positionS"] = json!(90.0);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        status["decks"][0]["laeuft"] = json!(false);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        let z = zeilen(&mut j, jetzt);
        assert_eq!(
            taten(&z),
            [
                paar("play", "mensch"),
                paar("seek", "mensch"),
                paar("pause", "mensch")
            ],
            "{z:?}"
        );
        // Kontrolle: Das Laden selbst erklärt derselbe Befehl nach zwanzig
        // Sekunden weiterhin (ein grosser Track braucht so lange).
        let mut tracks = tracks;
        tracks[0] = Some(json!({ "name": "doch.flac" }));
        status["decks"][0]["ladeGeneration"] = json!(9);
        status["decks"][0]["positionS"] = json!(0.0);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        let z = zeilen(&mut j, jetzt);
        assert_eq!(taten(&z)[3], paar("geladen", "du"), "{z:?}");
    }

    #[test]
    fn mcp_verlauf_die_folgen_eines_ladens_sind_kein_eigenes_geschehen() {
        // Deck a spielt bei 100 s mit Tempo +3 %, Schleife und zwei Hotcues.
        let fall = |nach_ms: u64| {
            let (mut j, mut status, mut tracks) = zwei_laufen();
            let mut jetzt = 0;
            {
                let d = &mut status["decks"][0];
                d["positionS"] = json!(100.0);
                d["pitchProzent"] = json!(3.0);
                d["loopAn"] = json!(true);
                d["loopVonS"] = json!(98.0);
                d["loopBisS"] = json!(102.0);
                d["hotcues"] = json!([10.0, null, 30.0, null, null, null, null, null]);
                d["syncDauer"] = json!(true);
            }
            let mut j2 = Journal::neu(1, 1);
            j2.hello(7, 0);
            j2.status(&status, &tracks, 0);
            std::mem::swap(&mut j, &mut j2);
            tracks[0] = Some(json!({ "name": "neu.wav" }));
            status["decks"][0]["ladeGeneration"] = json!(2);
            takt(&mut j, &mut status, &tracks, &mut jetzt);
            {
                let d = &mut status["decks"][0];
                d["laeuft"] = json!(false);
                d["positionS"] = json!(0.0);
                d["pitchProzent"] = json!(0.0);
                d["loopAn"] = json!(false);
                d["hotcues"] = json!([null, null, null, null, null, null, null, null]);
                d["syncDauer"] = json!(false);
            }
            schub(&mut j, &mut status, &tracks, &mut jetzt, nach_ms);
            status["decks"][0]["laeuft"] = json!(true);
            takt(&mut j, &mut status, &tracks, &mut jetzt);
            for _ in 0..10 {
                takt(&mut j, &mut status, &tracks, &mut jetzt);
            }
            let auszug = j.auszug(None, None, 40, jetzt);
            let zeilen = auszug["eintraege"].as_array().expect("Liste").clone();
            (taten(&zeilen), auszug.get("laufend").is_some())
        };
        let (gleich, faehrt) = fall(100);
        assert_eq!(
            gleich,
            [paar("geladen", "mensch"), paar("play", "mensch")],
            "die Folgen des Ladens stehen nicht einzeln da"
        );
        assert!(!faehrt, "auch das Tempo des alten Tracks ist keine Fahrt");
        // Kontrolle: Dieselben Änderungen eine Sekunde nach dem Laden sind Taten.
        let (spaet, _) = fall(1_000);
        assert_eq!(spaet.first(), Some(&paar("geladen", "mensch")));
        for was in [
            "stop",
            "loop",
            "hotcue 1",
            "hotcue 3",
            "syncDauer",
            "pitchProzent",
            "play",
        ] {
            assert!(
                spaet.contains(&paar(was, "mensch")),
                "{was} fehlt: {spaet:?}"
            );
        }
    }

    #[test]
    fn mcp_verlauf_in_dem_takt_in_dem_das_halten_ausgeht_ist_das_tempo_nicht_zu_entscheiden() {
        // Deck b steht im Dauer-Sync bei -4,76 %, beide laufen. Das Halten geht aus, und
        // im selben Statustakt ändert sich das Tempo.
        let basis = |pitch: f64| gehalten_mit(|s| s["decks"][1]["pitchProzent"] = json!(pitch));

        let (mut j, mut status, tracks) = basis(-4.76);
        let mut jetzt = 0;
        status["decks"][1]["syncDauer"] = json!(false);
        status["decks"][1]["pitchProzent"] = json!(-7.0);
        for _ in 0..10 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        let mitten = j.auszug(None, None, 40, jetzt);
        assert_eq!(mitten["laufend"][0]["wer"], "unbekannt", "{mitten}");
        assert!(mitten["laufend"][0].get("durch").is_none(), "{mitten}");
        status["decks"][1]["pitchProzent"] = json!(-4.76);
        for _ in 0..60 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        let z = zeilen(&mut j, jetzt);
        assert_eq!(taten(&z), [paar("syncDauer", "mensch")], "{z:?}");

        // (b) Das Tempo bleibt stehen: eine Zeile, und sie behauptet niemanden.
        let (mut j, mut status, tracks) = basis(-4.76);
        let mut jetzt = 0;
        status["decks"][1]["syncDauer"] = json!(false);
        status["decks"][1]["pitchProzent"] = json!(0.0);
        for _ in 0..60 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        let z = zeilen(&mut j, jetzt);
        assert_eq!(
            taten(&z),
            [
                paar("syncDauer", "mensch"),
                paar("pitchProzent", "unbekannt")
            ],
            "{z:?}"
        );
        assert!(z[1].get("durch").is_none(), "{}", z[1]);

        // Kontrolle 1: Einen Takt nach dem Ausschalten kann der Wächter nichts
        // mehr begonnen haben - das Tempo hat jemand gestellt.
        let (mut j, mut status, tracks) = basis(-4.76);
        let mut jetzt = 0;
        status["decks"][1]["syncDauer"] = json!(false);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        status["decks"][1]["pitchProzent"] = json!(0.0);
        for _ in 0..10 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        let z = zeilen(&mut j, jetzt);
        assert_eq!(
            taten(&z),
            [paar("syncDauer", "mensch"), paar("pitchProzent", "mensch")],
            "{z:?}"
        );
        assert!(z[1].get("durch").is_none(), "{}", z[1]);

        // Kontrolle 2: Schaltet er es im Lauf ein, reiht setSyncDauer das Tempo
        // mit ein. Ohne Stellfeld beweist der Bericht dessen Urheber aber nicht.
        let (mut j, mut status, tracks) =
            gehalten_mit(|s| s["decks"][1]["syncDauer"] = json!(false));
        let mut jetzt = 0;
        status["decks"][1]["syncDauer"] = json!(true);
        status["decks"][1]["pitchProzent"] = json!(-4.76);
        for _ in 0..60 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        let z = zeilen(&mut j, jetzt);
        assert_eq!(
            taten(&z),
            [
                paar("syncDauer", "mensch"),
                paar("pitchProzent", "unbekannt")
            ],
            "{z:?}"
        );
        assert!(z[1].get("durch").is_none(), "{}", z[1]);
    }

    /// Zwei spielende Decks, a ist Master, b trägt „Halten“ - schon in der
    /// Basis, ohne Schalterzeilen.
    fn gehalten() -> (Journal, Value, Vec<Option<Value>>) {
        gehalten_mit(|_| {})
    }

    /// Wie [`gehalten`], mit einem Eingriff in die Basis.
    fn gehalten_mit(vorher: impl Fn(&mut Value)) -> (Journal, Value, Vec<Option<Value>>) {
        let (_, mut status, tracks) = zwei_laufen();
        status["decks"][0]["syncMaster"] = json!(true);
        status["decks"][1]["syncDauer"] = json!(true);
        vorher(&mut status);
        let mut j = Journal::neu(1, 1);
        j.hello(7, 0);
        j.mischung(&mischung_neutral(), 0);
        j.status(&status, &tracks, 0);
        (j, status, tracks)
    }

    #[test]
    fn mcp_verlauf_neben_einem_tempogeber_ohne_raster_regelt_niemand_und_der_griff_heisst_mensch() {
        // Der Sync-Wächter beginnt nur mit der Beatlage beider Decks (`server/sync.rs`,
        // `tick`: `lagen`; ohne sie antwortet `wachschritt` mit Ruhe). `setSyncMaster`
        // nimmt die Engine auch für ein Deck ohne Raster an, und „Halten“ bleibt stehen,
        // wenn der Master wechselt.
        fn griff(vorher: fn(&mut Value)) -> (Vec<Value>, Value) {
            let (mut j, mut status, tracks) = gehalten_mit(|s| {
                s["decks"][1]["pitchProzent"] = json!(3.0);
                vorher(s);
            });
            let mut jetzt = 0;
            for _ in 0..10 {
                takt(&mut j, &mut status, &tracks, &mut jetzt);
            }
            assert!(zeilen(&mut j, jetzt).is_empty(), "nur Lauf: nichts");
            status["decks"][1]["pitchProzent"] = json!(5.0);
            takt(&mut j, &mut status, &tracks, &mut jetzt);
            let mitten = j.auszug(None, None, 40, jetzt);
            // Acht Takte Ruhe: Eine Fahrt von Hand ist eingetragen, eine
            // Sync-Fahrt (4,75 s bei 128 BPM) noch lange nicht.
            for _ in 0..8 {
                takt(&mut j, &mut status, &tracks, &mut jetzt);
            }
            (zeilen(&mut j, jetzt), mitten)
        }
        type Lage = (&'static str, fn(&mut Value));
        let lagen: [Lage; 2] = [
            ("der Tempogeber hat kein Raster", |s: &mut Value| {
                s["decks"][0]["effektiveBpm"] = Value::Null;
            }),
            ("das gehaltene Deck hat kein Raster", |s: &mut Value| {
                s["decks"][1]["effektiveBpm"] = Value::Null;
            }),
        ];
        for (fall, vorher) in lagen {
            let (z, mitten) = griff(vorher);
            assert_eq!(z.len(), 1, "{fall}: eine Zeile für den Handgriff: {z:?}");
            let e = &z[0];
            assert_eq!(e["gegenstand"], "b", "{fall}");
            assert_eq!(e["was"], "pitchProzent", "{fall}");
            assert_eq!(e["von"], 3.0, "{fall}");
            assert_eq!(e["nach"], 5.0, "{fall}");
            assert_eq!(e["wer"], "mensch", "{fall}: {e}");
            assert!(e.get("durch").is_none(), "{fall}: {e}");
            assert_eq!(mitten["laufend"][0]["wer"], "mensch", "{fall}: {mitten}");
            assert!(mitten["laufend"][0].get("durch").is_none(), "{fall}");
        }
        // Kontrolle: Derselbe Griff, beide mit Raster - dann regelt der Wächter,
        // und der Griff ist von seinem Zug nicht zu unterscheiden: unbekannt,
        // ohne behauptete Ursache, nach acht Takten noch unter laufend.
        let (z, mitten) = griff(|_: &mut Value| {});
        assert!(z.is_empty(), "{z:?}");
        assert_eq!(mitten["laufend"][0]["wer"], "unbekannt", "{mitten}");
        assert!(mitten["laufend"][0].get("durch").is_none(), "{mitten}");
    }

    #[test]
    fn mcp_verlauf_tempo_am_gehaltenen_deck_ohne_urheberfeld_nennt_keine_engine() {
        // Der Sync-Wächter regelt nur, wenn es einen Master gibt, er nicht dieses Deck ist
        // und beide laufen (`server/sync.rs`, `tick`). `setPitch` nimmt die Engine auch
        // auf einem gehaltenen Deck an, und im Stand stellt es niemand zurück.
        fn handgriff(vorher: impl Fn(&mut Value)) -> (Vec<Value>, usize, Value) {
            let (mut j, mut status, tracks) = gehalten();
            let mut jetzt = 0;
            vorher(&mut status);
            for _ in 0..60 {
                takt(&mut j, &mut status, &tracks, &mut jetzt);
            }
            let davor = zeilen(&mut j, jetzt).len();
            for wert in [1.0, 2.0, 3.0] {
                status["decks"][1]["pitchProzent"] = json!(wert);
                takt(&mut j, &mut status, &tracks, &mut jetzt);
            }
            let mitten = j.auszug(None, None, 40, jetzt);
            // Acht Takte Ruhe: Eine Fahrt von Hand ist eingetragen, eine
            // Sync-Fahrt (4,75 s bei 128 BPM) noch lange nicht.
            for _ in 0..8 {
                takt(&mut j, &mut status, &tracks, &mut jetzt);
            }
            (zeilen(&mut j, jetzt), davor, mitten)
        }
        type Stand = (&'static str, fn(&mut Value));
        let staende: [Stand; 3] = [
            ("der Master ist pausiert", |s: &mut Value| {
                s["decks"][0]["laeuft"] = json!(false);
            }),
            ("der Master ist entladen", |s: &mut Value| {
                s["decks"][0]["hatTrack"] = json!(false);
                s["decks"][0]["laeuft"] = json!(false);
                s["decks"][0]["syncMaster"] = json!(false);
            }),
            ("das gehaltene Deck steht selbst", |s: &mut Value| {
                s["decks"][1]["laeuft"] = json!(false);
            }),
        ];
        for (fall, vorher) in staende {
            let (z, davor, mitten) = handgriff(vorher);
            assert_eq!(davor, 1, "{fall}: {z:?}");
            assert_eq!(z.len(), 2, "{fall}: eine Zeile für den Handgriff: {z:?}");
            let e = &z[1];
            assert_eq!(e["gegenstand"], "b", "{fall}");
            assert_eq!(e["was"], "pitchProzent", "{fall}");
            assert_eq!(e["von"], 0.0, "{fall}");
            assert_eq!(e["nach"], 3.0, "{fall}");
            assert_eq!(e["wer"], "mensch", "{fall}: {e}");
            assert!(e.get("durch").is_none(), "{fall}: {e}");
            assert_eq!(mitten["laufend"][0]["wer"], "mensch", "{fall}: {mitten}");
            assert!(mitten["laufend"][0].get("durch").is_none(), "{fall}");
        }
        // Kontrolle 1: Derselbe Handgriff, während beide laufen - dann regelt
        // der Wächter, und am Bericht ist der Griff von seinem Zug nicht zu
        // unterscheiden: unbekannt, ohne Ursache, nach acht Takten noch unter laufend.
        let (z, davor, mitten) = handgriff(|_: &mut Value| {});
        assert_eq!((davor, z.len()), (0, 0), "{z:?}");
        assert_eq!(mitten["laufend"][0]["wer"], "unbekannt", "{mitten}");
        assert!(mitten["laufend"][0].get("durch").is_none(), "{mitten}");

        // In dem Takt, in dem der Master anhält, ändert sich das Tempo von b:
        // der letzte Zug des Wächters oder ein Handgriff - nicht zu entscheiden,
        // und dann steht auch kein `durch` daneben.
        let (mut j, mut status, tracks) = gehalten();
        let mut jetzt = 0;
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        status["decks"][0]["laeuft"] = json!(false);
        status["decks"][1]["pitchProzent"] = json!(1.8);
        for _ in 0..60 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        let z = zeilen(&mut j, jetzt);
        assert_eq!(
            taten(&z),
            [paar("pause", "mensch"), paar("pitchProzent", "unbekannt")],
            "{z:?}"
        );
        assert!(z[1].get("durch").is_none(), "{}", z[1]);

        // Eine Korrektur, die beim Anhalten des Masters noch läuft, bringt der
        // Wächter zu Ende (`wachschritt`: Eine laufende Korrektur hat Vorrang) -
        // ein Schritt zurück auf den Wert vor seinem Zug. Der gehört zu seiner
        // Fahrt; steht das Tempo danach wieder, steht nichts im Journal.
        let offene_korrektur = |zurueck_auf: f64| {
            let (mut j, mut status, tracks) = gehalten();
            let mut jetzt = 0;
            status["decks"][1]["pitchProzent"] = json!(1.8);
            for _ in 0..5 {
                takt(&mut j, &mut status, &tracks, &mut jetzt);
            }
            status["decks"][0]["laeuft"] = json!(false);
            for _ in 0..3 {
                takt(&mut j, &mut status, &tracks, &mut jetzt);
            }
            status["decks"][1]["pitchProzent"] = json!(zurueck_auf);
            for _ in 0..60 {
                takt(&mut j, &mut status, &tracks, &mut jetzt);
            }
            zeilen(&mut j, jetzt)
        };
        let z = offene_korrektur(0.0);
        assert_eq!(taten(&z), [paar("pause", "mensch")], "{z:?}");
        // Kontrolle 2: Springt das Tempo im Stand woandershin, hat jemand
        // gestellt - oder der Wächter stellt auf einen Grundwert, den der
        // Bericht nicht nennt: unbekannt, nicht engine. Und weil danach vom
        // Wächter nichts mehr kommt, steht die Zeile nach der Ruhezeit einer
        // Handfahrt da, nicht erst nach der Länge einer Korrektur.
        {
            let (mut j, mut status, tracks) = gehalten();
            let mut jetzt = 0;
            status["decks"][1]["pitchProzent"] = json!(1.8);
            for _ in 0..5 {
                takt(&mut j, &mut status, &tracks, &mut jetzt);
            }
            status["decks"][0]["laeuft"] = json!(false);
            for _ in 0..3 {
                takt(&mut j, &mut status, &tracks, &mut jetzt);
            }
            status["decks"][1]["pitchProzent"] = json!(5.0);
            for _ in 0..9 {
                takt(&mut j, &mut status, &tracks, &mut jetzt);
            }
            let z = zeilen(&mut j, jetzt);
            assert_eq!(
                taten(&z),
                [paar("pause", "mensch"), paar("pitchProzent", "unbekannt")],
                "nach neun Takten eingetragen: {z:?}"
            );
        }
        let z = offene_korrektur(5.0);
        assert_eq!(
            taten(&z),
            [paar("pause", "mensch"), paar("pitchProzent", "unbekannt")],
            "{z:?}"
        );
        assert_eq!(z[1]["von"], 0.0);
        assert_eq!(z[1]["nach"], 5.0);
        assert!(z[1].get("durch").is_none(), "{}", z[1]);
    }

    #[test]
    fn mcp_verlauf_halten_im_stand_einschalten_stellt_das_tempo_und_das_ist_nicht_der_mensch() {
        // Der Schalter steht sofort im Bericht, das Tempo einen Takt später.
        let (_, mut status, tracks) = zwei_laufen();
        status["decks"][0]["syncMaster"] = json!(true);
        status["decks"][0]["laeuft"] = json!(false);
        let mut j = Journal::neu(1, 1);
        j.hello(7, 0);
        j.status(&status, &tracks, 0);
        let mut jetzt = 0;
        status["decks"][1]["syncDauer"] = json!(true);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        status["decks"][1]["pitchProzent"] = json!(-4.76);
        for _ in 0..60 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        let z = zeilen(&mut j, jetzt);
        assert_eq!(
            taten(&z),
            [
                paar("syncDauer", "mensch"),
                paar("pitchProzent", "unbekannt")
            ],
            "{z:?}"
        );
        assert!(z[1].get("durch").is_none(), "{}", z[1]);
        // Kontrolle: Zwei Sekunden später dreht er selbst am Tempo.
        for _ in 0..20 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        status["decks"][1]["pitchProzent"] = json!(1.0);
        for _ in 0..8 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        let z = zeilen(&mut j, jetzt);
        assert_eq!(z.len(), 3, "{z:?}");
        assert_eq!(z[2]["wer"], "mensch", "{}", z[2]);
        assert_eq!(z[2]["von"], -4.76);
        assert_eq!(z[2]["nach"], 1.0);
        assert!(z[2].get("durch").is_none(), "{}", z[2]);
    }

    #[test]
    fn mcp_verlauf_halten_im_stand_steht_sofort_da_und_ein_griff_danach_ist_eine_eigene_zeile() {
        // Ohne Stellfeld bleibt die erste Tempoänderung unbekannt; der spätere Griff bei
        // ruhendem Wächter bleibt eine eigene Zeile.
        let basis = |master_laeuft: bool| {
            let (_, mut status, tracks) = zwei_laufen();
            status["decks"][0]["syncMaster"] = json!(true);
            status["decks"][0]["laeuft"] = json!(master_laeuft);
            let mut j = Journal::neu(1, 1);
            j.hello(7, 0);
            j.status(&status, &tracks, 0);
            (j, status, tracks)
        };
        let (mut j, mut status, tracks) = basis(false);
        let mut jetzt = 0;
        status["decks"][1]["syncDauer"] = json!(true);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        status["decks"][1]["pitchProzent"] = json!(-4.76);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        // Sofort: zwei Zeilen, nichts mehr unter laufend.
        let gleich = j.auszug(None, None, 40, jetzt);
        let z = gleich["eintraege"].as_array().expect("Liste").clone();
        assert_eq!(
            taten(&z),
            [
                paar("syncDauer", "mensch"),
                paar("pitchProzent", "unbekannt")
            ],
            "{gleich}"
        );
        assert!(z[1].get("durch").is_none(), "{}", z[1]);
        assert_eq!(z[1]["von"], 0.0);
        assert_eq!(z[1]["nach"], -4.76);
        assert!(gleich.get("laufend").is_none(), "{gleich}");
        for _ in 0..3 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        status["decks"][1]["pitchProzent"] = json!(1.0);
        for _ in 0..8 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        let z = zeilen(&mut j, jetzt);
        assert_eq!(z.len(), 3, "{z:?}");
        assert_eq!(z[2]["wer"], "mensch", "{}", z[2]);
        assert_eq!(z[2]["von"], -4.76);
        assert_eq!(z[2]["nach"], 1.0);
        assert!(z[2].get("durch").is_none(), "{}", z[2]);
        assert!(z[2].get("ueber").is_none(), "{}", z[2]);

        // Kontrolle: Laufen beide, regelt der Wächter weiter - dann bleibt es
        // eine Sync-Fahrt und steht nach zwei Takten noch unter laufend.
        let (mut j, mut status, tracks) = basis(true);
        let mut jetzt = 0;
        status["decks"][1]["syncDauer"] = json!(true);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        status["decks"][1]["pitchProzent"] = json!(-4.76);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        let gleich = j.auszug(None, None, 40, jetzt);
        let z = gleich["eintraege"].as_array().expect("Liste").clone();
        assert_eq!(taten(&z), [paar("syncDauer", "mensch")], "{gleich}");
        assert_eq!(gleich["laufend"][0]["wer"], "unbekannt", "{gleich}");
        assert!(gleich["laufend"][0].get("durch").is_none(), "{gleich}");

        // Stehen Schalter und Tempo im selben Bericht, steht der Schalter vor
        // seiner Folge.
        let (mut j, mut status, tracks) = basis(false);
        let mut jetzt = 0;
        status["decks"][1]["syncDauer"] = json!(true);
        status["decks"][1]["pitchProzent"] = json!(-4.76);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        let z = zeilen(&mut j, jetzt);
        assert_eq!(
            taten(&z),
            [
                paar("syncDauer", "mensch"),
                paar("pitchProzent", "unbekannt")
            ],
            "{z:?}"
        );
    }

    #[test]
    fn mcp_verlauf_ein_block_anderer_groesse_ist_kein_umbau_der_ausgabe() {
        // `periodeMs` ist die Grösse des letzten Blocks, `herzschlag` zählt alle
        // (`server/state.rs`). Ihr Produkt ist nur bei gleichbleibender Blockgrösse eine
        // Uhr - und die sichert die Engine nicht zu: Kommt ein Callback spät dran, gibt
        // ihm WASAPI mehr.
        let lauf = |periode_ms: f64, zaehler_faellt: bool| {
            let (_, mut status, tracks) = zwei_laufen();
            status["ereignisse"] = json!({ "streamEpoche": 4 });
            let mut j = Journal::neu(1, 1);
            j.hello(7, 0);
            j.mischung(&mischung_neutral(), 0);
            j.status(&status, &tracks, 0);
            let mut jetzt = 0;
            let mut gefragt = Vec::new();
            // Eine Minute Lauf.
            for _ in 0..600 {
                gefragt.push(schub(&mut j, &mut status, &tracks, &mut jetzt, 100));
            }
            status["audio"]["periodeMs"] = json!(periode_ms);
            gefragt.push(schub(&mut j, &mut status, &tracks, &mut jetzt, 100));
            // … und der nächste wieder mit der gewohnten.
            status["audio"]["periodeMs"] = json!(10.0);
            if zaehler_faellt {
                status["audio"]["herzschlag"] = json!(9);
            }
            status["decks"][1]["laeuft"] = json!(false);
            gefragt.push(schub(&mut j, &mut status, &tracks, &mut jetzt, 100));
            for _ in 0..10 {
                gefragt.push(schub(&mut j, &mut status, &tracks, &mut jetzt, 100));
            }
            (zeilen(&mut j, jetzt), gefragt)
        };
        // Ein doppelter Block (spät drangekommen), ein Block mit einem Frame
        // weniger (479 von 480 bei 48 kHz), ein halber.
        for periode_ms in [20.0, 479.0 / 48.0, 5.0] {
            let (z, gefragt) = lauf(periode_ms, false);
            assert_eq!(
                taten(&z),
                [paar("pause", "mensch")],
                "Block von {periode_ms} ms: {z:?}"
            );
            assert!(
                gefragt.iter().all(|f| !f),
                "Block von {periode_ms} ms: Der Draht fragt die Geräte nicht neu"
            );
        }
        // Kontrolle: Fällt der Zähler, ist der Stream neu aufgebaut (seine
        // Telemetrie beginnt bei null) - dann steht die Zeile da, der Draht
        // fragt neu, und was sich an den Decks tut, ist die Wiederherstellung.
        let (z, gefragt) = lauf(10.0, true);
        assert_eq!(
            taten(&z),
            [paar("ausgabeNeuAufgebaut", "unbekannt")],
            "{z:?}"
        );
        assert_eq!(gefragt.iter().filter(|f| **f).count(), 1, "{gefragt:?}");
    }

    #[test]
    fn mcp_verlauf_im_selben_bericht_geladen_und_angelaufen_traegt_auch_das_play_ein() {
        // Laden und Play in einem Statustakt (ein Agent, ein Skript, sechzehn Decks in
        // einem Zug): Der Bericht zeigt das Deck zugleich neu geladen und laufend.
        let (mut j, mut status, mut tracks, _) = journal();
        let mut jetzt = 0;
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        status["decks"][1]["hatTrack"] = json!(true);
        status["decks"][1]["laeuft"] = json!(true);
        status["decks"][1]["positionS"] = json!(0.0);
        tracks[1] = Some(json!({ "name": "zweiter.wav" }));
        for _ in 0..5 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        let z = zeilen(&mut j, jetzt);
        assert_eq!(
            taten(&z),
            [paar("geladen", "mensch"), paar("play", "mensch")],
            "{z:?}"
        );
        assert_eq!(z[0]["nach"], "zweiter.wav");
        assert_eq!(z[1]["gegenstand"], "b");
        assert_eq!(z[1]["beiS"], 0.1, "{}", z[1]);

        // Mit eigenen Befehlen sind beide Zeilen die des Agenten.
        let (mut j, mut status, mut tracks, _) = journal();
        let mut jetzt = 0;
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        j.eigener_befehl("loadTrack", &json!({ "deck": "b" }), jetzt);
        j.eigener_befehl("play", &json!({ "deck": "b" }), jetzt);
        status["decks"][1]["hatTrack"] = json!(true);
        status["decks"][1]["laeuft"] = json!(true);
        tracks[1] = Some(json!({ "name": "zweiter.wav" }));
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        let z = zeilen(&mut j, jetzt);
        assert_eq!(
            taten(&z),
            [paar("geladen", "du"), paar("play", "du")],
            "{z:?}"
        );

        let (mut j, mut status, tracks) = zwei_laufen();
        let mut jetzt = 0;
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        status["decks"][0]["ladeGeneration"] = json!(2);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        status["decks"][0]["laeuft"] = json!(false);
        status["decks"][0]["positionS"] = json!(0.0);
        for _ in 0..5 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        let z = zeilen(&mut j, jetzt);
        assert_eq!(taten(&z), [paar("geladen", "mensch")], "{z:?}");
    }

    #[test]
    fn mcp_verlauf_der_titel_einer_zeile_geladen_wird_nachgetragen_wenn_er_spaeter_kommt() {
        // Die Trackangaben (`trackLoaded`) sind ein eigenes Ereignis. Kommt der
        // Statusbericht mit dem neuen Track davor, kannte die Zeile `geladen`
        // den Titel nicht („?“, an der Engine gesehen) - oder nannte bei einem
        // Wechsel noch den alten.
        let (mut j, mut status, mut tracks, _) = journal();
        let mut jetzt = 0;
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        // Deck b wird geladen, der Titel fehlt noch.
        status["decks"][1]["hatTrack"] = json!(true);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        assert_eq!(zeilen(&mut j, jetzt)[0]["nach"], "?");
        tracks[1] = Some(json!({ "name": "zweiter.wav" }));
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        let z = zeilen(&mut j, jetzt);
        assert_eq!(taten(&z), [paar("geladen", "mensch")], "{z:?}");
        assert_eq!(z[0]["nach"], "zweiter.wav", "{}", z[0]);

        // Ein Wechsel auf Deck a: Der Bericht trägt schon die neue
        // Ladegeneration, die Trackangaben nennen noch den alten Titel.
        let (mut j, mut status, mut tracks) = zwei_laufen();
        let mut jetzt = 0;
        status["decks"][0]["laeuft"] = json!(false);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        status["decks"][0]["ladeGeneration"] = json!(2);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        let davor = zeilen(&mut j, jetzt);
        assert_eq!(davor[1]["nach"], "master.wav", "noch der alte: {davor:?}");
        tracks[0] = Some(json!({ "name": "neuer.wav" }));
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        let z = zeilen(&mut j, jetzt);
        assert_eq!(
            taten(&z),
            [paar("pause", "mensch"), paar("geladen", "mensch")],
            "{z:?}"
        );
        assert_eq!(z[1]["von"], "master.wav", "{}", z[1]);
        assert_eq!(z[1]["nach"], "neuer.wav", "{}", z[1]);

        let (mut j, mut status, mut tracks, _) = journal();
        let mut jetzt = 0;
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        status["decks"][1]["hatTrack"] = json!(true);
        for _ in 0..20 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        tracks[1] = Some(json!({ "name": "zweiter.wav" }));
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        assert_eq!(zeilen(&mut j, jetzt)[0]["nach"], "?");
    }

    #[test]
    fn mcp_verlauf_ein_bericht_zwischen_lauf_und_position_erfindet_am_trackende_keinen_sprung() {
        // Lauf, Ende und Position sind drei einzelne Zahlen des Callbacks
        // (`audio/callback.rs` schreibt sie in dieser Folge, `server/state.rs` liest sie
        // in dieser Folge).
        let fall = |landet_bei: f64| {
            let (mut j, mut status, tracks, mut jetzt) = am_trackende();
            j.eigener_befehl("play", &json!({ "deck": "a" }), jetzt);
            // (Von Hand gefüttert: `takt` liesse den Kopf mitlaufen.)
            let schlaege = status["audio"]["herzschlag"].as_u64().unwrap_or(0);
            jetzt += 100;
            status["audio"]["herzschlag"] = json!(schlaege + 10);
            status["decks"][0]["laeuft"] = json!(true);
            status["decks"][0]["amEnde"] = json!(false);
            j.status(&status, &tracks, jetzt);
            // Der nächste zeigt, wo der Kopf wirklich ist.
            jetzt += 100;
            status["audio"]["herzschlag"] = json!(schlaege + 20);
            status["decks"][0]["positionS"] = json!(landet_bei);
            j.status(&status, &tracks, jetzt);
            for _ in 0..10 {
                takt(&mut j, &mut status, &tracks, &mut jetzt);
            }
            zeilen(&mut j, jetzt)
        };
        let z = fall(0.1);
        assert_eq!(taten(&z)[2..], [paar("play", "du")], "{z:?}");
        // Kontrolle: Landet der Kopf woanders als am Anfang, ist jemand
        // gesprungen - der Melder sieht es.
        let z = fall(50.0);
        assert_eq!(
            taten(&z)[2..],
            [paar("play", "du"), paar("seek", "mensch")],
            "{z:?}"
        );
        assert_eq!(z[3]["nach"], 50.0, "{}", z[3]);
    }

    #[test]
    fn mcp_verlauf_ein_umbau_der_ausgabe_ist_eine_zeile_und_kein_geschehen_am_pult() {
        // Die Engine baut die Ausgabe neu: Die Streamepoche wechselt, jedes Deck wird neu
        // geladen, auf seine Stelle gestellt und wieder angespielt
        // (server/geraetewechsel.rs).
        let fall = |mit_epoche: bool| {
            let (mut j, mut status, tracks) = zwei_laufen();
            status["ereignisse"] = json!({ "streamEpoche": 4 });
            let mut j2 = Journal::neu(1, 1);
            j2.hello(7, 0);
            j2.status(&status, &tracks, 0);
            std::mem::swap(&mut j, &mut j2);
            let mut jetzt = 0;
            let mut gefragt = Vec::new();
            // Ein Bericht ohne Ausgabe: keine Epoche, die Decks stehen leer da.
            if mit_epoche {
                status["ereignisse"] = Value::Null;
            }
            for i in 0..2 {
                status["decks"][i]["hatTrack"] = json!(false);
                status["decks"][i]["laeuft"] = json!(false);
            }
            gefragt.push(schub(&mut j, &mut status, &tracks, &mut jetzt, 100));
            // Die neue Ausgabe: Decks neu geladen (neue Generation), noch im Stand.
            if mit_epoche {
                status["ereignisse"] = json!({ "streamEpoche": 5 });
                status["audio"]["herzschlag"] = json!(0);
            }
            for i in 0..2 {
                status["decks"][i]["hatTrack"] = json!(true);
                status["decks"][i]["ladeGeneration"] = json!(2);
            }
            gefragt.push(schub(&mut j, &mut status, &tracks, &mut jetzt, 100));
            // Einen Block später spielen sie wieder.
            for i in 0..2 {
                status["decks"][i]["laeuft"] = json!(true);
            }
            gefragt.push(schub(&mut j, &mut status, &tracks, &mut jetzt, 100));
            for _ in 0..10 {
                gefragt.push(schub(&mut j, &mut status, &tracks, &mut jetzt, 100));
            }
            (zeilen(&mut j, jetzt), gefragt)
        };
        let (z, gefragt) = fall(true);
        assert_eq!(
            taten(&z),
            [paar("ausgabeNeuAufgebaut", "unbekannt")],
            "{z:?}"
        );
        assert_eq!(z[0]["bereich"], "gesundheit");
        assert_eq!(z[0]["gegenstand"], "audio");
        assert_eq!(gefragt[..3], [true, true, false], "{gefragt:?}");
        assert!(gefragt[3..].iter().all(|f| !f), "{gefragt:?}");
        // Kontrolle: Dieselben Änderungen an den Decks ohne Wechsel der Epoche
        // sind Taten - der Melder sieht sie.
        let (z, gefragt) = fall(false);
        let was: Vec<String> = taten(&z).into_iter().map(|(was, _)| was).collect();
        assert_eq!(
            was,
            ["entladen", "entladen", "geladen", "geladen", "play", "play"],
            "{z:?}"
        );
        assert!(gefragt.iter().all(|f| !f), "{gefragt:?}");

        // Der Neuaufbau der Engine selbst (Selbstheilung) hat seine eigene Zeile,
        // als engine; gefragt wird erst, wenn er zu Ende ist.
        let (mut j, mut status, tracks) = zwei_laufen();
        status["ereignisse"] = json!({ "streamEpoche": 4 });
        let mut j2 = Journal::neu(1, 1);
        j2.hello(7, 0);
        j2.status(&status, &tracks, 0);
        std::mem::swap(&mut j, &mut j2);
        let mut jetzt = 0;
        status["audio"]["neuaufbau"] =
            json!({ "laeuft": true, "versuche": 1, "letzterGrund": "Gerät weg" });
        status["decks"][0]["laeuft"] = json!(false);
        assert!(!schub(&mut j, &mut status, &tracks, &mut jetzt, 100));
        assert!(!schub(&mut j, &mut status, &tracks, &mut jetzt, 100));
        status["audio"]["neuaufbau"] = json!({ "laeuft": false, "versuche": 1 });
        status["ereignisse"] = json!({ "streamEpoche": 5 });
        status["decks"][0]["laeuft"] = json!(true);
        assert!(schub(&mut j, &mut status, &tracks, &mut jetzt, 100));
        let z = zeilen(&mut j, jetzt);
        assert_eq!(
            taten(&z),
            [paar("neuaufbau", "engine"), paar("neuaufbau", "engine")],
            "{z:?}"
        );
        assert_eq!(z[0]["grund"], "Gerät weg");
    }

    #[test]
    fn mcp_verlauf_schnitt_am_ende_studio_ohne_quittung_und_aufnahme_mit_dem_deckstart() {
        let (mut j, mut status, tracks, _) = journal();
        let mut jetzt = 0;
        status["schnitt"] =
            json!({ "laeuft": true, "frame": 48_000, "frames": 480_000, "takt": 1.0 });
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        status["schnitt"]["laeuft"] = json!(false);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        // Sie spielt wieder, läuft bis ans Ende und hält dort: Die Engine hält
        // an ihrem Ende nicht selbst an - die Schnittseite der Oberfläche sendet
        // die Pause, oder jemand drückt Stopp. Nicht zu entscheiden.
        status["schnitt"]["laeuft"] = json!(true);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        status["schnitt"]["frame"] = json!(480_000);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        status["schnitt"]["laeuft"] = json!(false);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        let z = zeilen(&mut j, jetzt);
        assert_eq!(
            taten(&z),
            [
                paar("abspielkopf", "mensch"),
                paar("abspielkopf", "mensch"),
                paar("abspielkopf", "mensch"),
                paar("abspielkopf", "unbekannt"),
            ],
            "{z:?}"
        );
        assert!(z[1].get("anlass").is_none(), "mittendrin: {}", z[1]);
        assert_eq!(z[3]["nach"], "steht");
        assert_eq!(z[3]["anlass"], "ende");
        assert!(z[3].get("durch").is_none(), "{}", z[3]);
        // Keine Schnittseite ist offen. Das ist am Bericht derselbe Fall.
        {
            let (mut j, mut status, tracks, _) = journal();
            let mut jetzt = 0;
            status["schnitt"] =
                json!({ "laeuft": true, "frame": 470_000, "frames": 480_000, "takt": 9.8 });
            takt(&mut j, &mut status, &tracks, &mut jetzt);
            for schritt in 1..=20u64 {
                status["schnitt"]["frame"] = json!(470_000 + schritt * 4_800);
                takt(&mut j, &mut status, &tracks, &mut jetzt);
            }
            status["schnitt"]["laeuft"] = json!(false);
            takt(&mut j, &mut status, &tracks, &mut jetzt);
            let z = zeilen(&mut j, jetzt);
            assert_eq!(
                taten(&z),
                [
                    paar("abspielkopf", "mensch"),
                    paar("abspielkopf", "unbekannt")
                ],
                "{z:?}"
            );
            assert_eq!(z[1]["anlass"], "ende");
        }

        // Mit einem eigenen seqStart davor ist es deine.
        status["seqPositionen"] = json!([{ "adresse": 255, "position": { "tick": 0 } }]);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        j.eigener_befehl("seqStop", &json!({}), jetzt);
        status["seqPositionen"] = json!([]);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        let z = zeilen(&mut j, jetzt);
        assert_eq!(
            taten(&z)[4..],
            [paar("studio", "unbekannt"), paar("studio", "du")],
            "{z:?}"
        );

        // Die Aufnahme läuft im Augenblick eines Deckstarts an.
        status["decks"][0]["laeuft"] = json!(true);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        status["audio"]["aufnahmeLaeuft"] = json!(true);
        status["audio"]["aufnahmeQuelle"] = json!("master");
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        let z = zeilen(&mut j, jetzt);
        assert_eq!(
            taten(&z)[6..],
            [paar("play", "mensch"), paar("laeuft", "unbekannt")],
            "{z:?}"
        );
        assert_eq!(z[7]["anlass"], "deckstart");
        assert_eq!(z[7]["quelle"], "master");
        // Kontrolle 1: Zwei Sekunden nach dem Deckstart hat sie jemand gestartet.
        status["audio"]["aufnahmeLaeuft"] = json!(false);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        for _ in 0..20 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        status["audio"]["aufnahmeLaeuft"] = json!(true);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        let z = zeilen(&mut j, jetzt);
        assert_eq!(
            taten(&z)[8..],
            [paar("laeuft", "mensch"), paar("laeuft", "mensch")],
            "{z:?}"
        );
        assert!(z[9].get("anlass").is_none(), "{}", z[9]);
        // Kontrolle 2: Ein eigenes recStart ist deines - auch neben einem Deckstart.
        status["audio"]["aufnahmeLaeuft"] = json!(false);
        status["decks"][0]["laeuft"] = json!(false);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        status["decks"][0]["laeuft"] = json!(true);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        j.eigener_befehl("recStart", &json!({}), jetzt);
        status["audio"]["aufnahmeLaeuft"] = json!(true);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        let z = zeilen(&mut j, jetzt);
        assert_eq!(taten(&z).last(), Some(&paar("laeuft", "du")), "{z:?}");
    }

    #[test]
    fn mcp_verlauf_weiterlaufen_mit_tempo_ist_kein_sprung_und_ein_falscher_weg_ist_einer() {
        // Zwei Sekunden zwischen zwei Berichten: Erst bei so einem Abstand entscheidet das
        // Tempo über den erwarteten Weg - bei 100 ms läge selbst ein Fehler von 50 % unter
        // der Sprungschwelle.
        let weg = |pitch_alt: f64, pitch_neu: f64, weg_s: f64| {
            let (mut j, mut status, tracks) = zwei_laufen();
            status["decks"][0]["pitchProzent"] = json!(pitch_alt);
            let mut j2 = Journal::neu(1, 1);
            j2.hello(7, 0);
            j2.status(&status, &tracks, 0);
            std::mem::swap(&mut j, &mut j2);
            status["audio"]["herzschlag"] = json!(200);
            status["decks"][0]["pitchProzent"] = json!(pitch_neu);
            status["decks"][0]["positionS"] = json!(10.0 + weg_s);
            status["decks"][1]["positionS"] = json!(12.0);
            j.status(&status, &tracks, 2_000);
            j.auszug(None, None, 40, 2_000)["eintraege"]
                .as_array()
                .expect("Liste")
                .iter()
                .any(|e| e["was"] == "seek")
        };
        // Mit +50 % kommt das Deck in zwei Sekunden drei weit, mit -50 % eine.
        assert!(!weg(50.0, 50.0, 3.0), "+50 %: drei Sekunden sind der Weg");
        assert!(!weg(-50.0, -50.0, 1.0), "-50 %: eine Sekunde ist der Weg");
        assert!(!weg(0.0, 0.0, 2.0));
        // Wechselt das Tempo in diesem Abstand, gilt der Weg des alten wie des neuen.
        assert!(!weg(0.0, 50.0, 2.0));
        assert!(!weg(0.0, 50.0, 3.0));
        // Kontrolle: Der Weg, den das Deck ohne sein Tempo gegangen wäre, ist ein Sprung …
        assert!(weg(50.0, 50.0, 2.0), "+50 %, aber nur zwei Sekunden weit");
        assert!(weg(-50.0, -50.0, 2.0), "-50 %, aber zwei Sekunden weit");
        // … und der Weg mit Tempo ist einer, wenn das Deck keines hat.
        assert!(weg(0.0, 0.0, 3.0));
        // Im gewöhnlichen Takt: fünf Sekunden mit +8 % ohne eine Zeile.
        let (mut j, mut status, tracks) = zwei_laufen();
        status["decks"][0]["pitchProzent"] = json!(8.0);
        let mut j2 = Journal::neu(1, 1);
        j2.hello(7, 0);
        j2.status(&status, &tracks, 0);
        std::mem::swap(&mut j, &mut j2);
        let mut jetzt = 0;
        for _ in 0..50 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        assert_eq!(zeilen(&mut j, jetzt), Vec::<Value>::new());
        assert!(
            (status["decks"][0]["positionS"].as_f64().unwrap() - 15.4).abs() < 1e-9,
            "die Testhilfe schiebt mit dem Tempo"
        );
    }

    #[test]
    fn mcp_verlauf_sechzehn_decks_schweigen_im_lauf_und_nennen_das_richtige_deck() {
        let mut bild = bild_mit(16);
        for i in 0..16 {
            lade_deck(&mut bild, i, "ton.wav", true);
            bild.status["decks"][i]["pitchProzent"] = json!(i as f64 - 8.0);
        }
        bild.status["audio"]["herzschlag"] = json!(0);
        bild.status["audio"]["periodeMs"] = json!(10.0);
        let mut mischung = bild.mischung.clone().expect("Spiegel");
        let mut j = Journal::neu(1, 1);
        j.hello(7, 0);
        j.mischung(&mischung, 0);
        j.status(&bild.status, &bild.tracks, 0);
        let mut jetzt = 0;
        for _ in 0..50 {
            takt(&mut j, &mut bild.status, &bild.tracks, &mut jetzt);
            j.mischung(&mischung, jetzt);
        }
        assert_eq!(
            zeilen(&mut j, jetzt),
            Vec::<Value>::new(),
            "sechzehn Decks mit sechzehn Tempi laufen, und nichts geschieht"
        );
        // Deck p (das sechzehnte) pausiert, Deck i bekommt Hotcue 2, der Fader
        // von Deck p fährt.
        bild.status["decks"][15]["laeuft"] = json!(false);
        bild.status["decks"][8]["hotcues"][1] = json!(42.0);
        mischung["deckGainDb"][15] = json!(-12.0);
        takt(&mut j, &mut bild.status, &bild.tracks, &mut jetzt);
        j.mischung(&mischung, jetzt);
        for _ in 0..8 {
            takt(&mut j, &mut bild.status, &bild.tracks, &mut jetzt);
        }
        let z = zeilen(&mut j, jetzt);
        let wo: Vec<(&str, &str)> = z
            .iter()
            .map(|e| {
                (
                    e["gegenstand"].as_str().unwrap(),
                    e["was"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            wo,
            [("i", "hotcue 2"), ("p", "pause"), ("p", "faderDb")],
            "{z:?}"
        );
    }

    #[test]
    fn mcp_verlauf_antwort_bleibt_lesbar_klein() {
        let (mut j, mut status, tracks, mut mischung) = journal();
        let mut jetzt = 0;
        // Hundert Einträge mit langen Werten: abwechselnd Transport und Schalter.
        for n in 0..100 {
            status["decks"][0]["laeuft"] = json!(n % 2 == 0);
            status["decks"][0]["positionS"] = json!(1234.5 + f64::from(n));
            mischung["xfadeSeite"][0] = json!(if n % 2 == 0 { "b" } else { "a" });
            takt(&mut j, &mut status, &tracks, &mut jetzt);
            j.mischung(&mischung, jetzt);
        }
        let vorgabe = j.auszug(None, None, ANTWORT_VORGABE, jetzt);
        let zeichen = serde_json::to_string(&vorgabe).unwrap().chars().count();
        assert_eq!(
            vorgabe["eintraege"].as_array().unwrap().len(),
            ANTWORT_VORGABE
        );
        assert!(zeichen < 6_000, "die Vorgabe: {zeichen} Zeichen");
        let voll = j.auszug(None, None, 1_000, jetzt);
        let zeichen_voll = serde_json::to_string(&voll).unwrap().chars().count();
        assert_eq!(voll["eintraege"].as_array().unwrap().len(), ANTWORT_MAX);
        assert!(
            zeichen_voll < 15_000,
            "das Höchstmass: {zeichen_voll} Zeichen"
        );
        eprintln!(
            "verlauf-Grösse: {ANTWORT_VORGABE} Zeilen {zeichen}, {ANTWORT_MAX} Zeilen {zeichen_voll} Zeichen"
        );
    }

    // ── Wer hat es gestellt: der Urheber aus den Feldern der Engine

    /// Trägt in `gestellt` eines Decks eine Stellung ein, wie die Engine sie nennt.
    fn stelle(status: &mut Value, deck: usize, art: &str, wert: Value) {
        if !status["decks"][deck]["gestellt"].is_object() {
            status["decks"][deck]["gestellt"] = json!({});
        }
        status["decks"][deck]["gestellt"][art] = wert;
    }

    /// Deck a gibt das Tempo vor, Deck b wird gehalten, beide laufen und haben
    /// ein Raster: Der Sync-Wächter regelt.
    fn rest_wer_gehalten() -> (Journal, Value, Vec<Option<Value>>, u64) {
        let (mut j, mut status, tracks) = zwei_laufen();
        let mut jetzt = 0;
        status["decks"][0]["syncMaster"] = json!(true);
        status["decks"][1]["syncDauer"] = json!(true);
        for _ in 0..10 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        (j, status, tracks, jetzt)
    }

    fn tempozeilen(j: &mut Journal, jetzt: u64) -> Vec<(String, String)> {
        taten(&zeilen(j, jetzt))
            .into_iter()
            .filter(|(was, _)| was == "pitchProzent")
            .collect()
    }

    #[test]
    fn rest_wer_play_am_trackende_ist_eine_zeile_auch_in_der_zwischenlage() {
        // Die Lage, die drei Prüfrunden offen liessen: Ein Bericht zeigt den
        // Kopf schon am Anfang, das Deck aber noch stehend. Ohne Urheber sieht
        // das aus wie ein Sprung, den jemand gemacht hat.
        let lauf = |mit_feld: bool| {
            let (mut j, mut status, tracks, mut jetzt) = am_trackende();
            let vorher = zeilen(&mut j, jetzt).len();
            if mit_feld {
                // Ein anderer (Sitzung 3) hat Play gestellt; einen Sprung niemand.
                stelle(&mut status, 0, "lauf", json!({ "von": 3, "nr": 1 }));
            }
            status["decks"][0]["amEnde"] = json!(false);
            status["decks"][0]["positionS"] = json!(0.0);
            takt(&mut j, &mut status, &tracks, &mut jetzt);
            status["decks"][0]["laeuft"] = json!(true);
            takt(&mut j, &mut status, &tracks, &mut jetzt);
            takt(&mut j, &mut status, &tracks, &mut jetzt);
            taten(&zeilen(&mut j, jetzt)[vorher..])
        };
        assert_eq!(lauf(true), [paar("play", "mensch")]);
        // Kontrolle: Ohne die Felder der Engine steht der erfundene Sprung da.
        assert_eq!(
            lauf(false),
            [paar("seek", "mensch"), paar("play", "mensch")]
        );
    }

    #[test]
    fn rest_wer_der_urheber_kommt_aus_dem_feld_nicht_aus_den_eigenen_befehlen() {
        // Kein eigener Befehl im Journal. Die Engine nennt die Sitzung dieses Adapters (7) -
        // also `du`.
        let (mut j, mut status, tracks, _) = journal();
        let mut jetzt = 0;
        stelle(&mut status, 0, "lauf", json!({ "von": 7, "nr": 1 }));
        status["decks"][0]["laeuft"] = json!(true);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        // Ein anderer springt, obwohl dieser Adapter eben selbst einen Sprung
        // gesendet hat (der Schluss sagte dann „du“) …
        j.eigener_befehl("seek", &json!({ "deck": "a" }), jetzt);
        stelle(&mut status, 0, "sprung", json!({ "von": 3, "nr": 1 }));
        status["decks"][0]["positionS"] = json!(60.0);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        // … und hält die Engine selbst an, heisst es `engine`.
        stelle(
            &mut status,
            0,
            "lauf",
            json!({ "von": "engine", "nr": 2, "sitzung": 7, "sitzungNr": 1 }),
        );
        status["decks"][0]["laeuft"] = json!(false);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        let z = zeilen(&mut j, jetzt);
        assert_eq!(
            taten(&z),
            [
                paar("play", "du"),
                paar("seek", "mensch"),
                paar("pause", "engine")
            ],
            "{z:?}"
        );
    }

    #[test]
    fn rest_wer_ein_handgriff_am_gehaltenen_deck_heisst_mensch_der_waechter_engine() {
        let lauf = |mit_feld: bool| {
            let (mut j, mut status, tracks, mut jetzt) = rest_wer_gehalten();
            let schritte = [
                (5.0, json!({ "von": 3, "nr": 1 })),
                (
                    5.4,
                    json!({ "von": "engine", "nr": 2, "sitzung": 3, "sitzungNr": 1 }),
                ),
                (
                    5.0,
                    json!({ "von": "engine", "nr": 3, "sitzung": 3, "sitzungNr": 1 }),
                ),
            ];
            for (pitch, feld) in schritte {
                status["decks"][1]["pitchProzent"] = json!(pitch);
                if mit_feld {
                    stelle(&mut status, 1, "tempo", feld);
                }
                takt(&mut j, &mut status, &tracks, &mut jetzt);
            }
            for _ in 0..120 {
                takt(&mut j, &mut status, &tracks, &mut jetzt);
            }
            tempozeilen(&mut j, jetzt)
        };
        // Eine Zeile: der Handgriff. Das Nachregeln, nach dem das Tempo wieder
        // steht, ist keine.
        assert_eq!(lauf(true), [paar("pitchProzent", "mensch")]);
        // Kontrolle: Ohne die Felder ist der Handgriff vom Wächter nicht zu
        // unterscheiden - die benannte Grenze der drei Prüfrunden.
        assert_eq!(lauf(false), [paar("pitchProzent", "unbekannt")]);
    }

    #[test]
    fn rest_wer_die_letzte_wirkung_einer_reglerfahrt_behaelt_ihren_urheber() {
        let (mut j, mut status, tracks, _) = journal();
        let mut jetzt = 0;
        stelle(&mut status, 0, "tempo", json!({ "von": 3, "nr": 2 }));
        status["decks"][0]["pitchProzent"] = json!(2.0);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        status["decks"][0]["pitchProzent"] = json!(3.0);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        for _ in 0..20 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        assert_eq!(tempozeilen(&mut j, jetzt), [paar("pitchProzent", "mensch")]);
        // Kontrolle: Zwei Sekunden später, ohne neue Stellung, ist es niemandes
        // Befehl mehr.
        for _ in 0..20 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        status["decks"][0]["pitchProzent"] = json!(4.0);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        for _ in 0..20 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        assert_eq!(
            tempozeilen(&mut j, jetzt),
            [
                paar("pitchProzent", "mensch"),
                paar("pitchProzent", "unbekannt")
            ]
        );
    }

    #[test]
    fn rest_wer_eine_alte_stellung_ohne_wirkung_erklaert_das_halten_der_engine_nicht() {
        // Drei Sekunden später hält die Engine selbst an (sie gibt das Warten auf Material
        // auf) und nennt sich - und die Verbindung davor. Deren Stellung ist alt: Die
        // Zeile heisst `engine`.
        let (mut j, mut status, tracks) = zwei_laufen();
        let mut jetzt = 0;
        stelle(&mut status, 0, "lauf", json!({ "von": 3, "nr": 1 }));
        for _ in 0..30 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        stelle(
            &mut status,
            0,
            "lauf",
            json!({ "von": "engine", "nr": 2, "sitzung": 3, "sitzungNr": 1 }),
        );
        status["decks"][0]["laeuft"] = json!(false);
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        let z = zeilen(&mut j, jetzt);
        assert_eq!(taten(&z), [paar("pause", "engine")], "{z:?}");
    }

    #[test]
    fn rest_wer_gedreht_und_im_selben_takt_nachgeregelt_bleibt_der_handgriff() {
        // Ein Bericht, zwei Stellungen: Die Engine nennt sich als letzte und
        // die Verbindung davor. Das Geschehen am Pult ist der Handgriff.
        let (mut j, mut status, tracks, mut jetzt) = rest_wer_gehalten();
        status["decks"][1]["pitchProzent"] = json!(5.3);
        stelle(
            &mut status,
            1,
            "tempo",
            json!({ "von": "engine", "nr": 2, "sitzung": 3, "sitzungNr": 1 }),
        );
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        status["decks"][1]["pitchProzent"] = json!(5.0);
        stelle(
            &mut status,
            1,
            "tempo",
            json!({ "von": "engine", "nr": 3, "sitzung": 3, "sitzungNr": 1 }),
        );
        takt(&mut j, &mut status, &tracks, &mut jetzt);
        for _ in 0..120 {
            takt(&mut j, &mut status, &tracks, &mut jetzt);
        }
        // Der Handgriff, und danach das Zurückstellen des Wächters als seine
        // eigene Fahrt - nicht beides in einer Zeile `unbekannt`.
        assert_eq!(
            tempozeilen(&mut j, jetzt),
            [
                paar("pitchProzent", "mensch"),
                paar("pitchProzent", "engine")
            ]
        );
    }

    #[test]
    fn rest_wer_ob_der_waechter_regelt_entscheidet_nicht_mehr_der_adapter() {
        // Der Fall der dritten Prüfrunde: Neben einem Tempogeber ohne Raster regelt
        // niemand. Jetzt sagt es die Engine, mit und ohne Raster.
        for (raster, von, erwartet) in [
            (true, json!(3), "mensch"),
            (false, json!(3), "mensch"),
            (true, json!("engine"), "engine"),
            (false, json!("engine"), "engine"),
            (true, json!(7), "du"),
        ] {
            let (mut j, mut status, tracks, mut jetzt) = rest_wer_gehalten();
            if !raster {
                status["decks"][0]["effektiveBpm"] = Value::Null;
                takt(&mut j, &mut status, &tracks, &mut jetzt);
            }
            status["decks"][1]["pitchProzent"] = json!(5.0);
            stelle(&mut status, 1, "tempo", json!({ "von": von, "nr": 1 }));
            takt(&mut j, &mut status, &tracks, &mut jetzt);
            for _ in 0..120 {
                takt(&mut j, &mut status, &tracks, &mut jetzt);
            }
            assert_eq!(
                tempozeilen(&mut j, jetzt),
                [paar("pitchProzent", erwartet)],
                "Raster am Tempogeber: {raster}"
            );
        }
    }

    #[test]
    fn aktives_halten_beweist_ohne_stellfeld_keinen_urheber() {
        for (urheber, erwartet) in [
            (None, "unbekannt"),
            (Some(json!("engine")), "engine"),
            (Some(json!(3)), "mensch"),
            (Some(json!(7)), "du"),
            (Some(json!("unbekannt")), "unbekannt"),
        ] {
            let (mut j, mut status, tracks) = gehalten();
            let mut jetzt = 0;
            status["decks"][1]["pitchProzent"] = json!(1.8);
            if let Some(von) = urheber {
                stelle(&mut status, 1, "tempo", json!({ "von": von, "nr": 1 }));
            }
            takt(&mut j, &mut status, &tracks, &mut jetzt);
            let mitten = j.auszug(None, None, 40, jetzt);
            assert_eq!(mitten["laufend"][0]["wer"], erwartet, "{mitten}");
            let durch_sync = erwartet == "engine";
            assert_eq!(
                mitten["laufend"][0].get("durch"),
                durch_sync.then_some(&json!("sync")),
                "nur die ausgewiesene Engine beweist hier die Ursache: {mitten}"
            );
            for _ in 0..120 {
                takt(&mut j, &mut status, &tracks, &mut jetzt);
            }
            let z = zeilen(&mut j, jetzt);
            assert_eq!(taten(&z), [paar("pitchProzent", erwartet)], "{z:?}");
            assert_eq!(z[0]["von"], 0.0);
            assert_eq!(z[0]["nach"], 1.8);
            assert_eq!(z[0].get("durch"), durch_sync.then_some(&json!("sync")));
            assert!(j.auszug(None, None, 40, jetzt).get("laufend").is_none());
        }
    }

    #[test]
    fn rest_wer_die_mischung_nennt_den_urheber_aus_dem_ereignis() {
        fn letzte(j: &mut Journal, m: &Value, von: Option<Value>, jetzt: u64) -> (String, String) {
            j.mischung_gestellt_von(von.as_ref());
            j.mischung(m, jetzt);
            taten(&zeilen(j, jetzt)).pop().expect("eine Zeile")
        }
        let (mut j, _, _, mut m) = journal();
        m["kurve"] = json!("glatt");
        j.mischung(&m, 10);
        // Diese Sitzung (7), ohne dass das Journal einen eigenen Befehl kennt.
        m["kurve"] = json!("cut");
        assert_eq!(
            letzte(&mut j, &m, Some(json!([7])), 20),
            paar("kurve", "du")
        );
        m["kurve"] = json!("glatt");
        assert_eq!(
            letzte(&mut j, &m, Some(json!([3])), 30),
            paar("kurve", "mensch")
        );
        m["kurve"] = json!("cut");
        assert_eq!(
            letzte(&mut j, &m, Some(json!(["unbekannt"])), 40),
            paar("kurve", "unbekannt")
        );
        // Zwei Verbindungen im selben Statustakt: Der eigene Befehl an genau
        // diesem Regler trennt sie …
        j.eigener_befehl("setCrossfader", &json!({}), 50);
        m["kurve"] = json!("glatt");
        assert_eq!(
            letzte(&mut j, &m, Some(json!([7, 3])), 60),
            paar("kurve", "du")
        );
        m["limiter"] = json!(true);
        j.mischung(&m, 65);
        m["limiter"] = json!(false);
        assert_eq!(
            letzte(&mut j, &m, Some(json!([7, 3])), 70),
            paar("limiter", "mensch")
        );
        // Eine Engine, die niemanden nennt.
        m["kurve"] = json!("cut");
        assert_eq!(letzte(&mut j, &m, None, 9_000), paar("kurve", "mensch"));
    }
}
