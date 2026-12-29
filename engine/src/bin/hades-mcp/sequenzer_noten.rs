//! Freie Sequenzernoten auf derselben Musterquelle wie die Piano-Roll.
//!
//! Der Adapter bereitet eine atomare Notenliste vor. Der vorhandene
//! HTTP-Bearbeitungsdienst prüft Revision, Dokument und Sitzung, schreibt
//! die Quelle und merkt genau einen Undo-Schritt. Kein eigener Projektstand.

use std::collections::HashSet;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::{Dienst, text_von, url_kodieren, werkzeug_fehler};

const AENDERUNGEN_MAX: usize = 200;
// MusicalTime::valid in projekt/zeit.rs; nur Vorprüfung des Adapters.
const TICK_MAX: i64 = 9_007_199_254_740_991;

pub fn schema_noten() -> Value {
    json!({
        "type": "object",
        "properties": {
            "projekt": { "type": "string" },
            "muster": { "type": "string", "description": "Musterkennung aus projekt_uebersicht oder noten_lesen" },
            "erwartet": { "type": "string", "description": "Dateirevision aus noten_lesen" },
            "geltung": { "type": "string", "enum": ["quelle"], "description": "Bearbeitet die gemeinsame Musterquelle mit allen ihren Verwendungen" },
            "titel": { "type": "string", "maxLength": 60, "description": "Was du tust, in zwei bis vier Wörtern (Fläche tiefer): So heißt der Schritt neben Strg + Z" },
            "aenderungen": {
                "type": "array", "minItems": 1, "maxItems": AENDERUNGEN_MAX,
                "items": {
                    "type": "object", "additionalProperties": false,
                    "properties": {
                        "aktion": { "type": "string", "enum": ["hinzufuegen", "aendern", "loeschen"] },
                        "note": { "type": "string", "description": "Vorhandene Note bei aendern/loeschen; bei hinzufuegen optional eigene freie Kennung" },
                        "spur": { "type": "string", "description": "Instrumentenspurkennung aus noten_lesen; hinzufuegen braucht sie" },
                        "startTicks": { "type": "integer", "minimum": 0, "maximum": TICK_MAX, "description": "960 Ticks je Viertel; Tick 0 ist der Musteranfang" },
                        "startSubTicks": { "type": "integer", "minimum": 0, "maximum": u32::MAX, "description": "Bruchteil eines Ticks in 1/4294967296; Vorgabe 0 bei neuem startTicks" },
                        "dauerTicks": { "type": "integer", "minimum": 0, "maximum": TICK_MAX },
                        "dauerSubTicks": { "type": "integer", "minimum": 0, "maximum": u32::MAX },
                        "tonhoehe": { "type": "integer", "minimum": 0, "maximum": 127 },
                        "anschlag": { "type": "integer", "minimum": 1, "maximum": 127 },
                        "releaseVelocity": { "type": "integer", "minimum": 0, "maximum": 127 },
                        "modus": { "type": "string", "enum": ["gate", "oneShot"] },
                        "ratchet": { "type": "integer", "minimum": 1, "maximum": 4 },
                        "chance": { "type": "integer", "minimum": 1, "maximum": 100, "description": "Wie wahrscheinlich die Note in einer Runde klingt, in Prozent; 100 klingt immer" },
                        "runde": { "type": "string", "pattern": "^(immer|[1-8]:[2-8])$", "description": "a:b klingt in Runde a von je b (2:4 in der 2., 6., 10.), immer in jeder" },
                        "silbe": { "type": "integer", "minimum": 0, "maximum": 64, "description": "Kokytos: welche Silbe der Aufnahme die Note auf ihrer Tonhöhe singt, ab 1. 0 nimmt sie weg: Dann singt die Note die Silbe ihrer Nachbarin, sonst die letzte davor" }
                    },
                    "required": ["aktion"]
                }
            }
        },
        "required": ["projekt", "muster", "erwartet", "geltung", "aenderungen"]
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Aenderung {
    aktion: String,
    note: Option<String>,
    spur: Option<String>,
    start_ticks: Option<i64>,
    start_sub_ticks: Option<u32>,
    dauer_ticks: Option<i64>,
    dauer_sub_ticks: Option<u32>,
    tonhoehe: Option<u8>,
    anschlag: Option<u8>,
    release_velocity: Option<u8>,
    modus: Option<String>,
    ratchet: Option<u8>,
    chance: Option<u8>,
    runde: Option<String>,
    silbe: Option<u8>,
}

/// Spuren der adressierten Sequenzerquelle; die Reihenfolge bleibt die
/// gespeicherte Stimmenreihenfolge, nicht die zufällige Reihenfolge der Noten.
fn spur_ids<'a>(dokument: &'a Value, muster: &Value) -> Option<&'a [Value]> {
    let owner = muster.get("ownerId")?.as_str()?;
    let global = dokument.get("globalSequencer");
    if let Some(global) = global.filter(|g| g["id"].as_str() == Some(owner)) {
        return global.get("trackIds")?.as_array().map(Vec::as_slice);
    }
    dokument
        .get("decks")?
        .as_array()?
        .iter()
        .find(|deck| deck["id"].as_str() == Some(owner))?
        .get("trackIds")?
        .as_array()
        .map(Vec::as_slice)
}

pub(crate) fn instrumente(dokument: &Value, muster: &Value) -> Vec<Value> {
    let Some(ids) = spur_ids(dokument, muster) else {
        return Vec::new();
    };
    let Some(spuren) = dokument.get("tracks").and_then(Value::as_array) else {
        return Vec::new();
    };
    ids.iter()
        .filter_map(|id| {
            spuren.iter().find(|s| {
                s.get("id") == Some(id)
                    && s.pointer("/content/kind").and_then(Value::as_str) == Some("instrument")
            })
        })
        .enumerate()
        .map(|(index, spur)| {
            json!({
                "spur": spur.get("id"), "stimme": index + 1, "name": spur.get("name"),
                "klang": spur.pointer("/content/instrument/name"),
                "modus": spur.pointer("/content/instrument/noteMode"),
                "parameter": spur.pointer("/content/instrument/parameters")
            })
        })
        .collect()
}

fn kennungen(wert: &Value, ids: &mut HashSet<String>) {
    match wert {
        Value::Object(objekt) => {
            if let Some(id) = objekt.get("id").and_then(Value::as_str) {
                ids.insert(id.to_string());
            }
            for v in objekt.values() {
                kennungen(v, ids);
            }
        }
        Value::Array(liste) => {
            for v in liste {
                kennungen(v, ids);
            }
        }
        _ => {}
    }
}

fn zeit_setzen(
    note: &mut Value,
    feld: &str,
    tick: Option<i64>,
    sub: Option<u32>,
) -> Result<(), String> {
    if tick.is_none() && sub.is_none() {
        return Ok(());
    }
    let tick = tick
        .or_else(|| {
            note.pointer(&format!("/{feld}/tick"))
                .and_then(Value::as_i64)
        })
        .ok_or_else(|| format!("{feld} braucht Ticks"))?;
    if !(0..=TICK_MAX).contains(&tick) {
        return Err(format!("{feld} liegt außerhalb des Tickbereichs"));
    }
    // Ein ausdrücklich gesetzter Tick benennt eine neue ganze Position;
    // ohne Tick bleibt der Bruchteil unabhängig bearbeitbar.
    let sub = sub.unwrap_or(0);
    if feld == "duration" && tick == 0 && sub == 0 {
        return Err("Eine Note braucht eine positive Dauer".into());
    }
    note[feld] = json!({"tick":tick, "subTick":sub});
    Ok(())
}

fn aendere_note(note: &mut Value, tat: &Aenderung, spuren: &[Value]) -> Result<(), String> {
    if let Some(spur) = &tat.spur {
        if !spuren
            .iter()
            .any(|s| s["spur"].as_str() == Some(spur.as_str()))
        {
            return Err(format!(
                "Instrumentenspur {spur:?} gehört nicht zu diesem Sequenzer"
            ));
        }
        note["trackId"] = json!(spur);
    }
    zeit_setzen(note, "start", tat.start_ticks, tat.start_sub_ticks)?;
    zeit_setzen(note, "duration", tat.dauer_ticks, tat.dauer_sub_ticks)?;
    for (feld, wert, min, max) in [
        ("pitch", tat.tonhoehe, 0, 127),
        ("velocity", tat.anschlag, 1, 127),
        ("releaseVelocity", tat.release_velocity, 0, 127),
        ("ratchet", tat.ratchet, 1, 4),
    ] {
        if let Some(wert) = wert {
            if !(min..=max).contains(&wert) {
                return Err(format!("{feld} braucht {min} bis {max}"));
            }
            note[feld] = json!(wert);
        }
    }
    if let Some(mode) = &tat.modus {
        if !["gate", "oneShot"].contains(&mode.as_str()) {
            return Err("modus ist gate oder oneShot".into());
        }
        note["mode"] = json!(mode);
    }
    // Beide Felder stehen nur da, wenn sie etwas ändern: Ohne sie bleibt die Datei für ältere Pakete lesbar.
    if let Some(chance) = tat.chance {
        if !(1..=100).contains(&chance) {
            return Err("chance braucht 1 bis 100".into());
        }
        wahlfeld(note, "chance", (chance < 100).then(|| json!(chance)));
    }
    if let Some(runde) = &tat.runde {
        wahlfeld(note, "runde", rundenwahl(runde)?);
    }
    if let Some(silbe) = tat.silbe {
        if silbe > 64 {
            return Err("silbe braucht 0 bis 64".into());
        }
        wahlfeld(note, "silbe", (silbe > 0).then(|| json!(silbe)));
    }
    Ok(())
}

fn wahlfeld(note: &mut Value, name: &str, wert: Option<Value>) {
    if let Some(felder) = note.as_object_mut() {
        match wert {
            Some(wert) => felder.insert(name.into(), wert),
            None => felder.remove(name),
        };
    }
}

/// „2:4“ als Feld des Projekts; „immer“ ist kein Feld.
fn rundenwahl(text: &str) -> Result<Option<Value>, String> {
    if text == "immer" {
        return Ok(None);
    }
    text.split_once(':')
        .and_then(|(a, b)| Some((a.parse::<u8>().ok()?, b.parse::<u8>().ok()?)))
        .filter(|(a, b)| (2..=8).contains(b) && (1..=*b).contains(a))
        .map(|(a, b)| Some(json!({"a":a, "b":b})))
        .ok_or_else(|| "runde ist immer oder a:b wie 2:4, b von 2 bis 8 und a von 1 bis b".into())
}

fn noten_bearbeiten(
    dokument: &Value,
    muster: &Value,
    aenderungen: &[Aenderung],
    mut neue_id: impl FnMut() -> String,
) -> Result<(Vec<Value>, Vec<Value>), String> {
    let spuren = instrumente(dokument, muster);
    if spuren.is_empty() {
        return Err("Das Muster hat keine adressierbaren Sequenzer-Instrumentenspuren".into());
    }
    let mut noten = muster
        .get("notes")
        .and_then(Value::as_array)
        .cloned()
        .ok_or("Die Notenliste des Musters fehlt")?;
    let mut ids = HashSet::new();
    kennungen(dokument, &mut ids);
    let mut ergebnis = Vec::new();
    for (index, tat) in aenderungen.iter().enumerate() {
        match tat.aktion.as_str() {
            "hinzufuegen" => {
                if tat.spur.is_none()
                    || tat.start_ticks.is_none()
                    || tat.dauer_ticks.is_none()
                    || tat.tonhoehe.is_none()
                {
                    return Err(
                        "hinzufuegen braucht spur, startTicks, dauerTicks und tonhoehe".into(),
                    );
                }
                let id = if let Some(id) = &tat.note {
                    if id.trim().is_empty() || ids.contains(id) {
                        return Err(format!("Notenkennung {id:?} ist leer oder schon belegt"));
                    }
                    id.clone()
                } else {
                    let mut id = neue_id();
                    while ids.contains(&id) {
                        id = neue_id();
                    }
                    id
                };
                ids.insert(id.clone());
                let mode = spuren
                    .iter()
                    .find(|s| s["spur"].as_str() == tat.spur.as_deref())
                    .and_then(|s| s["modus"].as_str())
                    .unwrap_or("gate");
                let mut note = json!({"id":id, "trackId":tat.spur, "start":{"tick":0},
                    "duration":{"tick":240}, "pitch":36, "velocity":100,
                    "releaseVelocity":64, "mode":mode, "ratchet":1, "originalStart":null});
                aendere_note(&mut note, tat, &spuren)?;
                noten.push(note);
                ergebnis.push(json!({"aenderung":index + 1, "aktion":tat.aktion, "note":id}));
            }
            "aendern" | "loeschen" => {
                let id = tat
                    .note
                    .as_deref()
                    .ok_or("aendern/loeschen braucht die Notenkennung")?;
                let position = noten
                    .iter()
                    .position(|n| n["id"].as_str() == Some(id))
                    .ok_or_else(|| format!("Note {id:?} fehlt im gewählten Muster"))?;
                if tat.aktion == "loeschen" {
                    if tat.spur.is_some()
                        || tat.start_ticks.is_some()
                        || tat.start_sub_ticks.is_some()
                        || tat.dauer_ticks.is_some()
                        || tat.dauer_sub_ticks.is_some()
                        || tat.tonhoehe.is_some()
                        || tat.anschlag.is_some()
                        || tat.release_velocity.is_some()
                        || tat.modus.is_some()
                        || tat.ratchet.is_some()
                        || tat.chance.is_some()
                        || tat.runde.is_some()
                        || tat.silbe.is_some()
                    {
                        return Err("loeschen nennt ausschließlich aktion und note".into());
                    }
                    noten.remove(position);
                } else {
                    aendere_note(&mut noten[position], tat, &spuren)?;
                }
                ergebnis.push(json!({"aenderung":index + 1, "aktion":tat.aktion, "note":id}));
            }
            _ => return Err(format!("Unbekannte Notenaktion {:?}", tat.aktion)),
        }
    }
    Ok((noten, ergebnis))
}

impl Dienst {
    pub(crate) fn sequenzer_noten(&self, args: &Value) -> Value {
        let (Some(projekt), Some(muster), Some(erwartet)) = (
            text_von(args, "projekt"),
            text_von(args, "muster"),
            text_von(args, "erwartet"),
        ) else {
            return werkzeug_fehler(
                "sequenzer_noten braucht projekt, muster und erwartet aus noten_lesen",
                self.kopf("", None, "unvollstaendig"),
            );
        };
        let absage = |text: &str, rev: Option<&str>, status: &str| {
            werkzeug_fehler(
                text,
                self.mit_kopf(&projekt, rev, status, json!({"muster":muster})),
            )
        };
        if args["geltung"].as_str() != Some("quelle") {
            return absage(
                "geltung: quelle benennt ausdrücklich die gemeinsam verwendete Musterquelle",
                None,
                "unvollstaendig",
            );
        }
        let taten: Vec<Aenderung> = match args
            .get("aenderungen")
            .cloned()
            .and_then(|v| serde_json::from_value::<Vec<Aenderung>>(v).ok())
        {
            Some(taten) if !taten.is_empty() && taten.len() <= AENDERUNGEN_MAX => taten,
            _ => {
                return absage(
                    "aenderungen braucht 1 bis 200 gültige Notenaktionen; unbekannte Felder sind nicht erlaubt",
                    None,
                    "ungueltig",
                );
            }
        };
        let (dokument, revision) = match self.kanonisch(&projekt) {
            Ok(p) => p,
            Err(e) => return e,
        };
        if revision != erwartet {
            return absage(
                "Der Projektstand hat sich geändert. Lies noten_lesen neu; geschrieben wurde nichts",
                Some(&revision),
                "konflikt",
            );
        }
        let Some(pattern) = dokument
            .get("patterns")
            .and_then(Value::as_array)
            .and_then(|p| p.iter().find(|p| p["id"].as_str() == Some(muster.as_str())))
        else {
            return absage(
                "Die Musterkennung fehlt im Projekt",
                Some(&revision),
                "nicht_gefunden",
            );
        };
        let (noten, aenderungen) = match noten_bearbeiten(&dokument, pattern, &taten, || {
            format!("note:{}-{}", self.sitzungs_id, self.naechste_nummer())
        }) {
            Ok(noten) => noten,
            Err(e) => return absage(&e, Some(&revision), "ungueltig"),
        };
        if pattern.get("notes").and_then(Value::as_array) == Some(&noten) {
            return self.werkzeug_ok(
                &projekt,
                Some(&revision),
                "unveraendert",
                json!({"muster":muster,"aenderungen":aenderungen,"notenGesamt":noten.len()}),
            );
        }
        let pfad = format!(
            "/projekt?name={}&format=bearbeitung&erwartet={}&sitzung={}",
            url_kodieren(&projekt),
            url_kodieren(&erwartet),
            self.sitzung
        );
        let mut rumpf =
            json!({"tat":"notenSetzen","ziel":{"muster":muster},"geltung":"quelle","noten":noten});
        if let Some(titel) = text_von(args, "titel") {
            rumpf["titel"] = json!(crate::zustand::bereinige(&titel, 60));
        }
        let antwort = match self.motor.setze(&pfad, &rumpf.to_string()) {
            Ok(a) => a,
            Err(e) => return self.motor_fehler(&projekt, &e),
        };
        let inhalt = antwort.wert();
        match antwort.status {
            200 => self.werkzeug_ok(inhalt["projekt"].as_str().unwrap_or(&projekt),inhalt["revision"].as_str(),"geschrieben",json!({
                "muster":muster,"geltung":"quelle","aenderungen":aenderungen,"notenGesamt":noten.len(),
                "varianteVon":inhalt.get("varianteVon"),"hinweis":inhalt.get("hinweis"),
                "bearbeitung":inhalt.get("bearbeitung"),"rueckgaengig":inhalt.get("rueckgaengig"),"schritt":inhalt.get("schritt")
            })),
            409 => absage("Am Projekt wurde während der Bearbeitung gearbeitet; geschrieben wurde nichts",inhalt["revision"].as_str(),"konflikt"),
            _ => absage(&format!("Die Engine lehnt die Notenbearbeitung ab (Status {}): {}",antwort.status,antwort.rumpf.trim()),Some(&revision),"abgelehnt"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Rechte;
    use crate::testhilfe::{Puppenmotor, alle_rechte, dienst_mit, rufe};
    use std::sync::Arc;

    fn projekt() -> Value {
        json!({"globalSequencer":{"id":"seq","trackIds":["bass","hat"]},
        "tracks":[{"id":"bass","name":"Bass","content":{"kind":"instrument","instrument":{"name":"sub","noteMode":"gate"}}},
            {"id":"hat","name":"Hat","content":{"kind":"instrument","instrument":{"name":"hihat","noteMode":"oneShot"}}}],
        "patterns":[{"id":"p1","ownerId":"seq","length":{"tick":7680},"notes":[
            {"id":"n1","trackId":"bass","start":{"tick":7,"subTick":31},"duration":{"tick":400,"subTick":19},"pitch":27,"velocity":90,"releaseVelocity":22,"mode":"gate","ratchet":2,"originalStart":{"tick":8,"subTick":44}},
            {"id":"n2","trackId":"hat","start":{"tick":240},"duration":{"tick":100},"pitch":64,"velocity":77,"mode":"oneShot"}
        ]}]})
    }
    fn motor() -> Arc<Puppenmotor> {
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet_mit_revision("format=kanonisch", 200, &projekt().to_string(), "r1");
        motor.antwortet(
            "format=bearbeitung",
            200,
            r#"{"revision":"r2","bearbeitung":"gemerkt","rueckgaengig":1}"#,
        );
        motor
    }
    fn args(taten: Value) -> Value {
        json!({"projekt":"Set","muster":"p1","erwartet":"r1","geltung":"quelle","aenderungen":taten})
    }
    #[test]
    fn freie_noten_quittieren_die_favoritenvariante_statt_des_originals() {
        let motor = motor();
        motor.antwortet("format=bearbeitung", 200,
            r#"{"revision":"r2","projekt":"Set Variante abc","varianteVon":"Set","bearbeitung":"gemerkt"}"#);
        let d = dienst_mit(motor, alle_rechte());
        let (r, e) = rufe(
            &d,
            "sequenzer_noten",
            args(json!([{"aktion":"aendern","note":"n1","anschlag":101}])),
        );
        assert!(!e, "{r}");
        assert_eq!(r["projektname"], "Set Variante abc");
        assert_eq!(r["varianteVon"], "Set");
    }
    #[test]
    fn freie_noten_instrumentreihenfolge_ignoriert_audio_und_automation_des_decks() {
        let mut p = projekt();
        p["decks"] =
            json!([{"id":"seq","address":1,"trackIds":["audio","bass","automation","hat"]}]);
        p["globalSequencer"] = Value::Null;
        p["tracks"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"audio","content":{"kind":"audio"}}));
        p["tracks"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"automation","content":{"kind":"automation"}}));
        let stimmen = instrumente(&p, &p["patterns"][0]);
        assert_eq!(
            stimmen
                .iter()
                .map(|s| s["spur"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["bass", "hat"]
        );
        assert_eq!(
            stimmen
                .iter()
                .map(|s| s["stimme"].as_u64().unwrap())
                .collect::<Vec<_>>(),
            [1, 2]
        );
    }
    #[test]
    fn freie_noten_add_move_resize_velocity_delete_gehen_in_einem_undo_schritt() {
        let motor = motor();
        let dienst = dienst_mit(Arc::clone(&motor), alle_rechte());
        let (r, e) = rufe(
            &dienst,
            "sequenzer_noten",
            args(json!([
                {"aktion":"aendern","note":"n1","startTicks":960,"startSubTicks":14,"dauerTicks":800,"tonhoehe":72,"anschlag":123},
                {"aktion":"loeschen","note":"n2"},
                {"aktion":"hinzufuegen","spur":"hat","startTicks":240,"dauerTicks":0,"dauerSubTicks":5,"tonhoehe":127}
            ])),
        );
        assert!(!e, "{r}");
        assert_eq!(r["revision"], "r2");
        assert_eq!(r["notenGesamt"], 2);
        assert_eq!(motor.rufzahl("PUT"), 1);
        let rufe = motor.rufe.lock().unwrap();
        let (_, pfad, body) = rufe.iter().find(|(m, _, _)| m == "PUT").unwrap();
        assert!(pfad.contains("erwartet=r1") && pfad.contains("sitzung=4711"));
        let body: Value = serde_json::from_str(body).unwrap();
        assert_eq!(body["tat"], "notenSetzen");
        assert!(body.get("titel").is_none(), "ohne Namen zählt die Engine");
        assert_eq!(body["geltung"], "quelle");
        assert_eq!(body["ziel"], json!({"muster":"p1"}));
        let n = &body["noten"][0];
        assert_eq!(n["start"], json!({"tick":960,"subTick":14}));
        assert_eq!(n["duration"], json!({"tick":800,"subTick":0}));
        assert_eq!(n["pitch"], 72);
        assert_eq!(n["velocity"], 123);
        assert_eq!(n["releaseVelocity"], 22);
        assert_eq!(n["ratchet"], 2);
        assert_eq!(
            n["originalStart"],
            projekt()["patterns"][0]["notes"][0]["originalStart"]
        );
        assert_eq!(body["noten"][1]["id"], r["aenderungen"][2]["note"]);
        assert_eq!(body["noten"][1]["mode"], "oneShot");
    }
    /// Chance und Runde und die Silbe: gesetzt als Felder des Projekts, mit 100, „immer“ und 0 wieder ganz weg.
    #[test]
    fn chance_und_runde_stehen_nur_da_wenn_sie_etwas_aendern() {
        let dokument = projekt();
        let muster = &dokument["patterns"][0];
        let schreibe = |muster: &Value, taten: Value| {
            let taten: Vec<Aenderung> = serde_json::from_value(taten).unwrap();
            noten_bearbeiten(&dokument, muster, &taten, || "neu".into()).map(|(noten, _)| noten)
        };
        let mit = schreibe(
            muster,
            json!([{"aktion":"aendern","note":"n1","chance":60,"runde":"2:4","silbe":3}]),
        )
        .unwrap();
        assert_eq!(mit[0]["chance"], 60);
        assert_eq!(mit[0]["runde"], json!({"a":2,"b":4}));
        assert_eq!(mit[0]["silbe"], 3);
        assert_eq!(mit[1], muster["notes"][1], "die andere Note bleibt");
        let mut danach = muster.clone();
        danach["notes"] = json!(mit);
        let ohne = schreibe(
            &danach,
            json!([{"aktion":"aendern","note":"n1","chance":100,"runde":"immer","silbe":0}]),
        )
        .unwrap();
        assert_eq!(json!(ohne), muster["notes"], "zurück auf gestern");
        for falsch in [
            json!({"chance":0}),
            json!({"chance":101}),
            json!({"runde":"5:4"}),
            json!({"runde":"1:9"}),
            json!({"runde":"0:4"}),
            json!({"runde":"zwei"}),
            json!({"silbe":65}),
        ] {
            let mut tat = json!({"aktion":"aendern","note":"n1"});
            for (feld, wert) in falsch.as_object().unwrap() {
                tat[feld] = wert.clone();
            }
            assert!(schreibe(muster, json!([tat])).is_err(), "{falsch}");
        }
    }
    #[test]
    fn freie_noten_bewahren_andere_stimme_und_subticks_exakt() {
        let motor = motor();
        let dienst = dienst_mit(Arc::clone(&motor), alle_rechte());
        let (r, e) = rufe(
            &dienst,
            "sequenzer_noten",
            args(json!([{"aktion":"aendern","note":"n1","anschlag":66}])),
        );
        assert!(!e, "{r}");
        let body: Value = serde_json::from_str(
            &motor
                .rufe
                .lock()
                .unwrap()
                .iter()
                .find(|(m, _, _)| m == "PUT")
                .unwrap()
                .2,
        )
        .unwrap();
        let mut vorher = projekt()["patterns"][0]["notes"].clone();
        vorher[0]["velocity"] = json!(66);
        assert_eq!(body["noten"], vorher);
    }
    #[test]
    fn freie_noten_falsche_revision_rechte_ids_und_wert_schreiben_nichts() {
        let motor = motor();
        let dienst = dienst_mit(Arc::clone(&motor), alle_rechte());
        for taten in [
            json!([{"aktion":"aendern","note":"fehlt","anschlag":66}]),
            json!([{"aktion":"aendern","note":"n1","anschlag":66},{"aktion":"aendern","note":"n2","anschlag":0}]),
            json!([{"aktion":"aendern","note":"n1","dauerTicks":0}]),
            json!([{"aktion":"aendern","note":"n1","spur":"fremd"}]),
            json!([{"aktion":"hinzufuegen","note":"bass","spur":"bass","startTicks":0,"dauerTicks":240,"tonhoehe":36}]),
            json!([{"aktion":"aendern","note":"n1","startTicks":-1}]),
            json!([{"aktion":"aendern","note":"n1","duration":100}]),
        ] {
            let (r, e) = rufe(&dienst, "sequenzer_noten", args(taten));
            assert!(e, "{r}");
        }
        let mut alt = args(json!([{"aktion":"loeschen","note":"n1"}]));
        alt["erwartet"] = json!("r0");
        assert_eq!(
            rufe(&dienst, "sequenzer_noten", alt).0["status"],
            "konflikt"
        );
        let ohne = dienst_mit(Arc::clone(&motor), Rechte::vorgabe());
        assert_eq!(
            rufe(
                &ohne,
                "sequenzer_noten",
                args(json!([{"aktion":"loeschen","note":"n1"}]))
            )
            .0["status"],
            "recht_fehlt"
        );
        assert_eq!(motor.rufzahl("PUT"), 0);
    }
    #[test]
    fn freie_noten_race_konflikt_und_lesen_nennen_die_kanonische_revision() {
        let motor = motor();
        motor.antwortet("format=bearbeitung", 409, r#"{"revision":"fremd"}"#);
        let dienst = dienst_mit(Arc::clone(&motor), alle_rechte());
        let (r, e) = rufe(
            &dienst,
            "sequenzer_noten",
            args(json!([{"aktion":"loeschen","note":"n1"}])),
        );
        assert!(e);
        assert_eq!(r["status"], "konflikt");
        assert_eq!(r["revision"], "fremd");
        let (r, e) = rufe(
            &dienst,
            "noten_lesen",
            json!({"projekt":"Set","muster":"p1"}),
        );
        assert!(!e, "{r}");
        assert_eq!(r["revision"], "r1");
        assert_eq!(r["noten"][0]["spur"], "bass");
        assert_eq!(r["noten"][0]["startSubTicks"], 31);
        assert_eq!(r["noten"][0]["dauerSubTicks"], 19);
        assert_eq!(r["laenge"]["tick"], 7680);
        assert_eq!(r["spuren"][1]["stimme"], 2);
    }
}
