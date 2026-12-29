//! Persistente Fragen, native A/B-Assets und vollständiger Projektzugriff. Der HTTP-Motor besitzt
//! Zugang und Wiederverbindung; kein sitzungsfester Client.
//!
//! - Jede Quittung nennt `bearbeitung` und `bearbeitungGrund`.
//! - Höchstens 64 Runden und 256 KiB; Lesen und Antwort zeigen nicht alle.
//! - Geänderte Kanalwerte und Effektinstanzen eines Dokuments halten die Grenzen des Agenten,
//!   sonst nur über `ueberschreiben`.

use crate::analyse_auftrag::VORSCHAU;
use crate::{Dienst, Recht, name_taugt, text_von, url_kodieren, werkzeug_fehler};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;

/// Höchstens so viele Runden je Projekt.
const RUNDEN_MAX: usize = 64;
/// Alle Runden zusammen, kompakt kodiert: Das Projekt bleibt so weit unter der Grenze
/// des Routers (16 MiB), und ein Schritt des Bearbeitungsdienstes bleibt klein.
const RUNDEN_BYTES_MAX: usize = 256 * 1024;
/// `reviewsLesen` ohne `runde` zeigt die jüngsten so viele.
const RUNDEN_ZEIGEN: usize = 8;

/// Die Aktionen, die `ueberschreiben` (`projektDokumentSchreiben`) nach der Nachfrage trotzdem
/// schreibt — die vier Schreibwege dieses Moduls.
const SCHREIBAKTIONEN: [&str; 4] = [
    "dokumentSchreiben",
    "dokumentAnlegen",
    "reviewStarten",
    "reviewAntwort",
];

pub(super) fn right(args: &Value) -> Option<Recht> {
    Some(match args["aktion"].as_str()? {
        "vorschau" => Recht::Exportieren,
        "vorschauLesen" | "reviewsLesen" | "dokumentLesen" => Recht::Lesen,
        "reviewStarten" | "reviewAntwort" | "dokumentAnlegen" | "dokumentSchreiben" => {
            Recht::Bearbeiten
        }
        _ => return None,
    })
}

pub(super) fn extend_schema(schema: &mut Value) {
    schema["properties"]["aktion"]["description"] = json!(
        "Vorgabe lesen. vorschau (Recht exportieren) startet einen Job: job_status bringt die Referenz, job_abbrechen beendet ihn. vorschauLesen/reviewsLesen/dokumentLesen: lesen. reviewStarten/reviewAntwort/dokumentAnlegen/dokumentSchreiben: bearbeiten. dokumentSchreiben ist Vollersatz des gespeicherten Dokuments mit erwartet (CAS); Fachaktionen bevorzugen. Löscht ein Schreiben Rückgängig-Schritte oder überschreitet es deine Grenzen, geht es nur über ueberschreiben (projektDokumentSchreiben). Das Hörurteil schreibt nur der Mensch auf der Vorschauseite. aktivierenMitKlang braucht bearbeiten UND spielen."
    );
    if let Some(actions) = schema["properties"]["aktion"]["enum"].as_array_mut() {
        actions.extend(
            [
                "vorschau",
                "vorschauLesen",
                "reviewsLesen",
                "reviewStarten",
                "reviewAntwort",
                "dokumentLesen",
                "dokumentAnlegen",
                "dokumentSchreiben",
            ]
            .map(|s| json!(s)),
        );
    }
    let props = schema["properties"].as_object_mut();
    let Some(props) = props else {
        return;
    };
    let time = json!({"type":"object","additionalProperties":false,"properties":{
        "tick":{"type":"integer","minimum":0,"maximum":9007199254740991i64},
        "subTick":{"type":"integer","minimum":0,"maximum":4294967295u32}},"required":["tick"]});
    let source = json!({"type":"object","additionalProperties":false,"properties":{
        "projekt":{"type":"string"},"revision":{"type":"string"},"muster":{"type":"string"},
        "spuren":{"type":"array","items":{"type":"string"},"description":"Stabile Spurkennungen; leer meint alle"},
        "noten":{"type":"array","items":{"type":"string"},"description":"Notenkennungen innerhalb der Spurauswahl; leer meint alle"}},
        "required":["projekt","revision","muster"]});
    for (name, field) in [
        (
            "vorschau",
            json!({"type":"object","additionalProperties":false,"properties":{
            "kennung":{"type":"string","pattern":"^[A-Za-z0-9_-]{1,64}$"},"a":source,"b":source,
            "start":time,"end":time,"pegelabgleich":{"type":"boolean","default":true},
            "ausklangMs":{"type":"integer","minimum":0,"maximum":2000,"default":0}},
            "required":["kennung","a","b","start","end"],
            "description":"vorschau: maximal 30 s derselben Musterzeit, gleiche Tempi; a Referenz, b Kandidat. Isolierte gespeicherte Instrumente, vor Pult-Master; kein Livebefehl. RMS-Abgleich senkt nur ab, keine LUFS-Normalisierung."}),
        ),
        (
            "kennung",
            json!({"type":"string","description":"vorschauLesen oder reviewStarten: unveränderliche Assetkennung; nach Wiederverbindung wieder lesbar"}),
        ),
        (
            "runde",
            json!({"type":"string","description":"Neue eindeutige Reviewkennung (reviewStarten), offene Runde (reviewAntwort) oder die eine Runde, die reviewsLesen zeigt"}),
        ),
        (
            "frage",
            json!({"type":"string","maxLength":2000,"description":"reviewStarten: konkrete noch offene Frage; keine neue Runde solange eine offen ist"}),
        ),
        (
            "umfang",
            json!({"type":"string","maxLength":2000,"description":"reviewStarten: beabsichtigte Änderung und ausdrücklich zu erhaltende Figuren"}),
        ),
        (
            "antwort",
            json!({"type":"string","maxLength":4000,"description":"reviewAntwort: Antwort genau auf die gespeicherte Frage; der Messbefund ist kein Hörurteil"}),
        ),
        (
            "dokument",
            json!({"type":"object","description":"Vollständiges kanonisches Objekt, niemals eine gekürzte projekt_ausgeben-Antwort. dokumentAnlegen: NEUER Name, erwartet=neu. dokumentSchreiben: ausdrücklicher Vollersatz derselben Projektidentität, erwartet aus dokumentLesen; Engine prüft CAS, Schema, Favoritenschutz und Sitzung. Hörurteile bleiben, wie sie gelesen wurden."}),
        ),
    ] {
        props.insert(name.into(), field);
    }
}

/// Trägt die Aktion `projektDokumentSchreiben` in den `tools/list`-Eintrag von
/// `ueberschreiben` ein — wie `effektfolge::ergaenze_schutz` es für seine Aktion tut.
pub(crate) fn ergaenze_ueberschreiben(name: &str, eintrag: &mut Value) {
    if name != "ueberschreiben" {
        return;
    }
    if let Some(aktionen) = eintrag
        .pointer_mut("/inputSchema/properties/aktion/enum")
        .and_then(Value::as_array_mut)
    {
        aktionen.push(json!("projektDokumentSchreiben"));
        aktionen.push(json!("sequenzerQuelleErsetzen"));
    }
    if let Some(felder) = eintrag
        .pointer_mut("/inputSchema/properties")
        .and_then(Value::as_object_mut)
    {
        felder.insert(
            "auftrag".into(),
            json!({"type":"object","description":"projektDokumentSchreiben: der von sequenzer_projekt abgelehnte Auftrag mit allen Feldern (aktion dokumentSchreiben, dokumentAnlegen, reviewStarten oder reviewAntwort). Er wird geschrieben, auch wenn er Rückgängig-Schritte löscht oder deine Grenzen überschreitet; Hörurteile bleiben, wie gelesen. sequenzerQuelleErsetzen: der vollständige sequenzer_uebergeben-Auftrag mit aktion starten und konfliktregel ersetzen-wenn-gestoppt; ersetzt die geladene Deckquelle unter den unveränderten Engine-Konfliktprüfungen."}),
        );
    }
}

fn bounded_text(args: &Value, field: &str, max: usize) -> Result<String, String> {
    text_von(args, field)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s.chars().count() <= max)
        .ok_or_else(|| format!("{field} braucht 1 bis {max} Zeichen"))
}

fn rounds(project: &Value) -> Result<Vec<Value>, String> {
    match project.pointer("/extensions/reviewRounds") {
        None => Ok(Vec::new()),
        Some(v) => v
            .as_array()
            .cloned()
            .ok_or_else(|| "Gespeicherte Reviewrunden sind ungültig".into()),
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Was eine Runde (und die Antwort an den Agenten) von einer Vorschau behält. Die Kurven und
/// Spektren bleiben im Manifest auf der Platte; die Notenlisten der Auswahl ebenso.
pub(crate) fn preview_reference(manifest: &Value) -> Value {
    let side = |s: &str| {
        let m = &manifest[s];
        let q = &manifest["auftrag"][s];
        json!({
            "projekt": q["projekt"], "revision": q["revision"], "muster": q["muster"],
            "spurenAnzahl": q["spuren"].as_array().map_or(0, Vec::len),
            "notenAnzahl": q["noten"].as_array().map_or(0, Vec::len),
            "dateiRevision": m["dateiRevision"], "gainDb": m["gainDb"],
            "rohRmsDbfs": m["roh"]["rmsDbfs"], "rohSpitzeDbfs": m["roh"]["spitzeDbfs"],
            "rmsDbfs": m["abgeglichen"]["rmsDbfs"], "spitzeDbfs": m["abgeglichen"]["spitzeDbfs"],
            "einsatzFrame": m["roh"]["einsatzFrame"],
        })
    };
    json!({
        "referenz": 1, "kennung": manifest["kennung"], "fassung": manifest["fassung"],
        "start": manifest["start"], "end": manifest["end"], "frames": manifest["frames"],
        "abtastrate": manifest["abtastrate"],
        "pegelabgleich": manifest["pegelabgleich"]["verfahren"],
        "a": side("a"), "b": side("b"),
    })
}

/// Idempotent: Eine Referenz bleibt, wie sie ist.
fn slim_rounds(list: &mut [Value]) {
    for round in list.iter_mut() {
        let Some(objekt) = round.as_object_mut() else {
            continue;
        };
        let voll = objekt.get("vorschau").is_some_and(|v| {
            v.get("referenz").is_none() && v.get("a").is_some_and(|a| a.get("roh").is_some())
        });
        if voll && let Some(vorschau) = objekt.get("vorschau").cloned() {
            objekt.insert("vorschau".into(), preview_reference(&vorschau));
        }
    }
}

/// Zahl und Größe der Runden, bevor ein Projekt sie trägt.
fn check_round_budget(list: &[Value]) -> Result<(), String> {
    if list.len() > RUNDEN_MAX {
        return Err(format!(
            "Höchstens {RUNDEN_MAX} Reviewrunden je Projekt; neue Fassung anlegen"
        ));
    }
    let bytes = serde_json::to_vec(list).map_or(usize::MAX, |v| v.len());
    if bytes > RUNDEN_BYTES_MAX {
        return Err(format!(
            "Die Reviewrunden brauchen {bytes} Bytes, erlaubt sind {RUNDEN_BYTES_MAX}; kürzere Texte oder eine neue Fassung"
        ));
    }
    Ok(())
}

/// Legt die Runden in `extensions.reviewRounds` ab — kleingemacht und geprüft.
fn put_rounds(project: &mut Value, mut list: Vec<Value>) -> Result<(), String> {
    slim_rounds(&mut list);
    check_round_budget(&list)?;
    let objekt = project
        .as_object_mut()
        .ok_or("Das Projekt ist kein Objekt")?;
    let extensions = objekt.entry("extensions").or_insert_with(|| json!({}));
    if !extensions.is_object() {
        *extensions = json!({});
    }
    if let Some(e) = extensions.as_object_mut() {
        e.insert("reviewRounds".into(), Value::Array(list));
    }
    Ok(())
}

fn change_review(
    project: &Value,
    args: &Value,
    manifest: Option<&Value>,
) -> Result<(Value, String), String> {
    let id = bounded_text(args, "runde", 120)?;
    let mut list = rounds(project)?;
    if args["aktion"] == "reviewStarten" {
        let question = bounded_text(args, "frage", 2000)?;
        let scope = bounded_text(args, "umfang", 2000)?;
        if list.len() >= RUNDEN_MAX {
            return Err(format!(
                "Höchstens {RUNDEN_MAX} Reviewrunden je Projekt; neue Fassung anlegen"
            ));
        }
        if list
            .iter()
            .any(|r| r["runde"] == id || r["status"] == "offen")
        {
            return Err(
                "Kennung schon vorhanden oder eine Frage noch offen; zuerst diese beantworten"
                    .into(),
            );
        }
        let manifest = manifest.ok_or("Bestätigte A/B-Vorschau fehlt")?;
        if manifest["fassung"] != 1
            || !manifest["a"]["pfad"].is_string()
            || !manifest["b"]["pfad"].is_string()
        {
            return Err("Vorschau enthält kein vollständiges A/B-Paar".into());
        }
        // Identität, Bereich und Revision kommen vom Enginebeleg, niemals vom Agententext.
        list.push(
            json!({"runde":id,"status":"offen","frage":question,"umfang":scope,
            "vorschau":preview_reference(manifest),"antwort":null,"nutzerbewertung":null}),
        );
    } else {
        if args.get("nutzerbewertung").is_some() {
            return Err("Das Hörurteil schreibt der Mensch auf der Vorschauseite (ansicht); deine Antwort ist der Messbefund".into());
        }
        let answer = bounded_text(args, "antwort", 4000)?;
        let round = list
            .iter_mut()
            .find(|r| r["runde"] == id && r["status"] == "offen")
            .and_then(Value::as_object_mut)
            .ok_or("Die Runde fehlt oder ist bereits beantwortet")?;
        round.insert(
            "antwort".into(),
            json!({"text":answer,"art":"messbefundOderBegruendung"}),
        );
        round.insert("status".into(), json!("beantwortet"));
    }
    let mut p = project.clone();
    put_rounds(&mut p, list)?;
    Ok((p, id))
}

pub(super) fn keep_human_verdicts(read: Option<&Value>, document: &mut Value) -> usize {
    let protected: Vec<Value> = read
        .map(|r| rounds(r).unwrap_or_default())
        .unwrap_or_default()
        .into_iter()
        .filter(|r| !r["nutzerbewertung"].is_null())
        .collect();
    let missing: Vec<Value> = protected
        .iter()
        .filter(|r| {
            !document
                .pointer("/extensions/reviewRounds")
                .and_then(Value::as_array)
                .is_some_and(|list| {
                    list.iter()
                        .any(|candidate| candidate["runde"] == r["runde"])
                })
        })
        .cloned()
        .collect();
    if !missing.is_empty() {
        let object = document.as_object_mut().expect("Dokument bereits geprueft");
        let extensions = object.entry("extensions").or_insert_with(|| json!({}));
        if !extensions.is_object() {
            *extensions = json!({});
        }
        let list = extensions
            .as_object_mut()
            .expect("Objekt hergestellt")
            .entry("reviewRounds")
            .or_insert_with(|| json!([]));
        if !list.is_array() {
            *list = json!([]);
        }
        list.as_array_mut()
            .expect("Liste hergestellt")
            .extend(missing.iter().cloned());
    }
    let gelesen: HashMap<String, Value> = read
        .map(|r| rounds(r).unwrap_or_default())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|r| {
            Some((
                r["runde"].as_str()?.to_string(),
                r["nutzerbewertung"].clone(),
            ))
        })
        .collect();
    let Some(list) = document
        .pointer_mut("/extensions/reviewRounds")
        .and_then(Value::as_array_mut)
    else {
        return 0;
    };
    let mut geaendert = missing.len();
    for round in list.iter_mut().filter_map(Value::as_object_mut) {
        let source = round
            .get("runde")
            .and_then(Value::as_str)
            .and_then(|id| protected.iter().find(|r| r["runde"].as_str() == Some(id)));
        let soll = round
            .get("runde")
            .and_then(Value::as_str)
            .and_then(|id| gelesen.get(id))
            .cloned()
            .unwrap_or(Value::Null);
        let mut korrigiert = false;
        if round.get("nutzerbewertung").unwrap_or(&Value::Null) != &soll {
            round.insert("nutzerbewertung".into(), soll);
            korrigiert = true;
        }
        // Ein echtes Urteil darf auch nicht an eine andere Frage oder Vorschau geheftet werden.
        if let Some(source) = source {
            for field in ["frage", "umfang", "vorschau"] {
                if round.get(field) != source.get(field) {
                    if let Some(value) = source.get(field) {
                        round.insert(field.into(), value.clone());
                    } else {
                        round.remove(field);
                    }
                    korrigiert = true;
                }
            }
        }
        geaendert += usize::from(korrigiert);
    }
    geaendert
}

/// Die Kanalzüge eines Dokuments: Spuren, Decks und Master, nach stabiler Kennung.
fn channels(doc: &Value) -> Vec<(String, &Value)> {
    let mut out = Vec::new();
    for liste in ["tracks", "decks"] {
        for item in doc[liste].as_array().into_iter().flatten() {
            if let (Some(id), Some(kanal)) = (item["id"].as_str(), item.get("channel")) {
                out.push((format!("{liste}:{id}"), kanal));
            }
        }
    }
    if let Some(kanal) = doc.pointer("/master/channel") {
        out.push(("master".into(), kanal));
    }
    out
}

/// Was ein Dokument an Kanalwerten und Effekten gegenüber dem gelesenen Stand ändert und
/// dabei die Grenzen des Agenten überschreitet.
pub(super) fn limit_violations(read: Option<&Value>, doc: &Value) -> Vec<String> {
    let alt: HashMap<String, &Value> = read.map(channels).unwrap_or_default().into_iter().collect();
    let mut verstoesse = Vec::new();
    for (key, kanal) in channels(doc) {
        let vorher = alt.get(&key).copied();
        let geaendert = |feld: &str| vorher.is_none_or(|v| v.get(feld) != kanal.get(feld));
        let fader_max = if key == "master" {
            crate::live::MASTER_MAX_DB
        } else {
            crate::live::FADER_MAX_DB
        };
        if geaendert("gainDb") && kanal["gainDb"].as_f64().is_some_and(|g| g > fader_max) {
            verstoesse.push(format!("{key}: Pegel über {fader_max} dB"));
        }
        if geaendert("trimDb")
            && kanal["trimDb"]
                .as_f64()
                .is_some_and(|t| t > crate::live::TRIM_MAX_DB)
        {
            verstoesse.push(format!("{key}: Trim über +{} dB", crate::live::TRIM_MAX_DB));
        }
        for (band, wert) in kanal["eq"].as_array().into_iter().flatten().enumerate() {
            let vorher_band = vorher.and_then(|v| v["eq"].get(band));
            if vorher_band != Some(wert) && wert.as_f64().is_some_and(|w| w > crate::live::EQ_MAX) {
                verstoesse.push(format!(
                    "{key}: EQ-Band {} hebt an (höchstens {})",
                    band + 1,
                    crate::live::EQ_MAX
                ));
            }
        }
        let alte_effekte: Vec<&Value> = vorher
            .and_then(|v| v["effects"].as_array())
            .into_iter()
            .flatten()
            .collect();
        for effekt in kanal["effects"].as_array().into_iter().flatten() {
            let unveraendert = alte_effekte
                .iter()
                .any(|e| e["id"] == effekt["id"] && *e == effekt);
            if !unveraendert && !crate::effektfolge::effekt_in_grenzen(effekt) {
                verstoesse.push(format!(
                    "{key}: Effekt {} über den Grenzen (Mischung, Rückkopplung/Raum höchstens 0,5, beim Verzerrer Mischung 0,8 und Körper 0 dB, bei der Bewegung Mischung 1 und Rückkopplung ±0,8; Drive 12 dB; Ausgleich 0 dB)",
                    effekt["id"].as_str().unwrap_or("ohne Kennung")
                ));
            }
        }
    }
    verstoesse
}

struct Vorab {
    wort: String,
    grund: Option<String>,
    /// `None`: Die Engine nannte keine Zahl — das zählt wie ein Verlust.
    verloren: Option<u64>,
}

impl Vorab {
    fn wert(&self) -> Value {
        json!({"bearbeitung": self.wort, "bearbeitungGrund": self.grund, "verloren": self.verloren})
    }
}

impl Dienst {
    pub(crate) fn project_review(&self, args: &Value) -> Value {
        self.project_review_mit(args, false)
    }

    /// `ueberschreiben` (`projektDokumentSchreiben`): derselbe Auftrag.
    pub(crate) fn projekt_dokument_erzwingen(&self, args: &Value) -> Value {
        let auftrag = &args["auftrag"];
        let aktion = auftrag["aktion"].as_str().unwrap_or_default();
        if !auftrag.is_object() || !SCHREIBAKTIONEN.contains(&aktion) {
            return werkzeug_fehler(
                &format!(
                    "projektDokumentSchreiben braucht auftrag: den abgelehnten sequenzer_projekt-Auftrag mit aktion {}",
                    SCHREIBAKTIONEN.join(", ")
                ),
                self.kopf("", None, "ungueltig"),
            );
        }
        self.project_review_mit(auftrag, true)
    }

    fn project_review_mit(&self, args: &Value, erzwingen: bool) -> Value {
        let action = args["aktion"].as_str().unwrap_or_default();
        let project = text_von(args, "projekt").unwrap_or_default();
        let reject = |s: &str| werkzeug_fehler(s, self.kopf(&project, None, "abgelehnt"));
        if action == "vorschau" {
            return self.preview_job(args, &project);
        }
        if action == "vorschauLesen" {
            let Some(id) = text_von(args, "kennung") else {
                return reject("vorschauLesen braucht kennung");
            };
            return match self
                .motor
                .hole(&format!("{VORSCHAU}?kennung={}", url_kodieren(&id)))
            {
                Err(e) => self.motor_fehler(&project, &e),
                Ok(r) if r.status == 200 => {
                    let manifest = r.wert();
                    self.werkzeug_ok(
                        &project,
                        None,
                        "ok",
                        json!({"vorschau":preview_reference(&manifest),"ansicht":manifest["ansicht"],
                            "hoerabnahme":false,
                            "hinweis":"Hüllkurven und Spektren zeigt die Vorschauseite (ansicht); hier stehen Referenz und Messwerte."}),
                    )
                }
                Ok(r) => reject(&format!(
                    "Vorschau nicht lesbar ({}): {}",
                    r.status,
                    r.rumpf.trim()
                )),
            };
        }
        if !name_taugt(&project) {
            return reject("Ein erlaubter Projektname fehlt");
        }
        if action == "dokumentAnlegen" {
            if args["erwartet"] != "neu" || !args["dokument"].is_object() {
                return reject(
                    "dokumentAnlegen braucht erwartet=neu und ein vollständiges Dokument",
                );
            }
            let mut document = args["dokument"].clone();
            if document.get("gekuerzt").is_some() || document.get("auslassungen").is_some() {
                return reject("Gekürzte Ausgaben sind kein vollständiges Projekt");
            }
            document["name"] = json!(project);
            let urteile = keep_human_verdicts(None, &mut document);
            let mut runden = rounds(&document).unwrap_or_default();
            slim_rounds(&mut runden);
            if !runden.is_empty()
                && let Err(e) = put_rounds(&mut document, runden)
            {
                return reject(&e);
            }
            let grenzen = limit_violations(None, &document);
            return self.review_write(
                &project,
                "neu",
                &document,
                Schreibart {
                    aktion: "dokumentAnlegen",
                    erzwingen,
                    grenzen,
                    urteile,
                    runde: None,
                },
            );
        }
        let (document, revision) = match self.kanonisch(&project) {
            Ok(p) => p,
            Err(e) => return e,
        };
        if action == "dokumentSchreiben" {
            if args["erwartet"].as_str() != Some(&revision) {
                return werkzeug_fehler(
                    "Projekt geändert; Vollersatz nicht geschrieben",
                    self.kopf(&project, Some(&revision), "konflikt"),
                );
            }
            let mut replacement = args["dokument"].clone();
            if !replacement.is_object()
                || replacement.get("gekuerzt").is_some()
                || replacement.get("auslassungen").is_some()
                || replacement["id"] != document["id"]
            {
                return reject(
                    "Vollersatz braucht das vollständige Dokument derselben Projektidentität; gekürzte Ausgaben sind verboten",
                );
            }
            replacement["name"] = json!(project);
            let urteile = keep_human_verdicts(Some(&document), &mut replacement);
            let mut runden = rounds(&replacement).unwrap_or_default();
            slim_rounds(&mut runden);
            if !runden.is_empty()
                && let Err(e) = put_rounds(&mut replacement, runden)
            {
                return reject(&e);
            }
            let grenzen = limit_violations(Some(&document), &replacement);
            return self.review_write(
                &project,
                &revision,
                &replacement,
                Schreibart {
                    aktion: "dokumentSchreiben",
                    erzwingen,
                    grenzen,
                    urteile,
                    runde: None,
                },
            );
        }
        if action == "dokumentLesen" {
            // Verlustfreies Vollobjekt mit separater Revision, keine implizite Trunkierung.
            // `zeichen` nennt die Länge des kompakten Dokuments, damit eine Kürzung auf dem Weg
            // erkennbar ist.
            let zeichen = document.to_string().chars().count();
            let mut result = self.werkzeug_ok(
                &project,
                Some(&revision),
                "ok",
                json!({"dokument":document,"vollstaendig":true,"zeichen":zeichen}),
            );
            // Das Vollobjekt nur einmal transportieren. Ein textbasierter Host bekommt einen
            // ausdruecklich ungeeigneten Schreibentwurf statt einer still gekappten Zweitkopie.
            result["content"][0]["text"] = json!(json!({
                "projekt":project,"revision":revision,"zeichen":zeichen,
                "gekuerzt":true,"vollstaendig":false,"dokumentIn":"structuredContent.dokument",
                "hinweis":"Der Text ist nur eine Zusammenfassung. Das vollstaendige Dokument steht ausschliesslich in structuredContent.dokument; diese Zusammenfassung niemals zurueckschreiben."
            }).to_string());
            return result;
        }
        if action == "reviewsLesen" {
            return match rounds(&document) {
                Ok(mut r) => {
                    slim_rounds(&mut r);
                    let gesamt = r.len();
                    let gezeigt: Vec<Value> = match text_von(args, "runde") {
                        Some(id) => r.into_iter().filter(|x| x["runde"] == id).collect(),
                        None => r
                            .into_iter()
                            .skip(gesamt.saturating_sub(RUNDEN_ZEIGEN))
                            .collect(),
                    };
                    let ausgelassen = gesamt - gezeigt.len();
                    self.werkzeug_ok(
                        &project,
                        Some(&revision),
                        "ok",
                        json!({"runden":gezeigt,"gesamt":gesamt,"ausgelassen":ausgelassen,
                            "hoerabnahme":false}),
                    )
                }
                Err(e) => reject(&e),
            };
        }
        if args["erwartet"].as_str() != Some(&revision) {
            return werkzeug_fehler(
                "Projekt geändert; Review nicht gespeichert",
                self.kopf(&project, Some(&revision), "konflikt"),
            );
        }
        let manifest = if action == "reviewStarten" {
            let Some(id) = text_von(args, "kennung") else {
                return reject("reviewStarten braucht eine Vorschaukennung");
            };
            match self
                .motor
                .hole(&format!("{VORSCHAU}?kennung={}", url_kodieren(&id)))
            {
                Ok(r) if r.status == 200 => {
                    let manifest = r.wert();
                    if manifest["auftrag"]["b"]["projekt"].as_str() != Some(&project)
                        || manifest["auftrag"]["b"]["revision"].as_str() != Some(&revision)
                    {
                        return reject(
                            "Die Kandidatenvorschau gehört nicht zur aktuellen Projektfassung; neu erzeugen oder passendes Projekt wählen",
                        );
                    }
                    Some(manifest)
                }
                Ok(r) => return reject(&format!("Vorschaubeleg fehlt: {}", r.rumpf)),
                Err(e) => return self.motor_fehler(&project, &e),
            }
        } else {
            None
        };
        let (changed, runde) = match change_review(&document, args, manifest.as_ref()) {
            Ok(p) => p,
            Err(e) => return reject(&e),
        };
        self.review_write(
            &project,
            &revision,
            &changed,
            Schreibart {
                aktion: if action == "reviewStarten" {
                    "reviewStarten"
                } else {
                    "reviewAntwort"
                },
                erzwingen,
                grenzen: Vec::new(),
                urteile: 0,
                runde: Some(runde),
            },
        )
    }

    /// Die Vorschau als Job — angemeldet mit Besitzschein, damit `job_abbrechen` die
    /// Engine erreicht; das Ergebnis ist die Referenz, nicht das ganze Manifest.
    fn preview_job(&self, args: &Value, project: &str) -> Value {
        let reject = |s: &str| werkzeug_fehler(s, self.kopf(project, None, "abgelehnt"));
        let Some(request) = args.get("vorschau").filter(|v| v.is_object()).cloned() else {
            return reject("vorschau braucht den vollständigen Vorschauauftrag");
        };
        let Some(id) = request["kennung"]
            .as_str()
            .filter(|k| valid_id(k))
            .map(str::to_owned)
        else {
            return reject("vorschau.kennung braucht 1 bis 64 Zeichen aus A-Z, a-z, 0-9, - und _");
        };
        let body = request.to_string();
        let roh = Arc::clone(&self.motor);
        let ansicht = if project.is_empty() {
            format!("/vorschau.html?kennung={}", url_kodieren(&id))
        } else {
            format!(
                "/vorschau.html?kennung={}&projekt={}",
                url_kodieren(&id),
                url_kodieren(project)
            )
        };
        let kennung = id.clone();
        self.klang_job("vorschau", &id, move |lauf| {
            let antwort = lauf.motor.setze(VORSCHAU, &body).map_err(|e| {
                format!(
                    "Die Antwort der Engine kam nicht an ({}). Der Besitzschein wird beendet, danach veröffentlicht die Engine nichts mehr; ob das Paar vorher fertig war, sagt vorschauLesen mit kennung {kennung}.",
                    crate::fehler_satz(&e)
                )
            })?;
            if antwort.status != 200 {
                return Err(format!(
                    "Vorschau abgelehnt ({}): {}",
                    antwort.status,
                    antwort.rumpf.trim()
                ));
            }
            let manifest = antwort.wert();
            // Verifiziert heisst: Die Engine liest das Paar erneut und prüft die
            // Dateirevisionen beider WAVs — ohne Schein, die Rechnung ist vorbei.
            let verifiziert = roh
                .hole(&format!("{VORSCHAU}?kennung={}", url_kodieren(&kennung)))
                .is_ok_and(|r| {
                    let wieder = r.wert();
                    r.status == 200
                        && ["a", "b"].iter().all(|s| {
                            wieder[s]["dateiRevision"].is_string()
                                && wieder[s]["dateiRevision"] == manifest[s]["dateiRevision"]
                        })
                });
            Ok(json!({
                "vorschau": preview_reference(&manifest), "ansicht": ansicht,
                "hoerabnahme": false,
                "ergebnisstufen": {"angenommen":true,"rechnend":true,"gespeichert":true,
                    "angewendet":false,"verifiziert":verifiziert},
                "verifikation": "Dateirevisionen beider WAVs erneut gelesen; keine Hörprüfung"
            }))
        })
    }

    fn dry_run(&self, project: &str, body: &str) -> Result<Vorab, Value> {
        let path = format!(
            "/projekt?name={}&format=kanonisch&trocken=1&sitzung={}",
            url_kodieren(project),
            self.sitzung
        );
        let r = self
            .motor
            .setze(&path, body)
            .map_err(|e| self.motor_fehler(project, &e))?;
        let v = r.wert();
        if r.status != 200 || v["trocken"] != true {
            return Err(werkzeug_fehler(
                &format!(
                    "Die Engine nimmt das Dokument nicht an (Status {}): {}",
                    r.status,
                    r.rumpf.trim()
                ),
                self.kopf(project, None, "abgelehnt"),
            ));
        }
        Ok(Vorab {
            wort: v["bearbeitung"].as_str().unwrap_or("unbekannt").to_string(),
            grund: v["bearbeitungGrund"].as_str().map(str::to_owned),
            verloren: v["verloren"].as_u64(),
        })
    }

    fn review_write(
        &self,
        project: &str,
        expected: &str,
        document: &Value,
        art: Schreibart,
    ) -> Value {
        let body = compact_document(document);
        if body.len() > 16 * 1024 * 1024 {
            return werkzeug_fehler(
                "Vollständiges Projekt überschreitet auch kompakt die HTTP-Grenze von 16 MiB; nichts geschrieben",
                self.kopf(project, None, "zu_gross"),
            );
        }
        let vorab = match self.dry_run(project, &body) {
            Ok(v) => v,
            Err(e) => return e,
        };
        if !art.erzwingen {
            let verlust = vorab.verloren != Some(0);
            let ohne_schritt = matches!(vorab.wort.as_str(), "unbekannt" | "zuGross");
            let gesperrt = match art.aktion {
                "dokumentSchreiben" => verlust || ohne_schritt,
                "dokumentAnlegen" => verlust,
                _ => verlust || vorab.wort == "zuGross",
            };
            if !art.grenzen.is_empty() {
                return werkzeug_fehler(
                    &format!(
                        "Das Dokument überschreitet deine Grenzen: {}. Geschrieben wurde nichts; nur ueberschreiben (projektDokumentSchreiben, auftrag: derselbe Auftrag) fragt den Menschen.",
                        art.grenzen.join("; ")
                    ),
                    self.mit_kopf(
                        project,
                        Some(expected),
                        "agent_grenze",
                        json!({"grenzen": art.grenzen, "vorab": vorab.wert()}),
                    ),
                );
            }
            if gesperrt {
                let verloren = vorab
                    .verloren
                    .map_or_else(|| "unbekannt viele".to_string(), |n| n.to_string());
                return werkzeug_fehler(
                    &format!(
                        "{} würde {verloren} Rückgängig-Schritte aller Sitzungen löschen oder ist selbst kein Rückgängig-Schritt (bearbeitung {}{}). Geschrieben wurde nichts; mit ueberschreiben (projektDokumentSchreiben, auftrag: derselbe Auftrag) fragt der Host den Menschen.",
                        art.aktion,
                        vorab.wort,
                        vorab
                            .grund
                            .as_deref()
                            .map(|g| format!(": {g}"))
                            .unwrap_or_default()
                    ),
                    self.mit_kopf(
                        project,
                        Some(expected),
                        "ueberschreiben_noetig",
                        json!({"vorab": vorab.wert()}),
                    ),
                );
            }
        }
        let path = format!(
            "/projekt?name={}&format=kanonisch&erwartet={}&sitzung={}",
            url_kodieren(project),
            url_kodieren(expected),
            self.sitzung
        );
        let response = match self.motor.setze(&path, &body) {
            Ok(r) => r,
            Err(e) => return self.motor_fehler(project, &e),
        };
        let value = response.wert();
        if response.status != 200 {
            return werkzeug_fehler(
                &format!("Projekt nicht geschrieben: {}", response.rumpf),
                self.kopf(
                    project,
                    value["revision"].as_str(),
                    if response.status == 409 {
                        "konflikt"
                    } else {
                        "abgelehnt"
                    },
                ),
            );
        }
        let actual_project = value["projekt"].as_str().unwrap_or(project);
        let runde = art.runde.as_deref().and_then(|id| {
            rounds(document)
                .ok()?
                .into_iter()
                .find(|r| r["runde"] == id)
        });
        let view = runde
            .as_ref()
            .and_then(|r| r["vorschau"]["kennung"].as_str())
            .map(|id| {
                format!(
                    "/vorschau.html?kennung={}&projekt={}",
                    url_kodieren(id),
                    url_kodieren(actual_project)
                )
            });
        let bearbeitung = value["bearbeitung"].as_str().unwrap_or("unbekannt");
        let mut aus = json!({"quittung":value,"bearbeitung":bearbeitung,
            "rueckgaengigMoeglich": bearbeitung == "gemerkt",
            "vorab":vorab.wert(),"ansicht":view,"liveUnveraendert":true,"hoerabnahme":false});
        if let Some(grund) = value.get("bearbeitungGrund").filter(|g| g.is_string()) {
            aus["bearbeitungGrund"] = grund.clone();
        }
        if let Some(runde) = runde {
            aus["runde"] = runde;
        }
        if art.urteile > 0 {
            aus["hoerurteileBewahrt"] = json!(art.urteile);
        }
        if art.erzwingen {
            aus["erzwungen"] = json!(true);
            if !art.grenzen.is_empty() {
                aus["grenzenUeberschritten"] = json!(art.grenzen);
            }
        }
        self.werkzeug_ok(
            actual_project,
            value["revision"].as_str().or(response.revision.as_deref()),
            "geschrieben",
            aus,
        )
    }
}

/// Wie ein Schreiben behandelt wird: welcher Weg, ob nach Nachfrage, was es verletzt.
struct Schreibart {
    aktion: &'static str,
    erzwingen: bool,
    grenzen: Vec<String>,
    urteile: usize,
    runde: Option<String>,
}

/// Gemeinsame verlustfreie Kompaktkodierung der vorhandenen Versionssicherung.
fn compact_document(document: &Value) -> String {
    crate::projekt_version::rumpf(document)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testhilfe::{Puppenmotor, alle_rechte, dienst_mit, rufe};
    use std::sync::Arc;

    fn manifest() -> Value {
        json!({"fassung":1,"kennung":"halt","frames":96000,"abtastrate":48000,
            "start":{"tick":960},"end":{"tick":4800},"pegelabgleich":{"verfahren":"rms-nur-absenken"},
            "huellkurve":"gross","a":{"pfad":"a.wav","dateiRevision":"ra","gainDb":-1.5,
                "roh":{"rmsDbfs":-12.0,"spitzeDbfs":-3.0,"einsatzFrame":0,"huellkurve":[1,2,3],"spektrum":{"bytes":[9,9]}},
                "abgeglichen":{"rmsDbfs":-13.5,"spitzeDbfs":-4.5,"huellkurve":[1,2,3]}},
            "b":{"pfad":"b.wav","dateiRevision":"rb","gainDb":0.0,
                "roh":{"rmsDbfs":-13.5,"spitzeDbfs":-5.0,"einsatzFrame":12},
                "abgeglichen":{"rmsDbfs":-13.5,"spitzeDbfs":-5.0}},
            "auftrag":{"a":{"projekt":"Referenz","revision":"r0","muster":"m","noten":["n1","n2"]},
                "b":{"projekt":"Set","revision":"r1","muster":"m","spuren":["s1"]}},"nutzerurteil":null})
    }
    fn start() -> Value {
        json!({"aktion":"reviewStarten","runde":"halt-1","frage":"Schwebt der lange Halt weniger, bleiben kurze Figuren erhalten?","umfang":"Nur Anschlagstärke der langen Leadnoten","kennung":"halt"})
    }
    /// Die Antworten der Engine auf einen Projektschreibweg: das Dokument, der Trockenlauf und
    /// die Schreibquittung — mit eindeutigen Pfadteilen, damit die Puppe nie raten muss.
    fn engine(motor: &Puppenmotor, p: &Value, vorab: Value) {
        motor.antwortet_vorrang("trocken=1", 200, &vorab.to_string());
        motor.antwortet_vorrang(
            "erwartet=",
            200,
            r#"{"revision":"r2","bearbeitung":"gemerkt","rueckgaengig":1,"editRevision":4}"#,
        );
        motor.antwortet_mit_revision("format=kanonisch", 200, &p.to_string(), "r1");
        motor.antwortet("/exporte/vorschau", 200, &manifest().to_string());
    }
    fn gemerkt() -> Value {
        json!({"trocken":true,"bearbeitung":"gemerkt","verloren":0,"marke":"Review"})
    }
    fn puts(motor: &Puppenmotor) -> Vec<(String, String)> {
        motor
            .rufe
            .lock()
            .unwrap()
            .iter()
            .filter(|(m, p, _)| m == "PUT" && !p.contains("trocken=1"))
            .map(|(_, p, b)| (p.clone(), b.clone()))
            .collect()
    }

    #[test]
    fn one_question_per_round_and_human_opinion_is_never_inferred() {
        let p = json!({"patterns":[{"notes":[{"id":"kurz"}]}],"extensions":{"fremd":42}});
        let (opened, id) = change_review(&p, &start(), Some(&manifest())).unwrap();
        assert_eq!(id, "halt-1");
        assert_eq!(opened["patterns"], p["patterns"]);
        assert_eq!(opened["extensions"]["fremd"], 42);
        assert!(change_review(&opened, &start(), Some(&manifest())).is_err());
        let (closed, _) = change_review(&opened,&json!({"aktion":"reviewAntwort","runde":"halt-1","antwort":"RMS im Halt 3 dB kleiner; Figuren bleiben identisch."}),None).unwrap();
        assert_eq!(
            closed["extensions"]["reviewRounds"][0]["status"],
            "beantwortet"
        );
        assert!(closed["extensions"]["reviewRounds"][0]["nutzerbewertung"].is_null());
        for answer in ["", " ", "    "] {
            assert!(
                change_review(
                    &opened,
                    &json!({"aktion":"reviewAntwort","runde":"halt-1","antwort":answer}),
                    None
                )
                .is_err()
            );
        }
        assert!(change_review(&p, &start(), Some(&json!({}))).is_err());
        let fremdurteil = json!({"aktion":"reviewAntwort","runde":"halt-1","antwort":"Messung",
            "nutzerbewertung":"Klingt super"});
        assert!(change_review(&opened, &fremdurteil, None).is_err());
    }

    /// Die Runde trägt die Referenz — Kennung, Bereich, Revisionen, Pegel, Einsatz —, keine
    /// Kurven, keine Spektren, keine Notenlisten; alte volle Kopien werden beim Schreiben klein.
    #[test]
    fn review_round_keeps_a_reference_and_slims_old_full_copies() {
        let p = json!({"patterns":[],"extensions":{"reviewRounds":[
            {"runde":"alt","status":"beantwortet","vorschau":manifest(),"nutzerbewertung":null}]}});
        let mut alt = p.clone();
        alt["extensions"]["reviewRounds"][0]["vorschau"]["kennung"] = json!("alt");
        let (opened, _) = change_review(&alt, &start(), Some(&manifest())).unwrap();
        let text = opened.to_string();
        assert!(
            !text.contains("huellkurve") && !text.contains("spektrum"),
            "{text}"
        );
        let neu = &opened["extensions"]["reviewRounds"][1]["vorschau"];
        assert_eq!(neu["referenz"], 1);
        assert_eq!(neu["kennung"], "halt");
        assert_eq!(neu["a"]["dateiRevision"], "ra");
        assert_eq!(neu["a"]["notenAnzahl"], 2);
        assert_eq!(neu["b"]["spurenAnzahl"], 1);
        assert_eq!(neu["b"]["einsatzFrame"], 12);
        assert_eq!(neu["a"]["rmsDbfs"], -13.5);
        assert_eq!(neu["start"]["tick"], 960);
        assert_eq!(
            opened["extensions"]["reviewRounds"][0]["vorschau"]["referenz"],
            1
        );
        // Idempotent: eine Referenz bleibt dieselbe.
        let mut runden = rounds(&opened).unwrap();
        let vorher = runden.clone();
        slim_rounds(&mut runden);
        assert_eq!(runden, vorher);
    }

    /// Grenze der Runden — Zahl und Bytes; der Fehler sagt, was zu tun ist.
    #[test]
    fn round_budget_counts_rounds_and_bytes() {
        let runde = |i: usize, text: &str| json!({"runde":format!("r{i}"),"status":"beantwortet","frage":text});
        let viele: Vec<Value> = (0..RUNDEN_MAX).map(|i| runde(i, "kurz")).collect();
        assert!(check_round_budget(&viele).is_ok());
        let mut zu_viele = viele.clone();
        zu_viele.push(runde(99, "kurz"));
        assert!(check_round_budget(&zu_viele).unwrap_err().contains("64"));
        // 60 Runden mit 2000 Zeichen zu je drei Bytes: unter der Zahl, über den Bytes.
        let lang = "€".repeat(2000);
        let schwer: Vec<Value> = (0..60).map(|i| runde(i, &lang)).collect();
        assert!(check_round_budget(&schwer).unwrap_err().contains("Bytes"));
    }

    #[test]
    fn review_writes_cas_session_after_dry_run_and_preserves_unrelated_notes() {
        let motor = Arc::new(Puppenmotor::default());
        let p = json!({"patterns":[{"notes":[{"id":"kurz"}]}],"extensions":{"fremd":42}});
        engine(&motor, &p, gemerkt());
        let service = dienst_mit(motor.clone(), alle_rechte());
        let mut args = start();
        args["projekt"] = json!("Set");
        args["erwartet"] = json!("alt");
        assert!(rufe(&service, "sequenzer_projekt", args.clone()).1);
        assert_eq!(motor.rufzahl("PUT"), 0);
        args["erwartet"] = json!("r1");
        let (v, e) = rufe(&service, "sequenzer_projekt", args);
        assert!(!e, "{v}");
        assert_eq!(v["bearbeitung"], "gemerkt");
        assert_eq!(v["rueckgaengigMoeglich"], true);
        assert_eq!(v["runde"]["runde"], "halt-1");
        assert!(
            v.get("runden").is_none(),
            "nicht alle Runden in den Agentenkontext"
        );
        let calls = motor.rufe.lock().unwrap();
        let trocken = calls
            .iter()
            .position(|(m, p, _)| m == "PUT" && p.contains("trocken=1"));
        let schreiben = calls
            .iter()
            .position(|(m, p, _)| m == "PUT" && p.contains("erwartet=r1"));
        assert!(
            trocken.unwrap() < schreiben.unwrap(),
            "erst fragen, dann schreiben"
        );
        let (_, path, body) = &calls[schreiben.unwrap()];
        assert!(path.contains("sitzung=4711"));
        let stored: Value = serde_json::from_str(body).unwrap();
        assert_eq!(stored["patterns"], p["patterns"]);
        assert_eq!(
            stored["extensions"]["reviewRounds"][0]["frage"],
            start()["frage"]
        );
    }

    /// Eine Runde, die Rückgängig-Schritte aller Sitzungen löschen würde, schreibt nichts —
    /// über ueberschreiben (projektDokumentSchreiben) geht sie, und die Antwort sagt es.
    #[test]
    fn review_that_would_erase_undo_needs_ueberschreiben() {
        let motor = Arc::new(Puppenmotor::default());
        let p = json!({"patterns":[],"extensions":{}});
        engine(
            &motor,
            &p,
            json!({"trocken":true,"bearbeitung":"unbekannt","verloren":3,
                "bearbeitungGrund":"extensions nicht ruecknehmbar"}),
        );
        let service = dienst_mit(motor.clone(), alle_rechte());
        let mut args = start();
        args["projekt"] = json!("Set");
        args["erwartet"] = json!("r1");
        let (v, e) = rufe(&service, "sequenzer_projekt", args.clone());
        assert!(e);
        assert_eq!(v["status"], "ueberschreiben_noetig");
        assert_eq!(v["vorab"]["verloren"], 3);
        assert!(puts(&motor).is_empty());
        let (v, e) = rufe(
            &service,
            "ueberschreiben",
            json!({"aktion":"projektDokumentSchreiben","auftrag":args}),
        );
        assert!(!e, "{v}");
        assert_eq!(v["erzwungen"], true);
        assert_eq!(puts(&motor).len(), 1);
    }

    #[test]
    fn preview_is_a_job_with_reference_result_and_read_right_does_not_create_files() {
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet("/exporte/vorschau", 200, &manifest().to_string());
        let service = dienst_mit(motor.clone(), crate::Rechte::vorgabe());
        assert!(
            rufe(
                &service,
                "sequenzer_projekt",
                json!({"aktion":"vorschau","vorschau":{"kennung":"halt"}})
            )
            .1
        );
        assert_eq!(motor.rufzahl("PUT"), 0);
        let (v, e) = rufe(
            &service,
            "sequenzer_projekt",
            json!({"aktion":"vorschauLesen","kennung":"halt"}),
        );
        assert!(!e, "{v}");
        assert_eq!(v["hoerabnahme"], false);
        assert_eq!(v["vorschau"]["referenz"], 1);
        assert!(!v.to_string().contains("huellkurve"));
        let service = dienst_mit(motor.clone(), alle_rechte());
        for kaputt in [json!({}), json!({"kennung":"../x"})] {
            assert!(
                rufe(
                    &service,
                    "sequenzer_projekt",
                    json!({"aktion":"vorschau","vorschau":kaputt})
                )
                .1
            );
        }
        let (v, e) = rufe(
            &service,
            "sequenzer_projekt",
            json!({"aktion":"vorschau","vorschau":{"kennung":"halt"},"projekt":"Set"}),
        );
        assert!(!e, "{v}");
        assert_eq!(v["art"], "vorschau");
        let job = warte_auf_job(&service, v["jobId"].as_str().unwrap());
        assert_eq!(job["status"], "fertig", "{job}");
        assert_eq!(job["ergebnis"]["vorschau"]["kennung"], "halt");
        assert_eq!(job["ergebnisstufen"]["gespeichert"], true);
        assert_eq!(job["ergebnisstufen"]["verifiziert"], true);
        assert!(
            job["ergebnis"]["ansicht"]
                .as_str()
                .unwrap()
                .contains("projekt=Set")
        );
        let calls = motor.rufe.lock().unwrap();
        let put = calls.iter().find(|(m, _, _)| m == "PUT").unwrap();
        assert!(put.1.starts_with(VORSCHAU), "{}", put.1);
        assert!(
            put.1.contains("analyse_schluessel="),
            "Besitzschein: {}",
            put.1
        );
    }

    /// job_abbrechen erreicht die Engine (Besitzschein), und der Job bleibt abgebrochen.
    #[test]
    fn preview_job_cancel_reaches_the_engine() {
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet("/exporte/vorschau", 409, "Analyseauftrag wurde abgebrochen");
        let service = dienst_mit(motor.clone(), alle_rechte());
        let (v, e) = rufe(
            &service,
            "sequenzer_projekt",
            json!({"aktion":"vorschau","vorschau":{"kennung":"halt"}}),
        );
        assert!(!e, "{v}");
        let id = v["jobId"].as_str().unwrap().to_string();
        let (a, _) = rufe(&service, "job_abbrechen", json!({"jobId":id}));
        let job = warte_auf_job(&service, &id);
        assert!(
            ["abgebrochen", "gescheitert"].contains(&job["status"].as_str().unwrap()),
            "{a} {job}"
        );
        // Der Faden beendet den Schein, nachdem die Arbeit endet; der Abbruch kann ihm zuvorkommen.
        let beendet = || {
            motor
                .rufe
                .lock()
                .unwrap()
                .iter()
                .any(|(m, p, _)| m == "POST" && p.starts_with("/analyse-auftrag-beenden"))
        };
        for _ in 0..500 {
            if beendet() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        assert!(beendet(), "der Schein wird am Ende beendet");
    }

    fn warte_auf_job(service: &Dienst, id: &str) -> Value {
        for _ in 0..500 {
            let (job, _) = rufe(service, "job_status", json!({"jobId":id}));
            if job["status"] != "laeuft" {
                return job;
            }
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        panic!("Job {id} endet nicht");
    }

    #[test]
    fn complete_document_import_is_new_only_and_export_is_never_truncated() {
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet_vorrang(
            "trocken=1",
            200,
            r#"{"trocken":true,"bearbeitung":"unbekannt","verloren":0}"#,
        );
        motor.antwortet_mit_revision(
            "format=kanonisch",
            200,
            "{\"patterns\":[],\"revision\":\"r2\"}",
            "r2",
        );
        let service = dienst_mit(motor.clone(), alle_rechte());
        let (v, e) = rufe(
            &service,
            "sequenzer_projekt",
            json!({"aktion":"dokumentLesen","projekt":"Set"}),
        );
        assert!(!e, "{v}");
        assert_eq!(v["vollstaendig"], true);
        assert_eq!(v["zeichen"], v["dokument"].to_string().chars().count());
        let raw = service.tools_call(&json!({"name":"sequenzer_projekt","arguments":{"aktion":"dokumentLesen","projekt":"Set"}})).unwrap();
        let text: Value =
            serde_json::from_str(raw["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(text["gekuerzt"], true);
        assert_eq!(text["vollstaendig"], false);
        assert!(text.get("dokument").is_none());
        assert_eq!(raw["structuredContent"]["dokument"]["revision"], "r2");
        for args in [
            json!({"erwartet":"r1","dokument":{}}),
            json!({"erwartet":"neu","dokument":{"gekuerzt":true}}),
        ] {
            let mut args = args;
            args["aktion"] = json!("dokumentAnlegen");
            args["projekt"] = json!("Kopie");
            assert!(rufe(&service, "sequenzer_projekt", args).1);
        }
        assert_eq!(puts(&motor).len(), 0);
        let (v, e) = rufe(
            &service,
            "sequenzer_projekt",
            json!({"aktion":"dokumentAnlegen","projekt":"Kopie","erwartet":"neu","dokument":{"patterns":[]}}),
        );
        assert!(!e, "{v}");
        assert_eq!(puts(&motor).len(), 1);
    }

    #[test]
    fn complete_document_write_has_cas_identity_and_session_instead_of_copied_access_values() {
        let motor = Arc::new(Puppenmotor::default());
        let p = json!({"id":"projekt-1","patterns":[],"extensions":{"fremd":{"erhalten":true}}});
        engine(&motor, &p, gemerkt());
        let service = dienst_mit(motor.clone(), alle_rechte());
        let mut args =
            json!({"aktion":"dokumentSchreiben","projekt":"Set","erwartet":"alt","dokument":p});
        assert!(rufe(&service, "sequenzer_projekt", args.clone()).1);
        args["erwartet"] = json!("r1");
        args["dokument"]["id"] = json!("fremd");
        assert!(rufe(&service, "sequenzer_projekt", args.clone()).1);
        assert_eq!(motor.rufzahl("PUT"), 0);
        args["dokument"]["id"] = json!("projekt-1");
        let (v, e) = rufe(&service, "sequenzer_projekt", args);
        assert!(!e, "{v}");
        let geschrieben = puts(&motor);
        assert_eq!(geschrieben.len(), 1);
        assert!(
            geschrieben[0].0.contains("erwartet=r1") && geschrieben[0].0.contains("sitzung=4711")
        );
        assert_eq!(
            serde_json::from_str::<Value>(&geschrieben[0].1).unwrap()["extensions"],
            p["extensions"]
        );
    }

    /// Ein Vollersatz, den der Bearbeitungsdienst nicht als Schritt kennt, geht nur über
    /// ueberschreiben — auch ohne Verlust, denn danach gibt es keinen Rückweg.
    #[test]
    fn full_replacement_without_undo_step_needs_ueberschreiben() {
        for vorab in [
            json!({"trocken":true,"bearbeitung":"unbekannt","verloren":0}),
            json!({"trocken":true,"bearbeitung":"gemerkt","verloren":2}),
            json!({"trocken":true,"bearbeitung":"zuGross","verloren":0}),
            json!({"trocken":true,"bearbeitung":"gemerkt"}),
        ] {
            let motor = Arc::new(Puppenmotor::default());
            let p = json!({"id":"p","patterns":[]});
            engine(&motor, &p, vorab.clone());
            let service = dienst_mit(motor.clone(), alle_rechte());
            let args =
                json!({"aktion":"dokumentSchreiben","projekt":"Set","erwartet":"r1","dokument":p});
            let (v, e) = rufe(&service, "sequenzer_projekt", args.clone());
            assert!(e, "{vorab}: {v}");
            assert_eq!(v["status"], "ueberschreiben_noetig", "{vorab}");
            assert!(puts(&motor).is_empty(), "{vorab}");
            let (v, e) = rufe(
                &service,
                "ueberschreiben",
                json!({"aktion":"projektDokumentSchreiben","auftrag":args}),
            );
            assert!(!e, "{vorab}: {v}");
            assert_eq!(puts(&motor).len(), 1, "{vorab}");
        }
    }

    /// Geänderte Effekte und Kanalwerte halten die Grenzen. Über ueberschreiben geht es und die
    /// Antwort nennt, was überschritten ist.
    #[test]
    fn document_limits_apply_to_changed_channels_and_effects_only() {
        let kanal = |mix: f64, gain: f64| {
            json!({"gainDb":gain,"trimDb":0.0,"eq":[0.5,0.5,0.5],
                "effects":[{"id":"e1","kind":"hall","mix":mix,"length":0.4,"parameters":{}}]})
        };
        let gelesen = json!({"id":"p","tracks":[{"id":"t1","channel":kanal(0.8, 0.0)}],
            "master":{"channel":kanal(0.2, 0.0)}});
        assert!(
            limit_violations(Some(&gelesen), &gelesen).is_empty(),
            "Stand des Menschen"
        );
        let mut lauter = gelesen.clone();
        lauter["tracks"][0]["channel"]["effects"][0]["mix"] = json!(0.9);
        lauter["master"]["channel"]["gainDb"] = json!(3.0);
        lauter["tracks"][0]["channel"]["eq"][2] = json!(0.8);
        lauter["tracks"][0]["channel"]["trimDb"] = json!(7.0);
        let v = limit_violations(Some(&gelesen), &lauter);
        assert_eq!(v.len(), 4, "{v:?}");
        assert!(v.iter().any(|s| s.starts_with("master")));
        let mut leiser = gelesen.clone();
        leiser["tracks"][0]["channel"]["effects"][0]["mix"] = json!(0.3);
        leiser["tracks"][0]["channel"]["eq"][0] = json!(0.2);
        assert!(limit_violations(Some(&gelesen), &leiser).is_empty());
        // Ohne gelesenen Stand (neues Projekt) zählt jeder Wert.
        assert_eq!(limit_violations(None, &gelesen).len(), 1);

        let motor = Arc::new(Puppenmotor::default());
        engine(&motor, &gelesen, gemerkt());
        let service = dienst_mit(motor.clone(), alle_rechte());
        let args =
            json!({"aktion":"dokumentSchreiben","projekt":"Set","erwartet":"r1","dokument":lauter});
        let (v, e) = rufe(&service, "sequenzer_projekt", args.clone());
        assert!(e);
        assert_eq!(v["status"], "agent_grenze");
        assert!(puts(&motor).is_empty());
        let (v, e) = rufe(
            &service,
            "ueberschreiben",
            json!({"aktion":"projektDokumentSchreiben","auftrag":args}),
        );
        assert!(!e, "{v}");
        assert_eq!(v["grenzenUeberschritten"].as_array().unwrap().len(), 4);
    }

    #[test]
    fn full_replacement_keeps_the_human_verdict_as_read() {
        let motor = Arc::new(Puppenmotor::default());
        let gelesen = json!({"id":"p","patterns":[],"extensions":{"reviewRounds":[
            {"runde":"r1","status":"beantwortet","nutzerbewertung":{"wortlaut":"B ist ruhiger","quelle":"direkteNutzereingabe"}},
            {"runde":"r2","status":"offen","nutzerbewertung":null}]}});
        engine(&motor, &gelesen, gemerkt());
        let service = dienst_mit(motor.clone(), alle_rechte());
        let mut gefaelscht = gelesen.clone();
        gefaelscht["extensions"]["reviewRounds"][0]["nutzerbewertung"] =
            json!({"wortlaut":"A ist besser","quelle":"direkteNutzereingabe"});
        gefaelscht["extensions"]["reviewRounds"][0]["frage"] = json!("Anderer Vergleich?");
        gefaelscht["extensions"]["reviewRounds"][0]["vorschau"] =
            json!({"kennung":"anderer-vergleich"});
        gefaelscht["extensions"]["reviewRounds"][1]["nutzerbewertung"] =
            json!({"wortlaut":"perfekt","quelle":"direkteNutzereingabe"});
        let (v, e) = rufe(
            &service,
            "sequenzer_projekt",
            json!({"aktion":"dokumentSchreiben","projekt":"Set","erwartet":"r1","dokument":gefaelscht}),
        );
        assert!(!e, "{v}");
        assert_eq!(v["hoerurteileBewahrt"], 2);
        let geschrieben: Value = serde_json::from_str(&puts(&motor)[0].1).unwrap();
        assert_eq!(
            geschrieben["extensions"]["reviewRounds"][0]["nutzerbewertung"],
            gelesen["extensions"]["reviewRounds"][0]["nutzerbewertung"]
        );
        assert!(geschrieben["extensions"]["reviewRounds"][1]["nutzerbewertung"].is_null());
        assert!(
            geschrieben["extensions"]["reviewRounds"][0]
                .get("frage")
                .is_none()
        );
        assert!(
            geschrieben["extensions"]["reviewRounds"][0]
                .get("vorschau")
                .is_none()
        );
        let (v, error) = rufe(
            &service,
            "sequenzer_projekt",
            json!({"aktion":"dokumentSchreiben","projekt":"Set","erwartet":"r1","dokument":{"id":"p","patterns":[]}}),
        );
        assert!(!error, "{v}");
        let stored: Value = serde_json::from_str(&puts(&motor).last().unwrap().1).unwrap();
        assert_eq!(
            stored["extensions"]["reviewRounds"],
            json!([gelesen["extensions"]["reviewRounds"][0]])
        );
    }

    #[test]
    fn reviews_read_shows_the_latest_rounds_or_exactly_one() {
        let motor = Arc::new(Puppenmotor::default());
        let runden: Vec<Value> = (0..12)
            .map(|i| json!({"runde":format!("r{i}"),"status":"beantwortet"}))
            .collect();
        let p = json!({"patterns":[],"extensions":{"reviewRounds":runden}});
        motor.antwortet_mit_revision("format=kanonisch", 200, &p.to_string(), "r1");
        let service = dienst_mit(motor.clone(), crate::Rechte::vorgabe());
        let (v, e) = rufe(
            &service,
            "sequenzer_projekt",
            json!({"aktion":"reviewsLesen","projekt":"Set"}),
        );
        assert!(!e, "{v}");
        assert_eq!(v["gesamt"], 12);
        assert_eq!(v["runden"].as_array().unwrap().len(), RUNDEN_ZEIGEN);
        assert_eq!(v["runden"][0]["runde"], "r4");
        assert_eq!(v["ausgelassen"], 4);
        let (v, _) = rufe(
            &service,
            "sequenzer_projekt",
            json!({"aktion":"reviewsLesen","projekt":"Set","runde":"r2"}),
        );
        assert_eq!(v["runden"].as_array().unwrap().len(), 1);
    }
}
