//! `beat_rendern` (Recht `exportieren`): den Beat offline als Datei rechnen - das
//! Ohr ohne Echtzeit.
//!
//! `seqRendern` rechnet das bearbeitete Muster des globalen Sequenzers zu einer
//! WAV im Beat-Ordner der Engine und trägt sie mit ihrem exakten Tempo in die
//! Bibliothek ein; die Antwort `seqGerendert` nennt Pfad, Name, Dauer, Spitze und
//! Tempo.
//!
//! Mit `projekt` rechnet die Engine stattdessen ein gespeichertes Projekt des
//! Studios: den Stand auf der Platte, den mit `seqDeck` gewählten Sequenzer - mit
//! denselben Antworten. Das bearbeitete Muster des Live-Sequenzers spielt dann
//! keine Rolle und darf leer sein; ein leeres Projekt weist die Engine selbst bei
//! der Planfrage ab (`badRequest`), bevor ein Job entsteht.
//!
//! Takte sind Takte, Durchläufe sind Durchläufe: `takte` zählt musikalische
//! Takte ab Takt 1, `durchlaeufe` die Durchläufe der Folge (Kette oder spielendes
//! Muster) — in jeder Quelle dasselbe.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use crate::http::{Motor, url_kodieren};
use crate::live::{Antwort, DECKS, deck_arg, kanal_aktiv, sende_robust};
use crate::ws::Leitung;
use crate::zustand::{bereinige, db_von_linear, runde};
use crate::{Dienst, Jobstand, Recht, schloss};

const RENDER_FRIST: Duration = Duration::from_secs(180);
const LADE_FRIST: Duration = Duration::from_secs(60);
/// Wie lange die Planfrage höchstens dauert: Die Engine liest dafür ein Projekt
/// oder den Live-Stand und übersetzt die Folge, gerechnet wird nichts.
const PLAN_FRIST: Duration = Duration::from_secs(30);
/// Der bearbeitete Platz (ohne `projekt` und `seqDeck`) ist ein Takt; mehr als
/// sechzehn fasst die feste Reservierung des Rasterexports nicht.
const TAKTE_RASTER_MAX: i64 = 16;
/// Obergrenzen gegen Unsinn bei Projekt und Deck-Sequenzer; die wirkliche
/// Grenze ist der Arbeitsraum eines Renders, und die nennt der Plan.
const TAKTE_MAX: i64 = 4096;
const DURCHLAEUFE_MAX: i64 = 256;
const FELDER: [&str; 11] = [
    "stems",
    "projekt",
    "name",
    "takte",
    "durchlaeufe",
    "aufDeck",
    "seqDeck",
    "zielSpitzeDbfs",
    "familie",
    "nahtlos",
    "probe",
];
/// Wie lang ein Projektname höchstens ist (die Engine prüft ihn selbst noch einmal).
const PROJEKT_MAX: usize = 120;

pub fn schema_rendern() -> Value {
    json!({
        "type": "object",
        "properties": {
            "stems": {
                "type":"object","additionalProperties":false,
                "description":"Ein nativer Dateisatz aus einem Projektstand: Referenzmix, trockene Spuren/Gruppen, Sendreturns, Manifest und Summenprüfung. Kein aufDeck und keine Einzelnormalisierung. Gemeinsamer Master nur einmal auf dem Mix. Ohne projekt liest dies den vollständigen Live-Sequenzer statt des Rasterplatzes.",
                "properties":{
                    "erwarteteRevision":{"type":"integer","minimum":0,"description":"Optional: editRevision des kanonischen Projekts. Ein inzwischen geänderter Stand wird vor dem Render abgewiesen."},
                    "abgriff":{"type":"string","enum":["instrument","vorFader","nachKanal","mix"],"description":"mix: jede Spur, wie sie im Mixer klingt (Breite, Pan, Pumpen, Zugpegel), Effektpaar, Raum, Echo und Glanz als eigene Dateien; zusammen der Beat ohne Summenkette und Clubfilter. Die anderen drei sind der Spurklang ohne Mixer (Vorgabe nachKanal)."},
                    "master":{"type":"boolean"},
                    "einzelspuren":{"type":"boolean"},
                    "gruppen":{"type":"array","maxItems":32,"items":{"type":"object","additionalProperties":false,"required":["name","spuren"],"properties":{"name":{"type":"string"},"spuren":{"type":"array","items":{"type":"string"}}}}},
                    "sendSpuren":{"type":"array","items":{"type":"string"},"description":"Whitelist der Spur-IDs für den gemeinsamen Return; deren gespeicherte Sendpegel gelten. [] hält alles trocken. Fehlend übernimmt alle gespeicherten Sends; Bass/Kick durch gespeicherten Send 0 oder Ausschluss schützen."},
                    "tail":{"oneOf":[
                        {"type":"object","additionalProperties":false,"required":["art"],"properties":{"art":{"const":"abschneiden"}}},
                        {"type":"object","additionalProperties":false,"required":["art","sekunden"],"properties":{"art":{"const":"fest"},"sekunden":{"type":"number","minimum":0,"maximum":10}}},
                        {"type":"object","additionalProperties":false,"required":["art","dbfs","maxSekunden"],"properties":{"art":{"const":"schwellwert"},"dbfs":{"type":"number","minimum":-120,"maximum":-20},"maxSekunden":{"type":"number","minimum":0,"maximum":10}}}
                    ]}
                }
            },
            "seqDeck":{"type":"string","description":"Quellsequenzer: global (Vorgabe) oder Deck a bis p, unabhängig von aufDeck. Global ohne projekt ist es der bearbeitete Platz (ein Takt, ohne Kette); ein Deck ohne projekt ist sein Live-Stand: die Kette, wenn sie an ist, sonst sein spielendes Muster."},
            "zielSpitzeDbfs":{"type":"number","minimum":-24,"maximum":0,"description":"Ausdrückliche Sample-Spitzennormalisierung des Renders. Ohne Feld bleibt der Originalpegel; keine LUFS-Normalisierung. Ändert nur den Pegel, nie Länge, Quelle oder Umfang."},
            "familie":{"type":"boolean","description":"Nur auf Wunsch (Vorgabe aus): ein Familienmanifest <datei>.wav.familie.json neben dem Beat bzw. der Hauptdatei der Stems, mit Endprüfung und musikalischer Fassung. Gilt für Raster, projekt, seqDeck und stems; ohne Projektbezug bezeichnet der Masterinhalt die Fassung."},
            "nahtlos":{"type":"boolean","description":"Eine Datei, die ohne Loch und ohne Klick im Kreis läuft: ganze Durchläufe, der Ausklang liegt am Anfang statt als Fahne am Ende. Nur mit projekt oder seqDeck, nicht mit stems; takte nur als ganze Durchläufe."},
            "probe":{"type":"boolean","description":"Vorgabe true (mit aufDeck false): eine Datei zum Messen, Vergleichen, Nachhören. Sie liegt im Ordner der Messungen, steht nicht in der Bibliothek des Menschen, und ab 4 GB fallen dort die ältesten von selbst. false nur, wenn der Mensch die Datei behalten will: Dann bleibt sie für immer im Beat-Ordner, je Minute rund 23 MB, je Einzelspur noch einmal so viel."},
            "projekt": {
                "type": "string",
                "description": "Statt des Live-Sequenzers ein gespeichertes Projekt des Studios \
                                rechnen (Name wie in sequenzer_projekt): der Stand auf der \
                                Platte, der mit seqDeck gewählte Sequenzer (fehlend global) - \
                                spielendes Muster oder Kette."
            },
            "name": {
                "type": "string",
                "description": "Wunschname der Datei ohne Endung (Buchstaben, Ziffern, - und \
                                _). Fehlt er, nennt die Engine sie beat-<Datum>-<Zeit>."
            },
            "takte": {
                "type": "integer",
                "minimum": 1,
                "description": "Musikalische Takte zu vier Vierteln, ab Takt 1 - in jeder \
                                Quelle dasselbe. Beim bearbeiteten Platz 1 bis 16; mit \
                                projekt oder einem Deck läuft die Folge dafür weiter und \
                                endet am Taktende (160 Takte eines 160-Takt-Projekts sind \
                                das ganze Stück). Mit durchlaeufe zusammen nur, wenn beide \
                                dieselbe Länge nennen."
            },
            "durchlaeufe": {
                "type": "integer",
                "minimum": 1,
                "description": "Wie oft die ganze Folge läuft: die Kette, wenn sie an ist, \
                                sonst das spielende Muster; beim bearbeiteten Platz ist ein \
                                Durchlauf ein Takt. Ohne takte und durchlaeufe: ein \
                                Durchlauf bei projekt oder Deck, vier Takte beim \
                                bearbeiteten Platz. Vor dem Start nennt die Antwort im plan \
                                Takte, Durchläufe, Frames und Sekunden."
            },
            "aufDeck": {
                "type": "string",
                "enum": DECKS,
                "description": "Legt die fertige Datei auf dieses Deck. Es muss leer sein, und \
                                die Sitzung braucht zusätzlich das Recht spielen."
            }
        }
    })
}

/// Eine Zahl aus einem Ereignis, nur wenn sie endlich ist.
fn zahl_aus(ereignis: &Value, feld: &str) -> Option<f64> {
    ereignis
        .get(feld)
        .and_then(Value::as_f64)
        .filter(|x| x.is_finite())
}

/// Ein Wort aus einem Ereignis, nur wenn es eines der erwarteten ist.
fn wort_aus(ereignis: &Value, feld: &str, erlaubt: &[&str]) -> Option<String> {
    ereignis
        .get(feld)
        .and_then(Value::as_str)
        .filter(|wort| erlaubt.contains(wort))
        .map(str::to_string)
}

/// Ganz ohne Nachkommastellen, sonst mit höchstens dreien und Komma.
fn zahl_text(x: f64) -> String {
    let gerundet = runde(x, 3);
    if (gerundet - gerundet.round()).abs() < 1e-9 {
        format!("{}", gerundet.round() as i64)
    } else {
        format!("{gerundet}").replace('.', ",")
    }
}

/// „Gerechnet werden 160 Takte = 1 Durchlauf des Musters: 300 s (14400000 Frames),
/// dazu höchstens 10 s Ausklang.“ — die Länge als Satz, damit vier Durchläufe vorab
/// nicht wie vier Takte aussehen.
fn plan_satz(
    takte: f64,
    durchlaeufe: f64,
    umfang: Option<&str>,
    dauer_s: f64,
    frames: u64,
    ausklang_s: Option<f64>,
) -> String {
    let folge = match umfang {
        Some("kette") => " der Kette",
        Some("muster") => " des Musters",
        Some("platz") => " des bearbeiteten Platzes",
        _ => "",
    };
    let ausklang = ausklang_s.map_or_else(String::new, |s| {
        format!(", dazu höchstens {} s Ausklang", zahl_text(s))
    });
    format!(
        "Gerechnet werden {} {} = {} {}{folge}: {} s ({frames} Frames){ausklang}.",
        zahl_text(takte),
        if (takte - 1.0).abs() < 1e-9 {
            "Takt"
        } else {
            "Takte"
        },
        zahl_text(durchlaeufe),
        if (durchlaeufe - 1.0).abs() < 1e-9 {
            "Durchlauf"
        } else {
            "Durchläufe"
        },
        zahl_text(dauer_s),
    )
}

/// Was der Plan der Engine sagt — für die Antwort, den ersten Jobstand und das
/// Ergebnis. `None`, wenn die Antwort keine Länge nennt: Dann startet kein Render,
/// denn die Dauer gehört vor den Start.
pub fn plan_aus(ereignis: &Value) -> Option<Value> {
    if ereignis.get("type").and_then(Value::as_str) != Some("seqRenderPlan") {
        return None;
    }
    let frames = ereignis.get("frames").and_then(Value::as_u64)?;
    let dauer_s = zahl_aus(ereignis, "dauerS")?;
    let takte = zahl_aus(ereignis, "takte")?;
    let durchlaeufe = zahl_aus(ereignis, "durchlaeufe")?;
    let umfang = wort_aus(ereignis, "umfang", &["platz", "muster", "kette"]);
    let ausklang_s = zahl_aus(ereignis, "ausklangMaxS");
    let satz = plan_satz(
        takte,
        durchlaeufe,
        umfang.as_deref(),
        dauer_s,
        frames,
        ausklang_s,
    );
    Some(json!({
        "quelle": wort_aus(ereignis, "quelle", &["raster", "live", "projekt"]),
        "umfang": umfang,
        "takte": runde(takte, 3),
        "durchlaeufe": runde(durchlaeufe, 3),
        "takteJeDurchlauf": zahl_aus(ereignis, "takteJeDurchlauf").map(|x| runde(x, 3)),
        "frames": frames,
        "abtastrate": ereignis.get("abtastrate").and_then(Value::as_u64),
        "dauerS": runde(dauer_s, 3),
        "ausklangMaxS": ausklang_s.map(|x| runde(x, 2)),
        "bpm": zahl_aus(ereignis, "bpm").map(|x| runde(x, 2)),
        // Nur beim Stemexport: Abgriffe je Frame und die Schätzung der Rechenzeit am
        // langsamsten Zielrechner — vorab sichtbar, und die Frist des Jobs hängt daran.
        "abgriffe": ereignis.get("abgriffe").and_then(Value::as_u64),
        "schaetzungS": zahl_aus(ereignis, "schaetzungS").map(|x| runde(x, 1)),
        "satz": satz,
    }))
}

/// Die Frist eines Renders: fest für einen Beat; für Stems aus der Schätzung der Engine, dreimal so
/// lang wie geschätzt und mindestens zehn Minuten, höchstens sechs Stunden.
fn render_frist(stems: bool, schaetzung_s: Option<f64>) -> Duration {
    if !stems {
        return RENDER_FRIST;
    }
    let s = schaetzung_s
        .filter(|s| s.is_finite() && *s > 0.0)
        .unwrap_or(0.0);
    Duration::from_secs_f64((3.0 * s + 120.0).clamp(600.0, 6.0 * 3600.0))
}

pub fn render_ergebnis(ereignis: &Value) -> Value {
    let mut result = json!({
        "pfad": ereignis["pfad"],
        "name": bereinige(ereignis["name"].as_str().unwrap_or(""), 80),
        "dauerS": ereignis["dauerS"].as_f64().map(|x| runde(x, 2)),
        "spitzeDb": ereignis["spitze"].as_f64().and_then(db_von_linear),
        "bpm": ereignis["bpm"].as_f64().map(|x| runde(x, 2)),
        "inBibliothek": true,
    });
    if let Some(stems) = ereignis.get("stems").filter(|s| s.is_object()) {
        result["stems"] = stems.clone();
    }
    result
}

/// Die Arbeit des Jobs: rendern, nachmessen, auf Wunsch auf das Deck legen.
#[allow(clippy::too_many_arguments)]
fn render_lauf(
    leitung: &dyn Leitung,
    motor: &dyn Motor,
    felder: Value,
    auf_deck: Option<&str>,
    abbruch: &AtomicBool,
    exportauftrag: &crate::export_auftrag::Exportauftrag,
    progress: &dyn Fn(&str, &Value),
    frist: Duration,
) -> Result<Value, String> {
    if abbruch.load(Ordering::SeqCst) {
        return Err("vor dem Start abgebrochen".to_string());
    }
    let projekt = felder.get("projekt").cloned();
    let probe = felder.get("probe") == Some(&json!(true));
    let antwort = leitung.exportiere(
        "seqRendern",
        felder,
        &["seqGerendert", "error"],
        frist,
        &|bezug| exportauftrag.gestartet(bezug),
    );
    exportauftrag.antwort_ende(antwort.is_err());
    let ereignis = antwort.map_err(|e| e.satz())?;
    if ereignis.get("type").and_then(Value::as_str) != Some("seqGerendert") {
        return Err(format!(
            "{}: {}",
            ereignis
                .get("code")
                .and_then(Value::as_str)
                .unwrap_or("fehler"),
            bereinige(
                ereignis
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("Unbekannte Exportantwort"),
                300
            )
        ));
    }
    let mut aus = render_ergebnis(&ereignis);
    if probe {
        aus["probe"] = json!(true);
        aus["inBibliothek"] = json!(false);
        aus["hinweis"] = json!(
            "Eine Messung: Sie liegt für sich, steht nicht in der Bibliothek und wird von selbst gelöscht. Soll der Mensch die Datei behalten, noch einmal mit probe: false rechnen."
        );
    }
    aus["ergebnisstufen"] = json!({"angenommen":true,"rechnend":true,
        "gespeichert":true,"angewendet":false,"verifiziert":false});
    aus["verifikation"] = json!("Lautheit und True Peak der Datei; keine Hoerabnahme");
    progress("gespeichert", &aus);
    if let Some(nr) = exportauftrag.export_id() {
        aus["exportId"] = json!(nr);
    }
    if abbruch.load(Ordering::SeqCst) {
        if auf_deck.is_some() {
            aus["fehlenderSchritt"] =
                json!("Fertige Datei auf Zieldeck laden; nach Abbruch ausgelassen");
        }
        return Ok(aus);
    }
    if let Ok(answer) = motor.hole("/exporte/ziele")
        && answer.status == 200
        && let Some(path) = answer
            .wert()
            .get(if probe { "proben" } else { "beats" })
            .filter(|v| v.is_string())
    {
        aus["exportOrdner"] = path.clone();
    }
    if let Some(projekt) = projekt {
        aus["projekt"] = projekt;
    }
    let pfad = ereignis["pfad"].as_str().unwrap_or("").to_string();
    // Scheitert die Messung, bleibt das Ergebnis des Renders stehen - sie ist eine
    // Zugabe.
    if let Ok(antwort) = motor.hole(&format!("/schnitt-lautheit?pfad={}", url_kodieren(&pfad)))
        && antwort.status == 200
    {
        let wert = antwort.wert();
        let mut lautheit = serde_json::Map::new();
        for feld in ["integriertLufs", "truePeakDbtp", "spitzeDbfs", "bereichS"] {
            if let Some(x) = wert.get(feld).filter(|x| !x.is_null()) {
                lautheit.insert(feld.to_string(), x.clone());
            }
        }
        if !lautheit.is_empty() {
            aus["lautheit"] = Value::Object(lautheit);
            aus["ergebnisstufen"]["verifiziert"] = json!(
                aus["lautheit"]["integriertLufs"].is_number()
                    && aus["lautheit"]["truePeakDbtp"].is_number()
            );
            progress("gespeichert", &aus);
        }
    }
    if let Some(deck) = auf_deck {
        if abbruch.load(Ordering::SeqCst) {
            aus["fehlenderSchritt"] =
                json!("Fertige Datei auf Zieldeck laden; nach Abbruch ausgelassen");
            return Ok(aus);
        }
        match sende_robust(
            leitung,
            "loadTrack",
            json!({ "deck": deck, "path": pfad }),
            &["trackLoaded", "error"],
            LADE_FRIST,
            true,
        ) {
            Ok(Antwort::Ok(_)) => {
                aus["aufDeck"] = json!(deck);
                aus["ergebnisstufen"]["angewendet"] = json!(true);
                progress("angewendet", &aus);
            }
            Ok(Antwort::Absage { satz, .. }) => aus["aufDeckFehler"] = json!(satz),
            Err(fehler) => aus["aufDeckFehler"] = json!(fehler.satz()),
        }
        if aus.get("aufDeckFehler").is_some() {
            aus["fehlenderSchritt"] =
                json!(format!("Fertige Datei {} auf Deck {deck} laden", pfad));
        }
    }
    Ok(aus)
}

impl Dienst {
    pub(crate) fn beat_rendern(&self, args: &Value) -> Value {
        let Some(objekt) = args.as_object() else {
            return self.live_fehler("beat_rendern erwartet ein Objekt.", "ungueltig");
        };
        if let Some(fremd) = objekt.keys().find(|k| !FELDER.contains(&k.as_str())) {
            return self.live_fehler(
                &format!(
                    "beat_rendern kennt {fremd:?} nicht. Erlaubt sind {}. Gerechnet wird das \
                     bearbeitete Muster des globalen Sequenzers oder, mit projekt, ein \
                     gespeichertes Projekt des Studios.",
                    FELDER.join(", ")
                ),
                "ungueltig",
            );
        }
        let mut felder = json!({});
        if let Some(stems) = objekt.get("stems").filter(|s| !s.is_null()) {
            if !stems.is_object()
                || objekt.get("aufDeck").is_some_and(|v| !v.is_null())
                || objekt.get("zielSpitzeDbfs").is_some_and(|v| !v.is_null())
            {
                return self.live_fehler("stems ist ein Objekt; aufDeck und zielSpitzeDbfs dabei weglassen. Die Engine prüft Signalabgriff, Tail und Spur-IDs vor dem Job.", "ungueltig");
            }
            felder["stems"] = stems.clone();
        }
        match objekt.get("seqDeck").filter(|v| !v.is_null()) {
            None => {}
            Some(Value::String(d)) if d == "global" => {}
            Some(Value::String(d)) if DECKS.contains(&d.as_str()) => {
                felder["seqDeck"] = json!(d);
            }
            _ => return self.live_fehler("seqDeck ist global oder a bis p.", "ungueltig"),
        }
        // Die Familie nur auf ausdrücklichen Wunsch.
        match objekt.get("familie").filter(|v| !v.is_null()) {
            None | Some(Value::Bool(false)) => {}
            Some(Value::Bool(true)) => felder["familie"] = json!(true),
            Some(_) => return self.live_fehler("familie ist true oder false.", "ungueltig"),
        }
        // Ob die Quelle und die Takte dazu passen, sagt die Engine schon auf die Planfrage.
        match objekt.get("nahtlos").filter(|v| !v.is_null()) {
            None | Some(Value::Bool(false)) => {}
            Some(Value::Bool(true)) if felder.get("stems").is_some() => {
                return self.live_fehler(
                    "nahtlos gilt der einen Datei, nicht dem Stemsatz. Gerechnet wurde nichts.",
                    "ungueltig",
                );
            }
            Some(Value::Bool(true)) => felder["nahtlos"] = json!(true),
            Some(_) => return self.live_fehler("nahtlos ist true oder false.", "ungueltig"),
        }
        // Messungen liegen für sich, und ab Werk ist jeder Render eines Agenten eine. Ein Deck spielte eine Datei, die von
        // selbst verschwindet.
        let auf_ein_deck = objekt.get("aufDeck").is_some_and(|v| !v.is_null());
        felder["probe"] = match objekt.get("probe").filter(|v| !v.is_null()) {
            None => json!(!auf_ein_deck),
            Some(Value::Bool(true)) if auf_ein_deck => {
                return self.live_fehler(
                    "probe ist eine Datei auf Zeit und gehört auf kein Deck: probe oder aufDeck \
                     weglassen. Gerechnet wurde nichts.",
                    "ungueltig",
                );
            }
            Some(Value::Bool(wert)) => json!(wert),
            Some(_) => return self.live_fehler("probe ist true oder false.", "ungueltig"),
        };
        match objekt.get("zielSpitzeDbfs").filter(|v| !v.is_null()) {
            None => {}
            Some(v)
                if v.as_f64()
                    .is_some_and(|n| n.is_finite() && (-24.0..=0.0).contains(&n)) =>
            {
                felder["zielSpitzeDbfs"] = v.clone();
            }
            _ => {
                return self.live_fehler(
                    "zielSpitzeDbfs ist eine endliche Zahl von -24 bis 0.",
                    "ungueltig",
                );
            }
        }
        match objekt.get("projekt").filter(|p| !p.is_null()) {
            None => {}
            Some(Value::String(projekt))
                if !projekt.trim().is_empty() && projekt.chars().count() <= PROJEKT_MAX =>
            {
                felder["projekt"] = json!(projekt.trim());
            }
            Some(_) => {
                return self.live_fehler(
                    &format!(
                        "projekt ist der Name eines gespeicherten Projekts (höchstens \
                         {PROJEKT_MAX} Zeichen); sequenzer_projekt nennt sie."
                    ),
                    "ungueltig",
                );
            }
        }
        let aus_projekt = felder.get("projekt").is_some();
        match objekt.get("name").filter(|n| !n.is_null()) {
            None => {}
            Some(Value::String(name))
                if !name.is_empty()
                    && name.len() <= 64
                    && name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') =>
            {
                felder["name"] = json!(name);
            }
            Some(_) => {
                return self.live_fehler(
                    "name: Buchstaben, Ziffern, - und _, höchstens 64 Zeichen, ohne Endung.",
                    "ungueltig",
                );
            }
        }
        // Takte sind Takte, Durchläufe sind Durchläufe. Beim bearbeiteten Platz sind beide
        // höchstens sechzehn; sonst nennt die Engine die wirkliche Grenze im Plan.
        let raster = felder.get("stems").is_none()
            && felder.get("projekt").is_none()
            && felder.get("seqDeck").is_none();
        for (feld, hoechstens) in [
            ("takte", if raster { TAKTE_RASTER_MAX } else { TAKTE_MAX }),
            (
                "durchlaeufe",
                if raster {
                    TAKTE_RASTER_MAX
                } else {
                    DURCHLAEUFE_MAX
                },
            ),
        ] {
            match objekt.get(feld).filter(|t| !t.is_null()) {
                None => {}
                Some(wert) => match wert.as_i64().filter(|n| (1..=hoechstens).contains(n)) {
                    Some(zahl) => felder[feld] = json!(zahl),
                    None => {
                        let warum = if raster {
                            " (der bearbeitete Platz ist ein Takt; länger rechnet projekt \
                             oder ein Deck)"
                        } else {
                            ""
                        };
                        return self.live_fehler(
                            &format!("{feld} ist eine ganze Zahl von 1 bis {hoechstens}{warum}."),
                            "ungueltig",
                        );
                    }
                },
            }
        }
        let bild = match self.leitung_bild() {
            Ok(bild) => bild,
            Err(fehler) => return fehler,
        };
        let auf_deck = match objekt.get("aufDeck").filter(|d| !d.is_null()) {
            None => None,
            Some(_) => {
                if !self.rechte.hat(Recht::Spielen) {
                    return crate::werkzeug_fehler(
                        "aufDeck lädt ein Deck und braucht zusätzlich das Recht spielen. Ohne \
                         aufDeck geht der Render mit exportieren allein.",
                        self.mit_kopf("", None, "recht_fehlt", json!({ "recht": "spielen" })),
                    );
                }
                let (deck, index) = match deck_arg(args, "aufDeck") {
                    Ok(deck) => deck,
                    Err(satz) => return self.live_fehler(&satz, "ungueltig"),
                };
                if let Err(satz) = kanal_aktiv(&bild, &deck, index) {
                    return self.live_fehler(&satz, "kanal_inaktiv");
                }
                if bild.status["decks"][index]["hatTrack"] != false {
                    return self.live_fehler(
                        &format!(
                            "Auf Deck {deck} liegt ein Track: aufDeck lädt nur ein leeres Deck. \
                             Ohne aufDeck rendern und danach deck_laden mit dem Pfad aus dem \
                             Ergebnis."
                        ),
                        "deck_belegt",
                    );
                }
                Some(deck)
            }
        };
        // Ein Projekt liegt auf der Platte: Was der Live-Sequenzer gerade trägt, sagt
        // nichts darüber, ob es klingt - das prüft die Engine am Projekt selbst.
        if felder.get("stems").is_none()
            && !aus_projekt
            && felder.get("seqDeck").is_none()
            && bild
                .status
                .get("sequenzer")
                .is_some_and(crate::sequenzer::muster_leer)
        {
            return self.live_fehler(
                "Das bearbeitete Muster ist leer: Ein Render ergäbe Stille. sequenzer_muster \
                 setzt Schritte. Gesendet wurde nichts.",
                "muster_leer",
            );
        }

        // Erst der Plan: Was gerechnet würde, steht fest, bevor ein Job entsteht - und was
        // zu lang wäre oder sich widerspricht, lehnt die Engine hier mit einem Satz ab.
        // Gerechnet wird für die Frage nichts.
        let mut frage = json!({});
        for feld in [
            "projekt",
            "seqDeck",
            "takte",
            "durchlaeufe",
            "stems",
            "nahtlos",
        ] {
            if let Some(wert) = felder.get(feld) {
                frage[feld] = wert.clone();
            }
        }
        let plan = match self.sende_erwartet(
            "seqRenderPlanen",
            frage,
            &["seqRenderPlan", "error"],
            PLAN_FRIST,
        ) {
            Ok(Antwort::Ok(ereignis)) => match plan_aus(&ereignis) {
                Some(plan) => plan,
                None => {
                    return self.live_fehler(
                        "Die Engine nannte keinen Plan für diesen Render (Takte, Frames, \
                         Sekunden). Ohne ihn startet kein Render; gerechnet wurde nichts.",
                        "kein_plan",
                    );
                }
            },
            Ok(Antwort::Absage { satz, .. }) => return self.live_fehler(&satz, "abgelehnt"),
            Err(fehler) => return self.leitung_fehler(&fehler),
        };

        let generation =
            match self
                .zaehler
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            {
                Ok(vorher) => vorher + 1,
                Err(_) => {
                    return self.live_fehler(
                        "Keine weitere eindeutige Jobkennung verfuegbar.",
                        "gescheitert",
                    );
                }
            };
        let id = format!("{}-job-{generation}", self.sitzungs_id);
        let abbruch = Arc::new(AtomicBool::new(false));
        let ziel = felder["name"]
            .as_str()
            .or_else(|| felder["projekt"].as_str())
            .map_or_else(|| "beat".to_string(), |z| bereinige(z, 80));
        // Der erste Jobstand trägt den Plan schon: Wer `job_status` fragt, sieht
        // die Länge, bevor die Datei fertig ist.
        let mut erster = Jobstand::neu("beatRendern", &ziel);
        erster.zwischen = Some(json!({ "plan": plan.clone(), "stufe":"angenommen" }));
        schloss(&self.jobs).insert(id.clone(), erster);
        schloss(&self.laufend).insert(id.clone(), Arc::clone(&abbruch));
        let exportauftrag = crate::export_auftrag::Exportauftrag::neu(
            self.leitung.clone(),
            "muster",
            abbruch.clone(),
            self.jobs.clone(),
            &id,
        );
        schloss(&self.abbruchwege).insert(id.clone(), exportauftrag.clone());
        let leitung = Arc::clone(&self.leitung);
        let motor = Arc::clone(&self.motor);
        let tafel = Arc::clone(&self.jobs);
        let laufend = Arc::clone(&self.laufend);
        let abbruchwege = Arc::clone(&self.abbruchwege);
        let arbeitsauftrag = exportauftrag.clone();
        let jobid = id.clone();
        let plan_im_ergebnis = plan.clone();
        // Die Frist hängt beim Stemexport an der Schätzung des Plans.
        let frist = render_frist(
            felder.get("stems").is_some(),
            plan.get("schaetzungS").and_then(Value::as_f64),
        );
        let gestartet = std::thread::Builder::new().name(id.clone()).spawn(move || {
            if let Some(job) = schloss(&tafel).get_mut(&jobid) {
                job.zwischen.get_or_insert_with(|| json!({}))["stufe"] = json!("rechnend");
            }
            let ergebnis = render_lauf(
                leitung.as_ref(),
                motor.as_ref(),
                felder,
                auf_deck.as_deref(),
                &abbruch,
                &arbeitsauftrag,
                &|stage, result| {
                    if let Some(job) = schloss(&tafel).get_mut(&jobid) {
                        job.zwischen.get_or_insert_with(|| json!({}))["stufe"] = json!(stage);
                        job.ergebnis = Some(result.clone());
                    }
                },
                frist,
            )
            .map(|mut wert| {
                // Geplant und gerechnet nebeneinander: dauerS ist die Datei samt
                // Ausklang, plan.dauerS die Musik davor.
                wert["plan"] = plan_im_ergebnis;
                wert
            });
            arbeitsauftrag.beendet();
            // Erst die Laufliste, dann die Tafel - dieselbe Folge wie job_abbrechen.
            schloss(&laufend).remove(&jobid);
            let mut tafel = schloss(&tafel);
            let Some(stand) = tafel.get_mut(&jobid) else {
                return;
            };
            match ergebnis {
                    Ok(wert) => {
                        if stand.status == "abgebrochen" || abbruch.load(Ordering::SeqCst) {
                            stand.grund = Some("Der Abbruch kam zu spaet: Die Datei liegt; das Ergebnis nennt nachfolgende Aktionen.".into());
                        }
                        stand.status = if wert.get("fehlenderSchritt").is_some() { "unvollstaendig" } else { "fertig" };
                        stand.fortschritt = Some(1.0);
                        stand.zwischen = None;
                        stand.ergebnis = Some(wert);
                    }
                    Err(grund) => {
                        stand.status = if abbruch.load(Ordering::SeqCst) { "abgebrochen" } else { "gescheitert" };
                        stand.grund = Some(grund);
                    }
            }
            drop(tafel);
            schloss(&abbruchwege).remove(&jobid);
        });
        if let Err(grund) = gestartet {
            exportauftrag.beendet();
            schloss(&self.jobs).remove(&id);
            schloss(&self.laufend).remove(&id);
            schloss(&self.abbruchwege).remove(&id);
            return self.live_fehler(
                &format!("Der Adapter konnte keinen Arbeitsfaden starten: {grund}."),
                "gescheitert",
            );
        }
        self.werkzeug_ok(
            "",
            None,
            "laeuft",
            json!({ "jobId": id, "art": "beatRendern", "ziel": ziel, "plan": plan }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::beat::testbild::*;
    use crate::testhilfe::{Puppenleitung, bild_mit, lade_deck, rechte_ohne, rufe};
    use crate::ws::Bild;

    #[test]
    fn stem_manifest_bleibt_im_jobergebnis_und_schema_erklaert_die_abgriffe() {
        let manifest = json!({"version":1,"musikFrames":96000,"summenpruefung":{"bestanden":true}});
        let result = render_ergebnis(&json!({"pfad":"mix.wav","name":"Mix","stems":manifest}));
        assert_eq!(result["stems"], manifest);
        assert!(
            render_ergebnis(&json!({"pfad":"alt.wav"}))
                .get("stems")
                .is_none()
        );
        assert_eq!(
            schema_rendern()["properties"]["stems"]["properties"]["abgriff"]["enum"],
            json!(["instrument", "vorFader", "nachKanal", "mix"])
        );
    }

    #[test]
    fn renderoptionen_erreichen_den_bestehenden_renderweg_auch_bei_leerem_globalen_muster() {
        let (dienst, leitung) = mit(bild_mit(2));
        gerendert(&leitung);
        let (a, fehler) = rufe(
            &dienst,
            "beat_rendern",
            json!({"seqDeck":"b","zielSpitzeDbfs":-3.25}),
        );
        assert!(!fehler, "{a}");
        assert_eq!(ergebnis(&dienst, &a)["status"], "fertig");
        // Die Planfrage trägt nur Quelle und Länge; der Pegel geht nur an den Render.
        assert_eq!(
            leitung.gesendet(),
            [
                ("seqRenderPlanen".to_string(), json!({"seqDeck":"b"})),
                (
                    "seqRendern".to_string(),
                    json!({"seqDeck":"b","zielSpitzeDbfs":-3.25,"probe":true})
                ),
            ]
        );
    }

    fn mit_muster() -> Bild {
        let mut bild = bild_mit(2);
        bild.status["sequenzer"]["muster"][0][0] = json!(true);
        bild
    }

    /// `global` ist der Alias für die fehlende Adresse; auch mit Zielspitze
    /// bleiben Quelle und Längenwunsch identisch zum Render ohne Pegelfeld.
    #[test]
    fn global_alias_und_normalisierung_aendern_keine_laengenfelder() {
        let (dienst, leitung) = mit(mit_muster());
        gerendert(&leitung);
        for args in [
            json!({"takte": 4}),
            json!({"seqDeck": "global", "takte": 4, "zielSpitzeDbfs": -3}),
        ] {
            let (a, fehler) = rufe(&dienst, "beat_rendern", args);
            assert!(!fehler, "{a}");
            assert_eq!(a["plan"]["frames"], 360_000);
            assert_eq!(a["plan"]["dauerS"], 7.5);
            assert_eq!(ergebnis(&dienst, &a)["status"], "fertig");
        }
        assert_eq!(
            leitung.gesendet(),
            [
                ("seqRenderPlanen".to_string(), json!({"takte": 4})),
                ("seqRendern".to_string(), json!({"takte": 4, "probe": true})),
                ("seqRenderPlanen".to_string(), json!({"takte": 4})),
                (
                    "seqRendern".to_string(),
                    json!({"takte": 4, "zielSpitzeDbfs": -3, "probe": true})
                ),
            ]
        );
    }

    #[test]
    fn eine_globale_kette_fuellt_keinen_leeren_rasterplatz() {
        let mut bild = bild_mit(2);
        bild.status["sequenzer"]["kettenLaenge"] = json!(2);
        let (dienst, leitung) = mit(bild);
        for args in [
            json!({}),
            json!({"seqDeck": "global", "zielSpitzeDbfs": -3}),
        ] {
            let (a, fehler) = rufe(&dienst, "beat_rendern", args);
            assert!(fehler);
            assert_eq!(status_von(&a), "muster_leer");
        }
        assert!(leitung.gesendet().is_empty());
    }

    /// Die Antwort der Engine auf `seqRenderPlanen`; `mehr` ersetzt einzelne Felder der
    /// Vorgabe (vier Takte des bearbeiteten Platzes bei 128 BPM).
    fn geplant(leitung: &Puppenleitung, mehr: Value) {
        let mut plan = json!({
            "type": "seqRenderPlan", "id": 1, "quelle": "raster", "umfang": "platz",
            "takte": 4.0, "durchlaeufe": 4.0, "takteJeDurchlauf": 1.0,
            "frames": 360_000, "abtastrate": 48_000, "dauerS": 7.5,
            "ausklangMaxS": 2.0, "bpm": 128.0
        });
        if let (Some(ziel), Some(quelle)) = (plan.as_object_mut(), mehr.as_object()) {
            for (feld, wert) in quelle {
                ziel.insert(feld.clone(), wert.clone());
            }
        }
        leitung.antwortet("seqRenderPlanen", plan);
    }

    fn gerendert(leitung: &Puppenleitung) {
        geplant(leitung, json!({}));
        leitung.antwortet(
            "seqRendern",
            json!({
                "type": "seqGerendert", "id": 1, "pfad": "C:/beats/drop.wav", "name": "drop.wav",
                "dauerS": 7.7512, "spitze": 0.5, "bpm": 128.0
            }),
        );
    }

    /// Wartet auf das Ende eines Jobs (der Faden antwortet an der Puppe sofort).
    fn ergebnis(dienst: &Dienst, antwort: &Value) -> Value {
        let id = antwort["jobId"].as_str().expect("jobId").to_string();
        for _ in 0..400 {
            let (stand, _) = rufe(dienst, "job_status", json!({ "jobId": id }));
            if stand["status"] != "laeuft" {
                return stand;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("der Job endet nicht");
    }

    #[test]
    fn mcp_beats_rendern_ist_ein_job_und_nennt_pfad_dauer_spitze_und_tempo() {
        let (dienst, leitung) = mit(mit_muster());
        gerendert(&leitung);
        let (a, fehler) = rufe(
            &dienst,
            "beat_rendern",
            json!({ "name": "drop", "takte": 4, "probe": false }),
        );
        assert!(!fehler, "{a}");
        assert_eq!(status_von(&a), "laeuft");
        let stand = ergebnis(&dienst, &a);
        assert_eq!(stand["status"], "fertig", "{stand}");
        let e = &stand["ergebnis"];
        assert_eq!(e["pfad"], "C:/beats/drop.wav");
        assert_eq!(e["dauerS"], 7.75);
        assert_eq!(e["spitzeDb"], -6.0);
        assert_eq!(e["bpm"], 128.0);
        assert_eq!(e["inBibliothek"], true);
        assert_eq!(
            e["exportId"], 1001,
            "von der Startquittung, nicht aus einer globalen Liste"
        );
        assert!(e.get("aufDeck").is_none());
        // Geplant und gerechnet nebeneinander.
        assert_eq!(e["plan"]["frames"], 360_000);
        assert_eq!(a["plan"]["dauerS"], 7.5);
        assert_eq!(
            leitung.gesendet(),
            [
                ("seqRenderPlanen".to_string(), json!({ "takte": 4 })),
                (
                    "seqRendern".to_string(),
                    json!({ "name": "drop", "takte": 4, "probe": false })
                ),
            ]
        );
    }

    #[test]
    fn mcp_zu_spaeter_beatcancel_behaelt_fertige_datei_und_startet_keinen_deckload() {
        let leitung = Arc::new(Puppenleitung::neu(mit_muster()));
        gerendert(&leitung);
        let abbruch = Arc::new(AtomicBool::new(false));
        let flag = abbruch.clone();
        leitung.wirkt(move |typ, _, _| {
            if typ == "seqRendern" {
                flag.store(true, Ordering::SeqCst);
            }
        });
        let tafel = Arc::new(std::sync::Mutex::new(std::collections::HashMap::from([(
            "eigen".into(),
            Jobstand::neu("beatRendern", "eigen"),
        )])));
        let auftrag = crate::export_auftrag::Exportauftrag::neu(
            leitung.clone(),
            "muster",
            abbruch.clone(),
            tafel,
            "eigen",
        );
        let motor = crate::testhilfe::Puppenmotor::default();
        let wert = render_lauf(
            leitung.as_ref(),
            &motor,
            json!({}),
            Some("b"),
            &abbruch,
            &auftrag,
            &|_, _| {},
            RENDER_FRIST,
        )
        .unwrap();
        assert_eq!(
            wert["pfad"], "C:/beats/drop.wav",
            "fertiger Dateicommit bleibt sichtbar"
        );
        assert_eq!(arten(&leitung), ["seqRendern", "exportAbbrechen"]);
        assert!(wert.get("aufDeck").is_none());
        assert_eq!(
            motor.rufzahl("GET"),
            0,
            "nach spaetem Cancel keine Nachmessung"
        );
    }

    #[test]
    fn stemfrist_haengt_an_der_schaetzung_der_engine() {
        assert_eq!(render_frist(false, Some(5_000.0)), RENDER_FRIST);
        assert_eq!(render_frist(true, None), Duration::from_secs(600));
        assert_eq!(render_frist(true, Some(10.0)), Duration::from_secs(600));
        assert_eq!(
            render_frist(true, Some(1_000.0)),
            Duration::from_secs(3_120)
        );
        assert_eq!(render_frist(true, Some(f64::NAN)), Duration::from_secs(600));
        assert_eq!(render_frist(true, Some(1e9)), Duration::from_secs(6 * 3600));
        let plan = plan_aus(&json!({
            "type":"seqRenderPlan","frames":96000,"dauerS":2.0,"takte":1.0,"durchlaeufe":1.0,
            "abgriffe":40,"schaetzungS":12.34
        }))
        .unwrap();
        assert_eq!(plan["abgriffe"], 40);
        assert_eq!(plan["schaetzungS"], 12.3);
    }

    #[test]
    fn mcp_beats_rendern_rechnet_ein_gespeichertes_projekt_des_studios() {
        let (dienst, leitung) = mit(bild_mit(2));
        gerendert(&leitung);
        let (leer, fehler) = rufe(&dienst, "beat_rendern", json!({ "takte": 2 }));
        assert!(fehler);
        assert_eq!(status_von(&leer), "muster_leer");
        assert!(leitung.gesendet().is_empty(), "nichts geht hinaus");

        let (a, fehler) = rufe(
            &dienst,
            "beat_rendern",
            json!({ "projekt": " Mein Beat ", "takte": 2, "name": "studio-eins" }),
        );
        assert!(!fehler, "{a}");
        assert_eq!(a["ziel"], "studio-eins");
        let stand = ergebnis(&dienst, &a);
        assert_eq!(stand["status"], "fertig", "{stand}");
        assert_eq!(stand["ergebnis"]["projekt"], "Mein Beat");
        assert_eq!(stand["ergebnis"]["pfad"], "C:/beats/drop.wav");
        assert_eq!(
            leitung.gesendet(),
            [
                (
                    "seqRenderPlanen".to_string(),
                    json!({ "projekt": "Mein Beat", "takte": 2 })
                ),
                (
                    "seqRendern".to_string(),
                    json!({ "projekt": "Mein Beat", "takte": 2, "name": "studio-eins", "probe": true })
                ),
            ]
        );
        // Ohne Wunschname heisst der Job nach dem Projekt.
        let (b, _) = rufe(&dienst, "beat_rendern", json!({ "projekt": "Mein Beat" }));
        assert_eq!(b["ziel"], "Mein Beat");
        ergebnis(&dienst, &b);
        // Ein leerer oder überlanger Name geht nicht hinaus.
        let vorher = leitung.gesendet().len();
        for args in [
            json!({ "projekt": "  " }),
            json!({ "projekt": 7 }),
            json!({ "projekt": "x".repeat(121) }),
        ] {
            let (r, fehler) = rufe(&dienst, "beat_rendern", args.clone());
            assert!(fehler, "{args}");
            assert_eq!(status_von(&r), "ungueltig", "{args}");
        }
        assert_eq!(leitung.gesendet().len(), vorher);
        // Die Absage der Engine (leeres Projekt, unbekannter Name) steht im Job.
        leitung.antwortet(
            "seqRendern",
            json!({ "type": "error", "id": 1, "code": "badRequest", "message": "Das Projekt ist leer" }),
        );
        let (c, _) = rufe(&dienst, "beat_rendern", json!({ "projekt": "leer" }));
        let stand = ergebnis(&dienst, &c);
        assert_eq!(stand["status"], "gescheitert");
        assert!(
            stand["grund"]
                .as_str()
                .expect("Grund")
                .contains("Das Projekt ist leer")
        );
    }

    #[test]
    fn mcp_beats_rendern_legt_nur_auf_ein_leeres_deck_und_braucht_dafuer_spielen() {
        let mut bild = mit_muster();
        lade_deck(&mut bild, 0, "Track", true);
        let (dienst, leitung) = mit(bild);
        gerendert(&leitung);
        let (belegt, fehler) = rufe(&dienst, "beat_rendern", json!({ "aufDeck": "a" }));
        assert!(fehler);
        assert_eq!(status_von(&belegt), "deck_belegt");
        assert!(leitung.gesendet().is_empty(), "nichts geht hinaus");
        // Auf das leere Deck b geht es: erst rendern, dann laden.
        let (a, fehler) = rufe(&dienst, "beat_rendern", json!({ "aufDeck": "b" }));
        assert!(!fehler, "{a}");
        let stand = ergebnis(&dienst, &a);
        assert_eq!(stand["ergebnis"]["aufDeck"], "b", "{stand}");
        assert_eq!(
            arten(&leitung),
            ["seqRenderPlanen", "seqRendern", "loadTrack"]
        );
        assert_eq!(
            leitung.gesendet()[2].1,
            json!({ "deck": "b", "path": "C:/beats/drop.wav" })
        );
        // Ohne spielen: der Render ja, aufDeck nein.
        let (ohne, leitung) = mit_rechten(mit_muster(), rechte_ohne(Recht::Spielen));
        let (r, fehler) = rufe(&ohne, "beat_rendern", json!({ "aufDeck": "b" }));
        assert!(fehler);
        assert_eq!(status_von(&r), "recht_fehlt");
        assert!(leitung.gesendet().is_empty());
        gerendert(&leitung);
        let (ok, fehler) = rufe(&ohne, "beat_rendern", json!({}));
        assert!(!fehler, "{ok}");
        assert_eq!(ergebnis(&ohne, &ok)["status"], "fertig");
    }

    #[test]
    fn fertiger_render_mit_deckfehler_bleibt_verwertbar_und_unvollstaendig() {
        let (dienst, leitung) = mit(mit_muster());
        gerendert(&leitung);
        leitung.antwortet(
            "loadTrack",
            json!({"type":"error","id":1,"code":"ladeFehler","message":"Ziel belegt"}),
        );
        let (reply, error) = rufe(&dienst, "beat_rendern", json!({"aufDeck":"b"}));
        assert!(!error, "{reply}");
        let job = ergebnis(&dienst, &reply);
        assert_eq!(job["status"], "unvollstaendig");
        assert_eq!(job["ergebnis"]["pfad"], "C:/beats/drop.wav");
        assert_eq!(job["ergebnisstufen"]["gespeichert"], true);
        assert_eq!(job["ergebnisstufen"]["angewendet"], false);
        assert!(job["fehlenderSchritt"].as_str().unwrap().contains("Deck b"));
    }

    #[test]
    fn mcp_beats_rendern_lehnt_leeres_muster_falsche_angaben_und_fehlendes_recht_ab() {
        let (dienst, leitung) = mit(bild_mit(2));
        let (leer, fehler) = rufe(&dienst, "beat_rendern", json!({}));
        assert!(fehler);
        assert_eq!(status_von(&leer), "muster_leer");
        let (dienst2, leitung2) = mit(mit_muster());
        for args in [
            json!({ "takte": 17 }),
            json!({ "name": "a/b" }),
            json!({ "seqDeck": "q" }),
            json!({ "zielSpitzeDbfs": 1 }),
        ] {
            let (a, fehler) = rufe(&dienst2, "beat_rendern", args.clone());
            assert!(fehler, "{args}");
            assert_eq!(status_von(&a), "ungueltig", "{args}");
        }
        assert!(leitung.gesendet().is_empty() && leitung2.gesendet().is_empty());
        let (ohne, _) = mit_rechten(mit_muster(), rechte_ohne(Recht::Exportieren));
        let (r, fehler) = rufe(&ohne, "beat_rendern", json!({}));
        assert!(fehler);
        assert_eq!(status_von(&r), "recht_fehlt");
        // Eine Absage der Engine beim Rechnen steht im Job, nicht im Ruf.
        geplant(&leitung2, json!({}));
        leitung2.antwortet(
            "seqRendern",
            json!({ "type": "error", "id": 1, "code": "ladeFehler", "message": "Platte voll" }),
        );
        let (a, _) = rufe(&dienst2, "beat_rendern", json!({}));
        let stand = ergebnis(&dienst2, &a);
        assert_eq!(stand["status"], "gescheitert");
        assert!(
            stand["grund"]
                .as_str()
                .expect("Grund")
                .contains("Platte voll")
        );
    }

    /// `nahtlos` geht an Plan und Render, weil schon der Plan absagt, was nicht herumkommt. Mit `stems` und als Text
    /// geht nichts hinaus.
    #[test]
    fn beat_rendern_reicht_nahtlos_an_plan_und_render_durch() {
        assert_eq!(schema_rendern()["properties"]["nahtlos"]["type"], "boolean");
        for (wert, soll) in [
            (
                json!(true),
                json!({"projekt":"Beat","durchlaeufe":2,"nahtlos":true}),
            ),
            (json!(false), json!({"projekt":"Beat","durchlaeufe":2})),
        ] {
            let (dienst, leitung) = mit(bild_mit(2));
            gerendert(&leitung);
            let args = json!({"projekt":"Beat","durchlaeufe":2,"nahtlos":wert});
            let (a, fehler) = rufe(&dienst, "beat_rendern", args);
            assert!(!fehler, "{a}");
            assert_eq!(ergebnis(&dienst, &a)["status"], "fertig");
            assert_eq!(
                leitung.gesendet(),
                [
                    ("seqRenderPlanen".to_string(), soll.clone()),
                    ("seqRendern".to_string(), {
                        let mut mit = soll;
                        mit["probe"] = json!(true);
                        mit
                    }),
                ]
            );
        }
        let (dienst, leitung) = mit(bild_mit(2));
        for args in [
            json!({"projekt":"Beat","nahtlos":"ja"}),
            json!({"projekt":"Beat","nahtlos":true,"stems":{}}),
        ] {
            let (a, fehler) = rufe(&dienst, "beat_rendern", args.clone());
            assert!(fehler, "{args}");
            assert_eq!(status_von(&a), "ungueltig", "{args}");
        }
        assert!(leitung.gesendet().is_empty());
    }

    /// Ab Werk ist ein Render eine Messung. Das Feld reist nur mit dem Render, nicht mit der Planfrage, und das Ergebnis
    /// sagt, dass sie nicht in der Bibliothek steht. Auf ein Deck darf sie nicht: Sie verschwindet von selbst.
    #[test]
    fn beat_rendern_reicht_probe_nur_an_den_render_und_nennt_sie_im_ergebnis() {
        let feld = &schema_rendern()["properties"]["probe"];
        assert_eq!(feld["type"], "boolean");
        assert!(feld["description"].as_str().unwrap().contains("Bibliothek"));
        for (wert, soll, in_bibliothek) in [
            (json!(true), json!({"projekt":"Beat","probe":true}), false),
            (json!(null), json!({"projekt":"Beat","probe":true}), false),
            (json!(false), json!({"projekt":"Beat","probe":false}), true),
        ] {
            let (dienst, leitung) = mit(bild_mit(2));
            gerendert(&leitung);
            let args = json!({"projekt":"Beat","probe":wert});
            let (a, fehler) = rufe(&dienst, "beat_rendern", args);
            assert!(!fehler, "{a}");
            let stand = ergebnis(&dienst, &a);
            assert_eq!(stand["status"], "fertig");
            assert_eq!(stand["ergebnis"]["inBibliothek"], in_bibliothek, "{stand}");
            assert_eq!(stand["ergebnis"].get("probe").is_some(), !in_bibliothek);
            assert_eq!(
                leitung.gesendet(),
                [
                    ("seqRenderPlanen".to_string(), json!({"projekt":"Beat"})),
                    ("seqRendern".to_string(), soll),
                ]
            );
        }
        let (dienst, leitung) = mit(bild_mit(2));
        for args in [
            json!({"projekt":"Beat","probe":"ja"}),
            json!({"projekt":"Beat","probe":true,"aufDeck":"b"}),
        ] {
            let (a, fehler) = rufe(&dienst, "beat_rendern", args.clone());
            assert!(fehler, "{args}");
            assert_eq!(status_von(&a), "ungueltig", "{args}");
        }
        assert!(leitung.gesendet().is_empty());
    }

    #[test]
    fn schema_nennt_takte_und_durchlaeufe_getrennt() {
        let schema = schema_rendern();
        let feld = |name: &str| schema["properties"][name].clone();
        assert_eq!(feld("takte")["type"], "integer");
        assert_eq!(feld("takte")["minimum"], 1);
        assert_eq!(feld("durchlaeufe")["type"], "integer");
        assert_eq!(feld("durchlaeufe")["minimum"], 1);
        let text = |name: &str| feld(name)["description"].as_str().unwrap_or("").to_string();
        assert!(
            text("takte").contains("Musikalische Takte"),
            "{}",
            text("takte")
        );
        assert!(
            text("takte").contains("160 Takte"),
            "das ganze Stück ist erreichbar: {}",
            text("takte")
        );
        assert!(
            text("durchlaeufe").contains("Kette"),
            "{}",
            text("durchlaeufe")
        );
        assert!(
            text("zielSpitzeDbfs").contains("nur den Pegel"),
            "{}",
            text("zielSpitzeDbfs")
        );
        assert!(
            !text("seqDeck")
                .contains("Auch ohne projekt wird die gewählte Live-Adresse samt Kette"),
            "global ohne projekt ist der bearbeitete Platz, nicht die Kette"
        );
        // Kontrolle: Der Melder findet den gesuchten Satz, wo er steht.
        assert!(
            "Wie viele Takte gerechnet werden, 1 bis 16 (Vorgabe 4)."
                .contains("1 bis 16 (Vorgabe 4)")
        );
        assert!(!text("takte").contains("1 bis 16 (Vorgabe 4)"));
        assert!(FELDER.contains(&"durchlaeufe"));
    }

    /// Bei einem Projekt sind 160 Takte erlaubt (die Grenze nennt die Engine), beim
    /// bearbeiteten Platz bleiben es sechzehn.
    #[test]
    fn durchlaeufe_und_takte_gehen_unveraendert_an_plan_und_render() {
        let (dienst, leitung) = mit(bild_mit(2));
        gerendert(&leitung);
        let (a, fehler) = rufe(
            &dienst,
            "beat_rendern",
            json!({ "projekt": "Mein Beat", "durchlaeufe": 4, "name": "vier" }),
        );
        assert!(!fehler, "{a}");
        ergebnis(&dienst, &a);
        assert_eq!(
            leitung.gesendet(),
            [
                (
                    "seqRenderPlanen".to_string(),
                    json!({ "projekt": "Mein Beat", "durchlaeufe": 4 })
                ),
                (
                    "seqRendern".to_string(),
                    json!({ "projekt": "Mein Beat", "durchlaeufe": 4, "name": "vier", "probe": true })
                ),
            ]
        );
        let (b, fehler) = rufe(
            &dienst,
            "beat_rendern",
            json!({ "seqDeck": "b", "takte": 160 }),
        );
        assert!(!fehler, "{b}");
        ergebnis(&dienst, &b);
        assert_eq!(
            leitung.gesendet()[2],
            (
                "seqRenderPlanen".to_string(),
                json!({ "seqDeck": "b", "takte": 160 })
            )
        );
        // Beim bearbeiteten Platz bleiben es höchstens sechzehn - für beide Felder.
        let (dienst2, leitung2) = mit(mit_muster());
        for args in [json!({ "takte": 160 }), json!({ "durchlaeufe": 17 })] {
            let (r, fehler) = rufe(&dienst2, "beat_rendern", args.clone());
            assert!(fehler, "{args}");
            assert_eq!(status_von(&r), "ungueltig", "{args}");
        }
        for args in [
            json!({ "projekt": "P", "takte": 0 }),
            json!({ "projekt": "P", "durchlaeufe": 257 }),
            json!({ "projekt": "P", "durchlaeufe": 1.5 }),
        ] {
            let (r, fehler) = rufe(&dienst2, "beat_rendern", args.clone());
            assert!(fehler, "{args}");
            assert_eq!(status_von(&r), "ungueltig", "{args}");
        }
        assert!(leitung2.gesendet().is_empty(), "nichts geht hinaus");
    }

    /// 160 Takte mal ein Durchlauf sind die volle Dauer.
    #[test]
    fn dauer_steht_vor_dem_rendern_in_antwort_und_erstem_jobstand() {
        let (dienst, leitung) = mit(bild_mit(2));
        gerendert(&leitung);
        geplant(
            &leitung,
            json!({
                "quelle": "projekt", "umfang": "muster", "takte": 160.0, "durchlaeufe": 1.0,
                "takteJeDurchlauf": 160.0, "frames": 14_400_000, "dauerS": 300.0,
                "ausklangMaxS": 10.0, "bpm": 128.0
            }),
        );
        // Der Render hält an, bis der erste Jobstand gelesen ist.
        let (frei, warte) = std::sync::mpsc::channel::<()>();
        leitung.wirkt(move |typ, _, _| {
            if typ == "seqRendern" {
                let _ = warte.recv_timeout(Duration::from_secs(5));
            }
        });
        let (a, fehler) = rufe(
            &dienst,
            "beat_rendern",
            json!({ "projekt": "Lang", "takte": 160, "durchlaeufe": 1 }),
        );
        assert!(!fehler, "{a}");
        assert_eq!(a["plan"]["takte"], 160.0);
        assert_eq!(a["plan"]["durchlaeufe"], 1.0);
        assert_eq!(a["plan"]["frames"], 14_400_000);
        assert_eq!(a["plan"]["dauerS"], 300.0);
        assert_eq!(a["plan"]["umfang"], "muster");
        let satz = a["plan"]["satz"].as_str().expect("Satz");
        assert!(
            satz.contains("160 Takte = 1 Durchlauf des Musters: 300 s (14400000 Frames)"),
            "{satz}"
        );
        let (erster, _) = rufe(&dienst, "job_status", json!({ "jobId": a["jobId"] }));
        assert_eq!(erster["status"], "laeuft", "{erster}");
        assert_eq!(erster["zwischenstand"]["plan"]["dauerS"], 300.0, "{erster}");
        assert_eq!(erster["zwischenstand"]["plan"]["frames"], 14_400_000);
        frei.send(()).expect("der Render wartet");
        let ende = ergebnis(&dienst, &a);
        assert_eq!(ende["status"], "fertig", "{ende}");
        assert_eq!(ende["ergebnis"]["plan"]["takte"], 160.0);
        assert_eq!(
            ende["ergebnis"]["dauerS"], 7.75,
            "die Puppe meldet ihre eigene Datei"
        );
    }

    /// Nennt die Antwort keine Länge, startet ebenfalls nichts.
    #[test]
    fn ein_abgelehnter_plan_startet_keinen_render() {
        let (dienst, leitung) = mit(bild_mit(2));
        gerendert(&leitung);
        leitung.antwortet(
            "seqRenderPlanen",
            json!({
                "type": "error", "id": 1, "code": "badRequest",
                "message": "Der Render (160 Takte = 1 Durchlauf des Musters bei 128 BPM, 300,00 s) ist zu lang für einen Render am Stück"
            }),
        );
        let (a, fehler) = rufe(
            &dienst,
            "beat_rendern",
            json!({ "projekt": "Lang", "takte": 160 }),
        );
        assert!(fehler, "{a}");
        assert_eq!(status_von(&a), "abgelehnt");
        assert!(a.get("jobId").is_none());
        let text = crate::testhilfe::rufe_text(
            &dienst,
            "beat_rendern",
            json!({ "projekt": "Lang", "takte": 160 }),
        );
        assert!(text.contains("zu lang"), "{text}");
        assert_eq!(arten(&leitung), ["seqRenderPlanen", "seqRenderPlanen"]);
        // Eine Antwort ohne Länge ist kein Plan.
        leitung.antwortet("seqRenderPlanen", json!({ "type": "ok", "id": 1 }));
        let (b, fehler) = rufe(&dienst, "beat_rendern", json!({ "projekt": "Lang" }));
        assert!(fehler, "{b}");
        assert_eq!(status_von(&b), "kein_plan");
        assert!(
            !arten(&leitung).iter().any(|art| art == "seqRendern"),
            "kein Render ohne Plan"
        );
    }

    /// Der Plan als Satz: ganze Zahlen ohne Komma, gebrochene mit; vier
    /// Durchläufe stehen da als Durchläufe, nicht als Takte.
    #[test]
    fn plan_satz_unterscheidet_takte_und_durchlaeufe() {
        let plan = plan_aus(&json!({
            "type": "seqRenderPlan", "id": 1, "quelle": "projekt", "umfang": "kette",
            "takte": 640.0, "durchlaeufe": 4.0, "takteJeDurchlauf": 160.0,
            "frames": 57_600_000, "abtastrate": 48_000, "dauerS": 1200.0,
            "ausklangMaxS": 10.0, "bpm": 128.0
        }))
        .expect("Plan");
        assert_eq!(
            plan["satz"],
            "Gerechnet werden 640 Takte = 4 Durchläufe der Kette: 1200 s (57600000 Frames), \
             dazu höchstens 10 s Ausklang."
        );
        let teil = plan_aus(&json!({
            "type": "seqRenderPlan", "takte": 6.0, "durchlaeufe": 1.5,
            "frames": 576_000, "dauerS": 12.0, "umfang": "kette"
        }))
        .expect("Plan");
        assert!(
            teil["satz"]
                .as_str()
                .unwrap_or("")
                .contains("6 Takte = 1,5 Durchläufe der Kette"),
            "{teil}"
        );
        assert!(plan_aus(&json!({ "type": "seqGerendert", "frames": 1 })).is_none());
        assert!(plan_aus(&json!({ "type": "seqRenderPlan", "takte": 1.0 })).is_none());
    }
}
