//! Die Schnittfläche hören und herausgeben: abspielen, als Job rendern, das
//! Material untersuchen. Sehen und Bearbeiten stehen in `schnitt_flaeche.rs`.
//!
//! Der Abspielkopf gehört der Engine, nicht einer Datei. `laden` baut aus der
//! *gesicherten* Fläche den Auftrag, den auch die Schnittseite schickt
//! (`schnittSpielen`): Clips mit Pegel als linearem Faktor, Spuren mit Pegel,
//! Panorama, Kette und — aus dem kanonischen Dokument — ihrer Pegelfahrt. Trägt die
//! Fläche Abschnitte oder einen Clip mit Tempo-Angleich, geht zusätzlich der
//! kanonische Stand mit (`kanonisch`): Dann rechnet die Engine aus der Datei, und
//! auch das klingt, was die flache Liste nicht ausdrücken kann.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::auge::{schnitt_bild, schnitt_laeuft};
use crate::http::url_kodieren;
use crate::live::{Antwort, Setzung, bool_arg, zahl_arg};
use crate::schnitt_flaeche::{
    DB_MIN, Flaeche, SPUR_DB_MAX, TAKT_MAX, audio_spuren, eq_der_spur, filter_der_spur, liste,
    pegelfahrt, tempo_von,
};
use crate::ws::{Bild, LeitungsFehler};
use crate::zustand::{bereinige, db_von_linear, runde};
use crate::{Dienst, Jobstand, schloss, text_von, werkzeug_fehler};

/// Unter diesem Schlüssel merkt sich die Sitzung, welche Fläche sie geladen hat
/// (in der Auftragstafel des Dienstes: je Dienst eine, ohne ein Feld mehr).
const MERKER_FLAECHE: &str = "::schnitt::flaeche";

/// So lange darf das Vorbereiten einer Fläche dauern (sie dekodiert Quellen).
const LADE_FRIST: Duration = Duration::from_secs(120);
const EXPORT_FRIST: Duration = Duration::from_secs(3600);

const AKTIONEN: [&str; 13] = [
    "laden",
    "play",
    "pause",
    "stop",
    "springen",
    "schleife",
    "schleifeAus",
    "scrub",
    "scrubAus",
    "werte",
    "entladen",
    "vorhoeren",
    "vorhoerenStopp",
];

pub fn schema_abspielen() -> Value {
    json!({
        "type": "object",
        "properties": {
            "aktion": { "type": "string", "enum": AKTIONEN },
            "projekt": { "type": "string", "description": "laden, vorhoeren: das gesicherte Projekt." },
            "start": { "type": "boolean", "description": "laden: gleich abspielen." },
            "abTakt": { "type": "number", "description": "laden: wohin der Kopf springt, Takte ab 0." },
            "takt": { "type": "number", "description": "springen, scrub: die Stelle, Takte ab 0." },
            "von": { "type": "number", "description": "schleife: Anfang in Takten." },
            "bis": { "type": "number", "description": "schleife: Ende in Takten, ausschliesslich." },
            "spuren": {
                "type": "array",
                "description": "werte: je Eintrag spur (ab 1) und stumm, solo, db (-60 bis 0) oder pan.",
                "items": { "type": "object" }
            },
            "masterDb": { "type": "number", "description": "werte: Summe der Fläche, -60 bis 0." },
            "name": { "type": "string", "description": "vorhoeren: ein Name für den Auftrag." },
            "bereich": {
                "type": "object",
                "description": "vorhoeren: vonTakt und bisTakt.",
                "properties": { "vonTakt": { "type": "number" }, "bisTakt": { "type": "number" } }
            }
        },
        "required": ["aktion"]
    })
}

pub fn schema_export() -> Value {
    json!({
        "type": "object",
        "properties": {
            "projekt": { "type": "string" },
            "name": {
                "type": "string",
                "description": "Dateiname ohne Endung und ohne Pfad (Buchstaben, Ziffern, - und _). \
                                Ohne ihn: Projektname und Uhrzeit."
            },
            "bereich": {
                "type": "object",
                "description": "Ausschnitt in Takten ab 0. Ohne ihn die ganze Fläche.",
                "properties": { "vonTakt": { "type": "number" }, "bisTakt": { "type": "number" } }
            },
            "stems": { "type": "boolean", "description": "Zusätzlich eine Datei je klingender Spur." },
            "stemSpuren": { "type": "array", "items": { "type": "integer", "minimum": 0 }, "description": "Nur diese Spurindizes ab 0 als Stems; ohne Liste alle klingenden Spuren." },
            "format": { "type": "string", "enum": ["wav", "flac"] },
            "cueSheet": { "type": "boolean", "description": "Zusätzlich ein Cue-Sheet aus den Marken." },
            "wavInfo": { "type": "boolean", "description": "Projektname und Software als INFO-Chunk im WAV-Export; Vorgabe aus." },
            "ordnerJeExport": { "type": "boolean", "description": "Mix, Stems und Cue im Unterordner mit Mixnamen; Vorgabe aus." },
            "zielrate": { "type": "integer", "enum": [44100, 48000, 96000] },
            "bitformat": { "type": "string", "enum": ["float32", "int24", "int16"] },
            "dither": { "type": "string", "enum": ["auto", "aus"] },
            "ditherSeed": { "type": "integer" },
            "namensvorlage": { "type": "string", "description": "Mit {projekt}, {spur} und {bereich}." },
            "fahne": { "type": "boolean", "description": "Hinter einem Bereich den Ausklang mitschreiben." },
            "ziel": {
                "type": "string",
                "enum": ["schnittmix", "mastermix"],
                "description": "schnittmix (Vorgabe): die Fläche ohne Pult. mastermix: durch den Master-Weg des Pults, wie er jetzt steht."
            },
            "abbrechen": { "type": "string", "description": "Statt zu exportieren: die jobId eines laufenden Exports abbrechen." },
            "familie": { "type": "string", "description": "Statt zu exportieren: die Exportfamilie dieses Mastermixes (WAV-Pfad) lesen und neu prüfen." },
            "familieZuordnen": {
                "type": "object",
                "description": "Statt zu exportieren: eine externe Ableitung der Familie zuordnen - master (WAV), ableitung (Datei in einem Exportordner), rolle hoerMp3 oder uploadKopie, revision aus familie.",
                "properties": {
                    "master": { "type": "string" }, "ableitung": { "type": "string" },
                    "rolle": { "type": "string", "enum": ["hoerMp3", "uploadKopie"] },
                    "revision": { "type": "integer", "minimum": 1 }
                },
                "required": ["master", "ableitung", "rolle", "revision"]
            }
        }
    })
}

pub fn schema_material() -> Value {
    let mut schema = json!({
        "type": "object",
        "properties": {
            "aktion": {
                "type": "string",
                "enum": ["daempfen", "stimme"],
                "description": "daempfen: ein Rechteck aus Zeit und Tonhöhe dämpfen (braucht vonS, bisS, vonHz, bisHz). stimme: Gesang \
                                umformen, als Job. Beide schreiben eine neue, abgeleitete Datei."
            },
            "pfad": { "type": "string", "description": "Die Audiodatei." },
            "vonS": { "type": "number", "description": "daempfen: Beginn des Rechtecks. stimme: ab hier, Vorgabe 0." },
            "bisS": { "type": "number", "description": "daempfen: Ende des Rechtecks. stimme: bis hier, Vorgabe das Ende." },
            "vonHz": { "type": "number" },
            "bisHz": { "type": "number" },
            "faktor": { "type": "number", "description": "0 nimmt den Bereich ganz heraus, 1 lässt ihn." },
            "materialVonS": {"type":"number","description":"Beginn der neuen WAV im Original, auch hinter 90 s. Ohne Materialwahl gilt der Anfangsbereich."},
            "materialBisS": {"type":"number","description":"Exklusives Ende des Materials. Die begrenzte Fenster-WAV beginnt bei 0; ergebnis.material nennt Herkunft und Fortsetzung."}
        },
        "required": ["aktion"]
    });
    for (feld, wert) in crate::stimme::felder().as_object().into_iter().flatten() {
        schema["properties"][feld] = wert.clone();
    }
    schema
}

// ── Der Auftrag aus der gesicherten Fläche ────────────────────────────────

fn f(wert: &Value, feld: &str) -> f64 {
    wert.get(feld).and_then(Value::as_f64).unwrap_or(0.0)
}

/// Der Kurvenname einer Blende für den Draht: `null` heisst automatisch.
fn kurve(c: &Value, feld: &str) -> Value {
    c.get(feld)
        .and_then(Value::as_str)
        .filter(|k| !k.is_empty() && *k != "auto")
        .map_or(Value::Null, |k| json!(k))
}

/// Ob die flache Clipliste diese Fläche nicht ganz ausdrückt: Abschnitte und
/// Clips mit Tempo-Angleich rechnet die Engine nur aus dem kanonischen Stand.
pub fn braucht_kanonisch(sicht: &Value, dokument: &Value) -> bool {
    let bahn_mit_wert = |track: &str, effect: Option<&str>, parameter: &str| {
        liste(dokument, "automation").iter().any(|lane| {
            lane.get("targetId").and_then(Value::as_str) == Some(track)
                && lane.get("effectId").and_then(Value::as_str) == effect
                && lane.get("parameter").and_then(Value::as_str) == Some(parameter)
                && lane.get("enabled") == Some(&Value::Bool(true))
                && (liste(lane, "points").iter().any(|point| {
                    if parameter == "mix" {
                        f(point, "value") > 0.0
                    } else {
                        f(point, "value") != 0.0
                    }
                }) || lane
                    .pointer("/rhythmus/tiefe")
                    .and_then(Value::as_f64)
                    .is_some_and(|tiefe| tiefe > 0.0))
        })
    };
    let arrangement_fx = {
        let root_id = dokument.get("rootArrangementId").and_then(Value::as_str);
        let root = liste(dokument, "arrangements")
            .iter()
            .find(|a| a.get("id").and_then(Value::as_str) == root_id);
        let track_ids = root.map(|a| liste(a, "trackIds").as_slice()).unwrap_or(&[]);
        track_ids.iter().filter_map(Value::as_str).any(|id| {
            liste(dokument, "tracks")
                .iter()
                .find(|t| t.get("id").and_then(Value::as_str) == Some(id))
                .is_some_and(|t| {
                    let send = f(t.pointer("/channel").unwrap_or(&Value::Null), "effectSend");
                    send > 0.0
                        && t.pointer("/channel/effects")
                            .and_then(Value::as_array)
                            .is_some_and(|effects| {
                                effects.iter().any(|e| {
                                    e["enabled"] == true
                                        && e["bypassed"] != true
                                        && (f(e, "mix") > 0.0
                                            || e.get("id").and_then(Value::as_str).is_some_and(
                                                |effect| bahn_mit_wert(id, Some(effect), "mix"),
                                            ))
                                })
                            })
                        || bahn_mit_wert(id, None, "filter")
                })
        })
    };
    !liste(sicht, "gruppen").is_empty()
        || liste(sicht, "clips").iter().any(|c| c["warp"] == true)
        || arrangement_fx
}

/// Clips und Spuren, wie `schnittSpielen` und `schnittRendern` sie nehmen.
pub fn auftrag(sicht: &Value, dokument: &Value) -> (Vec<Value>, Vec<Value>) {
    let clips = liste(sicht, "clips")
        .iter()
        .map(|c| {
            // Die Sicht hält Dezibel, der Draht den linearen Faktor; -60 dB sind Stille.
            let gain = match c.get("db").and_then(Value::as_f64) {
                Some(db) if db <= DB_MIN => 0.0,
                Some(db) => 10f64.powf(db / 20.0),
                None => c.get("gain").and_then(Value::as_f64).unwrap_or(1.0),
            };
            json!({
                "pfad": c.get("pfad").cloned().unwrap_or(Value::Null),
                "startTakt": f(c, "startTakt"),
                "laengeTakte": f(c, "laengeTakte"),
                "quelleStartS": f(c, "quelleStartS"),
                "gain": gain,
                "spur": c.get("spur").and_then(Value::as_u64).unwrap_or(0),
                "einblendTakte": f(c, "einblendTakte"),
                "ausblendTakte": f(c, "ausblendTakte"),
                "einblendKurve": kurve(c, "einblendKurve"),
                "ausblendKurve": kurve(c, "ausblendKurve"),
                "polaritaet": c["polaritaet"] == true,
                "versatzMs": f(c, "versatzMs"),
                "tonhoeheHalbtoene": f(c, "tonhoeheHalbtoene"),
                "tonhoeheModus": c.get("tonhoeheModus").and_then(Value::as_str).unwrap_or("geschwindigkeit"),
            })
        })
        .collect();
    let tracks = audio_spuren(dokument);
    let spuren = liste(sicht, "spuren")
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let mut e = json!({
                "stumm": s["stumm"] == true,
                "solo": s["solo"] == true,
                "db": f(s, "db"),
                "pan": f(s, "pan"),
            });
            let baender = eq_der_spur(s);
            let filter = filter_der_spur(s);
            if filter != 0.0 || baender.iter().any(|b| (b - 0.5).abs() > 1e-6) {
                let mut stufe = json!({ "wert": filter });
                if let Some(guete) = s.pointer("/kette/guete").and_then(Value::as_f64) {
                    stufe["resonanz"] = json!(guete);
                }
                e["kette"] = json!({
                    "isolator": { "tief": baender[0], "mitte": baender[1], "hoch": baender[2] },
                    "filter": stufe,
                });
            }
            if s["eingefroren"] == true {
                // Der Stem trägt Pegel, Kette und Fahrt schon.
                e["eingefroren"] = json!(true);
            } else if let Some(track) = tracks.get(i)
                && let Some((bahn, punkte)) = pegelfahrt(dokument, track)
                && bahn["enabled"] == true
                && !punkte.is_empty()
            {
                e["pegelBahn"] = Value::Array(punkte.into_iter().take(256).collect());
            }
            e
        })
        .collect();
    (clips, spuren)
}

/// Wie die Engine: nur Buchstaben, Ziffern, Strich und Unterstrich bleiben.
pub fn sicherer_name(wunsch: &str) -> String {
    let roh: String = wunsch
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(64)
        .collect();
    let sauber = roh.trim_matches('_');
    if sauber.is_empty() {
        "schnitt".to_string()
    } else {
        sauber.to_string()
    }
}

/// Stunde, Minute, Sekunde (UTC) als sechs Ziffern — genug, um zwei Exporte
/// einer Sitzung zu unterscheiden.
fn uhrzeit() -> String {
    let s = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format!("{:02}{:02}{:02}", (s / 3600) % 24, (s / 60) % 60, s % 60)
}

/// Die Dateien im Ordner, deren Name mit `stamm` beginnt.
fn im_weg(ordner: &std::path::Path, stamm: &str) -> Vec<String> {
    let Ok(eintraege) = std::fs::read_dir(ordner) else {
        return Vec::new();
    };
    let klein = stamm.to_ascii_lowercase();
    eintraege
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| name.to_ascii_lowercase().starts_with(&klein))
        .take(8)
        .collect()
}

/// Was `schnittFertig` meldet, für ein Modell: Pegel in dBFS, Spuren ab 1.
fn export_ergebnis(e: &Value) -> Value {
    let spitze = e.get("spitze").and_then(Value::as_f64).unwrap_or(0.0);
    let alle = liste(e, "dateien");
    let dateien: Vec<Value> = alle
        .iter()
        .take(40)
        .map(|d| {
            let mut z = Map::new();
            z.insert("pfad".into(), d.get("pfad").cloned().unwrap_or(Value::Null));
            if let Some(spur) = d.get("spur").and_then(Value::as_u64) {
                z.insert("spur".into(), json!(spur + 1));
            }
            z.insert("dauerS".into(), json!(runde(f(d, "dauerS"), 2)));
            for feld in ["spitzeDbfs", "truePeakFinalDbtp", "spitzeFinalDbfs"] {
                if let Some(w) = d.get(feld).and_then(Value::as_f64) {
                    z.insert(feld.into(), json!(runde(w, 1)));
                }
            }
            if let Some(format) = d.get("format").filter(|w| !w.is_null()) {
                z.insert("format".into(), format.clone());
            }
            if d.get("begrenzteFrames")
                .and_then(Value::as_u64)
                .is_some_and(|n| n > 0)
            {
                z.insert("begrenzteFrames".into(), d["begrenzteFrames"].clone());
            }
            if let Some(herkunft) = d.get("renderHerkunft").filter(|w| w.is_object()) {
                z.insert("renderHerkunft".into(), herkunft.clone());
            }
            // Der Beleg von der Platte — oder der Satz, warum es keinen gibt.
            if let Some(beleg) = d.get("beleg").filter(|w| w.is_object()) {
                z.insert("beleg".into(), beleg.clone());
            }
            if let Some(grund) = d.get("belegFehler").filter(|w| w.is_string()) {
                z.insert("belegFehler".into(), grund.clone());
            }
            if let Some(b) = d.get("bibliothek").filter(|w| w.is_boolean()) {
                z.insert("bibliothek".into(), b.clone());
            }
            Value::Object(z)
        })
        .collect();
    let mut wert = json!({
        "pfad": e.get("pfad").cloned().unwrap_or(Value::Null),
        "dauerS": runde(f(e, "dauerS"), 2),
        "spitzeDbfs": db_von_linear(spitze),
        "dateien": dateien,
    });
    // Was die Engine wirklich gerendert hat — Klangziel und Bereich (Schnitt-Takte ab 0) — und ob jede Datei ihren Beleg von der
    // Platte hat. Eine ältere Engine schickt kein `ziel`; dann steht davon nichts da, auch kein `bestaetigt`.
    if let Some(ziel) = e.get("ziel").filter(|w| w.is_string()) {
        wert["ziel"] = ziel.clone();
        if let Some(bereich) = e.get("bereich").filter(|w| w.is_object()) {
            wert["bereich"] = bereich.clone();
        }
        let bestaetigt = !alle.is_empty()
            && alle
                .iter()
                .all(|d| d.get("beleg").is_some_and(Value::is_object));
        wert["bestaetigt"] = json!(bestaetigt);
    }
    if spitze > 1.0 {
        wert["uebersteuert"] = json!(true);
    }
    if alle.len() > 40 {
        wert["dateienGekuerzt"] = json!(true);
    }
    wert
}

#[derive(Default)]
struct Getan {
    gesendet: Vec<&'static str>,
    mehr: Map<String, Value>,
    projekt: String,
    revision: Option<String>,
}

impl Getan {
    fn mit(befehl: &'static str) -> Self {
        Self {
            gesendet: vec![befehl],
            ..Self::default()
        }
    }
}

impl Dienst {
    /// Die Fläche, die diese Sitzung in den Abspielkopf geladen hat — oder
    /// `null`, wenn dort keine oder eine fremde liegt.
    pub(crate) fn schnitt_eigene_flaeche(&self) -> Value {
        let Some(merker) = schloss(&self.auftraege).get(MERKER_FLAECHE).cloned() else {
            return Value::Null;
        };
        match self.leitung.bild() {
            Ok(bild)
                if merker["verbindung"].as_u64() == Some(bild.verbindung)
                    && bild.status.get("schnitt").is_some_and(Value::is_object) =>
            {
                json!({ "projekt": merker["projekt"], "revision": merker["revision"] })
            }
            _ => Value::Null,
        }
    }

    /// Liest die gesicherte Fläche und baut die gemeinsamen Felder des Auftrags.
    fn schnitt_plan(&self, projekt: &str) -> Result<(Flaeche, Map<String, Value>), Value> {
        let flaeche = self.schnitt_sicht(projekt)?;
        let (dokument, revision) = self.kanonisch(projekt)?;
        if revision != flaeche.revision {
            return Err(werkzeug_fehler(
                "Das Projekt wurde gerade gesichert, während es gelesen wurde. Noch einmal.",
                self.kopf(projekt, Some(&revision), "konflikt"),
            ));
        }
        let sicht = &flaeche.sicht;
        let (clips, spuren) = auftrag(sicht, &dokument);
        let mut felder = Map::new();
        felder.insert("tempo".into(), json!(tempo_von(sicht)));
        if let Some(karte) = sicht.get("tempoKarte").filter(|k| !k.is_null()) {
            felder.insert("tempoKarte".into(), karte.clone());
        }
        felder.insert("clips".into(), Value::Array(clips));
        felder.insert("spuren".into(), Value::Array(spuren));
        felder.insert("masterDb".into(), json!(f(sicht, "masterDb")));
        if braucht_kanonisch(sicht, &dokument) {
            felder.insert(
                "kanonisch".into(),
                json!({
                    "projekt": projekt,
                    "editRevision": dokument.get("editRevision").and_then(Value::as_u64).unwrap_or(0),
                    "revision": revision,
                    "sicht": sicht,
                }),
            );
        }
        Ok((flaeche, felder))
    }

    /// Sendet einen Befehl des Abspielkopfs. Die Engine quittiert Transport und
    /// Entladen mit `ok`, die Werte einer geladenen Fläche (`schnittWerte`) aber mit
    /// `schnittBereit` wie das Laden.
    fn schnitt_gesendet(&self, typ: &'static str, felder: Value) -> Result<Value, Value> {
        let setzung = Setzung { typ, felder };
        match self.sende_erwartet(
            setzung.typ,
            setzung.felder,
            &["ok", "schnittBereit", "error"],
            Duration::from_secs(5),
        ) {
            Ok(Antwort::Ok(ereignis)) => Ok(ereignis),
            Ok(Antwort::Absage { satz, .. }) => Err(self.live_fehler(&satz, "abgelehnt")),
            Err(fehler) => Err(self.leitung_fehler(&fehler)),
        }
    }

    // ── schnitt_abspielen ─────────────────────────────────────────────────

    pub(crate) fn schnitt_abspielen(&self, args: &Value) -> Value {
        self.schnitt_abspielen_mit(args, false)
    }

    pub(crate) fn schnitt_abspielen_mit(&self, args: &Value, gefragt: bool) -> Value {
        let Some(aktion) = text_von(args, "aktion").filter(|a| AKTIONEN.contains(&a.as_str()))
        else {
            return self.live_fehler(
                &format!("schnitt_abspielen braucht aktion: {}.", AKTIONEN.join(", ")),
                "ungueltig",
            );
        };
        let bild = match self.leitung_bild() {
            Ok(bild) => bild,
            Err(fehler) => return fehler,
        };
        let geladen = bild.status.get("schnitt").is_some_and(Value::is_object);
        let eigene = self.schnitt_eigene_flaeche();
        let fremd_laeuft = geladen && schnitt_laeuft(&bild) && eigene.is_null();
        let ergebnis: Result<Getan, Value> = match aktion.as_str() {
            "laden" | "entladen" if fremd_laeuft && !gefragt => Err(werkzeug_fehler(
                "Im Abspielkopf läuft eine Fläche, die du nicht geladen hast - sie gehört dem \
                 Menschen. Halte sie mit pause an oder ersetze sie über das Werkzeug \
                 ueberschreiben (aktion flaecheErsetzen), wo er gefragt wird.",
                self.mit_kopf(
                    "",
                    None,
                    "flaeche_laeuft",
                    json!({ "werkzeug": "ueberschreiben", "aktion": "flaecheErsetzen" }),
                ),
            )),
            "laden" => self.schnitt_laden(args, &bild),
            "entladen" => self
                .schnitt_gesendet("schnittEntladen", json!({}))
                .map(|_| {
                    schloss(&self.auftraege).remove(MERKER_FLAECHE);
                    Getan::mit("schnittEntladen")
                }),
            "vorhoerenStopp" => self
                .schnitt_gesendet("dateivorschauStop", json!({}))
                .map(|_| Getan::mit("dateivorschauStop")),
            "vorhoeren" => self.schnitt_vorhoeren(args),
            "werte" => self.schnitt_werte(args, &eigene),
            _ if !geladen => Err(self.live_fehler(
                "Im Abspielkopf liegt keine Fläche. Lade erst eine: aktion laden mit projekt.",
                "keine_flaeche",
            )),
            sonst => self.schnitt_transport(sonst, args),
        };
        let getan = match ergebnis {
            Ok(getan) => getan,
            Err(fehler) => return fehler,
        };
        let danach = self.nach_wirkung(bild.status_nr).unwrap_or(bild);
        let mut mehr = getan.mehr;
        mehr.insert("aktion".into(), json!(aktion));
        mehr.insert("gesendet".into(), json!(getan.gesendet));
        mehr.insert("abspielkopf".into(), schnitt_bild(&danach));
        self.werkzeug_ok(
            &getan.projekt,
            getan.revision.as_deref(),
            "ok",
            Value::Object(mehr),
        )
    }

    /// Eine Stelle in Takten aus den Argumenten.
    fn schnitt_takt(&self, args: &Value, feld: &str, aktion: &str) -> Result<f64, Value> {
        match zahl_arg(args, feld) {
            Ok(Some(takt)) if (0.0..=TAKT_MAX).contains(&takt) => Ok(takt),
            Ok(_) => Err(self.live_fehler(
                &format!("{aktion} braucht {feld}: eine Stelle in Takten von 0 bis {TAKT_MAX}."),
                "ungueltig",
            )),
            Err(satz) => Err(self.live_fehler(&satz, "ungueltig")),
        }
    }

    fn schnitt_laden(&self, args: &Value, bild: &Bild) -> Result<Getan, Value> {
        let Some(name) = text_von(args, "projekt") else {
            return Err(self.live_fehler("laden braucht projekt.", "unvollstaendig"));
        };
        let (flaeche, mut felder) = self.schnitt_plan(&name)?;
        if liste(&flaeche.sicht, "clips").is_empty() && !felder.contains_key("kanonisch") {
            return Err(werkzeug_fehler(
                "Die Fläche ist leer: Es gibt nichts abzuspielen. Lege erst einen Clip.",
                self.kopf(&name, Some(&flaeche.revision), "leer"),
            ));
        }
        if args.get("abTakt").is_some_and(|w| !w.is_null()) {
            felder.insert(
                "abTakt".into(),
                json!(self.schnitt_takt(args, "abTakt", "laden")?),
            );
        }
        let start = bool_arg(args, "start").map_err(|satz| self.live_fehler(&satz, "ungueltig"))?;
        let spuren = felder.get("spuren").cloned().unwrap_or_else(|| json!([]));
        let master = felder
            .get("masterDb")
            .cloned()
            .unwrap_or_else(|| json!(0.0));
        let antwort = match self.sende_erwartet(
            "schnittSpielen",
            Value::Object(felder),
            &["schnittBereit", "error"],
            LADE_FRIST,
        ) {
            Ok(Antwort::Ok(ereignis)) => ereignis,
            Ok(Antwort::Absage { satz, .. }) => return Err(self.live_fehler(&satz, "abgelehnt")),
            Err(fehler) => return Err(self.leitung_fehler(&fehler)),
        };
        let mut getan = Getan::mit("schnittSpielen");
        schloss(&self.auftraege).insert(
            MERKER_FLAECHE.to_string(),
            json!({
                "verbindung": bild.verbindung, "projekt": name,
                "revision": flaeche.revision, "spuren": spuren, "masterDb": master,
            }),
        );
        getan.mehr.insert(
            "flaeche".into(),
            json!({
                "takte": antwort.get("takte").and_then(Value::as_f64).map(|t| runde(t, 2)),
                "dauerS": antwort.get("dauerS").and_then(Value::as_f64).map(|t| runde(t, 2)),
                "quellen": antwort.get("quellen"),
            }),
        );
        if start == Some(true) {
            self.schnitt_gesendet("schnittTransport", json!({ "aktion": "play" }))?;
            getan.gesendet.push("schnittTransport");
        }
        getan.projekt = name;
        getan.revision = Some(flaeche.revision);
        Ok(getan)
    }

    fn schnitt_vorhoeren(&self, args: &Value) -> Result<Getan, Value> {
        let Some(name) = text_von(args, "projekt") else {
            return Err(self.live_fehler("vorhoeren braucht projekt.", "unvollstaendig"));
        };
        let (flaeche, mut felder) = self.schnitt_plan(&name)?;
        felder.insert(
            "name".into(),
            json!(sicherer_name(
                &text_von(args, "name").unwrap_or_else(|| name.clone())
            )),
        );
        if let Some(bereich) = args.get("bereich").filter(|b| b.is_object()) {
            felder.insert("bereich".into(), bereich.clone());
        }
        let antwort = match self.sende_erwartet(
            "schnittVorhoeren",
            Value::Object(felder),
            &["dateivorschauBereit", "error"],
            LADE_FRIST,
        ) {
            Ok(Antwort::Ok(ereignis)) => ereignis,
            Ok(Antwort::Absage { satz, .. }) => return Err(self.live_fehler(&satz, "abgelehnt")),
            Err(fehler) => return Err(self.leitung_fehler(&fehler)),
        };
        let mut getan = Getan::mit("schnittVorhoeren");
        getan.mehr.insert(
            "vorschau".into(),
            json!({ "frames": antwort.get("frames"), "abtastrate": antwort.get("abtastrate") }),
        );
        getan.projekt = name;
        getan.revision = Some(flaeche.revision);
        Ok(getan)
    }

    /// `werte`: Spurwerte und Summe der Fläche, die diese Sitzung geladen hat —
    /// hörbar, nicht gesichert.
    fn schnitt_werte(&self, args: &Value, eigene: &Value) -> Result<Getan, Value> {
        if eigene.is_null() {
            return Err(self.live_fehler(
                "werte stellt nur eine Fläche, die du selbst geladen hast (aktion laden). \
                 Dauerhaft ändert schnitt_bearbeiten mit der Tat spurSetzen.",
                "flaeche_fremd",
            ));
        }
        let mut merker = schloss(&self.auftraege)
            .get(MERKER_FLAECHE)
            .cloned()
            .unwrap_or_else(|| json!({}));
        let anzahl = liste(&merker, "spuren").len();
        let grenze = |name: &str, db: f64| -> Result<f64, Value> {
            if (DB_MIN..=SPUR_DB_MAX).contains(&db) {
                Ok(db)
            } else {
                Err(self.live_fehler(
                    &format!(
                        "werte: {name} liegt für dich zwischen {DB_MIN} und {SPUR_DB_MAX} dB, nicht {db}."
                    ),
                    "grenze",
                ))
            }
        };
        for wunsch in liste(args, "spuren") {
            let n = wunsch.get("spur").and_then(Value::as_u64).unwrap_or(0) as usize;
            if n == 0 || n > anzahl {
                return Err(self.live_fehler(
                    &format!(
                        "werte: Spur {n} gibt es nicht - die Fläche hat {anzahl}, gezählt ab 1."
                    ),
                    "nicht_gefunden",
                ));
            }
            for feld in ["stumm", "solo"] {
                if let Some(w) = wunsch.get(feld).and_then(Value::as_bool) {
                    merker["spuren"][n - 1][feld] = json!(w);
                }
            }
            if let Some(db) = wunsch.get("db").and_then(Value::as_f64) {
                merker["spuren"][n - 1]["db"] = json!(grenze("db der Spur", db)?);
            }
            if let Some(pan) = wunsch.get("pan").and_then(Value::as_f64) {
                merker["spuren"][n - 1]["pan"] = json!(pan.clamp(-1.0, 1.0));
            }
        }
        if let Some(db) =
            zahl_arg(args, "masterDb").map_err(|s| self.live_fehler(&s, "ungueltig"))?
        {
            merker["masterDb"] = json!(grenze("masterDb", db)?);
        }
        self.schnitt_gesendet(
            "schnittWerte",
            json!({ "spuren": merker["spuren"], "masterDb": merker["masterDb"] }),
        )?;
        schloss(&self.auftraege).insert(MERKER_FLAECHE.to_string(), merker);
        let mut getan = Getan::mit("schnittWerte");
        getan.mehr.insert(
            "hinweis".into(),
            json!("Nur hörbar, nicht gesichert: Die Datei des Projekts bleibt, wie sie ist."),
        );
        Ok(getan)
    }

    fn schnitt_transport(&self, aktion: &str, args: &Value) -> Result<Getan, Value> {
        let felder = match aktion {
            "play" | "pause" | "stop" | "scrubAus" => json!({ "aktion": aktion }),
            "schleifeAus" => json!({ "aktion": "loopAus" }),
            "springen" | "scrub" => {
                json!({ "aktion": aktion, "takt": self.schnitt_takt(args, "takt", aktion)? })
            }
            _ => {
                let von = self.schnitt_takt(args, "von", aktion)?;
                let bis = self.schnitt_takt(args, "bis", aktion)?;
                if bis <= von {
                    return Err(self.live_fehler(
                        "schleife: bis liegt hinter von (beide in Takten).",
                        "ungueltig",
                    ));
                }
                json!({ "aktion": "loop", "von": von, "bis": bis })
            }
        };
        self.schnitt_gesendet("schnittTransport", felder)?;
        Ok(Getan::mit("schnittTransport"))
    }

    // ── schnitt_export ────────────────────────────────────────────────────

    /// Konfiguriertes Ziel der Engine; ältere Engines fallen auf Sitzungsdaten zurück.
    fn schnitt_export_ordner(&self) -> Option<PathBuf> {
        if let Ok(answer) = self.motor.hole("/exporte/ziele")
            && answer.status == 200
        {
            let value = answer.wert();
            if let Some(path) = value.get("schnitte").and_then(Value::as_str) {
                return Some(PathBuf::from(path));
            }
        }
        let aus_job = schloss(&self.jobs)
            .values()
            .filter(|job| job.art == "export")
            .filter_map(|job| {
                job.ergebnis
                    .as_ref()?
                    .get("pfad")?
                    .as_str()
                    .map(PathBuf::from)
            })
            .find_map(|pfad| pfad.parent().map(PathBuf::from));
        aus_job
            .or_else(|| Some(crate::orte::daten().join("schnitte")))
            .filter(|ordner| ordner.is_dir())
    }

    pub(crate) fn schnitt_export(&self, args: &Value) -> Value {
        self.schnitt_export_mit(args, false)
    }

    /// Die Familie eines Mastermixes — `familie` liest und prüft sie neu (`GET /exporte/familie`),
    /// `familieZuordnen` trägt eine externe Ableitung ein (`POST`, nur ausdrücklich bestätigt und
    /// mit der gelesenen Familienrevision). Beides schreibt keinen Ton.
    fn exportfamilie(&self, args: &Value) -> Value {
        let abfrage = |pfad: &str| format!("/exporte/familie?pfad={}", url_kodieren(pfad));
        if let Some(master) = text_von(args, "familie") {
            return match self.motor.hole(&abfrage(&master)) {
                Err(e) => self.motor_fehler("", &e),
                Ok(a) if a.status == 200 => self.werkzeug_ok(
                    "",
                    None,
                    "ok",
                    json!({"familie":a.wert(),"hinweis":"Neu geprüft: Jede Datei der Familie hat noch den registrierten Inhalt."}),
                ),
                Ok(a) => self.live_fehler(
                    &format!("Die Familie ist nicht lesbar ({}): {}", a.status, a.rumpf.trim()),
                    if a.status == 409 { "konflikt" } else { "abgelehnt" },
                ),
            };
        }
        let z = &args["familieZuordnen"];
        let (Some(master), Some(ableitung), Some(rolle), Some(revision)) = (
            z["master"].as_str(),
            z["ableitung"].as_str(),
            z["rolle"].as_str(),
            z["revision"].as_u64(),
        ) else {
            return self.live_fehler(
                "familieZuordnen braucht master, ableitung, rolle (hoerMp3 oder uploadKopie) und die revision aus familie.",
                "unvollstaendig",
            );
        };
        let rumpf = json!({"revision":revision,"pfad":ableitung,"rolle":rolle,"bestaetigt":true});
        match self
            .motor
            .sende_post_rumpf(&abfrage(master), &rumpf.to_string())
        {
            Err(e) => self.motor_fehler("", &e),
            Ok(a) if a.status == 200 => self.werkzeug_ok(
                "",
                None,
                "geschrieben",
                json!({"familie":a.wert(),"zugeordnet":ableitung}),
            ),
            Ok(a) => self.live_fehler(
                &format!("Nicht zugeordnet ({}): {}", a.status, a.rumpf.trim()),
                if a.status == 409 {
                    "konflikt"
                } else {
                    "abgelehnt"
                },
            ),
        }
    }

    pub(crate) fn schnitt_export_mit(&self, args: &Value, ersetzen: bool) -> Value {
        if let Some(job) = text_von(args, "abbrechen") {
            let ist_export = schloss(&self.jobs)
                .get(&job)
                .is_some_and(|j| j.art == "export");
            if !ist_export {
                return self.live_fehler(
                    &format!("{job:?} ist kein Export dieser Sitzung."),
                    "nicht_gefunden",
                );
            }
            return self.job_abbrechen(&json!({ "jobId": job }));
        }
        if args.get("familie").is_some() || args.get("familieZuordnen").is_some() {
            return self.exportfamilie(args);
        }
        let Some(projekt) = text_von(args, "projekt") else {
            return self.live_fehler("schnitt_export braucht projekt.", "unvollstaendig");
        };
        if let Err(fehler) = self.leitung_bild() {
            return fehler;
        }
        let (flaeche, mut felder) = match self.schnitt_plan(&projekt) {
            Ok(beides) => beides,
            Err(fehler) => return fehler,
        };
        felder.insert("ueberschreiben".into(), json!(ersetzen));
        if liste(&flaeche.sicht, "clips").is_empty() && !felder.contains_key("kanonisch") {
            return werkzeug_fehler(
                "Die Fläche ist leer: Es gibt nichts zu rendern.",
                self.kopf(&projekt, Some(&flaeche.revision), "leer"),
            );
        }
        // ── Der Name: nie still über eine vorhandene Datei ──
        let ordner = self.schnitt_export_ordner();
        let mut hinweis = None;
        let name = match text_von(args, "name") {
            None => format!("{}-{}", sicherer_name(&projekt), uhrzeit()),
            Some(wunsch) => {
                let sauber = sicherer_name(&wunsch);
                match &ordner {
                    Some(ordner) => {
                        let weg = im_weg(ordner, &sauber);
                        if !weg.is_empty() && !ersetzen {
                            return werkzeug_fehler(
                                &format!(
                                    "Im Exportordner liegt schon etwas unter diesem Namen: {}. \
                                     Nimm einen anderen Namen - oder ersetze es über das Werkzeug \
                                     ueberschreiben (aktion exportUeberschreiben), wo der Mensch \
                                     gefragt wird.",
                                    weg.join(", ")
                                ),
                                self.mit_kopf(
                                    &projekt,
                                    Some(&flaeche.revision),
                                    "export_vorhanden",
                                    json!({
                                        "vorhanden": weg, "werkzeug": "ueberschreiben",
                                        "aktion": "exportUeberschreiben",
                                    }),
                                ),
                            );
                        }
                        sauber
                    }
                    None if ersetzen => sauber,
                    None => {
                        hinweis = Some(
                            "Der Adapter kennt den Exportordner der Engine nicht und kann nicht \
                             prüfen, ob der Name frei ist: Die Uhrzeit hängt am Namen.",
                        );
                        format!("{sauber}-{}", uhrzeit())
                    }
                }
            }
        };
        felder.insert("name".into(), json!(name));
        if let Some(bereich) = args.get("bereich").filter(|b| b.is_object()) {
            let (von, bis) = (f(bereich, "vonTakt"), f(bereich, "bisTakt"));
            if !(0.0..=TAKT_MAX).contains(&von) || bis <= von || bis > TAKT_MAX {
                return self.live_fehler(
                    "bereich: vonTakt und bisTakt sind Takte ab 0, und bisTakt liegt dahinter.",
                    "ungueltig",
                );
            }
            felder.insert("bereich".into(), json!({ "vonTakt": von, "bisTakt": bis }));
        }
        for (feld, erlaubt) in [
            ("format", &["wav", "flac"][..]),
            ("bitformat", &["float32", "int24", "int16"][..]),
            ("dither", &["auto", "aus"][..]),
            ("ziel", &["schnittmix", "mastermix"][..]),
        ] {
            if let Some(wort) = text_von(args, feld) {
                if !erlaubt.contains(&wort.as_str()) {
                    return self.live_fehler(
                        &format!("{feld} ist {}, nicht {wort:?}.", erlaubt.join(" oder ")),
                        "ungueltig",
                    );
                }
                felder.insert(feld.into(), json!(wort));
            }
        }
        for feld in ["stems", "cueSheet", "fahne", "wavInfo", "ordnerJeExport"] {
            match bool_arg(args, feld) {
                Ok(Some(wert)) => {
                    felder.insert(feld.into(), json!(wert));
                }
                Ok(None) => {}
                Err(satz) => return self.live_fehler(&satz, "ungueltig"),
            }
        }
        if let Some(wahl) = args.get("stemSpuren") {
            let Some(spuren) = wahl.as_array().filter(|s| {
                s.len() <= 256 && s.iter().all(|i| i.as_u64().is_some_and(|i| i < 256))
            }) else {
                return self
                    .live_fehler("stemSpuren braucht Spurindizes ab 0 bis 255.", "ungueltig");
            };
            felder.insert("stemSpuren".into(), json!(spuren));
            felder.insert("stems".into(), json!(true));
        }
        if let Some(rate) = args.get("zielrate").and_then(Value::as_u64) {
            if ![44_100, 48_000, 96_000].contains(&rate) {
                return self.live_fehler("zielrate ist 44100, 48000 oder 96000.", "ungueltig");
            }
            felder.insert("zielrate".into(), json!(rate));
        }
        if let Some(seed) = args.get("ditherSeed").and_then(Value::as_u64) {
            felder.insert("ditherSeed".into(), json!(seed));
        }
        if let Some(vorlage) = text_von(args, "namensvorlage") {
            felder.insert("namensvorlage".into(), json!(vorlage));
        }
        if felder.get("cueSheet") == Some(&json!(true)) {
            felder.insert("marken".into(), json!(liste(&flaeche.sicht, "marken")));
        }
        if felder.get("ziel") == Some(&json!("mastermix")) {
            // Der Master-Weg des Pults, wie er jetzt steht: Die Engine friert ihn
            // als Schnappschuss ein, und der Export nimmt genau diesen mit.
            match self.sende_erwartet(
                "schnittMasterAuftrag",
                json!({ "name": name, "auswahl": { "art": "aktuellesPult" } }),
                &["schnittMasterAuftrag", "error"],
                Duration::from_secs(10),
            ) {
                Ok(Antwort::Ok(ereignis)) => {
                    if let Some(schnappschuss) = ereignis.get("auftrag").filter(|a| !a.is_null()) {
                        felder.insert("masterAuftrag".into(), schnappschuss.clone());
                    }
                }
                Ok(Antwort::Absage { satz, .. }) => return self.live_fehler(&satz, "abgelehnt"),
                Err(fehler) => return self.leitung_fehler(&fehler),
            }
        }

        // ── Der Job ──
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
        schloss(&self.jobs).insert(id.clone(), Jobstand::neu("export", &name));
        schloss(&self.laufend).insert(id.clone(), Arc::clone(&abbruch));
        let exportauftrag = crate::export_auftrag::Exportauftrag::neu(
            self.leitung.clone(),
            "schnitt",
            abbruch.clone(),
            self.jobs.clone(),
            &id,
        );
        schloss(&self.abbruchwege).insert(id.clone(), exportauftrag.clone());
        let leitung = Arc::clone(&self.leitung);
        let tafel = Arc::clone(&self.jobs);
        let laufend = Arc::clone(&self.laufend);
        let abbruchwege = Arc::clone(&self.abbruchwege);
        let arbeitsauftrag = exportauftrag.clone();
        let jobid = id.clone();
        let nutzlast = Value::Object(felder);
        let gestartet = std::thread::Builder::new().name(id.clone()).spawn(move || {
            let ergebnis = if abbruch.load(Ordering::SeqCst) {
                Err(LeitungsFehler::Getrennt(
                    "Vor dem Exportstart abgebrochen.".into(),
                ))
            } else {
                let (sender, empfaenger) = mpsc::channel();
                let draht = Arc::clone(&leitung);
                let callback = arbeitsauftrag.clone();
                match std::thread::Builder::new()
                    .name(format!("{jobid}-draht"))
                    .spawn(move || {
                        let _ = sender.send(draht.exportiere(
                            "schnittRendern",
                            nutzlast,
                            &["schnittFertig", "error"],
                            EXPORT_FRIST,
                            &|bezug| callback.gestartet(bezug),
                        ));
                    }) {
                    Ok(befehl) => {
                        let ergebnis = loop {
                            match empfaenger.recv_timeout(Duration::from_millis(150)) {
                                Ok(ergebnis) => break ergebnis,
                                Err(RecvTimeoutError::Disconnected) => {
                                    break Err(LeitungsFehler::Abgerissen);
                                }
                                Err(RecvTimeoutError::Timeout) => {}
                            }
                            // Ausschliesslich ExportGestartet bestimmt die Nummer.
                            if let Some(anteil) = arbeitsauftrag.fortschritt()
                                && let Some(stand) = schloss(&tafel).get_mut(&jobid)
                                && stand.status == "laeuft"
                            {
                                stand.fortschritt = Some(runde(anteil, 2));
                            }
                        };
                        let _ = befehl.join();
                        ergebnis
                    }
                    Err(e) => Err(LeitungsFehler::Getrennt(format!(
                        "Export-Drahtfaden konnte nicht starten: {e}"
                    ))),
                }
            };
            arbeitsauftrag.antwort_ende(ergebnis.is_err());
            // Erst die Laufliste, dann die Tafel - nie beide Schlösser zugleich.
            schloss(&laufend).remove(&jobid);
            let mut tafel = schloss(&tafel);
            let Some(stand) = tafel.get_mut(&jobid) else {
                return;
            };
            match ergebnis {
                Ok(e) if e.get("type").and_then(Value::as_str) == Some("schnittFertig") => {
                    if stand.status == "abgebrochen" || abbruch.load(Ordering::SeqCst) {
                        stand.grund = Some("Der Abbruch kam zu spät: Die Datei liegt.".into());
                    }
                    stand.status = "fertig";
                    stand.fortschritt = Some(1.0);
                    stand.zwischen = None;
                    let mut ergebnis = export_ergebnis(&e);
                    if let Some(nr) = arbeitsauftrag.export_id() {
                        ergebnis["exportId"] = json!(nr);
                    }
                    stand.ergebnis = Some(ergebnis);
                }
                Ok(e) => {
                    let satz = format!(
                        "{}: {}",
                        e.get("code").and_then(Value::as_str).unwrap_or("fehler"),
                        bereinige(e.get("message").and_then(Value::as_str).unwrap_or(""), 300)
                    );
                    if stand.status == "laeuft" {
                        stand.status = if abbruch.load(Ordering::SeqCst) {
                            "abgebrochen"
                        } else {
                            "gescheitert"
                        };
                        stand.grund = Some(satz);
                    } else {
                        // Eine Error-Antwort allein bestaetigt keinen gelungenen
                        // Dateirueckbau (etwa bei einem Temp-Cleanupfehler).
                        stand.grund = Some(format!("Abbruch angefordert; Engineantwort: {satz}"));
                    }
                }
                Err(fehler) => {
                    if stand.status == "laeuft" {
                        stand.status = if abbruch.load(Ordering::SeqCst) {
                            "abgebrochen"
                        } else {
                            "gescheitert"
                        };
                    }
                    stand.grund = Some(fehler.satz());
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
        let mut wert = json!({ "jobId": id, "art": "export", "name": name });
        if let Some(ordner) = ordner {
            wert["exportOrdner"] = json!(ordner.to_string_lossy().replace('\\', "/"));
        }
        if let Some(hinweis) = hinweis {
            wert["hinweis"] = json!(hinweis);
        }
        if ersetzen {
            wert["ersetzt"] = json!(true);
        }
        self.werkzeug_ok(&projekt, Some(&flaeche.revision), "laeuft", wert)
    }

    // ── schnitt_material ──────────────────────────────────────────────────

    /// Die Route und ihre Abfrage zu einer Aktion von `schnitt_material`:
    /// (ob POST, Pfad).
    fn material_anfrage(&self, aktion: &str, args: &Value) -> Result<(bool, String), Value> {
        let zahl = |feld: &str, wozu: &str| -> Result<Option<String>, Value> {
            match zahl_arg(args, feld) {
                Ok(Some(w)) => Ok(Some(format!("&{wozu}={w}"))),
                Ok(None) => Ok(None),
                Err(satz) => Err(self.live_fehler(&satz, "ungueltig")),
            }
        };
        let pfad_feld = || -> Result<String, Value> {
            text_von(args, "pfad")
                .map(|p| url_kodieren(&p))
                .ok_or_else(|| {
                    self.live_fehler(
                        &format!("{aktion} braucht pfad: die Audiodatei."),
                        "unvollstaendig",
                    )
                })
        };
        match aktion {
            "daempfen" => {
                let mut ziel = format!("/spektrum-daempfen?pfad={}", pfad_feld()?);
                for (feld, wozu) in [
                    ("vonS", "von_s"),
                    ("bisS", "bis_s"),
                    ("vonHz", "von_hz"),
                    ("bisHz", "bis_hz"),
                ] {
                    let Some(teil) = zahl(feld, wozu)? else {
                        return Err(self.live_fehler(
                            "daempfen braucht vonS, bisS, vonHz und bisHz: das Rechteck aus Zeit \
                             und Tonhöhe.",
                            "unvollstaendig",
                        ));
                    };
                    ziel.push_str(&teil);
                }
                if let Some(teil) = zahl("faktor", "faktor")? {
                    ziel.push_str(&teil);
                }
                let von = zahl_arg(args, "materialVonS")
                    .map_err(|s| self.live_fehler(&s, "ungueltig"))?;
                let bis = zahl_arg(args, "materialBisS")
                    .map_err(|s| self.live_fehler(&s, "ungueltig"))?;
                if von.is_some_and(|v| v < 0.0) || bis.is_some_and(|b| b <= von.unwrap_or(0.0)) {
                    return Err(self.live_fehler("materialVonS darf nicht negativ sein und materialBisS muss dahinter liegen.","ungueltig"));
                }
                for (feld, abfrage) in [
                    ("materialVonS", "material_von_s"),
                    ("materialBisS", "material_bis_s"),
                ] {
                    if let Some(teil) = zahl(feld, abfrage)? {
                        ziel.push_str(&teil);
                    }
                }
                Ok((true, ziel))
            }
            sonst => Err(self.live_fehler(
                &format!(
                    "Die Aktion {sonst:?} kennt schnitt_material nicht, nur daempfen und stimme. Die \
                     Einsätze einer Datei nennt das Werkzeug einsaetze, getrennt wird mit \
                     quellen_trennen."
                ),
                "ungueltig",
            )),
        }
    }

    pub(crate) fn schnitt_material(&self, args: &Value) -> Value {
        let aktion = text_von(args, "aktion").unwrap_or_default();
        if aktion == "stimme" {
            return self.stimme_formen(args);
        }
        let (post, ziel) = match self.material_anfrage(&aktion, args) {
            Ok(beides) => beides,
            Err(fehler) => return fehler,
        };
        let ergebnis = if post {
            // Der eine POST-Weg des Drahts (http.rs, sende_post).
            self.motor
                .sende_post(&ziel)
                .map(|roh| crate::http::Antwort {
                    status: roh.status,
                    rumpf: roh.text(),
                    ..Default::default()
                })
        } else {
            self.motor.hole(&ziel)
        };
        let antwort = match ergebnis {
            Ok(antwort) => antwort,
            Err(fehler) => return self.motor_fehler("", &fehler),
        };
        if antwort.status != 200 {
            return werkzeug_fehler(
                &format!(
                    "Die Engine lehnt {aktion} ab (Status {}): {}",
                    antwort.status,
                    bereinige(&antwort.rumpf, 300)
                ),
                self.kopf(
                    "",
                    None,
                    if antwort.status == 404 {
                        "nicht_gefunden"
                    } else {
                        "abgelehnt"
                    },
                ),
            );
        }
        // Lange Listen (Einsätze, Stärken) werden gekürzt, und die Antwort sagt, wo.
        let (gezeigt, auslassungen) = crate::kuerze_dokument(&antwort.wert(), 6_000);
        self.werkzeug_ok(
            "",
            None,
            "ok",
            json!({
                "aktion": aktion,
                // Die Engine nennt die neue Datei `quelle` (sie wird die Quelle des
                // Clips). Für den, der sie weiterreicht, ist es die Datei.
                "datei": gezeigt.get("quelle").cloned().unwrap_or(Value::Null),
                "ergebnis": gezeigt,
                "gekuerzt": !auslassungen.is_empty(),
                "auslassungen": auslassungen,
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::{Antwort as HttpAntwort, Motor, MotorErgebnis};
    use crate::schnitt_flaeche::tests::{Projektpuppe, flaeche};
    use crate::testhilfe::{Puppenleitung, alle_rechte, bild_mit, rechte_ohne, rufe};
    use crate::{Recht, Rechte};
    use std::sync::Mutex;

    fn mit(rechte: Rechte) -> (Dienst, Arc<Projektpuppe>, Arc<Puppenleitung>) {
        let puppe = Projektpuppe::neu(flaeche());
        let leitung = Arc::new(Puppenleitung::neu(bild_mit(2)));
        leitung.antwortet(
            "schnittSpielen",
            json!({ "type": "schnittBereit", "id": 1, "frames": 384000, "takte": 4.0, "dauerS": 8.0, "quellen": 2, "bytes": 10 }),
        );
        // Die Puppe spielt den Abspielkopf der Engine nach.
        leitung.wirkt(|typ, felder, bild| match typ {
            "schnittSpielen" => {
                bild.status["schnitt"] =
                    json!({ "laeuft": false, "frame": 0, "takt": 0.0, "frames": 384000 });
            }
            "schnittEntladen" => {
                if let Some(status) = bild.status.as_object_mut() {
                    status.remove("schnitt");
                }
            }
            "schnittTransport" => match felder["aktion"].as_str() {
                Some("play") => bild.status["schnitt"]["laeuft"] = json!(true),
                Some("pause") | Some("stop") => bild.status["schnitt"]["laeuft"] = json!(false),
                Some("springen") => bild.status["schnitt"]["takt"] = felder["takt"].clone(),
                Some("loop") => {
                    bild.status["schnitt"]["loop"] =
                        json!({ "von": felder["von"], "bis": felder["bis"] });
                }
                _ => {}
            },
            _ => {}
        });
        let dienst = Dienst::neu(puppe.clone(), leitung.clone(), rechte, 4711);
        (dienst, puppe, leitung)
    }

    #[test]
    fn mcp_schnitt_abspielen_laedt_die_gesicherte_flaeche_und_faehrt_den_transport() {
        let (d, _puppe, leitung) = mit(alle_rechte());
        // Ohne Fläche gibt es nichts zu starten.
        let (b, fehler) = rufe(&d, "schnitt_abspielen", json!({ "aktion": "play" }));
        assert!(fehler);
        assert_eq!(b["status"], "keine_flaeche");
        assert!(leitung.gesendet().is_empty());

        let (b, fehler) = rufe(
            &d,
            "schnitt_abspielen",
            json!({ "aktion": "laden", "projekt": "Probe", "start": true }),
        );
        assert!(!fehler, "{b}");
        assert_eq!(b["revision"], "rev1");
        assert_eq!(b["abspielkopf"]["laeuft"], true);
        assert_eq!(b["flaeche"]["takte"], 4.0);
        assert_eq!(b["gesendet"], json!(["schnittSpielen", "schnittTransport"]));
        let alles = leitung.gesendet();
        let (typ, felder) = &alles[0];
        assert_eq!(typ, "schnittSpielen");
        assert_eq!(felder["tempo"], 120.0);
        assert_eq!(felder["clips"][0]["pfad"], "C:/m/a.wav");
        assert_eq!(felder["clips"][0]["gain"], 1.0);
        // -6 dB sind der Faktor 0,501; die Polarität reist mit.
        let gain = felder["clips"][1]["gain"].as_f64().unwrap();
        assert!((gain - 0.5012).abs() < 1e-3, "{gain}");
        assert_eq!(felder["clips"][1]["polaritaet"], true);
        assert_eq!(felder["clips"][1]["einblendKurve"], Value::Null);
        assert_eq!(felder["spuren"][1]["stumm"], true);
        assert_eq!(felder["spuren"][1]["db"], -3.0);
        assert!(
            felder["spuren"][0].get("kette").is_none(),
            "eine neutrale Kette geht nicht hinaus"
        );
        assert!(
            felder.get("kanonisch").is_none(),
            "ohne Abschnitt genügt die Clipliste"
        );

        for (args, erwartet) in [
            (
                json!({ "aktion": "springen", "takt": 2.5 }),
                json!({ "aktion": "springen", "takt": 2.5 }),
            ),
            (
                json!({ "aktion": "schleife", "von": 1, "bis": 3 }),
                json!({ "aktion": "loop", "von": 1.0, "bis": 3.0 }),
            ),
            (
                json!({ "aktion": "schleifeAus" }),
                json!({ "aktion": "loopAus" }),
            ),
            (
                json!({ "aktion": "scrub", "takt": 1 }),
                json!({ "aktion": "scrub", "takt": 1.0 }),
            ),
            (
                json!({ "aktion": "scrubAus" }),
                json!({ "aktion": "scrubAus" }),
            ),
            (json!({ "aktion": "pause" }), json!({ "aktion": "pause" })),
        ] {
            let (b, fehler) = rufe(&d, "schnitt_abspielen", args.clone());
            assert!(!fehler, "{args}: {b}");
            let (typ, felder) = leitung.gesendet().pop().unwrap();
            assert_eq!(typ, "schnittTransport");
            assert_eq!(felder, erwartet, "{args}");
        }
        // Eine Schleife, die rückwärts läuft, und eine Stelle hinter der Fläche gehen nicht hinaus.
        let zahl = leitung.gesendet().len();
        for args in [
            json!({ "aktion": "schleife", "von": 3, "bis": 1 }),
            json!({ "aktion": "springen", "takt": -1 }),
        ] {
            let (b, fehler) = rufe(&d, "schnitt_abspielen", args);
            assert!(fehler, "{b}");
        }
        assert_eq!(leitung.gesendet().len(), zahl);

        // werte: nur hörbar, mit der Grenze des Agenten.
        let (w, fehler) = rufe(
            &d,
            "schnitt_abspielen",
            json!({ "aktion": "werte", "spuren": [{ "spur": 2, "stumm": false, "db": -12 }] }),
        );
        assert!(!fehler, "{w}");
        let (typ, felder) = leitung.gesendet().pop().unwrap();
        assert_eq!(typ, "schnittWerte");
        assert_eq!(
            felder["spuren"][1],
            json!({ "stumm": false, "solo": false, "db": -12.0, "pan": 0.0 })
        );
        assert_eq!(
            felder["spuren"].as_array().unwrap().len(),
            2,
            "die ganze Spurliste geht mit"
        );
        let (g, fehler) = rufe(
            &d,
            "schnitt_abspielen",
            json!({ "aktion": "werte", "spuren": [{ "spur": 1, "db": 3 }] }),
        );
        assert!(fehler);
        assert_eq!(g["status"], "grenze");

        let (e, fehler) = rufe(&d, "schnitt_abspielen", json!({ "aktion": "entladen" }));
        assert!(!fehler, "{e}");
        assert_eq!(e["abspielkopf"]["geladen"], false);
    }

    #[test]
    fn mcp_schnitt_die_laufende_flaeche_des_menschen_wird_nicht_ersetzt() {
        let (d, _puppe, leitung) = mit(alle_rechte());
        leitung.aendere(|bild| {
            bild.status["schnitt"] =
                json!({ "laeuft": true, "frame": 100, "takt": 1.0, "frames": 384000 });
        });
        for args in [
            json!({ "aktion": "laden", "projekt": "Probe" }),
            json!({ "aktion": "entladen" }),
        ] {
            let (b, fehler) = rufe(&d, "schnitt_abspielen", args);
            assert!(fehler, "{b}");
            assert_eq!(b["status"], "flaeche_laeuft");
            assert_eq!(b["werkzeug"], "ueberschreiben");
        }
        assert!(leitung.gesendet().is_empty(), "nichts ging hinaus");
        // werte an einer fremden Fläche: nein.
        let (w, fehler) = rufe(
            &d,
            "schnitt_abspielen",
            json!({ "aktion": "werte", "masterDb": -6 }),
        );
        assert!(fehler);
        assert_eq!(w["status"], "flaeche_fremd");
        // Der Transport geht - wie an einem Deck.
        let (p, fehler) = rufe(&d, "schnitt_abspielen", json!({ "aktion": "pause" }));
        assert!(!fehler, "{p}");
        leitung.aendere(|bild| bild.status["schnitt"]["laeuft"] = json!(true));
        // Über ueberschreiben (dort fragt der Host) wird ersetzt.
        let (u, fehler) = rufe(
            &d,
            "ueberschreiben",
            json!({ "aktion": "flaecheErsetzen", "projekt": "Probe" }),
        );
        assert!(!fehler, "{u}");
        assert!(
            leitung
                .gesendet()
                .iter()
                .any(|(typ, _)| typ == "schnittSpielen")
        );
        // Ohne spielen geht nichts davon.
        let (ohne, _, leitung2) = mit(rechte_ohne(Recht::Spielen));
        let (r, fehler) = rufe(
            &ohne,
            "schnitt_abspielen",
            json!({ "aktion": "laden", "projekt": "Probe" }),
        );
        assert!(fehler);
        assert_eq!(r["status"], "recht_fehlt");
        assert!(leitung2.gesendet().is_empty());
    }

    #[test]
    fn mcp_schnitt_mit_abschnitt_geht_der_kanonische_stand_mit() {
        let (d, puppe, leitung) = mit(alle_rechte());
        puppe.sicht.lock().unwrap()["gruppen"] = json!([{ "id": "g1", "name": "Strophe", "spur": 0, "startTakt": 8.0, "laengeTakte": 4.0 }]);
        let (b, fehler) = rufe(
            &d,
            "schnitt_abspielen",
            json!({ "aktion": "laden", "projekt": "Probe" }),
        );
        assert!(!fehler, "{b}");
        let alles = leitung.gesendet();
        let (_, felder) = &alles[0];
        assert_eq!(felder["kanonisch"]["projekt"], "Probe");
        assert_eq!(felder["kanonisch"]["revision"], "rev1");
        assert_eq!(felder["kanonisch"]["editRevision"], 7);
        assert_eq!(felder["kanonisch"]["sicht"]["v"], 2);
    }

    fn warte_auf_job(d: &Dienst, job: &str) -> Value {
        for _ in 0..400 {
            let (stand, _) = rufe(d, "job_status", json!({ "jobId": job }));
            if stand["status"] != "laeuft" {
                return stand;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("der Job {job} wurde nicht fertig");
    }

    /// Was die Engine bestätigt — Klangziel, Bereich und der Beleg je Datei — kommt beim Agenten an, dazu `bestaetigt`.
    /// Kontrolle: Ohne die Felder (ältere Engine) steht davon nichts da, und eine Datei ohne Beleg macht `bestaetigt`
    /// falsch.
    #[test]
    fn export_ergebnis_reicht_ziel_bereich_und_beleg_durch() {
        let mit = export_ergebnis(&json!({
            "type": "schnittFertig", "id": 1, "pfad": "mix.wav", "dauerS": 4.0, "spitze": 0.5,
            "ziel": "mastermix", "bereich": { "vonTakt": 1.0, "bisTakt": 3.0 },
            "dateien": [
                { "pfad": "mix.wav", "spur": null, "dauerS": 4.0, "spitzeDbfs": -6.0, "bibliothek":true,
                  "beleg": { "art": "wav", "bytes": 1_536_044, "frames": 192_000, "abtastrate": 48_000, "kanaele": 2, "bits": 32 } },
                { "pfad": "weg.wav", "spur": 0, "dauerS": 4.0, "spitzeDbfs": -6.0, "belegFehler": "weg.wav: nicht lesbar" }
            ]
        }));
        assert_eq!(mit["ziel"], "mastermix", "{mit}");
        assert_eq!(mit["bereich"]["vonTakt"], 1.0, "{mit}");
        assert_eq!(mit["dateien"][0]["beleg"]["frames"], 192_000, "{mit}");
        assert_eq!(mit["dateien"][0]["bibliothek"], true);
        assert_eq!(
            mit["dateien"][1]["belegFehler"], "weg.wav: nicht lesbar",
            "{mit}"
        );
        assert_eq!(mit["bestaetigt"], false, "eine Datei ohne Beleg: {mit}");
        let ganz = export_ergebnis(&json!({
            "type": "schnittFertig", "id": 2, "pfad": "mix.wav", "dauerS": 8.0, "spitze": 0.5, "ziel": "schnittmix",
            "dateien": [{ "pfad": "mix.wav", "dauerS": 8.0, "spitzeDbfs": -6.0,
                          "beleg": { "art": "wav", "bytes": 3_072_044, "frames": 384_000, "abtastrate": 48_000, "kanaele": 2, "bits": 32 } }]
        }));
        assert_eq!(ganz["bestaetigt"], true, "{ganz}");
        assert!(
            ganz.get("bereich").is_none(),
            "die ganze Fläche hat keinen Bereich: {ganz}"
        );
        let alt = export_ergebnis(&json!({
            "type": "schnittFertig", "id": 3, "pfad": "mix.wav", "dauerS": 4.0, "spitze": 0.5,
            "dateien": [{ "pfad": "mix.wav", "dauerS": 4.0, "spitzeDbfs": -6.0 }]
        }));
        for feld in ["ziel", "bereich", "bestaetigt"] {
            assert!(alt.get(feld).is_none(), "{feld} ohne Engine-Feld: {alt}");
        }
        assert!(alt["dateien"][0].get("beleg").is_none(), "{alt}");
    }

    #[test]
    fn mcp_schnitt_export_ist_ein_job_mit_pfad_dauer_und_spitze() {
        let (d, _puppe, leitung) = mit(alle_rechte());
        leitung.antwortet(
            "schnittRendern",
            json!({
                "type": "schnittFertig", "id": 1, "pfad": "Z:/nirgends/schnitte/mix.wav", "dauerS": 8.004, "spitze": 0.5,
                "dateien": [
                    { "pfad": "Z:/nirgends/schnitte/mix.wav", "spur": null, "dauerS": 8.004, "spitzeDbfs": -6.02, "format": "int24" },
                    { "pfad": "Z:/nirgends/schnitte/mix_spur1.wav", "spur": 0, "dauerS": 8.004, "spitzeDbfs": -6.02 }
                ]
            }),
        );
        let (b, fehler) = rufe(
            &d,
            "schnitt_export",
            json!({ "projekt": "Probe", "stems": true, "stemSpuren": [0], "format": "wav", "bitformat": "int24",
                    "bereich": { "vonTakt": 0, "bisTakt": 2 }, "cueSheet": true, "zielrate": 48000,
                    "wavInfo": true, "ordnerJeExport": true }),
        );
        assert!(!fehler, "{b}");
        assert_eq!(b["status"], "laeuft");
        assert_eq!(b["revision"], "rev1");
        let job = b["jobId"].as_str().unwrap().to_string();
        let stand = warte_auf_job(&d, &job);
        assert_eq!(stand["status"], "fertig", "{stand}");
        assert_eq!(stand["fortschritt"], 1.0);
        assert_eq!(stand["ergebnis"]["pfad"], "Z:/nirgends/schnitte/mix.wav");
        assert_eq!(stand["ergebnis"]["dauerS"], 8.0);
        assert_eq!(stand["ergebnis"]["spitzeDbfs"], -6.0);
        assert!(stand["ergebnis"].get("uebersteuert").is_none());
        assert_eq!(
            stand["ergebnis"]["dateien"][1]["spur"], 1,
            "Spuren zählen ab 1"
        );
        assert!(stand["ergebnis"]["dateien"][0].get("spur").is_none());
        let (typ, felder) = leitung
            .gesendet()
            .into_iter()
            .find(|(t, _)| t == "schnittRendern")
            .unwrap();
        assert_eq!(typ, "schnittRendern");
        assert_eq!(felder["stems"], true);
        assert_eq!(felder["stemSpuren"], json!([0]));
        assert_eq!(felder["wavInfo"], true);
        assert_eq!(felder["ordnerJeExport"], true);
        assert_eq!(felder["bitformat"], "int24");
        assert_eq!(felder["bereich"], json!({ "vonTakt": 0.0, "bisTakt": 2.0 }));
        assert_eq!(
            felder["marken"][0]["name"], "Drop",
            "das Cue-Sheet bekommt die Marken"
        );
        assert!(
            felder["name"].as_str().unwrap().starts_with("Probe-"),
            "ohne Namen: Projekt und Uhrzeit"
        );
        // Ungültiges geht nicht hinaus.
        for args in [
            json!({ "projekt": "Probe", "format": "mp3" }),
            json!({ "projekt": "Probe", "zielrate": 22050 }),
            json!({ "projekt": "Probe", "stemSpuren": [-1] }),
            json!({ "projekt": "Probe", "bereich": { "vonTakt": 4, "bisTakt": 2 } }),
        ] {
            let (b, fehler) = rufe(&d, "schnitt_export", args.clone());
            assert!(fehler, "{args}: {b}");
        }
        // Ohne exportieren kein Export.
        let (ohne, _, leitung2) = mit(rechte_ohne(Recht::Exportieren));
        let (r, fehler) = rufe(&ohne, "schnitt_export", json!({ "projekt": "Probe" }));
        assert!(fehler);
        assert_eq!(r["status"], "recht_fehlt");
        assert!(leitung2.gesendet().is_empty());
    }

    #[test]
    fn mcp_schnitt_export_ueberschreibt_eine_vorhandene_datei_nur_ueber_ueberschreiben() {
        let ordner = std::env::temp_dir().join(format!("hades-mcp-schnitt-{}", std::process::id()));
        std::fs::create_dir_all(&ordner).unwrap();
        std::fs::write(ordner.join("mix.wav"), b"x").unwrap();
        let fertig = json!({
            "type": "schnittFertig", "id": 1, "pfad": ordner.join("erster.wav").to_string_lossy(),
            "dauerS": 1.0, "spitze": 1.5, "dateien": []
        });
        let (d, _puppe, leitung) = mit(alle_rechte());
        leitung.antwortet("schnittRendern", fertig);
        // Der erste Export nennt dem Adapter den Ordner (er hängt die Uhrzeit an, solange er ihn nicht kennt).
        let (b, fehler) = rufe(
            &d,
            "schnitt_export",
            json!({ "projekt": "Probe", "name": "erster" }),
        );
        assert!(!fehler, "{b}");
        // Liegt der Ordner schon da (ein Quellbaum mit Daten), kennt er ihn von Anfang an.
        if b["exportOrdner"].is_null() {
            assert!(b["name"].as_str().unwrap().starts_with("erster-"), "{b}");
            assert!(b["hinweis"].is_string());
        }
        let stand = warte_auf_job(&d, b["jobId"].as_str().unwrap());
        assert_eq!(
            stand["ergebnis"]["uebersteuert"], true,
            "über 0 dBFS wird gesagt"
        );
        // Jetzt kennt er ihn: Der vorhandene Name wird abgelehnt, nichts geht hinaus.
        let vorher = leitung.gesendet().len();
        let (v, fehler) = rufe(
            &d,
            "schnitt_export",
            json!({ "projekt": "Probe", "name": "mix" }),
        );
        assert!(fehler, "{v}");
        assert_eq!(v["status"], "export_vorhanden");
        assert_eq!(v["vorhanden"][0], "mix.wav");
        assert_eq!(v["werkzeug"], "ueberschreiben");
        assert_eq!(leitung.gesendet().len(), vorher);
        // Kontrolle: ein freier Name geht, und zwar unverändert.
        let (frei, fehler) = rufe(
            &d,
            "schnitt_export",
            json!({ "projekt": "Probe", "name": "neu" }),
        );
        assert!(!fehler, "{frei}");
        assert_eq!(frei["name"], "neu");
        warte_auf_job(&d, frei["jobId"].as_str().unwrap());
        // Über ueberschreiben wird ersetzt.
        let (u, fehler) = rufe(
            &d,
            "ueberschreiben",
            json!({ "aktion": "exportUeberschreiben", "projekt": "Probe", "name": "mix" }),
        );
        assert!(!fehler, "{u}");
        assert_eq!(u["name"], "mix");
        assert_eq!(u["ersetzt"], true);
        warte_auf_job(&d, u["jobId"].as_str().unwrap());
        // ... aber nicht ohne das Recht exportieren.
        let (ohne, _, _) = mit(rechte_ohne(Recht::Exportieren));
        let (r, fehler) = rufe(
            &ohne,
            "ueberschreiben",
            json!({ "aktion": "exportUeberschreiben", "projekt": "Probe", "name": "mix" }),
        );
        assert!(fehler);
        assert_eq!(r["status"], "recht_fehlt");
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Ein Motor für die Materialrouten: Er merkt sich Methode und Pfad.
    struct Materialpuppe(Mutex<Vec<(String, String)>>);

    impl Motor for Materialpuppe {
        fn hole(&self, pfad: &str) -> MotorErgebnis {
            self.0.lock().unwrap().push(("GET".into(), pfad.into()));
            let viele: Vec<f64> = (0..2000).map(|i| f64::from(i) * 0.25).collect();
            Ok(HttpAntwort {
                status: 200,
                rumpf: json!({ "einsaetze": viele, "fensterS": 90.0 }).to_string(),
                ..Default::default()
            })
        }
        fn setze(&self, _pfad: &str, _rumpf: &str) -> MotorErgebnis {
            Ok(HttpAntwort {
                status: 500,
                ..Default::default()
            })
        }
        fn sende_post(
            &self,
            pfad: &str,
        ) -> Result<crate::klangdaten::Rohantwort, crate::http::MotorFehler> {
            self.0.lock().unwrap().push(("POST".into(), pfad.into()));
            Ok(crate::klangdaten::Rohantwort {
                status: 200,
                bytes: json!({ "quelle": "C:/d/abgeleitet/x.wav", "name": "x.wav" })
                    .to_string()
                    .into_bytes(),
            })
        }
    }

    #[test]
    fn mcp_schnitt_material_daempft_und_verweist_auf_die_untersuchung() {
        let motor = Arc::new(Materialpuppe(Mutex::new(Vec::new())));
        let d = crate::testhilfe::dienst_mit_motor(motor.clone(), alle_rechte());
        let (g, fehler) = rufe(
            &d,
            "schnitt_material",
            json!({ "aktion": "daempfen", "pfad": "x.wav", "vonS": 1, "bisS": 2, "vonHz": 3000, "bisHz": 5000, "faktor": 0 }),
        );
        assert!(!fehler, "{g}");
        assert_eq!(g["datei"], "C:/d/abgeleitet/x.wav");
        let (u, fehler) = rufe(
            &d,
            "schnitt_material",
            json!({ "aktion": "daempfen", "pfad": "x.wav", "vonS": 1 }),
        );
        assert!(fehler, "{u}");
        assert_eq!(u["status"], "unvollstaendig");
        // Einsätze und Trennung haben je ein Werkzeug: hier wird verwiesen, nicht gerechnet.
        let (v, fehler) = rufe(
            &d,
            "schnitt_material",
            json!({ "aktion": "slices", "pfad": "C:/m/a b.wav" }),
        );
        assert!(fehler, "{v}");
        assert_eq!(v["status"], "ungueltig");
        let rufe_liste = motor.0.lock().unwrap().clone();
        assert_eq!(
            rufe_liste,
            [(
                "POST".to_string(),
                "/spektrum-daempfen?pfad=x.wav&von_s=1&bis_s=2&von_hz=3000&bis_hz=5000&faktor=0"
                    .to_string()
            )],
            "nur der vollständige Ruf ging hinaus"
        );
        // Ohne analysieren keine Bearbeitung des Materials.
        let ohne =
            crate::testhilfe::dienst_mit_motor(motor.clone(), rechte_ohne(Recht::Analysieren));
        let (r, fehler) = rufe(
            &ohne,
            "schnitt_material",
            json!({ "aktion": "daempfen", "pfad": "x.wav" }),
        );
        assert!(fehler);
        assert_eq!(r["status"], "recht_fehlt");
    }

    #[test]
    fn mcp_schnitt_material_kann_die_neue_wav_hinter_neunzig_s_platzieren() {
        let motor = Arc::new(Materialpuppe(Mutex::new(Vec::new())));
        let d = crate::testhilfe::dienst_mit_motor(motor.clone(), alle_rechte());
        let args = json!({"aktion":"daempfen","pfad":"x.wav","vonS":102,"bisS":103,"vonHz":200,"bisHz":1000,
            "materialVonS":100,"materialBisS":108});
        let (wert, fehler) = rufe(&d, "schnitt_material", args.clone());
        assert!(!fehler, "{wert}");
        assert!(
            motor.0.lock().unwrap()[0]
                .1
                .contains("material_von_s=100&material_bis_s=108")
        );
        let mut falsch = args;
        falsch["materialBisS"] = json!(99);
        let (_, fehler) = rufe(&d, "schnitt_material", falsch);
        assert!(fehler);
        assert_eq!(
            motor.0.lock().unwrap().len(),
            1,
            "falscher Bereich geht nicht hinaus"
        );
    }

    #[test]
    fn mcp_schnitt_auftrag_uebersetzt_kette_pegelfahrt_und_stille() {
        let sicht = json!({
            "tempo": 100.0,
            "spuren": [
                { "db": -2.0, "kette": { "eq": [0.0, 0.5, 0.25], "filter": 0.4, "guete": 1.2 } },
                { "eingefroren": true }
            ],
            "clips": [{ "pfad": "a.wav", "spur": 0, "startTakt": 1.0, "laengeTakte": 2.0, "db": -60.0, "einblendKurve": "equalPower" }]
        });
        let dokument = json!({
            "rootArrangementId": "w",
            "arrangements": [{ "id": "w", "trackIds": ["t0", "t1"] }],
            "tracks": [{ "id": "t0", "deckId": null, "content": { "kind": "audio" } }, { "id": "t1", "deckId": null, "content": { "kind": "audio" } }],
            "automation": [
                { "id": "b0", "targetId": "t0", "parameter": "spurPegel", "enabled": true, "points": [{ "at": { "tick": 3840 }, "value": 0.5, "curve": "linear" }] },
                { "id": "b1", "targetId": "t1", "parameter": "spurPegel", "enabled": true, "points": [{ "at": { "tick": 0 }, "value": 0.2, "curve": "linear" }] }
            ]
        });
        let (clips, spuren) = auftrag(&sicht, &dokument);
        assert_eq!(clips[0]["gain"], 0.0, "-60 dB sind exakte Stille");
        assert_eq!(clips[0]["einblendKurve"], "equalPower");
        assert_eq!(clips[0]["ausblendKurve"], Value::Null);
        assert_eq!(
            spuren[0]["kette"],
            json!({ "isolator": { "tief": 0.0, "mitte": 0.5, "hoch": 0.25 }, "filter": { "wert": 0.4, "resonanz": 1.2 } })
        );
        assert_eq!(
            spuren[0]["pegelBahn"],
            json!([{ "takt": 1.0, "wert": 0.5, "kurve": "linear" }])
        );
        assert_eq!(spuren[1]["eingefroren"], true);
        assert!(
            spuren[1].get("pegelBahn").is_none(),
            "der Stem trägt die Fahrt schon"
        );
        assert_eq!(sicherer_name("Mein Mix/../x"), "Mein_Mix____x");
        assert!(braucht_kanonisch(
            &json!({ "clips": [{ "warp": true }] }),
            &dokument
        ));
        assert!(!braucht_kanonisch(&sicht, &dokument));
    }

    #[test]
    fn mcp_schnitt_aktive_arrangementeffekte_gehen_kanonisch_in_vorschau_und_wiedergabe() {
        let sicht = json!({"spuren":[{}],"clips":[]});
        let mut dokument = json!({
            "rootArrangementId":"w",
            "arrangements":[{"id":"w","trackIds":["t0"]}],
            "tracks":[{"id":"t0","channel":{"effectSend":1.0,"effects":[
                {"id":"fx","enabled":true,"bypassed":false,"mix":0.2}
            ]}}]
        });
        assert!(braucht_kanonisch(&sicht, &dokument));
        dokument["tracks"][0]["channel"]["effects"][0]["mix"] = json!(0.0);
        assert!(!braucht_kanonisch(&sicht, &dokument));
        dokument["tracks"][0]["channel"]["effects"][0]["mix"] = json!(0.2);
        dokument["tracks"][0]["channel"]["effects"][0]["bypassed"] = json!(true);
        assert!(!braucht_kanonisch(&sicht, &dokument));
    }

    #[test]
    fn mcp_schnitt_fx_mix_und_filterbahnen_aktivieren_den_kanonischen_plan() {
        let sicht = json!({"spuren":[{}],"clips":[]});
        let mut dokument = json!({
            "rootArrangementId":"w",
            "arrangements":[{"id":"w","trackIds":["t0"]}],
            "tracks":[{"id":"t0","channel":{"effectSend":1.0,"effects":[
                {"id":"fx","enabled":true,"bypassed":false,"mix":0.0}
            ]}}],
            "automation":[{"id":"mix","targetId":"t0","effectId":"fx","parameter":"mix","enabled":true,"points":[{"value":0.8}]}]
        });
        assert!(braucht_kanonisch(&sicht, &dokument));

        dokument["tracks"][0]["channel"]["effects"][0]["enabled"] = json!(false);
        assert!(!braucht_kanonisch(&sicht, &dokument));

        dokument["tracks"][0]["channel"]["effects"][0]["enabled"] = json!(true);
        dokument["tracks"][0]["channel"]["effectSend"] = json!(0.0);
        assert!(!braucht_kanonisch(&sicht, &dokument));

        dokument["tracks"][0]["channel"]["effectSend"] = json!(1.0);
        dokument["automation"] = json!([{
            "id":"mix-rhythmus", "targetId":"t0", "effectId":"fx", "parameter":"mix",
            "enabled":true, "points":[], "rhythmus":{"tiefe":0.5}
        }]);
        assert!(braucht_kanonisch(&sicht, &dokument));
        dokument["automation"] = json!([{
            "id":"filter", "targetId":"t0", "parameter":"filter", "enabled":true,
            "points":[{"value":-0.5}]
        }]);
        assert!(braucht_kanonisch(&sicht, &dokument));
        dokument["automation"][0]["points"] = json!([]);
        dokument["automation"][0]["rhythmus"] = json!({"tiefe":0.5});
        assert!(braucht_kanonisch(&sicht, &dokument));
    }
}
