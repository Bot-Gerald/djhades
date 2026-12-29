//! Die Schnittfläche für den Agenten: sehen und bearbeiten. Abspielen, Rendern und das Material
//! stehen in `schnitt_lauf.rs`.
//!
//! Zwei Wege an dieselbe Datei, beide die der Oberfläche.
//!
//! - *Die Schnittsicht* (`GET`/`PUT /projekt?name=…` ohne `format`): Spuren, Clips, Marken, wie die
//!   Schnittseite sie hält. Die Engine führt ein zurückgeschriebenes Bild mit dem kanonischen Dokument
//!   zusammen (`migration::merge_cut_v2`) und merkt den Unterschied als einen Schritt im
//!   Bearbeitungsdienst.

use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Map, Value, json};

use crate::http::url_kodieren;
use crate::live::{bool_arg, zahl_arg};
use crate::zustand::{bereinige, runde};
use crate::{Dienst, Recht, name_taugt, text_von, werkzeug_fehler};

#[path = "schnitt_kanonisch.rs"]
mod kanonische_taten;

/// Hinter diesem Takt rechnet die Engine keinen Clip mehr.
pub const TAKT_MAX: f64 = 4096.0;
/// 960 Ticks je Viertel, vier Viertel je Takt.
pub const TICKS_JE_TAKT: f64 = 3840.0;
/// Der Clippegel des Agenten endet wie der Trim bei +6 dB.
pub const CLIP_DB_MAX: f64 = 6.0;
/// Spurpegel und Summe der Fläche enden wie Kanalfader und Master bei 0 dB.
pub const SPUR_DB_MAX: f64 = 0.0;
pub const DB_MIN: f64 = -60.0;
/// Ein Band einer Spur: 0,5 ist neutral, darüber hebt es an.
pub const EQ_MAX: f64 = 0.5;

const CLIPS_VORGABE: usize = 40;
const CLIPS_MAX: usize = 120;
const SPUREN_MAX: usize = 64;
const PUNKTE_MAX: usize = 64;

#[derive(Debug, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RhythmusDescriptor {
    periode: RhythmusPeriode,
    tiefe: f64,
    phase: f64,
    form: RhythmusForm,
}

#[derive(Debug, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RhythmusPeriode {
    tick: i64,
    #[serde(default)]
    sub_tick: u32,
}

impl RhythmusPeriode {
    fn viertelnoten(&self) -> f64 {
        (self.tick as f64 + f64::from(self.sub_tick) / 4_294_967_296.0) / 960.0
    }
}

#[derive(Debug, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
enum RhythmusForm {
    Sinus,
    Dreieck,
    Saege,
    Rechteck,
}

static LEER: Vec<Value> = Vec::new();
static KENNUNG: AtomicU64 = AtomicU64::new(0);

/// Taten über die Schnittsicht.
const SICHT_TATEN: [&str; 12] = [
    "clipLegen",
    "clipVerschieben",
    "clipKuerzen",
    "clipTeilen",
    "clipDoppeln",
    "clipSetzen",
    "slicesTeilen",
    "spurAnlegen",
    "spurSetzen",
    "markeSetzen",
    "tempo",
    "masterDb",
];

/// Taten, die etwas wegnehmen: nur über `ueberschreiben`.
pub const LOESCH_TATEN: [&str; 6] = [
    "clipLoeschen",
    "spurLoeschen",
    "markeLoeschen",
    "zeitEntfernen",
    "effektEntfernen",
    "automationEntfernen",
];

/// Taten, die die Engine selbst rechnet (`format=bearbeitung`).
const DIENST_TATEN: [&str; 21] = [
    "ableitungPlanen",
    "ableitungRendern",
    "ableitungRegenerieren",
    "ableitungStatus",
    "ableitungAbbrechen",
    "pegel",
    "polaritaet",
    "zeitlage",
    "tonhoehe",
    "tonhoeheRendern",
    "tonhoeheRegenerieren",
    "gruppieren",
    "aufloesen",
    "verknuepfen",
    "kopieren",
    "entkoppeln",
    "trimmen",
    "verschieben",
    "patternAblegen",
    "patternTeilen",
    "wiederholen",
];

const AUTOMATION_TATEN: [&str; 5] = [
    "automationPunkt",
    "automationPunktLoeschen",
    "automationModus",
    "automationFahrt",
    "automationRhythmus",
];

/// Die Wörter der Schnittseite für die Abschnittstaten der Engine.
fn engine_wort(tat: &str) -> &str {
    match tat {
        "abschnittBilden" => "gruppieren",
        "abschnittAufloesen" => "aufloesen",
        "abschnittWiederholen" => "verknuepfen",
        "abschnittKopieren" => "kopieren",
        "abschnittTrimmen" => "trimmen",
        sonst => sonst,
    }
}

/// Die Aktionen, um die `ueberschreiben` für den Schnitt wächst.
pub const SCHUTZ_AKTIONEN: [&str; 8] = [
    "zeitEntfernen",
    "clipLoeschen",
    "spurLoeschen",
    "markeLoeschen",
    "effektEntfernen",
    "automationEntfernen",
    "exportUeberschreiben",
    "flaecheErsetzen",
];

/// Ob dieser Ruf von `ueberschreiben` eine Schnitt-Aktion meint.
pub fn ist_schutz_aktion(args: &Value) -> bool {
    args.get("aktion")
        .and_then(Value::as_str)
        .is_some_and(|a| SCHUTZ_AKTIONEN.contains(&a))
}

/// Trägt die Schnitt-Aktionen in den `tools/list`-Eintrag von `ueberschreiben`
/// ein: das `enum` der Aktion, ihre Felder und einen Satz in der Beschreibung.
pub fn ergaenze_ueberschreiben(name: &str, eintrag: &mut Value) {
    if name != "ueberschreiben" {
        return;
    }
    if let Some(liste) = eintrag
        .pointer_mut("/inputSchema/properties/aktion/enum")
        .and_then(Value::as_array_mut)
    {
        liste.extend(SCHUTZ_AKTIONEN.iter().map(|a| json!(a)));
    }
    if let Some(felder) = eintrag
        .pointer_mut("/inputSchema/properties")
        .and_then(Value::as_object_mut)
    {
        felder.insert(
            "erwartet".into(),
            json!({ "type": "string", "description": "Schnitt: die Revision aus schnitt_lesen." }),
        );
        felder.insert(
            "clip".into(),
            json!({ "type": "string", "description": "clipLoeschen: die Kennung des Clips." }),
        );
        felder.insert(
            "spur".into(),
            json!({ "type": "integer", "description": "spurLoeschen: die Spur, ab 1 - samt ihren Clips." }),
        );
        felder.insert(
            "marke".into(),
            json!({ "type": "integer", "description": "markeLoeschen: die wievielte Marke, ab 1." }),
        );
        felder.insert(
            "spurId".into(),
            json!({ "type": "string", "description": "effektEntfernen: stabile kanonische Track-ID aus schnitt_lesen." }),
        );
        felder.insert(
            "effektId".into(),
            json!({ "type": "string", "description": "effektEntfernen: stabile Effekt-ID aus schnitt_lesen." }),
        );
        felder.insert(
            "bahn".into(),
            json!({ "type": "string", "description": "automationEntfernen: stabile Bahn-ID aus schnitt_lesen, bereich automation." }),
        );
        for feld in ["vonTakt", "bisTakt"] {
            felder.insert(feld.into(), json!({"type":"number","description":"zeitEntfernen: ausdrueckliche Grenze in Takten ab 0."}));
        }
        felder.insert(
            "name".into(),
            json!({ "type": "string", "description": "exportUeberschreiben: der Dateiname, der ersetzt wird; die übrigen Felder wie bei schnitt_export." }),
        );
    }
    if let Some(text) = eintrag.get("description").and_then(Value::as_str) {
        // Vor dem Recht: Die Beschreibung endet weiter mit „Recht: …“.
        let (vorn, hinten) = match text.rfind(" Recht: ") {
            Some(ort) => text.split_at(ort),
            None => (text, ""),
        };
        let neu = format!(
            "{vorn} Schnitt: clipLoeschen, spurLoeschen, markeLoeschen, zeitEntfernen (projekt, erwartet), \
             effektEntfernen (projekt, erwartet, spurId, effektId; nur nach Nachfrage), \
             automationEntfernen (projekt, erwartet, bahn; nur nach Nachfrage und wenn unreferenziert), \
             exportUeberschreiben (wie schnitt_export), flaecheErsetzen (projekt).{hinten}"
        );
        eintrag["description"] = json!(neu);
    }
}

// ── Schemata ──────────────────────────────────────────────────────────────

pub fn schema_lesen() -> Value {
    json!({
        "type": "object",
        "properties": {
            "projekt": {
                "type": "string",
                "description": "Name des Projekts. Ohne ihn: der Abspielkopf und die Liste der Projekte."
            },
            "bereich": {
                "type": "string",
                "enum": ["uebersicht", "clips", "automation", "verlauf"],
                "description": "uebersicht (Vorgabe): Kopf, Spuren, Clips, Abschnitte, Marken, Abspielkopf. \
                                clips: nur die Clips (spur, ab, max). automation: die Pegel-, Filter- und FX-Bahnen. \
                                verlauf: was diese Sitzung zurücknehmen und wiederholen kann."
            },
            "spur": { "type": "integer", "description": "clips: nur diese Spur, ab 1." },
            "ab": { "type": "integer", "description": "clips: wievielter Clip zuerst, Vorgabe 0." },
            "max": { "type": "integer", "description": "clips: höchstens so viele, Vorgabe 40, höchstens 120." }
        }
    })
}

/// Fügt mehrere Feldgruppen zu einer zusammen. Das Schema von
/// `schnitt_bearbeiten` hat mehr Felder, als ein einzelnes `json!` verschachtelt
/// aufnimmt (die Makrotiefe ist begrenzt) — darum in Gruppen.
fn vereine(gruppen: Vec<Value>) -> Value {
    let mut alle = Map::new();
    for gruppe in gruppen {
        if let Value::Object(felder) = gruppe {
            alle.extend(felder);
        }
    }
    Value::Object(alle)
}

pub fn schema_bearbeiten() -> Value {
    let mut taten: Vec<&str> = vec!["anlegen"];
    taten.extend(SICHT_TATEN);
    taten.extend([
        "clipsLegen",
        "pegel",
        "polaritaet",
        "zeitlage",
        "tonhoehe",
        "tonhoeheRendern",
        "ableitungPlanen",
        "ableitungRendern",
        "ableitungRegenerieren",
        "ableitungStatus",
        "ableitungAbbrechen",
        "abschnittBilden",
        "abschnittAufloesen",
        "abschnittWiederholen",
        "abschnittKopieren",
        "abschnittTrimmen",
        "entkoppeln",
        "verschieben",
        "patternAblegen",
        "patternTeilen",
        "wiederholen",
    ]);
    taten.extend(AUTOMATION_TATEN);
    taten.extend(kanonische_taten::TATEN);
    taten.extend(["einfrieren", "auftauen"]);
    let mut gesehen = std::collections::HashSet::new();
    taten.retain(|tat| !LOESCH_TATEN.contains(tat) && gesehen.insert(*tat));
    let kopf = json!({
        "projekt": { "type": "string" },
        "optionen": { "type": "object", "description": "Umkehren: art original/hall/echo/hallEcho, rueckwaerts bool, nurNass bool, fahneS 0..10, einblendFrames/ausblendFrames ganze Frames >=0, position einsatz/davor, aufbau null oder {wert:0..1,ziele:[{effektId,parameter:mix/damping/length/beats,von,bis,kurve:linear/weich}]}. Alle Felder gemeinsam; ohne optionen gilt Original rueckwaerts ohne Fahne/Blenden. Automatisierte oder gewarpte Quellen vorher als Datei ausgeben." },
        "plan": { "type": "object", "description": "Unveraenderter nativer Plan aus ableitungPlanen; Render/Regenerieren prueft Quelle, Effekte und Revision erneut. Keine eigene Projektkopie senden." },
        "regenerieren": { "type": "boolean", "description": "ableitungPlanen: true bindet die gespeicherte Absicht des gewaehlten Ergebnisclips neu an Originalquelle und aktuelle gesicherte Effekte." },
        "auftrag": { "type": "integer", "minimum": 1, "maximum": u32::MAX, "description": "Eigene einmalige Jobnummer fuer Render, Status und Abbruch. Ein Abbruch nach Beginn der atomaren Uebernahme wird ausdruecklich abgelehnt." },
        "erwartet": {
            "type": "string",
            "description": "Die Revision aus schnitt_lesen oder aus der letzten Antwort. Pflicht ausser bei anlegen."
        },
        "tat": { "type": "string", "enum": taten, "description": "entkoppeln: verknüpfte Instanz pfad unabhängig machen. verschieben: Blatt clip im Instanzpfad auf startTakt verschieben. patternAblegen: muster auf spur (Track-ID) bei startTakt für laengeTakte ablegen; schleife true, unabhaengig false als Vorgaben. patternTeilen: Pattern-Clip bei atTakt teilen. abschnittTrimmen: Abschnitt auf startTakt/laengeTakte trimmen; mit pfad (auch []) ein Blatt trimmen. wiederholen: Redo im Fach dieser Sitzung. Löschen und Zeitentnahme nur über ueberschreiben." },
        "clip": { "type": "string", "description": "Kennung des Clips (aus schnitt_lesen)." },
        "spurId": { "type": "string", "description": "Stabile kanonische Track-ID aus schnitt_lesen; fuer Effekte nicht die Spurposition verwenden." },
        "effektId": { "type": "string", "description": "Stabile Effekt-ID aus schnitt_lesen." },
        "art": { "type": "string", "enum": ["echo", "hall", "filter", "saturation", "compressor", "distortionChain", "movement", "gate"], "description": "Das Takttor (gate) oeffnet und schliesst die Spur in Schritten. Filter, Saettigung, Kompressor, Verzerrer (distortionChain) und Bewegung (movement: Chorus, Ensemble, Phaser, Flanger, Schweben) sind sortierbare Vollsignal-Inserts; Echo und Hall bleiben additive Sends. Der Verzerrer mischt mit mix nur seinen verzerrten hohen Zweig (Vorgabe 0,8), die Bewegung mit gleicher Leistung (Vorgabe 0,5); unter 120 Hz bewegt sie nichts." },
        "parameters": { "oneOf": [
            { "type": "object", "additionalProperties": false, "properties": {
                "mode": { "type": "string", "enum": ["lowpass", "highpass", "bandpass"] },
                "cutoffHz": { "type": "number", "minimum": 20, "maximum": 20000, "description": "Grenz-/Mittenfrequenz in Hz." },
                "resonanceQ": { "type": "number", "minimum": 0.5, "maximum": 4, "description": "Guete, dimensionslos." }
            }, "required": ["mode", "cutoffHz", "resonanceQ"] },
            { "type": "object", "additionalProperties": false, "properties": {
                "driveDb": { "type": "number", "minimum": 0, "maximum": 24, "description": "Eingangsdrive in dB; 0 dB ist neutral." }
            }, "required": ["driveDb"] },
            { "type": "object", "additionalProperties": false, "properties": {
                "thresholdDbfs": { "type": "number", "minimum": -60, "maximum": 0, "description": "Schwelle in dBFS." },
                "ratio": { "type": "number", "minimum": 1, "maximum": 20, "description": "Kompressionsverhaeltnis; 1 ist neutral." },
                "attackMs": { "type": "number", "minimum": 0.1, "maximum": 200, "description": "Attack in Millisekunden." },
                "releaseMs": { "type": "number", "minimum": 1, "maximum": 2000, "description": "Release in Millisekunden." },
                "kneeDb": { "type": "number", "minimum": 0, "maximum": 24, "description": "Soft-Knee-Breite in dB." },
                "makeupDb": { "type": "number", "minimum": -24, "maximum": 24, "description": "Ausgangskompensation in dB; 0 dB ist neutral." },
                "sidechainTrackId": { "type": ["string", "null"], "description": "Optionale stabile ID einer anderen ungeteilten Root-Audiospur. Ihr Ausgang nach Kanal/Fader steuert Ducking. Fehlend/null nutzt das eigene Signal; Zyklen werden vor DSP-Bau abgewiesen." }
            }, "required": ["thresholdDbfs", "ratio", "attackMs", "releaseMs", "kneeDb", "makeupDb"] },
            { "type": "object", "additionalProperties": false, "properties": {
                "splitHz": { "type": "number", "minimum": 20, "maximum": 300, "description": "Koerpergrenze in Hz: darunter laeuft der Bass trocken vorbei; 20 = aus (alles durch die Kette)." },
                "bodyDb": { "type": "number", "minimum": -60, "maximum": 6, "description": "Pegel des trockenen Koerpers unter der Grenze in dB; -60 = aus." },
                "biteHz": { "type": "number", "minimum": 20, "maximum": 900, "description": "Biss: Hochpass vor der Kennlinie in Hz; 20 = aus." },
                "distortionDb": { "type": "number", "minimum": 0, "maximum": 40, "description": "Zerrung in dB (Verstaerkung vor den Kennlinien, Pegel ausgeglichen)." },
                "hardness": { "type": "number", "minimum": 0, "maximum": 1, "description": "Haerte: Anteil der harten zweiten Stufe; 0 = nur weich." },
                "asymmetry": { "type": "number", "minimum": 0, "maximum": 0.5, "description": "Schieflage: gerade Obertoene; 0 = symmetrisch." },
                "toneHz": { "type": "number", "minimum": 2000, "maximum": 16000, "description": "Glanz: Tiefpass 24 dB/Okt nach der Kennlinie in Hz." },
                "tightness": { "type": "number", "minimum": 0, "maximum": 1, "description": "Straffung: Ausklang folgt dem Eingang; 0 = aus, ueber 0,5 steiler." }
            }, "required": ["splitHz", "bodyDb", "biteHz", "distortionDb", "hardness", "asymmetry", "toneHz", "tightness"] },
            { "type": "object", "additionalProperties": false, "properties": {
                "mode": { "type": "string", "enum": ["chorus", "ensemble", "phaser", "flanger", "tremolo"], "description": "Welche Bewegung; tremolo ist Schweben (width 0 Tremolo, 1 Autopan)." },
                "stages": { "type": "integer", "minimum": 1, "maximum": 12, "description": "Chorus 1 (I), 2 (II), 3 (I und II); Phaser 4, 6, 8, 10 oder 12; sonst 2, ohne Wirkung." },
                "rateHz": { "type": "number", "minimum": 0.02, "maximum": 10, "description": "Umlaeufe je Sekunde, solange rateBeats 0 ist." },
                "rateBeats": { "type": "number", "minimum": 0, "maximum": 64, "description": "Dauer eines Umlaufs in Schlaegen, 0,25 bis 64; 0 = frei in Hz." },
                "depth": { "type": "number", "minimum": 0, "maximum": 1, "description": "Tiefe der Bewegung." },
                "width": { "type": "number", "minimum": 0, "maximum": 1, "description": "Versatz der rechten Seite: 0 beide gleich." },
                "color": { "type": "number", "minimum": -1, "maximum": 1, "description": "Chorus und Ensemble dunkel bis hell; Phaser und Flanger Rueckkopplung mit Vorzeichen; Schweben gezupft bis gestuft." }
            }, "required": ["mode", "stages", "rateHz", "rateBeats", "depth", "width", "color"] }
        ], "description": "effektAnlegen/effektSetzen: komplettes geschlossenes parameters-Objekt gemaess art; bei effektSetzen ersetzt es das bisherige Objekt." },
        "platz": { "type": "integer", "minimum": 1, "description": "effektVerschieben: neue Position in der Effektliste ab 1." },
        "enabled": { "type": "boolean" },
        "bypassed": { "type": "boolean" },
        "mix": { "type": "number", "minimum": 0, "maximum": 1, "description": "Echo/Hall: additiver Wet-Beitrag im bestehenden Send. Filter/Saettigung/Kompressor: Dry/Wet-Kreuzblende; 0 ist bitgleich trocken." },
        "beats": { "type": "number", "minimum": 0, "maximum": 8, "description": "Echo-Verzoegerung in Viertelnoten. Die tatsaechliche DSP-Verzoegerung ist je Wiederholung auf 2 Sekunden begrenzt; bei Hall und Filter/Saettigung/Kompressor nicht belegt." },
        "length": { "type": "number", "minimum": 0, "maximum": 20, "description": "Echo: Feedbackfaktor, nicht Sekunden; DSP begrenzt die Wirkung auf 0..0.99. schnitt_lesen liefert lengthEffektiv zusaetzlich zum gespeicherten Rohwert. Hall: Raumgroesse. Bei Filter/Saettigung/Kompressor nicht belegt." },
        "damping": { "type": "number", "minimum": 0, "maximum": 1, "description": "Nur Echo und Hall; Filter, Saettigung und Kompressor haben kein damping-Feld." },
        "clips": { "type": "array", "items": { "type": "string" }, "description": "abschnittBilden: die Clips." },
        "spur": { "type": ["integer", "string"], "description": "Spur, ab 1; bei patternAblegen stattdessen die stabile kanonische Track-ID." },
        "marke": { "type": "integer", "description": "markeSetzen: vorhandene Marke ab 1 aktualisieren; ohne Feld entsteht eine neue." },
        "pfad": { "oneOf": [
            { "type": "string" },
            { "type": "array", "items": { "type": "object", "additionalProperties": false, "properties": {
                "clip": { "type": "string" }, "wiederholung": { "type": "integer", "minimum": 0 }
            }, "required": ["clip", "wiederholung"] } }
        ], "description": "clipLegen/clipsLegen: Audiodatei als Text. entkoppeln/verschieben/patternAblegen/patternTeilen/abschnittTrimmen: Instanzpfad als Liste aus clip und wiederholung (ab 0); [] meint die Wurzel. Kein Dateipfad bei diesen Taten." },
        "muster": { "type": "string", "description": "patternAblegen: stabile Pattern-ID aus projekt_uebersicht." },
        "schleife": { "type": "boolean", "default": true, "description": "patternAblegen: Muster bis zum Ende des Clips wiederholen." },
        "unabhaengig": { "type": "boolean", "default": false, "description": "patternAblegen: eigene Kopie des Musters statt einer Verknüpfung." },
        "ausschnitte": {
            "type": "array",
            "items": { "type": "object" },
            "description": "clipsLegen: 1 bis 128 Clips in EINEM Rückgängig-Schritt, alle oder keiner - je spur, startTakt, laengeTakte oder dauerS, quelleStartS, db, name, stumm, farbe (wie clipLegen)."
        },
        "name": { "type": "string" }
    });
    let lage = json!({
        "startTakt": { "type": "number", "description": "Position in Takten ab 0." },
        "laengeTakte": { "type": "number" },
        "dauerS": { "type": "number", "description": "clipLegen: Dauer der Datei in Sekunden, statt laengeTakte." },
        "quelleStartS": { "type": "number", "description": "clipLegen: ab welcher Sekunde der Datei." },
        "vonTakt": { "type": "number", "description": "clipKuerzen: neue linke Kante. zeitEntfernen: Anfang, nur ueber ueberschreiben." },
        "bisTakt": { "type": "number", "description": "clipKuerzen: neue rechte Kante. zeitEntfernen: Ende, nur ueber ueberschreiben." },
        "beiTakt": { "type": "number", "description": "clipTeilen: die Stelle." },
        "atTakt": { "type": "number", "description": "patternTeilen: Teilungsstelle in Takten innerhalb der adressierten Instanz." },
        "einblendTakte": { "type": "number" },
        "ausblendTakte": { "type": "number" },
        "einblendKurve": { "type": "string" },
        "ausblendKurve": { "type": "string" }
    });
    let klang = json!({
        "db": { "type": "number", "description": "Pegel in dB: Clip -60 bis +6, Spur und masterDb -60 bis 0." },
        "aenderungDb": { "type": "number", "description": "pegel: Änderung statt Zielwert, etwa der Vorschlag aus analyse_starten." },
        "umgekehrt": { "type": "boolean", "description": "polaritaet." },
        "versatzMs": { "type": "number", "description": "zeitlage: positiv heisst später." },
        "halbtoene": { "type": "number", "description": "tonhoehe." },
        "modus": { "type": "string", "description": "tonhoehe: geschwindigkeit oder dauer. automationModus: read, touch, latch, write." },
        "stumm": { "type": "boolean" },
        "farbe": { "type": ["integer", "null"], "minimum": 0, "maximum": 7, "description": "clipLegen/clipSetzen: eigene Farbe, null erbt die Spurfarbe. spurAnlegen: Spurfarbe." },
        "solo": { "type": "boolean" },
        "pan": { "type": "number", "description": "-1 links bis +1 rechts." },
        "eq": { "type": "object", "description": "spurSetzen: tief, mitte, hoch je 0 bis 0.5 (0.5 neutral, 0 aus) - nur absenken." },
        "filter": { "type": "number", "description": "spurSetzen: -1 Tiefpass zu, 0 neutral, +1 Hochpass zu." }
    });
    let rest = json!({
        "takt": { "type": "number", "description": "markeSetzen, automationPunkt: die Stelle." },
        "wert": { "type": "number", "description": "automationPunkt: Werte in der Einheit des Parameters; der Bereich wird je Effektart geprueft (etwa cutoffHz 20 bis 20000, thresholdDbfs -60 bis 0)." },
        "kurve": { "type": "string", "description": "automationPunkt: linear, gehalten oder exponentiell." },
        "an": { "type": "boolean", "description": "automationModus: die Fahrt ein- oder ausschalten." },
        "punkte": { "type": "array", "items": { "type": "object" }, "description": "automationFahrt: Liste aus takt und wert." },
        "bahn": { "type": "string", "description": "automationFahrt: Kennung der Bahn aus schnitt_lesen, bereich automation. automationPunkt/Modus: vorhandene stabile Bahn-ID." },
        "parameter": { "type": "string", "enum": ["spurPegel", "filter", "mix", "damping", "cutoffHz", "resonanceQ", "driveDb", "thresholdDbfs", "ratio", "attackMs", "releaseMs", "kneeDb", "makeupDb", "splitHz", "bodyDb", "biteHz", "distortionDb", "hardness", "asymmetry", "toneHz", "tightness", "rateHz", "depth", "width", "color", "openMs", "closeMs", "gloss"], "description": "Bahnziel: spurPegel/filter an spurId; Effektparameter mit effektId und passender Art. Filter: cutoffHz/resonanceQ; Saettigung: driveDb; Kompressor: thresholdDbfs/ratio/attackMs/releaseMs/kneeDb/makeupDb; Verzerrer: splitHz/bodyDb/biteHz/distortionDb/hardness/asymmetry/toneHz/tightness; Bewegung: rateHz/depth/width/color; Takttor: depth/openMs/closeMs/gloss. damping nur Echo/Hall." },
        "rhythmus": { "type": ["object", "null"], "additionalProperties": false, "properties": { "periode": { "type": "object", "additionalProperties": false, "properties": { "tick": { "type": "integer", "minimum": 240, "maximum": 245760 }, "subTick": { "type": "integer", "minimum": 0, "maximum": u32::MAX } }, "required": ["tick"] }, "tiefe": { "type": "number", "minimum": 0, "maximum": 1 }, "phase": { "type": "number", "minimum": 0, "maximum": 1 }, "form": { "type": "string", "enum": ["sinus", "dreieck", "saege", "rechteck"] } }, "required": ["periode", "tiefe", "phase", "form"], "description": "automationRhythmus: null entfernt die rhythmische Ergänzung; Periode 1/4 bis 256 Viertelnoten, Tiefe 0 bis 1, Phase [0,1] (1 wird 0)." },
        "loslassenTakt": { "type": "number" },
        "bpm": { "type": "number", "description": "tempo und anlegen: 60 bis 200." },
        "spuren": { "type": "integer", "description": "anlegen: Zahl der Spuren, 1 bis 16, Vorgabe 2." },
        "empfindlichkeit": { "type": "number", "description": "slicesTeilen: 0 bis 1." },
        "abstandS": { "type": "number", "description": "slicesTeilen: Mindestabstand der Einsätze." },
        "datei": { "type": "string", "description": "einfrieren: die gerenderte Spurdatei aus schnitt_export mit stems." },
        "renderHerkunft": { "type": "object", "description": "einfrieren: der Beleg aus dem Exportergebnis, falls genannt." }
    });
    let mut felder = vereine(vec![kopf, lage, klang, rest]);
    crate::spureffekte::ergaenze_schnitt(&mut felder);
    json!({
        "type": "object",
        "properties": felder,
        "required": ["projekt", "tat"]
    })
}

// ── Kleine Helfer ─────────────────────────────────────────────────────────

/// Eine Absage, bevor etwas hinausgeht: der Satz und das Statuswort.
type Absage = (String, &'static str);

fn ab(satz: impl Into<String>, status: &'static str) -> Absage {
    (satz.into(), status)
}

fn runde6(x: f64) -> f64 {
    (x * 1_000_000.0).round() / 1_000_000.0
}

fn f(wert: &Value, feld: &str) -> f64 {
    wert.get(feld).and_then(Value::as_f64).unwrap_or(0.0)
}

pub fn tempo_von(sicht: &Value) -> f64 {
    sicht
        .get("tempo")
        .and_then(Value::as_f64)
        .filter(|t| t.is_finite() && *t > 0.0)
        .unwrap_or(120.0)
}

/// Sekunden je Takt am ersten Tempo der Fläche (vier Viertel).
pub fn sek_je_takt(sicht: &Value) -> f64 {
    240.0 / tempo_von(sicht)
}

pub fn liste<'a>(sicht: &'a Value, feld: &str) -> &'a Vec<Value> {
    sicht.get(feld).and_then(Value::as_array).unwrap_or(&LEER)
}

fn neue_kennung() -> String {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let n = KENNUNG.fetch_add(1, Ordering::Relaxed);
    format!("mcp-{ms:x}-{n}")
}

fn zahl(args: &Value, feld: &str) -> Result<Option<f64>, Absage> {
    zahl_arg(args, feld).map_err(|satz| ab(satz, "ungueltig"))
}

fn pflicht(args: &Value, feld: &str, tat: &str) -> Result<f64, Absage> {
    zahl(args, feld)?.ok_or_else(|| ab(format!("{tat} braucht {feld}."), "unvollstaendig"))
}

fn im(name: &str, wert: f64, min: f64, max: f64) -> Result<f64, Absage> {
    if wert.is_finite() && (min..=max).contains(&wert) {
        Ok(wert)
    } else {
        Err(ab(
            format!("{name} muss zwischen {min} und {max} liegen, nicht {wert}."),
            "ungueltig",
        ))
    }
}

/// Eine Grenze, die nur für den Agenten gilt.
fn agent(name: &str, wert: f64, min: f64, max: f64, einheit: &str) -> Result<f64, Absage> {
    if !wert.is_finite() || wert < min {
        return Err(ab(
            format!("{name} muss mindestens {min} {einheit} sein, nicht {wert}."),
            "ungueltig",
        ));
    }
    if wert > max {
        return Err(ab(
            format!(
                "{name} endet für dich bei {max} {einheit}, verlangt sind {wert}. Niemand hört \
                 mit; mehr stellt der Mensch an der Schnittseite."
            ),
            "grenze",
        ));
    }
    Ok(wert)
}

fn takt_arg(args: &Value, feld: &str, tat: &str) -> Result<f64, Absage> {
    im(feld, pflicht(args, feld, tat)?, 0.0, TAKT_MAX).map(runde6)
}

/// Die Spur eines Aufrufs als Index: gezählt wird ab 1.
fn spur_arg(args: &Value, sicht: &Value, tat: &str) -> Result<usize, Absage> {
    let anzahl = liste(sicht, "spuren").len();
    let Some(n) = args.get("spur").and_then(Value::as_u64) else {
        return Err(ab(
            format!("{tat} braucht spur: eine ganze Zahl von 1 bis {anzahl}."),
            "unvollstaendig",
        ));
    };
    if n == 0 || n as usize > anzahl {
        return Err(ab(
            format!("Spur {n} gibt es nicht: Die Fläche hat {anzahl} Spuren, gezählt ab 1."),
            "nicht_gefunden",
        ));
    }
    Ok(n as usize - 1)
}

fn clip_index(sicht: &Value, args: &Value, tat: &str) -> Result<usize, Absage> {
    let Some(id) = text_von(args, "clip") else {
        return Err(ab(
            format!("{tat} braucht clip: die Kennung aus schnitt_lesen."),
            "unvollstaendig",
        ));
    };
    liste(sicht, "clips")
        .iter()
        .position(|c| c.get("id").and_then(Value::as_str) == Some(id.as_str()))
        .ok_or_else(|| {
            ab(
                format!(
                    "Den Clip {id:?} gibt es auf der Fläche nicht (mehr). schnitt_lesen nennt \
                     die Kennungen; ein Abschnitt ist kein Clip dieser Liste."
                ),
                "nicht_gefunden",
            )
        })
}

/// Bringt die Sicht in die Form, mit der gerechnet wird: `spuren` und `clips`
/// sind Listen (eine alte Fläche nennt die Spuren als Zahl).
fn normalisiere(sicht: &mut Value) {
    if !sicht.is_object() {
        *sicht = json!({});
    }
    if let Some(n) = sicht.get("spuren").and_then(Value::as_u64) {
        let spuren: Vec<Value> = (0..n.clamp(1, 64))
            .map(|i| json!({ "name": format!("Spur {}", i + 1) }))
            .collect();
        sicht["spuren"] = Value::Array(spuren);
    }
    for feld in ["spuren", "clips", "marken"] {
        if !sicht[feld].is_array() {
            sicht[feld] = json!([]);
        }
    }
    if sicht.get("v").is_none() {
        sicht["v"] = json!(2);
    }
}

fn setze_wenn(e: &mut Map<String, Value>, name: &str, wert: Value, zeigen: bool) {
    if zeigen {
        e.insert(name.to_string(), wert);
    }
}

/// Ein Clip, wie der Agent ihn liest: Kennzeichen nur, wenn sie wahr sind.
pub fn clip_kurz(c: &Value) -> Value {
    let mut e = Map::new();
    e.insert("clip".into(), c.get("id").cloned().unwrap_or(Value::Null));
    if let Some(name) = c.get("name").and_then(Value::as_str) {
        e.insert("name".into(), json!(bereinige(name, 60)));
    }
    e.insert(
        "spur".into(),
        json!(c.get("spur").and_then(Value::as_u64).unwrap_or(0) + 1),
    );
    e.insert("startTakt".into(), json!(runde(f(c, "startTakt"), 4)));
    e.insert("laengeTakte".into(), json!(runde(f(c, "laengeTakte"), 4)));
    e.insert("pfad".into(), c.get("pfad").cloned().unwrap_or(Value::Null));
    setze_wenn(
        &mut e,
        "quelleStartS",
        json!(runde(f(c, "quelleStartS"), 3)),
        f(c, "quelleStartS") != 0.0,
    );
    setze_wenn(
        &mut e,
        "dauerS",
        json!(runde(f(c, "dauerS"), 2)),
        f(c, "dauerS") > 0.0,
    );
    setze_wenn(&mut e, "db", json!(runde(f(c, "db"), 2)), f(c, "db") != 0.0);
    for feld in ["einblendTakte", "ausblendTakte"] {
        setze_wenn(&mut e, feld, json!(runde(f(c, feld), 4)), f(c, feld) > 0.0);
    }
    for feld in ["einblendKurve", "ausblendKurve"] {
        if let Some(kurve) = c.get(feld).and_then(Value::as_str)
            && !kurve.is_empty()
            && kurve != "auto"
        {
            e.insert(feld.into(), json!(kurve));
        }
    }
    setze_wenn(&mut e, "polaritaet", json!(true), c["polaritaet"] == true);
    setze_wenn(&mut e, "stumm", json!(true), c["stumm"] == true);
    if let Some(farbe) = c.get("farbe").filter(|v| !v.is_null()) {
        e.insert("farbe".into(), farbe.clone());
    }
    setze_wenn(
        &mut e,
        "versatzMs",
        json!(runde(f(c, "versatzMs"), 2)),
        f(c, "versatzMs") != 0.0,
    );
    if f(c, "tonhoeheHalbtoene") != 0.0 {
        e.insert("tonhoeheHalbtoene".into(), json!(f(c, "tonhoeheHalbtoene")));
        e.insert(
            "tonhoeheModus".into(),
            c.get("tonhoeheModus").cloned().unwrap_or(Value::Null),
        );
    }
    setze_wenn(&mut e, "tempoAngleich", json!(true), c["warp"] == true);
    Value::Object(e)
}

/// Eine Spur, wie der Agent sie liest.
fn spur_kurz(s: &Value, index: usize, clips: usize, kanonische_spur: &Value) -> Value {
    let mut e = Map::new();
    e.insert("spur".into(), json!(index + 1));
    if let Some(name) = s.get("name").and_then(Value::as_str) {
        e.insert("name".into(), json!(bereinige(name, 40)));
    }
    e.insert("clips".into(), json!(clips));
    if let Some(track_id) = kanonische_spur.get("id").filter(|v| v.is_string()) {
        e.insert("trackId".into(), track_id.clone());
    }
    if let Some(effekte) = kanonische_spur
        .pointer("/channel/effects")
        .and_then(Value::as_array)
    {
        let gelesene_effekte = effekte
            .iter()
            .map(|fx| {
                let art = fx.get("kind").and_then(Value::as_str).unwrap_or("");
                let mut ausgabe = json!({
                    "id": fx.get("id"), "art": fx.get("kind"), "enabled": fx.get("enabled"),
                    "bypassed": fx.get("bypassed"), "mix": fx.get("mix"), "beats": fx.get("beats"),
                    "length": fx.get("length"), "damping": fx.get("damping"),
                    "parameters": fx.get("parameters")
                });
                match art {
                    "echo" => {
                        ausgabe["lengthBedeutung"] =
                            json!("Feedbackfaktor; DSP begrenzt auf 0..0.99");
                        ausgabe["lengthEffektiv"] =
                            json!(fx["length"].as_f64().unwrap_or(0.0).clamp(0.0, 0.99));
                        ausgabe["beatsMaxVerzoegerungS"] = json!(2.0);
                    }
                    "hall" => ausgabe["lengthBedeutung"] = json!("Raumgroesse"),
                    _ => {}
                }
                ausgabe
            })
            .collect::<Vec<_>>();
        e.insert("effekte".into(), json!(gelesene_effekte));
    }
    setze_wenn(&mut e, "db", json!(runde(f(s, "db"), 2)), f(s, "db") != 0.0);
    setze_wenn(
        &mut e,
        "pan",
        json!(runde(f(s, "pan"), 2)),
        f(s, "pan") != 0.0,
    );
    for feld in ["stumm", "solo", "eingefroren"] {
        setze_wenn(&mut e, feld, json!(true), s[feld] == true);
    }
    let baender = eq_der_spur(s);
    if baender.iter().any(|b| (b - 0.5).abs() > 1e-6) {
        e.insert(
            "eq".into(),
            json!({ "tief": baender[0], "mitte": baender[1], "hoch": baender[2] }),
        );
    }
    let filter = filter_der_spur(s);
    setze_wenn(&mut e, "filter", json!(runde(filter, 3)), filter != 0.0);
    Value::Object(e)
}

/// Die drei Bänder einer Spur. Die Sicht nennt sie als `kette.eq` (drei Zahlen),
/// die Oberfläche hält sie als `kette.isolator` (tief, mitte, hoch).
pub fn eq_der_spur(s: &Value) -> [f64; 3] {
    let kette = &s["kette"];
    if let Some(eq) = kette.get("eq").and_then(Value::as_array) {
        let band = |i: usize| eq.get(i).and_then(Value::as_f64).unwrap_or(0.5);
        return [band(0), band(1), band(2)];
    }
    let iso = &kette["isolator"];
    let band = |name: &str| iso.get(name).and_then(Value::as_f64).unwrap_or(0.5);
    [band("tief"), band("mitte"), band("hoch")]
}

pub fn filter_der_spur(s: &Value) -> f64 {
    let filter = &s["kette"]["filter"];
    filter
        .as_f64()
        .or_else(|| filter.get("wert").and_then(Value::as_f64))
        .unwrap_or(0.0)
}

/// Die Kennungen der Audiospuren des Hauptarrangements, in der Reihenfolge der
/// Schnittseite — Spur 1 ist der erste Eintrag.
pub fn audio_spuren(dok: &Value) -> Vec<String> {
    let wurzel = dok.get("rootArrangementId").and_then(Value::as_str);
    let tracks = liste(dok, "tracks");
    liste(dok, "arrangements")
        .iter()
        .find(|a| a.get("id").and_then(Value::as_str) == wurzel)
        .map(|a| {
            liste(a, "trackIds")
                .iter()
                .filter_map(Value::as_str)
                .filter(|id| {
                    tracks.iter().any(|t| {
                        t.get("id").and_then(Value::as_str) == Some(*id)
                            && t.get("deckId").is_none_or(Value::is_null)
                            && t.pointer("/content/kind").and_then(Value::as_str) == Some("audio")
                    })
                })
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// Pegel-, Filter- und FX-Bahnen aus dem kanonischen Dokument.
pub fn pegelfahrt<'a>(dok: &'a Value, track: &str) -> Option<(&'a Value, Vec<Value>)> {
    let bahn = liste(dok, "automation").iter().find(|b| {
        b.get("targetId").and_then(Value::as_str) == Some(track)
            && b.get("parameter").and_then(Value::as_str) == Some("spurPegel")
    })?;
    let punkte = liste(bahn, "points")
        .iter()
        .map(|p| {
            let tick = p.pointer("/at/tick").and_then(Value::as_f64).unwrap_or(0.0);
            json!({
                "takt": runde6(tick / TICKS_JE_TAKT),
                "wert": p.get("value").cloned().unwrap_or(Value::Null),
                "kurve": p.get("curve").cloned().unwrap_or(Value::Null),
            })
        })
        .collect();
    Some((bahn, punkte))
}

// ── Die Taten an der Schnittsicht ─────────────────────────────────────────

/// Teilt den Clip `index` an den genannten Takten. Gibt die Anfänge der Teile.
fn teile(sicht: &mut Value, index: usize, stellen: &[f64]) -> Result<Vec<(u64, f64)>, Absage> {
    let je_takt = sek_je_takt(sicht);
    let clip = sicht["clips"][index].clone();
    if clip["warp"] == true {
        return Err(ab(
            "Dieser Clip hat einen Tempo-Angleich: Seine Stelle in der Quelle rechnet die \
             Schnittseite, der Adapter teilt und kürzt ihn nicht.",
            "nicht_gebaut",
        ));
    }
    let start = f(&clip, "startTakt");
    let ende = start + f(&clip, "laengeTakte");
    let mut schnitte: Vec<f64> = stellen
        .iter()
        .copied()
        .map(runde6)
        .filter(|t| *t > start + 1e-5 && *t < ende - 1e-5)
        .collect();
    schnitte.sort_by(f64::total_cmp);
    schnitte.dedup_by(|a, b| (*a - *b).abs() < 1e-5);
    if schnitte.is_empty() {
        return Err(ab(
            format!(
                "Keine Stelle liegt im Clip: Er reicht von Takt {} bis {}.",
                runde(start, 4),
                runde(ende, 4)
            ),
            "ungueltig",
        ));
    }
    let quelle = f(&clip, "quelleStartS");
    let spur = clip.get("spur").and_then(Value::as_u64).unwrap_or(0);
    let mut grenzen = vec![start];
    grenzen.extend(schnitte);
    grenzen.push(ende);
    let letzter = grenzen.len() - 2;
    let mut stuecke = Vec::new();
    let mut anfaenge = Vec::new();
    for (i, paar) in grenzen.windows(2).enumerate() {
        let mut teil = clip.clone();
        teil["startTakt"] = json!(paar[0]);
        teil["laengeTakte"] = json!(runde6(paar[1] - paar[0]));
        teil["quelleStartS"] = json!(runde6(quelle + (paar[0] - start) * je_takt));
        if i > 0 {
            teil["id"] = json!(neue_kennung());
            teil["einblendTakte"] = json!(0.0);
        }
        if i < letzter {
            teil["ausblendTakte"] = json!(0.0);
        }
        anfaenge.push((spur, paar[0]));
        stuecke.push(teil);
    }
    if let Some(clips) = sicht["clips"].as_array_mut() {
        clips.splice(index..=index, stuecke);
    }
    Ok(anfaenge)
}

/// Rechnet eine Tat in die Sicht. Gibt die Stellen (Spurindex, Starttakt), an
/// denen danach die betroffenen Clips liegen.
fn sicht_tat(sicht: &mut Value, tat: &str, args: &Value) -> Result<Vec<(u64, f64)>, Absage> {
    match tat {
        "clipLegen" => {
            let Some(pfad) = text_von(args, "pfad") else {
                return Err(ab(
                    "clipLegen braucht pfad: die Audiodatei (bibliothek_suchen nennt sie).",
                    "unvollstaendig",
                ));
            };
            let spur = spur_arg(args, sicht, tat)?;
            let start = takt_arg(args, "startTakt", tat)?;
            let dauer = zahl(args, "dauerS")?;
            let quelle = im(
                "quelleStartS",
                zahl(args, "quelleStartS")?.unwrap_or(0.0),
                0.0,
                86_400.0,
            )?;
            let laenge = match (zahl(args, "laengeTakte")?, dauer) {
                (Some(laenge), _) => laenge,
                (None, Some(sekunden)) => (sekunden - quelle) / sek_je_takt(sicht),
                (None, None) => {
                    return Err(ab(
                        "clipLegen braucht laengeTakte oder dauerS (die Dauer der Datei nennt \
                         bibliothek_suchen).",
                        "unvollstaendig",
                    ));
                }
            };
            let laenge = runde6(im("laengeTakte", laenge, 0.001, TAKT_MAX)?);
            let db = agent(
                "db",
                zahl(args, "db")?.unwrap_or(0.0),
                DB_MIN,
                CLIP_DB_MAX,
                "dB",
            )?;
            let datei = pfad
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(pfad.as_str())
                .to_string();
            let name = text_von(args, "name").unwrap_or(datei);
            let clip = json!({
                "id": neue_kennung(),
                "pfad": pfad,
                "name": bereinige(&name, 80),
                "spur": spur,
                "startTakt": start,
                "laengeTakte": laenge,
                "quelleStartS": quelle,
                "dauerS": dauer.unwrap_or(0.0),
                "db": db,
                "einblendTakte": 0.0,
                "ausblendTakte": 0.0,
            });
            if let Some(clips) = sicht["clips"].as_array_mut() {
                clips.push(clip);
            }
            Ok(vec![(spur as u64, start)])
        }
        "clipVerschieben" => {
            let index = clip_index(sicht, args, tat)?;
            let hat_start = args.get("startTakt").is_some_and(|w| !w.is_null());
            let hat_spur = args.get("spur").is_some_and(|w| !w.is_null());
            if !hat_start && !hat_spur {
                return Err(ab(
                    "clipVerschieben braucht startTakt oder spur.",
                    "unvollstaendig",
                ));
            }
            if hat_start {
                sicht["clips"][index]["startTakt"] = json!(takt_arg(args, "startTakt", tat)?);
            }
            if hat_spur {
                let spur = spur_arg(args, sicht, tat)?;
                sicht["clips"][index]["spur"] = json!(spur);
            }
            let c = &sicht["clips"][index];
            Ok(vec![(c["spur"].as_u64().unwrap_or(0), f(c, "startTakt"))])
        }
        "clipKuerzen" => {
            let index = clip_index(sicht, args, tat)?;
            let je_takt = sek_je_takt(sicht);
            let clip = sicht["clips"][index].clone();
            let start = f(&clip, "startTakt");
            let ende = start + f(&clip, "laengeTakte");
            let von = zahl(args, "vonTakt")?.map(runde6);
            let bis = zahl(args, "bisTakt")?.map(runde6);
            if von.is_none() && bis.is_none() {
                return Err(ab(
                    "clipKuerzen braucht vonTakt (linke Kante) oder bisTakt (rechte Kante).",
                    "unvollstaendig",
                ));
            }
            if von.is_some() && clip["warp"] == true {
                return Err(ab(
                    "Dieser Clip hat einen Tempo-Angleich: Seine linke Kante zieht die \
                     Schnittseite, nicht der Adapter.",
                    "nicht_gebaut",
                ));
            }
            let neu_start = von.unwrap_or(start);
            let neu_ende = bis.unwrap_or(ende);
            if neu_start < 0.0 || neu_ende > TAKT_MAX || neu_ende - neu_start < 0.001 {
                return Err(ab(
                    format!("Die Kanten ergeben keinen Clip: von Takt {neu_start} bis {neu_ende}."),
                    "ungueltig",
                ));
            }
            let quelle = f(&clip, "quelleStartS") + (neu_start - start) * je_takt;
            if quelle < -1e-6 {
                return Err(ab(
                    "So weit nach links reicht das Material nicht: Vor dem Anfang der Datei \
                     liegt nichts.",
                    "ungueltig",
                ));
            }
            let dauer = f(&clip, "dauerS");
            if dauer > 0.0 && quelle + (neu_ende - neu_start) * je_takt > dauer + 0.01 {
                return Err(ab(
                    format!(
                        "So weit nach rechts reicht das Material nicht: Die Datei ist {} s lang.",
                        runde(dauer, 2)
                    ),
                    "ungueltig",
                ));
            }
            let c = &mut sicht["clips"][index];
            c["startTakt"] = json!(neu_start);
            c["laengeTakte"] = json!(runde6(neu_ende - neu_start));
            c["quelleStartS"] = json!(runde6(quelle.max(0.0)));
            Ok(vec![(clip["spur"].as_u64().unwrap_or(0), neu_start)])
        }
        "clipTeilen" => {
            let index = clip_index(sicht, args, tat)?;
            let bei = takt_arg(args, "beiTakt", tat)?;
            teile(sicht, index, &[bei])
        }
        "clipDoppeln" => {
            let index = clip_index(sicht, args, tat)?;
            let mut kopie = sicht["clips"][index].clone();
            let nach = match zahl(args, "startTakt")? {
                Some(_) => takt_arg(args, "startTakt", tat)?,
                None => runde6(f(&kopie, "startTakt") + f(&kopie, "laengeTakte")),
            };
            if args.get("spur").is_some_and(|w| !w.is_null()) {
                kopie["spur"] = json!(spur_arg(args, sicht, tat)?);
            }
            kopie["id"] = json!(neue_kennung());
            kopie["startTakt"] = json!(nach);
            let spur = kopie["spur"].as_u64().unwrap_or(0);
            if let Some(clips) = sicht["clips"].as_array_mut() {
                clips.push(kopie);
            }
            Ok(vec![(spur, nach)])
        }
        "clipSetzen" => {
            let index = clip_index(sicht, args, tat)?;
            let laenge = f(&sicht["clips"][index], "laengeTakte");
            let mut etwas = false;
            if let Some(name) = text_von(args, "name") {
                sicht["clips"][index]["name"] = json!(bereinige(&name, 80));
                etwas = true;
            }
            for feld in ["einblendTakte", "ausblendTakte"] {
                if let Some(wert) = zahl(args, feld)? {
                    sicht["clips"][index][feld] = json!(runde6(im(feld, wert, 0.0, laenge)?));
                    etwas = true;
                }
            }
            for feld in ["einblendKurve", "ausblendKurve"] {
                if let Some(kurve) = text_von(args, feld) {
                    sicht["clips"][index][feld] = json!(kurve);
                    etwas = true;
                }
            }
            let c = &sicht["clips"][index];
            if f(c, "einblendTakte") + f(c, "ausblendTakte") > laenge + 1e-6 {
                return Err(ab(
                    format!("Beide Blenden zusammen sind länger als der Clip ({laenge} Takte)."),
                    "ungueltig",
                ));
            }
            if !etwas {
                return Err(ab(
                    "clipSetzen braucht name, einblendTakte, ausblendTakte, einblendKurve oder \
                     ausblendKurve. Den Pegel stellt die Tat pegel.",
                    "unvollstaendig",
                ));
            }
            Ok(vec![(c["spur"].as_u64().unwrap_or(0), f(c, "startTakt"))])
        }
        "spurAnlegen" => {
            let anzahl = liste(sicht, "spuren").len();
            if anzahl >= SPUREN_MAX {
                return Err(ab(
                    format!("Die Fläche hat schon {anzahl} Spuren, mehr trägt sie nicht."),
                    "grenze",
                ));
            }
            let name = text_von(args, "name").unwrap_or_else(|| format!("Spur {}", anzahl + 1));
            if let Some(spuren) = sicht["spuren"].as_array_mut() {
                spuren.push(json!({
                    "name": bereinige(&name, 40), "db": 0.0, "pan": 0.0,
                    "stumm": false, "solo": false,
                }));
            }
            Ok(Vec::new())
        }
        "spurSetzen" => {
            let index = spur_arg(args, sicht, tat)?;
            let mut etwas = false;
            if let Some(name) = text_von(args, "name") {
                sicht["spuren"][index]["name"] = json!(bereinige(&name, 40));
                etwas = true;
            }
            for feld in ["stumm", "solo"] {
                if let Some(wert) = bool_arg(args, feld).map_err(|s| ab(s, "ungueltig"))? {
                    sicht["spuren"][index][feld] = json!(wert);
                    etwas = true;
                }
            }
            if let Some(db) = zahl(args, "db")? {
                sicht["spuren"][index]["db"] =
                    json!(agent("db der Spur", db, DB_MIN, SPUR_DB_MAX, "dB")?);
                etwas = true;
            }
            if let Some(pan) = zahl(args, "pan")? {
                sicht["spuren"][index]["pan"] = json!(im("pan", pan, -1.0, 1.0)?);
                etwas = true;
            }
            let mut baender = eq_der_spur(&sicht["spuren"][index]);
            let mut filter = filter_der_spur(&sicht["spuren"][index]);
            let mut kette = false;
            if let Some(eq) = args.get("eq").filter(|e| e.is_object()) {
                for (i, band) in ["tief", "mitte", "hoch"].into_iter().enumerate() {
                    if let Some(wert) = zahl(eq, band)? {
                        baender[i] = agent(
                            &format!("eq.{band}"),
                            wert,
                            0.0,
                            EQ_MAX,
                            "(0,5 ist neutral)",
                        )?;
                        kette = true;
                    }
                }
            }
            if let Some(wert) = zahl(args, "filter")? {
                filter = im("filter", wert, -1.0, 1.0)?;
                kette = true;
            }
            if kette {
                // Die Form der Sicht: drei Bänder als Liste, der Filter als Zahl.
                // Güte und Filterart der Spur bleiben, wie sie stehen.
                let alt = sicht["spuren"][index]["kette"].clone();
                let mut neu = if alt.is_object() { alt } else { json!({}) };
                neu["eq"] = json!(baender);
                neu["filter"] = json!(filter);
                sicht["spuren"][index]["kette"] = neu;
                etwas = true;
            }
            if !etwas {
                return Err(ab(
                    "spurSetzen braucht name, stumm, solo, db, pan, eq oder filter.",
                    "unvollstaendig",
                ));
            }
            Ok(Vec::new())
        }
        "markeSetzen" => {
            let takt = takt_arg(args, "takt", tat)?;
            let name = text_von(args, "name").unwrap_or_default();
            if let Some(marken) = sicht["marken"].as_array_mut() {
                marken.push(json!({ "takt": takt, "name": bereinige(&name, 60) }));
                marken.sort_by(|a, b| f(a, "takt").total_cmp(&f(b, "takt")));
            }
            Ok(Vec::new())
        }
        "tempo" => {
            let bpm = im("bpm", pflicht(args, "bpm", tat)?, 60.0, 200.0)?;
            sicht["tempo"] = json!(bpm);
            // Ohne die Karte gilt das eine Tempo als ihr erster Punkt (merge_cut_v2).
            if let Some(objekt) = sicht.as_object_mut() {
                objekt.remove("tempoKarte");
            }
            Ok(Vec::new())
        }
        "masterDb" => {
            let db = agent(
                "masterDb",
                pflicht(args, "db", tat)?,
                DB_MIN,
                SPUR_DB_MAX,
                "dB",
            )?;
            sicht["masterDb"] = json!(db);
            Ok(Vec::new())
        }
        "clipLoeschen" => {
            let index = clip_index(sicht, args, tat)?;
            if let Some(clips) = sicht["clips"].as_array_mut() {
                clips.remove(index);
            }
            Ok(Vec::new())
        }
        "spurLoeschen" => {
            let index = spur_arg(args, sicht, tat)?;
            if liste(sicht, "spuren").len() <= 1 {
                return Err(ab("Die letzte Spur der Fläche bleibt.", "ungueltig"));
            }
            if let Some(clips) = sicht["clips"].as_array_mut() {
                clips.retain(|c| c["spur"].as_u64() != Some(index as u64));
                for c in clips.iter_mut() {
                    if let Some(n) = c["spur"].as_u64().filter(|n| *n > index as u64) {
                        c["spur"] = json!(n - 1);
                    }
                }
            }
            if let Some(spuren) = sicht["spuren"].as_array_mut() {
                spuren.remove(index);
            }
            Ok(Vec::new())
        }
        "markeLoeschen" => {
            let anzahl = liste(sicht, "marken").len();
            let n = args.get("marke").and_then(Value::as_u64).unwrap_or(0) as usize;
            if n == 0 || n > anzahl {
                return Err(ab(
                    format!(
                        "markeLoeschen braucht marke: 1 bis {anzahl}, gezählt wie in schnitt_lesen."
                    ),
                    "nicht_gefunden",
                ));
            }
            if let Some(marken) = sicht["marken"].as_array_mut() {
                marken.remove(n - 1);
            }
            Ok(Vec::new())
        }
        sonst => Err(ab(
            format!("Die Tat {sonst:?} kennt schnitt_bearbeiten nicht."),
            "ungueltig",
        )),
    }
}

/// Ändert eine Pegelfahrt im kanonischen Dokument: einen Punkt setzen oder
/// löschen, die Fahrt schalten. Gibt, was die Antwort dazu nennt.
fn bahn_aendern(
    bahn: &mut Value,
    tat: &str,
    args: &Value,
    lane_id: &str,
    min: f64,
    max: f64,
) -> Result<Value, Absage> {
    if tat == "automationModus" {
        let mut etwas = false;
        if let Some(an) = bool_arg(args, "an").map_err(|s| ab(s, "ungueltig"))? {
            bahn["enabled"] = json!(an);
            etwas = true;
        }
        if let Some(modus) = text_von(args, "modus") {
            if !["read", "touch", "latch", "write"].contains(&modus.as_str()) {
                return Err(ab("modus ist read, touch, latch oder write.", "ungueltig"));
            }
            bahn["mode"] = json!(modus);
            etwas = true;
        }
        if !etwas {
            return Err(ab(
                "automationModus braucht an oder modus.",
                "unvollstaendig",
            ));
        }
        return Ok(json!({ "an": bahn["enabled"], "modus": bahn["mode"] }));
    }
    let takt = takt_arg(args, "takt", tat)?;
    let tick = (takt * TICKS_JE_TAKT).round() as i64;
    let neu = if tat == "automationPunktLoeschen" {
        None
    } else {
        let wert = agent(
            "wert",
            pflicht(args, "wert", tat)?,
            min,
            max,
            "(Parameterbereich)",
        )?;
        let kurve = text_von(args, "kurve").unwrap_or_else(|| "linear".into());
        if !["linear", "gehalten", "exponentiell"].contains(&kurve.as_str()) {
            return Err(ab(
                "kurve ist linear, gehalten oder exponentiell.",
                "ungueltig",
            ));
        }
        Some(json!({
            "id": format!("mcp:punkt:{lane_id}:{tick}"),
            "at": { "tick": tick, "subTick": 0 },
            "value": wert,
            "curve": kurve,
        }))
    };
    let Some(punkte) = bahn["points"].as_array_mut() else {
        return Err(ab("Die Bahn trägt keine Punktliste.", "abgelehnt"));
    };
    let vorhanden = punkte
        .iter()
        .position(|p| p.pointer("/at/tick").and_then(Value::as_i64) == Some(tick));
    match (neu, vorhanden) {
        (None, None) => {
            return Err(ab(
                format!("Bei Takt {takt} steht kein Punkt dieser Fahrt."),
                "nicht_gefunden",
            ));
        }
        (None, Some(i)) => {
            punkte.remove(i);
        }
        (Some(mut punkt), Some(i)) => {
            // Der Punkt behält seine Kennung: Es ist derselbe, mit neuem Wert.
            if let Some(id) = punkte[i].get("id").filter(|id| !id.is_null()) {
                punkt["id"] = id.clone();
            }
            punkte[i] = punkt;
        }
        (Some(punkt), None) => punkte.push(punkt),
    }
    punkte.sort_by_key(|p| p.pointer("/at/tick").and_then(Value::as_i64).unwrap_or(0));
    Ok(json!({ "punkteDanach": punkte.len(), "takt": takt }))
}

fn automation_bereich(
    effect_id: Option<&str>,
    effect_kind: Option<&str>,
    parameter: &str,
) -> Result<(f64, f64), Absage> {
    match (effect_id, effect_kind, parameter) {
        (Some(_), Some("filter"), "cutoffHz") => Ok((20.0, 20_000.0)),
        (Some(_), Some("filter"), "resonanceQ") => Ok((0.5, 4.0)),
        (Some(_), Some("saturation"), "driveDb") => Ok((0.0, 24.0)),
        (Some(_), Some("compressor"), "thresholdDbfs") => Ok((-60.0, 0.0)),
        (Some(_), Some("compressor"), "ratio") => Ok((1.0, 20.0)),
        (Some(_), Some("compressor"), "attackMs") => Ok((0.1, 200.0)),
        (Some(_), Some("compressor"), "releaseMs") => Ok((1.0, 2_000.0)),
        (Some(_), Some("compressor"), "kneeDb") => Ok((0.0, 24.0)),
        (Some(_), Some("compressor"), "makeupDb") => Ok((-24.0, 24.0)),
        (Some(_), Some("distortionChain"), "splitHz") => Ok((20.0, 300.0)),
        (Some(_), Some("distortionChain"), "bodyDb") => Ok((-60.0, 6.0)),
        (Some(_), Some("distortionChain"), "biteHz") => Ok((20.0, 900.0)),
        (Some(_), Some("distortionChain"), "distortionDb") => Ok((0.0, 40.0)),
        (Some(_), Some("distortionChain"), "hardness") => Ok((0.0, 1.0)),
        (Some(_), Some("distortionChain"), "asymmetry") => Ok((0.0, 0.5)),
        (Some(_), Some("distortionChain"), "toneHz") => Ok((2_000.0, 16_000.0)),
        (Some(_), Some("distortionChain"), "tightness") => Ok((0.0, 1.0)),
        (Some(_), Some("movement"), "rateHz") => Ok((0.02, 10.0)),
        (Some(_), Some("movement"), "depth" | "width") => Ok((0.0, 1.0)),
        (Some(_), Some("movement"), "color") => Ok((-1.0, 1.0)),
        (Some(_), Some("gate"), "depth") => Ok((0.0, 1.0)),
        (Some(_), Some("gate"), "openMs") => Ok((1.0, 20.0)),
        (Some(_), Some("gate"), "closeMs") => Ok((5.0, 200.0)),
        (Some(_), Some("gate"), "gloss") => Ok((0.0, 4.0)),
        (Some(_), _, "mix") => Ok((0.0, 1.0)),
        (Some(_), Some(art), name) if crate::spurtafeln::tafel(art).is_some() => {
            crate::spureffekte::fahrtbereich(art, name)
                .ok_or_else(|| ab(format!("{art} faehrt keinen Regler {name}."), "ungueltig"))
        }
        (Some(_), Some("echo" | "hall"), "damping") => Ok((0.0, 1.0)),
        (Some(_), _, "damping") => Err(ab(
            "damping-Bahnen gibt es nur bei Echo und Hall.",
            "ungueltig",
        )),
        (Some(_), _, _) => Err(ab(
            "Effektbahnen brauchen mix, damping bei Echo/Hall oder passende numerische Klangparameter der Effektart.",
            "ungueltig",
        )),
        (None, _, "spurPegel") => Ok((0.0, 1.0)),
        (None, _, "filter") => Ok((-1.0, 1.0)),
        (None, _, _) => Err(ab(
            "MCP-Bahnen erlauben spurPegel, filter sowie mit effektId passende Effektparameter.",
            "ungueltig",
        )),
    }
}

fn automation_effekt_art<'a>(
    dokument: &'a Value,
    spur_id: &str,
    effekt_id: Option<&str>,
) -> Option<&'a str> {
    let effekt_id = effekt_id?;
    liste(dokument, "tracks")
        .iter()
        .find(|track| track.get("id").and_then(Value::as_str) == Some(spur_id))
        .and_then(|track| track.pointer("/channel/effects"))
        .and_then(Value::as_array)
        .and_then(|effects| effects.iter().find(|effect| effect["id"] == effekt_id))
        .and_then(|effect| effect.get("kind").and_then(Value::as_str))
}

/// Was die Engine nach einem Schreiben der Sicht meldet.
pub struct Geschrieben {
    pub revision: String,
    pub bearbeitung: String,
    pub grund: Option<String>,
    pub rueckgaengig: Value,
    pub gehoben: bool,
}

/// Die gelesene Fläche: die Schnittsicht und ihre Revision.
pub struct Flaeche {
    pub sicht: Value,
    pub revision: String,
}

impl Dienst {
    fn schnitt_absage(&self, projekt: &str, absage: &Absage) -> Value {
        werkzeug_fehler(&absage.0, self.kopf(projekt, None, absage.1))
    }

    fn schnitt_konflikt(&self, projekt: &str, jetzt: &str) -> Value {
        werkzeug_fehler(
            &format!(
                "Abgelehnt: Am Projekt wurde inzwischen gearbeitet. Der Stand ist jetzt \
                 {jetzt:?}, geschrieben wurde nichts. Lies mit schnitt_lesen neu und nimm die \
                 Revision von dort."
            ),
            self.kopf(projekt, Some(jetzt), "konflikt"),
        )
    }

    /// Liest die Schnittsicht des Projekts.
    pub(crate) fn schnitt_sicht(&self, projekt: &str) -> Result<Flaeche, Value> {
        if !name_taugt(projekt) {
            return Err(werkzeug_fehler(
                "Ein Projektname besteht aus Buchstaben, Ziffern, Leerzeichen, _ und - und ist \
                 hoechstens 64 Zeichen lang.",
                self.kopf(projekt, None, "name_verboten"),
            ));
        }
        let pfad = format!("/projekt?name={}", url_kodieren(projekt));
        let antwort = self
            .motor
            .hole(&pfad)
            .map_err(|fehler| self.motor_fehler(projekt, &fehler))?;
        if antwort.status == 404 {
            return Err(werkzeug_fehler(
                &format!(
                    "Es gibt kein Projekt {projekt:?} - schnitt_lesen ohne Namen nennt, welche \
                     es gibt; schnitt_bearbeiten mit der Tat anlegen legt eines an."
                ),
                self.kopf(projekt, None, "nicht_gefunden"),
            ));
        }
        if antwort.status != 200 {
            return Err(werkzeug_fehler(
                &format!(
                    "Die Engine lehnt das Lesen ab (Status {}): {}",
                    antwort.status,
                    bereinige(&antwort.rumpf, 300)
                ),
                self.kopf(projekt, None, "abgelehnt"),
            ));
        }
        let Some(revision) = antwort.revision.clone() else {
            return Err(werkzeug_fehler(
                "Die Engine nennt keine Revision.",
                self.kopf(projekt, None, "abgelehnt"),
            ));
        };
        let mut sicht = antwort.wert();
        normalisiere(&mut sicht);
        Ok(Flaeche { sicht, revision })
    }

    /// Hebt ein Projekt im Altformat ins kanonische Format: gelesen und
    /// unverändert zurückgeschrieben. Gibt die neue Revision.
    fn schnitt_heben(&self, projekt: &str, erwartet: &str) -> Result<String, Value> {
        let (dokument, revision) = self.kanonisch(projekt)?;
        if revision != erwartet {
            return Err(self.schnitt_konflikt(projekt, &revision));
        }
        let pfad = format!(
            "/projekt?name={}&format=kanonisch&erwartet={}&sitzung={}",
            url_kodieren(projekt),
            url_kodieren(erwartet),
            self.sitzung
        );
        let antwort = self
            .motor
            .setze(&pfad, &dokument.to_string())
            .map_err(|fehler| self.motor_fehler(projekt, &fehler))?;
        let inhalt = antwort.wert();
        match antwort.status {
            200 => Ok(inhalt
                .get("revision")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()),
            409 => Err(self.schnitt_konflikt(
                projekt,
                inhalt.get("revision").and_then(Value::as_str).unwrap_or(""),
            )),
            status => Err(werkzeug_fehler(
                &format!(
                    "Das Projekt liess sich nicht ins kanonische Format heben (Status {status}): {}",
                    bereinige(&antwort.rumpf, 300)
                ),
                self.kopf(projekt, None, "abgelehnt"),
            )),
        }
    }

    /// Schreibt die Sicht zurück — als ein Schritt des Bearbeitungsdienstes.
    pub(crate) fn schnitt_sicht_schreiben(
        &self,
        projekt: &str,
        sicht: &Value,
        erwartet: &str,
    ) -> Result<Geschrieben, Value> {
        let rumpf = sicht.to_string();
        let name = url_kodieren(projekt);
        let trocken = self
            .motor
            .setze(
                &format!("/projekt?name={name}&trocken=1&sitzung={}", self.sitzung),
                &rumpf,
            )
            .map_err(|fehler| self.motor_fehler(projekt, &fehler))?;
        if trocken.status != 200 {
            return Err(werkzeug_fehler(
                &format!(
                    "Die Engine nimmt diese Fläche nicht an (Status {}): {}",
                    trocken.status,
                    bereinige(&trocken.rumpf, 300)
                ),
                self.kopf(projekt, None, "abgelehnt"),
            ));
        }
        let vorab = trocken.wert();
        let altformat = vorab.get("bearbeitung").and_then(Value::as_str) == Some("unbekannt")
            && vorab
                .get("bearbeitungGrund")
                .and_then(Value::as_str)
                .is_some_and(|g| g.contains("Altformat"));
        let mut erwartet = erwartet.to_string();
        if altformat {
            erwartet = self.schnitt_heben(projekt, &erwartet)?;
        }
        let antwort = self
            .motor
            .setze(
                &format!(
                    "/projekt?name={name}&erwartet={}&sitzung={}",
                    url_kodieren(&erwartet),
                    self.sitzung
                ),
                &rumpf,
            )
            .map_err(|fehler| self.motor_fehler(projekt, &fehler))?;
        let inhalt = antwort.wert();
        match antwort.status {
            200 => Ok(Geschrieben {
                revision: inhalt
                    .get("revision")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                bearbeitung: inhalt
                    .get("bearbeitung")
                    .and_then(Value::as_str)
                    .unwrap_or("unbekannt")
                    .to_string(),
                grund: inhalt
                    .get("bearbeitungGrund")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                rueckgaengig: inhalt.get("rueckgaengig").cloned().unwrap_or(Value::Null),
                gehoben: altformat,
            }),
            404 => Err(werkzeug_fehler(
                &format!("Es gibt kein Projekt {projekt:?}."),
                self.kopf(projekt, None, "nicht_gefunden"),
            )),
            409 => Err(self.schnitt_konflikt(
                projekt,
                inhalt.get("revision").and_then(Value::as_str).unwrap_or(""),
            )),
            status => Err(werkzeug_fehler(
                &format!(
                    "Die Engine lehnt ab (Status {status}): {}",
                    bereinige(&antwort.rumpf, 300)
                ),
                self.kopf(projekt, None, "abgelehnt"),
            )),
        }
    }

    /// Die Antwort auf eine geschriebene Tat.
    fn schnitt_quittung(&self, projekt: &str, g: &Geschrieben, tat: &str, mehr: Value) -> Value {
        let mut wert = json!({
            "tat": tat,
            "bearbeitung": g.bearbeitung,
            "rueckgaengigMoeglich": g.bearbeitung == "gemerkt",
            "rueckgaengig": g.rueckgaengig,
        });
        if let Some(grund) = &g.grund {
            wert["bearbeitungGrund"] = json!(grund);
        }
        if g.gehoben {
            wert["kanonischGemacht"] = json!(true);
        }
        if let (Some(ziel), Some(quelle)) = (wert.as_object_mut(), mehr.as_object()) {
            for (schluessel, inhalt) in quelle {
                ziel.insert(schluessel.clone(), inhalt.clone());
            }
        }
        self.werkzeug_ok(projekt, Some(&g.revision), "geschrieben", wert)
    }

    /// Eine Tat, die die Engine selbst rechnet (`format=bearbeitung`,
    /// `automation`, `freeze`, `kanonisch`).
    fn schnitt_dienst_tat(
        &self,
        projekt: &str,
        format: &str,
        erwartet: &str,
        rumpf: &Value,
        tat: &str,
    ) -> Value {
        let pfad = format!(
            "/projekt?name={}&format={format}&erwartet={}&sitzung={}",
            url_kodieren(projekt),
            url_kodieren(erwartet),
            self.sitzung
        );
        let antwort = match self.motor.setze(&pfad, &rumpf.to_string()) {
            Ok(antwort) => antwort,
            Err(fehler) => return self.motor_fehler(projekt, &fehler),
        };
        let inhalt = antwort.wert();
        match antwort.status {
            200 => {
                let bearbeitung = inhalt.get("bearbeitung").and_then(Value::as_str).unwrap_or(
                    if tat == "wiederholen" {
                        "gemerkt"
                    } else {
                        "unbekannt"
                    },
                );
                let mut wert = json!({
                    "tat": tat,
                    "bearbeitung": bearbeitung,
                    "rueckgaengigMoeglich": bearbeitung == "gemerkt",
                });
                for feld in [
                    "plan",
                    "hinweis",
                    "clip",
                    "quelle",
                    "phase",
                    "frames",
                    "framesGesamt",
                    "meldung",
                    "ergebnis",
                    "schritt",
                    "rueckgaengig",
                    "wiederholen",
                    "bearbeitungGrund",
                    "punkte",
                    "modus",
                    "geschrieben",
                    "datei",
                    "dauerS",
                    "ziel",
                    "clipIds",
                    "clipsEntfernt",
                    "spurIds",
                    "spurenEntfernt",
                    "markenIds",
                    "markenEntfernt",
                    "effektId",
                    "effektIds",
                    "effekteEntfernt",
                    "effekteGeaendert",
                    "aenderteIds",
                ] {
                    if let Some(w) = inhalt.get(feld).filter(|w| !w.is_null()) {
                        wert[feld] = w.clone();
                    }
                }
                self.werkzeug_ok(
                    projekt,
                    inhalt.get("revision").and_then(Value::as_str),
                    match tat {
                        "ableitungPlanen" => "geplant",
                        "ableitungStatus" | "ableitungAbbrechen" => "beobachtet",
                        _ => "geschrieben",
                    },
                    wert,
                )
            }
            404 => werkzeug_fehler(
                &format!("Es gibt kein Projekt {projekt:?}."),
                self.kopf(projekt, None, "nicht_gefunden"),
            ),
            409 => match inhalt.get("revision").and_then(Value::as_str) {
                Some(jetzt) => self.schnitt_konflikt(projekt, jetzt),
                None => werkzeug_fehler(
                    &format!(
                        "Abgelehnt: Ein Objekt dieser Tat wurde inzwischen verändert, \
                         geschrieben wurde nichts: {}",
                        bereinige(&antwort.rumpf, 300)
                    ),
                    self.kopf(projekt, None, "konflikt"),
                ),
            },
            status => werkzeug_fehler(
                &format!(
                    "Die Engine lehnt {tat} ab (Status {status}): {}",
                    bereinige(&antwort.rumpf, 300)
                ),
                self.kopf(projekt, None, "abgelehnt"),
            ),
        }
    }

    // ── schnitt_lesen ─────────────────────────────────────────────────────

    pub(crate) fn schnitt_lesen(&self, args: &Value) -> Value {
        let kopf = self
            .leitung
            .bild()
            .ok()
            .map(|bild| crate::auge::schnitt_bild(&bild));
        let Some(projekt) = text_von(args, "projekt") else {
            let namen: Vec<Value> = match self.motor.hole("/projekte") {
                Ok(antwort) if antwort.status == 200 => liste(&antwort.wert(), "projekte")
                    .iter()
                    .filter_map(|p| p.get("name").cloned())
                    .take(40)
                    .collect(),
                Ok(_) => Vec::new(),
                Err(fehler) => return self.motor_fehler("", &fehler),
            };
            return self.werkzeug_ok(
                "",
                None,
                "ok",
                json!({
                    "abspielkopf": kopf,
                    "geladenVonDir": self.schnitt_eigene_flaeche(),
                    "projekte": namen,
                }),
            );
        };
        match text_von(args, "bereich").as_deref() {
            None | Some("uebersicht") => self.schnitt_uebersicht(&projekt, args, kopf, true),
            Some("clips") => self.schnitt_uebersicht(&projekt, args, kopf, false),
            Some("automation") => self.schnitt_automation_lesen(&projekt),
            Some("verlauf") => self.schnitt_verlauf_lesen(&projekt),
            Some(sonst) => werkzeug_fehler(
                &format!(
                    "Den Bereich {sonst:?} kennt schnitt_lesen nicht: uebersicht, clips, \
                     automation oder verlauf."
                ),
                self.kopf(&projekt, None, "ungueltig"),
            ),
        }
    }

    fn schnitt_uebersicht(
        &self,
        projekt: &str,
        args: &Value,
        kopf: Option<Value>,
        ganz: bool,
    ) -> Value {
        let flaeche = match self.schnitt_sicht(projekt) {
            Ok(flaeche) => flaeche,
            Err(fehler) => return fehler,
        };
        let sicht = &flaeche.sicht;
        let (kanonisches_dokument, kanonische_revision) = match self.kanonisch(projekt) {
            Ok(wert) => wert,
            Err(fehler) => return fehler,
        };
        if kanonische_revision != flaeche.revision {
            return self.schnitt_konflikt(projekt, &kanonische_revision);
        }
        let ids = audio_spuren(&kanonisches_dokument);
        let kanonische_spuren: Vec<&Value> = ids
            .iter()
            .filter_map(|id| {
                liste(&kanonisches_dokument, "tracks")
                    .iter()
                    .find(|t| t["id"] == id.as_str())
            })
            .collect();
        let alle = liste(sicht, "clips");
        let nur_spur = args.get("spur").and_then(Value::as_u64);
        let gewaehlt: Vec<&Value> = alle
            .iter()
            .filter(|c| nur_spur.is_none_or(|n| c["spur"].as_u64().map(|s| s + 1) == Some(n)))
            .collect();
        let ab_index = args.get("ab").and_then(Value::as_u64).unwrap_or(0) as usize;
        let max = args
            .get("max")
            .and_then(Value::as_u64)
            .map_or(CLIPS_VORGABE, |m| (m as usize).clamp(1, CLIPS_MAX));
        let mut sortiert = gewaehlt.clone();
        sortiert.sort_by(|a, b| {
            (a["spur"].as_u64(), f(a, "startTakt"))
                .partial_cmp(&(b["spur"].as_u64(), f(b, "startTakt")))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let gezeigt: Vec<Value> = sortiert
            .iter()
            .skip(ab_index)
            .take(max)
            .map(|c| clip_kurz(c))
            .collect();
        let mut wert = json!({
            "clipsGesamt": gewaehlt.len(),
            "ab": ab_index,
            "clips": gezeigt,
            "gekuerzt": ab_index + gezeigt.len() < gewaehlt.len(),
        });
        if ganz {
            if kanonische_spuren.len() != liste(sicht, "spuren").len() {
                return self.schnitt_konflikt(projekt, &kanonische_revision);
            }
            let spuren: Vec<Value> = liste(sicht, "spuren")
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let n = alle
                        .iter()
                        .filter(|c| c["spur"].as_u64() == Some(i as u64))
                        .count();
                    spur_kurz(s, i, n, kanonische_spuren[i])
                })
                .collect();
            let abschnitte: Vec<Value> = liste(sicht, "gruppen")
                .iter()
                .take(40)
                .map(|g| {
                    let mut e = json!({
                        "clip": g.get("id"),
                        "name": g.get("name").and_then(Value::as_str).map(|n| bereinige(n, 40)),
                        "spur": g["spur"].as_u64().map(|n| n + 1),
                        "startTakt": runde(f(g, "startTakt"), 4),
                        "laengeTakte": runde(f(g, "laengeTakte"), 4),
                        "innereClips": g.get("innereClips"),
                    });
                    if g["verknuepft"] == true {
                        e["verknuepft"] = json!(true);
                    }
                    e
                })
                .collect();
            let marken: Vec<Value> = liste(sicht, "marken")
                .iter()
                .take(60)
                .enumerate()
                .map(|(i, m)| {
                    json!({
                        "marke": i + 1,
                        "takt": runde(f(m, "takt"), 4),
                        "name": m.get("name").and_then(Value::as_str).map(|n| bereinige(n, 40)),
                    })
                })
                .collect();
            let ende = alle
                .iter()
                .chain(liste(sicht, "gruppen").iter())
                .map(|c| f(c, "startTakt") + f(c, "laengeTakte"))
                .fold(0.0_f64, f64::max);
            wert["tempoBpm"] = json!(tempo_von(sicht));
            wert["laengeTakte"] = json!(runde(ende, 4));
            wert["laengeS"] = json!(runde(ende * sek_je_takt(sicht), 2));
            if f(sicht, "masterDb") != 0.0 {
                wert["masterDb"] = json!(runde(f(sicht, "masterDb"), 2));
            }
            wert["spuren"] = Value::Array(spuren);
            if !abschnitte.is_empty() {
                wert["abschnitte"] = Value::Array(abschnitte);
            }
            if !marken.is_empty() {
                wert["marken"] = Value::Array(marken);
            }
            if !liste(sicht, "regionen").is_empty() {
                wert["regionen"] =
                    Value::Array(liste(sicht, "regionen").iter().take(20).cloned().collect());
            }
            if !liste(sicht, "eingefroren").is_empty() {
                wert["eingefroreneOriginale"] = json!(liste(sicht, "eingefroren").len());
            }
            if let Some(kopf) = kopf {
                wert["abspielkopf"] = kopf;
            }
            let eigene = self.schnitt_eigene_flaeche();
            if !eigene.is_null() {
                wert["geladenVonDir"] = eigene;
            }
        }
        self.werkzeug_ok(projekt, Some(&flaeche.revision), "ok", wert)
    }

    fn schnitt_automation_lesen(&self, projekt: &str) -> Value {
        let (dokument, revision) = match self.kanonisch(projekt) {
            Ok(beides) => beides,
            Err(fehler) => return fehler,
        };
        let spuren = audio_spuren(&dokument);
        let bahnen: Vec<Value> = liste(&dokument, "automation")
            .iter()
            .take(64)
            .map(|bahn| {
                let ziel = bahn.get("targetId").and_then(Value::as_str).unwrap_or("");
                let alle = liste(bahn, "points");
                let punkte: Vec<Value> = alle
                    .iter()
                    .take(PUNKTE_MAX)
                    .map(|p| {
                        let tick = p.pointer("/at/tick").and_then(Value::as_f64).unwrap_or(0.0);
                        json!({
                            "takt": runde(tick / TICKS_JE_TAKT, 4),
                            "wert": p.get("value"),
                            "kurve": p.get("curve"),
                        })
                    })
                    .collect();
                json!({
                    "bahn": bahn.get("id"),
                    "spur": spuren.iter().position(|id| id == ziel).map(|i| i + 1),
                    "spurId": if ziel.is_empty() { Value::Null } else { json!(ziel) },
                    "effektId": bahn.get("effectId"),
                    "parameter": bahn.get("parameter"),
                    "an": bahn.get("enabled"),
                    "modus": bahn.get("mode"),
                    "rhythmus": bahn.get("rhythmus"),
                    "punkteGesamt": alle.len(),
                    "punkte": punkte,
                    "gekuerzt": alle.len() > PUNKTE_MAX,
                })
            })
            .collect();
        self.werkzeug_ok(projekt, Some(&revision), "ok", json!({ "bahnen": bahnen }))
    }

    fn schnitt_verlauf_lesen(&self, projekt: &str) -> Value {
        if !name_taugt(projekt) {
            return werkzeug_fehler(
                "Ein Projektname besteht aus Buchstaben, Ziffern, Leerzeichen, _ und -.",
                self.kopf(projekt, None, "name_verboten"),
            );
        }
        let pfad = format!(
            "/projekt?name={}&format=bearbeitung&sitzung={}",
            url_kodieren(projekt),
            self.sitzung
        );
        let antwort = match self.motor.hole(&pfad) {
            Ok(antwort) => antwort,
            Err(fehler) => return self.motor_fehler(projekt, &fehler),
        };
        if antwort.status != 200 {
            return werkzeug_fehler(
                &format!(
                    "Der Verlauf von {projekt:?} ist nicht zu lesen (Status {}).",
                    antwort.status
                ),
                self.kopf(
                    projekt,
                    None,
                    if antwort.status == 404 {
                        "nicht_gefunden"
                    } else {
                        "abgelehnt"
                    },
                ),
            );
        }
        let inhalt = antwort.wert();
        let alle = liste(&inhalt, "verlauf");
        let ab_index = alle.len().saturating_sub(12);
        self.werkzeug_ok(
            projekt,
            inhalt.get("revision").and_then(Value::as_str),
            "ok",
            json!({
                "rueckgaengig": inhalt.get("rueckgaengig"),
                "wiederholen": inhalt.get("wiederholen"),
                "naechsterRueckweg": inhalt.get("marke"),
                "naechsterVorweg": inhalt.get("markeVor"),
                "verlauf": alle[ab_index..],
                "gekuerzt": ab_index > 0,
            }),
        )
    }

    // ── schnitt_bearbeiten ────────────────────────────────────────────────

    pub(crate) fn schnitt_bearbeiten(&self, args: &Value) -> Value {
        self.schnitt_bearbeiten_mit(args, false)
    }

    pub(crate) fn schnitt_bearbeiten_mit(&self, args: &Value, gefragt: bool) -> Value {
        let (Some(projekt), Some(tat)) = (text_von(args, "projekt"), text_von(args, "tat")) else {
            return werkzeug_fehler(
                "schnitt_bearbeiten braucht projekt und tat.",
                self.kopf("", None, "unvollstaendig"),
            );
        };
        if !name_taugt(&projekt) {
            return werkzeug_fehler(
                "Ein Projektname besteht aus Buchstaben, Ziffern, Leerzeichen, _ und -.",
                self.kopf(&projekt, None, "name_verboten"),
            );
        }
        if tat == "anlegen" {
            return self.schnitt_anlegen(&projekt, args);
        }
        if LOESCH_TATEN.contains(&tat.as_str()) && !gefragt {
            return werkzeug_fehler(
                &format!(
                    "{tat} nimmt Arbeit des Menschen weg und geht nur über das Werkzeug \
                     ueberschreiben (aktion {tat}, dieselben Felder): Dort wird er gefragt."
                ),
                self.mit_kopf(
                    &projekt,
                    None,
                    "nur_ueberschreiben",
                    json!({ "werkzeug": "ueberschreiben", "aktion": tat }),
                ),
            );
        }
        let Some(erwartet) = text_von(args, "erwartet") else {
            return werkzeug_fehler(
                &format!(
                    "{tat} braucht erwartet: die Revision, auf die geschrieben wird. \
                     schnitt_lesen nennt sie."
                ),
                self.kopf(&projekt, None, "unvollstaendig"),
            );
        };
        let wort = engine_wort(&tat);
        // Die Engine rechnet die Absicht und vergibt nur fuer neue Objekte neue IDs.
        if kanonische_taten::ist_tat(&tat) {
            return self.schnitt_kanonische_tat(&projekt, &erwartet, &tat, args);
        }
        if DIENST_TATEN.contains(&wort) {
            return self.schnitt_engine_tat(&projekt, &erwartet, &tat, wort, args);
        }
        if AUTOMATION_TATEN.contains(&tat.as_str()) {
            return self.schnitt_automation(&projekt, &erwartet, &tat, args);
        }
        if tat == "einfrieren" || tat == "auftauen" {
            return self.schnitt_freeze(&projekt, &erwartet, &tat, args);
        }
        if !SICHT_TATEN.contains(&tat.as_str()) && !LOESCH_TATEN.contains(&tat.as_str()) {
            return werkzeug_fehler(
                &format!("Die Tat {tat:?} kennt schnitt_bearbeiten nicht."),
                self.kopf(&projekt, None, "ungueltig"),
            );
        }
        let mut flaeche = match self.schnitt_sicht(&projekt) {
            Ok(flaeche) => flaeche,
            Err(fehler) => return fehler,
        };
        // Die Engine prüfte es beim Schreiben ohnehin; hier steht es, bevor aus einem
        // alten Bild eine neue Fläche wird.
        if flaeche.revision != erwartet {
            return self.schnitt_konflikt(&projekt, &flaeche.revision);
        }
        let stellen = if tat == "slicesTeilen" {
            self.schnitt_slices_teilen(&mut flaeche.sicht, args)
        } else {
            sicht_tat(&mut flaeche.sicht, &tat, args)
        };
        let stellen = match stellen {
            Ok(stellen) => stellen,
            Err(absage) => return self.schnitt_absage(&projekt, &absage),
        };
        let geschrieben = match self.schnitt_sicht_schreiben(&projekt, &flaeche.sicht, &erwartet) {
            Ok(geschrieben) => geschrieben,
            Err(fehler) => return fehler,
        };
        // Die Engine vergibt beim Zusammenführen eigene Kennungen: neu lesen und
        // die betroffenen Clips an ihrer Stelle nennen.
        let mut mehr = json!({});
        if !stellen.is_empty()
            && let Ok(danach) = self.schnitt_sicht(&projekt)
        {
            let clips: Vec<Value> = liste(&danach.sicht, "clips")
                .iter()
                .filter(|c| {
                    stellen.iter().any(|(spur, start)| {
                        c["spur"].as_u64() == Some(*spur)
                            && (f(c, "startTakt") - start).abs() < 1e-4
                    })
                })
                .take(CLIPS_VORGABE)
                .map(clip_kurz)
                .collect();
            mehr["teile"] = json!(stellen.len());
            mehr["clips"] = Value::Array(clips);
        }
        if tat == "spurAnlegen" {
            mehr["spur"] = json!(liste(&flaeche.sicht, "spuren").len());
        }
        self.schnitt_quittung(&projekt, &geschrieben, &tat, mehr)
    }

    /// `slicesTeilen`: holt die Einsätze der Quelle und teilt den Clip an allen,
    /// die in seinem Ausschnitt liegen — ein Schritt.
    fn schnitt_slices_teilen(
        &self,
        sicht: &mut Value,
        args: &Value,
    ) -> Result<Vec<(u64, f64)>, Absage> {
        let index = clip_index(sicht, args, "slicesTeilen")?;
        let clip = sicht["clips"][index].clone();
        let Some(datei) = clip.get("pfad").and_then(Value::as_str) else {
            return Err(ab("Der Clip nennt keine Datei.", "ungueltig"));
        };
        let mut pfad = format!("/schnitt-slices?pfad={}", url_kodieren(datei));
        if let Some(wert) = zahl(args, "empfindlichkeit")? {
            pfad.push_str(&format!(
                "&empfindlichkeit={}",
                im("empfindlichkeit", wert, 0.0, 1.0)?
            ));
        }
        if let Some(wert) = zahl(args, "abstandS")? {
            pfad.push_str(&format!("&abstand_s={}", im("abstandS", wert, 0.01, 10.0)?));
        }
        let antwort = self
            .motor
            .hole(&pfad)
            .map_err(|fehler| ab(crate::fehler_satz(&fehler), "engine_weg"))?;
        if antwort.status != 200 {
            return Err(ab(
                format!(
                    "Die Engine findet in {datei:?} keine Einsätze (Status {}): {}",
                    antwort.status,
                    bereinige(&antwort.rumpf, 200)
                ),
                "abgelehnt",
            ));
        }
        let je_takt = sek_je_takt(sicht);
        let start = f(&clip, "startTakt");
        let quelle = f(&clip, "quelleStartS");
        let stellen: Vec<f64> = liste(&antwort.wert(), "einsaetze")
            .iter()
            .filter_map(Value::as_f64)
            .map(|sekunde| start + (sekunde - quelle) / je_takt)
            .collect();
        teile(sicht, index, &stellen)
    }

    fn schnitt_anlegen(&self, projekt: &str, args: &Value) -> Value {
        let bpm = match zahl(args, "bpm").and_then(|b| im("bpm", b.unwrap_or(120.0), 60.0, 200.0)) {
            Ok(bpm) => bpm,
            Err(absage) => return self.schnitt_absage(projekt, &absage),
        };
        let spuren = args.get("spuren").and_then(Value::as_u64).unwrap_or(2);
        if !(1..=16).contains(&spuren) {
            return werkzeug_fehler(
                "anlegen: spuren ist eine ganze Zahl von 1 bis 16.",
                self.kopf(projekt, None, "ungueltig"),
            );
        }
        let liste_spuren: Vec<Value> = (1..=spuren)
            .map(|i| {
                json!({ "name": format!("Spur {i}"), "db": 0.0, "pan": 0.0, "stumm": false, "solo": false })
            })
            .collect();
        let sicht = json!({
            "v": 2, "tempo": bpm, "masterDb": 0.0,
            "spuren": liste_spuren, "clips": [], "marken": [],
        });
        let pfad = format!(
            "/projekt?name={}&erwartet=neu&sitzung={}",
            url_kodieren(projekt),
            self.sitzung
        );
        let antwort = match self.motor.setze(&pfad, &sicht.to_string()) {
            Ok(antwort) => antwort,
            Err(fehler) => return self.motor_fehler(projekt, &fehler),
        };
        let inhalt = antwort.wert();
        match antwort.status {
            200 => {}
            409 => {
                return werkzeug_fehler(
                    &format!(
                        "Das Projekt {projekt:?} gibt es schon - anlegen ersetzt keines. Nimm \
                         einen anderen Namen oder arbeite mit schnitt_lesen daran weiter."
                    ),
                    self.kopf(
                        projekt,
                        inhalt.get("revision").and_then(Value::as_str),
                        "projekt_vorhanden",
                    ),
                );
            }
            status => {
                return werkzeug_fehler(
                    &format!(
                        "Die Engine legt das Projekt nicht an (Status {status}): {}",
                        bereinige(&antwort.rumpf, 300)
                    ),
                    self.kopf(projekt, None, "abgelehnt"),
                );
            }
        }
        let erste = inhalt
            .get("revision")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        // Gleich ins kanonische Format: Erst dort hat das Projekt einen Verlauf.
        let (revision, kanonisch) = match self.schnitt_heben(projekt, &erste) {
            Ok(revision) => (revision, true),
            Err(_) => (erste, false),
        };
        self.werkzeug_ok(
            projekt,
            Some(&revision),
            "angelegt",
            json!({ "tat": "anlegen", "tempoBpm": bpm, "spuren": spuren, "kanonisch": kanonisch }),
        )
    }

    /// Pegel, Polarität, Zeitlage, Tonhöhe, Abschnitte, der Schritt nach vorn:
    /// Die Engine rechnet, der Adapter prüft die Grenze und reicht durch.
    fn schnitt_engine_tat(
        &self,
        projekt: &str,
        erwartet: &str,
        tat: &str,
        wort: &str,
        args: &Value,
    ) -> Value {
        let mut rumpf = Map::new();
        if let Some(objekt) = args.as_object() {
            for (schluessel, wert) in objekt {
                if !["projekt", "erwartet", "tat", "db"].contains(&schluessel.as_str())
                    && !wert.is_null()
                {
                    rumpf.insert(schluessel.clone(), wert.clone());
                }
            }
        }
        rumpf.insert("tat".into(), json!(wort));
        if wort == "pegel" {
            // `db` ist das Wort dieses Werkzeugs, `gainDb` das der Engine.
            let ziel = match zahl(args, "db").and_then(|db| match db {
                Some(db) => agent("db", db, DB_MIN, CLIP_DB_MAX, "dB").map(Some),
                None => Ok(None),
            }) {
                Ok(ziel) => ziel,
                Err(absage) => return self.schnitt_absage(projekt, &absage),
            };
            match (ziel, zahl(args, "aenderungDb")) {
                (Some(db), _) => {
                    rumpf.insert("gainDb".into(), json!(db));
                    rumpf.remove("aenderungDb");
                }
                (None, Ok(Some(aenderung))) => {
                    // Die Änderung trifft den Pegel, der jetzt gilt: Die Grenze
                    // wird am Ergebnis geprüft, nicht an der Änderung.
                    let heute = match self.schnitt_sicht(projekt) {
                        Ok(flaeche) => text_von(args, "clip").and_then(|id| {
                            liste(&flaeche.sicht, "clips")
                                .iter()
                                .find(|c| c.get("id").and_then(Value::as_str) == Some(id.as_str()))
                                .map(|c| f(c, "db"))
                        }),
                        Err(fehler) => return fehler,
                    };
                    let Some(heute) = heute else {
                        return werkzeug_fehler(
                            "pegel braucht clip: die Kennung aus schnitt_lesen.",
                            self.kopf(projekt, None, "nicht_gefunden"),
                        );
                    };
                    if let Err(absage) = agent(
                        "der Pegel nach der Änderung",
                        heute + aenderung,
                        DB_MIN,
                        CLIP_DB_MAX,
                        "dB",
                    ) {
                        return self.schnitt_absage(projekt, &absage);
                    }
                }
                (None, Ok(None)) => {
                    return werkzeug_fehler(
                        "pegel braucht db (Zielwert) oder aenderungDb.",
                        self.kopf(projekt, None, "unvollstaendig"),
                    );
                }
                (None, Err(absage)) => return self.schnitt_absage(projekt, &absage),
            }
        }
        self.schnitt_dienst_tat(projekt, "bearbeitung", erwartet, &Value::Object(rumpf), tat)
    }

    /// Punkt- und Rhythmusbahnen im kanonischen Dokument, als CAS-Schritt.
    fn schnitt_automation(&self, projekt: &str, erwartet: &str, tat: &str, args: &Value) -> Value {
        if tat == "automationRhythmus" {
            let (mut dokument, revision) = match self.kanonisch(projekt) {
                Ok(beides) => beides,
                Err(fehler) => return fehler,
            };
            if revision != erwartet {
                return self.schnitt_konflikt(projekt, &revision);
            }
            let (Some(bahn), Some(spur), Some(parameter)) = (
                text_von(args, "bahn"),
                text_von(args, "spurId"),
                text_von(args, "parameter"),
            ) else {
                return werkzeug_fehler(
                    "automationRhythmus braucht bahn, spurId und parameter aus derselben Revision.",
                    self.kopf(projekt, Some(&revision), "unvollstaendig"),
                );
            };
            if !audio_spuren(&dokument).contains(&spur) {
                return werkzeug_fehler(
                    "spurId muss eine Root-Audiospur dieser Revision sein.",
                    self.kopf(projekt, Some(&revision), "nicht_gefunden"),
                );
            }
            let effekt = text_von(args, "effektId");
            let art = automation_effekt_art(&dokument, &spur, effekt.as_deref());
            if automation_bereich(effekt.as_deref(), art, &parameter).is_err() {
                return werkzeug_fehler(
                    "automationRhythmus braucht einen unterstützten Parameter und ein passendes Effektziel.",
                    self.kopf(projekt, Some(&revision), "ungueltig"),
                );
            }
            let Some(lane) = liste(&dokument, "automation")
                .iter()
                .position(|lane| lane.get("id").and_then(Value::as_str) == Some(bahn.as_str()))
            else {
                return werkzeug_fehler(
                    "Diese Bahn-ID ist im gelesenen Projekt nicht vorhanden.",
                    self.kopf(projekt, Some(&revision), "nicht_gefunden"),
                );
            };
            let ziel = &dokument["automation"][lane];
            if ziel.get("targetId").and_then(Value::as_str) != Some(spur.as_str())
                || ziel.get("effectId").and_then(Value::as_str) != effekt.as_deref()
                || ziel.get("parameter").and_then(Value::as_str) != Some(parameter.as_str())
            {
                return werkzeug_fehler(
                    "bahn passt nicht zu spurId, effektId und parameter.",
                    self.kopf(projekt, Some(&revision), "zielkonflikt"),
                );
            }
            let rhythmus = match args.get("rhythmus") {
                None => {
                    return werkzeug_fehler(
                        "automationRhythmus braucht rhythmus; null entfernt die Ergänzung.",
                        self.kopf(projekt, Some(&revision), "unvollstaendig"),
                    );
                }
                Some(Value::Null) => Value::Null,
                Some(wert) => match serde_json::from_value::<RhythmusDescriptor>(wert.clone()) {
                    Ok(mut rhythmus)
                        if (0.25..=256.0).contains(&rhythmus.periode.viertelnoten())
                            && rhythmus.tiefe.is_finite()
                            && (0.0..=1.0).contains(&rhythmus.tiefe)
                            && rhythmus.phase.is_finite()
                            && (0.0..=1.0).contains(&rhythmus.phase) =>
                    {
                        if rhythmus.phase == 1.0 {
                            rhythmus.phase = 0.0;
                        }
                        json!(rhythmus)
                    }
                    Ok(_) => {
                        return werkzeug_fehler(
                            "Rhythmus braucht Periode 1/4 bis 256 Viertelnoten, Tiefe 0 bis 1 und Phase unter 1.",
                            self.kopf(projekt, Some(&revision), "grenze"),
                        );
                    }
                    Err(fehler) => {
                        return werkzeug_fehler(
                            &format!("Ungültiger Rhythmusdescriptor: {fehler}"),
                            self.kopf(projekt, Some(&revision), "grenze"),
                        );
                    }
                },
            };
            dokument["automation"][lane]["rhythmus"] = rhythmus.clone();
            let antwort = self.schnitt_dienst_tat(projekt, "kanonisch", erwartet, &dokument, tat);
            if antwort["isError"] != false {
                return antwort;
            }
            let mut struktur = antwort["structuredContent"].clone();
            if let Some(ziel) = struktur.as_object_mut() {
                ziel.insert("bahn".into(), json!(bahn));
                ziel.insert("spurId".into(), json!(spur));
                ziel.insert("effektId".into(), json!(effekt));
                ziel.insert("parameter".into(), json!(parameter));
                ziel.insert("rhythmus".into(), rhythmus);
            }
            return crate::werkzeug_ergebnis(struktur);
        }
        if tat == "automationFahrt" {
            let Some(bahn) = text_von(args, "bahn") else {
                return werkzeug_fehler(
                    "automationFahrt braucht bahn: die Kennung aus schnitt_lesen mit bereich automation.",
                    self.kopf(projekt, None, "unvollstaendig"),
                );
            };
            let (dokument, revision) = match self.kanonisch(projekt) {
                Ok(beides) => beides,
                Err(fehler) => return fehler,
            };
            if revision != erwartet {
                return self.schnitt_konflikt(projekt, &revision);
            }
            let Some(lane) = liste(&dokument, "automation")
                .iter()
                .find(|lane| lane.get("id").and_then(Value::as_str) == Some(bahn.as_str()))
            else {
                return werkzeug_fehler(
                    "Diese Bahn-ID ist im gelesenen Projekt nicht vorhanden.",
                    self.kopf(projekt, Some(&revision), "nicht_gefunden"),
                );
            };
            let target = lane.get("targetId").and_then(Value::as_str).unwrap_or("");
            let effect = lane.get("effectId").and_then(Value::as_str);
            let parameter = lane.get("parameter").and_then(Value::as_str).unwrap_or("");
            for (arg, actual) in [
                ("spurId", Some(target)),
                ("effektId", effect),
                ("parameter", Some(parameter)),
            ] {
                if args.get(arg).is_some_and(|value| value.as_str() != actual) {
                    return werkzeug_fehler(
                        &format!("{arg} passt nicht zur stabil gebundenen Automationsbahn."),
                        self.kopf(projekt, Some(&revision), "zielkonflikt"),
                    );
                }
            }
            let art = automation_effekt_art(&dokument, target, effect);
            let (min, max) = match automation_bereich(effect, art, parameter) {
                Ok(bereich) => bereich,
                Err(_)
                    if effect.is_none()
                        && ["spurId", "effektId", "parameter"]
                            .iter()
                            .all(|feld| args.get(*feld).is_none()) =>
                {
                    (0.0, 1.0)
                }
                Err(absage) => return self.schnitt_absage(projekt, &absage),
            };
            let mut rumpf = json!({
                "spur": bahn,
                "modus": text_von(args, "modus").unwrap_or_else(|| "write".into()),
                "punkte": args.get("punkte").cloned().unwrap_or_else(|| json!([])),
            });
            for feld in ["loslassenTakt", "bisTakt"] {
                if let Some(wert) = args.get(feld).filter(|w| w.is_number()) {
                    rumpf[feld] = wert.clone();
                }
            }
            for punkt in liste(&rumpf, "punkte") {
                let Some(wert) = punkt.get("wert").and_then(Value::as_f64) else {
                    return werkzeug_fehler(
                        "automationFahrt: jeder Punkt braucht einen Zahlenwert.",
                        self.kopf(projekt, None, "unvollstaendig"),
                    );
                };
                if !wert.is_finite() || !(min..=max).contains(&wert) {
                    return werkzeug_fehler(
                        &format!("automationFahrt: wert muss zwischen {min} und {max} liegen."),
                        self.kopf(projekt, None, "grenze"),
                    );
                }
            }
            return self.schnitt_dienst_tat(projekt, "automation", erwartet, &rumpf, tat);
        }
        let (mut dokument, revision) = match self.kanonisch(projekt) {
            Ok(beides) => beides,
            Err(fehler) => return fehler,
        };
        if revision != erwartet {
            return self.schnitt_konflikt(projekt, &revision);
        }
        let spuren = audio_spuren(&dokument);
        let track = if let Some(track) = text_von(args, "spurId") {
            if !spuren.contains(&track) {
                return werkzeug_fehler(
                    "spurId muss eine Root-Audiospur dieser Revision sein.",
                    self.kopf(projekt, Some(&revision), "nicht_gefunden"),
                );
            }
            track
        } else if let Some(track) = args
            .get("spur")
            .and_then(Value::as_u64)
            .and_then(|n| spuren.get((n as usize).wrapping_sub(1)))
        {
            track.clone()
        } else {
            return werkzeug_fehler(
                &format!(
                    "{tat} braucht spurId oder spur: 1 bis {}, gezählt wie in schnitt_lesen.",
                    spuren.len()
                ),
                self.kopf(projekt, None, "nicht_gefunden"),
            );
        };
        let effect_id = text_von(args, "effektId");
        let parameter = text_von(args, "parameter").unwrap_or_else(|| {
            if effect_id.is_some() {
                "mix".into()
            } else {
                "spurPegel".into()
            }
        });
        let effect_kind = if let Some(effect) = effect_id.as_deref() {
            let effects = liste(&dokument, "tracks")
                .iter()
                .find(|candidate| {
                    candidate.get("id").and_then(Value::as_str) == Some(track.as_str())
                })
                .and_then(|candidate| candidate.pointer("/channel/effects"));
            let Some(effect_value) = effects
                .and_then(Value::as_array)
                .and_then(|effects| effects.iter().find(|candidate| candidate["id"] == effect))
            else {
                return werkzeug_fehler(
                    "effektId gehoert nicht zu spurId in dieser Revision.",
                    self.kopf(projekt, Some(&revision), "nicht_gefunden"),
                );
            };
            effect_value.get("kind").and_then(Value::as_str)
        } else {
            None
        };
        let (min, max) = match automation_bereich(effect_id.as_deref(), effect_kind, &parameter) {
            Ok(bereich) => bereich,
            Err(absage) => return self.schnitt_absage(projekt, &absage),
        };
        if !dokument["automation"].is_array() {
            dokument["automation"] = json!([]);
        }
        let requested_id = text_von(args, "bahn");
        let stelle = liste(&dokument, "automation").iter().position(|lane| {
            if let Some(requested_id) = requested_id.as_deref() {
                lane.get("id").and_then(Value::as_str) == Some(requested_id)
            } else {
                lane.get("targetId").and_then(Value::as_str) == Some(track.as_str())
                    && lane.get("effectId").and_then(Value::as_str) == effect_id.as_deref()
                    && lane.get("parameter").and_then(Value::as_str) == Some(parameter.as_str())
            }
        });
        let stelle = match (stelle, tat) {
            (Some(stelle), _) => {
                let lane = &dokument["automation"][stelle];
                if lane.get("targetId").and_then(Value::as_str) != Some(track.as_str())
                    || lane.get("effectId").and_then(Value::as_str) != effect_id.as_deref()
                    || lane.get("parameter").and_then(Value::as_str) != Some(parameter.as_str())
                {
                    return werkzeug_fehler(
                        "bahn passt nicht zu spurId, effektId und parameter.",
                        self.kopf(projekt, Some(&revision), "zielkonflikt"),
                    );
                }
                stelle
            }
            (None, "automationPunkt") => {
                let Some(bahnen) = dokument["automation"].as_array_mut() else {
                    return werkzeug_fehler(
                        "Das Dokument trägt keine Automationsliste.",
                        self.kopf(projekt, None, "abgelehnt"),
                    );
                };
                let id = neue_kennung();
                let mut lane = json!({
                    "id": id,
                    "targetId": track,
                    "parameter": parameter,
                    "enabled": true,
                    "mode": "read",
                    "points": [],
                });
                if let Some(effect_id) = &effect_id {
                    lane["effectId"] = json!(effect_id);
                }
                bahnen.push(lane);
                bahnen.len() - 1
            }
            (None, _) => {
                return werkzeug_fehler(
                    "Diese Spur/Parameter-Kombination hat keine Bahn. automationPunkt legt sie mit dem ersten Punkt an.",
                    self.kopf(projekt, Some(&revision), "nicht_gefunden"),
                );
            }
        };
        let lane_id = dokument["automation"][stelle]["id"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let mehr = match bahn_aendern(
            &mut dokument["automation"][stelle],
            tat,
            args,
            &lane_id,
            min,
            max,
        ) {
            Ok(mehr) => mehr,
            Err(absage) => return self.schnitt_absage(projekt, &absage),
        };
        let antwort = self.schnitt_dienst_tat(projekt, "kanonisch", erwartet, &dokument, tat);
        if antwort["isError"] != false {
            return antwort;
        }
        // Text und Struktur der Antwort sagen dasselbe: neu gebaut, nicht nachgetragen.
        let mut struktur = antwort["structuredContent"].clone();
        if let (Some(ziel), Some(quelle)) = (struktur.as_object_mut(), mehr.as_object()) {
            for (schluessel, inhalt) in quelle {
                ziel.insert(schluessel.clone(), inhalt.clone());
            }
        }
        if let Some(ziel) = struktur.as_object_mut() {
            ziel.insert("bahn".into(), json!(lane_id));
            ziel.insert("spurId".into(), json!(track));
            ziel.insert("effektId".into(), json!(effect_id));
            ziel.insert("parameter".into(), json!(parameter));
        }
        crate::werkzeug_ergebnis(struktur)
    }

    /// Eine gezielte Bahn wird nur nach Nachfrage entfernt. Die stabile Lane-ID
    /// wird gegen den kanonischen Stand geprüft; referenzierte Bahnen bleiben stehen.
    fn schnitt_automation_entfernen(&self, args: &Value) -> Value {
        let projekt = text_von(args, "projekt").unwrap_or_default();
        let Some(erwartet) = text_von(args, "erwartet") else {
            return werkzeug_fehler(
                "automationEntfernen braucht erwartet: die Revision aus schnitt_lesen.",
                self.kopf(&projekt, None, "unvollstaendig"),
            );
        };
        let Some(bahn) = text_von(args, "bahn") else {
            return werkzeug_fehler(
                "automationEntfernen braucht bahn: die stabile Kennung aus schnitt_lesen, bereich automation.",
                self.kopf(&projekt, None, "unvollstaendig"),
            );
        };
        let (mut dokument, revision) = match self.kanonisch(&projekt) {
            Ok(beides) => beides,
            Err(fehler) => return fehler,
        };
        if revision != erwartet {
            return self.schnitt_konflikt(&projekt, &revision);
        }
        let vorhanden = liste(&dokument, "automation")
            .iter()
            .any(|lane| lane.get("id").and_then(Value::as_str) == Some(bahn.as_str()));
        if !vorhanden {
            return werkzeug_fehler(
                "Diese Bahn-ID ist im gelesenen Projekt nicht vorhanden.",
                self.kopf(&projekt, Some(&revision), "nicht_gefunden"),
            );
        }
        let pattern_ref = liste(&dokument, "patterns").iter().any(|pattern| {
            liste(pattern, "automationIds")
                .iter()
                .any(|id| id.as_str() == Some(bahn.as_str()))
        });
        let clip_ref = liste(&dokument, "clips").iter().any(|clip| {
            clip.pointer("/content/kind").and_then(Value::as_str) == Some("automation")
                && clip
                    .pointer("/content/automationId")
                    .and_then(Value::as_str)
                    == Some(bahn.as_str())
        });
        if pattern_ref || clip_ref {
            return werkzeug_fehler(
                "Diese Automationsbahn wird noch von einem Pattern oder Automationsclip verwendet; erst die Referenz gezielt entfernen.",
                self.kopf(&projekt, Some(&revision), "referenziert"),
            );
        }
        let Some(automation) = dokument.get_mut("automation").and_then(Value::as_array_mut) else {
            return werkzeug_fehler(
                "Das kanonische Dokument hat keine Automationsliste.",
                self.kopf(&projekt, Some(&revision), "abgelehnt"),
            );
        };
        automation.retain(|lane| lane.get("id").and_then(Value::as_str) != Some(bahn.as_str()));
        let antwort = self.schnitt_dienst_tat(
            &projekt,
            "kanonisch",
            &erwartet,
            &dokument,
            "automationEntfernen",
        );
        if antwort["isError"] != false {
            return antwort;
        }
        let mut struktur = antwort["structuredContent"].clone();
        if let Some(objekt) = struktur.as_object_mut() {
            objekt.insert("bahnEntfernt".into(), json!(bahn));
            objekt.insert("aenderteIds".into(), json!([bahn]));
        }
        crate::werkzeug_ergebnis(struktur)
    }

    /// Eine Spur einfrieren (auf eine schon gerenderte Datei) oder auftauen.
    fn schnitt_freeze(&self, projekt: &str, erwartet: &str, tat: &str, args: &Value) -> Value {
        let (dokument, revision) = match self.kanonisch(projekt) {
            Ok(beides) => beides,
            Err(fehler) => return fehler,
        };
        if revision != erwartet {
            return self.schnitt_konflikt(projekt, &revision);
        }
        let spuren = audio_spuren(&dokument);
        let Some(track) = args
            .get("spur")
            .and_then(Value::as_u64)
            .and_then(|n| spuren.get((n as usize).wrapping_sub(1)))
        else {
            return werkzeug_fehler(
                &format!("{tat} braucht spur: 1 bis {}.", spuren.len()),
                self.kopf(projekt, None, "nicht_gefunden"),
            );
        };
        let mut rumpf = json!({ "spur": track, "aktion": tat });
        if tat == "einfrieren" {
            let (Some(datei), Some(dauer)) = (
                text_von(args, "datei"),
                args.get("dauerS").and_then(Value::as_f64),
            ) else {
                return werkzeug_fehler(
                    "einfrieren braucht datei und dauerS: die Spurdatei, die schnitt_export mit \
                     stems geschrieben hat (im Ergebnis des Jobs unter dateien).",
                    self.kopf(projekt, None, "unvollstaendig"),
                );
            };
            rumpf["datei"] = json!(datei);
            rumpf["dauerS"] = json!(dauer);
            if let Some(herkunft) = args.get("renderHerkunft").filter(|h| h.is_object()) {
                rumpf["renderHerkunft"] = herkunft.clone();
            }
        }
        self.schnitt_dienst_tat(projekt, "freeze", erwartet, &rumpf, tat)
    }

    // ── ueberschreiben: die Schnitt-Aktionen ──────────────────────────────

    /// Die Schnitt-Aktionen von `ueberschreiben`.
    pub(crate) fn schnitt_ueberschreiben(&self, args: &Value) -> Value {
        let aktion = text_von(args, "aktion").unwrap_or_default();
        let mut weiter = args.clone();
        if let Some(objekt) = weiter.as_object_mut() {
            objekt.remove("aktion");
        }
        match aktion.as_str() {
            "clipLoeschen" | "spurLoeschen" | "markeLoeschen" | "zeitEntfernen" => {
                weiter["tat"] = json!(aktion);
                self.schnitt_bearbeiten_mit(&weiter, true)
            }
            "effektEntfernen" => {
                let Some(effekt_id) = text_von(&weiter, "effektId") else {
                    let projekt = text_von(&weiter, "projekt").unwrap_or_default();
                    return werkzeug_fehler(
                        "effektEntfernen braucht effektId: die stabile Kennung aus schnitt_lesen.",
                        self.kopf(&projekt, None, "unvollstaendig"),
                    );
                };
                weiter["tat"] = json!(aktion);
                let antwort = self.schnitt_bearbeiten_mit(&weiter, true);
                if antwort["isError"] != false {
                    return antwort;
                }
                let bestaetigt = effekt_entfernung_bestaetigt(&antwort, &effekt_id);
                if bestaetigt {
                    antwort
                } else {
                    let projekt = text_von(&weiter, "projekt").unwrap_or_default();
                    let revision = antwort
                        .pointer("/structuredContent/revision")
                        .and_then(Value::as_str);
                    werkzeug_fehler(
                        "Die Engine hat den Erfolg gemeldet, aber die Entfernung dieser Effekt-ID nicht bestaetigt.",
                        self.kopf(&projekt, revision, "nicht_bestaetigt"),
                    )
                }
            }
            "automationEntfernen" => self.schnitt_automation_entfernen(&weiter),
            "exportUeberschreiben" => {
                if !self.rechte.hat(Recht::Exportieren) {
                    return werkzeug_fehler(
                        "Diese Sitzung darf nicht exportieren. exportUeberschreiben braucht \
                         zusätzlich das Recht exportieren (--rechte exportieren).",
                        self.mit_kopf("", None, "recht_fehlt", json!({ "recht": "exportieren" })),
                    );
                }
                self.schnitt_export_mit(&weiter, true)
            }
            "flaecheErsetzen" => {
                let laden = weiter.get("projekt").is_some_and(Value::is_string);
                weiter["aktion"] = json!(if laden { "laden" } else { "entladen" });
                self.schnitt_abspielen_mit(&weiter, true)
            }
            sonst => werkzeug_fehler(
                &format!("Die Aktion {sonst:?} kennt ueberschreiben nicht."),
                self.kopf("", None, "ungueltig"),
            ),
        }
    }
}

fn effekt_entfernung_bestaetigt(antwort: &Value, erwartet: &str) -> bool {
    antwort["isError"] == false
        && antwort
            .pointer("/structuredContent/effekteEntfernt")
            .and_then(Value::as_array)
            .is_some_and(|ids| ids.iter().any(|id| id.as_str() == Some(erwartet)))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::http::{Antwort, Motor, MotorErgebnis};
    use crate::testhilfe::{Keineleitung, alle_rechte, rechte_ohne, rufe};
    use std::sync::{Arc, Mutex};

    /// Eine Engine in Klein für die Projektroute: eine Datei, eine Revision,
    /// die mit jedem Schreiben wächst. Sie prüft `erwartet` wie die echte.
    pub struct Projektpuppe {
        pub sicht: Mutex<Value>,
        pub revision: Mutex<u32>,
        pub rufe: Mutex<Vec<(String, String, String)>>,
        pub altformat: Mutex<bool>,
        pub einsaetze: Mutex<Vec<f64>>,
        pub gibt_es: Mutex<bool>,
    }

    fn fx_tat_sicht(sicht: &mut Value, wert: &Value) -> Value {
        let tat = wert["tat"].as_str().unwrap_or_default();
        let effekt_id = wert["effektId"].as_str().unwrap_or_default();
        let mut effekte = sicht
            .get("_effekte")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut rueckgabe = json!({});
        match tat {
            "effektAnlegen" => {
                let art = wert["art"].as_str().unwrap_or("echo");
                let mut nr = effekte.len() + 1;
                let id = loop {
                    let kandidat = format!("fx-test-{art}-{nr}");
                    if !effekte.iter().any(|fx| fx["id"] == kandidat) {
                        break kandidat;
                    }
                    nr += 1;
                };
                let neu = match art {
                    "filter" => json!({
                        "mode":"lowpass","cutoffHz":1000.0,
                        "resonanceQ":std::f64::consts::FRAC_1_SQRT_2
                    }),
                    "saturation" => json!({"driveDb":0.0}),
                    "compressor" => json!({
                        "thresholdDbfs":-12.0,"ratio":4.0,"attackMs":10.0,
                        "releaseMs":100.0,"kneeDb":6.0,"makeupDb":0.0
                    }),
                    "distortionChain" => json!({
                        "splitHz":150.0,"bodyDb":0.0,"biteHz":500.0,"distortionDb":24.0,
                        "hardness":0.25,"asymmetry":0.15,"toneHz":6500.0,"tightness":0.5
                    }),
                    "movement" => json!({
                        "mode":"chorus","stages":2,"rateHz":0.863,"rateBeats":0.0,
                        "depth":1.0,"width":1.0,"color":0.0
                    }),
                    _ => crate::spurtafeln::tafel(art)
                        .map_or_else(|| json!({}), crate::spureffekte::vorgaben),
                };
                effekte.push(json!({
                    "id": id, "kind": art, "enabled": true, "bypassed": false,
                    "mix": match art {
                        "filter" | "saturation" | "compressor" => 1.0,
                        "distortionChain" => 0.8,
                        _ => crate::spurtafeln::tafel(art).map_or(0.5, |t| t.mix),
                    },
                    "beats": 1.0, "length": 0.5, "damping": 0.5,
                    "parameters": wert.get("parameters").cloned().unwrap_or(neu)
                }));
                rueckgabe["effektId"] = json!(id);
                rueckgabe["aenderteIds"] = json!([id]);
            }
            "effektEntfernen" => {
                if let Some(index) = effekte.iter().position(|fx| fx["id"] == effekt_id) {
                    effekte.remove(index);
                    rueckgabe["effekteEntfernt"] = json!([effekt_id]);
                    rueckgabe["aenderteIds"] = json!([effekt_id]);
                } else {
                    rueckgabe["effekteEntfernt"] = json!([]);
                }
            }
            "effektVerschieben" => {
                if let (Some(index), Some(platz)) = (
                    effekte.iter().position(|fx| fx["id"] == effekt_id),
                    wert["platz"].as_u64().filter(|platz| *platz > 0),
                ) {
                    let fx = effekte.remove(index);
                    let ziel = (platz as usize - 1).min(effekte.len());
                    effekte.insert(ziel, fx);
                    rueckgabe["effekteGeaendert"] = json!([effekt_id]);
                    rueckgabe["aenderteIds"] = json!([effekt_id]);
                }
            }
            "effektSetzen" => {
                if let Some(fx) = effekte.iter_mut().find(|fx| fx["id"] == effekt_id) {
                    for feld in [
                        "enabled",
                        "bypassed",
                        "mix",
                        "beats",
                        "length",
                        "damping",
                        "parameters",
                    ] {
                        if let Some(feldwert) = wert.get(feld) {
                            fx[feld] = feldwert.clone();
                        }
                    }
                    rueckgabe["effekteGeaendert"] = json!([effekt_id]);
                    rueckgabe["aenderteIds"] = json!([effekt_id]);
                }
            }
            _ => {}
        }
        sicht["_effekte"] = json!(effekte);
        rueckgabe
    }

    impl Projektpuppe {
        pub fn neu(sicht: Value) -> Arc<Self> {
            Arc::new(Self {
                sicht: Mutex::new(sicht),
                revision: Mutex::new(1),
                rufe: Mutex::new(Vec::new()),
                altformat: Mutex::new(false),
                einsaetze: Mutex::new(Vec::new()),
                gibt_es: Mutex::new(true),
            })
        }

        pub fn rev(&self) -> String {
            format!("rev{}", self.revision.lock().unwrap())
        }

        pub fn mensch_sichert(&self) {
            *self.revision.lock().unwrap() += 1;
        }

        pub fn geschrieben(&self) -> Vec<(String, String)> {
            self.rufe
                .lock()
                .unwrap()
                .iter()
                .filter(|(m, p, _)| m == "PUT" && !p.contains("trocken=1"))
                .map(|(_, p, r)| (p.clone(), r.clone()))
                .collect()
        }

        fn antwort(&self, status: u16, rumpf: Value) -> MotorErgebnis {
            Ok(Antwort {
                status,
                rumpf: rumpf.to_string(),
                revision: Some(self.rev()),
                nummer: None,
            })
        }

        fn kanonisch(&self) -> Value {
            let sicht = self.sicht.lock().unwrap();
            let spuren: Vec<Value> = (0..liste(&sicht, "spuren").len())
                .map(|i| {
                    json!({
                        "id": format!("t{i}"), "deckId": null,
                        "content": { "kind": "audio" },
                        "channel": {
                            "effectSend": 1.0,
                            "effects": if i == 0 {
                                sicht.get("_effekte").cloned().unwrap_or_else(|| json!([]))
                            } else { json!([]) }
                        }
                    })
                })
                .collect();
            let ids: Vec<String> = (0..spuren.len()).map(|i| format!("t{i}")).collect();
            let marken: Vec<Value> = liste(&sicht,"marken").iter().enumerate().map(|(i,m)| json!({"id":format!("m{i}"),"name":m["name"],"at":{"tick":f(m,"takt")*3840.0,"subTick":0}})).collect();
            json!({
                "schema": "x", "editRevision": 7, "rootArrangementId": "wurzel",
                "arrangements": [{ "id": "wurzel", "trackIds": ids, "markers":marken }],
                "tracks": spuren,
                "automation": sicht.get("_automation").cloned().unwrap_or_else(|| json!([])),
                "patterns": sicht.get("_patterns").cloned().unwrap_or_else(|| json!([])),
                "clips": sicht.get("_clips").cloned().unwrap_or_else(|| json!([])),
            })
        }
    }

    impl Motor for Projektpuppe {
        fn hole(&self, pfad: &str) -> MotorErgebnis {
            self.rufe
                .lock()
                .unwrap()
                .push(("GET".into(), pfad.into(), String::new()));
            if pfad.starts_with("/schnitt-slices") {
                return self.antwort(200, json!({ "einsaetze": *self.einsaetze.lock().unwrap() }));
            }
            if pfad.starts_with("/projekte") {
                return self.antwort(200, json!({ "projekte": [{ "name": "Probe" }] }));
            }
            if !*self.gibt_es.lock().unwrap() {
                return self.antwort(404, json!("fehlt"));
            }
            if pfad.contains("format=kanonisch") {
                return self.antwort(200, self.kanonisch());
            }
            if pfad.contains("format=bearbeitung") {
                return self.antwort(
                    200,
                    json!({ "revision": self.rev(), "rueckgaengig": 2, "wiederholen": 0,
                            "marke": "Clip verschoben", "verlauf": [{ "nr": 1, "marke": "a" }] }),
                );
            }
            self.antwort(200, self.sicht.lock().unwrap().clone())
        }

        fn setze(&self, pfad: &str, rumpf: &str) -> MotorErgebnis {
            self.rufe
                .lock()
                .unwrap()
                .push(("PUT".into(), pfad.into(), rumpf.into()));
            if pfad.contains("trocken=1") {
                let alt = *self.altformat.lock().unwrap();
                return self.antwort(
                    200,
                    if alt {
                        json!({ "trocken": true, "bearbeitung": "unbekannt",
                                "bearbeitungGrund": "Das Projekt liegt noch im Altformat" })
                    } else {
                        json!({ "trocken": true, "bearbeitung": "gemerkt" })
                    },
                );
            }
            let neu = pfad.contains("erwartet=neu");
            if neu && *self.gibt_es.lock().unwrap() {
                return self.antwort(409, json!({ "konflikt": true, "revision": self.rev() }));
            }
            if !neu && !pfad.contains(&format!("erwartet={}", self.rev())) {
                return self.antwort(409, json!({ "konflikt": true, "revision": self.rev() }));
            }
            *self.gibt_es.lock().unwrap() = true;
            *self.revision.lock().unwrap() += 1;
            let wert: Value = serde_json::from_str(rumpf).unwrap_or(Value::Null);
            // Die Puppe prueft hier den Adapterdraht; die reale Quell-/ID-Rechnung ist separat
            // in projekt/bearbeitung/schnitt_taten.rs abgedeckt.
            if pfad.contains("format=bearbeitung")
                && wert["tat"].as_str().is_some_and(kanonische_taten::ist_tat)
            {
                let tat = wert["tat"].as_str().unwrap();
                if matches!(
                    tat,
                    "effektAnlegen" | "effektEntfernen" | "effektVerschieben" | "effektSetzen"
                ) {
                    let mut sicht = self.sicht.lock().unwrap();
                    let mehr = fx_tat_sicht(&mut sicht, &wert);
                    drop(sicht);
                    *self.altformat.lock().unwrap() = false;
                    let mut quittung = json!({
                        "revision": self.rev(), "bearbeitung": "gemerkt", "rueckgaengig": 1,
                        "schritt": "Kanonische FX-Tat"
                    });
                    if let (Some(ziel), Some(quelle)) = (quittung.as_object_mut(), mehr.as_object())
                    {
                        ziel.extend(quelle.clone());
                    }
                    return self.antwort(200, quittung);
                }
                let mut args = wert.clone();
                if let Some(spur) = wert["spur"]
                    .as_str()
                    .and_then(|s| s.strip_prefix('t'))
                    .and_then(|s| s.parse::<u64>().ok())
                {
                    args["spur"] = json!(spur + 1);
                }
                if let Some(marke) = wert["marke"]
                    .as_str()
                    .and_then(|s| s.strip_prefix('m'))
                    .and_then(|s| s.parse::<u64>().ok())
                {
                    args["marke"] = json!(marke + 1);
                }
                let mut sicht = self.sicht.lock().unwrap();
                let vorher = sicht.clone();
                // clipsLegen: jeder Eintrag wie ein clipLegen, alle in einem Schritt.
                if tat == "clipsLegen" {
                    for eintrag in liste(&wert, "clips") {
                        let mut einzeln = eintrag.clone();
                        if let Some(spur) = eintrag["spur"]
                            .as_str()
                            .and_then(|s| s.strip_prefix('t'))
                            .and_then(|s| s.parse::<u64>().ok())
                        {
                            einzeln["spur"] = json!(spur + 1);
                        }
                        sicht_tat(&mut sicht, "clipLegen", &einzeln).unwrap();
                    }
                    let alt = liste(&vorher, "clips").len();
                    for (i, c) in sicht["clips"]
                        .as_array_mut()
                        .unwrap()
                        .iter_mut()
                        .enumerate()
                        .skip(alt)
                    {
                        c["id"] = json!(format!("engine-{}-{i}", self.rev()));
                    }
                }
                if tat != "zeitEntfernen" && tat != "clipsLegen" {
                    let hat_alt = [
                        "name",
                        "einblendTakte",
                        "ausblendTakte",
                        "einblendKurve",
                        "ausblendKurve",
                    ]
                    .iter()
                    .any(|key| args.get(*key).is_some_and(|v| !v.is_null()));
                    if tat != "clipSetzen" || hat_alt {
                        sicht_tat(&mut sicht, tat, &args).unwrap();
                    }
                    if tat == "clipSetzen" {
                        let i = clip_index(&sicht, &args, tat).unwrap();
                        for key in ["stumm", "farbe"] {
                            if let Some(v) = args.get(key) {
                                sicht["clips"][i][key] = v.clone();
                            }
                        }
                    }
                    for (i, c) in sicht["clips"]
                        .as_array_mut()
                        .unwrap()
                        .iter_mut()
                        .enumerate()
                    {
                        if !liste(&vorher, "clips")
                            .iter()
                            .any(|alt| alt["id"] == c["id"])
                        {
                            c["id"] = json!(format!("engine-{}-{i}", self.rev()));
                        }
                    }
                }
                let ids: Vec<_> = liste(&sicht, "clips")
                    .iter()
                    .filter(|c| !liste(&vorher, "clips").contains(c))
                    .map(|c| c["id"].clone())
                    .collect();
                *self.altformat.lock().unwrap() = false;
                let mut quittung = json!({"revision":self.rev(),"bearbeitung":"gemerkt","rueckgaengig":1,"schritt":"Native Tat","clipIds":ids});
                if tat == "effektEntfernen" {
                    quittung["effekteEntfernt"] = json!([wert["effektId"]]);
                }
                return self.antwort(200, quittung);
            }
            if pfad.contains("format=kanonisch") {
                *self.altformat.lock().unwrap() = false;
                if let Some(bahnen) = wert.get("automation") {
                    self.sicht.lock().unwrap()["_automation"] = bahnen.clone();
                }
            } else if !pfad.contains("format=") {
                *self.sicht.lock().unwrap() = wert;
            }
            self.antwort(
                200,
                json!({ "revision": self.rev(), "bearbeitung": "gemerkt", "rueckgaengig": 1,
                        "schritt": "Schritt" }),
            )
        }
    }

    pub fn flaeche() -> Value {
        json!({
            "v": 2, "tempo": 120.0, "masterDb": 0.0,
            "spuren": [{ "name": "Eins", "db": 0.0 }, { "name": "Zwei", "db": -3.0, "stumm": true }],
            "clips": [
                { "id": "a", "pfad": "C:/m/a.wav", "name": "A", "spur": 0, "startTakt": 0.0,
                  "laengeTakte": 4.0, "quelleStartS": 0.0, "dauerS": 20.0, "db": 0.0 },
                { "id": "b", "pfad": "C:/m/b.wav", "name": "B", "spur": 1, "startTakt": 2.0,
                  "laengeTakte": 2.0, "quelleStartS": 1.0, "dauerS": 20.0, "db": -6.0, "polaritaet": true }
            ],
            "marken": [{ "takt": 2.0, "name": "Drop" }],
            "gruppen": [],
        })
    }

    pub fn dienst(puppe: &Arc<Projektpuppe>, rechte: crate::Rechte) -> Dienst {
        Dienst::neu(puppe.clone(), Arc::new(Keineleitung), rechte, 4711)
    }

    fn tat(dienst: &Dienst, puppe: &Projektpuppe, mut args: Value) -> (Value, bool) {
        args["projekt"] = json!("Probe");
        if args.get("erwartet").is_none() {
            args["erwartet"] = json!(puppe.rev());
        }
        rufe(dienst, "schnitt_bearbeiten", args)
    }

    #[test]
    fn mcp_schnitt_lesen_zeigt_die_flaeche_gezaehlt_ab_eins_und_nur_wahre_kennzeichen() {
        let puppe = Projektpuppe::neu(flaeche());
        let d = dienst(&puppe, crate::Rechte::vorgabe());
        let (b, fehler) = rufe(&d, "schnitt_lesen", json!({ "projekt": "Probe" }));
        assert!(!fehler, "{b}");
        assert_eq!(b["revision"], "rev1");
        assert_eq!(b["tempoBpm"], 120.0);
        assert_eq!(b["laengeTakte"], 4.0);
        assert_eq!(b["laengeS"], 8.0);
        assert_eq!(b["spuren"][0]["spur"], 1);
        assert_eq!(b["spuren"][0]["trackId"], "t0");
        assert_eq!(b["spuren"][0]["effekte"], json!([]));
        assert_eq!(b["spuren"][1]["stumm"], true);
        assert!(
            b["spuren"][0].get("stumm").is_none(),
            "nur wahre Kennzeichen: {b}"
        );
        assert_eq!(b["spuren"][1]["db"], -3.0);
        assert_eq!(b["clips"][0]["clip"], "a");
        assert_eq!(b["clips"][1]["spur"], 2);
        assert_eq!(b["clips"][1]["polaritaet"], true);
        assert!(b["clips"][0].get("polaritaet").is_none());
        assert_eq!(b["marken"][0]["marke"], 1);
        assert_eq!(b["gekuerzt"], false);
        // Die Liste wird begrenzt und sagt es.
        let (k, _) = rufe(
            &d,
            "schnitt_lesen",
            json!({ "projekt": "Probe", "bereich": "clips", "max": 1 }),
        );
        assert_eq!(k["clips"].as_array().unwrap().len(), 1);
        assert_eq!(k["gekuerzt"], true);
        assert_eq!(k["clipsGesamt"], 2);
        // Ohne Projekt: die Liste der Projekte.
        let (o, _) = rufe(&d, "schnitt_lesen", json!({}));
        assert_eq!(o["projekte"][0], "Probe");
        // Der Verlauf dieser Sitzung.
        let (v, _) = rufe(
            &d,
            "schnitt_lesen",
            json!({ "projekt": "Probe", "bereich": "verlauf" }),
        );
        assert_eq!(v["rueckgaengig"], 2);
        assert!(
            puppe
                .rufe
                .lock()
                .unwrap()
                .iter()
                .any(|(_, p, _)| p.contains("format=bearbeitung&sitzung=4711")),
            "der Verlauf wird im Fach dieser Sitzung gelesen"
        );
        assert!(puppe.geschrieben().is_empty(), "lesen schreibt nichts");
    }

    #[test]
    fn effektlesung_haelt_rohwerte_und_zeigt_echo_wirkgrenze_und_hallbedeutung() {
        let spur = json!({
            "id": "track:test",
            "channel": { "effects": [
                { "id": "fx:echo", "kind": "echo", "enabled": true,
                  "bypassed": false, "mix": 0.5, "beats": 8.0, "length": 1.25,
                  "damping": 0.5, "parameters": {} },
                { "id": "fx:hall", "kind": "hall", "enabled": true,
                  "bypassed": false, "mix": 0.5, "beats": 1.0, "length": 0.8,
                  "damping": 0.5, "parameters": {} },
                { "id": "fx:compressor", "kind": "compressor", "enabled": true,
                  "bypassed": false, "mix": 1.0, "beats": 1.0, "length": 0.5,
                  "damping": 0.5, "parameters": { "ratio": 4.0 } }
            ] }
        });
        let gelesen = spur_kurz(&json!({}), 0, 0, &spur);
        let effekte = gelesen["effekte"].as_array().unwrap();
        assert_eq!(effekte[0]["length"], 1.25, "der Rohwert bleibt sichtbar");
        assert_eq!(effekte[0]["lengthEffektiv"], 0.99);
        assert_eq!(effekte[0]["beatsMaxVerzoegerungS"], 2.0);
        assert_eq!(effekte[0]["parameters"], json!({}));
        assert!(
            effekte[0]["lengthBedeutung"]
                .as_str()
                .unwrap()
                .contains("Feedbackfaktor")
        );
        assert_eq!(effekte[1]["lengthBedeutung"], "Raumgroesse");
        assert_eq!(effekte[1]["length"], 0.8);
        assert_eq!(effekte[2]["parameters"]["ratio"], 4.0);
        assert!(effekte[2].get("lengthBedeutung").is_none());
    }

    #[test]
    fn effektparameter_schema_ist_typspezifisch_und_damping_bleibt_altarten_vorbehalten() {
        let schema = schema_bearbeiten();
        let arten: Vec<&str> = [
            "echo",
            "hall",
            "filter",
            "saturation",
            "compressor",
            "distortionChain",
            "movement",
            "gate",
        ]
        .into_iter()
        .chain(crate::spureffekte::arten())
        .collect();
        assert_eq!(schema["properties"]["art"]["enum"], json!(arten));
        assert_eq!(
            schema["properties"]["parameters"]["oneOf"]
                .as_array()
                .unwrap()
                .len(),
            5 + crate::spurtafeln::TAFELN.len()
        );
        assert_eq!(
            automation_bereich(Some("fx:one"), Some("compressor"), "mix").unwrap(),
            (0.0, 1.0)
        );
        assert!(automation_bereich(Some("fx:one"), Some("compressor"), "damping").is_err());
        assert_eq!(
            automation_bereich(Some("fx:one"), Some("echo"), "damping").unwrap(),
            (0.0, 1.0)
        );
    }

    #[test]
    fn mcp_klangautomation_prueft_art_und_physikalische_skala() {
        for (kind, parameter, bereich) in [
            ("filter", "cutoffHz", (20.0, 20_000.0)),
            ("filter", "resonanceQ", (0.5, 4.0)),
            ("saturation", "driveDb", (0.0, 24.0)),
            ("compressor", "thresholdDbfs", (-60.0, 0.0)),
            ("compressor", "ratio", (1.0, 20.0)),
            ("compressor", "attackMs", (0.1, 200.0)),
            ("compressor", "releaseMs", (1.0, 2_000.0)),
            ("compressor", "kneeDb", (0.0, 24.0)),
            ("compressor", "makeupDb", (-24.0, 24.0)),
            ("distortionChain", "splitHz", (20.0, 300.0)),
            ("distortionChain", "bodyDb", (-60.0, 6.0)),
            ("distortionChain", "biteHz", (20.0, 900.0)),
            ("distortionChain", "distortionDb", (0.0, 40.0)),
            ("distortionChain", "hardness", (0.0, 1.0)),
            ("distortionChain", "asymmetry", (0.0, 0.5)),
            ("distortionChain", "toneHz", (2_000.0, 16_000.0)),
            ("distortionChain", "tightness", (0.0, 1.0)),
            ("movement", "rateHz", (0.02, 10.0)),
            ("movement", "depth", (0.0, 1.0)),
            ("movement", "width", (0.0, 1.0)),
            ("movement", "color", (-1.0, 1.0)),
        ] {
            assert_eq!(
                automation_bereich(Some("fx"), Some(kind), parameter).unwrap(),
                bereich
            );
            assert!(automation_bereich(Some("fx"), Some("echo"), parameter).is_err());
            assert!(automation_bereich(None, Some(kind), parameter).is_err());
        }
        assert!(automation_bereich(Some("fx"), Some("compressor"), "sidechainTrackId").is_err());
        let schema = schema_bearbeiten();
        assert!(
            schema["properties"]["parameters"]["oneOf"][2]["properties"]
                .get("sidechainTrackId")
                .is_some()
        );
        assert!(schema["properties"]["wert"].get("maximum").is_none());
    }

    #[test]
    fn mcp_schnitt_bearbeiten_legt_teilt_verschiebt_und_schreibt_mit_revision_und_sitzung() {
        let puppe = Projektpuppe::neu(flaeche());
        let d = dienst(&puppe, alle_rechte());
        let (b, fehler) = tat(
            &d,
            &puppe,
            json!({ "tat": "clipLegen", "pfad": "C:/m/c.wav", "spur": 2, "startTakt": 8, "dauerS": 4.0 }),
        );
        assert!(!fehler, "{b}");
        assert_eq!(b["status"], "geschrieben");
        assert_eq!(b["revision"], "rev2");
        assert_eq!(b["sitzung"], 4711);
        assert_eq!(b["rueckgaengigMoeglich"], true);
        // 4 s bei 120 BPM sind zwei Takte; die Spur 2 ist der Index 1.
        assert_eq!(b["clips"][0]["laengeTakte"], 2.0);
        assert_eq!(b["clips"][0]["spur"], 2);
        let schreiben = puppe.geschrieben();
        assert_eq!(schreiben.len(), 1);
        assert!(
            schreiben[0].0.contains("erwartet=rev1&sitzung=4711"),
            "{}",
            schreiben[0].0
        );
        assert_eq!(puppe.sicht.lock().unwrap()["clips"][2]["spur"], 1);

        // Teilen: zwei Teile, der zweite beginnt in der Quelle später.
        let (t, fehler) = tat(
            &d,
            &puppe,
            json!({ "tat": "clipTeilen", "clip": "a", "beiTakt": 1.0 }),
        );
        assert!(!fehler, "{t}");
        assert_eq!(t["teile"], 2);
        let sicht = puppe.sicht.lock().unwrap().clone();
        let teile: Vec<&Value> = liste(&sicht, "clips")
            .iter()
            .filter(|c| c["pfad"] == "C:/m/a.wav")
            .collect();
        assert_eq!(teile.len(), 2);
        assert_eq!(teile[0]["laengeTakte"], 1.0);
        assert_eq!(teile[1]["startTakt"], 1.0);
        assert_eq!(teile[1]["laengeTakte"], 3.0);
        assert_eq!(
            teile[1]["quelleStartS"], 2.0,
            "ein Takt bei 120 BPM sind zwei Sekunden"
        );
        assert_ne!(teile[1]["id"], "a");

        // Verschieben und Kürzen.
        let (_, fehler) = tat(
            &d,
            &puppe,
            json!({ "tat": "clipVerschieben", "clip": "b", "startTakt": 6, "spur": 1 }),
        );
        assert!(!fehler);
        let (_, fehler) = tat(
            &d,
            &puppe,
            json!({ "tat": "clipKuerzen", "clip": "b", "vonTakt": 6.5, "bisTakt": 7.5 }),
        );
        assert!(!fehler);
        let sicht = puppe.sicht.lock().unwrap().clone();
        let b_clip = liste(&sicht, "clips")
            .iter()
            .find(|c| c["id"] == "b")
            .unwrap();
        assert_eq!(b_clip["spur"], 0);
        assert_eq!(b_clip["startTakt"], 6.5);
        assert_eq!(b_clip["laengeTakte"], 1.0);
        assert_eq!(
            b_clip["quelleStartS"], 2.0,
            "eine halbe Takt-Länge sind eine Sekunde dazu"
        );
    }

    #[test]
    fn mcp_schnitt_bearbeiten_lehnt_den_revisionskonflikt_ab_statt_zu_ueberschreiben() {
        let puppe = Projektpuppe::neu(flaeche());
        let d = dienst(&puppe, alle_rechte());
        let alt = puppe.rev();
        puppe.mensch_sichert();
        let (b, fehler) = rufe(
            &d,
            "schnitt_bearbeiten",
            json!({ "projekt": "Probe", "erwartet": alt, "tat": "clipVerschieben", "clip": "a", "startTakt": 9 }),
        );
        assert!(fehler, "{b}");
        assert_eq!(b["status"], "konflikt");
        assert_eq!(
            b["revision"], "rev2",
            "die Antwort nennt den Stand von jetzt"
        );
        assert!(
            puppe
                .rufe
                .lock()
                .unwrap()
                .iter()
                .all(|(m, _, _)| m != "PUT"),
            "nichts ging hinaus"
        );
        // Kontrolle: mit der Revision von jetzt geht es.
        let (ok, fehler) = tat(
            &d,
            &puppe,
            json!({ "tat": "clipVerschieben", "clip": "a", "startTakt": 9 }),
        );
        assert!(!fehler, "{ok}");
        // Ohne erwartet wird nicht geschrieben.
        let (ohne, fehler) = rufe(
            &d,
            "schnitt_bearbeiten",
            json!({ "projekt": "Probe", "tat": "tempo", "bpm": 130 }),
        );
        assert!(fehler);
        assert_eq!(ohne["status"], "unvollstaendig");
    }

    #[test]
    fn mcp_schnitt_bearbeiten_haelt_die_grenzen_des_agenten() {
        let puppe = Projektpuppe::neu(flaeche());
        let d = dienst(&puppe, alle_rechte());
        for (args, wort) in [
            (
                json!({ "tat": "spurSetzen", "spur": 1, "db": 3.0 }),
                "grenze",
            ),
            (json!({ "tat": "masterDb", "db": 1.0 }), "grenze"),
            (
                json!({ "tat": "spurSetzen", "spur": 1, "eq": { "hoch": 0.8 } }),
                "grenze",
            ),
            (json!({ "tat": "pegel", "clip": "a", "db": 9.0 }), "grenze"),
            (
                json!({ "tat": "pegel", "clip": "b", "aenderungDb": 13.0 }),
                "grenze",
            ),
            (
                json!({ "tat": "clipLegen", "pfad": "x.wav", "spur": 1, "startTakt": 0, "laengeTakte": 1, "db": 7 }),
                "grenze",
            ),
            (
                json!({ "tat": "automationPunkt", "spur": 1, "takt": 1, "wert": 1.5 }),
                "grenze",
            ),
            (
                json!({ "tat": "clipVerschieben", "clip": "a", "spur": 0 }),
                "nicht_gefunden",
            ),
            (
                json!({ "tat": "clipVerschieben", "clip": "a", "spur": 3 }),
                "nicht_gefunden",
            ),
            (
                json!({ "tat": "clipTeilen", "clip": "a", "beiTakt": 9 }),
                "ungueltig",
            ),
            (json!({ "tat": "tempo", "bpm": 250 }), "ungueltig"),
        ] {
            let (b, fehler) = tat(&d, &puppe, args.clone());
            assert!(fehler, "{args} wurde angenommen: {b}");
            assert_eq!(b["status"], wort, "{args}: {b}");
        }
        assert!(
            puppe.geschrieben().is_empty(),
            "über der Grenze geht nichts hinaus"
        );
        // Kontrolle: an der Grenze geht es.
        let (b, fehler) = tat(
            &d,
            &puppe,
            json!({ "tat": "spurSetzen", "spur": 1, "db": 0.0, "eq": { "hoch": 0.5, "tief": 0.0 } }),
        );
        assert!(!fehler, "{b}");
        assert_eq!(
            puppe.sicht.lock().unwrap()["spuren"][0]["kette"]["eq"],
            json!([0.0, 0.5, 0.5])
        );
        let (b, fehler) = tat(
            &d,
            &puppe,
            json!({ "tat": "pegel", "clip": "a", "db": 6.0 }),
        );
        assert!(!fehler, "{b}");
        let letzte = puppe.geschrieben().pop().unwrap();
        assert!(letzte.0.contains("format=bearbeitung"));
        let rumpf: Value = serde_json::from_str(&letzte.1).unwrap();
        assert_eq!(rumpf, json!({ "tat": "pegel", "clip": "a", "gainDb": 6.0 }));
    }

    #[test]
    fn mcp_schnitt_loeschen_geht_nur_ueber_ueberschreiben() {
        let puppe = Projektpuppe::neu(flaeche());
        let d = dienst(&puppe, alle_rechte());
        for args in [
            json!({ "tat": "clipLoeschen", "clip": "a" }),
            json!({ "tat": "spurLoeschen", "spur": 2 }),
            json!({ "tat": "markeLoeschen", "marke": 1 }),
            json!({ "tat": "automationEntfernen", "bahn": "lane-a" }),
        ] {
            let (b, fehler) = tat(&d, &puppe, args);
            assert!(fehler, "{b}");
            assert_eq!(b["status"], "nur_ueberschreiben");
            assert_eq!(b["werkzeug"], "ueberschreiben");
        }
        assert!(
            puppe.rufe.lock().unwrap().is_empty(),
            "nichts gelesen, nichts geschrieben"
        );
        // Über ueberschreiben (dort fragt der Host) geht es - mit Revision.
        let (b, fehler) = rufe(
            &d,
            "ueberschreiben",
            json!({ "aktion": "spurLoeschen", "projekt": "Probe", "spur": 1, "erwartet": puppe.rev() }),
        );
        assert!(!fehler, "{b}");
        let sicht = puppe.sicht.lock().unwrap().clone();
        assert_eq!(liste(&sicht, "spuren").len(), 1);
        assert_eq!(
            liste(&sicht, "clips").len(),
            1,
            "die Clips der Spur gehen mit"
        );
        assert_eq!(sicht["clips"][0]["spur"], 0, "die Spur dahinter rückt auf");
        let (k, fehler) = rufe(
            &d,
            "ueberschreiben",
            json!({ "aktion": "clipLoeschen", "projekt": "Probe", "clip": "b", "erwartet": "rev1" }),
        );
        assert!(fehler);
        assert_eq!(k["status"], "konflikt");
        // Ohne bearbeiten kein ueberschreiben.
        let ohne = dienst(&puppe, rechte_ohne(Recht::Bearbeiten));
        let (r, fehler) = rufe(
            &ohne,
            "ueberschreiben",
            json!({ "aktion": "clipLoeschen", "projekt": "Probe", "clip": "b", "erwartet": puppe.rev() }),
        );
        assert!(fehler);
        assert_eq!(r["status"], "recht_fehlt");
        // Das Schema von ueberschreiben nennt die Aktionen des Schnitts.
        let liste_w = d.tools_list();
        let eintrag = liste_w["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["name"] == "ueberschreiben")
            .unwrap();
        let aktionen = eintrag["inputSchema"]["properties"]["aktion"]["enum"]
            .as_array()
            .unwrap();
        for aktion in SCHUTZ_AKTIONEN {
            assert!(
                aktionen.contains(&json!(aktion)),
                "{aktion} fehlt im Schema"
            );
        }
        assert!(
            aktionen.contains(&json!("hotcueErsetzen")),
            "die übrigen Aktionen bleiben"
        );
        assert!(eintrag["description"].as_str().unwrap().chars().count() <= 1_900);
    }

    #[test]
    fn mcp_automationspur_entfernen_ist_geschuetzt_und_erhaelt_referenzen() {
        let lane = json!({
            "id":"lane-a", "targetId":"t0", "effectId":"fx-a",
            "parameter":"mix", "enabled":true, "mode":"read", "points":[]
        });
        let puppe = Projektpuppe::neu(flaeche());
        puppe.sicht.lock().unwrap()["_automation"] = json!([lane]);
        let d = dienst(&puppe, alle_rechte());

        let (ungueltig, fehler) = tat(
            &d,
            &puppe,
            json!({ "tat":"automationEntfernen", "bahn":"lane-a" }),
        );
        assert!(fehler, "{ungueltig}");
        assert_eq!(ungueltig["status"], "nur_ueberschreiben");
        assert!(puppe.geschrieben().is_empty());

        puppe.sicht.lock().unwrap()["_patterns"] = json!([{
            "id":"pattern-a", "automationIds":["lane-a"]
        }]);
        let (referenziert, fehler) = rufe(
            &d,
            "ueberschreiben",
            json!({
                "aktion":"automationEntfernen", "projekt":"Probe",
                "erwartet":"rev1", "bahn":"lane-a"
            }),
        );
        assert!(fehler, "{referenziert}");
        assert_eq!(referenziert["status"], "referenziert");
        assert!(puppe.geschrieben().is_empty());

        puppe.sicht.lock().unwrap()["_patterns"] = json!([]);
        puppe.sicht.lock().unwrap()["_clips"] = json!([{
            "id":"clip-auto", "content":{"kind":"automation","automationId":"lane-a"}
        }]);
        let (clip_ref, fehler) = rufe(
            &d,
            "ueberschreiben",
            json!({
                "aktion":"automationEntfernen", "projekt":"Probe",
                "erwartet":"rev1", "bahn":"lane-a"
            }),
        );
        assert!(fehler, "{clip_ref}");
        assert_eq!(clip_ref["status"], "referenziert");
        assert!(puppe.geschrieben().is_empty());

        puppe.sicht.lock().unwrap()["_clips"] = json!([]);
        let (entfernt, fehler) = rufe(
            &d,
            "ueberschreiben",
            json!({
                "aktion":"automationEntfernen", "projekt":"Probe",
                "erwartet":"rev1", "bahn":"lane-a"
            }),
        );
        assert!(!fehler, "{entfernt}");
        assert_eq!(entfernt["bahnEntfernt"], "lane-a");
        assert_eq!(entfernt["aenderteIds"], json!(["lane-a"]));
        assert!(
            puppe.sicht.lock().unwrap()["_automation"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        let (pfad, rumpf) = puppe.geschrieben().pop().unwrap();
        assert!(pfad.contains("format=kanonisch"), "{pfad}");
        assert!(pfad.contains("erwartet=rev1"), "{pfad}");
        assert_eq!(
            serde_json::from_str::<Value>(&rumpf).unwrap()["automation"],
            json!([])
        );
        let eintrag = d.tools_list()["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|werkzeug| werkzeug["name"] == "ueberschreiben")
            .unwrap()
            .clone();
        assert!(eintrag["inputSchema"]["properties"]["bahn"].is_object());
        assert!(
            eintrag["inputSchema"]["properties"]["aktion"]["enum"]
                .as_array()
                .unwrap()
                .contains(&json!("automationEntfernen"))
        );
        assert!(
            eintrag["description"]
                .as_str()
                .unwrap()
                .contains("automationEntfernen")
        );
        assert!(
            !schema_bearbeiten()["properties"]["tat"]["enum"]
                .as_array()
                .unwrap()
                .contains(&json!("automationEntfernen"))
        );
    }

    #[test]
    fn mcp_rhythmusbahn_wird_stabil_und_revisionstreu_gesetzt() {
        let puppe = Projektpuppe::neu(flaeche());
        puppe.sicht.lock().unwrap()["_automation"] = json!([{
            "id":"lane-a", "targetId":"t0", "parameter":"mix",
            "effectId":"fx-a", "enabled":true, "mode":"read",
            "points":[{"id":"p0", "at":{"tick":0,"subTick":0}, "value":0.25, "curve":"linear"}]
        }]);
        puppe.sicht.lock().unwrap()["_effekte"] = json!([{
            "id":"fx-a", "kind":"echo", "enabled":true, "bypassed":false,
            "mix":0.5, "beats":1.0, "length":0.5, "damping":0.5, "parameters":{}
        }]);
        let d = dienst(&puppe, alle_rechte());
        let erwartet = puppe.rev();
        let (gesetzt, fehler) = tat(
            &d,
            &puppe,
            json!({
                "tat":"automationRhythmus", "erwartet":erwartet,
                "bahn":"lane-a", "spurId":"t0", "effektId":"fx-a", "parameter":"mix",
                "rhythmus":{"periode":{"tick":960,"subTick":0},"tiefe":0.75,"phase":0.25,"form":"sinus"}
            }),
        );
        assert!(!fehler, "{gesetzt}");
        assert_eq!(gesetzt["bahn"], "lane-a");
        assert_eq!(gesetzt["spurId"], "t0");
        assert_eq!(gesetzt["effektId"], "fx-a");
        let gespeichert = puppe.sicht.lock().unwrap()["_automation"][0]["rhythmus"].clone();
        assert_eq!(gespeichert["periode"]["tick"], 960);
        assert_eq!(gespeichert["tiefe"], 0.75);
        assert_eq!(gespeichert["phase"], 0.25);
        assert_eq!(gespeichert["form"], "sinus");
        assert!(puppe.geschrieben()[0].0.contains("erwartet=rev1"));

        let (ungueltig, fehler) = tat(
            &d,
            &puppe,
            json!({
                "tat":"automationRhythmus", "bahn":"lane-a", "spurId":"t0",
                "effektId":"fx-a", "parameter":"mix",
                "rhythmus":{"periode":{"tick":960,"subTick":0},"tiefe":1.5,"phase":0.0,"form":"sinus"}
            }),
        );
        assert!(fehler, "{ungueltig}");
        assert_eq!(ungueltig["status"], "grenze");
        assert_eq!(
            puppe.geschrieben().len(),
            1,
            "ungültige Grenze schrieb nichts"
        );

        let schema = schema_bearbeiten();
        assert!(
            schema["properties"]["tat"]["enum"]
                .as_array()
                .unwrap()
                .contains(&json!("automationRhythmus"))
        );
        assert!(schema["properties"]["rhythmus"]["properties"]["form"]["enum"].is_array());
    }

    #[test]
    fn mcp_effekt_entfernen_braucht_ueberschreiben_und_bestaetigt_die_id() {
        // Die kanonische Lesesicht muss den Effekt tatsächlich enthalten,
        // sonst weist der native Override-Handler die Ziel-ID korrekt ab.
        let mut sicht = flaeche();
        sicht["_effekte"] = json!([{
            "id": "fx-echo", "kind": "echo", "enabled": true,
            "bypassed": false, "mix": 0.25, "beats": 1.0,
            "length": 1.0, "damping": 0.5, "parameters": {}
        }]);
        let puppe = Projektpuppe::neu(sicht);
        let d = dienst(&puppe, alle_rechte());
        let erwartet = puppe.rev();
        let (nein, fehler) = tat(
            &d,
            &puppe,
            json!({
                "projekt":"Probe", "erwartet":erwartet, "tat":"effektEntfernen",
                "spurId":"t0", "effektId":"fx-echo"
            }),
        );
        assert!(fehler, "{nein}");
        assert_eq!(nein["status"], "nur_ueberschreiben");
        assert!(puppe.geschrieben().is_empty(), "ohne Nachfrage kein PUT");

        let (ja, fehler) = rufe(
            &d,
            "ueberschreiben",
            json!({
                "aktion":"effektEntfernen", "projekt":"Probe", "erwartet":erwartet,
                "spurId":"t0", "effektId":"fx-echo"
            }),
        );
        assert!(!fehler, "{ja}");
        assert_eq!(ja["effekteEntfernt"], json!(["fx-echo"]));
        assert!(
            puppe.sicht.lock().unwrap()["_effekte"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        let (pfad, rumpf) = puppe.geschrieben().pop().unwrap();
        assert!(pfad.contains("format=bearbeitung&erwartet=rev1"), "{pfad}");
        assert_eq!(
            serde_json::from_str::<Value>(&rumpf).unwrap(),
            json!({"tat":"effektEntfernen","spurId":"t0","effektId":"fx-echo"})
        );
        let liste = d.tools_list();
        let eintrag = liste["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["name"] == "ueberschreiben")
            .unwrap();
        let felder = &eintrag["inputSchema"]["properties"];
        assert_eq!(felder["spurId"]["type"], "string");
        assert_eq!(felder["effektId"]["type"], "string");

        let gueltig = json!({"isError":false,"structuredContent":{"effekteEntfernt":["fx-echo"]}});
        let falsch = json!({"isError":false,"structuredContent":{"effekteEntfernt":["fx-anders"]}});
        assert!(effekt_entfernung_bestaetigt(&gueltig, "fx-echo"));
        assert!(!effekt_entfernung_bestaetigt(&falsch, "fx-echo"));
        assert!(!effekt_entfernung_bestaetigt(&gueltig, "fx-fehlt"));
    }

    #[test]
    fn mcp_schnitt_ein_altformat_projekt_geht_mit_der_absicht_in_den_kanonischen_weg() {
        let puppe = Projektpuppe::neu(flaeche());
        *puppe.altformat.lock().unwrap() = true;
        let d = dienst(&puppe, alle_rechte());
        let (b, fehler) = tat(
            &d,
            &puppe,
            json!({ "tat": "markeSetzen", "takt": 8, "name": "Ende" }),
        );
        assert!(!fehler, "{b}");
        let schreiben = puppe.geschrieben();
        assert_eq!(
            schreiben.len(),
            1,
            "Die Engine migriert und schreibt dieselbe native Tat atomar"
        );
        assert!(
            schreiben[0].0.contains("format=bearbeitung&erwartet=rev1"),
            "die Tat schreibt auf die gelesene Revision"
        );
        assert_eq!(b["revision"], "rev2");
    }

    #[test]
    fn mcp_bearbeiten_schema_enthaelt_jede_tat_nur_einmal() {
        let schema = schema_bearbeiten();
        let taten = schema
            .pointer("/properties/tat/enum")
            .unwrap()
            .as_array()
            .unwrap();
        let mut gesehen = std::collections::HashSet::new();
        for tat in taten {
            assert!(gesehen.insert(tat), "doppelte Tat im Schema: {tat}");
        }
    }

    #[test]
    fn mcp_schnitt_anlegen_slices_automation_und_die_taten_der_engine() {
        let puppe = Projektpuppe::neu(json!({}));
        *puppe.gibt_es.lock().unwrap() = false;
        let d = dienst(&puppe, alle_rechte());
        let (b, fehler) = rufe(
            &d,
            "schnitt_bearbeiten",
            json!({ "projekt": "Probe", "tat": "anlegen", "bpm": 128, "spuren": 3 }),
        );
        assert!(!fehler, "{b}");
        assert_eq!(b["status"], "angelegt");
        assert!(puppe.geschrieben()[0].0.contains("erwartet=neu"));
        // Ein zweites Mal ersetzt es nichts.
        let (z, fehler) = rufe(
            &d,
            "schnitt_bearbeiten",
            json!({ "projekt": "Probe", "tat": "anlegen" }),
        );
        assert!(fehler);
        assert_eq!(z["status"], "projekt_vorhanden");

        *puppe.sicht.lock().unwrap() = flaeche();
        // Slices: Einsätze bei 2 s und 4 s der Quelle sind die Takte 1 und 2 des Clips a.
        *puppe.einsaetze.lock().unwrap() = vec![0.0, 2.0, 4.0, 30.0];
        let (s, fehler) = tat(
            &d,
            &puppe,
            json!({ "tat": "slicesTeilen", "clip": "a", "empfindlichkeit": 0.6 }),
        );
        assert!(!fehler, "{s}");
        assert_eq!(s["teile"], 3);
        assert!(
            puppe
                .rufe
                .lock()
                .unwrap()
                .iter()
                .any(|(_, p, _)| p.starts_with("/schnitt-slices?pfad=")
                    && p.contains("empfindlichkeit=0.6"))
        );

        // Ein Automationspunkt legt die Fahrt an; Takt 2 sind 7680 Ticks.
        let (a, fehler) = tat(
            &d,
            &puppe,
            json!({ "tat": "automationPunkt", "spur": 2, "takt": 2, "wert": 0.5 }),
        );
        assert!(!fehler, "{a}");
        assert_eq!(a["punkteDanach"], 1);
        let bahn = puppe.sicht.lock().unwrap()["_automation"][0].clone();
        assert_eq!(bahn["targetId"], "t1");
        assert_eq!(bahn["parameter"], "spurPegel");
        assert_eq!(bahn["points"][0]["at"]["tick"], 7680);
        let (l, _) = rufe(
            &d,
            "schnitt_lesen",
            json!({ "projekt": "Probe", "bereich": "automation" }),
        );
        assert_eq!(l["bahnen"][0]["spur"], 2);
        assert_eq!(l["bahnen"][0]["punkte"][0]["takt"], 2.0);
        let (w, fehler) = tat(
            &d,
            &puppe,
            json!({ "tat": "automationPunktLoeschen", "spur": 2, "takt": 2 }),
        );
        assert!(!fehler, "{w}");
        assert_eq!(w["punkteDanach"], 0);

        {
            let mut sicht = puppe.sicht.lock().unwrap();
            let mut bahnen = sicht["_automation"].as_array().cloned().unwrap_or_default();
            bahnen.push(json!({
                "id": "bahn1", "targetId": "t1", "parameter": "spurPegel",
                "enabled": true, "mode": "read", "points": []
            }));
            sicht["_automation"] = json!(bahnen);
        }

        // Die Taten der Engine gehen mit ihrem Wort und ihren Feldern hinaus.
        for (args, erwartet_rumpf, format) in [
            (
                json!({ "tat": "abschnittBilden", "clips": ["a", "b"], "name": "Strophe" }),
                json!({ "tat": "gruppieren", "clips": ["a", "b"], "name": "Strophe" }),
                "format=bearbeitung",
            ),
            (
                json!({ "tat": "polaritaet", "clip": "b", "umgekehrt": true }),
                json!({ "tat": "polaritaet", "clip": "b", "umgekehrt": true }),
                "format=bearbeitung",
            ),
            (
                json!({ "tat": "tonhoeheRendern", "clip": "b" }),
                json!({ "tat": "tonhoeheRendern", "clip": "b" }),
                "format=bearbeitung",
            ),
            (
                json!({ "tat": "wiederholen" }),
                json!({ "tat": "wiederholen" }),
                "format=bearbeitung",
            ),
            (
                json!({ "tat": "einfrieren", "spur": 2, "datei": "C:/x/s2.wav", "dauerS": 8.0 }),
                json!({ "spur": "t1", "aktion": "einfrieren", "datei": "C:/x/s2.wav", "dauerS": 8.0 }),
                "format=freeze",
            ),
            (
                json!({ "tat": "auftauen", "spur": 1 }),
                json!({ "spur": "t0", "aktion": "auftauen" }),
                "format=freeze",
            ),
            (
                json!({ "tat": "automationFahrt", "bahn": "bahn1", "modus": "write", "punkte": [{ "takt": 0, "wert": 1.0 }], "bisTakt": 4 }),
                json!({ "spur": "bahn1", "modus": "write", "punkte": [{ "takt": 0, "wert": 1.0 }], "bisTakt": 4 }),
                "format=automation",
            ),
        ] {
            let (b, fehler) = tat(&d, &puppe, args.clone());
            assert!(!fehler, "{args}: {b}");
            let letzte = puppe.geschrieben().pop().unwrap();
            assert!(letzte.0.contains(format), "{args}: {}", letzte.0);
            assert!(letzte.0.contains("sitzung=4711"));
            assert_eq!(
                serde_json::from_str::<Value>(&letzte.1).unwrap(),
                erwartet_rumpf,
                "{args}"
            );
        }
    }

    #[test]
    fn mcp_schnitt_bearbeiten_braucht_bearbeiten() {
        let puppe = Projektpuppe::neu(flaeche());
        let d = dienst(&puppe, rechte_ohne(Recht::Bearbeiten));
        let (b, fehler) = tat(&d, &puppe, json!({ "tat": "tempo", "bpm": 130 }));
        assert!(fehler);
        assert_eq!(b["status"], "recht_fehlt");
        assert!(puppe.rufe.lock().unwrap().is_empty());
        // Lesen geht mit der Vorgabe.
        let (l, fehler) = rufe(
            &dienst(&puppe, crate::Rechte::vorgabe()),
            "schnitt_lesen",
            json!({ "projekt": "Probe" }),
        );
        assert!(!fehler, "{l}");
    }
}
